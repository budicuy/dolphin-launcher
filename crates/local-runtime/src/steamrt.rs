//! Isolated `umu-run` SteamRT setup, post-verification, and removal runner.
//!
//! Follows the verified `Open-Wine-Components/umu-launcher` (1.4.4) contract exactly.

use std::fs;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use dolphin_domain::{BackendError, SteamRtVariant};
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::paths::LocalRuntimePaths;
use crate::probe::{find_python3_in_path, is_executable_file, is_steamrt_healthy};

/// Builds the isolated `python3 <umu-run> /bin/true` command to install/update SteamRT.
pub fn build_steamrt_setup_command(
    paths: &LocalRuntimePaths,
    variant: SteamRtVariant,
) -> Result<std::process::Command, BackendError> {
    if !is_executable_file(&paths.umu_bin) {
        return Err(BackendError::NotFound(format!(
            "umu-run executable not found at {}",
            paths.umu_bin.display()
        )));
    }
    let python3 = find_python3_in_path().ok_or_else(|| {
        BackendError::NotFound("python3 was not found in PATH.".to_string())
    })?;

    prepare_setup_dirs(paths)?;

    let mut cmd = std::process::Command::new(python3);
    cmd.arg(&paths.umu_bin)
        .arg("/bin/true")
        .env("UMU_FOLDERS_PATH", &paths.root)
        .env("XDG_DATA_HOME", &paths.xdg_data_home)
        .env("XDG_CACHE_HOME", &paths.cache_dir)
        .env("TMPDIR", &paths.tmp_dir)
        .env("WINEPREFIX", &paths.setup_pfx_dir)
        .env("UMU_NO_PROTON", "1")
        .env("RUNTIMEPATH", variant.runtime_id())
        .env("UMU_ZENITY", "")
        .env("UMU_RUNTIME_UPDATE", "1")
        .env_remove("PROTONPATH")
        .env_remove("UMU_NO_RUNTIME")
        .env_remove("UMU_USE_STEAM");
    clear_host_steam_env(&mut cmd, std::env::vars_os().map(|(k, _)| k));

    Ok(cmd)
}

fn clear_host_steam_env(
    cmd: &mut std::process::Command,
    keys: impl IntoIterator<Item = std::ffi::OsString>,
) {
    for key in keys {
        if key
            .to_str()
            .is_some_and(|k| k.starts_with("STEAM_COMPAT_") || k.starts_with("STEAM_RUNTIME"))
        {
            cmd.env_remove(&key);
        }
    }
}

fn prepare_setup_dirs(paths: &LocalRuntimePaths) -> Result<(), BackendError> {
    for dir in [
        &paths.root,
        &paths.xdg_data_home,
        &paths.umu_dir,
        &paths.compat_dir,
        &paths.cache_dir,
        &paths.tmp_dir,
        &paths.setup_pfx_dir,
    ] {
        fs::create_dir_all(dir)
            .map_err(|e| BackendError::Io(format!("Failed creating {}: {e}", dir.display())))?;
    }
    Ok(())
}

