//! Compatibility runners (Proton, Wine) state and installation tracking.

use hyperx_domain::{RunnerGroup, RunnerVersion};

/// Headless runners management state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RunnersState {
    pub runner_groups: Vec<RunnerGroup>,
    pub active_category: Option<String>,
}

impl RunnersState {
    /// Initializes runners from a backend bootstrap snapshot.
    pub fn apply_bootstrap(&mut self, runners: Vec<RunnerGroup>) {
        if self.active_category.is_none() && !runners.is_empty() {
            self.active_category = Some(runners[0].name.clone());
        }
        self.runner_groups = runners;
    }

    /// Replaces runner groups from backend sync events while maintaining active category selection if valid.
    pub fn set_groups(&mut self, groups: Vec<RunnerGroup>) {
        if let Some(active) = &self.active_category {
            if !groups.iter().any(|g| &g.name == active) {
                self.active_category = groups.first().map(|g| g.name.clone());
            }
        } else {
            self.active_category = groups.first().map(|g| g.name.clone());
        }
        self.runner_groups = groups;
    }

    /// Updates download or installation status for a specific runner release.
    pub fn update_progress(&mut self, version: &str, progress: f32, installed: bool) {
        for group in &mut self.runner_groups {
            for rv in &mut group.versions {
                if rv.version == version {
                    rv.progress = progress;
                    rv.installed = installed;
                    rv.downloading = !installed && progress > 0.0 && progress < 1.0;
                }
            }
        }
    }
}

/// Evaluates whether a runner version matches a case-insensitive query string.
pub fn runner_filter_matches(version: &RunnerVersion, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    version
        .version
        .to_lowercase()
        .contains(&trimmed.to_lowercase())
}

/// Computes the base directory holding compatibility runner families.
pub fn runners_base_directory(default_install_dir: &str) -> String {
    let trimmed = default_install_dir.trim().trim_end_matches('/');
    if let Some(parent) = trimmed.strip_suffix("/games").filter(|p| !p.is_empty()) {
        return format!("{parent}/runners");
    }
    if !trimmed.is_empty() {
        if let Some((parent, _)) = trimmed.rsplit_once('/').filter(|(p, _)| !p.is_empty()) {
            return format!("{parent}/runners");
        }
        return format!("{trimmed}/runners");
    }
    "/home/user/.local/share/hyperx-launcher/runners".to_string()
}

/// Computes the directory for a compatibility runner family (e.g. `Proton-GE`).
pub fn runner_family_directory(default_install_dir: &str, group_name: &str) -> String {
    let base = runners_base_directory(default_install_dir);
    let clean_group = group_name.trim().trim_matches('/');
    if clean_group.is_empty() {
        base
    } else {
        format!("{base}/{clean_group}")
    }
}

/// Resolves the directory for a runner family, preferring explicitly configured `runners_dir`
/// over the derived path from `default_install_dir`.
pub fn resolve_runner_family_directory(
    runners_dir: &str,
    default_install_dir: &str,
    group_name: &str,
) -> String {
    let trimmed_runners = runners_dir.trim().trim_end_matches('/');
    let clean_group = group_name.trim().trim_matches('/');
    if !trimmed_runners.is_empty() {
        if clean_group.is_empty() {
            trimmed_runners.to_string()
        } else {
            format!("{trimmed_runners}/{clean_group}")
        }
    } else {
        runner_family_directory(default_install_dir, group_name)
    }
}

/// Computes the installation directory for a specific compatibility runner version.
pub fn runner_version_directory(
    default_install_dir: &str,
    group_name: &str,
    version: &str,
) -> String {
    let family_dir = runner_family_directory(default_install_dir, group_name);
    let clean_version = version.trim().trim_matches('/');
    if clean_version.is_empty() {
        family_dir
    } else {
        format!("{family_dir}/{clean_version}")
    }
}

/// Collects all runner version names across runner groups in display order.
pub fn collect_runner_names(runners: &[RunnerGroup]) -> Vec<String> {
    runners
        .iter()
        .flat_map(|g| g.versions.iter().map(|v| v.version.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runner_filter_matches_is_case_insensitive_and_ignores_whitespace() {
        let v = RunnerVersion {
            version: "Proton-GE-9-20".into(),
            installed: true,
            downloading: false,
            progress: 1.0,
        };
        assert!(runner_filter_matches(&v, "ge-9"));
        assert!(runner_filter_matches(&v, "PROTON"));
        assert!(runner_filter_matches(&v, ""));
        assert!(runner_filter_matches(&v, "   "));
        assert!(!runner_filter_matches(&v, "wine-10"));
    }

    #[test]
    fn runner_directory_helpers_derive_clean_linux_paths() {
        let default_games = "/home/user/.local/share/hyperx-launcher/games";
        assert_eq!(
            runners_base_directory(default_games),
            "/home/user/.local/share/hyperx-launcher/runners"
        );
        assert_eq!(
            runner_family_directory(default_games, "Proton-GE"),
            "/home/user/.local/share/hyperx-launcher/runners/Proton-GE"
        );
        assert_eq!(
            runner_version_directory(default_games, "Proton-GE", "Proton-GE-9-20"),
            "/home/user/.local/share/hyperx-launcher/runners/Proton-GE/Proton-GE-9-20"
        );

        // Trailing slash on default_install_dir is normalized cleanly.
        assert_eq!(
            runner_version_directory(
                "/home/user/.local/share/hyperx-launcher/games/",
                "Wine-GE",
                "Wine-GE-8-26"
            ),
            "/home/user/.local/share/hyperx-launcher/runners/Wine-GE/Wine-GE-8-26"
        );

        // Custom install root places runners sibling folder cleanly.
        assert_eq!(
            runners_base_directory("/mnt/nvme/Games"),
            "/mnt/nvme/runners"
        );

        // Empty install directory falls back cleanly to standard XDG data path.
        assert_eq!(
            runners_base_directory(""),
            "/home/user/.local/share/hyperx-launcher/runners"
        );
    }

    #[test]
    fn resolve_runner_family_directory_prefers_runners_dir_over_install_dir() {
        let runners_dir = "/home/user/.local/share/hyperx-launcher/runners";
        let default_install_dir = "/mnt/nvme/Games";

        assert_eq!(
            resolve_runner_family_directory(runners_dir, default_install_dir, "Proton-GE"),
            "/home/user/.local/share/hyperx-launcher/runners/Proton-GE"
        );
        assert_eq!(
            resolve_runner_family_directory(runners_dir, default_install_dir, ""),
            "/home/user/.local/share/hyperx-launcher/runners"
        );
        assert_eq!(
            resolve_runner_family_directory("", default_install_dir, "Proton-GE"),
            runner_family_directory(default_install_dir, "Proton-GE")
        );
        assert_eq!(
            resolve_runner_family_directory("", default_install_dir, "Proton-GE"),
            "/mnt/nvme/runners/Proton-GE"
        );
    }
}
