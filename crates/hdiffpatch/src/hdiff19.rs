use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

use crate::varint::{read_cstr_until, unpack_uint, unpack_uint_with_tag};
use crate::zstd_stream::{BoundedFileSlice, ZstdSliceReader};
use crate::{PatchError, classify_io_error};

pub(crate) const MAX_HEAD_DATA_SIZE: u64 = 256 * 1024 * 1024;
pub(crate) const MAX_PATH_COUNT: u64 = 1_000_000;
const MAX_TAG_LEN: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SameFilePair {
    pub(crate) new_index: usize,
    pub(crate) old_index: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct Hdiff19Header {
    #[allow(dead_code)]
    pub(crate) compress_type: String,
    pub(crate) old_path_count: usize,
    pub(crate) old_path_sum_size: usize,
    pub(crate) new_path_count: usize,
    pub(crate) new_path_sum_size: usize,
    pub(crate) old_ref_file_count: usize,
    pub(crate) saved_old_ref_size: u64,
    pub(crate) new_ref_file_count: usize,
    pub(crate) saved_new_ref_size: u64,
    pub(crate) same_file_pair_count: usize,
    #[allow(dead_code)]
    pub(crate) same_file_size: u64,
    pub(crate) new_execute_count: usize,
    pub(crate) private_reserved_data_size: u64,
    pub(crate) checksum_offset: u64,
    pub(crate) checksum_old_ref: u64,
    pub(crate) checksum_new_ref: u64,
    pub(crate) checksum_copy_file: u64,
    pub(crate) checksum_diff_data: u64,
    pub(crate) head_data_offset: u64,
    pub(crate) head_data_size: u64,
    pub(crate) head_data_compressed_size: u64,
    pub(crate) hdiff_data_offset: u64,
    pub(crate) hdiff_data_size: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct Hdiff19DirData {
    pub(crate) old_paths: Vec<String>,
    pub(crate) new_paths: Vec<String>,
    pub(crate) old_ref_list: Vec<usize>,
    pub(crate) new_ref_list: Vec<usize>,
    pub(crate) old_ref_sizes: Option<Vec<u64>>,
    pub(crate) new_ref_sizes: Vec<u64>,
    pub(crate) same_file_pairs: Vec<SameFilePair>,
    pub(crate) new_execute_list: Vec<usize>,
}

fn to_usize(v: u64, name: &str) -> Result<usize, PatchError> {
    usize::try_from(v).map_err(|_| PatchError::CorruptOrChecksum(format!("{name} overflows usize")))
}

fn read_u64_le(r: &mut File) -> Result<u64, PatchError> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)
        .map_err(|e| PatchError::CorruptOrChecksum(format!("truncated checksum slot: {e}")))?;
    Ok(u64::from_le_bytes(b))
}

