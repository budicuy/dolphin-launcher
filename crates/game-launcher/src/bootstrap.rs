//! Dolphin Proton root resolution, validation, and game prefix bootstrap.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use tokio::io::AsyncBufReadExt;

use dolphin_domain::{BackendError, NativeProtonStatus, ProtonHealth};
use dolphin_storage::{LinuxDirs, atomic_write_bytes};
use dolphin_wine_prefix::resolve_effective_wineprefix;

use crate::spawn::{LogTailBuffer, send_signal_to_targets};

const SYSTEM_DOLPHIN_PROTON_ROOT: &str = "/usr/share/dolphin-proton";

/// Critical runtime files required for a `Dolphin Proton` installation to be considered healthy.
pub const REQUIRED_PROTON_RUNTIME_FILES: &[&str] = &[
    "files/bin/wine",
    "files/bin/wineserver",
    "files/lib/dxvk/x86_64-windows/d3d11.dll",
    "files/lib/dxvk/x86_64-windows/dxgi.dll",
    "files/lib/vkd3d-proton/x86_64-windows/d3d12.dll",
    "files/lib/vkd3d-proton/x86_64-windows/d3d12core.dll",
    "files/lib/wine/icu/x86_64-windows/icuuc68.dll",
];

#[derive(Debug, Clone, Deserialize)]
struct ProtonNativeManifest {
    schema_version: u8,
    runner_mode: String,
    requires_steamrt: bool,
    #[serde(default)]
    version: String,
}

fn validate_dolphin_proton_root(root: &Path) -> Result<(PathBuf, NativeProtonStatus), BackendError> {
    if !root.exists() {
        return Err(BackendError::NotFound(format!(
            "Dolphin Proton not found at {}",
            root.display()
        )));
    }

    let proton_bin = root.join("proton");
    if !proton_bin.is_file() {
        return Err(BackendError::NotFound(format!(
            "Dolphin Proton binary not found at {}",
            proton_bin.display()
        )));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let executable_ok = std::fs::metadata(&proton_bin)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false);
        if !executable_ok {
            return Err(BackendError::Validation(format!(
                "Dolphin Proton binary at {} is not executable",
                proton_bin.display()
            )));
        }
    }

    let manifest_path = root.join("dolphin-native.json");
    if !manifest_path.is_file() {
        return Err(BackendError::NotFound(format!(
            "Dolphin Proton manifest dolphin-native.json not found in {}",
            root.display()
        )));
    }

    let manifest_raw = std::fs::read_to_string(&manifest_path).map_err(|e| {
        BackendError::Io(format!(
            "Failed to read Dolphin Proton manifest {}: {e}",
            manifest_path.display()
        ))
    })?;
    let manifest: ProtonNativeManifest = serde_json::from_str(&manifest_raw).map_err(|e| {
        BackendError::Validation(format!(
            "Invalid Dolphin Proton manifest {}: {e}",
            manifest_path.display()
        ))
    })?;

    if manifest.schema_version != 1 || manifest.runner_mode != "native" || manifest.requires_steamrt
    {
        return Err(BackendError::Validation(format!(
            "Dolphin Proton manifest {} is not a valid native v1 runner",
            manifest_path.display()
        )));
    }

    let version = if !manifest.version.trim().is_empty() {
        Some(manifest.version.trim().to_string())
    } else {
        std::fs::read_to_string(root.join("version"))
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };

    let status = NativeProtonStatus {
        installed: true,
        version,
        path: Some(root.to_string_lossy().into_owned()),
        ..Default::default()
    };
    Ok((root.to_path_buf(), status))
}

/// Resolves and validates the native `Dolphin Proton` installation root in deterministic order:
/// 1. `DOLPHIN_PROTON_PATH` environment override (when set and non-empty)
/// 2. `<runners_dir>/Dolphin-Proton/current`
/// 3. `/usr/share/dolphin-proton`
pub fn resolve_dolphin_proton_root(
    dirs: &LinuxDirs,
) -> Result<(PathBuf, NativeProtonStatus), BackendError> {
    let env_override = std::env::var_os("DOLPHIN_PROTON_PATH")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    resolve_dolphin_proton_root_with_candidates(
        env_override.as_deref(),
        &dirs.runners_dir().join("Dolphin-Proton").join("current"),
        Path::new(SYSTEM_DOLPHIN_PROTON_ROOT),
    )
}

