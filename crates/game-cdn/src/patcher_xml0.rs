use std::io::{Read, Write};

use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
use dolphin_domain::BackendError;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};

const MAGIC: &[u8; 12] = b"PatcherXML0\0";

/// Maximum accepted decompressed `PatcherXML0` payload size (16 MiB).
/// Bounds both header-driven pre-allocation and streaming zlib expansion against bombs.
pub const MAX_PATCHER_XML0_BYTES: usize = 16 * 1024 * 1024;

fn pad16(input: &str, pad_byte: u8) -> [u8; 16] {
    let mut buf = [pad_byte; 16];
    let bytes = input.as_bytes();
    let len = bytes.len().min(16);
    buf[..len].copy_from_slice(&bytes[..len]);
    buf
}

fn derive_key_iv(app_id: &str) -> ([u8; 16], [u8; 16]) {
    let key = pad16(&format!("{app_id}@Patcher"), b'0');
    let iv = pad16("PatcherSDK", b'0');
    (key, iv)
}

/// Decrypt and zlib-decompress a `PatcherXML0` payload.
pub fn decrypt_patcher_xml0(raw: &[u8], app_id: &str) -> Result<Vec<u8>, BackendError> {
    if raw.len() < 16 {
        return Err(BackendError::Validation(
            "PatcherXML0 payload too short (< 16 bytes)".to_string(),
        ));
    }
    if &raw[..12] != MAGIC {
        return Err(BackendError::Validation(
            "Invalid PatcherXML0 magic header".to_string(),
        ));
    }

    let expected_len = u32::from_le_bytes(
        raw[12..16]
            .try_into()
            .map_err(|_| BackendError::Validation("Invalid PatcherXML0 length header".to_string()))?,
    ) as usize;
    if expected_len > MAX_PATCHER_XML0_BYTES {
        return Err(BackendError::Validation(format!(
            "PatcherXML0 declared length {expected_len} exceeds max {MAX_PATCHER_XML0_BYTES} bytes"
        )));
    }

    let (key, iv) = derive_key_iv(app_id);
    let decryptor = cbc::Decryptor::<aes::Aes128>::new_from_slices(&key, &iv)
        .map_err(|e| BackendError::Validation(format!("Invalid AES key/IV: {e}")))?;

    let mut buf = raw[16..].to_vec();
    let decrypted = decryptor
        .decrypt_padded_mut::<Pkcs7>(&mut buf)
        .map_err(|e| BackendError::Validation(format!("PatcherXML0 AES decryption failed: {e}")))?;

    // Cap the decompressed byte stream independently of the untrusted header length so a
    // crafted zlib bomb cannot exhaust memory even if the header declares a tiny size.
    let mut decoder = ZlibDecoder::new(decrypted).take((MAX_PATCHER_XML0_BYTES + 1) as u64);
    let mut decompressed = Vec::with_capacity(expected_len.min(MAX_PATCHER_XML0_BYTES));
    decoder
        .read_to_end(&mut decompressed)
        .map_err(|e| BackendError::Validation(format!("PatcherXML0 zlib decode failed: {e}")))?;
    if decompressed.len() > MAX_PATCHER_XML0_BYTES {
        return Err(BackendError::Validation(format!(
            "PatcherXML0 decompressed payload exceeds max {MAX_PATCHER_XML0_BYTES} bytes"
        )));
    }

    if decompressed.len() != expected_len {
        return Err(BackendError::Validation(format!(
            "PatcherXML0 decompressed length mismatch: expected {expected_len}, got {}",
            decompressed.len()
        )));
    }

    Ok(decompressed)
}

/// Zlib-compress and AES-128-CBC encrypt a payload into `PatcherXML0` format.
pub fn encrypt_patcher_xml0(plain: &[u8], app_id: &str) -> Result<Vec<u8>, BackendError> {
    let expected_len: u32 = plain.len().try_into().map_err(|_| {
        BackendError::Validation("PatcherXML0 input exceeds u32 length".to_string())
    })?;

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(plain)
        .map_err(|e| BackendError::Validation(format!("PatcherXML0 zlib encode failed: {e}")))?;
    let compressed = encoder
        .finish()
        .map_err(|e| BackendError::Validation(format!("PatcherXML0 zlib finish failed: {e}")))?;

    let (key, iv) = derive_key_iv(app_id);
    let encryptor = cbc::Encryptor::<aes::Aes128>::new_from_slices(&key, &iv)
        .map_err(|e| BackendError::Validation(format!("Invalid AES key/IV: {e}")))?;
    let mut buf = vec![0u8; compressed.len() + 16];
    buf[..compressed.len()].copy_from_slice(&compressed);
    let encrypted = encryptor
        .encrypt_padded_mut::<Pkcs7>(&mut buf, compressed.len())
        .map_err(|e| BackendError::Validation(format!("PatcherXML0 AES encryption failed: {e}")))?;

    let mut out = Vec::with_capacity(16 + encrypted.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&expected_len.to_le_bytes());
    out.extend_from_slice(encrypted);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_encrypt_decrypt() {
        let xml = br#"<ResList><Res filename="a.pak" filesize="123" md5="abc"/></ResList>"#;
        let encrypted = encrypt_patcher_xml0(xml, "3000001").expect("encrypt");
        let decrypted = decrypt_patcher_xml0(&encrypted, "3000001").expect("decrypt");
        assert_eq!(decrypted, xml);
    }

    #[test]
    fn rejects_bad_magic_and_truncated() {
        assert!(decrypt_patcher_xml0(b"short", "3000001").is_err());
        let mut bad = vec![0u8; 32];
        bad[..12].copy_from_slice(b"WrongMagic00");
        assert!(decrypt_patcher_xml0(&bad, "3000001").is_err());
    }

    #[test]
    fn decrypt_patcher_xml0_rejects_oversized_expected_len() {
        let mut encrypted = encrypt_patcher_xml0(b"<ok/>", "3000001").expect("encrypt");
        // Tamper the 4-byte LE expected length header to u32::MAX (must fail without OOM).
        encrypted[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decrypt_patcher_xml0(&encrypted, "3000001").is_err());
    }

    #[test]
    fn decrypt_patcher_xml0_rejects_zlib_bomb() {
        let huge = vec![0u8; MAX_PATCHER_XML0_BYTES + 1024];
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(&huge).expect("write zeros");
        let compressed = encoder.finish().expect("finish zlib");

        let (key, iv) = derive_key_iv("3000001");
        let encryptor = cbc::Encryptor::<aes::Aes128>::new_from_slices(&key, &iv).unwrap();
        let mut buf = vec![0u8; compressed.len() + 16];
        buf[..compressed.len()].copy_from_slice(&compressed);
        let encrypted = encryptor
            .encrypt_padded_mut::<Pkcs7>(&mut buf, compressed.len())
            .expect("encrypt bomb");

        let mut payload = Vec::with_capacity(16 + encrypted.len());
        payload.extend_from_slice(MAGIC);
        // Lie in header claiming small payload so only the zlib decoder cap catches the bomb.
        payload.extend_from_slice(&16u32.to_le_bytes());
        payload.extend_from_slice(encrypted);
        assert!(decrypt_patcher_xml0(&payload, "3000001").is_err());
    }
}
