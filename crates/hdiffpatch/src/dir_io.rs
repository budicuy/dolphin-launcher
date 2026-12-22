use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use md5::{Digest, Md5};

use crate::fadler64::FastAdler64;
use crate::{PatchError, classify_io_error};

const MAX_OPEN_OLD_FILES: usize = 16;
const IO_CHUNK_SIZE: usize = 64 * 1024;
pub(crate) const PROGRESS_BATCH_BYTES: u64 = 1024 * 1024;
pub(crate) const EMPTY_MD5_HEX: &str = "d41d8cd98f00b204e9800998ecf8427e";

/// Virtual concatenated random-access reader across `oldRef` files with a
/// bounded LRU open-file cache (max 16 handles) to avoid `EMFILE` on large groups.
pub(crate) struct OldDirReader {
    entries: Vec<(u64, u64, PathBuf)>,
    total_size: u64,
    open_cache: VecDeque<(usize, File)>,
}

impl OldDirReader {
    pub(crate) fn new(entries: Vec<(PathBuf, u64)>) -> Result<Self, PatchError> {
        let mut ranges = Vec::with_capacity(entries.len());
        let mut cursor = 0u64;
        for (path, size) in entries {
            let end = cursor.checked_add(size).ok_or_else(|| {
                PatchError::CorruptOrChecksum("oldRef total size overflow".to_string())
            })?;
            if size > 0 {
                ranges.push((cursor, end, path));
            }
            cursor = end;
        }
        Ok(Self {
            entries: ranges,
            total_size: cursor,
            open_cache: VecDeque::with_capacity(MAX_OPEN_OLD_FILES),
        })
    }

    #[cfg(test)]
    pub(crate) fn total_size(&self) -> u64 {
        self.total_size
    }

    fn get_file(&mut self, entry_idx: usize) -> Result<&mut File, PatchError> {
        if let Some(pos) = self.open_cache.iter().position(|(i, _)| *i == entry_idx) {
            if pos != self.open_cache.len() - 1 {
                let item = self.open_cache.remove(pos).expect("position valid");
                self.open_cache.push_back(item);
            }
            return Ok(&mut self.open_cache.back_mut().expect("non-empty").1);
        }

        if self.open_cache.len() >= MAX_OPEN_OLD_FILES {
            self.open_cache.pop_front();
        }
        let path = &self.entries[entry_idx].2;
        let file = File::open(path)
            .map_err(|e| classify_io_error(&format!("open oldRef {}", path.display()), e))?;
        self.open_cache.push_back((entry_idx, file));
        Ok(&mut self.open_cache.back_mut().expect("non-empty").1)
    }

    pub(crate) fn read_exact_at(&mut self, mut pos: u64, mut buf: &mut [u8]) -> Result<(), PatchError> {
        let end = pos.checked_add(buf.len() as u64).ok_or_else(|| {
            PatchError::CorruptOrChecksum("oldRef read offset overflow".to_string())
        })?;
        if end > self.total_size {
            return Err(PatchError::CorruptOrChecksum(format!(
                "oldRef read out of bounds: {end} > {}",
                self.total_size
            )));
        }

        while !buf.is_empty() {
            let idx = self
                .entries
                .binary_search_by(|(start, entry_end, _)| {
                    if pos < *start {
                        std::cmp::Ordering::Greater
                    } else if pos >= *entry_end {
                        std::cmp::Ordering::Less
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .map_err(|_| {
                    PatchError::CorruptOrChecksum(format!("oldRef entry not found for offset {pos}"))
                })?;

            let (start, entry_end, _) = (&self.entries[idx].0, &self.entries[idx].1, &self.entries[idx].2);
            let local_off = pos - *start;
            let avail = (*entry_end - pos).min(buf.len() as u64) as usize;
            let file = self.get_file(idx)?;
            file.seek(SeekFrom::Start(local_off))
                .map_err(|e| classify_io_error("seek oldRef", e))?;
            file.read_exact(&mut buf[..avail])
                .map_err(|e| classify_io_error("read oldRef", e))?;
            pos += avail as u64;
            buf = &mut buf[avail..];
        }
        Ok(())
    }

    pub(crate) fn compute_fadler64(
        &mut self,
        cancel_flag: Option<&AtomicBool>,
    ) -> Result<u64, PatchError> {
        let mut hasher = FastAdler64::new();
        let mut buf = vec![0u8; IO_CHUNK_SIZE];
        let mut pos = 0u64;
        while pos < self.total_size {
            if cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
                return Err(PatchError::Cancelled);
            }
            let step = (self.total_size - pos).min(buf.len() as u64) as usize;
            self.read_exact_at(pos, &mut buf[..step])?;
            hasher.update(&buf[..step]);
            pos += step as u64;
        }
        Ok(hasher.finish())
    }

    #[cfg(test)]
    fn open_handle_count(&self) -> usize {
        self.open_cache.len()
    }
}

/// Sequential output writer across `newRef` files that computes whole-stream
/// `fadler64` and per-file `Md5` inline in a single pass while batching progress.
pub(crate) struct NewDirWriter<'a> {
    entries: Vec<(String, PathBuf, u64)>,
    cur_idx: usize,
    cur_file: Option<File>,
    cur_key: String,
    cur_expected: u64,
    cur_written: u64,
    cur_md5: Md5,
    fadler: FastAdler64,
    file_md5s: HashMap<String, String>,
    bytes_written: u64,
    pending_progress: u64,
    cancel_flag: Option<&'a AtomicBool>,
    on_progress: Option<&'a (dyn Fn(u64) + Send + Sync)>,
}

impl<'a> NewDirWriter<'a> {
    pub(crate) fn new(
        entries: Vec<(String, PathBuf, u64)>,
        cancel_flag: Option<&'a AtomicBool>,
        on_progress: Option<&'a (dyn Fn(u64) + Send + Sync)>,
    ) -> Self {
        Self {
            entries,
            cur_idx: 0,
            cur_file: None,
            cur_key: String::new(),
            cur_expected: 0,
            cur_written: 0,
            cur_md5: Md5::new(),
            fadler: FastAdler64::new(),
            file_md5s: HashMap::new(),
            bytes_written: 0,
            pending_progress: 0,
            cancel_flag,
            on_progress,
        }
    }

