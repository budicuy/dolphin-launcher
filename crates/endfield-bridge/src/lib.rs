//! Embedded `#![no_std]` Win32 PE bridge for launching Arknights: Endfield under Proton.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use dolphin_domain::BackendError;
use sha2::{Digest, Sha256};

/// File name of the materialized Win32 bridge executable.
pub const BRIDGE_EXE_NAME: &str = "dolphin-endfield-bridge.exe";

/// Embedded `#![no_std]` Win32 PE binary built at compile time by `build.rs`.
pub const BRIDGE_EXE_BYTES: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/dolphin-endfield-bridge.exe"));

/// Exact byte length of `BRIDGE_EXE_BYTES`.
pub const fn bridge_exe_size() -> u64 {
    BRIDGE_EXE_BYTES.len() as u64
}

/// 64-character lowercase hex SHA-256 of `BRIDGE_EXE_BYTES` (cached via `OnceLock`).
pub fn bridge_exe_sha256() -> &'static str {
    static SHA256: OnceLock<String> = OnceLock::new();
    SHA256
        .get_or_init(|| hex::encode(Sha256::digest(BRIDGE_EXE_BYTES)))
        .as_str()
}

/// Checks whether `<dir>/dolphin-endfield-bridge.exe` is a regular file whose size and SHA-256
/// match `BRIDGE_EXE_BYTES`.
pub fn is_bridge_exe_valid(dir: &Path) -> bool {
    let path = dir.join(BRIDGE_EXE_NAME);
    let Ok(meta) = std::fs::metadata(&path) else {
        return false;
    };
    if !meta.is_file() || meta.len() != bridge_exe_size() {
        return false;
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    hex::encode(Sha256::digest(&bytes)) == bridge_exe_sha256()
}

/// Ensures `<dir>/dolphin-endfield-bridge.exe` is materialized atomically on disk.
/// Returns `Ok((path, false))` if already valid, or `Ok((path, true))` if written/repaired.
pub fn materialize_bridge_exe(dir: &Path) -> Result<(PathBuf, bool), BackendError> {
    let path = dir.join(BRIDGE_EXE_NAME);
    if is_bridge_exe_valid(dir) {
        return Ok((path, false));
    }
    dolphin_storage::atomic_write_bytes(&path, BRIDGE_EXE_BYTES).map_err(|err| {
        BackendError::Io(format!(
            "Failed to materialize {} at {}: {err}",
            BRIDGE_EXE_NAME,
            path.display()
        ))
    })?;
    Ok((path, true))
}

#[cfg(test)]
#[path = "../win32/cmdline.rs"]
mod cmdline;

#[cfg(test)]
mod tests {
    use super::*;

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn from_wide(w: &[u16]) -> String {
        String::from_utf16_lossy(w)
    }

    #[test]
    fn embedded_bridge_is_valid_x86_64_pe() {
        assert!(!BRIDGE_EXE_BYTES.is_empty());
        assert_eq!(bridge_exe_size(), BRIDGE_EXE_BYTES.len() as u64);
        assert!(BRIDGE_EXE_BYTES.len() >= 0x40);
        assert_eq!(&BRIDGE_EXE_BYTES[0..2], b"MZ");

        let e_lfanew = u32::from_le_bytes([
            BRIDGE_EXE_BYTES[0x3c],
            BRIDGE_EXE_BYTES[0x3d],
            BRIDGE_EXE_BYTES[0x3e],
            BRIDGE_EXE_BYTES[0x3f],
        ]) as usize;

        assert!(e_lfanew + 6 <= BRIDGE_EXE_BYTES.len());
        assert_eq!(&BRIDGE_EXE_BYTES[e_lfanew..e_lfanew + 4], b"PE\0\0");

        let machine = u16::from_le_bytes([
            BRIDGE_EXE_BYTES[e_lfanew + 4],
            BRIDGE_EXE_BYTES[e_lfanew + 5],
        ]);
        assert_eq!(machine, 0x8664, "PE machine must be IMAGE_FILE_MACHINE_AMD64");

        let sha = bridge_exe_sha256();
        assert_eq!(sha.len(), 64);
        assert!(
            sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
            "SHA-256 must be lowercase hex, got {sha}"
        );
    }

    #[test]
    fn materialize_bridge_exe_writes_skips_and_recovers_from_corruption() {
        let tmp = tempfile::tempdir().expect("create tempdir");
        let dir = tmp.path();

        assert!(!is_bridge_exe_valid(dir));

        let (path1, written1) = materialize_bridge_exe(dir).expect("first materialize");
        assert!(written1);
        assert_eq!(path1, dir.join(BRIDGE_EXE_NAME));
        assert!(is_bridge_exe_valid(dir));
        assert_eq!(std::fs::read(&path1).unwrap(), BRIDGE_EXE_BYTES);

        let (path2, written2) = materialize_bridge_exe(dir).expect("second materialize");
        assert!(!written2);
        assert_eq!(path2, path1);

        // Corrupt 1 byte on disk (same file size).
        let mut corrupted = std::fs::read(&path1).unwrap();
        corrupted[0] ^= 0xFF;
        std::fs::write(&path1, &corrupted).unwrap();
        assert!(!is_bridge_exe_valid(dir));

        let (path3, written3) = materialize_bridge_exe(dir).expect("third materialize");
        assert!(written3);
        assert_eq!(path3, path1);
        assert!(is_bridge_exe_valid(dir));
        assert_eq!(std::fs::read(&path3).unwrap(), BRIDGE_EXE_BYTES);
    }

    #[test]
    fn cmdline_parser_handles_quoted_paths_escapes_and_separator() {
        let raw = to_wide(
            r#"bridge.exe --parent "z:\My Games\Games.exe" --game "z:\a\"b\\Endfield.exe" -- -popupwindow --parent evil.exe"#,
        );
        let mut parser = cmdline::Win32CmdParser::new(&raw);
        let mut buf: cmdline::WideBuf<256> = cmdline::WideBuf::new();

        let mut args = Vec::new();
        while parser.next_arg(&mut buf).expect("parse arg") {
            args.push(from_wide(buf.as_slice()));
        }

        assert_eq!(
            args,
            vec![
                "bridge.exe",
                "--parent",
                r"z:\My Games\Games.exe",
                "--game",
                r#"z:\a"b\\Endfield.exe"#,
                "--",
                "-popupwindow",
                "--parent",
                "evil.exe",
            ]
        );
        assert_eq!(cmdline::ERR_BAD_ARGS, 2);
    }

    #[test]
    fn wide_buf_push_quoted_arg_roundtrips_and_guards_overflow() {
        let samples = [
            "simple",
            r"z:\My Games\Endfield.exe",
            r#"arg with "quotes" and \trailing\"#,
            "",
        ];

        let mut line: cmdline::WideBuf<512> = cmdline::WideBuf::new();
        for (i, sample) in samples.iter().enumerate() {
            if i > 0 {
                line.push(u16::from(b' ')).unwrap();
            }
            line.push_quoted_arg(&to_wide(sample)).unwrap();
        }
        assert!(!line.is_empty());
        assert_eq!(line.len(), line.as_slice().len());
        assert!(!line.as_ptr().is_null());
        assert!(!line.as_mut_ptr().is_null());

        let mut parser = cmdline::Win32CmdParser::new(line.as_slice());
        let mut scratch: cmdline::WideBuf<256> = cmdline::WideBuf::new();
        let mut parsed = Vec::new();
        while parser.next_arg(&mut scratch).unwrap() {
            parsed.push(from_wide(scratch.as_slice()));
        }
        assert_eq!(parsed, samples);

        // Overflow guard: capacity 4 holds at most 3 UTF-16 code units + NUL.
        let mut tiny: cmdline::WideBuf<4> = cmdline::WideBuf::new();
        assert_eq!(tiny.push_ascii("abc"), Ok(()));
        assert_eq!(tiny.push(u16::from(b'd')), Err(cmdline::ERR_BUFFER_OVERFLOW));

        // wide_eq_ascii & parent_dir_slice checks.
        assert!(cmdline::wide_eq_ascii(&to_wide("--parent"), "--parent"));
        assert!(!cmdline::wide_eq_ascii(&to_wide("--parent"), "--game"));
        assert_eq!(
            from_wide(cmdline::parent_dir_slice(&to_wide(r"z:\My Games\Endfield.exe"))),
            r"z:\My Games"
        );
        assert_eq!(
            from_wide(cmdline::parent_dir_slice(&to_wide(r"z:\Games.exe"))),
            r"z:\"
        );
        assert_eq!(
            from_wide(cmdline::parent_dir_slice(&to_wide("Endfield.exe"))),
            ""
        );
    }
}