pub(crate) fn parse_hdiff19(diff_path: &Path) -> Result<(Hdiff19Header, Hdiff19DirData), PatchError> {
    let mut file =
        File::open(diff_path).map_err(|e| classify_io_error("open diff file", e))?;
    let file_len = file
        .metadata()
        .map_err(|e| classify_io_error("stat diff file", e))?
        .len();

    let version = read_cstr_until(&mut file, b'&', MAX_TAG_LEN)?;
    if version != "HDIFF19" {
        return Err(PatchError::UnsupportedFormat(format!(
            "unsupported container version: {version:?}"
        )));
    }
    let compress_type = read_cstr_until(&mut file, b'&', MAX_TAG_LEN)?;
    if !compress_type.is_empty() && compress_type != "zstd" {
        return Err(PatchError::UnsupportedFormat(format!(
            "unsupported compression type: {compress_type:?}"
        )));
    }
    let checksum_type = read_cstr_until(&mut file, 0, MAX_TAG_LEN)?;
    if checksum_type != "fadler64" {
        return Err(PatchError::UnsupportedFormat(format!(
            "unsupported checksum type: {checksum_type:?}"
        )));
    }

    let old_path_is_dir = unpack_uint(&mut file)?;
    let new_path_is_dir = unpack_uint(&mut file)?;
    if old_path_is_dir > 1 || new_path_is_dir > 1 {
        return Err(PatchError::CorruptOrChecksum(
            "invalid path_is_dir flag".to_string(),
        ));
    }
    let old_path_count_u64 = unpack_uint(&mut file)?;
    let old_path_sum_size_u64 = unpack_uint(&mut file)?;
    let new_path_count_u64 = unpack_uint(&mut file)?;
    let new_path_sum_size_u64 = unpack_uint(&mut file)?;
    let total_paths = old_path_count_u64.checked_add(new_path_count_u64).ok_or_else(|| {
        PatchError::CorruptOrChecksum("path count overflow".to_string())
    })?;
    if total_paths > MAX_PATH_COUNT {
        return Err(PatchError::CorruptOrChecksum(format!(
            "path count {total_paths} exceeds limit {MAX_PATH_COUNT}"
        )));
    }

    let old_ref_file_count = to_usize(unpack_uint(&mut file)?, "oldRefFileCount")?;
    let saved_old_ref_size = unpack_uint(&mut file)?;
    let new_ref_file_count = to_usize(unpack_uint(&mut file)?, "newRefFileCount")?;
    let saved_new_ref_size = unpack_uint(&mut file)?;
    let same_file_pair_count = to_usize(unpack_uint(&mut file)?, "sameFilePairCount")?;
    let same_file_size = unpack_uint(&mut file)?;
    let new_execute_count = to_usize(unpack_uint(&mut file)?, "newExecuteCount")?;
    let private_reserved_data_size = unpack_uint(&mut file)?;
    let private_extern_data_size = unpack_uint(&mut file)?;
    let extern_data_size = unpack_uint(&mut file)?;
    let head_data_size = unpack_uint(&mut file)?;
    let head_data_compressed_size = unpack_uint(&mut file)?;
    let checksum_byte_size = unpack_uint(&mut file)?;

    let old_path_count = to_usize(old_path_count_u64, "oldPathCount")?;
    let new_path_count = to_usize(new_path_count_u64, "newPathCount")?;
    if old_ref_file_count > old_path_count
        || new_ref_file_count > new_path_count
        || same_file_pair_count > new_path_count
        || new_execute_count > new_path_count
    {
        return Err(PatchError::CorruptOrChecksum(format!(
            "list counts exceed path counts: oldRef={old_ref_file_count}/{old_path_count}, newRef={new_ref_file_count}/{new_path_count}, samePair={same_file_pair_count}/{new_path_count}, newExec={new_execute_count}/{new_path_count}"
        )));
    }
    if head_data_size > MAX_HEAD_DATA_SIZE {
        return Err(PatchError::CorruptOrChecksum(format!(
            "headDataSize {head_data_size} exceeds limit {MAX_HEAD_DATA_SIZE}"
        )));
    }
    if checksum_byte_size != 8 {
        return Err(PatchError::UnsupportedFormat(format!(
            "unsupported checksumByteSize {checksum_byte_size} (expected 8 for fadler64)"
        )));
    }

    let checksum_offset = file
        .stream_position()
        .map_err(|e| classify_io_error("tell checksum offset", e))?;
    let checksum_old_ref = read_u64_le(&mut file)?;
    let checksum_new_ref = read_u64_le(&mut file)?;
    let checksum_copy_file = read_u64_le(&mut file)?;
    let checksum_diff_data = read_u64_le(&mut file)?;

    let head_data_offset = checksum_offset + 32;
    let head_disk_len = if head_data_compressed_size > 0 {
        if compress_type != "zstd" {
            return Err(PatchError::UnsupportedFormat(
                "headData is compressed but header specifies no compressor".to_string(),
            ));
        }
        head_data_compressed_size
    } else {
        head_data_size
    };

    let after_head = head_data_offset.checked_add(head_disk_len).ok_or_else(|| {
        PatchError::CorruptOrChecksum("headData offset overflow".to_string())
    })?;
    let after_priv_ext = after_head.checked_add(private_extern_data_size).ok_or_else(|| {
        PatchError::CorruptOrChecksum("privateExternData offset overflow".to_string())
    })?;
    let hdiff_data_offset = after_priv_ext.checked_add(extern_data_size).ok_or_else(|| {
        PatchError::CorruptOrChecksum("externData offset overflow".to_string())
    })?;
    if hdiff_data_offset > file_len {
        return Err(PatchError::CorruptOrChecksum(
            "HDIFF19 section offsets exceed file length".to_string(),
        ));
    }
    let hdiff_data_size = file_len - hdiff_data_offset;

    let header = Hdiff19Header {
        compress_type: compress_type.clone(),
        old_path_count: to_usize(old_path_count_u64, "oldPathCount")?,
        old_path_sum_size: to_usize(old_path_sum_size_u64, "oldPathSumSize")?,
        new_path_count: to_usize(new_path_count_u64, "newPathCount")?,
        new_path_sum_size: to_usize(new_path_sum_size_u64, "newPathSumSize")?,
        old_ref_file_count,
        saved_old_ref_size,
        new_ref_file_count,
        saved_new_ref_size,
        same_file_pair_count,
        same_file_size,
        new_execute_count,
        private_reserved_data_size,
        checksum_offset,
        checksum_old_ref,
        checksum_new_ref,
        checksum_copy_file,
        checksum_diff_data,
        head_data_offset,
        head_data_size,
        head_data_compressed_size,
        hdiff_data_offset,
        hdiff_data_size,
    };

    // Decode headData into memory (bounded by MAX_HEAD_DATA_SIZE)
    let mut head_bytes = vec![0u8; header.head_data_size as usize];
    file.seek(SeekFrom::Start(header.head_data_offset))
        .map_err(|e| classify_io_error("seek headData", e))?;
    if header.head_data_compressed_size > 0 {
        let mut zreader = ZstdSliceReader::new(
            file,
            header.head_data_offset,
            header.head_data_compressed_size,
            header.head_data_size,
        )?;
        zreader.read_exact(&mut head_bytes).map_err(|e| {
            PatchError::CorruptOrChecksum(format!("decompress headData failed: {e}"))
        })?;
        zreader.finish_exact()?;
    } else {
        let mut raw = BoundedFileSlice::new(file, header.head_data_offset, header.head_data_size)?;
        raw.read_exact(&mut head_bytes)
            .map_err(|e| PatchError::CorruptOrChecksum(format!("read headData failed: {e}")))?;
    }

    let dir_data = parse_head_data(&header, &head_bytes)?;
    Ok((header, dir_data))
}

