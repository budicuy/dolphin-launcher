use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use dolphin_app::hydrate_store_states;
use dolphin_domain::{
    BootstrapSnapshot, ConnectivityStatus, GlobalSettings, InstallCard, InstallDetails,
    JobProgressSample, NativeProtonStatus, QueueJob, QueueSnapshot, RunningState, TelemetrySample,
};
use dolphin_ui::entities::{
    LibraryEntity, LibraryState, QueueState, QueueUiEntity, SessionEntity, SessionState,
};

fn walk_rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let entries = std::fs::read_dir(dir)
        .unwrap_or_else(|err| panic!("failed to read directory {}: {err}", dir.display()));
    for entry in entries {
        let entry = entry.expect("failed to inspect directory entry");
        let path = entry.path();
        if path.is_dir() {
            files.extend(walk_rs_files(&path));
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            files.push(path);
        }
    }
    files.sort();
    files
}

fn contains_standalone_px_call(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut search_from = 0;
    while let Some(offset) = line[search_from..].find("px(") {
        let idx = search_from + offset;
        let is_method_or_ident = idx > 0 && {
            let prev = bytes[idx - 1];
            prev == b'.' || prev.is_ascii_alphanumeric() || prev == b'_'
        };
        if !is_method_or_ident {
            return true;
        }
        search_from = idx + 3;
    }
    false
}

fn is_allowed_token_file(root: &Path, candidate: &Path) -> bool {
    candidate.strip_prefix(root).ok() == Some(Path::new("components/src/tokens.rs"))
}

#[test]
fn static_token_audit_has_no_literal_colors_or_standalone_px_outside_tokens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    assert!(is_allowed_token_file(
        &root,
        &root.join("components/src/tokens.rs")
    ));
    assert!(!is_allowed_token_file(
        &root,
        &root.join("ui/src/tokens.rs")
    ));
    assert!(!is_allowed_token_file(
        &root,
        &root.join("app/src/tokens.rs")
    ));

    for crate_dir in ["components/src", "ui/src", "app/src"] {
        let dir = root.join(crate_dir);
        assert!(dir.exists(), "expected crate source dir {}", dir.display());
        for entry in walk_rs_files(&dir) {
            if is_allowed_token_file(&root, &entry) {
                continue;
            }
            let src = std::fs::read_to_string(&entry).unwrap();
            for (idx, line) in src.lines().enumerate() {
                let line_no = idx + 1;
                assert!(
                    !line.contains("hsla(") && !line.contains("rgb(") && !line.contains("rgba("),
                    "Literal color detected in {}:{}",
                    entry.display(),
                    line_no
                );
                assert!(
                    !contains_standalone_px_call(line),
                    "Standalone px( detected outside tokens.rs in {}:{}: {}",
                    entry.display(),
                    line_no,
                    line.trim()
                );
            }
        }
    }
}

fn parse_json_string(bytes: &[u8], pos: &mut usize) -> String {
    assert_eq!(bytes.get(*pos).copied(), Some(b'"'), "expected JSON string");
    *pos += 1;
    let mut out = Vec::new();
    while *pos < bytes.len() {
        let b = bytes[*pos];
        *pos += 1;
        if b == b'"' {
            return String::from_utf8(out).expect("valid UTF-8 in JSON string");
        }
        if b == b'\\' {
            assert!(*pos < bytes.len(), "unterminated escape in JSON string");
            let esc = bytes[*pos];
            *pos += 1;
            match esc {
                b'"' => out.push(b'"'),
                b'\\' => out.push(b'\\'),
                b'/' => out.push(b'/'),
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'b' => out.push(0x08),
                b'f' => out.push(0x0c),
                b'u' => {
                    let hex = std::str::from_utf8(&bytes[*pos..*pos + 4])
                        .expect("valid unicode escape");
                    let code = u32::from_str_radix(hex, 16).expect("valid hex escape");
                    let ch = char::from_u32(code).expect("valid unicode scalar");
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    *pos += 4;
                }
                other => out.push(other),
            }
        } else {
            out.push(b);
        }
    }
    panic!("unterminated JSON string");
}

fn skip_json_ws(bytes: &[u8], pos: &mut usize) {
    while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
        *pos += 1;
    }
}

