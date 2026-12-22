//! Game launch environment/argument parsing and `LaunchPlan` preparation.

use std::path::{Path, PathBuf};

use dolphin_domain::{BackendError, BackendEvent, ConnectivityStatus};
use dolphin_wine_prefix::resolve_effective_wineprefix;

use crate::spawn::{
    PersistedSessionInfo, RunningProcessSession, attach_persisted_session,
    attach_persisted_session_with_options, is_session_alive, spawn_and_track_game,
    spawn_and_track_game_to_log, spawn_and_track_game_with_options, terminate_session_processes,
};

/// Zero-sized facade exposing game launch planning and session lifecycle methods.
#[derive(Debug, Clone, Copy, Default)]
pub struct LauncherService;

impl LauncherService {
    pub fn prepare_plan(
        executable: impl AsRef<Path>,
        prefix_dir: impl AsRef<Path>,
        proton_path: impl AsRef<Path>,
        launch_args: &str,
        env_vars: &str,
        exit_after_launch: bool,
    ) -> Result<LaunchPlan, BackendError> {
        prepare_launch_plan(
            executable,
            prefix_dir,
            proton_path,
            launch_args,
            env_vars,
            exit_after_launch,
        )
    }

    pub fn spawn(
        install_id: String,
        session_file: PathBuf,
        plan: LaunchPlan,
        connectivity: ConnectivityStatus,
        on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
    ) -> Result<RunningProcessSession, BackendError> {
        spawn_and_track_game(install_id, session_file, plan, connectivity, on_event)
    }

    pub fn spawn_with_options(
        install_id: String,
        session_file: PathBuf,
        plan: LaunchPlan,
        connectivity: ConnectivityStatus,
        null_stdio: bool,
        on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
    ) -> Result<RunningProcessSession, BackendError> {
        spawn_and_track_game_with_options(
            install_id,
            session_file,
            plan,
            connectivity,
            null_stdio,
            on_event,
        )
    }

    pub fn spawn_to_log(
        install_id: String,
        session_file: PathBuf,
        log_file: PathBuf,
        plan: LaunchPlan,
        connectivity: ConnectivityStatus,
        on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
    ) -> Result<RunningProcessSession, BackendError> {
        spawn_and_track_game_to_log(
            install_id,
            session_file,
            log_file,
            plan,
            connectivity,
            on_event,
        )
    }

    pub fn attach_persisted(
        info: PersistedSessionInfo,
        session_file: PathBuf,
        connectivity: ConnectivityStatus,
        on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
    ) -> RunningProcessSession {
        attach_persisted_session(info, session_file, connectivity, on_event)
    }

    pub fn attach_persisted_with_options(
        info: PersistedSessionInfo,
        session_file: PathBuf,
        connectivity: ConnectivityStatus,
        terminate_on_drop: bool,
        on_event: impl Fn(BackendEvent) + Send + Sync + 'static,
    ) -> RunningProcessSession {
        attach_persisted_session_with_options(
            info,
            session_file,
            connectivity,
            terminate_on_drop,
            on_event,
        )
    }

    pub fn is_session_alive(info: &PersistedSessionInfo) -> bool {
        is_session_alive(info)
    }

    pub fn terminate_session(info: &PersistedSessionInfo) {
        terminate_session_processes(info);
    }
}

/// Complete execution plan for launching a game directly through native `Dolphin Proton`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchPlan {
    pub executable: PathBuf,
    pub working_dir: PathBuf,
    pub wineprefix: PathBuf,
    /// Optional override for the default `STEAM_COMPAT_SHADER_PATH` applied BEFORE `env_pairs`.
    /// When `None`, defaults to `<compat_data_path>/shadercache`.
    /// Per-game shader env vars (`apply_shader_cache_env_vars`) and user `env_vars` in `env_pairs`
    /// are applied afterward and therefore retain higher precedence.
    pub shader_cache_path: Option<PathBuf>,
    pub proton_path: PathBuf,
    pub args: Vec<String>,
    pub env_pairs: Vec<(String, String)>,
    pub env_remove: Vec<String>,
    pub exit_after_launch: bool,
    pub terminate_on_drop: bool,
    pub tracked_child_exe: Option<String>,
}

