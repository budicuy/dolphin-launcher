//! Isolated local game runtime orchestrator (`umu-run`, SteamRT, Proton variants,
//! optional `BE`/`EAC`/`Voices`, 15-minute release cache, and local game launch lifecycle).
//!
//! All files live strictly under `<data_dir>/local-runtime/`, `<cache_dir>/local-runtime/`,
//! and `<prefixes_base>/local/<install_id>/` (or a validated custom prefix). Never touches
//! `~/.local/share/umu`, `~/.local/share/Steam`, Flatpak Steam, `~/Faugus`, or `prefixes/shared/`.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use dolphin_backend_api::BackendFuture;
use dolphin_domain::{
    AfterLaunchAction, BackendError, BackendEvent, FAUGUS_COMPONENTS_LATEST_API,
    LocalRuntimeOpState, LocalRuntimeOverview, LocalRuntimeSettings, PIPER_VOICE_JSON_URL,
    PIPER_VOICE_ONNX_URL, ProtonVariant, ReleaseCatalogState, RunningState, SteamRtVariant,
    UMU_LAUNCHER_RELEASES_API,
};
use dolphin_local_runtime::archive::extract_umu_run_from_zipapp_tar;
use dolphin_local_runtime::cache::select_umu_zipapp_asset;
use dolphin_local_runtime::{
    LocalLaunchRequest, LocalRuntimePaths, build_local_launch_plan, download_file_with_progress,
    download_single_file_atomic, extract_component_archive_atomic, extract_proton_archive_atomic,
    fetch_latest_release_cached, fetch_proton_releases_cached, fetch_steamrt_download_size_cached,
    find_steamrt_parts_downloaded_bytes, install_or_update_steamrt, load_cached_proton_releases,
    load_cached_steamrt_size, probe_local_runtime, remove_steamrt_dir, select_component_asset,
    select_umu_run_asset,
};
use dolphin_storage::{LinuxDirs, PersistedInstall, atomic_write_bytes};
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::ops::launch_ops::{apply_dolphin_hud_env_vars, apply_shader_cache_env_vars};
use crate::{
    LinuxBackend, LinuxBackendInner, PersistedSessionInfo, attach_persisted_session_with_options,
    parse_env_vars, parse_launch_args,
};

const MAX_STDERR_TAIL_LINES: usize = 80;
const PIPER_VOICE_ONNX_NAME: &str = "en_US-libritts_r-medium.onnx";
const PIPER_VOICE_JSON_NAME: &str = "en_US-libritts_r-medium.onnx.json";

/// Active runtime metadata tracked per running local game session so `remove_proton`
/// and `remove_steamrt` reject deleting assets currently in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveLocalRuntime {
    pub proton_folder: String,
    pub steamrt: SteamRtVariant,
}

/// In-memory state for local runtime operations and cached upstream release metadata.
#[derive(Debug, Default)]
pub struct LocalRuntimeInnerState {
    pub op_state: LocalRuntimeOpState,
    pub releases: BTreeMap<ProtonVariant, ReleaseCatalogState>,
    pub umu_latest_version: Option<String>,
    pub umu_latest_url: Option<String>,
    pub umu_latest_size_bytes: Option<u64>,
    pub umu_refresh_in_secs: u64,
    pub steamrt4_download_size_bytes: Option<u64>,
    pub steamrt3_download_size_bytes: Option<u64>,
    pub components_latest_version: Option<String>,
    pub components_be_url: Option<String>,
    pub components_eac_url: Option<String>,
    pub components_refresh_in_secs: u64,
}

/// RAII guard serializing active local-runtime download/extract/SteamRT operations
/// and clearing the active cancellation token even on early return or panic.
struct AtomicFlagGuard<'a> {
    flag: &'a AtomicBool,
    cancel_slot: &'a Mutex<Option<Arc<AtomicBool>>>,
    cancel: Arc<AtomicBool>,
}

impl<'a> AtomicFlagGuard<'a> {
    fn try_acquire(
        flag: &'a AtomicBool,
        cancel_slot: &'a Mutex<Option<Arc<AtomicBool>>>,
    ) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| {
                let cancel = Arc::new(AtomicBool::new(false));
                *cancel_slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(Arc::clone(&cancel));
                Self {
                    flag,
                    cancel_slot,
                    cancel,
                }
            })
    }

    fn cancel_token(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }
}

impl Drop for AtomicFlagGuard<'_> {
    fn drop(&mut self) {
        *self.cancel_slot.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.flag.store(false, Ordering::Release);
    }
}

pub(crate) fn local_runtime_paths(dirs: &LinuxDirs) -> LocalRuntimePaths {
    LocalRuntimePaths::from_dirs(dirs)
}

fn is_auto_network_disabled() -> bool {
    std::env::var("DOLPHIN_DISABLE_AUTO_NETWORK")
        .map(|v| v.trim() == "1")
        .unwrap_or(false)
}

fn is_debug_log_enabled() -> bool {
    std::env::var("DOLPHIN_DEBUG_LOG").is_ok_and(|v| v == "1")
}

fn acquire_op_guard(inner: &LinuxBackendInner) -> Result<AtomicFlagGuard<'_>, BackendError> {
    AtomicFlagGuard::try_acquire(&inner.local_runtime_op_in_progress, &inner.local_runtime_cancel)
        .ok_or_else(|| {
            BackendError::Validation(
                "Another local runtime operation is already in progress.".to_string(),
            )
        })
}

fn validate_safe_folder_name(name: &str) -> Result<String, BackendError> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
    {
        return Err(BackendError::Validation(format!(
            "Invalid Proton folder name '{name}'"
        )));
    }
    Ok(trimmed.to_string())
}

fn is_proton_in_use(inner: &LinuxBackendInner, folder_name: &str) -> bool {
    let running = inner
        .running_installs
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    let active = inner
        .active_local_runtimes
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    active.iter().any(|(install_id, rt)| {
        rt.proton_folder == folder_name
            && running.get(install_id).copied().unwrap_or(RunningState::Idle) != RunningState::Idle
    })
}

fn is_any_local_game_running(inner: &LinuxBackendInner) -> bool {
    let running = inner
        .running_installs
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    let active = inner
        .active_local_runtimes
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    active.keys().any(|install_id| {
        running.get(install_id).copied().unwrap_or(RunningState::Idle) != RunningState::Idle
    })
}

fn is_steamrt_in_use(inner: &LinuxBackendInner, variant: SteamRtVariant) -> bool {
    let running = inner
        .running_installs
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    let active = inner
        .active_local_runtimes
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    active.iter().any(|(install_id, rt)| {
        rt.steamrt == variant
            && running.get(install_id).copied().unwrap_or(RunningState::Idle) != RunningState::Idle
    })
}

