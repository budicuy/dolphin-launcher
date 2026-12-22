//! Embedded `#![no_std]` Win32 PE bridge for launching Arknights: Endfield under Proton.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use dolphin_domain::BackendError;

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
        .get_or_init(|| crate::sha256_hex(BRIDGE_EXE_BYTES))
        .as_str()
}

/// Checks whether `<dir>/dolphin-endfield-bridge.exe` is a regular file whose size and SHA-256
/// match `BRIDGE_EXE_BYTES`.
pub fn is_bridge_exe_valid(dir: &Path) -> bool {
    crate::is_bridge_exe_valid_bytes(dir, BRIDGE_EXE_NAME, BRIDGE_EXE_BYTES, bridge_exe_sha256())
}

/// Ensures `<dir>/dolphin-endfield-bridge.exe` is materialized atomically on disk.
/// Returns `Ok((path, false))` if already valid, or `Ok((path, true))` if written/repaired.
pub fn materialize_bridge_exe(dir: &Path) -> Result<(PathBuf, bool), BackendError> {
    crate::materialize_bridge_exe_bytes(dir, BRIDGE_EXE_NAME, BRIDGE_EXE_BYTES, bridge_exe_sha256())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cmdline;
    use crate::test_helpers::{
        assert_materialize_recovers_from_corruption, assert_valid_x86_64_pe,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn from_wide(w: &[u16]) -> String {
        String::from_utf16_lossy(w)
    }

    #[test]
    fn embedded_bridge_is_valid_x86_64_pe() {
        assert_valid_x86_64_pe(BRIDGE_EXE_BYTES, bridge_exe_size(), bridge_exe_sha256());
    }

    #[test]
    fn materialize_bridge_exe_writes_skips_and_recovers_from_corruption() {
        assert_materialize_recovers_from_corruption(
            BRIDGE_EXE_NAME,
            BRIDGE_EXE_BYTES,
            is_bridge_exe_valid,
            materialize_bridge_exe,
        );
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
            from_wide(cmdline::parent_dir_slice(&to_wide(
                r"z:\My Games\Endfield.exe"
            ))),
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
