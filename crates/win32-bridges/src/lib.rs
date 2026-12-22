//! Consolidated embedded `#![no_std]` Win32 PE64 bridges for Proton-hosted games and tools.
//!
//! Each bridge is gated by a Cargo feature (`endfield`, `silver-palace`, `xxmi`) so consumers
//! only build the embedded `.exe` binaries and pull optional dependencies they actually need.

#[cfg(any(feature = "endfield", feature = "silver-palace", feature = "xxmi"))]
use std::path::{Path, PathBuf};

#[cfg(any(feature = "endfield", feature = "silver-palace", feature = "xxmi"))]
use dolphin_domain::BackendError;
#[cfg(any(feature = "endfield", feature = "silver-palace", feature = "xxmi"))]
use sha2::{Digest, Sha256};

#[cfg(feature = "endfield")]
pub mod endfield;
#[cfg(feature = "silver-palace")]
pub mod silver_palace;
#[cfg(feature = "xxmi")]
pub mod xxmi;

/// Computes the 64-character lowercase hex SHA-256 digest of `bytes`.
#[cfg(any(feature = "endfield", feature = "silver-palace", feature = "xxmi"))]
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Checks whether `<dir>/<exe_name>` is a regular file whose byte length and SHA-256 match
/// `expected_bytes` / `expected_sha256`.
#[cfg(any(feature = "endfield", feature = "silver-palace", feature = "xxmi"))]
pub(crate) fn is_bridge_exe_valid_bytes(
    dir: &Path,
    exe_name: &str,
    expected_bytes: &[u8],
    expected_sha256: &str,
) -> bool {
    let path = dir.join(exe_name);
    let Ok(meta) = std::fs::metadata(&path) else {
        return false;
    };
    if !meta.is_file() || meta.len() != expected_bytes.len() as u64 {
        return false;
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    sha256_hex(&bytes) == expected_sha256
}

/// Ensures `<dir>/<exe_name>` is materialized atomically on disk.
/// Returns `Ok((path, false))` if already valid, or `Ok((path, true))` if written/repaired.
#[cfg(any(feature = "endfield", feature = "silver-palace", feature = "xxmi"))]
pub(crate) fn materialize_bridge_exe_bytes(
    dir: &Path,
    exe_name: &str,
    expected_bytes: &[u8],
    expected_sha256: &str,
) -> Result<(PathBuf, bool), BackendError> {
    let path = dir.join(exe_name);
    if is_bridge_exe_valid_bytes(dir, exe_name, expected_bytes, expected_sha256) {
        return Ok((path, false));
    }
    dolphin_storage::atomic_write_bytes(&path, expected_bytes).map_err(|err| {
        BackendError::Io(format!(
            "Failed to materialize {exe_name} at {}: {err}",
            path.display()
        ))
    })?;
    Ok((path, true))
}

#[cfg(test)]
#[path = "../win32/common/cmdline.rs"]
pub(crate) mod cmdline;

#[cfg(test)]
pub(crate) mod test_helpers {
    use std::path::{Path, PathBuf};

    use dolphin_domain::BackendError;

    pub fn assert_valid_x86_64_pe(bytes: &[u8], reported_size: u64, sha: &str) {
        assert!(!bytes.is_empty());
        assert_eq!(reported_size, bytes.len() as u64);
        assert!(bytes.len() >= 0x40);
        assert_eq!(&bytes[0..2], b"MZ");

        let e_lfanew = u32::from_le_bytes([bytes[0x3c], bytes[0x3d], bytes[0x3e], bytes[0x3f]])
            as usize;
        assert!(e_lfanew + 6 <= bytes.len());
        assert_eq!(&bytes[e_lfanew..e_lfanew + 4], b"PE\0\0");

        let machine = u16::from_le_bytes([bytes[e_lfanew + 4], bytes[e_lfanew + 5]]);
        assert_eq!(machine, 0x8664, "PE machine must be IMAGE_FILE_MACHINE_AMD64");

        assert_eq!(sha.len(), 64);
        assert!(
            sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
            "SHA-256 must be lowercase hex, got {sha}"
        );
    }

    pub fn assert_materialize_recovers_from_corruption(
        exe_name: &str,
        expected_bytes: &[u8],
        is_valid: impl Fn(&Path) -> bool,
        materialize: impl Fn(&Path) -> Result<(PathBuf, bool), BackendError>,
    ) {
        let tmp = tempfile::tempdir().expect("create tempdir");
        let dir = tmp.path();

        assert!(!is_valid(dir));

        let (path1, written1) = materialize(dir).expect("first materialize");
        assert!(written1);
        assert_eq!(path1, dir.join(exe_name));
        assert!(is_valid(dir));
        assert_eq!(std::fs::read(&path1).unwrap(), expected_bytes);

        let (path2, written2) = materialize(dir).expect("second materialize");
        assert!(!written2);
        assert_eq!(path2, path1);

        // Corrupt 1 byte on disk (same file size).
        let mut corrupted = std::fs::read(&path1).unwrap();
        corrupted[0] ^= 0xFF;
        std::fs::write(&path1, &corrupted).unwrap();
        assert!(!is_valid(dir));

        let (path3, written3) = materialize(dir).expect("third materialize");
        assert!(written3);
        assert_eq!(path3, path1);
        assert!(is_valid(dir));
        assert_eq!(std::fs::read(&path3).unwrap(), expected_bytes);
    }
}