    fn flush_progress(&mut self, force: bool) {
        if self.pending_progress == 0 {
            return;
        }
        if force || self.pending_progress >= PROGRESS_BATCH_BYTES {
            let delta = self.pending_progress;
            self.pending_progress = 0;
            if let Some(cb) = self.on_progress {
                cb(delta);
            }
        }
    }

    fn advance_ready(&mut self) -> Result<(), PatchError> {
        while self.cur_file.is_none() && self.cur_idx < self.entries.len() {
            if self.cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
                return Err(PatchError::Cancelled);
            }
            let (rel_key, path, expected) = &self.entries[self.cur_idx];
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    classify_io_error(&format!("create parent dir {}", parent.display()), e)
                })?;
            }
            let file = File::create(path)
                .map_err(|e| classify_io_error(&format!("create output {}", path.display()), e))?;
            if *expected == 0 {
                drop(file);
                self.file_md5s
                    .insert(rel_key.clone(), EMPTY_MD5_HEX.to_string());
                self.cur_idx += 1;
            } else {
                self.cur_file = Some(file);
                self.cur_key = rel_key.clone();
                self.cur_expected = *expected;
                self.cur_written = 0;
                self.cur_md5 = Md5::new();
                break;
            }
        }
        Ok(())
    }

    pub(crate) fn write_all(&mut self, mut data: &[u8]) -> Result<(), PatchError> {
        if self.cancel_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
            return Err(PatchError::Cancelled);
        }
        self.fadler.update(data);

        while !data.is_empty() {
            self.advance_ready()?;
            let Some(file) = self.cur_file.as_mut() else {
                return Err(PatchError::CorruptOrChecksum(
                    "output write exceeds expected newRef stream length".to_string(),
                ));
            };
            let remain_in_file = self.cur_expected - self.cur_written;
            let step = (data.len() as u64).min(remain_in_file) as usize;
            let chunk = &data[..step];
            file.write_all(chunk)
                .map_err(|e| classify_io_error(&format!("write {}", self.cur_key), e))?;
            self.cur_md5.update(chunk);
            self.cur_written += step as u64;
            self.bytes_written += step as u64;
            self.pending_progress += step as u64;
            data = &data[step..];

            if self.cur_written == self.cur_expected {
                file.flush()
                    .map_err(|e| classify_io_error(&format!("flush {}", self.cur_key), e))?;
                self.cur_file = None;
                let digest = self.cur_md5.finalize_reset();
                self.file_md5s.insert(self.cur_key.clone(), hex::encode(digest));
                self.cur_idx += 1;
            }
            self.flush_progress(false);
        }
        Ok(())
    }

    /// Finalizes all remaining 0-byte files, flushes buffered progress, and returns
    /// `(fadler64, file_md5s, bytes_written)`.
    pub(crate) fn finish(mut self) -> Result<(u64, HashMap<String, String>, u64), PatchError> {
        self.advance_ready()?;
        if self.cur_file.is_some() || self.cur_idx != self.entries.len() {
            return Err(PatchError::CorruptOrChecksum(
                "newRef stream ended before all output files were written".to_string(),
            ));
        }
        self.flush_progress(true);
        Ok((self.fadler.finish(), self.file_md5s, self.bytes_written))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU64;

    use tempfile::tempdir;

    use super::*;

    #[test]
    fn old_dir_reader_spans_multiple_files_and_evicts_handles() {
        let tmp = tempdir().unwrap();
        let mut entries = Vec::new();
        let mut expected = Vec::new();
        for i in 0..20usize {
            let path = tmp.path().join(format!("f_{i:02}.bin"));
            let data = vec![i as u8; 100];
            std::fs::write(&path, &data).unwrap();
            entries.push((path, data.len() as u64));
            expected.extend_from_slice(&data);
        }

        let mut reader = OldDirReader::new(entries).unwrap();
        assert_eq!(reader.total_size(), expected.len() as u64);

        // Read across boundaries and touch all 20 files (> 16 handle cap)
        let mut out = vec![0u8; expected.len()];
        for off in (0..expected.len()).step_by(73) {
            let len = 73.min(expected.len() - off);
            reader.read_exact_at(off as u64, &mut out[off..off + len]).unwrap();
        }
        assert_eq!(out, expected);
        assert!(reader.open_handle_count() <= MAX_OPEN_OLD_FILES);

        let mut h = FastAdler64::new();
        h.update(&expected);
        assert_eq!(reader.compute_fadler64(None).unwrap(), h.finish());
    }

    #[test]
    fn new_dir_writer_splits_files_handles_zero_byte_and_computes_inline_md5_and_progress() {
        let tmp = tempdir().unwrap();
        let p_empty_start = tmp.path().join("empty_start.bin");
        let p_one = tmp.path().join("sub/one.bin");
        let p_empty_mid = tmp.path().join("empty_mid.bin");
        let p_two = tmp.path().join("two.bin");

        let d_one = b"A".repeat(700_000);
        let d_two = b"B".repeat(600_000);
        let mut combined = Vec::new();
        combined.extend_from_slice(&d_one);
        combined.extend_from_slice(&d_two);

        let progress_sum = AtomicU64::new(0);
        let progress_calls = AtomicU64::new(0);
        let cb = |delta: u64| {
            progress_sum.fetch_add(delta, Ordering::Relaxed);
            progress_calls.fetch_add(1, Ordering::Relaxed);
        };

        let mut writer = NewDirWriter::new(
            vec![
                ("empty_start.bin".into(), p_empty_start.clone(), 0),
                ("sub/one.bin".into(), p_one.clone(), d_one.len() as u64),
                ("empty_mid.bin".into(), p_empty_mid.clone(), 0),
                ("two.bin".into(), p_two.clone(), d_two.len() as u64),
            ],
            None,
            Some(&cb),
        );

        for chunk in combined.chunks(100_000) {
            writer.write_all(chunk).unwrap();
        }
        let (fadler, md5s, written) = writer.finish().unwrap();

        let mut expected_fadler = FastAdler64::new();
        expected_fadler.update(&combined);
        assert_eq!(fadler, expected_fadler.finish());
        assert_eq!(written, combined.len() as u64);
        assert_eq!(progress_sum.load(Ordering::Relaxed), written);
        assert!(progress_calls.load(Ordering::Relaxed) >= 2);
        assert_eq!(std::fs::read(&p_empty_start).unwrap(), b"");
        assert_eq!(std::fs::read(&p_one).unwrap(), d_one);
        assert_eq!(std::fs::read(&p_empty_mid).unwrap(), b"");
        assert_eq!(std::fs::read(&p_two).unwrap(), d_two);
        assert_eq!(md5s.get("empty_start.bin").unwrap(), EMPTY_MD5_HEX);
        assert_eq!(md5s.get("empty_mid.bin").unwrap(), EMPTY_MD5_HEX);
        assert_eq!(md5s.get("sub/one.bin").unwrap(), &hex::encode(Md5::digest(&d_one)));
        assert_eq!(md5s.get("two.bin").unwrap(), &hex::encode(Md5::digest(&d_two)));
    }

    #[test]
    fn classify_io_error_maps_enospc_and_edquot_to_out_of_space() {
        let storage_full = std::io::Error::from(std::io::ErrorKind::StorageFull);
        assert!(matches!(
            classify_io_error("ctx", storage_full),
            PatchError::OutOfSpace(_)
        ));

        let enospc = std::io::Error::from_raw_os_error(28);
        assert!(matches!(
            classify_io_error("ctx", enospc),
            PatchError::OutOfSpace(_)
        ));

        let edquot = std::io::Error::from_raw_os_error(122);
        assert!(matches!(
            classify_io_error("ctx", edquot),
            PatchError::OutOfSpace(_)
        ));

        let other = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert!(matches!(classify_io_error("ctx", other), PatchError::Io(_)));
    }
}