fn extract_flat_json_keys(raw: &str) -> HashSet<String> {
    let bytes = raw.as_bytes();
    let mut pos = 0;
    skip_json_ws(bytes, &mut pos);
    assert_eq!(bytes.get(pos).copied(), Some(b'{'), "expected JSON object");
    pos += 1;

    let mut keys = HashSet::new();
    loop {
        skip_json_ws(bytes, &mut pos);
        if bytes.get(pos).copied() == Some(b'}') {
            break;
        }
        let key = parse_json_string(bytes, &mut pos);
        skip_json_ws(bytes, &mut pos);
        assert_eq!(bytes.get(pos).copied(), Some(b':'), "expected ':' after key");
        pos += 1;
        skip_json_ws(bytes, &mut pos);
        let _val = parse_json_string(bytes, &mut pos);
        keys.insert(key);
        skip_json_ws(bytes, &mut pos);
        if bytes.get(pos).copied() == Some(b',') {
            pos += 1;
        }
    }
    keys
}

fn skip_rust_ws_and_comments(bytes: &[u8], pos: &mut usize) {
    loop {
        while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
        if bytes[*pos..].starts_with(b"//") {
            *pos += 2;
            while *pos < bytes.len() && bytes[*pos] != b'\n' {
                *pos += 1;
            }
            continue;
        }
        if bytes[*pos..].starts_with(b"/*") {
            *pos += 2;
            let mut depth = 1usize;
            while *pos < bytes.len() && depth > 0 {
                if bytes[*pos..].starts_with(b"/*") {
                    depth += 1;
                    *pos += 2;
                } else if bytes[*pos..].starts_with(b"*/") {
                    depth -= 1;
                    *pos += 2;
                } else {
                    *pos += 1;
                }
            }
            continue;
        }
        break;
    }
}

fn skip_rust_string_or_char(bytes: &[u8], pos: &mut usize) -> bool {
    if bytes[*pos] == b'"' {
        *pos += 1;
        while *pos < bytes.len() {
            if bytes[*pos] == b'\\' {
                *pos += 2;
            } else if bytes[*pos] == b'"' {
                *pos += 1;
                break;
            } else {
                *pos += 1;
            }
        }
        return true;
    }
    // Raw string r"..." or r#"..."#
    if bytes[*pos] == b'r' {
        let mut p = *pos + 1;
        let mut hashes = 0usize;
        while p < bytes.len() && bytes[p] == b'#' {
            hashes += 1;
            p += 1;
        }
        if p < bytes.len() && bytes[p] == b'"' {
            p += 1;
            while p < bytes.len() {
                if bytes[p] == b'"'
                    && bytes[p + 1..].len() >= hashes
                    && bytes[p + 1..p + 1 + hashes].iter().all(|&b| b == b'#')
                {
                    p += 1 + hashes;
                    break;
                }
                p += 1;
            }
            *pos = p;
            return true;
        }
    }
    // Character literal `'a'` or `'\n'` (avoid skipping lifetime `'a`)
    if bytes[*pos] == b'\'' && *pos + 2 < bytes.len() {
        if bytes[*pos + 1] == b'\\' {
            let mut p = *pos + 2;
            while p < bytes.len() && p < *pos + 8 && bytes[p] != b'\'' {
                p += 1;
            }
            if p < bytes.len() && bytes[p] == b'\'' {
                *pos = p + 1;
                return true;
            }
        } else if bytes[*pos + 2] == b'\'' {
            *pos += 3;
            return true;
        }
    }
    false
}

fn parse_rust_string_literal(bytes: &[u8], pos: &mut usize) -> Option<String> {
    if bytes.get(*pos).copied() != Some(b'"') {
        return None;
    }
    let mut p = *pos + 1;
    let mut out = Vec::new();
    while p < bytes.len() {
        let b = bytes[p];
        p += 1;
        if b == b'"' {
            *pos = p;
            return String::from_utf8(out).ok();
        }
        if b == b'\\' {
            if p >= bytes.len() {
                return None;
            }
            let esc = bytes[p];
            p += 1;
            match esc {
                b'"' => out.push(b'"'),
                b'\\' => out.push(b'\\'),
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                other => out.push(other),
            }
        } else {
            out.push(b);
        }
    }
    None
}

