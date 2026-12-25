//! Pure launch plan builder for isolated local `.exe` games running via `umu-run`.

use std::path::{Path, PathBuf};

use dolphin_domain::{
    BackendError, LocalGameRuntimeSettings, LocalRuntimeSettings, LocalRuntimeStatus,
};
use sha2::{Digest, Sha256};

use crate::paths::LocalRuntimePaths;
use crate::probe::{find_python3_in_path, is_non_empty_dir, is_steamrt_healthy, is_valid_proton_dir, probe_local_runtime};

/// Input specification for [`build_local_launch_plan`].
pub struct LocalLaunchRequest<'a> {
    pub paths: &'a LocalRuntimePaths,
    pub prefixes_base: &'a Path,
    pub install_id: &'a str,
    pub executable: &'a Path,
    pub global: &'a LocalRuntimeSettings,
    pub game: &'a LocalGameRuntimeSettings,
    pub user_args: Vec<String>,
    pub base_env_pairs: Vec<(String, String)>,
    pub user_env_pairs: Vec<(String, String)>,
    pub enable_gamescope: bool,
    pub gamescope_args: Vec<String>,
    pub debug_log: bool,
}

/// Complete, side-effect-free launch plan for spawning a local game under `umu-run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalLaunchPlan {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub working_dir: PathBuf,
    pub wineprefix: PathBuf,
    pub shader_cache_dir: PathBuf,
    pub proton_dir: PathBuf,
    pub env_pairs: Vec<(String, String)>,
}

/// Generates a deterministic `GAMEID` matching `umu-dolphin<first-8-hex-of-sha256>`.
pub fn generate_umu_game_id(install_id: &str) -> String {
    let digest = Sha256::digest(install_id.as_bytes());
    let hex_full = hex::encode(digest);
    format!("umu-dolphin{}", &hex_full[..8])
}

/// Validates readiness, pinned versions, and prefix isolation, then builds a [`LocalLaunchPlan`].
///
/// Probes `req.paths` synchronously; callers that already hold a fresh
/// [`LocalRuntimeStatus`] should prefer [`build_local_launch_plan_with_status`] to avoid
/// walking the runtime directory twice.
pub fn build_local_launch_plan(
    req: LocalLaunchRequest<'_>,
) -> Result<LocalLaunchPlan, BackendError> {
    let status = probe_local_runtime(req.paths);
    build_local_launch_plan_with_status(req, &status)
}

