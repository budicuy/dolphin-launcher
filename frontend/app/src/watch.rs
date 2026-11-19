//! Debug-only hot reload supervisor using `notify` for workspace source and asset changes.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::cli::CliArgs;

const WATCHED_TOP_DIRS: [&str; 4] = ["frontend", "backend", "shared", "assets"];
const WATCHED_EXTENSIONS: [&str; 7] = ["rs", "toml", "svg", "webp", "ttf", "png", "jpg"];

fn is_workspace_root(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file() && dir.join("frontend/app/Cargo.toml").is_file()
}

fn normalize_workspace_root(dir: &Path) -> PathBuf {
    fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
}

/// Resolves the workspace root directory by checking the current working directory
/// and falling back to `CARGO_MANIFEST_DIR/../..` when both `Cargo.toml` and
/// `frontend/app/Cargo.toml` exist.
pub fn resolve_workspace_root() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok();
    let manifest_dir = option_env!("CARGO_MANIFEST_DIR").map(Path::new);
    resolve_workspace_root_from(cwd.as_deref(), manifest_dir)
}

/// Resolves the workspace root from explicit working directory and manifest directory inputs.
pub fn resolve_workspace_root_from(
    cwd: Option<&Path>,
    manifest_dir: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(dir) = cwd {
        for ancestor in dir.ancestors() {
            if is_workspace_root(ancestor) {
                return Some(normalize_workspace_root(ancestor));
            }
        }
    }

    if let Some(dir) = manifest_dir {
        let candidate = dir.join("../..");
        if is_workspace_root(&candidate) {
            return Some(normalize_workspace_root(&candidate));
        }
        for ancestor in dir.ancestors() {
            if is_workspace_root(ancestor) {
                return Some(normalize_workspace_root(ancestor));
            }
        }
    }

    None
}

/// Returns `true` when `path` is a watched workspace source, manifest, or asset file.
pub fn is_watched_path(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };

    let mut segments = Vec::new();
    for component in rel.components() {
        match component {
            Component::Normal(part) => {
                let Some(segment) = part.to_str() else {
                    return false;
                };
                if segment.starts_with('.') || segment == "target" || segment == "tests" {
                    return false;
                }
                segments.push(segment);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }

    if segments.is_empty() {
        return false;
    }

    if segments.len() == 1 && segments[0] == "Cargo.toml" {
        return true;
    }

    let Some(&top_dir) = segments.first() else {
        return false;
    };
    if !WATCHED_TOP_DIRS.contains(&top_dir) || segments.len() < 2 {
        return false;
    }

    let Some(&file_name) = segments.last() else {
        return false;
    };
    if file_name.starts_with('.')
        || file_name.ends_with('~')
        || file_name.ends_with(".tmp")
        || file_name.ends_with(".swp")
        || file_name.ends_with(".swx")
    {
        return false;
    }

    let Some(ext) = rel.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    WATCHED_EXTENSIONS
        .iter()
        .any(|allowed| ext.eq_ignore_ascii_case(allowed))
}

/// Filters program name and `--fresh` from `raw_args`, preserves other flags, and appends `--no-watch`.
pub fn build_child_args(raw_args: &[String]) -> Vec<String> {
    let mut child_args: Vec<String> = raw_args
        .iter()
        .skip(1)
        .filter(|arg| arg.as_str() != "--fresh")
        .cloned()
        .collect();

    if !child_args.iter().any(|arg| arg == "--no-watch") {
        child_args.push("--no-watch".to_string());
    }

    child_args
}

/// Converts a child process exit status to a shell-compatible exit code,
/// preserving Unix signal terminations as `128 + signal`.
pub fn exit_status_code(status: std::process::ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return 128 + sig;
        }
    }

    if status.success() { 0 } else { 1 }
}

/// Returns `true` when watch mode is enabled by build profile, CLI flags, and environment.
pub fn is_watch_requested(debug_build: bool, cli: &CliArgs, no_watch_env: Option<&str>) -> bool {
    let env_disables_watch = matches!(
        no_watch_env,
        Some(val) if val == "1" || val.eq_ignore_ascii_case("true")
    );
    debug_build && !cli.no_watch && !env_disables_watch
}

/// Resolves the workspace root only when watch mode is enabled by build profile, CLI flags, and environment.
pub fn resolve_watch_workspace_with<F>(
    debug_build: bool,
    cli: &CliArgs,
    no_watch_env: Option<&str>,
    resolve_root: F,
) -> Option<PathBuf>
where
    F: FnOnce() -> Option<PathBuf>,
{
    if !is_watch_requested(debug_build, cli, no_watch_env) {
        return None;
    }
    resolve_root()
}