#[doc(hidden)]
pub fn resolve_dolphin_proton_root_with_candidates(
    env_override: Option<&Path>,
    local_current: &Path,
    system_root: &Path,
) -> Result<(PathBuf, NativeProtonStatus), BackendError> {
    if let Some(override_root) = env_override {
        return validate_dolphin_proton_root(override_root);
    }

    for candidate in [local_current, system_root] {
        if candidate.exists() {
            return validate_dolphin_proton_root(candidate);
        }
    }

    Err(BackendError::NotFound(format!(
        "Dolphin Proton is not installed in {} or {}",
        system_root.display(),
        local_current.display()
    )))
}

/// Non-failing probe returning the current [`NativeProtonStatus`] for UI display.
pub fn probe_dolphin_proton(dirs: &LinuxDirs) -> NativeProtonStatus {
    resolve_dolphin_proton_root(dirs)
        .map(|(_, status)| status)
        .unwrap_or_default()
}

fn is_dir_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe = dir.join(format!(".dolphin-write-probe-{}", std::process::id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn is_disallowed_portable_dir(exe_dir: &Path) -> bool {
    let disallowed_exact = ["/usr/bin", "/usr/local/bin", "/bin", "/sbin", "/usr/sbin"];
    let normalized = exe_dir.to_string_lossy();
    let trimmed = normalized.trim_end_matches('/');
    if disallowed_exact.contains(&trimmed) {
        return true;
    }

    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from)
        && (exe_dir == home.join(".local/bin") || exe_dir == home.join(".cargo/bin"))
    {
        return true;
    }

    let comps: Vec<String> = exe_dir
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    for pair in comps.windows(2) {
        if (pair[0] == ".local" || pair[0] == ".cargo") && pair[1] == "bin" {
            return true;
        }
        if pair[0] == "target" && (pair[1] == "debug" || pair[1] == "release") {
            return true;
        }
    }
    false
}

/// Returns `true` only when `exe_dir` is a safe writable portable launcher directory.
///
/// Rejects system bin directories, `~/.local/bin`, `~/.cargo/bin`, and Cargo `target/{debug,release}`
/// unless `DOLPHIN_PORTABLE=1` is explicitly set. Without `DOLPHIN_PORTABLE=1`, also requires
/// either a `.portable` marker file or an existing `Dolphin-Proton` directory.
pub fn is_portable_exe_dir(exe_dir: &Path, portable_env: Option<&str>) -> bool {
    let forced = portable_env
        .map(|v| v.trim() == "1")
        .unwrap_or(false);
    if forced {
        return is_dir_writable(exe_dir);
    }

    if is_disallowed_portable_dir(exe_dir) {
        return false;
    }

    let has_marker = exe_dir.join(".portable").exists() || exe_dir.join("Dolphin-Proton").is_dir();
    has_marker && is_dir_writable(exe_dir)
}

/// Resolves the writable installation base directory (`.../Dolphin-Proton`) for auto-install/update.
pub fn resolve_proton_install_base(
    dirs: &LinuxDirs,
    default_prefix_dir: &str,
    exe_dir: Option<&Path>,
) -> PathBuf {
    let portable_env = std::env::var("DOLPHIN_PORTABLE").ok();
    if let Some(dir) = exe_dir
        && is_portable_exe_dir(dir, portable_env.as_deref())
    {
        return dir.join("Dolphin-Proton");
    }

    let trimmed = default_prefix_dir.trim();
    if !trimmed.is_empty() {
        let prefix_path = Path::new(trimmed);
        if let Some(parent) = prefix_path.parent()
            && !parent.as_os_str().is_empty()
        {
            return parent.join("runners").join("Dolphin-Proton");
        }
        return prefix_path.join("runners").join("Dolphin-Proton");
    }

    dirs.runners_dir().join("Dolphin-Proton")
}

fn parse_version_tuple(raw: &str) -> Vec<u64> {
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix("dolphin-proton-") {
        s = rest;
    } else if let Some(rest) = s.strip_prefix('v').or_else(|| s.strip_prefix('V')) {
        s = rest;
    }

    s.split(['.', '-', '_'])
        .filter_map(|part| {
            let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.is_empty() {
                None
            } else {
                digits.parse::<u64>().ok()
            }
        })
        .collect()
}

/// Returns `true` strictly when `latest` is a newer version than `installed`.
/// Prevents downgrade nags when a local/dev build is newer than the latest release.
pub fn is_version_newer(installed: &str, latest: &str) -> bool {
    let inst_nums = parse_version_tuple(installed);
    let latest_nums = parse_version_tuple(latest);
    if !inst_nums.is_empty() && !latest_nums.is_empty() {
        latest_nums > inst_nums
    } else {
        installed.trim() != latest.trim()
    }
}

/// Performs deep integrity validation of a `Dolphin Proton` root, checking `proton` (+x),
/// `dolphin-native.json` (schema v1, native, no SteamRT), and all [`REQUIRED_PROTON_RUNTIME_FILES`].
pub fn validate_dolphin_proton_root_deep(
    root: &Path,
    externally_managed: bool,
) -> Result<(PathBuf, NativeProtonStatus), BackendError> {
    let (resolved, mut status) = validate_dolphin_proton_root(root)?;
    for rel in REQUIRED_PROTON_RUNTIME_FILES {
        if !resolved.join(rel).is_file() {
            return Err(BackendError::Validation(format!(
                "Dolphin Proton runtime file missing or corrupted: {rel}"
            )));
        }
    }
    status.health = ProtonHealth::Healthy;
    status.externally_managed = externally_managed;
    status.issue_detail = None;
    Ok((resolved, status))
}

/// Reads the installed Dolphin-Proton version string from `dolphin-native.json` or `version`.
pub fn read_proton_version(proton_path: &Path) -> Option<String> {
    std::fs::read_to_string(proton_path.join("dolphin-native.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<ProtonNativeManifest>(&raw).ok())
        .map(|m| m.version.trim().to_string())
        .filter(|v| !v.is_empty())
        .or_else(|| {
            std::fs::read_to_string(proton_path.join("version"))
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        })
}

fn build_probe_candidates(
    dirs: &LinuxDirs,
    default_prefix_dir: &str,
    exe_dir: Option<&Path>,
) -> Vec<(PathBuf, bool)> {
    let mut candidates: Vec<(PathBuf, bool)> = Vec::new();
    let portable_env = std::env::var("DOLPHIN_PORTABLE").ok();
    if let Some(dir) = exe_dir
        && is_portable_exe_dir(dir, portable_env.as_deref())
    {
        candidates.push((dir.join("Dolphin-Proton").join("current"), false));
    }

    let trimmed = default_prefix_dir.trim();
    if !trimmed.is_empty() {
        let prefix_path = Path::new(trimmed);
        let sibling_base = match prefix_path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.join("runners").join("Dolphin-Proton"),
            _ => prefix_path.join("runners").join("Dolphin-Proton"),
        };
        let sibling_current = sibling_base.join("current");
        if !candidates.iter().any(|(p, _)| p == &sibling_current) {
            candidates.push((sibling_current, false));
        }
    }

    let default_current = dirs.runners_dir().join("Dolphin-Proton").join("current");
    if !candidates.iter().any(|(p, _)| p == &default_current) {
        candidates.push((default_current, false));
    }

    candidates.push((PathBuf::from(SYSTEM_DOLPHIN_PROTON_ROOT), true));
    candidates
}

/// Resolves and deep-validates `Dolphin Proton` using settings (`default_prefix_dir`, portable `exe_dir`).
pub fn resolve_dolphin_proton_root_for_settings(
    dirs: &LinuxDirs,
    default_prefix_dir: &str,
    exe_dir: Option<&Path>,
) -> Result<(PathBuf, NativeProtonStatus), BackendError> {
    if let Some(override_root) = std::env::var_os("DOLPHIN_PROTON_PATH")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        return validate_dolphin_proton_root_deep(&override_root, true);
    }

    for (candidate, ext) in build_probe_candidates(dirs, default_prefix_dir, exe_dir) {
        if candidate.exists() || std::fs::symlink_metadata(&candidate).is_ok() {
            return validate_dolphin_proton_root_deep(&candidate, ext);
        }
    }

    Err(BackendError::NotFound(
        "Dolphin Proton is not installed".to_string(),
    ))
}

/// Non-failing deep probe returning [`NativeProtonStatus`] (including `Corrupted` with `issue_detail`
/// and `externally_managed` flags) for UI display and startup orchestration.
pub fn probe_dolphin_proton_for_settings(
    dirs: &LinuxDirs,
    default_prefix_dir: &str,
    exe_dir: Option<&Path>,
) -> NativeProtonStatus {
    if let Some(override_root) = std::env::var_os("DOLPHIN_PROTON_PATH")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        return match validate_dolphin_proton_root_deep(&override_root, true) {
            Ok((_, status)) => status,
            Err(err) => NativeProtonStatus {
                installed: false,
                version: read_proton_version(&override_root),
                path: Some(override_root.to_string_lossy().into_owned()),
                health: if override_root.exists() {
                    ProtonHealth::Corrupted
                } else {
                    ProtonHealth::NotInstalled
                },
                issue_detail: Some(err.to_string()),
                externally_managed: true,
                ..Default::default()
            },
        };
    }

    for (candidate, ext) in build_probe_candidates(dirs, default_prefix_dir, exe_dir) {
        if candidate.exists() || std::fs::symlink_metadata(&candidate).is_ok() {
            return match validate_dolphin_proton_root_deep(&candidate, ext) {
                Ok((_, status)) => status,
                Err(err) => NativeProtonStatus {
                    installed: false,
                    version: read_proton_version(&candidate),
                    path: Some(candidate.to_string_lossy().into_owned()),
                    health: ProtonHealth::Corrupted,
                    issue_detail: Some(err.to_string()),
                    externally_managed: ext,
                    ..Default::default()
                },
            };
        }
    }

    NativeProtonStatus {
        installed: false,
        health: ProtonHealth::NotInstalled,
        externally_managed: false,
        ..Default::default()
    }
}

