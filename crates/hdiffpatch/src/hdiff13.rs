use std::fs::File;
use std::io::{self, BufReader, Read, Seek};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::dir_io::{NewDirWriter, OldDirReader};
use crate::varint::{read_cstr_until, unpack_uint, unpack_uint_with_tag};
use crate::zstd_stream::{BoundedFileSlice, ZstdSliceReader};
use crate::{PatchError, classify_io_error};

const IO_CHUNK_SIZE: usize = 64 * 1024;
const MAX_TAG_LEN: usize = 32;

struct RleLoader {
    ctrl: BufReader<Box<dyn Read>>,
    code: BufReader<Box<dyn Read>>,
    memset_len: u64,
    memset_val: u8,
    copy_len: u64,
}

impl RleLoader {
    fn new(ctrl: Box<dyn Read>, code: Box<dyn Read>) -> Self {
        Self {
            ctrl: BufReader::with_capacity(IO_CHUNK_SIZE, ctrl),
            code: BufReader::with_capacity(IO_CHUNK_SIZE, code),
            memset_len: 0,
            memset_val: 0,
            copy_len: 0,
        }
    }

    fn map_io(ctx: &str, err: io::Error) -> PatchError {
        if err.kind() == io::ErrorKind::InvalidData {
            PatchError::CorruptOrChecksum(format!("{ctx}: {err}"))
        } else {
            classify_io_error(ctx, err)
        }
    }

    fn apply_pending(&mut self, out: &mut Option<&mut [u8]>, remain: &mut usize) -> Result<(), PatchError> {
        if self.memset_len > 0 && *remain > 0 {
            let step = self.memset_len.min(*remain as u64) as usize;
            let val = self.memset_val;
            if let Some(slice) = out.take() {
                if val != 0 {
                    for b in &mut slice[..step] {
                        *b = b.wrapping_add(val);
                    }
                }
                let (_, rest) = slice.split_at_mut(step);
                *out = Some(rest);
            }
            *remain -= step;
            self.memset_len -= step as u64;
        }

        if self.copy_len > 0 && *remain > 0 {
            let mut scratch = [0u8; IO_CHUNK_SIZE];
            while self.copy_len > 0 && *remain > 0 {
                let step = self
                    .copy_len
                    .min(*remain as u64)
                    .min(scratch.len() as u64) as usize;
                self.code.read_exact(&mut scratch[..step]).map_err(|e| {
                    PatchError::CorruptOrChecksum(format!("truncated rle_code stream: {e}"))
                })?;
                if let Some(slice) = out.take() {
                    for (dst, &src) in slice[..step].iter_mut().zip(&scratch[..step]) {
                        *dst = dst.wrapping_add(src);
                    }
                    let (_, rest) = slice.split_at_mut(step);
                    *out = Some(rest);
                }
                *remain -= step;
                self.copy_len -= step as u64;
            }
        }
        Ok(())
    }

    fn decode_inner(&mut self, mut out: Option<&mut [u8]>, mut remain: usize) -> Result<(), PatchError> {
        while remain > 0 {
            self.apply_pending(&mut out, &mut remain)?;
            if remain == 0 {
                return Ok(());
            }

            let (opcode, raw_len) = unpack_uint_with_tag(&mut self.ctrl, 2)?;
            let len = raw_len.checked_add(1).ok_or_else(|| {
                PatchError::CorruptOrChecksum("rle run length overflow".to_string())
            })?;
            match opcode {
                0 => {
                    self.memset_len = len;
                    self.memset_val = 0;
                }
                1 => {
                    self.memset_len = len;
                    self.memset_val = 255;
                }
                2 => {
                    let mut v = [0u8; 1];
                    self.code.read_exact(&mut v).map_err(|e| {
                        PatchError::CorruptOrChecksum(format!("truncated rle repeat byte: {e}"))
                    })?;
                    self.memset_val = v[0];
                    self.memset_len = len;
                }
                3 => {
                    self.copy_len = len;
                }
                other => {
                    return Err(PatchError::CorruptOrChecksum(format!(
                        "invalid rle opcode: {other}"
                    )));
                }
            }
        }
        Ok(())
    }