/// Builds a fresh [`LocalRuntimeOverview`] by probing disk strictly inside Dolphin's isolated
/// local-runtime directories and combining with in-memory op/release cache state.
pub(crate) fn build_overview_snapshot(inner: &LinuxBackendInner) -> LocalRuntimeOverview {
    let paths = local_runtime_paths(&inner.config.dirs);
    let mut status = probe_local_runtime(&paths);
    let (
        op_state,
        releases,
        umu_latest_version,
        umu_latest_size_bytes,
        steamrt4_download_size_bytes,
        steamrt3_download_size_bytes,
        umu_refresh_in_secs,
        components_refresh_in_secs,
    ) = {
        let st = inner
            .local_runtime_state
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        (
            st.op_state.clone(),
            st.releases.clone(),
            st.umu_latest_version.clone(),
            st.umu_latest_size_bytes,
            st.steamrt4_download_size_bytes,
            st.steamrt3_download_size_bytes,
            st.umu_refresh_in_secs,
            st.components_refresh_in_secs,
        )
    };
    status.umu_latest_version = umu_latest_version;
    status.umu_latest_size_bytes = umu_latest_size_bytes;
    status.steamrt4_download_size_bytes = steamrt4_download_size_bytes;
    status.steamrt3_download_size_bytes = steamrt3_download_size_bytes;
    let settings = inner
        .schema
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .global
        .local_runtime
        .to_domain();

    LocalRuntimeOverview {
        status,
        settings,
        op_state,
        releases,
        umu_refresh_in_secs,
        components_refresh_in_secs,
    }
}

pub(crate) fn emit_local_runtime_overview(inner: &LinuxBackendInner) -> LocalRuntimeOverview {
    let overview = build_overview_snapshot(inner);
    inner.emit(BackendEvent::LocalRuntimeUpdated(overview.clone()));
    overview
}

fn set_op_state_and_emit(inner: &LinuxBackendInner, op_state: LocalRuntimeOpState) {
    {
        let mut st = inner
            .local_runtime_state
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        st.op_state = op_state;
    }
    let _ = emit_local_runtime_overview(inner);
}