fn parse_cstr_list(bytes: &[u8], expected_count: usize) -> Result<Vec<String>, PatchError> {
    if bytes.is_empty() {
        return if expected_count == 0 {
            Ok(Vec::new())
        } else {
            Err(PatchError::CorruptOrChecksum(
                "empty path buffer for non-zero path count".to_string(),
            ))
        };
    }
    if bytes[bytes.len() - 1] != 0 {
        return Err(PatchError::CorruptOrChecksum(
            "path buffer is not NUL-terminated".to_string(),
        ));
    }
    let mut out = Vec::with_capacity(expected_count);
    let mut start = 0usize;
    for (idx, &b) in bytes.iter().enumerate() {
        if b == 0 {
            let s = std::str::from_utf8(&bytes[start..idx])
                .map_err(|e| PatchError::CorruptOrChecksum(format!("invalid UTF-8 path: {e}")))?;
            out.push(s.replace('\\', "/"));
            start = idx + 1;
        }
    }
    if out.len() != expected_count {
        return Err(PatchError::CorruptOrChecksum(format!(
            "path count mismatch: parsed {} expected {expected_count}",
            out.len()
        )));
    }
    Ok(out)
}

fn read_inc_list<R: Read>(r: &mut R, count: usize, end_limit: usize) -> Result<Vec<usize>, PatchError> {
    let mut out = Vec::with_capacity(count);
    let mut back = u64::MAX;
    for _ in 0..count {
        let inc = unpack_uint(r)?;
        back = back.wrapping_add(1).wrapping_add(inc);
        if back >= end_limit as u64 {
            return Err(PatchError::CorruptOrChecksum(format!(
                "inc-list index {back} >= limit {end_limit}"
            )));
        }
        out.push(back as usize);
    }
    Ok(out)
}