    fn decode_add(&mut self, buf: &mut [u8]) -> Result<(), PatchError> {
        let len = buf.len();
        self.decode_inner(Some(buf), len)
    }

    fn decode_skip(&mut self, mut len: u64) -> Result<(), PatchError> {
        while len > 0 {
            let step = len.min(IO_CHUNK_SIZE as u64) as usize;
            self.decode_inner(None, step)?;
            len -= step as u64;
        }
        Ok(())
    }

    fn finish_exact(mut self) -> Result<(), PatchError> {
        if self.memset_len != 0 || self.copy_len != 0 {
            return Err(PatchError::CorruptOrChecksum(
                "rle loader has unconsumed bytes at EOF".to_string(),
            ));
        }
        ensure_eof(&mut self.ctrl, "rle_ctrl")?;
        ensure_eof(&mut self.code, "rle_code")?;
        Ok(())
    }
}

fn ensure_eof<R: Read>(r: &mut R, name: &str) -> Result<(), PatchError> {
    let mut probe = [0u8; 1];
    match r.read(&mut probe) {
        Ok(0) => Ok(()),
        Ok(_) => Err(PatchError::CorruptOrChecksum(format!(
            "{name} stream has unexpected trailing bytes"
        ))),
        Err(e) => Err(RleLoader::map_io(&format!("{name} eof check"), e)),
    }
}

fn open_substream(
    diff_path: &Path,
    compress_type: &str,
    offset: &mut u64,
    hdiff_end: u64,
    uncompressed_size: u64,
    compressed_size: u64,
) -> Result<Box<dyn Read>, PatchError> {
    let file = File::open(diff_path)
        .map_err(|e| classify_io_error("open diff file for substream", e))?;
    if compressed_size > 0 {
        if compress_type != "zstd" {
            return Err(PatchError::UnsupportedFormat(format!(
                "unsupported HDIFF13 compressor: {compress_type:?}"
            )));
        }
        let end = offset.checked_add(compressed_size).ok_or_else(|| {
            PatchError::CorruptOrChecksum("HDIFF13 substream offset overflow".to_string())
        })?;
        if end > hdiff_end {
            return Err(PatchError::CorruptOrChecksum(
                "HDIFF13 compressed substream exceeds container bounds".to_string(),
            ));
        }
        let reader = ZstdSliceReader::new(file, *offset, compressed_size, uncompressed_size)?;
        *offset = end;
        Ok(Box::new(reader))
    } else {
        let end = offset.checked_add(uncompressed_size).ok_or_else(|| {
            PatchError::CorruptOrChecksum("HDIFF13 substream offset overflow".to_string())
        })?;
        if end > hdiff_end {
            return Err(PatchError::CorruptOrChecksum(
                "HDIFF13 raw substream exceeds container bounds".to_string(),
            ));
        }
        let reader = BoundedFileSlice::new(file, *offset, uncompressed_size)?;
        *offset = end;
        Ok(Box::new(reader))
    }
}

