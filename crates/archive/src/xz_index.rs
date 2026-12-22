use std::io::{Read, Seek, SeekFrom};

use crate::MAX_XZ_INFLIGHT_RAM_BYTES;

const XZ_FOOTER_LEN: u64 = 12;
const XZ_FOOTER_MAGIC: [u8; 2] = *b"YZ";
const XZ_INDEX_INDICATOR: u8 = 0x00;

/// Pre-scans a single-stream `.xz` file's Stream Footer and backward Index to estimate
/// the maximum number of parallel `XzReaderMt` worker threads that fit within
/// `MAX_XZ_INFLIGHT_RAM_BYTES`.
///
/// Returns `None` on multi-stream archives, corrupt/truncated footers or indices,
/// single-block streams (`block_count <= 1`), or when fewer than 2 workers fit in the
/// RAM budget. Callers should fall back to streaming `lzma_rust2::XzReader`.
pub(crate) fn compute_xz_mt_workers<R: Read + Seek>(reader: &mut R) -> Option<usize> {
    let file_len = reader.seek(SeekFrom::End(0)).ok()?;
    if file_len < XZ_FOOTER_LEN + 4 {
        return None;
    }

    let mut footer = [0u8; XZ_FOOTER_LEN as usize];
    reader.seek(SeekFrom::Start(file_len - XZ_FOOTER_LEN)).ok()?;
    reader.read_exact(&mut footer).ok()?;

    if footer[10..12] != XZ_FOOTER_MAGIC {
        return None;
    }

    let stored_crc = u32::from_le_bytes([footer[0], footer[1], footer[2], footer[3]]);
    if crc32(&footer[4..10]) != stored_crc {
        return None;
    }

    let backward_size_raw = u32::from_le_bytes([footer[4], footer[5], footer[6], footer[7]]);
    let backward_size = (u64::from(backward_size_raw).checked_add(1)?).checked_mul(4)?;
    if backward_size < 8 || backward_size > file_len - XZ_FOOTER_LEN {
        return None;
    }

    let index_start = file_len - XZ_FOOTER_LEN - backward_size;
    // Cap index read to avoid allocating wildly on malformed files (16 MiB is huge for an XZ index).
    if backward_size > 16 * 1024 * 1024 {
        return None;
    }

    let mut index_buf = vec![0u8; backward_size as usize];
    reader.seek(SeekFrom::Start(index_start)).ok()?;
    reader.read_exact(&mut index_buf).ok()?;

    if index_buf[0] != XZ_INDEX_INDICATOR {
        return None;
    }

    let payload_len = index_buf.len().checked_sub(4)?;
    let expected_index_crc = u32::from_le_bytes([
        index_buf[payload_len],
        index_buf[payload_len + 1],
        index_buf[payload_len + 2],
        index_buf[payload_len + 3],
    ]);
    if crc32(&index_buf[..payload_len]) != expected_index_crc {
        return None;
    }

    let mut pos = 1usize;
    let payload = &index_buf[..payload_len];
    let block_count = decode_vli(payload, &mut pos)?;
    if block_count <= 1 {
        return None;
    }

    let mut max_unpadded: u64 = 0;
    let mut max_uncompressed: u64 = 0;
    for _ in 0..block_count {
        let unpadded = decode_vli(payload, &mut pos)?;
        let uncompressed = decode_vli(payload, &mut pos)?;
        if unpadded == 0 {
            return None;
        }
        max_unpadded = max_unpadded.max(unpadded);
        max_uncompressed = max_uncompressed.max(uncompressed);
    }

    // Padding bytes before CRC32 must be 0..=3 zero bytes.
    let remaining = payload.len().checked_sub(pos)?;
    if remaining > 3 || payload[pos..].iter().any(|&b| b != 0) {
        return None;
    }

    let per_worker_bytes = (max_unpadded.saturating_add(max_uncompressed)).saturating_mul(2);
    let budget_workers = MAX_XZ_INFLIGHT_RAM_BYTES / per_worker_bytes.max(1);
    if budget_workers < 2 {
        return None;
    }

    usize::try_from(budget_workers).ok()
}

/// Decodes an XZ variable-length integer (up to 9 bytes, 63-bit value).
fn decode_vli(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut value: u64 = 0;
    for i in 0..9 {
        let byte = *buf.get(*pos)?;
        *pos += 1;
        value |= u64::from(byte & 0x7F) << (i * 7);
        if (byte & 0x80) == 0 {
            if i > 0 && byte == 0 {
                // Non-minimal encoding.
                return None;
            }
            return Some(value);
        }
    }
    None
}

/// Standard IEEE 802.3 CRC32 used by the `.xz` container format.
pub(crate) fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}