/// Runs `umu-run` in its own process group to install/update `variant` and post-verifies disk state.
pub async fn install_or_update_steamrt(
    paths: &LocalRuntimePaths,
    variant: SteamRtVariant,
    cancel: Arc<AtomicBool>,
    on_line: Arc<dyn Fn(String) + Send + Sync>,
) -> Result<(), BackendError> {
    if cancel.load(Ordering::Acquire) {
        return Err(BackendError::Runtime("SteamRT setup cancelled.".to_string()));
    }

    let std_cmd = build_steamrt_setup_command(paths, variant)?;
    let mut cmd = tokio::process::Command::from(std_cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = cmd
        .spawn()
        .map_err(|e| BackendError::Runtime(format!("Failed spawning umu-run setup: {e}")))?;

    let last_line = Arc::new(std::sync::Mutex::new(String::new()));

    let stdout_task = child.stdout.take().map(|out| {
        let on_line = Arc::clone(&on_line);
        let last_line = Arc::clone(&last_line);
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if !line.trim().is_empty() {
                    *last_line.lock().unwrap_or_else(|p| p.into_inner()) = line.clone();
                    on_line(line);
                }
            }
        })
    });

    let stderr_task = child.stderr.take().map(|err| {
        let on_line = Arc::clone(&on_line);
        let last_line = Arc::clone(&last_line);
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if !line.trim().is_empty() {
                    *last_line.lock().unwrap_or_else(|p| p.into_inner()) = line.clone();
                    on_line(line);
                }
            }
        })
    });

    let status = loop {
        if cancel.load(Ordering::Acquire) {
            kill_process_group(&mut child).await;
            cleanup_output_tasks(stdout_task, stderr_task, true).await;
            return Err(BackendError::Runtime("SteamRT setup cancelled.".to_string()));
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => tokio::time::sleep(Duration::from_millis(120)).await,
            Err(e) => {
                kill_process_group(&mut child).await;
                cleanup_output_tasks(stdout_task, stderr_task, true).await;
                return Err(BackendError::Runtime(format!(
                    "Failed waiting for umu-run setup: {e}"
                )));
            }
        }
    };

    cleanup_output_tasks(stdout_task, stderr_task, false).await;

    if !status.success() {
        let tail = last_line.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let detail = if tail.is_empty() {
            format!("exit status {status}")
        } else {
            format!("exit status {status}: {tail}")
        };
        return Err(BackendError::Runtime(format!(
            "Failed installing {} ({detail})",
            variant.folder_name()
        )));
    }

    // `umu_run.py:1008-1009` catches & logs non-HTTPError exceptions (including SHA256
    // mismatch ValueError) without aborting, so post-verification is mandatory.
    if !is_steamrt_healthy(&paths.umu_dir, variant) {
        return Err(BackendError::Runtime(format!(
            "SteamRT {} exited 0 but failed post-install verification (missing .installed.ok, VERSIONS.txt, pressure-vessel/, or {}*).",
            variant.folder_name(),
            variant.platform_prefix()
        )));
    }

    Ok(())
}

async fn cleanup_output_tasks(
    stdout_task: Option<tokio::task::JoinHandle<()>>,
    stderr_task: Option<tokio::task::JoinHandle<()>>,
    abort_immediately: bool,
) {
    for task in [stdout_task, stderr_task].into_iter().flatten() {
        if abort_immediately {
            task.abort();
            let _ = task.await;
        } else {
            let mut task = task;
            if tokio::time::timeout(Duration::from_secs(2), &mut task)
                .await
                .is_err()
            {
                task.abort();
                let _ = task.await;
            }
        }
    }
}

async fn kill_process_group(child: &mut tokio::process::Child) {
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        let pgid = -(pid as libc::pid_t);
        unsafe {
            libc::kill(pgid, libc::SIGTERM);
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        // Always send SIGKILL to the process group so orphaned grandchildren cannot survive
        // even if the group leader already exited after SIGTERM.
        unsafe {
            libc::kill(pgid, libc::SIGKILL);
        }
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

/// Safely removes an installed SteamRT directory or dangling symlink inside `paths.umu_dir`.
pub fn remove_steamrt_dir(
    paths: &LocalRuntimePaths,
    variant: SteamRtVariant,
) -> Result<(), BackendError> {
    let target = paths.steamrt_dir(variant);
    if target.parent() != Some(paths.umu_dir.as_path()) {
        return Err(BackendError::Validation(format!(
            "Refusing to remove unexpected SteamRT path: {}",
            target.display()
        )));
    }
    match fs::symlink_metadata(&target) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                fs::remove_file(&target).map_err(|e| {
                    BackendError::Io(format!("Failed removing {}: {e}", target.display()))
                })?;
            } else {
                fs::remove_dir_all(&target).map_err(|e| {
                    BackendError::Io(format!("Failed removing {}: {e}", target.display()))
                })?;
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(BackendError::Io(format!(
                "Failed inspecting {}: {e}",
                target.display()
            )));
        }
    }
    Ok(())
}

fn variant_parts_prefix(variant: SteamRtVariant) -> &'static str {
    match variant {
        SteamRtVariant::SteamRt4 => "SteamLinuxRuntime_4",
        SteamRtVariant::SteamRt3 => "SteamLinuxRuntime_sniper",
    }
}