/// Validates readiness, pinned versions, and prefix isolation using a pre-probed
/// [`LocalRuntimeStatus`], then builds a [`LocalLaunchPlan`] without re-walking `req.paths`.
pub fn build_local_launch_plan_with_status(
    req: LocalLaunchRequest<'_>,
    status: &LocalRuntimeStatus,
) -> Result<LocalLaunchPlan, BackendError> {
    if !status.is_ready {
        return Err(BackendError::Validation(format!(
            "Local game runtime is not ready (missing: {}). Open Settings -> Setup Local Game.",
            status.missing_requirements.join(", ")
        )));
    }

    let python3 = find_python3_in_path().ok_or_else(|| {
        BackendError::NotFound("python3 was not found in PATH.".to_string())
    })?;

    // SteamRT: hard-fail if pinned or global default is missing (no silent fallback).
    let steamrt = req.game.steamrt.unwrap_or(req.global.default_steamrt);
    if !is_steamrt_healthy(&req.paths.umu_dir, steamrt) {
        return Err(BackendError::Validation(format!(
            "Selected SteamRT '{}' is not installed or failed health check. Install it in Settings -> Setup Local Game.",
            steamrt.folder_name()
        )));
    }

    // Proton: hard-fail if per-game or global default is missing; first-installed fallback ONLY when both are None.
    let proton_dir = resolve_proton_dir(req.paths, req.global, req.game, &status.installed_protons)?;

    // Prefix: explicitly rejects `prefixes/shared/`.
    let wineprefix = LocalRuntimePaths::resolve_local_game_prefix(
        req.prefixes_base,
        req.install_id,
        req.game.prefix_path.as_deref(),
    )?;
    let shader_cache_dir = LocalRuntimePaths::resolve_local_shader_cache_dir(&wineprefix);

    let working_dir = req
        .executable
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let pinned_shader_path = req
        .base_env_pairs
        .iter()
        .find(|(k, _)| k == "STEAM_COMPAT_SHADER_PATH")
        .map(|(_, v)| v.clone());

    let mut env_pairs = Vec::new();
    for (k, v) in req.base_env_pairs {
        set_env(&mut env_pairs, k, v);
    }

    // Core `umu-run` runtime & isolation controls (safety keys re-pinned after user_env_pairs).
    set_env(&mut env_pairs, "GAMEID", generate_umu_game_id(req.install_id));

    // Optional components: attach ONLY when enabled AND installed.
    if req.game.enable_anticheat {
        if is_non_empty_dir(&req.paths.eac_dir) {
            set_env(
                &mut env_pairs,
                "PROTON_EAC_RUNTIME",
                req.paths.eac_dir.to_string_lossy().into_owned(),
            );
        }
        if is_non_empty_dir(&req.paths.be_dir) {
            set_env(
                &mut env_pairs,
                "PROTON_BATTLEYE_RUNTIME",
                req.paths.be_dir.to_string_lossy().into_owned(),
            );
        }
    }
    if req.game.enable_voices && status.voices_installed {
        set_env(
            &mut env_pairs,
            "PROTON_VOICE_FILES",
            req.paths.voices_dir.to_string_lossy().into_owned(),
        );
    }

    // Per-game toggles.
    if req.game.enable_wayland {
        set_env(&mut env_pairs, "PROTON_ENABLE_WAYLAND", "1");
    }
    if req.game.prefer_sdl {
        set_env(&mut env_pairs, "PROTON_PREFER_SDL", "1");
    }
    if req.game.use_wow64 {
        set_env(&mut env_pairs, "PROTON_USE_WOW64", "1");
    }

    // Never enable continuous SSD logging unless debug_log is explicitly requested.
    if req.debug_log {
        set_env(&mut env_pairs, "UMU_LOG", "1");
    }

    // User env overrides apply before pinned safety & isolation vars.
    for (k, v) in req.user_env_pairs {
        set_env(&mut env_pairs, k, v);
    }

    // Strip host/user env keys that could bypass isolation or leak host SteamRT/UMU.
    env_pairs.retain(|(k, _)| !is_blocked_host_runtime_env(k));

    // Re-pin Dolphin's isolated shader cache path if provided in base_env_pairs.
    if let Some(shader_path) = pinned_shader_path {
        set_env(&mut env_pairs, "STEAM_COMPAT_SHADER_PATH", shader_path);
    }

    // Pin safety & isolation environment variables LAST so user env vars can never
    // bypass runtime validation, leak host SteamRT/UMU, or hit `prefixes/shared/`.
    set_env(&mut env_pairs, "UMU_RUNTIME_UPDATE", "0");
    set_env(
        &mut env_pairs,
        "WINEPREFIX",
        wineprefix.to_string_lossy().into_owned(),
    );
    set_env(
        &mut env_pairs,
        "PROTONPATH",
        proton_dir.to_string_lossy().into_owned(),
    );
    set_env(&mut env_pairs, "RUNTIMEPATH", steamrt.runtime_id());
    set_env(&mut env_pairs, "UMU_NO_PROTON", "");
    set_env(&mut env_pairs, "UMU_ZENITY", "");
    set_env(
        &mut env_pairs,
        "UMU_FOLDERS_PATH",
        req.paths.root.to_string_lossy().into_owned(),
    );
    set_env(
        &mut env_pairs,
        "XDG_DATA_HOME",
        req.paths.xdg_data_home.to_string_lossy().into_owned(),
    );
    set_env(
        &mut env_pairs,
        "XDG_CACHE_HOME",
        req.paths.cache_dir.to_string_lossy().into_owned(),
    );
    set_env(
        &mut env_pairs,
        "TMPDIR",
        req.paths.tmp_dir.to_string_lossy().into_owned(),
    );

    let mut base_args = Vec::with_capacity(2 + req.user_args.len());
    base_args.push(req.paths.umu_bin.to_string_lossy().into_owned());
    base_args.push(req.executable.to_string_lossy().into_owned());
    base_args.extend(req.user_args);

    let (program, args) = if req.enable_gamescope {
        let mut gs_args = req.gamescope_args;
        gs_args.push("--".to_string());
        gs_args.push(python3.to_string_lossy().into_owned());
        gs_args.extend(base_args);
        (PathBuf::from("gamescope"), gs_args)
    } else {
        (python3, base_args)
    };

    Ok(LocalLaunchPlan {
        program,
        args,
        working_dir,
        wineprefix,
        shader_cache_dir,
        proton_dir,
        env_pairs,
    })
}