/// Applies an inner `HDIFF13` diff stream located at `[hdiff_offset .. hdiff_offset + hdiff_size]`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_hdiff13(
    diff_path: &Path,
    hdiff_offset: u64,
    hdiff_size: u64,
    expected_old_size: u64,
    expected_new_size: u64,
    old_reader: &mut OldDirReader,
    new_writer: &mut NewDirWriter<'_>,
    cancel_flag: Option<&AtomicBool>,
) -> Result<(), PatchError> {
    let hdiff_end = hdiff_offset.checked_add(hdiff_size).ok_or_else(|| {
        PatchError::CorruptOrChecksum("HDIFF13 offset overflow".to_string())
    })?;
    let mut head_file = File::open(diff_path)
        .map_err(|e| classify_io_error("open diff file for HDIFF13 header", e))?;
    head_file
        .seek(io::SeekFrom::Start(hdiff_offset))
        .map_err(|e| classify_io_error("seek diff HDIFF13 header", e))?;
    let mut head_reader = head_file.take(hdiff_size);

    let version = read_cstr_until(&mut head_reader, b'&', MAX_TAG_LEN)?;
    if version != "HDIFF13" {
        return Err(PatchError::UnsupportedFormat(format!(
            "unsupported inner diff version: {version:?}"
        )));
    }
    let compress_type = read_cstr_until(&mut head_reader, 0, MAX_TAG_LEN)?;
    if !compress_type.is_empty() && compress_type != "zstd" {
        return Err(PatchError::UnsupportedFormat(format!(
            "unsupported HDIFF13 compression: {compress_type:?}"
        )));
    }

    let new_data_size = unpack_uint(&mut head_reader)?;
    let old_data_size = unpack_uint(&mut head_reader)?;
    let cover_count = unpack_uint(&mut head_reader)?;
    let cover_buf_size = unpack_uint(&mut head_reader)?;
    let compress_cover_buf_size = unpack_uint(&mut head_reader)?;
    let rle_ctrl_buf_size = unpack_uint(&mut head_reader)?;
    let compress_rle_ctrl_buf_size = unpack_uint(&mut head_reader)?;
    let rle_code_buf_size = unpack_uint(&mut head_reader)?;
    let compress_rle_code_buf_size = unpack_uint(&mut head_reader)?;
    let new_data_diff_size = unpack_uint(&mut head_reader)?;
    let compress_new_data_diff_size = unpack_uint(&mut head_reader)?;

    if new_data_size != expected_new_size || old_data_size != expected_old_size {
        return Err(PatchError::CorruptOrChecksum(format!(
            "HDIFF13 size mismatch: inner=({old_data_size},{new_data_size}) outer=({expected_old_size},{expected_new_size})"
        )));
    }

    let consumed = hdiff_size - head_reader.limit();
    let mut cur_pos = hdiff_offset.checked_add(consumed).ok_or_else(|| {
        PatchError::CorruptOrChecksum("HDIFF13 substream start overflow".to_string())
    })?;
    drop(head_reader);

    let mut covers = BufReader::with_capacity(
        IO_CHUNK_SIZE,
        open_substream(
            diff_path,
            &compress_type,
            &mut cur_pos,
            hdiff_end,
            cover_buf_size,
            compress_cover_buf_size,
        )?,
    );
    let rle_ctrl = open_substream(
        diff_path,
        &compress_type,
        &mut cur_pos,
        hdiff_end,
        rle_ctrl_buf_size,
        compress_rle_ctrl_buf_size,
    )?;
    let rle_code = open_substream(
        diff_path,
        &compress_type,
        &mut cur_pos,
        hdiff_end,
        rle_code_buf_size,
        compress_rle_code_buf_size,
    )?;
    let mut new_data_diff = BufReader::with_capacity(
        IO_CHUNK_SIZE,
        open_substream(
            diff_path,
            &compress_type,
            &mut cur_pos,
            hdiff_end,
            new_data_diff_size,
            compress_new_data_diff_size,
        )?,
    );

    if cur_pos != hdiff_end {
        return Err(PatchError::CorruptOrChecksum(format!(
            "HDIFF13 substreams end at {cur_pos}, expected {hdiff_end}"
        )));
    }

    let mut rle_loader = RleLoader::new(rle_ctrl, rle_code);
    let mut buf = vec![0u8; IO_CHUNK_SIZE];
    let mut old_pos_back = 0u64;
    let mut new_pos_back = 0u64;

    for _ in 0..cover_count {
        if cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
            return Err(PatchError::Cancelled);
        }
        let (is_neg, abs_delta) = unpack_uint_with_tag(&mut covers, 1)?;
        let old_pos = if is_neg != 0 {
            old_pos_back.checked_sub(abs_delta)
        } else {
            old_pos_back.checked_add(abs_delta)
        }
        .ok_or_else(|| PatchError::CorruptOrChecksum("cover oldPos overflow".to_string()))?;

        let copy_len = unpack_uint(&mut covers)?;
        let cover_len = unpack_uint(&mut covers)?;
        let cover_new_pos = new_pos_back.checked_add(copy_len).ok_or_else(|| {
            PatchError::CorruptOrChecksum("cover newPos overflow".to_string())
        })?;
        let cover_new_end = cover_new_pos.checked_add(cover_len).ok_or_else(|| {
            PatchError::CorruptOrChecksum("cover newEnd overflow".to_string())
        })?;
        let cover_old_end = old_pos.checked_add(cover_len).ok_or_else(|| {
            PatchError::CorruptOrChecksum("cover oldEnd overflow".to_string())
        })?;
        if cover_new_end > new_data_size || cover_old_end > old_data_size {
            return Err(PatchError::CorruptOrChecksum(
                "cover out of bounds".to_string(),
            ));
        }

        // Gap from new_data_diff
        if copy_len > 0 {
            copy_gap(
                &mut new_data_diff,
                &mut rle_loader,
                new_writer,
                copy_len,
                &mut buf,
                cancel_flag,
            )?;
        }

        // Cover from old_reader + RLE delta
        let mut rem = cover_len;
        let mut cur_old = old_pos;
        while rem > 0 {
            if cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
                return Err(PatchError::Cancelled);
            }
            let step = rem.min(buf.len() as u64) as usize;
            let chunk = &mut buf[..step];
            old_reader.read_exact_at(cur_old, chunk)?;
            rle_loader.decode_add(chunk)?;
            new_writer.write_all(chunk)?;
            cur_old += step as u64;
            rem -= step as u64;
        }

        old_pos_back = cover_old_end;
        new_pos_back = cover_new_end;
    }

    if new_pos_back < new_data_size {
        copy_gap(
            &mut new_data_diff,
            &mut rle_loader,
            new_writer,
            new_data_size - new_pos_back,
            &mut buf,
            cancel_flag,
        )?;
    }

    ensure_eof(&mut covers, "covers")?;
    ensure_eof(&mut new_data_diff, "new_data_diff")?;
    rle_loader.finish_exact()?;
    Ok(())
}

