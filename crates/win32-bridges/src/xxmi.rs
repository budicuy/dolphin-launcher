//! Embedded `#![no_std]` Win32 PE64 Single-Session GUI Wrapper for `3dmloader.dll` under Wine/Proton.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use dolphin_domain::BackendError;

/// File name of the materialized Win32 XXMI wrapper executable.
/// Must match `loader = XXMI Launcher.exe` in official `d3dx.ini` packages so `d3d11.dll`'s
/// `DllMain` permits `3dmloader.dll::HookLibrary` to load it cleanly.
pub const BRIDGE_EXE_NAME: &str = "XXMI Launcher.exe";

/// Embedded `#![no_std]` Win32 PE binary built at compile time by `build.rs`.
pub const BRIDGE_EXE_BYTES: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/dolphin-xxmi-bridge.exe"));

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

/// Checks whether `<dir>/XXMI Launcher.exe` is a regular file whose size and SHA-256 match.
pub fn is_bridge_exe_valid(dir: &Path) -> bool {
    crate::is_bridge_exe_valid_bytes(dir, BRIDGE_EXE_NAME, BRIDGE_EXE_BYTES, bridge_exe_sha256())
}

/// Ensures `<dir>/XXMI Launcher.exe` is materialized atomically on disk.
/// Returns `Ok((path, false))` if already valid, or `Ok((path, true))` if written/repaired.
pub fn materialize_bridge_exe(dir: &Path) -> Result<(PathBuf, bool), BackendError> {
    crate::materialize_bridge_exe_bytes(dir, BRIDGE_EXE_NAME, BRIDGE_EXE_BYTES, bridge_exe_sha256())
}

/// Injection strategy used by `XXMI Launcher.exe` inside the game's Proton session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XxmiInjectionMode {
    /// Global `WH_CBT` hook (`3dmloader.dll::HookLibrary`) with hidden Win32 message loop.
    /// Used for ZZZ, HSR, Genshin, HI3, and Wuthering Waves.
    CbtHook,
    /// `3dmloader.dll::Inject` targeting `--target` PID via `CreateToolhelp32Snapshot`.
    /// Used for Arknights: Endfield (where `WH_CBT` does not latch onto `Endfield.exe`).
    RemoteInject,
}

/// Parameters required to invoke `XXMI Launcher.exe` as a Single-Session GUI Wrapper
/// inside `proton waitforexitandrun`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XxmiWrapperParams {
    pub wine_pkg_dir: String,
    pub wine_loader_dll: String,
    pub wine_d3d11_dll: String,
    pub target_exe: String,
    pub wine_game_exe: String,
    pub wine_game_dir: String,
    pub game_args: Vec<String>,
    pub injection_mode: XxmiInjectionMode,
    pub timeout_secs: u32,
}