fn resolve_proton_dir(
    paths: &LocalRuntimePaths,
    global: &LocalRuntimeSettings,
    game: &LocalGameRuntimeSettings,
    installed: &[dolphin_domain::InstalledProtonInfo],
) -> Result<PathBuf, BackendError> {
    let pinned = game
        .proton_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| ("per-game", s))
        .or_else(|| {
            global
                .default_proton_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| ("global default", s))
        });

    if let Some((source, folder)) = pinned {
        if folder == "." || folder == ".." || folder.contains('/') || folder.contains('\\') {
            return Err(BackendError::Validation(format!(
                "Invalid {source} Proton folder name: '{folder}'"
            )));
        }
        let dir = paths.compat_dir.join(folder);
        if !dir.is_dir() || !is_valid_proton_dir(&dir) {
            return Err(BackendError::Validation(format!(
                "Pinned {source} Proton '{folder}' is missing inside Dolphin's local runtime. Update it in Game Settings or Settings -> Setup Local Game."
            )));
        }
        return Ok(dir);
    }

    let first = installed.first().ok_or_else(|| {
        BackendError::Validation(
            "No local Proton build is installed. Install one in Settings -> Setup Local Game."
                .to_string(),
        )
    })?;
    Ok(PathBuf::from(&first.path))
}

fn is_blocked_host_runtime_env(key: &str) -> bool {
    key == "UMU_NO_RUNTIME"
        || key == "UMU_USE_STEAM"
        || key.starts_with("STEAM_COMPAT_")
        || key.starts_with("STEAM_RUNTIME")
}

