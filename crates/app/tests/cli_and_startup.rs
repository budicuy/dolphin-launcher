use std::path::{Path, PathBuf};

use hyperx_app::cli::{
    next_mock_preset, parse_cli_args, parse_cli_command, resolve_initial_install_focus,
    usage_text, CliArgs, CliCommand,
};
use hyperx_app::collect_embedded_fonts;
use hyperx_domain::{InstallCard, MockScenarioPreset};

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

#[test]
fn cli_args_parse_defaults_equals_syntax_and_all_presets() {
    let defaults = parse_cli_args(["hyperx-launcher".to_string()]).unwrap();
    assert_eq!(
        defaults,
        CliArgs {
            install_id: None,
            mock_preset: MockScenarioPreset::PopulatedIdle,
        }
    );

    let space_args = parse_cli_args([
        "hyperx-launcher".into(),
        "--install".into(),
        "game_1".into(),
        "--mock-preset".into(),
        "downloading".into(),
    ])
    .unwrap();
    assert_eq!(space_args.install_id.as_deref(), Some("game_1"));
    assert_eq!(
        space_args.mock_preset,
        MockScenarioPreset::DownloadingAndQueued
    );

    let eq_args = parse_cli_args([
        "hyperx-launcher".into(),
        "--install=aether".into(),
        "--mock-preset=LIMITED_OFFLINE".into(),
    ])
    .unwrap();
    assert_eq!(eq_args.install_id.as_deref(), Some("aether"));
    assert_eq!(eq_args.mock_preset, MockScenarioPreset::LimitedOffline);

    let preset_cases = [
        ("populated", MockScenarioPreset::PopulatedIdle),
        ("populated-idle", MockScenarioPreset::PopulatedIdle),
        ("populated_idle", MockScenarioPreset::PopulatedIdle),
        ("empty", MockScenarioPreset::EmptyLibrary),
        ("empty-library", MockScenarioPreset::EmptyLibrary),
        ("empty_library", MockScenarioPreset::EmptyLibrary),
        ("downloading", MockScenarioPreset::DownloadingAndQueued),
        (
            "downloading-and-queued",
            MockScenarioPreset::DownloadingAndQueued,
        ),
        (
            "downloading_and_queued",
            MockScenarioPreset::DownloadingAndQueued,
        ),
        ("runner", MockScenarioPreset::RunnerInstalling),
        ("runner-installing", MockScenarioPreset::RunnerInstalling),
        ("runner_installing", MockScenarioPreset::RunnerInstalling),
        ("limited", MockScenarioPreset::LimitedOffline),
        ("offline", MockScenarioPreset::LimitedOffline),
        ("limited-offline", MockScenarioPreset::LimitedOffline),
        ("limited_offline", MockScenarioPreset::LimitedOffline),
    ];

    for (raw, expected) in preset_cases {
        let parsed =
            parse_cli_args(["hyperx-launcher".into(), "--mock-preset".into(), raw.into()]).unwrap();
        assert_eq!(parsed.mock_preset, expected, "preset alias '{raw}' failed");
    }
}

#[test]
fn cli_args_reject_missing_values_empty_install_unknown_presets_and_unknown_flags() {
    let invalid_cases = [
        vec!["hyperx-launcher".into(), "--install".into()],
        vec!["hyperx-launcher".into(), "--install".into(), "".into()],
        vec!["hyperx-launcher".into(), "--install".into(), "   ".into()],
        vec!["hyperx-launcher".into(), "--install=".into()],
        vec!["hyperx-launcher".into(), "--mock-preset".into()],
        vec!["hyperx-launcher".into(), "--mock-preset=".into()],
        vec![
            "hyperx-launcher".into(),
            "--mock-preset".into(),
            "nonexistent".into(),
        ],
        vec!["hyperx-launcher".into(), "--bogus-flag".into()],
        vec!["hyperx-launcher".into(), "unexpected_positional".into()],
    ];

    for case in invalid_cases {
        let res = parse_cli_args(case.clone());
        assert!(res.is_err(), "expected error for args {case:?}, got {res:?}");
    }
}

#[test]
fn cli_install_handles_known_unknown_and_none_ids() {
    let installs = vec![InstallCard::test_stub("game_1", "Starfall Chronicles")];

    let good = parse_cli_args([
        "hyperx-launcher".into(),
        "--install".into(),
        "game_1".into(),
        "--mock-preset".into(),
        "downloading".into(),
    ])
    .unwrap();
    assert_eq!(
        resolve_initial_install_focus(&good, &installs)
            .unwrap()
            .as_deref(),
        Some("game_1")
    );

    let missing = parse_cli_args(["hyperx-launcher".into(), "--install".into(), "missing_id".into()])
        .unwrap();
    let err = resolve_initial_install_focus(&missing, &installs).unwrap_err();
    assert!(
        err.contains("missing_id"),
        "expected error naming missing_id, got: {err}"
    );

    let none = parse_cli_args(["hyperx-launcher".into()]).unwrap();
    assert_eq!(resolve_initial_install_focus(&none, &installs).unwrap(), None);
}

#[test]
fn mock_preset_cycle_visits_all_five_variants() {
    let mut visited = Vec::new();
    let mut current = MockScenarioPreset::PopulatedIdle;
    for _ in 0..5 {
        visited.push(current);
        current = next_mock_preset(current);
    }
    assert_eq!(current, MockScenarioPreset::PopulatedIdle);
    assert_eq!(
        visited,
        vec![
            MockScenarioPreset::PopulatedIdle,
            MockScenarioPreset::EmptyLibrary,
            MockScenarioPreset::DownloadingAndQueued,
            MockScenarioPreset::RunnerInstalling,
            MockScenarioPreset::LimitedOffline,
        ]
    );
}

#[test]
fn cli_help_and_embedded_fonts_are_available() {
    assert_eq!(
        parse_cli_command(["hyperx-launcher".into(), "--help".into()]).unwrap(),
        CliCommand::Help
    );
    assert_eq!(
        parse_cli_command(["hyperx-launcher".into(), "-h".into()]).unwrap(),
        CliCommand::Help
    );
    assert!(usage_text().contains("--install"));
    assert!(usage_text().contains("--mock-preset"));

    let err = parse_cli_args(["hyperx-launcher".into(), "--help".into()]).unwrap_err();
    assert!(err.contains("USAGE:"));

    let fonts = collect_embedded_fonts();
    assert_eq!(fonts.len(), 7, "expected all 7 bundled .ttf fonts");
    assert!(fonts.iter().all(|font| !font.is_empty()));
}

#[test]
fn static_token_audit_has_no_literal_colors_or_standalone_px_outside_tokens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for crate_dir in ["crates/ui_kit/src", "crates/ui_shell/src", "crates/app/src"] {
        let dir = root.join(crate_dir);
        assert!(dir.exists(), "expected crate source dir {}", dir.display());
        for entry in walk_rs_files(&dir) {
            if entry.file_name().and_then(|n| n.to_str()) == Some("tokens.rs") {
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