/// Determines whether the debug hot reload supervisor should wrap the application process.
pub fn should_enter_watch_mode(
    debug_build: bool,
    cli: &CliArgs,
    no_watch_env: Option<&str>,
    workspace_root: Option<&Path>,
) -> bool {
    is_watch_requested(debug_build, cli, no_watch_env) && workspace_root.is_some()
}

#[cfg(debug_assertions)]
mod supervisor {
    use std::io;
    use std::path::Path;
    use std::process::{Child, Command};
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use notify::{Event, EventKind, RecursiveMode, Watcher};

    use super::{is_watched_path, WATCHED_TOP_DIRS};

    const POLL_INTERVAL: Duration = Duration::from_millis(150);
    const DEBOUNCE_WINDOW: Duration = Duration::from_millis(350);
    const BUILD_POLL_INTERVAL: Duration = Duration::from_millis(50);

    static RECEIVED_SIGNAL: AtomicI32 = AtomicI32::new(0);

    #[cfg(unix)]
    extern "C" fn handle_termination_signal(sig: libc::c_int) {
        RECEIVED_SIGNAL.store(sig, Ordering::Relaxed);
    }

    #[cfg(unix)]
    fn signal_name(sig: i32) -> &'static str {
        match sig {
            libc::SIGINT => "SIGINT",
            libc::SIGTERM => "SIGTERM",
            libc::SIGKILL => "SIGKILL",
            libc::SIGSEGV => "SIGSEGV",
            libc::SIGABRT => "SIGABRT",
            _ => "signal",
        }
    }

    #[cfg(not(unix))]
    fn signal_name(_sig: i32) -> &'static str {
        "signal"
    }

    fn stop_signal(stop_flag: &AtomicI32) -> Option<i32> {
        match stop_flag.load(Ordering::Relaxed) {
            0 => None,
            sig => Some(sig),
        }
    }

    #[cfg(unix)]
    struct SignalHandlerGuard {
        prev_sigint: Option<libc::sigaction>,
        prev_sigterm: Option<libc::sigaction>,
    }

    #[cfg(unix)]
    impl SignalHandlerGuard {
        fn install() -> Self {
            RECEIVED_SIGNAL.store(0, Ordering::SeqCst);
            Self {
                prev_sigint: Self::install_one(libc::SIGINT),
                prev_sigterm: Self::install_one(libc::SIGTERM),
            }
        }

        fn install_one(signum: libc::c_int) -> Option<libc::sigaction> {
            // SAFETY: `action` and `prev` are zero-initialized valid C structs; `sa_sigaction`
            // points to an async-signal-safe handler that only performs a lock-free atomic store.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = handle_termination_signal as *const () as libc::sighandler_t;
                libc::sigemptyset(&mut action.sa_mask);
                action.sa_flags = 0;

                let mut prev: libc::sigaction = std::mem::zeroed();
                if libc::sigaction(signum, &action, &mut prev) == 0 {
                    Some(prev)
                } else {
                    None
                }
            }
        }
    }

    #[cfg(unix)]
    impl Drop for SignalHandlerGuard {
        fn drop(&mut self) {
            // SAFETY: Restores the signal actions previously returned by `libc::sigaction`.
            unsafe {
                if let Some(prev) = self.prev_sigint.take() {
                    let _ = libc::sigaction(libc::SIGINT, &prev, std::ptr::null_mut());
                }
                if let Some(prev) = self.prev_sigterm.take() {
                    let _ = libc::sigaction(libc::SIGTERM, &prev, std::ptr::null_mut());
                }
            }
        }
    }

    pub(super) struct ChildGuard(Option<Child>);

    impl ChildGuard {
        pub(super) fn new(child: Child) -> Self {
            Self(Some(child))
        }

        pub(super) fn try_wait(&mut self) -> io::Result<Option<std::process::ExitStatus>> {
            let Some(child) = self.0.as_mut() else {
                return Ok(None);
            };
            let status = child.try_wait()?;
            if status.is_some() {
                self.0 = None;
            }
            Ok(status)
        }

        pub(super) fn kill_and_wait(&mut self) {
            if let Some(mut child) = self.0.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    impl Drop for ChildGuard {
        fn drop(&mut self) {
            self.kill_and_wait();
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum PollOutcome {
        RelevantEvent,
        NoRelevantEvent,
        Disconnected,
    }

    pub(super) fn wait_for_watcher_event(
        workspace_root: &Path,
        rx: &mpsc::Receiver<notify::Result<Event>>,
        timeout: Duration,
        watcher_disconnected: &mut bool,
    ) -> PollOutcome {
        if *watcher_disconnected {
            std::thread::sleep(timeout);
            return PollOutcome::Disconnected;
        }

        match rx.recv_timeout(timeout) {
            Ok(Ok(event)) => {
                if is_relevant_event(workspace_root, &event) {
                    PollOutcome::RelevantEvent
                } else {
                    PollOutcome::NoRelevantEvent
                }
            }
            Ok(Err(err)) => {
                eprintln!("[watch] Watcher warning: {err}");
                PollOutcome::NoRelevantEvent
            }
            Err(mpsc::RecvTimeoutError::Timeout) => PollOutcome::NoRelevantEvent,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                *watcher_disconnected = true;
                std::thread::sleep(timeout);
                PollOutcome::Disconnected
            }
        }
    }

    pub(super) fn is_relevant_event(workspace_root: &Path, event: &Event) -> bool {
        matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
        ) && event
            .paths
            .iter()
            .any(|path| is_watched_path(workspace_root, path))
    }

    pub(super) fn drain_relevant_events(
        workspace_root: &Path,
        rx: &mpsc::Receiver<notify::Result<Event>>,
    ) -> bool {
        let mut saw_relevant = false;
        while let Ok(res) = rx.try_recv() {
            match res {
                Ok(event) => {
                    if is_relevant_event(workspace_root, &event) {
                        saw_relevant = true;
                    }
                }
                Err(err) => {
                    eprintln!("[watch] Watcher warning: {err}");
                }
            }
        }
        saw_relevant
    }

    #[cfg(target_os = "linux")]
    pub(super) fn configure_parent_death_signal(cmd: &mut Command, signal: libc::c_int) {
        use std::os::unix::process::CommandExt;

        // SAFETY: `getpid()` is an async-signal-safe read of the calling process ID.
        let parent_pid = unsafe { libc::getpid() };

        // SAFETY: `pre_exec` runs between `fork()` and `exec()` in the child process and calls
        // only async-signal-safe libc functions (`prctl`, `getppid`, `_exit`) without allocations.
        unsafe {
            cmd.pre_exec(move || {
                if libc::prctl(
                    libc::PR_SET_PDEATHSIG,
                    signal as libc::c_ulong,
                    0 as libc::c_ulong,
                    0 as libc::c_ulong,
                    0 as libc::c_ulong,
                ) != 0
                {
                    return Err(io::Error::last_os_error());
                }
                // Close the `fork()` -> `prctl()` race window if the parent died before `prctl`.
                if libc::getppid() != parent_pid {
                    libc::_exit(1);
                }
                Ok(())
            });
        }
    }

    fn spawn_child(exe_path: &Path, child_args: &[String]) -> io::Result<Child> {
        let mut cmd = Command::new(exe_path);
        cmd.args(child_args).env("HYPERX_NO_WATCH", "1");
        #[cfg(target_os = "linux")]
        configure_parent_death_signal(&mut cmd, libc::SIGKILL);
        cmd.spawn()
    }

    pub(super) fn monitor_build_child_with_stop(
        workspace_root: &Path,
        build_guard: &mut ChildGuard,
        rx: &mpsc::Receiver<notify::Result<Event>>,
        watcher_disconnected: &mut bool,
        stop_flag: &AtomicI32,
    ) -> (bool, bool) {
        let mut pending_rebuild = false;
        loop {
            if stop_signal(stop_flag).is_some() {
                build_guard.kill_and_wait();
                return (false, false);
            }

            match build_guard.try_wait() {
                Ok(Some(status)) => {
                    if !*watcher_disconnected && drain_relevant_events(workspace_root, rx) {
                        pending_rebuild = true;
                    }
                    return (status.success(), pending_rebuild);
                }
                Ok(None) => {
                    if *watcher_disconnected {
                        std::thread::sleep(BUILD_POLL_INTERVAL);
                        continue;
                    }
                    let was_disconnected = *watcher_disconnected;
                    match wait_for_watcher_event(
                        workspace_root,
                        rx,
                        BUILD_POLL_INTERVAL,
                        watcher_disconnected,
                    ) {
                        PollOutcome::RelevantEvent => pending_rebuild = true,
                        PollOutcome::NoRelevantEvent => {}
                        PollOutcome::Disconnected => {
                            if !was_disconnected {
                                eprintln!(
                                    "[watch] Channel file watcher terputus saat build; menunggu cargo build selesai tanpa hot reload."
                                );
                            }
                        }
                    }
                }
                Err(err) => {
                    eprintln!("[watch] Gagal memeriksa status cargo build: {err}");
                    build_guard.kill_and_wait();
                    return (false, pending_rebuild);
                }
            }
        }
    }

    fn run_cargo_build(
        workspace_root: &Path,
        rx: &mpsc::Receiver<notify::Result<Event>>,
        watcher_disconnected: &mut bool,
    ) -> (bool, bool) {
        let mut cmd = Command::new("cargo");
        cmd.args(["build", "-p", "hyperx-launcher"])
            .current_dir(workspace_root);
        #[cfg(target_os = "linux")]
        configure_parent_death_signal(&mut cmd, libc::SIGTERM);

        let build_child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => {
                eprintln!("[watch] Gagal menjalankan cargo build: {err}");
                return (false, false);
            }
        };
        let mut build_guard = ChildGuard::new(build_child);

        monitor_build_child_with_stop(
            workspace_root,
            &mut build_guard,
            rx,
            watcher_disconnected,
            &RECEIVED_SIGNAL,
        )
    }

    fn check_stop_and_cleanup(child_guard: &mut ChildGuard) -> Option<i32> {
        let sig = stop_signal(&RECEIVED_SIGNAL)?;
        eprintln!(
            "[watch] Menerima sinyal {} ({sig}); menghentikan proses anak...",
            signal_name(sig)
        );
        child_guard.kill_and_wait();
        Some(128 + sig)
    }

    fn handle_child_exit(status: std::process::ExitStatus) -> i32 {
        let code = super::exit_status_code(status);
        if status.code().is_none() {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                if let Some(sig) = status.signal() {
                    eprintln!(
                        "[watch] Proses aplikasi dihentikan oleh sinyal {} ({sig}); keluar dengan kode {code}.",
                        signal_name(sig)
                    );
                    return code;
                }
            }
            eprintln!(
                "[watch] Proses aplikasi berhenti tanpa kode exit; keluar dengan kode {code}."
            );
        }
        code
    }

    pub fn run_watch_supervisor(workspace_root: &Path, child_args: &[String]) -> i32 {
        #[cfg(unix)]
        let _signal_guard = SignalHandlerGuard::install();

        // Capture current_exe once at startup before cargo build replaces the binary on disk
        // (on Linux, /proc/self/exe resolves to "... (deleted)" after binary replacement).
        let exe_path = match std::env::current_exe() {
            Ok(path) => path,
            Err(err) => {
                eprintln!("[watch] Gagal menentukan path binary saat ini: {err}");
                return 1;
            }
        };

        let (tx, rx) = mpsc::channel::<notify::Result<Event>>();
        let mut watcher = match notify::recommended_watcher(tx) {
            Ok(watcher) => watcher,
            Err(err) => {
                eprintln!("[watch] Gagal menginisialisasi notify watcher: {err}");
                return 1;
            }
        };

        for dir_name in WATCHED_TOP_DIRS {
            let dir = workspace_root.join(dir_name);
            if dir.exists()
                && let Err(err) = watcher.watch(&dir, RecursiveMode::Recursive)
            {
                eprintln!(
                    "[watch] Gagal memantau direktori {}: {err}",
                    dir.display()
                );
            }
        }

        let root_manifest = workspace_root.join("Cargo.toml");
        if root_manifest.exists()
            && let Err(err) = watcher.watch(workspace_root, RecursiveMode::NonRecursive)
        {
            // Watch workspace_root non-recursively so atomic editor saves of Cargo.toml
            // keep emitting events while is_watched_path ignores non-manifest root files.
            eprintln!(
                "[watch] Gagal memantau root manifest {}: {err}",
                root_manifest.display()
            );
        }

        let initial_child = match spawn_child(&exe_path, child_args) {
            Ok(child) => child,
            Err(err) => {
                eprintln!("[watch] Gagal menjalankan hyperx-launcher: {err}");
                return 1;
            }
        };
        let mut child_guard = ChildGuard::new(initial_child);

        eprintln!(
            "[watch] Hot reload aktif pada {} (nonaktifkan dengan --no-watch)",
            workspace_root.display()
        );

        let mut debounce_deadline: Option<Instant> = None;
        let mut watcher_disconnected = false;

        loop {
            if let Some(exit_code) = check_stop_and_cleanup(&mut child_guard) {
                return exit_code;
            }

            if watcher_disconnected && debounce_deadline.is_none() {
                std::thread::sleep(POLL_INTERVAL);
            } else {
                let wait_timeout = debounce_deadline.map_or(POLL_INTERVAL, |deadline| {
                    deadline
                        .saturating_duration_since(Instant::now())
                        .min(POLL_INTERVAL)
                });

                let was_disconnected = watcher_disconnected;
                match wait_for_watcher_event(
                    workspace_root,
                    &rx,
                    wait_timeout,
                    &mut watcher_disconnected,
                ) {
                    PollOutcome::RelevantEvent => {
                        debounce_deadline = Some(Instant::now() + DEBOUNCE_WINDOW);
                    }
                    PollOutcome::NoRelevantEvent => {}
                    PollOutcome::Disconnected => {
                        if !was_disconnected {
                            eprintln!(
                                "[watch] Channel file watcher terputus; hot reload dinonaktifkan sampai aplikasi ditutup."
                            );
                        }
                    }
                }

                if !watcher_disconnected && drain_relevant_events(workspace_root, &rx) {
                    debounce_deadline = Some(Instant::now() + DEBOUNCE_WINDOW);
                }
            }

            if let Some(exit_code) = check_stop_and_cleanup(&mut child_guard) {
                return exit_code;
            }

            if debounce_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                debounce_deadline = None;
                let mut rebuild_requested = true;

                while rebuild_requested {
                    rebuild_requested = false;
                    eprintln!("[watch] Perubahan terdeteksi, membangun ulang hyperx-launcher...");

                    let (build_ok, pending_rebuild) =
                        run_cargo_build(workspace_root, &rx, &mut watcher_disconnected);
                    if let Some(exit_code) = check_stop_and_cleanup(&mut child_guard) {
                        return exit_code;
                    }
                    if pending_rebuild {
                        rebuild_requested = true;
                    }

                    if build_ok {
                        eprintln!("[watch] Build sukses; me-restart hyperx-launcher...");
                        child_guard.kill_and_wait();
                        match spawn_child(&exe_path, child_args) {
                            Ok(next_child) => child_guard = ChildGuard::new(next_child),
                            Err(err) => {
                                eprintln!("[watch] Gagal me-restart hyperx-launcher: {err}");
                                return 1;
                            }
                        }
                    } else {
                        eprintln!(
                            "[watch] Build gagal; mempertahankan aplikasi berjalan sampai perubahan berikutnya..."
                        );
                    }
                }
            }

            if debounce_deadline.is_none() {
                match child_guard.try_wait() {
                    Ok(Some(status)) => return handle_child_exit(status),
                    Ok(None) => {}
                    Err(err) => {
                        eprintln!("[watch] Gagal memeriksa status proses aplikasi: {err}");
                        return 1;
                    }
                }
            }
        }
    }
}

