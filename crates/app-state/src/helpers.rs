//! Shared pure UI state helpers for icon fallback and runner option selection.

use hyperx_domain::RunnerGroup;

/// Selects the first non-empty trimmed icon path from priority candidates.
pub fn pick_game_icon_path<'a>(
    candidates: impl IntoIterator<Item = Option<&'a str>>,
) -> Option<&'a str> {
    candidates
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|path| !path.is_empty())
}

/// Extracts installed runner version strings across runner groups.
/// Returns an empty `Vec` when no Proton/Wine runner is installed on disk yet.
pub fn extract_runner_options(runners: &[RunnerGroup]) -> Vec<String> {
    runners
        .iter()
        .flat_map(|g| {
            g.versions
                .iter()
                .filter(|v| v.installed)
                .map(|v| v.version.clone())
        })
        .collect()
}

/// Resolves the selected dropdown index for a target runner version.
/// Returns exact matching index if found, or index 0 if target is not found but options exist,
/// or `None` if `options` is empty.
pub fn sync_runner_selection_index(options: &[String], target: &str) -> Option<usize> {
    if options.is_empty() {
        return None;
    }
    let target_trimmed = target.trim();
    if target_trimmed.is_empty() {
        return Some(0);
    }
    options
        .iter()
        .position(|opt| opt == target_trimmed)
        .or(Some(0))
}

#[cfg(test)]
mod tests {
    use hyperx_domain::{RunnerGroup, RunnerVersion};

    use super::*;

    #[test]
    fn pick_game_icon_path_returns_first_non_empty_trimmed_candidate() {
        assert_eq!(pick_game_icon_path([None, Some("   "), Some("")]), None);
        assert_eq!(
            pick_game_icon_path([
                None,
                Some("  "),
                Some("  icons/wuwa.png  "),
                Some("fallback.png")
            ]),
            Some("icons/wuwa.png")
        );
    }

    #[test]
    fn extract_runner_options_and_sync_selection_index() {
        let groups = vec![
            RunnerGroup {
                name: "Proton".into(),
                description: "Proton".into(),
                versions: vec![
                    RunnerVersion {
                        version: "Proton-GE-9-20".into(),
                        installed: true,
                        downloading: false,
                        progress: 1.0,
                    },
                    RunnerVersion {
                        version: "Proton-GE-9-21".into(),
                        installed: false,
                        downloading: false,
                        progress: 0.0,
                    },
                ],
            },
            RunnerGroup {
                name: "Wine".into(),
                description: "Wine".into(),
                versions: vec![RunnerVersion {
                    version: "Wine-GE-8-26".into(),
                    installed: true,
                    downloading: false,
                    progress: 1.0,
                }],
            },
        ];

        let opts = extract_runner_options(&groups);
        assert_eq!(
            opts,
            vec!["Proton-GE-9-20".to_string(), "Wine-GE-8-26".to_string()]
        );
        assert_eq!(sync_runner_selection_index(&[], "Proton-GE-9-20"), None);
        assert_eq!(sync_runner_selection_index(&opts, ""), Some(0));
        assert_eq!(sync_runner_selection_index(&opts, "Wine-GE-8-26"), Some(1));
        assert_eq!(sync_runner_selection_index(&opts, "Unknown"), Some(0));
    }
}