/// Runs fast synchronous local disk probe and loads cached release metadata on startup,
/// then spawns a non-blocking background fetch obeying the 15-minute disk cache TTL
/// (unless `DOLPHIN_DISABLE_AUTO_NETWORK=1`).
pub(crate) fn init_local_runtime_on_startup(inner: &Arc<LinuxBackendInner>) {
    let paths = local_runtime_paths(&inner.config.dirs);
    let mut cached_releases = BTreeMap::new();
    for variant in ProtonVariant::ALL {
        if let Some(catalog) = load_cached_proton_releases(&paths.releases_cache_dir, variant) {
            cached_releases.insert(variant, catalog);
        }
    }
    let rt4_cached_sz = load_cached_steamrt_size(&paths.releases_cache_dir, SteamRtVariant::SteamRt4);
    let rt3_cached_sz = load_cached_steamrt_size(&paths.releases_cache_dir, SteamRtVariant::SteamRt3);
    {
        let mut st = inner
            .local_runtime_state
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        st.releases = cached_releases;
        st.steamrt4_download_size_bytes = rt4_cached_sz;
        st.steamrt3_download_size_bytes = rt3_cached_sz;
    }
    // Synchronously verify local readiness without touching the network.
    let _ = probe_local_runtime(&paths);

    if is_auto_network_disabled() {
        return;
    }

    let inner_bg = Arc::clone(inner);
    inner.handle.spawn(async move {
        let _ = fetch_all_release_metadata(&inner_bg, None).await;
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UmuAssetKind {
    ZipappTar,
    StandaloneBin,
}

fn select_preferred_umu_asset(
    assets: &[(String, String, u64)],
) -> Option<(&str, &str, u64, UmuAssetKind)> {
    if let Some((name, url, sz)) = select_umu_zipapp_asset(assets) {
        Some((name, url, sz, UmuAssetKind::ZipappTar))
    } else {
        select_umu_run_asset(assets)
            .map(|(name, url, sz)| (name, url, sz, UmuAssetKind::StandaloneBin))
    }
}

/// Fetches cached release metadata for `umu-run`, `faugus-components`, and all 4 Proton variants
/// (or a single `variant_filter`). Strictly obeys the 15-minute disk cache TTL, sends zero
/// `GITHUB_TOKEN`/`Authorization`, and silently serves stale cache on 403/429/offline.
pub(crate) async fn fetch_all_release_metadata(
    inner: &LinuxBackendInner,
    variant_filter: Option<ProtonVariant>,
) -> LocalRuntimeOverview {
    let paths = local_runtime_paths(&inner.config.dirs);
    let cache_dir = &paths.releases_cache_dir;

    let umu_state =
        fetch_latest_release_cached(&inner.http, cache_dir, "umu", UMU_LAUNCHER_RELEASES_API).await;
    let components_state = fetch_latest_release_cached(
        &inner.http,
        cache_dir,
        "faugus-components",
        FAUGUS_COMPONENTS_LATEST_API,
    )
    .await;

    let rt4_size =
        fetch_steamrt_download_size_cached(&inner.http, cache_dir, SteamRtVariant::SteamRt4).await;
    let rt3_size =
        fetch_steamrt_download_size_cached(&inner.http, cache_dir, SteamRtVariant::SteamRt3).await;

    let variants: Vec<ProtonVariant> = match variant_filter {
        Some(v) => vec![v],
        None => ProtonVariant::ALL.to_vec(),
    };
    let mut updated_catalogs = Vec::with_capacity(variants.len());
    for variant in variants {
        let cat = fetch_proton_releases_cached(&inner.http, cache_dir, variant, None).await;
        updated_catalogs.push((variant, cat));
    }

    {
        let mut st = inner
            .local_runtime_state
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        st.umu_latest_version = umu_state.tag.clone();
        let umu_asset = select_preferred_umu_asset(&umu_state.assets);
        st.umu_latest_url = umu_asset.map(|(_, url, _, _)| url.to_string());
        st.umu_latest_size_bytes = umu_asset.map(|(_, _, sz, _)| sz).filter(|&sz| sz > 0);
        st.umu_refresh_in_secs = umu_state.next_refresh_in_secs;
        if rt4_size.is_some() {
            st.steamrt4_download_size_bytes = rt4_size;
        }
        if rt3_size.is_some() {
            st.steamrt3_download_size_bytes = rt3_size;
        }

        st.components_latest_version = components_state.tag.clone();
        st.components_be_url =
            select_component_asset(&components_state.assets, "be.tar.gz").map(|(_, u, _)| u.to_string());
        st.components_eac_url =
            select_component_asset(&components_state.assets, "eac.tar.gz").map(|(_, u, _)| u.to_string());
        st.components_refresh_in_secs = components_state.next_refresh_in_secs;

        for (variant, cat) in updated_catalogs {
            st.releases.insert(variant, cat);
        }
    }

    emit_local_runtime_overview(inner)
}

fn temp_archive_path(paths: &LocalRuntimePaths, stem: &str, ext: &str) -> PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let safe_stem: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect();
    paths.tmp_dir.join(format!("{safe_stem}-{ts}{ext}"))
}

fn archive_extension_for_name(asset_name: &str) -> &'static str {
    let lower = asset_name.to_ascii_lowercase();
    if lower.ends_with(".tar.xz") {
        ".tar.xz"
    } else if lower.ends_with(".tar.gz") {
        ".tar.gz"
    } else {
        ".tar"
    }
}

fn make_progress_cb(
    inner: &Arc<LinuxBackendInner>,
    target: String,
    message: String,
) -> Arc<dyn Fn(u64, Option<u64>) + Send + Sync> {
    let inner_cb = Arc::clone(inner);
    let last_emit_ms = Arc::new(std::sync::atomic::AtomicU64::new(0));
    Arc::new(move |downloaded, total| {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let prev = last_emit_ms.load(Ordering::Relaxed);
        let is_done = total.is_some_and(|t| downloaded >= t);
        if downloaded > 0 && !is_done && now_ms.saturating_sub(prev) < 120 {
            return;
        }
        last_emit_ms.store(now_ms, Ordering::Relaxed);
        set_op_state_and_emit(
            &inner_cb,
            LocalRuntimeOpState::Downloading {
                target: target.clone(),
                downloaded_bytes: downloaded,
                total_bytes: total,
                message: message.clone(),
            },
        );
    })
}

fn fail_op(inner: &LinuxBackendInner, message: String) -> BackendError {
    set_op_state_and_emit(
        inner,
        LocalRuntimeOpState::Failed {
            message: message.clone(),
        },
    );
    inner.emit(BackendEvent::error_toast("Local runtime error", message.clone()));
    BackendError::Runtime(message)
}

/// Launches a local `.exe` game exclusively through `umu-run` (`dolphin-local-runtime`).
/// Never touches `Dolphin-Proton`, `prefixes/shared/`, or catalog bridges (`nte`/`endfield`/`silver_palace`/`xxmi`).
pub(crate) async fn launch_local_game(
    inner: Arc<LinuxBackendInner>,
    inst: PersistedInstall,
    after_launch: AfterLaunchAction,
    allow_downloads_while_playing: bool,
    default_prefix_dir: String,
) -> Result<(), BackendError> {
    let paths = local_runtime_paths(&inner.config.dirs);
    paths.ensure_base_dirs().map_err(|e| {
        BackendError::Io(format!("Failed to prepare local runtime directories: {e}"))
    })?;

    // Validate readiness before touching executable or prefix paths.
    let status = probe_local_runtime(&paths);
    if !status.is_ready {
        return Err(BackendError::Validation(format!(
            "Local game runtime is not ready (missing: {}). Open Settings -> Setup Local Game.",
            status.missing_requirements.join(", ")
        )));
    }

    let raw_executable = PathBuf::from(&inst.executable_path);
    if !raw_executable.exists() {
        return Err(BackendError::NotFound(format!(
            "Executable not found at {}",
            raw_executable.display()
        )));
    }

    let prefixes_base = if default_prefix_dir.trim().is_empty() {
        inner.config.dirs.prefixes_dir()
    } else {
        PathBuf::from(default_prefix_dir.trim())
    };
    let global_lr = inner
        .schema
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .global
        .local_runtime
        .to_domain();
    let mut game_lr = inst.settings.local_runtime.to_domain();
    game_lr.enable_wayland = inst.settings.resolved_enable_wayland(&inst.game_id);

    let resolved_prefix = LocalRuntimePaths::resolve_local_game_prefix(
        &prefixes_base,
        &inst.id,
        game_lr.prefix_path.as_deref(),
    )?;
    let local_shader_dir = LocalRuntimePaths::resolve_local_shader_cache_dir(&resolved_prefix);

    let mut env_map = BTreeMap::new();
    if inst.settings.mangohud {
        env_map.insert("MANGOHUD".to_string(), "1".to_string());
    }
    if inst.settings.gamemode {
        env_map.insert("GAMEMODERUN".to_string(), "1".to_string());
    }
    apply_shader_cache_env_vars(
        &mut env_map,
        &local_shader_dir,
        inst.settings.shader_cache_size_gb,
    );
    if inst.settings.dolphin_hud {
        let hud_status = crate::ops::hud_ops::probe_dolphin_hud_for_settings(
            &inner.config.dirs,
            crate::ops::proton_ops::current_exe_dir().as_deref(),
        );
        if hud_status.health == dolphin_domain::DolphinHudHealth::Healthy
            && let Some(hud_path_str) = hud_status.path.as_deref()
        {
            let hud_dir = PathBuf::from(hud_path_str);
            let lib_so = hud_dir.join(crate::ops::hud_ops::HUD_LIB_FILENAME);
            apply_dolphin_hud_env_vars(
                &mut env_map,
                &hud_dir,
                &lib_so,
                std::env::var("LD_PRELOAD").ok().as_deref(),
                std::env::var("VK_ADD_IMPLICIT_LAYER_PATH").ok().as_deref(),
            );
            crate::ops::hud_ops::sync_user_vulkan_implicit_layer_manifest(&lib_so);
        }
    }

    let base_env_pairs: Vec<(String, String)> = env_map.into_iter().collect();
    let user_env_pairs = parse_env_vars(&inst.settings.env_vars)?;
    let user_args = parse_launch_args(&inst.settings.launch_args)?;
    let gamescope_args = parse_launch_args(&inst.settings.gamescope_args)?;
    let debug_log = is_debug_log_enabled();
    let resolved_steamrt = game_lr.steamrt.unwrap_or(global_lr.default_steamrt);

    let plan = build_local_launch_plan(LocalLaunchRequest {
        paths: &paths,
        prefixes_base: &prefixes_base,
        install_id: &inst.id,
        executable: &raw_executable,
        global: &global_lr,
        game: &game_lr,
        user_args,
        base_env_pairs,
        user_env_pairs,
        enable_gamescope: inst.settings.gamescope,
        gamescope_args,
        debug_log,
    })?;

    std::fs::create_dir_all(&plan.wineprefix).map_err(|e| {
        BackendError::Io(format!(
            "Failed to create local prefix directory {}: {e}",
            plan.wineprefix.display()
        ))
    })?;
    std::fs::create_dir_all(&plan.shader_cache_dir).map_err(|e| {
        BackendError::Io(format!(
            "Failed to create local shader cache directory {}: {e}",
            plan.shader_cache_dir.display()
        ))
    })?;

    let exit_after_launch = after_launch.exits_launcher();
    let terminate_on_drop = after_launch == AfterLaunchAction::KeepOpen;

    if !allow_downloads_while_playing
        && inner
            .queue
            .pause_all_active_and_queued(&|ev| inner.emit(ev))
            > 0
    {
        inner.download_slots.notify.notify_waiters();
        if exit_after_launch {
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        }
    }

    let connectivity = *inner
        .connectivity
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    inner.set_install_running_state(&inst.id, RunningState::Launching);

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let session_token = format!("hx-local-{}-{nanos}", std::process::id());
    let proton_folder = plan
        .proton_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();

    let mut cmd = tokio::process::Command::new(&plan.program);
    cmd.args(&plan.args)
        .current_dir(&plan.working_dir)
        .env_remove("UMU_NO_RUNTIME")
        .env_remove("UMU_NO_PROTON");
    for (k, v) in &plan.env_pairs {
        if k == "UMU_NO_PROTON" && v.is_empty() {
            cmd.env_remove("UMU_NO_PROTON");
        } else {
            cmd.env(k, v);
        }
    }
    cmd.env("DOLPHIN_SESSION_ID", &session_token);
    #[cfg(unix)]
    cmd.process_group(0);

    let sanitized_id = dolphin_storage::sanitize_session_filename(&inst.id);
    let session_file = inner.config.dirs.active_session_file_for(&inst.id);
    let log_file_path = inner
        .config
        .dirs
        .cache_dir
        .join(format!("game-session-{sanitized_id}.log"));

    if exit_after_launch {
        cmd.stdin(Stdio::null());
        cmd.stdout(Stdio::null());
        cmd.stderr(Stdio::null());
    } else if debug_log {
        let log_file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&log_file_path)
            .map_err(|e| BackendError::Io(format!("Failed to open debug game log: {e}")))?;
        let stderr_file = log_file
            .try_clone()
            .map_err(|e| BackendError::Io(format!("Failed to clone debug game log handle: {e}")))?;
        cmd.stdin(Stdio::null());
        cmd.stdout(Stdio::from(log_file));
        cmd.stderr(Stdio::from(stderr_file));
    } else {
        cmd.stdin(Stdio::null());
        cmd.stdout(Stdio::null());
        cmd.stderr(Stdio::piped());
    }

    // Track active runtime BEFORE spawning so remove_proton/remove_steamrt cannot race
    // during the `Launching` window. Removed explicitly on spawn error and by
    // `launch_reset_guard` when state transitions back to `Idle`.
    {
        let mut active = inner
            .active_local_runtimes
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        active.insert(
            inst.id.clone(),
            ActiveLocalRuntime {
                proton_folder,
                steamrt: resolved_steamrt,
            },
        );
    }

    let mut child = cmd.spawn().map_err(|e| {
        inner
            .active_local_runtimes
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&inst.id);
        inner.emit(BackendEvent::error_toast(
            "Failed to spawn local game process",
            e.to_string(),
        ));
        BackendError::Runtime(format!("Failed to spawn local game process: {e}"))
    })?;

    let info = PersistedSessionInfo {
        install_id: inst.id.clone(),
        session_token: session_token.clone(),
        pgid: child.id(),
        wineprefix: plan.wineprefix.clone(),
        proton_path: plan.proton_dir.clone(),
        executable: raw_executable.clone(),
        tracked_child_exe: None,
    };
    info.save_to_file(&session_file);

    inner.set_install_running_state(&inst.id, RunningState::Running);

    let stderr_pipe = child.stderr.take();
    let inner_for_attach = Arc::clone(&inner);
    let attach_install_id = inst.id.clone();
    let attach_token = session_token.clone();
    let session = attach_persisted_session_with_options(
        info.clone(),
        session_file.clone(),
        connectivity,
        terminate_on_drop && !exit_after_launch,
        move |event| {
            if let BackendEvent::SessionChanged {
                running,
                connectivity,
            } = event
            {
                *inner_for_attach
                    .connectivity
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = connectivity;
                if running == RunningState::Idle
                    && !inner_for_attach
                        .remove_launch_handle_if_token(&attach_install_id, &attach_token)
                {
                    return;
                }
                inner_for_attach.set_install_running_state(&attach_install_id, running);
            } else {
                inner_for_attach.emit(event);
            }
        },
    );
    inner
        .active_launch_handles
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(inst.id.clone(), session);

    if exit_after_launch {
        inner.emit(BackendEvent::ExitRequested);
    } else {
        // Reap child process, drain bounded stderr tail in memory (no SSD log unless debug_log),
        // and clean up session/handle state cleanly when the game exits.
        let inner_reap = Arc::clone(&inner);
        let reap_install_id = inst.id.clone();
        let reap_token = session_token.clone();
        let reap_session_file = session_file.clone();
        inner.handle.spawn(async move {
            let stderr_task = tokio::spawn(async move {
                let mut tail: VecDeque<String> = VecDeque::with_capacity(MAX_STDERR_TAIL_LINES);
                if let Some(stderr) = stderr_pipe {
                    let mut lines = BufReader::new(stderr).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        if tail.len() >= MAX_STDERR_TAIL_LINES {
                            tail.pop_front();
                        }
                        tail.push_back(line);
                    }
                }
                tail.into_iter().collect::<Vec<_>>().join("\n")
            });

            let wait_res = child.wait().await;
            let stderr_tail = stderr_task.await.unwrap_or_default();

            let removed_handle = {
                let mut handles = inner_reap
                    .active_launch_handles
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                let matches = handles
                    .get(&reap_install_id)
                    .and_then(|s| s.session_token())
                    == Some(reap_token.as_str());
                if matches {
                    handles.remove(&reap_install_id)
                } else {
                    None
                }
            };
            let was_cancelled = removed_handle.is_none();
            if let Some(session) = removed_handle {
                session.handle.abort();
                PersistedSessionInfo::remove_file_if_token(&reap_session_file, &reap_token);
                inner_reap.set_install_running_state(&reap_install_id, RunningState::Idle);
            }

            if was_cancelled {
                return;
            }
            match wait_res {
                Ok(exit_status) if !exit_status.success() => {
                    let msg = match exit_status.code() {
                        Some(code) => format!("Local game exited with error code {code}"),
                        None => "Local game terminated abnormally".to_string(),
                    };
                    let detail = (!stderr_tail.trim().is_empty()).then_some(stderr_tail);
                    inner_reap.emit(BackendEvent::Toast {
                        message: msg,
                        is_error: true,
                        detail_log: detail,
                    });
                }
                Err(err) => {
                    inner_reap.emit(BackendEvent::error_toast(
                        "Error waiting for local game process",
                        err.to_string(),
                    ));
                }
                _ => {}
            }
        });
    }

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let cards = {
        let mut guard = inner.schema.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(entry) = guard.installs.iter_mut().find(|entry| entry.id == inst.id) {
            entry.last_played_at = Some(now_ms);
            let _ = inner.store.save_atomic(&guard);
            let (cards, _) = inner.sync_cards_and_selected_details(&guard);
            Some(cards)
        } else {
            None
        }
    };
    if let Some(cards) = cards {
        inner.emit(BackendEvent::LibrarySynced(cards));
    }

    Ok(())
}

