//! Native game execution engine using `Dolphin Proton`, env/args parsing,
//! and process lifecycle monitoring.

pub mod bootstrap;
pub mod env;
pub mod game_rules;
pub mod spawn;

pub use bootstrap::{
    REQUIRED_PROTON_RUNTIME_FILES, bootstrap_game_prefix, is_portable_exe_dir, is_version_newer,
    probe_dolphin_proton, probe_dolphin_proton_for_settings, read_proton_version,
    resolve_dolphin_proton_root, resolve_dolphin_proton_root_for_settings,
    resolve_dolphin_proton_root_with_candidates, resolve_proton_install_base,
    validate_dolphin_proton_root_deep,
};
pub use env::{LaunchPlan, LauncherService, parse_env_vars, parse_launch_args, prepare_launch_plan};
pub use spawn::{
    PersistedSessionInfo, RunningProcessSession, TrackedChildExitMonitor,
    attach_persisted_session, attach_persisted_session_with_options, collect_descendants,
    environ_matches_session, find_primary_session_pid, find_session_pids, find_session_pids_scoped,
    is_pid_alive_non_zombie, is_session_alive, is_shared_wine_daemon_cmdline,
    load_all_live_sessions, session_has_matching_process, session_has_tracked_child,
    spawn_and_track_game, spawn_and_track_game_to_log, spawn_and_track_game_with_options,
    terminate_session_processes, terminate_session_processes_with_options,
};

#[cfg(test)]
mod tests;