/// Runs the `notify`-based debug hot reload supervisor until the child exits cleanly.
#[cfg(debug_assertions)]
pub fn run_watch_supervisor(workspace_root: &Path, child_args: &[String]) -> i32 {
    supervisor::run_watch_supervisor(workspace_root, child_args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    #[test]
    fn watched_path_filter_accepts_sources_and_rejects_editor_temps_and_tests() {
        let root = Path::new("/repo");
        assert!(is_watched_path(
            root,
            Path::new("/repo/frontend/app/src/main.rs")
        ));
        assert!(is_watched_path(
            root,
            Path::new("/repo/assets/icons/play.svg")
        ));
        assert!(is_watched_path(root, Path::new("/repo/Cargo.toml")));
        assert!(!is_watched_path(
            root,
            Path::new("/repo/target/debug/hyperx-launcher")
        ));
        assert!(!is_watched_path(
            root,
            Path::new("/repo/frontend/app/src/.main.rs.swp")
        ));
        assert!(!is_watched_path(
            root,
            Path::new("/repo/frontend/app/src/main.rs~")
        ));
        assert!(!is_watched_path(
            root,
            Path::new("/repo/frontend/ui_shell/tests/reactive_gpui.rs")
        ));
        assert!(!is_watched_path(root, Path::new("/repo/README.md")));
    }

    #[test]
    fn watched_path_filter_handles_additional_extensions_and_exclusions() {
        let root = Path::new("/repo");
        assert!(is_watched_path(
            root,
            Path::new("/repo/backend/linux/src/lib.rs")
        ));
        assert!(is_watched_path(
            root,
            Path::new("/repo/shared/domain/Cargo.toml")
        ));
        assert!(is_watched_path(
            root,
            Path::new("/repo/assets/bg/hero.webp")
        ));
        assert!(is_watched_path(
            root,
            Path::new("/repo/assets/fonts/Inter.ttf")
        ));
        assert!(is_watched_path(
            root,
            Path::new("/repo/assets/img/icon.png")
        ));
        assert!(is_watched_path(
            root,
            Path::new("/repo/assets/img/cover.jpg")
        ));

        assert!(!is_watched_path(root, Path::new("/repo")));
        assert!(!is_watched_path(
            root,
            Path::new("/other/frontend/app/src/main.rs")
        ));
        assert!(!is_watched_path(root, Path::new("/repo/.git/HEAD")));
        assert!(!is_watched_path(root, Path::new("/repo/.cargo/config.toml")));
        assert!(!is_watched_path(root, Path::new("/repo/Cargo.lock")));
        assert!(!is_watched_path(
            root,
            Path::new("/repo/frontend/app/src/main.rs.tmp")
        ));
        assert!(!is_watched_path(
            root,
            Path::new("/repo/frontend/app/src/main.rs.swx")
        ));
        assert!(!is_watched_path(
            root,
            Path::new("/repo/frontend/app/src/.hidden.rs")
        ));
    }

    #[test]
    fn child_args_strip_fresh_preserve_install_and_append_no_watch() {
        let args = vec![
            "hyperx-launcher".to_string(),
            "--fresh".to_string(),
            "--install=hsr".to_string(),
        ];
        assert_eq!(
            build_child_args(&args),
            vec!["--install=hsr".to_string(), "--no-watch".to_string()]
        );
    }

    #[test]
    fn child_args_preserve_spaced_install_and_avoid_duplicate_no_watch() {
        let spaced = vec![
            "hyperx-launcher".to_string(),
            "--install".to_string(),
            "wuwa".to_string(),
            "--fresh".to_string(),
            "--no-watch".to_string(),
        ];
        assert_eq!(
            build_child_args(&spaced),
            vec![
                "--install".to_string(),
                "wuwa".to_string(),
                "--no-watch".to_string()
            ]
        );
        assert_eq!(build_child_args(&[]), vec!["--no-watch".to_string()]);
    }

    #[test]
    fn watch_mode_respects_debug_flag_env_and_workspace_presence() {
        let root = Path::new("/repo");
        let base = CliArgs::default();
        assert!(should_enter_watch_mode(true, &base, None, Some(root)));
        assert!(!should_enter_watch_mode(false, &base, None, Some(root)));
        assert!(!should_enter_watch_mode(true, &base, Some("1"), Some(root)));
        assert!(!should_enter_watch_mode(true, &base, None, None));

        let no_watch = CliArgs {
            no_watch: true,
            ..Default::default()
        };
        assert!(!should_enter_watch_mode(true, &no_watch, None, Some(root)));
        assert!(!should_enter_watch_mode(
            true,
            &base,
            Some("true"),
            Some(root)
        ));
        assert!(!should_enter_watch_mode(
            true,
            &base,
            Some("TRUE"),
            Some(root)
        ));
        assert!(should_enter_watch_mode(
            true,
            &base,
            Some("false"),
            Some(root)
        ));
    }

    #[test]
    fn resolve_watch_workspace_with_skips_probe_when_watch_disabled() {
        let root = PathBuf::from("/repo");
        let base = CliArgs::default();
        let no_watch = CliArgs {
            no_watch: true,
            ..Default::default()
        };

        assert_eq!(
            resolve_watch_workspace_with(true, &no_watch, None, || {
                panic!("must not probe workspace root when --no-watch is set");
            }),
            None
        );
        assert_eq!(
            resolve_watch_workspace_with(true, &base, Some("1"), || {
                panic!("must not probe workspace root when HYPERX_NO_WATCH=1");
            }),
            None
        );
        assert_eq!(
            resolve_watch_workspace_with(true, &base, Some("true"), || {
                panic!("must not probe workspace root when HYPERX_NO_WATCH=true");
            }),
            None
        );
        assert_eq!(
            resolve_watch_workspace_with(true, &base, Some("TRUE"), || {
                panic!("must not probe workspace root when HYPERX_NO_WATCH=TRUE");
            }),
            None
        );
        assert_eq!(
            resolve_watch_workspace_with(false, &base, None, || {
                panic!("must not probe workspace root in release builds");
            }),
            None
        );
        assert_eq!(
            resolve_watch_workspace_with(true, &base, None, || Some(root.clone())),
            Some(root)
        );
    }

    #[test]
    fn exit_status_code_preserves_normal_nonzero_and_signal_termination() {
        use std::process::Command;

        let ok_status = Command::new("sh")
            .args(["-c", "exit 0"])
            .status()
            .expect("run zero exit command");
        assert_eq!(exit_status_code(ok_status), 0);

        let nonzero_status = Command::new("sh")
            .args(["-c", "exit 42"])
            .status()
            .expect("run non-zero exit command");
        assert_eq!(exit_status_code(nonzero_status), 42);

        let mut child = Command::new("sleep")
            .arg("5")
            .spawn()
            .expect("spawn sleep child for signal test");
        child.kill().expect("kill child with SIGKILL");
        let sig_status = child.wait().expect("wait killed child");

        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            let sig = sig_status.signal().expect("child killed by signal");
            assert_eq!(exit_status_code(sig_status), 128 + sig);
        }
    }

    #[test]
    fn resolve_workspace_root_from_finds_cwd_or_manifest_parent_and_rejects_non_workspace() {
        let tmp = tempfile::tempdir().expect("create tempdir");
        let repo = tmp.path().join("repo");
        let app_dir = repo.join("frontend/app");
        let outside = tmp.path().join("outside");
        let incomplete = tmp.path().join("incomplete");

        fs::create_dir_all(&app_dir).expect("create app dir");
        fs::create_dir_all(&outside).expect("create outside dir");
        fs::create_dir_all(&incomplete).expect("create incomplete dir");
        fs::write(repo.join("Cargo.toml"), "[workspace]\n").expect("write root Cargo.toml");
        fs::write(app_dir.join("Cargo.toml"), "[package]\n").expect("write app Cargo.toml");
        fs::write(incomplete.join("Cargo.toml"), "[package]\n")
            .expect("write incomplete Cargo.toml");

        let expected_repo = fs::canonicalize(&repo).expect("canonicalize repo");

        assert_eq!(
            resolve_workspace_root_from(Some(&repo), None),
            Some(expected_repo.clone())
        );
        assert_eq!(
            resolve_workspace_root_from(Some(&app_dir), None),
            Some(expected_repo.clone())
        );
        assert_eq!(
            resolve_workspace_root_from(Some(&outside), Some(&app_dir)),
            Some(expected_repo)
        );
        assert_eq!(resolve_workspace_root_from(Some(&outside), None), None);
        assert_eq!(resolve_workspace_root_from(Some(&incomplete), None), None);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn supervisor_event_filter_accepts_source_mutations_and_ignores_reads_and_noise() {
        use notify::event::{AccessKind, AccessMode, CreateKind, DataChange, ModifyKind, RemoveKind};
        use notify::{Event, EventKind};
        use std::sync::mpsc;

        let root = Path::new("/repo");
        let src_event = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
            .add_path(PathBuf::from("/repo/frontend/app/src/main.rs"));
        let create_event = Event::new(EventKind::Create(CreateKind::File))
            .add_path(PathBuf::from("/repo/assets/icons/play.svg"));
        let remove_event = Event::new(EventKind::Remove(RemoveKind::File))
            .add_path(PathBuf::from("/repo/Cargo.toml"));
        let read_access_event = Event::new(EventKind::Access(AccessKind::Close(AccessMode::Read)))
            .add_path(PathBuf::from("/repo/frontend/app/src/main.rs"));
        let swap_event = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Any)))
            .add_path(PathBuf::from("/repo/frontend/app/src/.main.rs.swp"));

        assert!(supervisor::is_relevant_event(root, &src_event));
        assert!(supervisor::is_relevant_event(root, &create_event));
        assert!(supervisor::is_relevant_event(root, &remove_event));
        assert!(!supervisor::is_relevant_event(root, &read_access_event));
        assert!(!supervisor::is_relevant_event(root, &swap_event));

        let (tx, rx) = mpsc::channel();
        tx.send(Ok(read_access_event)).unwrap();
        tx.send(Ok(swap_event)).unwrap();
        assert!(!supervisor::drain_relevant_events(root, &rx));

        tx.send(Ok(src_event)).unwrap();
        assert!(supervisor::drain_relevant_events(root, &rx));
        assert!(!supervisor::drain_relevant_events(root, &rx));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn supervisor_child_guard_tracks_exit_and_kills_running_child() {
        use std::process::Command;

        let exited_child = Command::new("sh")
            .args(["-c", "exit 7"])
            .spawn()
            .expect("spawn exiting child");
        let mut exited_guard = supervisor::ChildGuard::new(exited_child);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        let status = loop {
            if let Some(status) = exited_guard.try_wait().expect("try_wait exited child") {
                break status;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "short-lived child did not exit in time"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(exit_status_code(status), 7);
        assert!(
            exited_guard
                .try_wait()
                .expect("try_wait after exit returns None")
                .is_none()
        );

        let long_child = Command::new("sleep")
            .arg("5")
            .spawn()
            .expect("spawn long-lived child");
        let mut running_guard = supervisor::ChildGuard::new(long_child);
        assert!(
            running_guard
                .try_wait()
                .expect("try_wait running child")
                .is_none()
        );
        running_guard.kill_and_wait();
        assert!(
            running_guard
                .try_wait()
                .expect("try_wait after kill_and_wait")
                .is_none()
        );
    }

    #[cfg(debug_assertions)]
    #[test]
    fn supervisor_wait_for_watcher_event_and_build_monitor_do_not_spin_when_disconnected() {
        use std::process::Command;
        use std::sync::atomic::AtomicI32;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let root = Path::new("/repo");
        let (tx, rx) = mpsc::channel();
        drop(tx);

        let mut disconnected = false;
        let timeout = Duration::from_millis(25);

        let t0 = Instant::now();
        let outcome1 = supervisor::wait_for_watcher_event(root, &rx, timeout, &mut disconnected);
        assert_eq!(outcome1, supervisor::PollOutcome::Disconnected);
        assert!(disconnected, "watcher_disconnected must become true");
        assert!(
            t0.elapsed() >= Duration::from_millis(20),
            "disconnect poll must sleep timeout instead of spinning (elapsed={:?})",
            t0.elapsed()
        );

        let t1 = Instant::now();
        let outcome2 = supervisor::wait_for_watcher_event(root, &rx, timeout, &mut disconnected);
        assert_eq!(outcome2, supervisor::PollOutcome::Disconnected);
        assert!(
            t1.elapsed() >= Duration::from_millis(20),
            "subsequent poll while disconnected must sleep timeout (elapsed={:?})",
            t1.elapsed()
        );

        let build_child = Command::new("sleep")
            .arg("0.08")
            .spawn()
            .expect("spawn short dummy build child");
        let mut build_guard = supervisor::ChildGuard::new(build_child);
        let mut build_disconnected = false;
        let stop_flag = AtomicI32::new(0);
        let t2 = Instant::now();
        let (ok, pending) = supervisor::monitor_build_child_with_stop(
            root,
            &mut build_guard,
            &rx,
            &mut build_disconnected,
            &stop_flag,
        );
        assert!(ok);
        assert!(!pending);
        assert!(build_disconnected);
        assert!(t2.elapsed() >= Duration::from_millis(60));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn supervisor_build_monitor_kills_build_child_promptly_on_stop_signal() {
        use std::process::Command;
        use std::sync::atomic::{AtomicI32, Ordering};
        use std::sync::{mpsc, Arc};
        use std::time::{Duration, Instant};

        let root = Path::new("/repo");
        let (_tx, rx) = mpsc::channel();
        let long_build = Command::new("sleep")
            .arg("5")
            .spawn()
            .expect("spawn long dummy build child");
        let mut build_guard = supervisor::ChildGuard::new(long_build);
        let mut disconnected = false;
        let stop_flag = Arc::new(AtomicI32::new(0));
        let stop_trigger = Arc::clone(&stop_flag);

        let trigger_thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            stop_trigger.store(libc::SIGTERM, Ordering::Relaxed);
        });

        let started = Instant::now();
        let (ok, pending) = supervisor::monitor_build_child_with_stop(
            root,
            &mut build_guard,
            &rx,
            &mut disconnected,
            &stop_flag,
        );
        trigger_thread.join().expect("join stop trigger thread");

        assert!(!ok);
        assert!(!pending);
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "build monitor should abort promptly when stop signal arrives (elapsed={:?})",
            started.elapsed()
        );
        assert!(build_guard.try_wait().expect("try_wait after abort").is_none());
    }

    #[cfg(all(debug_assertions, target_os = "linux"))]
    #[test]
    fn supervisor_configure_parent_death_signal_allows_normal_child_and_kills_on_spawner_exit() {
        use std::os::unix::process::ExitStatusExt;
        use std::process::Command;
        use std::time::{Duration, Instant};

        let mut ok_cmd = Command::new("sh");
        ok_cmd.args(["-c", "exit 0"]);
        supervisor::configure_parent_death_signal(&mut ok_cmd, libc::SIGTERM);
        let ok_status = ok_cmd.status().expect("run child with PR_SET_PDEATHSIG");
        assert!(ok_status.success());

        // Linux PR_SET_PDEATHSIG notifies the child when the spawning OS thread terminates.
        let mut child = std::thread::spawn(|| {
            let mut cmd = Command::new("sleep");
            cmd.arg("5");
            supervisor::configure_parent_death_signal(&mut cmd, libc::SIGTERM);
            cmd.spawn().expect("spawn child with PR_SET_PDEATHSIG")
        })
        .join()
        .expect("join child spawner thread");

        let deadline = Instant::now() + Duration::from_secs(1);
        let exit_status = loop {
            if let Some(status) = child.try_wait().expect("poll PR_SET_PDEATHSIG child") {
                break Some(status);
            }
            if Instant::now() >= deadline {
                break None;
            }
            std::thread::sleep(Duration::from_millis(10));
        };

        let Some(status) = exit_status else {
            let _ = child.kill();
            let _ = child.wait();
            panic!("child did not terminate via PR_SET_PDEATHSIG after spawner thread exit");
        };

        assert_eq!(status.signal(), Some(libc::SIGTERM));
    }
}