impl LinuxBackend {
    pub(crate) fn get_local_runtime_overview_impl(
        &self,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.bridge(|inner| async move { Ok(build_overview_snapshot(&inner)) })
    }

    pub(crate) fn refresh_local_runtime_releases_impl(
        &self,
        variant: Option<ProtonVariant>,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.bridge(move |inner| async move {
            Ok(fetch_all_release_metadata(&inner, variant).await)
        })
    }

    pub(crate) fn install_or_update_umu_impl(
        &self,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.bridge(|inner| async move {
            let guard = acquire_op_guard(&inner)?;
            let cancel = guard.cancel_token();
            let paths = local_runtime_paths(&inner.config.dirs);
            paths
                .ensure_base_dirs()
                .map_err(|e| fail_op(&inner, format!("Failed creating runtime dirs: {e}")))?;

            let umu_state = fetch_latest_release_cached(
                &inner.http,
                &paths.releases_cache_dir,
                "umu",
                UMU_LAUNCHER_RELEASES_API,
            )
            .await;
            let (tag, url, asset_size, asset_kind) = match (
                umu_state.tag.clone(),
                select_preferred_umu_asset(&umu_state.assets)
                    .map(|(_, u, sz, kind)| (u.to_string(), sz, kind)),
            ) {
                (Some(tag), Some((url, sz, kind))) => (tag, url, sz, kind),
                _ => {
                    let notice = umu_state
                        .error_notice
                        .unwrap_or_else(|| "umu-run asset not found in upstream release".into());
                    return Err(fail_op(&inner, notice));
                }
            };

            let cb = make_progress_cb(
                &inner,
                "umu-run".to_string(),
                format!("Downloading umu-run {tag}..."),
            );
            match asset_kind {
                UmuAssetKind::ZipappTar => {
                    let tmp_archive = temp_archive_path(&paths, "umu-launcher", ".tar.part");
                    let dl_res = download_file_with_progress(
                        &inner.http,
                        &url,
                        &tmp_archive,
                        cancel.as_ref(),
                        cb.as_ref(),
                    )
                    .await;
                    if let Err(err) = dl_res {
                        let _ = std::fs::remove_file(&tmp_archive);
                        return Err(fail_op(&inner, err));
                    }

                    set_op_state_and_emit(
                        &inner,
                        LocalRuntimeOpState::Extracting {
                            target: "umu-run".to_string(),
                        },
                    );

                    let archive_for_extract = tmp_archive.clone();
                    let dest_bin = paths.umu_bin.clone();
                    let extract_res = tokio::task::spawn_blocking(move || {
                        extract_umu_run_from_zipapp_tar(&archive_for_extract, &dest_bin)
                    })
                    .await
                    .map_err(|e| format!("Extraction task failed: {e}"))
                    .and_then(|r| r);
                    let _ = std::fs::remove_file(&tmp_archive);
                    if let Err(err) = extract_res {
                        return Err(fail_op(&inner, err));
                    }
                }
                UmuAssetKind::StandaloneBin => {
                    download_single_file_atomic(
                        &inner.http,
                        &url,
                        &paths.umu_bin,
                        true,
                        cancel.as_ref(),
                        cb.as_ref(),
                    )
                    .await
                    .map_err(|e| fail_op(&inner, e))?;
                }
            }

            atomic_write_bytes(&paths.umu_version_file, tag.as_bytes())
                .map_err(|e| fail_op(&inner, format!("Failed writing umu-run version: {e}")))?;

            {
                let mut st = inner
                    .local_runtime_state
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                st.umu_latest_version = Some(tag.clone());
                st.umu_latest_url = Some(url);
                st.umu_latest_size_bytes = (asset_size > 0).then_some(asset_size);
                st.umu_refresh_in_secs = umu_state.next_refresh_in_secs;
                st.op_state = LocalRuntimeOpState::Idle;
            }
            drop(guard);
            let overview = emit_local_runtime_overview(&inner);
            inner.emit(BackendEvent::info_toast(format!("Installed umu-run {tag}")));
            Ok(overview)
        })
    }

