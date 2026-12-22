use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

use zstd::stream::raw::{Decoder, DParameter, InBuffer, Operation, OutBuffer};

use crate::{PatchError, classify_io_error};

const ZSTD_WINDOW_LOG_MAX: u32 = 30;
const INPUT_BUF_SIZE: usize = 64 * 1024;

/// Bounded `Read` view over `(offset .. offset + len)` of a `File`.
pub(crate) struct BoundedFileSlice {
    file: File,
    remaining: u64,
}

impl BoundedFileSlice {
    pub(crate) fn new(mut file: File, offset: u64, len: u64) -> Result<Self, PatchError> {
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| classify_io_error("seek diff slice", e))?;
        Ok(Self {
            file,
            remaining: len,
        })
    }
}

impl Read for BoundedFileSlice {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 || buf.is_empty() {
            return Ok(0);
        }
        let max_len = (buf.len() as u64).min(self.remaining) as usize;
        let n = self.file.read(&mut buf[..max_len])?;
        self.remaining = self.remaining.saturating_sub(n as u64);
        Ok(n)
    }
}

/// Safe streaming zstd decoder over a bounded file slice enforcing exact expected
/// uncompressed byte length and stall/truncation detection.
pub(crate) struct ZstdSliceReader {
    decoder: Decoder<'static>,
    src: BoundedFileSlice,
    in_buf: Vec<u8>,
    in_pos: usize,
    in_len: usize,
    remaining_out: u64,
    src_eof: bool,
}

impl ZstdSliceReader {
    pub(crate) fn new(
        file: File,
        offset: u64,
        compressed_len: u64,
        expected_uncompressed: u64,
    ) -> Result<Self, PatchError> {
        let src = BoundedFileSlice::new(file, offset, compressed_len)?;
        let mut decoder = Decoder::new()
            .map_err(|e| PatchError::Internal(format!("zstd decoder init failed: {e}")))?;
        decoder
            .set_parameter(DParameter::WindowLogMax(ZSTD_WINDOW_LOG_MAX))
            .map_err(|e| PatchError::Internal(format!("zstd WindowLogMax failed: {e}")))?;
        Ok(Self {
            decoder,
            src,
            in_buf: vec![0u8; INPUT_BUF_SIZE],
            in_pos: 0,
            in_len: 0,
            remaining_out: expected_uncompressed,
            src_eof: compressed_len == 0,
        })
    }

    pub(crate) fn finish_exact(self) -> Result<(), PatchError> {
        if self.remaining_out != 0 {
            return Err(PatchError::CorruptOrChecksum(format!(
                "zstd stream has {} unconsumed expected bytes",
                self.remaining_out
            )));
        }
        Ok(())
    }
}

impl Read for ZstdSliceReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.remaining_out == 0 {
            return Ok(0);
        }
        let target_len = (buf.len() as u64).min(self.remaining_out) as usize;
        let out_slice = &mut buf[..target_len];
        let mut produced_total = 0usize;

        while produced_total < target_len {
            if self.in_pos >= self.in_len && !self.src_eof {
                let n = self.src.read(&mut self.in_buf)?;
                self.in_pos = 0;
                self.in_len = n;
                if n == 0 {
                    self.src_eof = true;
                }
            }

            let input_slice = &self.in_buf[self.in_pos..self.in_len];
            let mut in_buf = InBuffer::around(input_slice);
            let mut out_buf = OutBuffer::around(&mut out_slice[produced_total..]);
            let before_in = in_buf.pos();
            let before_out = out_buf.pos();
            self.decoder
                .run(&mut in_buf, &mut out_buf)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("zstd error: {e}")))?;
            let consumed = in_buf.pos() - before_in;
            let produced = out_buf.pos() - before_out;
            self.in_pos += consumed;
            produced_total += produced;
            self.remaining_out = self.remaining_out.saturating_sub(produced as u64);

            if produced == 0 && consumed == 0 {
                if self.in_pos < self.in_len || self.src_eof {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "zstd decode stalled or truncated",
                    ));
                }
            } else if produced > 0 && produced_total > 0 {
                // Return promptly once we made progress so callers with small buffers
                // don't spin unnecessarily if they only needed a partial fill.
                break;
            }
        }

        Ok(produced_total)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::NamedTempFile;

    use super::*;

    #[test]
    fn zstd_slice_reader_roundtrips_compressed_stream() {
        let payload = b"dolphin pure-rust zstd stream payload! ".repeat(500);
        let compressed = zstd::bulk::compress(&payload, 3).unwrap();

        let mut tmp = NamedTempFile::new().unwrap();
        tmp.write_all(b"PREFIX").unwrap();
        tmp.write_all(&compressed).unwrap();
        tmp.write_all(b"SUFFIX").unwrap();
        tmp.flush().unwrap();

        let f = File::open(tmp.path()).unwrap();
        let mut reader =
            ZstdSliceReader::new(f, 6, compressed.len() as u64, payload.len() as u64).unwrap();
        let mut out = Vec::new();
        reader.read_to_end(&mut out).unwrap();
        reader.finish_exact().unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn zstd_slice_reader_rejects_truncated_and_corrupt_without_hanging() {
        let payload = b"truncate me please! ".repeat(200);
        let mut encoder = zstd::stream::Encoder::new(Vec::new(), 3).unwrap();
        encoder.include_checksum(true).unwrap();
        encoder.write_all(&payload).unwrap();
        let compressed = encoder.finish().unwrap();

        // Truncated
        let mut tmp_trunc = NamedTempFile::new().unwrap();
        tmp_trunc
            .write_all(&compressed[..compressed.len() / 2])
            .unwrap();
        tmp_trunc.flush().unwrap();
        let f = File::open(tmp_trunc.path()).unwrap();
        let mut reader =
            ZstdSliceReader::new(f, 0, (compressed.len() / 2) as u64, payload.len() as u64)
                .unwrap();
        let mut out = Vec::new();
        let err = reader.read_to_end(&mut out).expect_err("truncated must fail");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);

        // Corrupt
        let mut bad = compressed.clone();
        let mid = bad.len() / 2;
        bad[mid] ^= 0xFF;
        let mut tmp_bad = NamedTempFile::new().unwrap();
        tmp_bad.write_all(&bad).unwrap();
        tmp_bad.flush().unwrap();
        let f2 = File::open(tmp_bad.path()).unwrap();
        let mut reader2 =
            ZstdSliceReader::new(f2, 0, bad.len() as u64, payload.len() as u64).unwrap();
        let mut out2 = Vec::new();
        let err2 = reader2
            .read_to_end(&mut out2)
            .expect_err("corrupt must fail");
        assert_eq!(err2.kind(), io::ErrorKind::InvalidData);
    }
}