fn skip_cfg_test_item(bytes: &[u8], pos: &mut usize) {
    let mut depth = 0usize;
    while *pos < bytes.len() {
        skip_rust_ws_and_comments(bytes, pos);
        if *pos >= bytes.len() {
            break;
        }
        if skip_rust_string_or_char(bytes, pos) {
            continue;
        }
        match bytes[*pos] {
            b'{' => {
                depth += 1;
                *pos += 1;
            }
            b'}' => {
                *pos += 1;
                if depth > 0 {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            b';' if depth == 0 => {
                *pos += 1;
                break;
            }
            _ => *pos += 1,
        }
    }
}

fn extract_i18n_keys_from_source(src: &str) -> Vec<(usize, String)> {
    let bytes = src.as_bytes();
    let mut pos = 0usize;
    let mut results = Vec::new();

    while pos < bytes.len() {
        skip_rust_ws_and_comments(bytes, &mut pos);
        if pos >= bytes.len() {
            break;
        }
        if bytes[pos..].starts_with(b"#[cfg(test)]") {
            pos += b"#[cfg(test)]".len();
            skip_cfg_test_item(bytes, &mut pos);
            continue;
        }
        if skip_rust_string_or_char(bytes, &mut pos) {
            continue;
        }

        let mut matched: Option<(bool, usize)> = None;
        for (pat, is_method) in [
            (b".tr_or_key(".as_slice(), true),
            (b".tr(".as_slice(), true),
            (b".tf(".as_slice(), true),
            (b"tr_or_key(".as_slice(), false),
            (b"tr(".as_slice(), false),
            (b"tf(".as_slice(), false),
        ] {
            if bytes[pos..].starts_with(pat) {
                if !is_method && pos > 0 {
                    let prev = bytes[pos - 1];
                    if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'.' {
                        continue;
                    }
                }
                matched = Some((is_method, pos + pat.len()));
                break;
            }
        }

        if let Some((is_method, mut arg_pos)) = matched {
            let line_no = bytes[..pos].iter().filter(|&&b| b == b'\n').count() + 1;
            skip_rust_ws_and_comments(bytes, &mut arg_pos);
            if let Some(key) = parse_rust_string_literal(bytes, &mut arg_pos) {
                results.push((line_no, key));
                pos = arg_pos;
                continue;
            }
            if !is_method {
                // Free function call: `tr(locale, "key")` or `tf(cx.locale(), "key", ...)`
                let mut depth = 0usize;
                let mut scan = arg_pos;
                while scan < bytes.len() {
                    skip_rust_ws_and_comments(bytes, &mut scan);
                    if scan >= bytes.len() {
                        break;
                    }
                    if skip_rust_string_or_char(bytes, &mut scan) {
                        continue;
                    }
                    match bytes[scan] {
                        b'(' | b'[' | b'{' => {
                            depth += 1;
                            scan += 1;
                        }
                        b')' | b']' | b'}' => {
                            if depth == 0 {
                                break;
                            }
                            depth -= 1;
                            scan += 1;
                        }
                        b',' if depth == 0 => {
                            scan += 1;
                            skip_rust_ws_and_comments(bytes, &mut scan);
                            if let Some(key) = parse_rust_string_literal(bytes, &mut scan) {
                                results.push((line_no, key));
                            }
                            break;
                        }
                        _ => scan += 1,
                    }
                }
            }
        }

        pos += 1;
    }

    results
}

#[test]
fn static_i18n_key_audit_all_ui_and_component_keys_exist_in_catalogs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let en_raw = std::fs::read_to_string(root.join("crates/i18n/locales/en.json"))
        .expect("read en.json");
    let id_raw = std::fs::read_to_string(root.join("crates/i18n/locales/id.json"))
        .expect("read id.json");

    let en_keys = extract_flat_json_keys(&en_raw);
    let id_keys = extract_flat_json_keys(&id_raw);
    assert!(!en_keys.is_empty(), "en.json must not be empty");
    assert_eq!(en_keys, id_keys, "en.json and id.json must have identical keys");

    let mut extracted_count = 0usize;
    let mut missing = Vec::new();
    for crate_dir in ["components/src", "ui/src"] {
        let dir = root.join(crate_dir);
        assert!(dir.exists(), "expected crate source dir {}", dir.display());
        for entry in walk_rs_files(&dir) {
            let src = std::fs::read_to_string(&entry).unwrap();
            for (line_no, key) in extract_i18n_keys_from_source(&src) {
                extracted_count += 1;
                if !en_keys.contains(&key) || !id_keys.contains(&key) {
                    missing.push(format!(
                        "{}:{} -> {:?} (in_en={}, in_id={})",
                        entry.display(),
                        line_no,
                        key,
                        en_keys.contains(&key),
                        id_keys.contains(&key)
                    ));
                }
            }
        }
    }

    assert!(
        extracted_count > 100,
        "sanity check: expected >100 extracted i18n keys, found {extracted_count}"
    );
    assert!(
        missing.is_empty(),
        "Missing i18n keys in locale catalogs:\n{}",
        missing.join("\n")
    );
}

#[test]
fn static_typography_audit_no_tailwind_text_size_helpers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let forbidden = [".text_xs()", ".text_sm()", ".text_base()", ".text_lg()"];
    let mut violations = Vec::new();

    for crate_dir in ["components/src", "ui/src"] {
        let dir = root.join(crate_dir);
        assert!(dir.exists(), "expected crate source dir {}", dir.display());
        for entry in walk_rs_files(&dir) {
            let src = std::fs::read_to_string(&entry).unwrap();
            for (idx, line) in src.lines().enumerate() {
                for pat in forbidden {
                    if line.contains(pat) {
                        violations.push(format!(
                            "{}:{}: {} ({})",
                            entry.display(),
                            idx + 1,
                            line.trim(),
                            pat
                        ));
                    }
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Tailwind text size helpers detected (use t.typography.* instead):\n{}",
        violations.join("\n")
    );
}

#[test]
fn hydrate_store_states_clears_stale_queue_telemetry_progress_and_library_details() {
    let mut library = LibraryState::default();
    let mut queue = QueueState::default();
    let mut session = SessionState::default();

    // Seed stale details, job progress cache, and telemetry samples from a prior session.
    library.details.insert(
        "stale-game".into(),
        InstallDetails {
            id: "stale-game".into(),
            game_id: "stale-game".into(),
            display_name: "Stale Game".into(),
            version: "1.0.0".into(),
            latest_version: Some("1.0.0".into()),
            icon_url: None,
            background_image_path: None,
            version_synced: true,
            install_path: "/tmp/stale".into(),
            installed_size_bytes: 0,
            selected_optional_packages: Vec::new(),
            is_local_game: false,
            has_custom_background: false,
        },
    );

    queue.update_snapshot(QueueSnapshot {
        running: Some(QueueJob {
            id: "stale-job".into(),
            install_id: "stale-game".into(),
            title: "Stale Download".into(),
            progress: 0.4,
            bytes_downloaded: 400,
            total_bytes: 1000,
            speed_bps: 100_000,
        }),
        ..Default::default()
    });
    queue.record_progress(JobProgressSample {
        job_id: "stale-job".into(),
        progress: 0.65,
        bytes_downloaded: 650,
        total_bytes: 1000,
        speed_bps: 250_000,
        net_bps: 250_000,
        disk_bps: 250_000,
        phase: None,
    });
    queue.push_telemetry(TelemetrySample {
        net_bps: 250_000,
        disk_bps: 120_000,
    });
    assert!(!queue.progress_by_job_id.is_empty());
    assert!(!queue.telemetry_samples().is_empty());

    // Hydrate with a new snapshot that ALSO has an active_install_id (the bug only triggered
    // when active_install_id was Some(...), leaving prior non-active details in the map).
    let next_card = InstallCard::test_stub("fresh-game", "Fresh Game");
    let next_snapshot = BootstrapSnapshot {
        installs: vec![next_card],
        active_install_id: Some("fresh-game".into()),
        queue: QueueSnapshot {
            running: Some(QueueJob {
                id: "fresh-job".into(),
                install_id: "fresh-game".into(),
                title: "Fresh Update".into(),
                progress: 0.1,
                bytes_downloaded: 100,
                total_bytes: 1000,
                speed_bps: 50_000,
            }),
            ..Default::default()
        },
        native_proton: NativeProtonStatus::default(),
        dolphin_hud: dolphin_domain::DolphinHudStatus::default(),
        app_update: dolphin_domain::AppUpdateStatus::default(),
        catalog: Vec::new(),
        install_details: HashMap::from([(
            "fresh-game".into(),
            InstallDetails {
                id: "fresh-game".into(),
                game_id: "fresh-game".into(),
                display_name: "Fresh Game".into(),
                version: "1.0.0".into(),
                latest_version: None,
                icon_url: None,
                background_image_path: None,
                version_synced: true,
                install_path: "/games/fresh-game".into(),
                installed_size_bytes: 0,
                selected_optional_packages: Vec::new(),
                is_local_game: false,
                has_custom_background: false,
            },
        )]),
        install_settings: HashMap::new(),
        global_settings: GlobalSettings::default(),
        prefixes: Vec::new(),
        xxmi: dolphin_domain::XxmiOverview::default(),
        connectivity: ConnectivityStatus::Online,
        running_state: RunningState::Idle,
        running_installs: HashMap::new(),
    };

    hydrate_store_states(
        &next_snapshot,
        Vec::new(),
        HashMap::new(),
        &mut library,
        &mut queue,
        &mut session,
    );

    assert!(
        !library.details.contains_key("stale-game"),
        "expected stale details to be cleared unconditionally on bootstrap, found: {:?}",
        library.details.keys().collect::<Vec<_>>()
    );
    assert!(
        library.details.contains_key("fresh-game"),
        "expected fresh snapshot install_details to be preserved on bootstrap"
    );
    assert!(
        queue.progress_by_job_id.is_empty(),
        "expected stale progress_by_job_id to be cleared on bootstrap"
    );
    assert!(
        queue.telemetry_samples().is_empty(),
        "expected stale telemetry samples to be cleared on bootstrap"
    );
    assert_eq!(
        queue.snapshot.running.as_ref().map(|j| j.id.as_str()),
        Some("fresh-job")
    );
}

#[test]
fn configured_session_state_initializes_log_file() {
    struct TempCleanup(Vec<PathBuf>);
    impl Drop for TempCleanup {
        fn drop(&mut self) {
            for dir in &self.0 {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let base = std::env::temp_dir().join(format!(
        "dolphin_startup_test_{}_{}",
        std::process::id(),
        nanos
    ));
    let log_dir = base.join("logs");
    let _cleanup = TempCleanup(vec![base]);

    let mut session =
        dolphin_app::create_configured_session_state(log_dir.clone(), "LinuxBackend");

    assert_eq!(session.log_dir_path(), log_dir);

    let logger = session.file_logger().expect("session file logger attached");
    logger.flush();
    let log_file = session
        .current_log_file()
        .expect("session log file initialized");
    assert!(log_file.exists(), "log file should be created on disk");
    let header_text = std::fs::read_to_string(&log_file).expect("read session log header");
    assert!(header_text.contains("LinuxBackend"));

    session.push_notification(
        "Bootstrap error check",
        true,
        Some("detail line".to_string()),
        "app::bootstrap",
    );
    session
        .file_logger()
        .expect("session file logger attached")
        .flush();
    let updated_text = std::fs::read_to_string(&log_file).expect("read appended session log");
    assert!(updated_text.contains("Bootstrap error check"));
    assert!(updated_text.contains("detail line"));
}

#[test]
fn pre_hydration_populates_stores_and_active_details_before_window_render() {
    use std::sync::{Arc, Mutex};

    use gpui::{AppContext, QuitMode};
    use dolphin_backend_linux::{LinuxBackend, LinuxBackendConfig, LinuxDirs};
    use tempfile::TempDir;

    let tmp = TempDir::new().expect("create temp dir");
    let root = tmp.path();
    let dirs = LinuxDirs {
        config_dir: root.join("config"),
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
    };
    let linux = LinuxBackend::with_config(LinuxBackendConfig::with_dirs(dirs))
        .expect("init LinuxBackend with temp dirs");

    let catalog_len = Arc::new(Mutex::new(0usize));
    let has_active_catalog = Arc::new(Mutex::new(false));
    let setup_completed = Arc::new(Mutex::new(true));

    let catalog_len_out = Arc::clone(&catalog_len);
    let has_active_out = Arc::clone(&has_active_catalog);
    let setup_out = Arc::clone(&setup_completed);

    gpui_platform::headless()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            let library = cx.new(|_| LibraryEntity::default());
            let queue = cx.new(|_| QueueUiEntity::default());
            let session = cx.new(|_| SessionEntity::default());

            dolphin_app::hydrate_initial_bootstrap_blocking(
                &linux, &library, &queue, &session, cx,
            );

            let lib = library.read(cx);
            *catalog_len_out.lock().unwrap() = lib.catalog.len();
            *has_active_out.lock().unwrap() = lib.active_catalog_entry().is_some();
            *setup_out.lock().unwrap() = session.read(cx).global_settings.setup_completed;

            cx.spawn(async move |cx| {
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    assert!(
        *catalog_len.lock().unwrap() > 0,
        "Pre-hydration must populate catalog before opening GPUI window"
    );
    assert!(
        *has_active_catalog.lock().unwrap(),
        "Pre-hydration must auto-select first catalog entry before opening GPUI window"
    );
    assert!(
        !*setup_completed.lock().unwrap(),
        "Pre-hydration must propagate fresh config setup_completed == false before Frame 1"
    );

    let app_src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for file in walk_rs_files(&app_src_dir) {
        let content = std::fs::read_to_string(&file).expect("read app/src file");
        assert!(
            !content.contains("spawn_bootstrap_sync"),
            "Legacy async spawn_bootstrap_sync must be removed from {}",
            file.display()
        );
    }
}

#[test]
fn cli_version_prints_dolphin_launcher_version_without_starting_supervisor() {
    let bin = env!("CARGO_BIN_EXE_dolphin-launcher");
    for flag in ["--version", "-V"] {
        let out = std::process::Command::new(bin)
            .arg(flag)
            .output()
            .expect("run dolphin-launcher --version");
        assert!(out.status.success(), "{flag} failed: {:?}", out.status);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("Dolphin Launcher "),
            "expected Dolphin Launcher version string, got: {stdout}"
        );
    }
}

#[test]
fn cli_uninstall_purge_data_removes_launcher_and_preserves_games_and_prefixes() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let data_home = tmp.path().join("data");
    let config_home = tmp.path().join("config");
    let cache_home = tmp.path().join("cache");
    let state_home = tmp.path().join("state");

    let dolphin_bin = data_home.join("dolphin-launcher/bin/dolphin-launcher");
    std::fs::create_dir_all(dolphin_bin.parent().unwrap()).unwrap();
    std::fs::write(&dolphin_bin, b"binary").unwrap();

    let cfg_dir = config_home.join("dolphin-launcher");
    std::fs::create_dir_all(&cfg_dir).unwrap();
    std::fs::write(cfg_dir.join("config.json"), b"{}").unwrap();

    let games_dir = data_home.join("dolphin-launcher/games");
    let prefixes_dir = data_home.join("dolphin-launcher/prefixes");
    std::fs::create_dir_all(&games_dir).unwrap();
    std::fs::create_dir_all(&prefixes_dir).unwrap();
    std::fs::write(games_dir.join("keep.txt"), b"game").unwrap();
    std::fs::write(prefixes_dir.join("keep.txt"), b"prefix").unwrap();

    let bin = env!("CARGO_BIN_EXE_dolphin-launcher");
    let out = std::process::Command::new(bin)
        .args(["--uninstall", "--purge-data"])
        .env("HOME", &home)
        .env("XDG_DATA_HOME", &data_home)
        .env("XDG_CONFIG_HOME", &config_home)
        .env("XDG_CACHE_HOME", &cache_home)
        .env("XDG_STATE_HOME", &state_home)
        .output()
        .expect("run dolphin-launcher --uninstall --purge-data");

    assert!(
        out.status.success(),
        "--uninstall failed: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Dolphin Launcher uninstalled"));
    assert!(stdout.contains("Preserved games directory:"));
    assert!(stdout.contains("Preserved prefixes directory:"));
    assert!(!data_home.join("dolphin-launcher/bin").exists());
    assert!(!data_home.join("dolphin-launcher/meta.json").exists());
    assert!(data_home.join("dolphin-launcher").exists());
    assert!(!cfg_dir.exists());
    assert!(games_dir.join("keep.txt").exists());
    assert!(prefixes_dir.join("keep.txt").exists());
}

#[test]
fn ui_child_allocator_config_does_not_inject_malloc_arena_max_into_child_env() {
    let had_env = std::env::var_os("MALLOC_ARENA_MAX");
    let _ = dolphin_app::configure_ui_child_allocator();
    assert_eq!(
        std::env::var_os("MALLOC_ARENA_MAX"),
        had_env,
        "configure_ui_child_allocator must never mutate MALLOC_ARENA_MAX in process environ"
    );

    if had_env.is_none() {
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", "printf '%s' \"${MALLOC_ARENA_MAX:-__UNSET__}\""])
            .output()
            .expect("spawn child shell");
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout), "__UNSET__");
    }
}