    pub(crate) fn remove_umu_impl(
        &self,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.bridge(|inner| async move {
            if is_any_local_game_running(&inner) {
                return Err(BackendError::Validation(
                    "Cannot remove umu-run while a local game is running.".to_string(),
                ));
            }
            let _guard = acquire_op_guard(&inner)?;
            let paths = local_runtime_paths(&inner.config.dirs);
            for target in [&paths.umu_bin, &paths.umu_version_file] {
                if let Err(err) = std::fs::remove_file(target)
                    && err.kind() != std::io::ErrorKind::NotFound
                {
                    return Err(BackendError::Io(format!(
                        "Failed removing {}: {err}",
                        target.display()
                    )));
                }
            }
            drop(_guard);
            let overview = emit_local_runtime_overview(&inner);
            inner.emit(BackendEvent::info_toast("Removed umu-run"));
            Ok(overview)
        })
    }

    pub(crate) fn install_or_update_steamrt_impl(
        &self,
        variant: SteamRtVariant,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.bridge(move |inner| async move {
            let guard = acquire_op_guard(&inner)?;
            let cancel = guard.cancel_token();
            let paths = local_runtime_paths(&inner.config.dirs);
            paths
                .ensure_base_dirs()
                .map_err(|e| fail_op(&inner, format!("Failed creating runtime dirs: {e}")))?;

            let known_total_bytes = {
                let st = inner
                    .local_runtime_state
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                match variant {
                    SteamRtVariant::SteamRt4 => st.steamrt4_download_size_bytes,
                    SteamRtVariant::SteamRt3 => st.steamrt3_download_size_bytes,
                }
            };
            let total_bytes = match known_total_bytes {
                Some(n) => Some(n),
                None => {
                    let fetched = fetch_steamrt_download_size_cached(
                        &inner.http,
                        &paths.releases_cache_dir,
                        variant,
                    )
                    .await;
                    if let Some(n) = fetched {
                        let mut st = inner
                            .local_runtime_state
                            .lock()
                            .unwrap_or_else(|p| p.into_inner());
                        match variant {
                            SteamRtVariant::SteamRt4 => st.steamrt4_download_size_bytes = Some(n),
                            SteamRtVariant::SteamRt3 => st.steamrt3_download_size_bytes = Some(n),
                        }
                    }
                    fetched
                }
            };

            let phase_post_download = Arc::new(AtomicBool::new(false));
            set_op_state_and_emit(
                &inner,
                LocalRuntimeOpState::Downloading {
                    target: variant.folder_name().to_string(),
                    downloaded_bytes: 0,
                    total_bytes,
                    message: format!("Downloading {}...", variant.folder_name()),
                },
            );

            // Poll the real `.parts` file written by `umu-run` under our pinned TMPDIR/cache
            // so SteamRT downloads display real downloaded bytes & percentage.
            let poll_inner = Arc::clone(&inner);
            let poll_paths = paths.clone();
            let poll_phase = Arc::clone(&phase_post_download);
            let poll_cancel = Arc::clone(&cancel);
            let poll_handle = tokio::spawn(async move {
                let mut last_bytes = 0u64;
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    if poll_phase.load(Ordering::Acquire) || poll_cancel.load(Ordering::Acquire) {
                        break;
                    }
                    let current = find_steamrt_parts_downloaded_bytes(&poll_paths);
                    if current > last_bytes {
                        last_bytes = current;
                        set_op_state_and_emit(
                            &poll_inner,
                            LocalRuntimeOpState::Downloading {
                                target: variant.folder_name().to_string(),
                                downloaded_bytes: current,
                                total_bytes,
                                message: format!("Downloading {}...", variant.folder_name()),
                            },
                        );
                    }
                }
            });

            let inner_line = Arc::clone(&inner);
            let line_phase = Arc::clone(&phase_post_download);
            let on_line: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |line: String| {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    return;
                }
                let lower = trimmed.to_ascii_lowercase();
                if lower.contains("sha256")
                    || lower.contains("mtree")
                    || lower.contains("verify")
                    || lower.contains("extract")
                    || lower.contains("unpack")
                {
                    line_phase.store(true, Ordering::Release);
                    set_op_state_and_emit(
                        &inner_line,
                        LocalRuntimeOpState::SettingUpSteamRt {
                            variant,
                            message: trimmed.to_string(),
                        },
                    );
                }
            });

            let res = install_or_update_steamrt(&paths, variant, cancel, on_line).await;
            phase_post_download.store(true, Ordering::Release);
            poll_handle.abort();
            if let Err(err) = res {
                return Err(fail_op(&inner, err.to_string()));
            }

