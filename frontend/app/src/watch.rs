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

/// Determines whether the debug hot reload supervisor should wrap the application process.
pub fn should_enter_watch_mode(
    debug_build: bool,
    cli: &CliArgs,
    no_watch_env: Option<&str>,
    workspace_root: Option<&Path>,
) -> bool {
    let env_disables_watch = matches!(
        no_watch_env,
        Some(val) if val == "1" || val.eq_ignore_ascii_case("true")
    );
    debug_build && !cli.no_watch && !env_disables_watch && workspace_root.is_some()
}

#[cfg(debug_assertions)]
mod supervisor {
    use std::io;
    use std::path::Path;
    use std::process::{Child, Command};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use notify::{Event, EventKind, RecursiveMode, Watcher};

    use super::{is_watched_path, WATCHED_TOP_DIRS};

    const POLL_INTERVAL: Duration = Duration::from_millis(150);
    const DEBOUNCE_WINDOW: Duration = Duration::from_millis(350);
    const BUILD_POLL_INTERVAL: Duration = Duration::from_millis(50);

    struct ChildGuard(Option<Child>);

    impl ChildGuard {
        fn new(child: Child) -> Self {
            Self(Some(child))
        }

        fn try_wait(&mut self) -> io::Result<Option<std::process::ExitStatus>> {
            let Some(child) = self.0.as_mut() else {
                return Ok(None);
            };
            let status = child.try_wait()?;
            if status.is_some() {
                self.0 = None;
            }
            Ok(status)
        }

        fn kill_and_wait(&mut self) {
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

    fn spawn_child(exe_path: &Path, child_args: &[String]) -> io::Result<Child> {
        Command::new(exe_path)
            .args(child_args)
            .env("HYPERX_NO_WATCH", "1")
            .spawn()
    }

    fn run_cargo_build(
        workspace_root: &Path,
        rx: &mpsc::Receiver<notify::Result<Event>>,
    ) -> (bool, bool) {
        let mut build_child = match Command::new("cargo")
            .args(["build", "-p", "hyperx-launcher"])
            .current_dir(workspace_root)
            .spawn()
        {
            Ok(child) => child,
            Err(err) => {
                eprintln!("[watch] Gagal menjalankan cargo build: {err}");
                return (false, false);
            }
        };

        let mut pending_rebuild = false;
        loop {
            match build_child.try_wait() {
                Ok(Some(status)) => {
                    if drain_relevant_events(workspace_root, rx) {
                        pending_rebuild = true;
                    }
                    return (status.success(), pending_rebuild);
                }
                Ok(None) => match rx.recv_timeout(BUILD_POLL_INTERVAL) {
                    Ok(Ok(event)) => {
                        if is_relevant_event(workspace_root, &event) {
                            pending_rebuild = true;
                        }
                    }
                    Ok(Err(err)) => {
                        eprintln!("[watch] Watcher warning: {err}");
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => {}
                },
                Err(err) => {
                    eprintln!("[watch] Gagal memeriksa status cargo build: {err}");
                    let _ = build_child.kill();
                    let _ = build_child.wait();
                    return (false, pending_rebuild);
                }
            }
        }
    }

    pub fn run_watch_supervisor(workspace_root: &Path, child_args: &[String]) -> i32 {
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

        loop {
            let wait_timeout = debounce_deadline.map_or(POLL_INTERVAL, |deadline| {
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(POLL_INTERVAL)
            });

            match rx.recv_timeout(wait_timeout) {
                Ok(Ok(event)) => {
                    if is_relevant_event(workspace_root, &event) {
                        debounce_deadline = Some(Instant::now() + DEBOUNCE_WINDOW);
                    }
                }
                Ok(Err(err)) => {
                    eprintln!("[watch] Watcher warning: {err}");
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    eprintln!("[watch] Channel file watcher terputus; menghentikan supervisor.");
                    return 1;
                }
            }

            if drain_relevant_events(workspace_root, &rx) {
                debounce_deadline = Some(Instant::now() + DEBOUNCE_WINDOW);
            }

            if debounce_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                debounce_deadline = None;
                let mut rebuild_requested = true;

                while rebuild_requested {
                    rebuild_requested = false;
                    eprintln!("[watch] Perubahan terdeteksi, membangun ulang hyperx-launcher...");

                    let (build_ok, pending_rebuild) = run_cargo_build(workspace_root, &rx);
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
                    Ok(Some(status)) => return status.code().unwrap_or(0),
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
}