fn copy_gap<R: Read>(
    new_data_diff: &mut R,
    rle_loader: &mut RleLoader,
    new_writer: &mut NewDirWriter<'_>,
    mut len: u64,
    buf: &mut [u8],
    cancel_flag: Option<&AtomicBool>,
) -> Result<(), PatchError> {
    while len > 0 {
        if cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
            return Err(PatchError::Cancelled);
        }
        let step = len.min(buf.len() as u64) as usize;
        let chunk = &mut buf[..step];
        new_data_diff
            .read_exact(chunk)
            .map_err(|e| RleLoader::map_io("read new_data_diff", e))?;
        new_writer.write_all(chunk)?;
        rle_loader.decode_skip(step as u64)?;
        len -= step as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::{NamedTempFile, tempdir};

    use super::*;

    fn pack_uint_with_tag(out: &mut Vec<u8>, val: u64, high_tag: u8, k_tag_bit: u8) {
        let max_first = (1u64 << (7 - k_tag_bit)) - 1;
        let mut cont_bytes = 0usize;
        while (val >> (7 * cont_bytes)) > max_first {
            cont_bytes += 1;
        }
        let tag_shifted = if k_tag_bit == 0 {
            0
        } else {
            high_tag << (8 - k_tag_bit)
        };
        let first_cont = if cont_bytes > 0 {
            1u8 << (7 - k_tag_bit)
        } else {
            0
        };
        out.push(((val >> (7 * cont_bytes)) as u8) | tag_shifted | first_cont);
        while cont_bytes > 0 {
            cont_bytes -= 1;
            let b = ((val >> (7 * cont_bytes)) as u8) & 0x7F;
            let c = if cont_bytes > 0 { 0x80 } else { 0 };
            out.push(b | c);
        }
    }

    #[test]
    fn hdiff13_all_four_rle_opcodes_and_negative_old_pos_cover_delta() {
        let tmp = tempdir().unwrap();
        let old_data: Vec<u8> = (0u8..32).collect();
        let old_path = tmp.path().join("old.bin");
        std::fs::write(&old_path, &old_data).unwrap();
        let new_path = tmp.path().join("new.bin");

        // Layout of expected output:
        // [0..2] gap from new_data_diff: b"GO"
        // [2..10] cover1 from old[10..18] (8 bytes) with RLE:
        //   rle0(2), rle255(2), rle(2, +5), unrle(2, [+1, +2])
        // [10..14] cover2 from old[2..6] (4 bytes, negative delta: old_pos_back=18 -> 2, delta=-16)
        //   rle0(4)
        // [14..17] trailing gap from new_data_diff: b"END"
        let mut expected = Vec::new();
        expected.extend_from_slice(b"GO");
        // cover1
        expected.push(old_data[10]);
        expected.push(old_data[11]);
        expected.push(old_data[12].wrapping_add(255));
        expected.push(old_data[13].wrapping_add(255));
        expected.push(old_data[14].wrapping_add(5));
        expected.push(old_data[15].wrapping_add(5));
        expected.push(old_data[16].wrapping_add(1));
        expected.push(old_data[17].wrapping_add(2));
        // cover2
        expected.extend_from_slice(&old_data[2..6]);
        // trailing
        expected.extend_from_slice(b"END");

        let mut covers = Vec::new();
        // Cover 1: old_pos=0+10, copy_len=2, cover_len=8
        pack_uint_with_tag(&mut covers, 10, 0, 1);
        pack_uint_with_tag(&mut covers, 2, 0, 0);
        pack_uint_with_tag(&mut covers, 8, 0, 0);
        // Cover 2: old_pos_back=18 -> target 2 (neg delta 16), copy_len=0, cover_len=4
        pack_uint_with_tag(&mut covers, 16, 1, 1);
        pack_uint_with_tag(&mut covers, 0, 0, 0);
        pack_uint_with_tag(&mut covers, 4, 0, 0);

        let mut rle_ctrl = Vec::new();
        // skip gap (2)
        pack_uint_with_tag(&mut rle_ctrl, 2 - 1, 0, 2);
        // cover1: rle0(2), rle255(2), rle(2), unrle(2)
        pack_uint_with_tag(&mut rle_ctrl, 2 - 1, 0, 2);
        pack_uint_with_tag(&mut rle_ctrl, 2 - 1, 1, 2);
        pack_uint_with_tag(&mut rle_ctrl, 2 - 1, 2, 2);
        pack_uint_with_tag(&mut rle_ctrl, 2 - 1, 3, 2);
        // cover2: rle0(4)
        pack_uint_with_tag(&mut rle_ctrl, 4 - 1, 0, 2);
        // trailing gap (3)
        pack_uint_with_tag(&mut rle_ctrl, 3 - 1, 0, 2);

        let rle_code = vec![5u8, 1u8, 2u8];
        let new_data_diff = b"GOEND".to_vec();

        let mut diff = Vec::new();
        diff.extend_from_slice(b"HDIFF13&\0");
        pack_uint_with_tag(&mut diff, expected.len() as u64, 0, 0);
        pack_uint_with_tag(&mut diff, old_data.len() as u64, 0, 0);
        pack_uint_with_tag(&mut diff, 2, 0, 0);
        pack_uint_with_tag(&mut diff, covers.len() as u64, 0, 0);
        pack_uint_with_tag(&mut diff, 0, 0, 0);
        pack_uint_with_tag(&mut diff, rle_ctrl.len() as u64, 0, 0);
        pack_uint_with_tag(&mut diff, 0, 0, 0);
        pack_uint_with_tag(&mut diff, rle_code.len() as u64, 0, 0);
        pack_uint_with_tag(&mut diff, 0, 0, 0);
        pack_uint_with_tag(&mut diff, new_data_diff.len() as u64, 0, 0);
        pack_uint_with_tag(&mut diff, 0, 0, 0);
        diff.extend_from_slice(&covers);
        diff.extend_from_slice(&rle_ctrl);
        diff.extend_from_slice(&rle_code);
        diff.extend_from_slice(&new_data_diff);

        let mut diff_tmp = NamedTempFile::new().unwrap();
        diff_tmp.write_all(&diff).unwrap();
        diff_tmp.flush().unwrap();

        let mut old_reader = OldDirReader::new(vec![(old_path, old_data.len() as u64)]).unwrap();
        let mut new_writer = NewDirWriter::new(
            vec![("new.bin".into(), new_path.clone(), expected.len() as u64)],
            None,
            None,
        );
        apply_hdiff13(
            diff_tmp.path(),
            0,
            diff.len() as u64,
            old_data.len() as u64,
            expected.len() as u64,
            &mut old_reader,
            &mut new_writer,
            None,
        )
        .unwrap();
        let (_, _, written) = new_writer.finish().unwrap();
        assert_eq!(written, expected.len() as u64);
        assert_eq!(std::fs::read(new_path).unwrap(), expected);
    }
}