            {
                let mut st = inner
                    .local_runtime_state
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                st.op_state = LocalRuntimeOpState::Idle;
            }
            drop(guard);
            let overview = emit_local_runtime_overview(&inner);
            inner.emit(BackendEvent::info_toast(format!(
                "{} is ready",
                variant.label()
            )));
            Ok(overview)
        })
    }

    pub(crate) fn remove_steamrt_impl(
        &self,
        variant: SteamRtVariant,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.bridge(move |inner| async move {
            if is_steamrt_in_use(&inner, variant) {
                return Err(BackendError::Validation(format!(
                    "Cannot remove {} while a running local game is using it.",
                    variant.folder_name()
                )));
            }
            let _guard = acquire_op_guard(&inner)?;
            let paths = local_runtime_paths(&inner.config.dirs);
            remove_steamrt_dir(&paths, variant)?;
            drop(_guard);
            let overview = emit_local_runtime_overview(&inner);
            inner.emit(BackendEvent::info_toast(format!(
                "Removed {}",
                variant.folder_name()
            )));
            Ok(overview)
        })
    }

    pub(crate) fn install_proton_release_impl(
        &self,
        variant: ProtonVariant,
        tag: String,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.bridge(move |inner| async move {
            let guard = acquire_op_guard(&inner)?;
            let cancel = guard.cancel_token();
            let paths = local_runtime_paths(&inner.config.dirs);
            paths
                .ensure_base_dirs()
                .map_err(|e| fail_op(&inner, format!("Failed creating runtime dirs: {e}")))?;

            let catalog = {
                let existing = inner
                    .local_runtime_state
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .releases
                    .get(&variant)
                    .cloned();
                match existing.filter(|c| !c.entries.is_empty()) {
                    Some(cat) => cat,
                    None => {
                        let fetched = fetch_proton_releases_cached(
                            &inner.http,
                            &paths.releases_cache_dir,
                            variant,
                            None,
                        )
                        .await;
                        inner
                            .local_runtime_state
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .releases
                            .insert(variant, fetched.clone());
                        fetched
                    }
                }
            };

            let target_tag = tag.trim();
            let entry = if target_tag.is_empty() || target_tag.eq_ignore_ascii_case("latest") {
                catalog.entries.first().cloned()
            } else {
                catalog
                    .entries
                    .iter()
                    .find(|e| e.tag_name == target_tag || e.display_name == target_tag)
                    .cloned()
            }
            .ok_or_else(|| {
                fail_op(
                    &inner,
                    format!("Release '{target_tag}' not found for {}", variant.label()),
                )
            })?;

            let ext = archive_extension_for_name(&entry.asset_name);
            let archive_path = temp_archive_path(&paths, &entry.display_name, ext);
            let cb = make_progress_cb(
                &inner,
                entry.display_name.clone(),
                format!("Downloading {}...", entry.display_name),
            );
            let dl_res = download_file_with_progress(
                &inner.http,
                &entry.download_url,
                &archive_path,
                cancel.as_ref(),
                cb.as_ref(),
            )
            .await;
            if let Err(err) = dl_res {
                let _ = std::fs::remove_file(&archive_path);
                return Err(fail_op(&inner, err));
            }

            set_op_state_and_emit(
                &inner,
                LocalRuntimeOpState::Extracting {
                    target: entry.display_name.clone(),
                },
            );

            let compat_dir = paths.compat_dir.clone();
            let folder_name = entry.display_name.clone();
            let archive_for_extract = archive_path.clone();
            let cancel_for_extract = Arc::clone(&cancel);
            let extract_res = tokio::task::spawn_blocking(move || {
                extract_proton_archive_atomic(
                    &archive_for_extract,
                    &compat_dir,
                    &folder_name,
                    cancel_for_extract.as_ref(),
                )
            })
            .await
            .map_err(|e| format!("Extraction task failed: {e}"))
            .and_then(|r| r);

            let _ = std::fs::remove_file(&archive_path);
            if let Err(err) = extract_res {
                return Err(fail_op(&inner, err));
            }

            {
                let mut st = inner
                    .local_runtime_state
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                st.op_state = LocalRuntimeOpState::Idle;
            }
            drop(guard);
            let overview = emit_local_runtime_overview(&inner);
            inner.emit(BackendEvent::info_toast(format!(
                "Installed {}",
                entry.display_name
            )));
            Ok(overview)
        })
    }

    pub(crate) fn remove_proton_impl(
        &self,
        folder_name: String,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.bridge(move |inner| async move {
            let safe_name = validate_safe_folder_name(&folder_name)?;
            if is_proton_in_use(&inner, &safe_name) {
                return Err(BackendError::Validation(format!(
                    "Cannot remove '{safe_name}' while a running local game is using it."
                )));
            }
            let _guard = acquire_op_guard(&inner)?;
            let paths = local_runtime_paths(&inner.config.dirs);
            let target = paths.compat_dir.join(&safe_name);
            if target.parent() != Some(paths.compat_dir.as_path()) {
                return Err(BackendError::Validation(format!(
                    "Invalid Proton path '{safe_name}'"
                )));
            }
            if target.symlink_metadata().is_err() {
                return Err(BackendError::NotFound(format!(
                    "Proton build '{safe_name}' is not installed."
                )));
            }

            if target
                .symlink_metadata()
                .is_ok_and(|m| m.file_type().is_symlink() || m.is_file())
            {
                std::fs::remove_file(&target).map_err(|e| {
                    BackendError::Io(format!("Failed removing Proton '{safe_name}': {e}"))
                })?;
            } else {
                std::fs::remove_dir_all(&target).map_err(|e| {
                    BackendError::Io(format!("Failed removing Proton '{safe_name}': {e}"))
                })?;
            }

            // If the removed build matched global default_proton_name, clear it to None & save.
            let cleared_default = {
                let mut guard = inner.schema.lock().unwrap_or_else(|p| p.into_inner());
                if guard.global.local_runtime.default_proton_name.as_deref()
                    == Some(safe_name.as_str())
                {
                    guard.global.local_runtime.default_proton_name = None;
                    inner.store.save_atomic(&guard)?;
                    Some(guard.global.to_domain())
                } else {
                    None
                }
            };
            if let Some(domain_global) = cleared_default {
                inner.emit(BackendEvent::GlobalSettingsUpdated(domain_global));
            }

            let overview = emit_local_runtime_overview(&inner);
            inner.emit(BackendEvent::info_toast(format!("Removed {safe_name}")));
            Ok(overview)
        })
    }

    pub(crate) fn install_or_update_anticheat_impl(
        &self,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.bridge(|inner| async move {
            let guard = acquire_op_guard(&inner)?;
            let cancel = guard.cancel_token();
            let paths = local_runtime_paths(&inner.config.dirs);
            paths
                .ensure_base_dirs()
                .map_err(|e| fail_op(&inner, format!("Failed creating runtime dirs: {e}")))?;

            let comp_state = fetch_latest_release_cached(
                &inner.http,
                &paths.releases_cache_dir,
                "faugus-components",
                FAUGUS_COMPONENTS_LATEST_API,
            )
            .await;
            let be_url = select_component_asset(&comp_state.assets, "be.tar.gz")
                .map(|(_, u, _)| u.to_string())
                .ok_or_else(|| fail_op(&inner, "be.tar.gz not found in Faugus/components".into()))?;
            let eac_url = select_component_asset(&comp_state.assets, "eac.tar.gz")
                .map(|(_, u, _)| u.to_string())
                .ok_or_else(|| fail_op(&inner, "eac.tar.gz not found in Faugus/components".into()))?;

            for (label, url, target_dir) in [
                ("BattlEye", be_url, paths.be_dir.clone()),
                ("Easy Anti-Cheat", eac_url, paths.eac_dir.clone()),
            ] {
                let tmp_path = temp_archive_path(&paths, label, ".tar.gz");
                let cb = make_progress_cb(
                    &inner,
                    "Anti-Cheat".to_string(),
                    format!("Downloading {label} runtime..."),
                );
                let dl_res = download_file_with_progress(
                    &inner.http,
                    &url,
                    &tmp_path,
                    cancel.as_ref(),
                    cb.as_ref(),
                )
                .await;
                if let Err(err) = dl_res {
                    let _ = std::fs::remove_file(&tmp_path);
                    return Err(fail_op(&inner, err));
                }
                set_op_state_and_emit(
                    &inner,
                    LocalRuntimeOpState::Extracting {
                        target: label.to_string(),
                    },
                );
                let tmp_for_ext = tmp_path.clone();
                let cancel_for_ext = Arc::clone(&cancel);
                let ext_res = tokio::task::spawn_blocking(move || {
                    extract_component_archive_atomic(
                        &tmp_for_ext,
                        &target_dir,
                        cancel_for_ext.as_ref(),
                    )
                })
                .await
                .map_err(|e| format!("Extraction task failed: {e}"))
                .and_then(|r| r);
                let _ = std::fs::remove_file(&tmp_path);
                if let Err(err) = ext_res {
                    return Err(fail_op(&inner, err));
                }
            }

            if let Some(ref tag) = comp_state.tag {
                let _ = atomic_write_bytes(&paths.components_version_file, tag.as_bytes());
            }

            {
                let mut st = inner
                    .local_runtime_state
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                st.components_latest_version = comp_state.tag.clone();
                st.components_refresh_in_secs = comp_state.next_refresh_in_secs;
                st.op_state = LocalRuntimeOpState::Idle;
            }
            drop(guard);
            let overview = emit_local_runtime_overview(&inner);
            inner.emit(BackendEvent::info_toast(
                "Installed Anti-Cheat runtimes (BE + EAC)",
            ));
            Ok(overview)
        })
    }

    pub(crate) fn remove_anticheat_impl(
        &self,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.bridge(|inner| async move {
            let _guard = acquire_op_guard(&inner)?;
            let paths = local_runtime_paths(&inner.config.dirs);
            for dir in [&paths.be_dir, &paths.eac_dir] {
                if dir.exists() {
                    std::fs::remove_dir_all(dir).map_err(|e| {
                        BackendError::Io(format!("Failed removing {}: {e}", dir.display()))
                    })?;
                }
            }
            if paths.components_version_file.exists() {
                let _ = std::fs::remove_file(&paths.components_version_file);
            }
            drop(_guard);
            let overview = emit_local_runtime_overview(&inner);
            inner.emit(BackendEvent::info_toast("Removed Anti-Cheat runtimes"));
            Ok(overview)
        })
    }

    pub(crate) fn install_or_update_voices_impl(
        &self,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.bridge(|inner| async move {
            let guard = acquire_op_guard(&inner)?;
            let cancel = guard.cancel_token();
            let paths = local_runtime_paths(&inner.config.dirs);
            paths
                .ensure_base_dirs()
                .map_err(|e| fail_op(&inner, format!("Failed creating runtime dirs: {e}")))?;

            for (name, url) in [
                (PIPER_VOICE_ONNX_NAME, PIPER_VOICE_ONNX_URL),
                (PIPER_VOICE_JSON_NAME, PIPER_VOICE_JSON_URL),
            ] {
                let dest = paths.voices_dir.join(name);
                let cb = make_progress_cb(
                    &inner,
                    "Voices".to_string(),
                    format!("Downloading {name}..."),
                );
                download_single_file_atomic(
                    &inner.http,
                    url,
                    &dest,
                    false,
                    cancel.as_ref(),
                    cb.as_ref(),
                )
                .await
                .map_err(|e| fail_op(&inner, e))?;
            }

            {
                let mut st = inner
                    .local_runtime_state
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                st.op_state = LocalRuntimeOpState::Idle;
            }
            drop(guard);
            let overview = emit_local_runtime_overview(&inner);
            inner.emit(BackendEvent::info_toast("Installed Proton voice files"));
            Ok(overview)
        })
    }

    pub(crate) fn remove_voices_impl(
        &self,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.bridge(|inner| async move {
            let _guard = acquire_op_guard(&inner)?;
            let paths = local_runtime_paths(&inner.config.dirs);
            if paths.voices_dir.exists() {
                std::fs::remove_dir_all(&paths.voices_dir).map_err(|e| {
                    BackendError::Io(format!("Failed removing voices directory: {e}"))
                })?;
            }
            drop(_guard);
            let overview = emit_local_runtime_overview(&inner);
            inner.emit(BackendEvent::info_toast("Removed Proton voice files"));
            Ok(overview)
        })
    }

    pub(crate) fn cancel_local_runtime_operation_impl(
        &self,
    ) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(|inner| async move {
            let slot = inner
                .local_runtime_cancel
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            if let Some(flag) = slot {
                flag.store(true, Ordering::Release);
            }
            Ok(())
        })
    }

    pub(crate) fn open_local_runtime_dir_impl(&self) -> BackendFuture<Result<(), BackendError>> {
        self.bridge(|inner| async move {
            let paths = local_runtime_paths(&inner.config.dirs);
            paths
                .ensure_base_dirs()
                .map_err(|e| BackendError::Io(format!("Failed creating runtime dirs: {e}")))?;
            if let Ok(mut child) = tokio::process::Command::new("xdg-open")
                .arg(&paths.root)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                tokio::spawn(async move {
                    let _ = child.wait().await;
                });
            }
            Ok(())
        })
    }

    pub(crate) fn update_local_runtime_settings_impl(
        &self,
        settings: LocalRuntimeSettings,
    ) -> BackendFuture<Result<LocalRuntimeOverview, BackendError>> {
        self.bridge(move |inner| async move {
            let domain_global = {
                let mut guard = inner.schema.lock().unwrap_or_else(|p| p.into_inner());
                guard.global.local_runtime = (&settings).into();
                inner.store.save_atomic(&guard)?;
                guard.global.to_domain()
            };
            inner.emit(BackendEvent::GlobalSettingsUpdated(domain_global));
            let overview = emit_local_runtime_overview(&inner);
            inner.emit(BackendEvent::info_toast("Local runtime settings saved"));
            Ok(overview)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LinuxBackendConfig;
    use dolphin_backend_api::LauncherBackend;
    use std::os::unix::fs::PermissionsExt;

    fn make_ready_local_runtime(dirs: &LinuxDirs, proton_folder: &str) -> LocalRuntimePaths {
        let paths = LocalRuntimePaths::from_dirs(dirs);
        paths.ensure_base_dirs().expect("ensure_base_dirs");
        std::fs::write(&paths.umu_bin, b"#!/bin/sh\n").expect("write umu-run");
        let mut perms = std::fs::metadata(&paths.umu_bin)
            .expect("metadata")
            .permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&paths.umu_bin, perms).expect("chmod");
        std::fs::write(&paths.umu_version_file, b"1.4.4").expect("write umu ver");

        let srt4 = paths.steamrt_dir(SteamRtVariant::SteamRt4);
        std::fs::create_dir_all(srt4.join("pressure-vessel")).expect("pv");
        std::fs::create_dir_all(srt4.join("steamrt4_platform_1.0")).expect("platform");
        std::fs::write(srt4.join(".installed.ok"), b"ok").expect("ok");
        std::fs::write(srt4.join("VERSIONS.txt"), b"v1").expect("versions");

        let proton_dir = paths.compat_dir.join(proton_folder);
        std::fs::create_dir_all(&proton_dir).expect("proton dir");
        std::fs::write(proton_dir.join("proton"), b"#!/bin/sh\n").expect("proton bin");
        std::fs::write(proton_dir.join("version"), b"10.0-1").expect("proton ver");
        paths
    }

    #[tokio::test]
    async fn remove_proton_rejects_when_local_game_running() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let paths = make_ready_local_runtime(&dirs, "GE-Proton9-25");
        let backend =
            LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs)).expect("backend");

        backend
            .inner
            .running_installs
            .lock()
            .unwrap()
            .insert("local-test".to_string(), RunningState::Running);
        backend.inner.active_local_runtimes.lock().unwrap().insert(
            "local-test".to_string(),
            ActiveLocalRuntime {
                proton_folder: "GE-Proton9-25".to_string(),
                steamrt: SteamRtVariant::SteamRt4,
            },
        );

        let err = backend
            .remove_proton("GE-Proton9-25".to_string())
            .await
            .expect_err("must reject removing active proton");
        assert!(
            matches!(err, BackendError::Validation(ref msg) if msg.contains("running")),
            "unexpected error: {err:?}"
        );
        assert!(
            paths.compat_dir.join("GE-Proton9-25").exists(),
            "proton dir must remain intact"
        );
    }

    #[tokio::test]
    async fn remove_steamrt_rejects_when_local_game_running() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let paths = make_ready_local_runtime(&dirs, "GE-Proton9-25");
        let backend =
            LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs)).expect("backend");

        backend
            .inner
            .running_installs
            .lock()
            .unwrap()
            .insert("local-test".to_string(), RunningState::Running);
        backend.inner.active_local_runtimes.lock().unwrap().insert(
            "local-test".to_string(),
            ActiveLocalRuntime {
                proton_folder: "GE-Proton9-25".to_string(),
                steamrt: SteamRtVariant::SteamRt4,
            },
        );

        let err = backend
            .remove_steamrt(SteamRtVariant::SteamRt4)
            .await
            .expect_err("must reject removing active steamrt");
        assert!(
            matches!(err, BackendError::Validation(ref msg) if msg.contains("running")),
            "unexpected error: {err:?}"
        );
        assert!(paths.steamrt_dir(SteamRtVariant::SteamRt4).exists());
    }

    #[tokio::test]
    async fn remove_umu_rejects_when_local_game_running() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let paths = make_ready_local_runtime(&dirs, "GE-Proton9-25");
        let backend =
            LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs)).expect("backend");

        backend
            .inner
            .running_installs
            .lock()
            .unwrap()
            .insert("local-test".to_string(), RunningState::Running);
        backend.inner.active_local_runtimes.lock().unwrap().insert(
            "local-test".to_string(),
            ActiveLocalRuntime {
                proton_folder: "GE-Proton9-25".to_string(),
                steamrt: SteamRtVariant::SteamRt4,
            },
        );

        let err = backend
            .remove_umu()
            .await
            .expect_err("must reject removing umu-run while a local game is running");
        assert!(
            matches!(err, BackendError::Validation(ref msg) if msg.contains("running")),
            "unexpected error: {err:?}"
        );
        assert!(paths.umu_bin.exists());
        assert!(paths.umu_version_file.exists());
    }

    #[tokio::test]
    async fn remove_umu_deletes_bin_and_version_when_idle() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let paths = make_ready_local_runtime(&dirs, "GE-Proton9-25");
        let backend =
            LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs)).expect("backend");
        let rx = backend.subscribe_events();

        let overview = backend.remove_umu().await.expect("remove umu");
        assert!(!paths.umu_bin.exists());
        assert!(!paths.umu_version_file.exists());
        assert!(!overview.status.umu_installed);
        assert!(!overview.status.is_ready);
        assert!(overview
            .status
            .missing_requirements
            .iter()
            .any(|m| m == "umu-run"));
        assert!(
            paths.steamrt_dir(SteamRtVariant::SteamRt4).exists(),
            "steamrt4 must remain intact"
        );
        assert!(
            paths.compat_dir.join("GE-Proton9-25").exists(),
            "proton dir must remain intact"
        );

        let mut saw_update = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, BackendEvent::LocalRuntimeUpdated(_)) {
                saw_update = true;
            }
        }
        assert!(saw_update, "must emit LocalRuntimeUpdated event");
    }

    #[tokio::test]
    async fn remove_default_proton_clears_default_proton_name_and_saves() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let paths = make_ready_local_runtime(&dirs, "GE-Proton9-25");
        let config = LinuxBackendConfig::with_dirs(dirs);
        let backend = LinuxBackend::with_config(config.clone()).expect("backend");

        backend
            .update_local_runtime_settings(LocalRuntimeSettings {
                default_proton_name: Some("GE-Proton9-25".to_string()),
                default_steamrt: SteamRtVariant::SteamRt4,
                default_anticheat_enabled: false,
                default_voices_enabled: false,
            })
            .await
            .expect("save settings");

        let overview = backend
            .remove_proton("GE-Proton9-25".to_string())
            .await
            .expect("remove default proton");
        assert!(!paths.compat_dir.join("GE-Proton9-25").exists());
        assert_eq!(overview.settings.default_proton_name, None);

        // Reload from disk and verify config.json persisted None.
        let reloaded = LinuxBackend::with_config(config).expect("reloaded backend");
        let reloaded_overview = reloaded
            .get_local_runtime_overview()
            .await
            .expect("overview");
        assert_eq!(reloaded_overview.settings.default_proton_name, None);
    }

    #[tokio::test]
    async fn startup_probe_is_ready_synchronously_without_network() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dirs = LinuxDirs {
            config_dir: tmp.path().join("config"),
            data_dir: tmp.path().join("data"),
            cache_dir: tmp.path().join("cache"),
        };
        let _paths = make_ready_local_runtime(&dirs, "GE-Proton9-25");
        let backend =
            LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs)).expect("backend");

        let overview = backend
            .get_local_runtime_overview()
            .await
            .expect("overview");
        assert!(overview.status.umu_installed);
        assert!(overview.status.steamrt4_installed);
        assert_eq!(overview.status.installed_protons.len(), 1);
        assert_eq!(overview.status.installed_protons[0].folder_name, "GE-Proton9-25");
        if overview.status.has_python3 {
            assert!(overview.status.is_ready);
        } else {
            assert!(!overview.status.is_ready);
        }
    }
}