fn read_same_pair_list<R: Read>(
    r: &mut R,
    count: usize,
    new_limit: usize,
    old_limit: usize,
) -> Result<Vec<SameFilePair>, PatchError> {
    let mut out = Vec::with_capacity(count);
    let mut back_new = u64::MAX;
    let mut back_old = u64::MAX;
    for _ in 0..count {
        let inc_new = unpack_uint(r)?;
        back_new = back_new.wrapping_add(1).wrapping_add(inc_new);
        if back_new >= new_limit as u64 {
            return Err(PatchError::CorruptOrChecksum(format!(
                "sameFilePair newIndex {back_new} >= limit {new_limit}"
            )));
        }

        let (is_neg, inc_old) = unpack_uint_with_tag(r, 1)?;
        back_old = if is_neg == 0 {
            back_old.wrapping_add(1).wrapping_add(inc_old)
        } else {
            back_old.wrapping_add(1).wrapping_sub(inc_old)
        };
        if back_old >= old_limit as u64 {
            return Err(PatchError::CorruptOrChecksum(format!(
                "sameFilePair oldIndex {back_old} >= limit {old_limit}"
            )));
        }

        out.push(SameFilePair {
            new_index: back_new as usize,
            old_index: back_old as usize,
        });
    }
    Ok(out)
}

fn read_size_list<R: Read>(
    r: &mut R,
    count: usize,
    expected_sum: u64,
) -> Result<Vec<u64>, PatchError> {
    let mut out = Vec::with_capacity(count);
    let mut sum = 0u64;
    for _ in 0..count {
        let sz = unpack_uint(r)?;
        sum = sum.checked_add(sz).ok_or_else(|| {
            PatchError::CorruptOrChecksum("size list sum overflow".to_string())
        })?;
        out.push(sz);
    }
    if sum != expected_sum {
        return Err(PatchError::CorruptOrChecksum(format!(
            "size list sum {sum} != expected {expected_sum}"
        )));
    }
    Ok(out)
}

struct TailData {
    old_ref_sizes: Option<Vec<u64>>,
    new_ref_sizes: Vec<u64>,
    same_file_pairs: Vec<SameFilePair>,
    new_execute_list: Vec<usize>,
}

fn parse_standard_tail(header: &Hdiff19Header, tail: &[u8]) -> Result<TailData, PatchError> {
    let mut cur = Cursor::new(tail);
    let new_ref_sizes = read_size_list(&mut cur, header.new_ref_file_count, header.saved_new_ref_size)?;
    let same_file_pairs = read_same_pair_list(
        &mut cur,
        header.same_file_pair_count,
        header.new_path_count,
        header.old_path_count,
    )?;
    let new_execute_list = read_inc_list(&mut cur, header.new_execute_count, header.new_path_count)?;
    let remaining = (tail.len() as u64).saturating_sub(cur.position());
    if remaining != header.private_reserved_data_size {
        return Err(PatchError::CorruptOrChecksum(format!(
            "standard tail trailing {remaining} != reserved {}",
            header.private_reserved_data_size
        )));
    }
    Ok(TailData {
        old_ref_sizes: None,
        new_ref_sizes,
        same_file_pairs,
        new_execute_list,
    })
}

fn parse_kuro_extended_tail(header: &Hdiff19Header, tail: &[u8]) -> Result<TailData, PatchError> {
    let mut cur = Cursor::new(tail);
    let old_ref_sizes =
        read_size_list(&mut cur, header.old_ref_file_count, header.saved_old_ref_size)?;
    let new_ref_sizes =
        read_size_list(&mut cur, header.new_ref_file_count, header.saved_new_ref_size)?;
    // Skip per-file newRef fadler64 hash varints (whole-stream fadler64 + inline MD5 verified).
    for _ in 0..header.new_ref_file_count {
        let _ = unpack_uint(&mut cur)?;
    }
    let same_file_pairs = read_same_pair_list(
        &mut cur,
        header.same_file_pair_count,
        header.new_path_count,
        header.old_path_count,
    )?;
    let new_execute_list = read_inc_list(&mut cur, header.new_execute_count, header.new_path_count)?;
    let remaining = (tail.len() as u64).saturating_sub(cur.position());
    if remaining != header.private_reserved_data_size {
        return Err(PatchError::CorruptOrChecksum(format!(
            "kuro tail trailing {remaining} != reserved {}",
            header.private_reserved_data_size
        )));
    }
    Ok(TailData {
        old_ref_sizes: Some(old_ref_sizes),
        new_ref_sizes,
        same_file_pairs,
        new_execute_list,
    })
}