pub(crate) fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Explicitly initializes or upgrades `shared_prefix_dir/pfx` by invoking
/// `<proton_path>/proton waitforexitandrun cmd /c exit` with full Proton environment variables.
///
/// Bootstraps an isolated game Wine prefix at `prefix_dir` by invoking
/// `<proton> waitforexitandrun cmd /c exit`.
///
/// Running `waitforexitandrun cmd /c exit` (instead of `runinprefix wineboot -u`) lets
/// `dolphin-proton` run its own `wineboot -u -> wineserver -w -> sync_prefix_dlls()` sequence
/// exactly once without overwriting DXVK/VKD3D DLLs, and also works identically across
/// third-party Proton runners.
///
/// - Validates that `game_pfx = resolve_effective_wineprefix(prefix_dir)` contains
///   `drive_c` (dir) and `system.reg`, `user.reg`, `userdef.reg` (files).
/// - If `read_proton_version(proton_path)` is `Some(ver)` and `game_pfx/.dolphin-proton-version`
///   was not written by the runner, writes `ver` atomically as fallback.
pub async fn bootstrap_game_prefix(
    prefix_dir: &Path,
    proton_path: &Path,
) -> Result<PathBuf, BackendError> {
    const BOOTSTRAP_TIMEOUT: Duration = Duration::from_secs(120);
    const WINESERVER_WAIT_TIMEOUT: Duration = Duration::from_secs(15);

    let proton_bin = proton_path.join("proton");
    if !proton_bin.is_file() {
        return Err(BackendError::NotFound(format!(
            "Dolphin Proton binary not found at {}",
            proton_bin.display()
        )));
    }
    if !is_executable_file(&proton_bin) {
        return Err(BackendError::Validation(format!(
            "Dolphin Proton binary at {} is not executable",
            proton_bin.display()
        )));
    }

    std::fs::create_dir_all(prefix_dir).map_err(|e| {
        BackendError::Io(format!(
            "Failed to create Wine prefix directory {}: {e}",
            prefix_dir.display()
        ))
    })?;

    let pfx_dir = prefix_dir.join("pfx");
    let shader_cache_dir = prefix_dir.join("shadercache");

    let mut cmd = tokio::process::Command::new(&proton_bin);
    cmd.args(["waitforexitandrun", "cmd", "/c", "exit"])
        .current_dir(prefix_dir)
        .env("WINEARCH", "win64")
        .env("WINEPREFIX", &pfx_dir)
        .env("STEAM_COMPAT_DATA_PATH", prefix_dir)
        .env("STEAM_COMPAT_SHADER_PATH", &shader_cache_dir)
        .env("STEAM_COMPAT_TOOL_PATHS", proton_path)
        .env("STEAM_COMPAT_INSTALL_PATH", prefix_dir)
        .env("STEAM_COMPAT_APP_ID", "0")
        .env("SteamAppId", "0")
        .env("SteamGameId", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = cmd.spawn().map_err(|e| {
        BackendError::Runtime(format!(
            "Failed to spawn Dolphin Proton for Wine prefix bootstrap: {e}"
        ))
    })?;
    let pgid = child.id();

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let stdout_task = tokio::spawn(async move {
        let mut buf = LogTailBuffer::new(200, 64 * 1024);
        if let Some(stdout) = stdout {
            let mut lines = tokio::io::BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                buf.push_line(line);
            }
        }
        buf.into_string()
    });

    let stderr_task = tokio::spawn(async move {
        let mut buf = LogTailBuffer::new(200, 64 * 1024);
        if let Some(stderr) = stderr {
            let mut lines = tokio::io::BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                buf.push_line(line);
            }
        }
        buf.into_string()
    });

    let status = match tokio::time::timeout(BOOTSTRAP_TIMEOUT, child.wait()).await {
        Ok(Ok(status)) => status,
        Ok(Err(e)) => {
            let _ = tokio::join!(stdout_task, stderr_task);
            return Err(BackendError::Runtime(format!(
                "Error waiting for Wine prefix bootstrap: {e}"
            )));
        }
        Err(_) => {
            send_signal_to_targets("-KILL", pgid, &[]);
            let _ = child.start_kill();
            let _ = child.wait().await;
            let (_stdout_log, stderr_log) = tokio::join!(stdout_task, stderr_task);
            let detail = stderr_log.unwrap_or_default();
            let trimmed = detail.trim();
            return Err(BackendError::Runtime(if trimmed.is_empty() {
                format!(
                    "Wine prefix bootstrap timed out after {}s",
                    BOOTSTRAP_TIMEOUT.as_secs()
                )
            } else {
                format!(
                    "Wine prefix bootstrap timed out after {}s: {trimmed}",
                    BOOTSTRAP_TIMEOUT.as_secs()
                )
            }));
        }
    };

    let (_stdout_log, stderr_log) = tokio::join!(stdout_task, stderr_task);
    if !status.success() {
        let detail = stderr_log.unwrap_or_default();
        let trimmed = detail.trim();
        let code_desc = match status.code() {
            Some(c) => format!("exit code {c}"),
            None => "abnormal termination".to_string(),
        };
        return Err(BackendError::Runtime(if trimmed.is_empty() {
            format!("Wine prefix bootstrap failed ({code_desc})")
        } else {
            format!("Wine prefix bootstrap failed ({code_desc}): {trimmed}")
        }));
    }

    let game_pfx = resolve_effective_wineprefix(prefix_dir);

    // Best-effort wineserver -w so registry hives are flushed to disk before launching.
    for rel in ["files/bin/wineserver", "dist/bin/wineserver"] {
        let wineserver = proton_path.join(rel);
        if is_executable_file(&wineserver) {
            let mut ws_cmd = tokio::process::Command::new(&wineserver);
            ws_cmd
                .arg("-w")
                .env("WINEPREFIX", &game_pfx)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            #[cfg(unix)]
            ws_cmd.process_group(0);

            if let Ok(mut ws_child) = ws_cmd.spawn() {
                let ws_pgid = ws_child.id();
                if tokio::time::timeout(WINESERVER_WAIT_TIMEOUT, ws_child.wait())
                    .await
                    .is_err()
                {
                    send_signal_to_targets("-KILL", ws_pgid, &[]);
                    let _ = ws_child.start_kill();
                    let _ = ws_child.wait().await;
                }
            }
            break;
        }
    }

    let mut missing = Vec::new();
    if !game_pfx.join("drive_c").is_dir() {
        missing.push("drive_c");
    }
    for reg in ["system.reg", "user.reg", "userdef.reg"] {
        if !game_pfx.join(reg).is_file() {
            missing.push(reg);
        }
    }
    if !missing.is_empty() {
        return Err(BackendError::Runtime(format!(
            "Wine prefix bootstrap completed but prefix is incomplete at {} (missing: {})",
            game_pfx.display(),
            missing.join(", ")
        )));
    }

    if let Some(ver) = read_proton_version(proton_path) {
        let version_file = game_pfx.join(".dolphin-proton-version");
        let existing = std::fs::read_to_string(&version_file)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if existing.as_deref() != Some(ver.as_str()) {
            atomic_write_bytes(&version_file, format!("{ver}\n").as_bytes()).map_err(|e| {
                BackendError::Io(format!(
                    "Failed to write fallback .dolphin-proton-version at {}: {e}",
                    version_file.display()
                ))
            })?;
        }
    }

    Ok(game_pfx)
}