/// Validates parameters and formats CLI arguments for `XXMI Launcher.exe`.
pub fn build_wrapper_args(params: &XxmiWrapperParams) -> Result<Vec<String>, BackendError> {
    let pkg_dir = params.wine_pkg_dir.trim();
    let loader = params.wine_loader_dll.trim();
    let dll = params.wine_d3d11_dll.trim();
    let target = params.target_exe.trim();
    let game_exe = params.wine_game_exe.trim();
    let game_dir = params.wine_game_dir.trim();

    if pkg_dir.is_empty() {
        return Err(BackendError::Validation(
            "XXMI package Wine directory cannot be empty".into(),
        ));
    }
    if loader.is_empty() {
        return Err(BackendError::Validation(
            "XXMI 3dmloader.dll Wine path cannot be empty".into(),
        ));
    }
    if dll.is_empty() {
        return Err(BackendError::Validation(
            "XXMI d3d11.dll Wine path cannot be empty".into(),
        ));
    }
    if target.is_empty() {
        return Err(BackendError::Validation(
            "XXMI target executable filename cannot be empty".into(),
        ));
    }
    if game_exe.is_empty() {
        return Err(BackendError::Validation(
            "XXMI game executable Wine path cannot be empty".into(),
        ));
    }
    if game_dir.is_empty() {
        return Err(BackendError::Validation(
            "XXMI game working directory Wine path cannot be empty".into(),
        ));
    }

    let timeout = params.timeout_secs.clamp(5, 600);
    let mut args = vec![
        "--pkg-dir".into(),
        pkg_dir.to_string(),
        "--loader".into(),
        loader.to_string(),
        "--dll".into(),
        dll.to_string(),
        "--target".into(),
        target.to_string(),
        "--game-exe".into(),
        game_exe.to_string(),
        "--game-dir".into(),
        game_dir.to_string(),
        "--timeout".into(),
        timeout.to_string(),
    ];
    if params.injection_mode == XxmiInjectionMode::RemoteInject {
        args.push("--use-inject".into());
    }
    if !params.game_args.is_empty() {
        args.push("--".into());
        args.extend(params.game_args.iter().cloned());
    }
    Ok(args)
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
    fn build_wrapper_args_formats_cbt_and_remote_inject_modes() {
        let cbt = build_wrapper_args(&XxmiWrapperParams {
            wine_pkg_dir: r"Z:\xxmi\packages\zzmi".into(),
            wine_loader_dll: r"Z:\xxmi\libs\3dmloader.dll".into(),
            wine_d3d11_dll: r"Z:\xxmi\packages\zzmi\d3d11.dll".into(),
            target_exe: "ZenlessZoneZero.exe".into(),
            wine_game_exe: r"Z:\games\zzz\ZenlessZoneZero.exe".into(),
            wine_game_dir: r"Z:\games\zzz".into(),
            game_args: vec![],
            injection_mode: XxmiInjectionMode::CbtHook,
            timeout_secs: 60,
        })
        .expect("valid cbt args");

        assert!(!cbt.iter().any(|a| a == "--use-inject"));
        assert!(!cbt.iter().any(|a| a == "--"));

        let inject = build_wrapper_args(&XxmiWrapperParams {
            wine_pkg_dir: r"Z:\xxmi\packages\efmi".into(),
            wine_loader_dll: r"Z:\xxmi\libs\3dmloader.dll".into(),
            wine_d3d11_dll: r"Z:\xxmi\packages\efmi\3dmigoto.dll".into(),
            target_exe: "Endfield.exe".into(),
            wine_game_exe: r"Z:\runtime\dolphin-endfield-bridge.exe".into(),
            wine_game_dir: r"Z:\games\endfield".into(),
            game_args: vec![
                "--parent".into(),
                r"Z:\runtime\Games.exe".into(),
                "--".into(),
                "-force-d3d11".into(),
            ],
            injection_mode: XxmiInjectionMode::RemoteInject,
            timeout_secs: 60,
        })
        .expect("valid inject args");

        assert!(inject.iter().any(|a| a == "--use-inject"));
        let delim = inject.iter().position(|a| a == "--").expect("delimiter");
        assert_eq!(
            &inject[delim + 1..],
            &["--parent", r"Z:\runtime\Games.exe", "--", "-force-d3d11"]
        );
    }

    #[test]
    fn cmdline_parser_parses_quoted_wine_paths_with_spaces() {
        let raw = to_wide(
            r#""XXMI Launcher.exe" --pkg-dir "Z:\home\my user\xxmi\packages\gimi" --target GenshinImpact.exe -- -dx11"#,
        );
        let mut parser = cmdline::Win32CmdParser::new(&raw);
        let mut buf: cmdline::WideBuf<256> = cmdline::WideBuf::new();
        let mut parsed = Vec::new();
        while parser.next_arg(&mut buf).expect("parse") {
            parsed.push(from_wide(buf.as_slice()));
        }
        assert_eq!(
            parsed,
            vec![
                "XXMI Launcher.exe",
                "--pkg-dir",
                r"Z:\home\my user\xxmi\packages\gimi",
                "--target",
                "GenshinImpact.exe",
                "--",
                "-dx11",
            ]
        );
        assert_eq!(cmdline::parse_wide_u32(&to_wide("45")), Some(45));
        assert_eq!(cmdline::parse_wide_u32(&to_wide("abc")), None);
    }
}