/// Parses multiline environment variable declarations into `(KEY, VALUE)` tuples.
///
/// Skips blank lines and lines starting with `#` comments. Tokens on each line are parsed
/// using `shell_words::split` so quoted values containing spaces are properly respected.
/// Each token must be in `KEY=VALUE` format with a non-empty key; any malformed token returns
/// `Err(BackendError::Validation)`.
pub fn parse_env_vars(raw: &str) -> Result<Vec<(String, String)>, BackendError> {
    let mut pairs = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let tokens = shell_words::split(trimmed).map_err(|e| {
            BackendError::Validation(format!("Invalid quote syntax in env vars line '{trimmed}': {e}"))
        })?;

        for token in tokens {
            if token.starts_with('#') {
                break;
            }

            match token.split_once('=') {
                Some((key, val)) => {
                    let key = key.trim();
                    if key.is_empty() {
                        return Err(BackendError::Validation(format!(
                            "Invalid environment variable token '{token}': key cannot be empty"
                        )));
                    }
                    pairs.push((key.to_string(), val.to_string()));
                }
                None => {
                    return Err(BackendError::Validation(format!(
                        "Invalid environment variable token '{token}': missing '='"
                    )));
                }
            }
        }
    }
    Ok(pairs)
}

/// Parses raw launch argument strings into individual CLI arguments.
///
/// Splits using `shell_words::split` to preserve quoted arguments with whitespace.
/// Returns `Err(BackendError::Validation)` if quotes are unclosed or syntax is invalid.
pub fn parse_launch_args(raw: &str) -> Result<Vec<String>, BackendError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    shell_words::split(trimmed).map_err(|e| {
        BackendError::Validation(format!("Invalid launch arguments syntax: {e}"))
    })
}

/// Validates executable, prefix, and native `Dolphin Proton` paths, parses env/args,
/// and constructs a fully resolved `LaunchPlan`.
pub fn prepare_launch_plan(
    executable: impl AsRef<Path>,
    prefix_dir: impl AsRef<Path>,
    proton_path: impl AsRef<Path>,
    launch_args: &str,
    env_vars: &str,
    exit_after_launch: bool,
) -> Result<LaunchPlan, BackendError> {
    let executable = executable.as_ref().to_path_buf();
    if executable.as_os_str().is_empty() {
        return Err(BackendError::Validation(
            "Executable path cannot be empty".to_string(),
        ));
    }
    if !executable.exists() {
        return Err(BackendError::NotFound(format!(
            "Executable not found at {}",
            executable.display()
        )));
    }

    let working_dir = executable
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();

    let prefix_dir = prefix_dir.as_ref();
    if prefix_dir.as_os_str().is_empty() {
        return Err(BackendError::Validation(
            "Prefix directory path cannot be empty".to_string(),
        ));
    }
    let wineprefix = resolve_effective_wineprefix(prefix_dir);

    let proton_path = proton_path.as_ref().to_path_buf();
    if proton_path.as_os_str().is_empty() {
        return Err(BackendError::Validation(
            "Dolphin Proton path cannot be empty".to_string(),
        ));
    }
    if !proton_path.exists() {
        return Err(BackendError::NotFound(format!(
            "Dolphin Proton directory not found at {}",
            proton_path.display()
        )));
    }
    let proton_bin = proton_path.join("proton");
    if !proton_bin.is_file() {
        return Err(BackendError::NotFound(format!(
            "Dolphin Proton binary not found in {}",
            proton_path.display()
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

    let args = parse_launch_args(launch_args)?;
    let env_pairs = parse_env_vars(env_vars)?;

    Ok(LaunchPlan {
        executable,
        working_dir,
        wineprefix,
        shader_cache_path: None,
        proton_path,
        args,
        env_pairs,
        env_remove: Vec::new(),
        exit_after_launch,
        terminate_on_drop: !exit_after_launch,
        tracked_child_exe: None,
    })
}