fn scan_steamrt_parts_bytes(paths: &LocalRuntimePaths, name_prefix: &str) -> u64 {
    fn scan_dir(dir: &std::path::Path, depth: u8, name_prefix: &str, best: &mut u64) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_file() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with(name_prefix)
                    && name.contains(".parts")
                    && let Ok(meta) = entry.metadata()
                {
                    *best = (*best).max(meta.len());
                }
            } else if ft.is_dir() && depth > 0 {
                scan_dir(&p, depth - 1, name_prefix, best);
            }
        }
    }

    let mut best = 0u64;
    scan_dir(&paths.tmp_dir, 2, name_prefix, &mut best);
    scan_dir(&paths.cache_dir.join("umu"), 2, name_prefix, &mut best);
    best
}

/// Scans `paths.tmp_dir` and `paths.cache_dir` (shallow depth) for an active
/// `SteamLinuxRuntime*.parts` download file created by `umu-run` and returns its
/// current byte size on disk.
pub fn find_steamrt_parts_downloaded_bytes(paths: &LocalRuntimePaths) -> u64 {
    scan_steamrt_parts_bytes(paths, "SteamLinuxRuntime")
}

/// Scans `paths.tmp_dir` and `paths.cache_dir` (shallow depth) for an active
/// `.parts` download file matching `variant`'s archive prefix.
pub fn find_steamrt_parts_downloaded_bytes_for(
    paths: &LocalRuntimePaths,
    variant: SteamRtVariant,
) -> u64 {
    scan_steamrt_parts_bytes(paths, variant_parts_prefix(variant))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn setup_fake_umu(paths: &LocalRuntimePaths) {
        fs::create_dir_all(&paths.bin_dir).unwrap();
        fs::write(&paths.umu_bin, b"#!/usr/bin/env python3\n").unwrap();
        #[cfg(unix)]
        fs::set_permissions(&paths.umu_bin, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn steamrt_setup_command_sets_isolation_env_vars_per_verified_contract() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = LocalRuntimePaths::from_roots(
            tmp.path().join("data/local-runtime"),
            tmp.path().join("cache/local-runtime"),
        );
        setup_fake_umu(&paths);

        for variant in SteamRtVariant::ALL {
            let cmd = build_steamrt_setup_command(&paths, variant).unwrap();
            let args: Vec<_> = cmd
                .get_args()
                .map(|a| a.to_string_lossy().to_string())
                .collect();
            assert_eq!(
                args,
                vec![
                    paths.umu_bin.to_string_lossy().to_string(),
                    "/bin/true".to_string()
                ]
            );

            let envs: HashMap<String, String> = cmd
                .get_envs()
                .filter_map(|(k, v)| {
                    Some((
                        k.to_string_lossy().to_string(),
                        v?.to_string_lossy().to_string(),
                    ))
                })
                .collect();

            assert_eq!(
                envs.get("UMU_FOLDERS_PATH"),
                Some(&paths.root.to_string_lossy().to_string())
            );
            assert_eq!(
                envs.get("XDG_DATA_HOME"),
                Some(&paths.xdg_data_home.to_string_lossy().to_string())
            );
            assert_eq!(
                envs.get("XDG_CACHE_HOME"),
                Some(&paths.cache_dir.to_string_lossy().to_string())
            );
            assert_eq!(
                envs.get("TMPDIR"),
                Some(&paths.tmp_dir.to_string_lossy().to_string())
            );
            assert_eq!(
                envs.get("WINEPREFIX"),
                Some(&paths.setup_pfx_dir.to_string_lossy().to_string())
            );
            assert_eq!(envs.get("UMU_NO_PROTON"), Some(&"1".to_string()));
            assert_eq!(
                envs.get("RUNTIMEPATH"),
                Some(&variant.runtime_id().to_string())
            );
            assert_ne!(envs.get("RUNTIMEPATH").map(String::as_str), Some("sniper"));
            assert_eq!(envs.get("UMU_ZENITY"), Some(&String::new()));
            let raw_envs: HashMap<String, Option<String>> = cmd
                .get_envs()
                .map(|(k, v)| {
                    (
                        k.to_string_lossy().to_string(),
                        v.map(|val| val.to_string_lossy().to_string()),
                    )
                })
                .collect();
            assert_eq!(raw_envs.get("PROTONPATH"), Some(&None));
            assert_eq!(raw_envs.get("UMU_NO_RUNTIME"), Some(&None));
            assert_eq!(raw_envs.get("UMU_USE_STEAM"), Some(&None));

            assert_eq!(envs.get("UMU_RUNTIME_UPDATE"), Some(&"1".to_string()));
            assert!(paths.tmp_dir.is_dir(), "TMPDIR must be created before spawn");
        }
    }

    #[test]
    fn clear_host_steam_env_removes_steam_compat_and_runtime_prefixes() {
        let mut cmd = std::process::Command::new("/bin/true");
        clear_host_steam_env(
            &mut cmd,
            [
                std::ffi::OsString::from("STEAM_COMPAT_DATA_PATH"),
                std::ffi::OsString::from("STEAM_RUNTIME"),
                std::ffi::OsString::from("STEAM_RUNTIME_PREFER_HOST_LIBRARIES"),
                std::ffi::OsString::from("UNRELATED_VAR"),
            ],
        );
        let raw_envs: HashMap<String, Option<String>> = cmd
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().to_string(),
                    v.map(|val| val.to_string_lossy().to_string()),
                )
            })
            .collect();
        assert_eq!(raw_envs.get("STEAM_COMPAT_DATA_PATH"), Some(&None));
        assert_eq!(raw_envs.get("STEAM_RUNTIME"), Some(&None));
        assert_eq!(raw_envs.get("STEAM_RUNTIME_PREFER_HOST_LIBRARIES"), Some(&None));
        assert!(!raw_envs.contains_key("UNRELATED_VAR"));
    }

    #[tokio::test]
    async fn install_steamrt_post_verifies_after_exit_zero() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = LocalRuntimePaths::from_roots(
            tmp.path().join("data/local-runtime"),
            tmp.path().join("cache/local-runtime"),
        );
        fs::create_dir_all(&paths.bin_dir).unwrap();
        // Fake umu-run that exits 0 WITHOUT writing SteamRT markers.
        fs::write(&paths.umu_bin, b"import sys\nprint('silent failure')\nsys.exit(0)\n").unwrap();
        #[cfg(unix)]
        fs::set_permissions(&paths.umu_bin, fs::Permissions::from_mode(0o755)).unwrap();

        let lines = Arc::new(std::sync::Mutex::new(Vec::new()));
        let lines_c = Arc::clone(&lines);
        let err = install_or_update_steamrt(
            &paths,
            SteamRtVariant::SteamRt4,
            Arc::new(AtomicBool::new(false)),
            Arc::new(move |line| lines_c.lock().unwrap().push(line)),
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("post-install verification"));
        assert!(lines.lock().unwrap().iter().any(|l| l.contains("silent failure")));
    }

    #[test]
    fn remove_steamrt_dir_deletes_only_variant_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = LocalRuntimePaths::from_roots(
            tmp.path().join("data/local-runtime"),
            tmp.path().join("cache/local-runtime"),
        );
        let rt4 = paths.steamrt_dir(SteamRtVariant::SteamRt4);
        let rt3 = paths.steamrt_dir(SteamRtVariant::SteamRt3);
        fs::create_dir_all(&rt4).unwrap();
        fs::create_dir_all(&rt3).unwrap();
        remove_steamrt_dir(&paths, SteamRtVariant::SteamRt4).unwrap();
        assert!(!rt4.exists());
        assert!(rt3.exists());

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tmp.path().join("does-not-exist"), &rt4).unwrap();
            assert!(fs::symlink_metadata(&rt4).is_ok());
            remove_steamrt_dir(&paths, SteamRtVariant::SteamRt4).unwrap();
            assert!(fs::symlink_metadata(&rt4).is_err());
        }
    }

    #[test]
    fn find_steamrt_parts_downloaded_bytes_for_filters_by_variant() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = LocalRuntimePaths::from_roots(
            tmp.path().join("data/local-runtime"),
            tmp.path().join("cache/local-runtime"),
        );
        fs::create_dir_all(&paths.tmp_dir).unwrap();
        fs::write(
            paths.tmp_dir.join("SteamLinuxRuntime_4.tar.xz.parts"),
            vec![0u8; 123],
        )
        .unwrap();
        fs::write(
            paths.tmp_dir.join("SteamLinuxRuntime_sniper.tar.xz.parts"),
            vec![0u8; 4567],
        )
        .unwrap();

        assert_eq!(
            find_steamrt_parts_downloaded_bytes_for(&paths, SteamRtVariant::SteamRt4),
            123
        );
        assert_eq!(
            find_steamrt_parts_downloaded_bytes_for(&paths, SteamRtVariant::SteamRt3),
            4567
        );
        assert_eq!(find_steamrt_parts_downloaded_bytes(&paths), 4567);
    }
}