fn set_env(pairs: &mut Vec<(String, String)>, key: impl Into<String>, value: impl Into<String>) {
    let k = key.into();
    let v = value.into();
    if let Some((_, existing)) = pairs.iter_mut().find(|(ek, _)| ek == &k) {
        *existing = v;
    } else {
        pairs.push((k, v));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use dolphin_domain::SteamRtVariant;

    use super::*;

    fn make_exec(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn setup_ready_env(tmp: &Path) -> (LocalRuntimePaths, PathBuf, PathBuf) {
        let paths = LocalRuntimePaths::from_roots(
            tmp.join("data/local-runtime"),
            tmp.join("cache/local-runtime"),
        );
        make_exec(&paths.umu_bin);
        let variant = SteamRtVariant::SteamRt4;
        let dir = paths.umu_dir.join(variant.folder_name());
        fs::create_dir_all(dir.join("pressure-vessel")).unwrap();
        fs::create_dir_all(dir.join(format!("{}0.1", variant.platform_prefix()))).unwrap();
        fs::write(dir.join(".installed.ok"), b"").unwrap();
        fs::write(dir.join("VERSIONS.txt"), b"ok\n").unwrap();
        for folder in ["GE-Proton9-25", "Proton-CachyOS-9.0"] {
            let p = paths.compat_dir.join(folder);
            fs::create_dir_all(&p).unwrap();
            make_exec(&p.join("proton"));
            fs::write(p.join("version"), b"1\n").unwrap();
        }
        let prefixes = tmp.join("prefixes");
        let exe = tmp.join("games/demo/game.exe");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, b"MZ").unwrap();
        (paths, prefixes, exe)
    }

    fn env_map(plan: &LocalLaunchPlan) -> HashMap<String, String> {
        plan.env_pairs.iter().cloned().collect()
    }

    #[test]
    fn generate_umu_game_id_is_deterministic_and_formatted() {
        let id1 = generate_umu_game_id("local-abc");
        let id2 = generate_umu_game_id("local-abc");
        let id3 = generate_umu_game_id("local-xyz");
        assert_eq!(id1, id2);
        assert_ne!(id1, id3);
        assert!(id1.starts_with("umu-dolphin"));
        assert_eq!(id1.len(), "umu-dolphin".len() + 8);
    }

    #[test]
    fn launch_pinned_missing_proton_or_steamrt_fails_without_fallback() {
        let tmp = tempfile::tempdir().unwrap();
        let (paths, prefixes, exe) = setup_ready_env(tmp.path());

        let err = build_local_launch_plan(LocalLaunchRequest {
            paths: &paths,
            prefixes_base: &prefixes,
            install_id: "g1",
            executable: &exe,
            global: &LocalRuntimeSettings::default(),
            game: &LocalGameRuntimeSettings {
                proton_name: Some("GE-Proton-Deleted".into()),
                ..Default::default()
            },
            user_args: vec![],
            base_env_pairs: vec![],
            user_env_pairs: vec![],
            enable_gamescope: false,
            gamescope_args: vec![],
            debug_log: false,
        })
        .unwrap_err();
        assert!(err.to_string().contains("GE-Proton-Deleted"));

        let err_rt = build_local_launch_plan(LocalLaunchRequest {
            paths: &paths,
            prefixes_base: &prefixes,
            install_id: "g1",
            executable: &exe,
            global: &LocalRuntimeSettings::default(),
            game: &LocalGameRuntimeSettings {
                steamrt: Some(SteamRtVariant::SteamRt3),
                ..Default::default()
            },
            user_args: vec![],
            base_env_pairs: vec![],
            user_env_pairs: vec![],
            enable_gamescope: false,
            gamescope_args: vec![],
            debug_log: false,
        })
        .unwrap_err();
        assert!(err_rt.to_string().to_ascii_lowercase().contains("steamrt3"));
    }

    #[test]
    fn launch_global_default_missing_fails_and_both_none_picks_first_installed() {
        let tmp = tempfile::tempdir().unwrap();
        let (paths, prefixes, exe) = setup_ready_env(tmp.path());

        assert!(
            build_local_launch_plan(LocalLaunchRequest {
                paths: &paths,
                prefixes_base: &prefixes,
                install_id: "g1",
                executable: &exe,
                global: &LocalRuntimeSettings {
                    default_proton_name: Some("DW-Proton-Missing".into()),
                    ..Default::default()
                },
                game: &LocalGameRuntimeSettings::default(),
                user_args: vec![],
                base_env_pairs: vec![],
                user_env_pairs: vec![],
                enable_gamescope: false,
                gamescope_args: vec![],
                debug_log: false,
            })
            .is_err()
        );

        let plan = build_local_launch_plan(LocalLaunchRequest {
            paths: &paths,
            prefixes_base: &prefixes,
            install_id: "g1",
            executable: &exe,
            global: &LocalRuntimeSettings::default(),
            game: &LocalGameRuntimeSettings::default(),
            user_args: vec![],
            base_env_pairs: vec![],
            user_env_pairs: vec![],
            enable_gamescope: false,
            gamescope_args: vec![],
            debug_log: false,
        })
        .unwrap();
        assert_eq!(plan.proton_dir, paths.compat_dir.join("GE-Proton9-25"));
    }

    #[test]
    fn launch_pins_isolation_vars_over_user_env_and_handles_optional_flags_and_gamescope() {
        let tmp = tempfile::tempdir().unwrap();
        let (paths, prefixes, exe) = setup_ready_env(tmp.path());

        fs::create_dir_all(&paths.be_dir).unwrap();
        fs::write(paths.be_dir.join("BEClient.so"), b"be").unwrap();
        fs::create_dir_all(&paths.eac_dir).unwrap();
        fs::write(paths.eac_dir.join("easyanticheat.so"), b"eac").unwrap();
        fs::create_dir_all(&paths.voices_dir).unwrap();
        fs::write(paths.voices_dir.join("en_US-libritts_r-medium.onnx"), b"onnx").unwrap();
        fs::write(paths.voices_dir.join("en_US-libritts_r-medium.onnx.json"), b"{}").unwrap();

        let plan = build_local_launch_plan(LocalLaunchRequest {
            paths: &paths,
            prefixes_base: &prefixes,
            install_id: "local-1",
            executable: &exe,
            global: &LocalRuntimeSettings::default(),
            game: &LocalGameRuntimeSettings {
                proton_name: Some("Proton-CachyOS-9.0".into()),
                enable_wayland: true,
                prefer_sdl: true,
                use_wow64: true,
                enable_anticheat: true,
                enable_voices: true,
                ..Default::default()
            },
            user_args: vec!["--windowed".into()],
            base_env_pairs: vec![
                ("MANGOHUD".into(), "1".into()),
                ("STEAM_COMPAT_SHADER_PATH".into(), "/isolated/shadercache".into()),
            ],
            user_env_pairs: vec![
                ("UMU_FOLDERS_PATH".into(), "/evil/host".into()),
                ("XDG_DATA_HOME".into(), "/evil/data".into()),
                ("XDG_CACHE_HOME".into(), "/evil/cache".into()),
                ("TMPDIR".into(), "/evil/tmp".into()),
                ("UMU_RUNTIME_UPDATE".into(), "1".into()),
                ("WINEPREFIX".into(), "/evil/prefixes/shared".into()),
                ("PROTONPATH".into(), "GE-Proton".into()),
                ("RUNTIMEPATH".into(), "sniper".into()),
                ("UMU_NO_PROTON".into(), "1".into()),
                ("UMU_NO_RUNTIME".into(), "1".into()),
                ("UMU_USE_STEAM".into(), "1".into()),
                ("STEAM_COMPAT_DATA_PATH".into(), "/host/steam".into()),
                ("STEAM_COMPAT_SHADER_PATH".into(), "/evil/shadercache".into()),
                ("STEAM_RUNTIME".into(), "/host/steamrt".into()),
                ("STEAM_RUNTIME_PREFER_HOST_LIBRARIES".into(), "1".into()),
                ("UMU_ZENITY".into(), "1".into()),
                ("GAMEID".into(), "umu-custom123".into()),
                ("CUSTOM_VAR".into(), "hello".into()),
            ],
            enable_gamescope: true,
            gamescope_args: vec!["-w".into(), "1280".into(), "-h".into(), "720".into()],
            debug_log: false,
        })
        .unwrap();

        assert_eq!(plan.program, PathBuf::from("gamescope"));
        assert!(plan.args.contains(&"--".to_string()));
        assert!(plan.args.contains(&"--windowed".to_string()));
        assert_eq!(plan.working_dir, exe.parent().unwrap());
        assert_eq!(plan.wineprefix, prefixes.join("local/local-1"));
        assert_eq!(plan.shader_cache_dir, prefixes.join("local/local-1/shadercache"));

        let env = env_map(&plan);
        assert_eq!(env.get("UMU_FOLDERS_PATH"), Some(&paths.root.to_string_lossy().to_string()));
        assert_eq!(env.get("XDG_DATA_HOME"), Some(&paths.xdg_data_home.to_string_lossy().to_string()));
        assert_eq!(env.get("XDG_CACHE_HOME"), Some(&paths.cache_dir.to_string_lossy().to_string()));
        assert_eq!(env.get("TMPDIR"), Some(&paths.tmp_dir.to_string_lossy().to_string()));
        assert_eq!(env.get("UMU_RUNTIME_UPDATE"), Some(&"0".to_string()));
        assert_eq!(env.get("WINEPREFIX"), Some(&plan.wineprefix.to_string_lossy().to_string()));
        assert_eq!(env.get("RUNTIMEPATH"), Some(&"steamrt4".to_string()));
        assert_eq!(
            env.get("PROTONPATH"),
            Some(
                &paths
                    .compat_dir
                    .join("Proton-CachyOS-9.0")
                    .to_string_lossy()
                    .to_string()
            )
        );
        assert_eq!(env.get("UMU_NO_PROTON"), Some(&String::new()));
        assert!(!env.contains_key("UMU_NO_RUNTIME"));
        assert!(!env.contains_key("UMU_USE_STEAM"));
        assert!(!env.contains_key("STEAM_COMPAT_DATA_PATH"));
        assert_eq!(
            env.get("STEAM_COMPAT_SHADER_PATH"),
            Some(&"/isolated/shadercache".to_string())
        );
        assert!(!env.contains_key("STEAM_RUNTIME"));
        assert!(!env.contains_key("STEAM_RUNTIME_PREFER_HOST_LIBRARIES"));
        assert_eq!(env.get("UMU_ZENITY"), Some(&String::new()));
        assert_eq!(env.get("GAMEID"), Some(&"umu-custom123".to_string()));
        assert_eq!(env.get("PROTON_EAC_RUNTIME"), Some(&paths.eac_dir.to_string_lossy().to_string()));
        assert_eq!(env.get("PROTON_BATTLEYE_RUNTIME"), Some(&paths.be_dir.to_string_lossy().to_string()));
        assert_eq!(env.get("PROTON_VOICE_FILES"), Some(&paths.voices_dir.to_string_lossy().to_string()));
        assert_eq!(env.get("PROTON_ENABLE_WAYLAND"), Some(&"1".to_string()));
        assert_eq!(env.get("PROTON_PREFER_SDL"), Some(&"1".to_string()));
        assert_eq!(env.get("PROTON_USE_WOW64"), Some(&"1".to_string()));
        assert_eq!(env.get("MANGOHUD"), Some(&"1".to_string()));
        assert_eq!(env.get("CUSTOM_VAR"), Some(&"hello".to_string()));
        assert_ne!(env.get("UMU_LOG").map(String::as_str), Some("1"));
    }

    #[test]
    fn launch_sets_umu_log_only_when_debug_log_true() {
        let tmp = tempfile::tempdir().unwrap();
        let (paths, prefixes, exe) = setup_ready_env(tmp.path());

        let plan_off = build_local_launch_plan(LocalLaunchRequest {
            paths: &paths,
            prefixes_base: &prefixes,
            install_id: "g1",
            executable: &exe,
            global: &LocalRuntimeSettings::default(),
            game: &LocalGameRuntimeSettings::default(),
            user_args: vec![],
            base_env_pairs: vec![],
            user_env_pairs: vec![],
            enable_gamescope: false,
            gamescope_args: vec![],
            debug_log: false,
        })
        .unwrap();
        assert!(!env_map(&plan_off).contains_key("UMU_LOG"));

        let plan_on = build_local_launch_plan(LocalLaunchRequest {
            paths: &paths,
            prefixes_base: &prefixes,
            install_id: "g1",
            executable: &exe,
            global: &LocalRuntimeSettings::default(),
            game: &LocalGameRuntimeSettings::default(),
            user_args: vec![],
            base_env_pairs: vec![],
            user_env_pairs: vec![],
            enable_gamescope: false,
            gamescope_args: vec![],
            debug_log: true,
        })
        .unwrap();
        assert_eq!(env_map(&plan_on).get("UMU_LOG"), Some(&"1".to_string()));
    }

    #[test]
    fn launch_omits_optional_env_vars_when_enabled_but_not_installed() {
        let tmp = tempfile::tempdir().unwrap();
        let (paths, prefixes, exe) = setup_ready_env(tmp.path());

        let plan = build_local_launch_plan(LocalLaunchRequest {
            paths: &paths,
            prefixes_base: &prefixes,
            install_id: "g1",
            executable: &exe,
            global: &LocalRuntimeSettings::default(),
            game: &LocalGameRuntimeSettings {
                enable_anticheat: true,
                enable_voices: true,
                ..Default::default()
            },
            user_args: vec![],
            base_env_pairs: vec![],
            user_env_pairs: vec![],
            enable_gamescope: false,
            gamescope_args: vec![],
            debug_log: false,
        })
        .unwrap();

        let env = env_map(&plan);
        assert!(!env.contains_key("PROTON_EAC_RUNTIME"));
        assert!(!env.contains_key("PROTON_BATTLEYE_RUNTIME"));
        assert!(!env.contains_key("PROTON_VOICE_FILES"));
    }

    #[test]
    fn launch_honors_enable_wayland_toggle_and_user_env_override() {
        let tmp = tempfile::tempdir().unwrap();
        let (paths, prefixes, exe) = setup_ready_env(tmp.path());

        let plan_off = build_local_launch_plan(LocalLaunchRequest {
            paths: &paths,
            prefixes_base: &prefixes,
            install_id: "g1",
            executable: &exe,
            global: &LocalRuntimeSettings::default(),
            game: &LocalGameRuntimeSettings {
                enable_wayland: false,
                ..Default::default()
            },
            user_args: vec![],
            base_env_pairs: vec![],
            user_env_pairs: vec![],
            enable_gamescope: false,
            gamescope_args: vec![],
            debug_log: false,
        })
        .unwrap();
        assert!(!env_map(&plan_off).contains_key("PROTON_ENABLE_WAYLAND"));

        let plan_override = build_local_launch_plan(LocalLaunchRequest {
            paths: &paths,
            prefixes_base: &prefixes,
            install_id: "g1",
            executable: &exe,
            global: &LocalRuntimeSettings::default(),
            game: &LocalGameRuntimeSettings {
                enable_wayland: true,
                ..Default::default()
            },
            user_args: vec![],
            base_env_pairs: vec![],
            user_env_pairs: vec![("PROTON_ENABLE_WAYLAND".into(), "0".into())],
            enable_gamescope: false,
            gamescope_args: vec![],
            debug_log: false,
        })
        .unwrap();
        assert_eq!(
            env_map(&plan_override).get("PROTON_ENABLE_WAYLAND"),
            Some(&"0".to_string())
        );
    }

    #[test]
    fn build_local_launch_plan_with_status_reuses_precomputed_status() {
        let tmp = tempfile::tempdir().unwrap();
        let (paths, prefixes, exe) = setup_ready_env(tmp.path());
        let precomputed = probe_local_runtime(&paths);
        let plan_with_status = build_local_launch_plan_with_status(
            LocalLaunchRequest {
                paths: &paths,
                prefixes_base: &prefixes,
                install_id: "g1",
                executable: &exe,
                global: &LocalRuntimeSettings::default(),
                game: &LocalGameRuntimeSettings::default(),
                user_args: vec![],
                base_env_pairs: vec![],
                user_env_pairs: vec![],
                enable_gamescope: false,
                gamescope_args: vec![],
                debug_log: false,
            },
            &precomputed,
        )
        .unwrap();
        let plan_default = build_local_launch_plan(LocalLaunchRequest {
            paths: &paths,
            prefixes_base: &prefixes,
            install_id: "g1",
            executable: &exe,
            global: &LocalRuntimeSettings::default(),
            game: &LocalGameRuntimeSettings::default(),
            user_args: vec![],
            base_env_pairs: vec![],
            user_env_pairs: vec![],
            enable_gamescope: false,
            gamescope_args: vec![],
            debug_log: false,
        })
        .unwrap();
        assert_eq!(plan_with_status, plan_default);
    }
}