fn parse_head_data(header: &Hdiff19Header, head_bytes: &[u8]) -> Result<Hdiff19DirData, PatchError> {
    let path_sum = header
        .old_path_sum_size
        .checked_add(header.new_path_sum_size)
        .ok_or_else(|| PatchError::CorruptOrChecksum("path sum overflow".to_string()))?;
    if path_sum > head_bytes.len() {
        return Err(PatchError::CorruptOrChecksum(
            "path bytes exceed headData length".to_string(),
        ));
    }

    let old_paths = parse_cstr_list(&head_bytes[..header.old_path_sum_size], header.old_path_count)?;
    let new_paths = parse_cstr_list(
        &head_bytes[header.old_path_sum_size..path_sum],
        header.new_path_count,
    )?;

    let mut cur = Cursor::new(&head_bytes[path_sum..]);
    let old_ref_list = read_inc_list(&mut cur, header.old_ref_file_count, header.old_path_count)?;
    let new_ref_list = read_inc_list(&mut cur, header.new_ref_file_count, header.new_path_count)?;

    let tail = &head_bytes[path_sum + cur.position() as usize..];
    if tail.is_empty() {
        if header.new_ref_file_count == 0
            && header.same_file_pair_count == 0
            && header.new_execute_count == 0
            && header.private_reserved_data_size == 0
        {
            return Ok(Hdiff19DirData {
                old_paths,
                new_paths,
                old_ref_list,
                new_ref_list,
                old_ref_sizes: None,
                new_ref_sizes: Vec::new(),
                same_file_pairs: Vec::new(),
                new_execute_list: Vec::new(),
            });
        }
        return Err(PatchError::CorruptOrChecksum(
            "unexpected empty headData tail".to_string(),
        ));
    }

    let parsed = match parse_standard_tail(header, tail) {
        Ok(data) => data,
        Err(_) => parse_kuro_extended_tail(header, tail)?,
    };
    Ok(Hdiff19DirData {
        old_paths,
        new_paths,
        old_ref_list,
        new_ref_list,
        old_ref_sizes: parsed.old_ref_sizes,
        new_ref_sizes: parsed.new_ref_sizes,
        same_file_pairs: parsed.same_file_pairs,
        new_execute_list: parsed.new_execute_list,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::NamedTempFile;

    use super::*;

    fn pack_uint(out: &mut Vec<u8>, val: u64) {
        let mut cont_bytes = 0usize;
        while (val >> (7 * cont_bytes)) > 0x7F {
            cont_bytes += 1;
        }
        let first_cont = if cont_bytes > 0 { 0x80 } else { 0 };
        out.push(((val >> (7 * cont_bytes)) as u8) | first_cont);
        while cont_bytes > 0 {
            cont_bytes -= 1;
            let b = ((val >> (7 * cont_bytes)) as u8) & 0x7F;
            let c = if cont_bytes > 0 { 0x80 } else { 0 };
            out.push(b | c);
        }
    }

    fn write_hdiff19_header_bytes(
        compress: &str,
        checksum: &str,
        old_path_count: u64,
        new_path_count: u64,
        head_data_size: u64,
        checksum_byte_size: u64,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(format!("HDIFF19&{compress}&{checksum}\0").as_bytes());
        pack_uint(&mut out, 1); // oldPathIsDir
        pack_uint(&mut out, 1); // newPathIsDir
        pack_uint(&mut out, old_path_count);
        pack_uint(&mut out, 0); // oldPathSumSize
        pack_uint(&mut out, new_path_count);
        pack_uint(&mut out, 0); // newPathSumSize
        for _ in 0..10 {
            pack_uint(&mut out, 0);
        }
        pack_uint(&mut out, head_data_size);
        pack_uint(&mut out, 0); // headDataCompressedSize
        pack_uint(&mut out, checksum_byte_size);
        out
    }

    #[test]
    fn hdiff19_rejects_oversized_head_and_path_counts() {
        let mut tmp_head = NamedTempFile::new().unwrap();
        tmp_head
            .write_all(&write_hdiff19_header_bytes(
                "zstd",
                "fadler64",
                0,
                0,
                MAX_HEAD_DATA_SIZE + 1,
                8,
            ))
            .unwrap();
        tmp_head.flush().unwrap();
        assert!(matches!(
            parse_hdiff19(tmp_head.path()),
            Err(PatchError::CorruptOrChecksum(_))
        ));

        let mut tmp_paths = NamedTempFile::new().unwrap();
        tmp_paths
            .write_all(&write_hdiff19_header_bytes(
                "zstd",
                "fadler64",
                MAX_PATH_COUNT,
                1,
                0,
                8,
            ))
            .unwrap();
        tmp_paths.flush().unwrap();
        assert!(matches!(
            parse_hdiff19(tmp_paths.path()),
            Err(PatchError::CorruptOrChecksum(_))
        ));
    }

    #[test]
    fn hdiff19_rejects_list_counts_exceeding_path_counts() {
        let cases: [(u64, u64, u64, u64); 4] = [
            (10_000_000_000, 0, 0, 0), // oldRefFileCount > oldPathCount
            (0, 10_000_000_000, 0, 0), // newRefFileCount > newPathCount
            (0, 0, 10_000_000_000, 0), // sameFilePairCount > newPathCount
            (0, 0, 0, 10_000_000_000), // newExecuteCount > newPathCount
        ];
        for (old_ref, new_ref, same_pair, new_exec) in cases {
            let mut out = Vec::new();
            out.extend_from_slice(b"HDIFF19&zstd&fadler64\0");
            pack_uint(&mut out, 1); // oldPathIsDir
            pack_uint(&mut out, 1); // newPathIsDir
            pack_uint(&mut out, 1); // oldPathCount
            pack_uint(&mut out, 0); // oldPathSumSize
            pack_uint(&mut out, 1); // newPathCount
            pack_uint(&mut out, 0); // newPathSumSize
            pack_uint(&mut out, old_ref);
            pack_uint(&mut out, 0); // savedOldRefSize
            pack_uint(&mut out, new_ref);
            pack_uint(&mut out, 0); // savedNewRefSize
            pack_uint(&mut out, same_pair);
            pack_uint(&mut out, 0); // sameFileSize
            pack_uint(&mut out, new_exec);
            pack_uint(&mut out, 0); // privateReservedDataSize
            pack_uint(&mut out, 0); // privateExternDataSize
            pack_uint(&mut out, 0); // externDataSize
            pack_uint(&mut out, 0); // headDataSize
            pack_uint(&mut out, 0); // headDataCompressedSize
            pack_uint(&mut out, 8); // checksumByteSize

            let mut tmp = NamedTempFile::new().unwrap();
            tmp.write_all(&out).unwrap();
            tmp.flush().unwrap();
            assert!(
                matches!(parse_hdiff19(tmp.path()), Err(PatchError::CorruptOrChecksum(_))),
                "expected CorruptOrChecksum for case ({old_ref}, {new_ref}, {same_pair}, {new_exec})"
            );
        }
    }

    #[test]
    fn hdiff19_rejects_unsupported_magic_or_checksum() {
        let mut tmp_magic = NamedTempFile::new().unwrap();
        tmp_magic.write_all(b"HDIFFSF20&zstd&fadler64\0").unwrap();
        tmp_magic.flush().unwrap();
        assert!(matches!(
            parse_hdiff19(tmp_magic.path()),
            Err(PatchError::UnsupportedFormat(_))
        ));

        let mut tmp_comp = NamedTempFile::new().unwrap();
        tmp_comp.write_all(b"HDIFF19&bz2&fadler64\0").unwrap();
        tmp_comp.flush().unwrap();
        assert!(matches!(
            parse_hdiff19(tmp_comp.path()),
            Err(PatchError::UnsupportedFormat(_))
        ));

        let mut tmp_cs = NamedTempFile::new().unwrap();
        tmp_cs.write_all(b"HDIFF19&zstd&crc32\0").unwrap();
        tmp_cs.flush().unwrap();
        assert!(matches!(
            parse_hdiff19(tmp_cs.path()),
            Err(PatchError::UnsupportedFormat(_))
        ));
    }
}
