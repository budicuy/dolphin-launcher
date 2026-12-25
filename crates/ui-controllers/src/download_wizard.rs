//! Pure headless Download / Import Existing Game Wizard state, import rules,
//! preflight sizing helpers, and request builders (zero GPUI).

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use dolphin_domain::{CreateInstallRequest, DiskSpaceEstimate, GamePreflightInfo};

static SUFFIX_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Independent rules and state for folder-first Existing Game Import flows.
pub mod import_rules {
    use dolphin_domain::CreateInstallRequest;

    use super::build_download_request;

    /// Tracks optional manual `.exe` override visibility and import validation errors.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct ImportFormState {
        manual_exe_override: bool,
        error_message: Option<String>,
    }

    impl ImportFormState {
        /// Resets import override and validation state when switching games.
        pub fn reset(&mut self) {
            self.manual_exe_override = false;
            self.error_message = None;
        }

        /// Returns `true` when the optional executable override input should be shown.
        pub fn show_executable_override(&self) -> bool {
            self.manual_exe_override
        }

        /// Toggles the optional executable override section.
        pub fn toggle_exe_override(&mut self) {
            self.manual_exe_override = !self.manual_exe_override;
            self.error_message = None;
        }

        /// Forces the executable override section open (for example, on ambiguous folder detection).
        pub fn reveal_exe_override(&mut self, error: Option<String>) {
            self.manual_exe_override = true;
            self.error_message = error;
        }

        /// Updates or clears the current inline validation/backend error message.
        pub fn set_error(&mut self, error: Option<String>) {
            self.error_message = error;
        }

        /// Returns the inline error message to surface inside the modal, if any.
        pub fn error_message(&self) -> Option<&str> {
            self.error_message.as_deref()
        }

        /// Returns `true` when the minimum required folder input is non-empty for import.
        pub fn is_import_ready(&self, install_dir: &str) -> bool {
            !install_dir.trim().is_empty()
        }
    }

    /// Returns `true` when a backend error indicates manual `.exe` disambiguation/selection is needed.
    pub fn should_reveal_exe_override_on_error(err_msg: &str) -> bool {
        err_msg.to_ascii_lowercase().contains("executable")
    }

    /// Builds a [`CreateInstallRequest`] honoring folder-first semantics: omits `executable_path`
    /// unless `existing_install` is active with manual executable override enabled.
    #[allow(clippy::too_many_arguments)]
    pub fn build_modal_submit_request(
        game_id: &str,
        install_dir: &str,
        executable_override: &str,
        prefix_dir: &str,
        existing_install: bool,
        skip_hash: bool,
        verify_on_import: bool,
        selected_optional_packages: &[String],
        rules: &ImportFormState,
    ) -> CreateInstallRequest {
        let exe_arg = if existing_install && rules.show_executable_override() {
            executable_override
        } else {
            ""
        };
        let mut req = build_download_request(
            game_id,
            install_dir,
            exe_arg,
            prefix_dir,
            existing_install,
            skip_hash,
        );
        req.verify_on_import = existing_install && verify_on_import;
        req.selected_optional_packages = selected_optional_packages.to_vec();
        req
    }
}

pub use import_rules::*;

/// Builds a structured installation creation request.
#[allow(clippy::too_many_arguments)]
pub fn build_download_request(
    game_id: &str,
    install_dir: &str,
    executable_path: &str,
    prefix_dir: &str,
    existing_install: bool,
    skip_hash: bool,
) -> CreateInstallRequest {
    CreateInstallRequest {
        game_id: game_id.trim().to_string(),
        install_dir: install_dir.trim().to_string(),
        executable_path: executable_path.trim().to_string(),
        prefix_dir: prefix_dir.trim().to_string(),
        existing_install,
        skip_hash,
        ..CreateInstallRequest::default()
    }
}

/// Generates a pseudo-random 10-digit suffix in `1_000_000_000..=9_999_999_999` for unique Wine prefixes.
pub fn generate_10_digit_suffix() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(123456789);
    let counter = SUFFIX_COUNTER.fetch_add(0x9e3779b97f4a7c15, Ordering::Relaxed);
    let mut x = nanos ^ counter;
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58476d1ce4e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d049bb133111eb);
    x ^= x >> 31;
    (x % 9_000_000_000) + 1_000_000_000
}

/// Computes the default installation directory for a game.
pub fn default_install_path(game_id: &str, default_install_dir: &str) -> String {
    if default_install_dir.is_empty() {
        format!("/home/games/{game_id}")
    } else {
        format!("{}/{game_id}", default_install_dir.trim_end_matches('/'))
    }
}

/// Computes the default shared Wine/Proton prefix directory (`<default_prefix_dir>/SHARED`).
pub fn default_prefix_path(default_prefix_dir: &str) -> String {
    if default_prefix_dir.is_empty() {
        "/home/prefixes/SHARED".to_string()
    } else {
        format!("{}/SHARED", default_prefix_dir.trim_end_matches('/'))
    }
}

/// Computes the default shared Wine/Proton prefix directory (`<default_prefix_dir>/SHARED`).
pub fn resolve_default_prefix_path(default_prefix_dir: &str) -> String {
    default_prefix_path(default_prefix_dir)
}

/// Returns the default fallback Linux disk space estimate prior to preflight resolution.
pub fn default_disk_estimate() -> DiskSpaceEstimate {
    DiskSpaceEstimate {
        used_bytes: 0,
        required_bytes: 45 * 1024 * 1024 * 1024,
        free_bytes: 120 * 1024 * 1024 * 1024,
    }
}

/// Converts resolved [`GamePreflightInfo`] into a [`DiskSpaceEstimate`].
pub fn compute_disk_estimate_from_preflight(info: &GamePreflightInfo) -> DiskSpaceEstimate {
    let used_bytes = info
        .total_disk_bytes
        .saturating_sub(info.available_disk_bytes);
    DiskSpaceEstimate {
        used_bytes,
        required_bytes: info.required_disk_bytes,
        free_bytes: info.available_disk_bytes,
    }
}

/// Computes total required disk space including selected optional audio packs.
pub fn effective_required_bytes(
    preflight: Option<&GamePreflightInfo>,
    fallback_estimate: &DiskSpaceEstimate,
    selected_optional_packages: &HashSet<String>,
) -> u64 {
    let Some(pf) = preflight else {
        return fallback_estimate.required_bytes;
    };
    let extra: u64 = pf
        .optional_packages
        .iter()
        .filter(|p| selected_optional_packages.contains(&p.id))
        .map(|p| p.required_disk_bytes)
        .sum();
    pf.required_disk_bytes.saturating_add(extra)
}

/// Computes total network download size including selected optional audio packs.
pub fn effective_download_bytes(
    preflight: Option<&GamePreflightInfo>,
    selected_optional_packages: &HashSet<String>,
) -> u64 {
    let Some(pf) = preflight else {
        return 0;
    };
    let extra: u64 = pf
        .optional_packages
        .iter()
        .filter(|p| selected_optional_packages.contains(&p.id))
        .map(|p| p.download_size_bytes)
        .sum();
    pf.download_size_bytes.saturating_add(extra)
}

/// Toggles selection of an optional package inside `selected`.
/// Empty/whitespace-only IDs are ignored.
pub fn toggle_optional_package_in_set(selected: &mut HashSet<String>, pkg_id: &str) {
    let trimmed = pkg_id.trim();
    if trimmed.is_empty() {
        return;
    }
    if !selected.remove(trimmed) {
        selected.insert(trimmed.to_string());
    }
}

/// Headless controller state for the Download / Import Existing Game Wizard modal.
#[derive(Debug, Clone, PartialEq)]
pub struct DownloadWizardState {
    pub game_id: String,
    pub auto_default_install_dir: String,
    pub import_state: ImportFormState,
    pub disk_estimate: DiskSpaceEstimate,
    pub preflight: Option<GamePreflightInfo>,
    pub is_loading_preflight: bool,
    pub preflight_error: Option<String>,
    pub selected_optional_packages: HashSet<String>,
    pub preflight_generation: u64,
    pub is_submitting: bool,
}

impl Default for DownloadWizardState {
    fn default() -> Self {
        Self {
            game_id: String::new(),
            auto_default_install_dir: String::new(),
            import_state: ImportFormState::default(),
            disk_estimate: default_disk_estimate(),
            preflight: None,
            is_loading_preflight: false,
            preflight_error: None,
            selected_optional_packages: HashSet::new(),
            preflight_generation: 0,
            is_submitting: false,
        }
    }
}

impl DownloadWizardState {
    /// Creates a fresh [`DownloadWizardState`] initialized with fallback disk estimates.
    pub fn new() -> Self {
        Self::default()
    }

    /// Resets wizard state for a target game and returns `(install_path, prefix_path)`.
    pub fn reset_for_game(
        &mut self,
        game_id: impl Into<String>,
        default_install_dir: &str,
        default_prefix_dir: &str,
    ) -> (String, String) {
        let game_id = game_id.into();
        let install_path = default_install_path(&game_id, default_install_dir);
        let prefix_path = resolve_default_prefix_path(default_prefix_dir);

        self.game_id = game_id;
        self.auto_default_install_dir = install_path.clone();
        self.is_submitting = false;
        self.import_state.reset();
        self.selected_optional_packages.clear();
        self.preflight = None;
        self.preflight_error = None;
        self.is_loading_preflight = false;
        // Bump generation so any in-flight preflight started for the previous game is ignored.
        self.preflight_generation = self.preflight_generation.wrapping_add(1);

        (install_path, prefix_path)
    }

    /// Starts a new preflight fetch generation and marks preflight loading.
    pub fn begin_preflight(&mut self) -> u64 {
        self.preflight_generation = self.preflight_generation.wrapping_add(1);
        self.is_loading_preflight = true;
        self.preflight_error = None;
        self.preflight_generation
    }

    /// Applies an async preflight result if `generation` matches the active generation.
    pub fn apply_preflight_result(
        &mut self,
        generation: u64,
        result: Result<GamePreflightInfo, String>,
    ) -> bool {
        if self.preflight_generation != generation {
            return false;
        }
        self.is_loading_preflight = false;
        match result {
            Ok(info) => {
                self.disk_estimate = compute_disk_estimate_from_preflight(&info);
                self.preflight = Some(info);
                self.preflight_error = None;
            }
            Err(err) => {
                self.preflight = None;
                self.preflight_error = Some(err);
            }
        }
        true
    }

    /// Computes total required disk space including selected optional audio packs.
    pub fn effective_required_bytes(&self) -> u64 {
        effective_required_bytes(
            self.preflight.as_ref(),
            &self.disk_estimate,
            &self.selected_optional_packages,
        )
    }

    /// Computes total network download size including selected optional audio packs.
    pub fn effective_download_bytes(&self) -> u64 {
        effective_download_bytes(self.preflight.as_ref(), &self.selected_optional_packages)
    }

    /// Toggles selection of an optional package.
    pub fn toggle_optional_package(&mut self, pkg_id: &str) {
        toggle_optional_package_in_set(&mut self.selected_optional_packages, pkg_id);
    }

    /// Validates import readiness and constructs a [`CreateInstallRequest`], storing any validation error.
    #[allow(clippy::too_many_arguments)]
    pub fn validate_and_build_submit_request(
        &mut self,
        install_dir: &str,
        executable_override: &str,
        prefix_dir: &str,
        existing_install: bool,
        skip_hash: bool,
        verify_on_import: bool,
    ) -> Result<CreateInstallRequest, String> {
        if existing_install && !self.import_state.is_import_ready(install_dir) {
            let err = "Please select an existing game directory.".to_string();
            self.import_state.set_error(Some(err.clone()));
            return Err(err);
        }

        let selected_optional: Vec<String> = self
            .selected_optional_packages
            .iter()
            .cloned()
            .collect();
        let req = build_modal_submit_request(
            &self.game_id,
            install_dir,
            executable_override,
            prefix_dir,
            existing_install,
            skip_hash,
            verify_on_import,
            &selected_optional,
            &self.import_state,
        );

        self.import_state.set_error(None);
        self.is_submitting = true;
        Ok(req)
    }

    /// Marks submission succeeded and clears import override/error state.
    pub fn handle_submit_success(&mut self) {
        self.is_submitting = false;
        self.import_state.reset();
    }

    /// Marks submission failed and reveals manual `.exe` override on ambiguous import errors.
    pub fn handle_submit_error(&mut self, existing_install: bool, err_msg: &str) {
        self.is_submitting = false;
        if existing_install && should_reveal_exe_override_on_error(err_msg) {
            self.import_state
                .reveal_exe_override(Some(err_msg.to_string()));
        } else {
            self.import_state.set_error(Some(err_msg.to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::import_rules::{
        build_modal_submit_request, should_reveal_exe_override_on_error, ImportFormState,
    };
    use super::*;
    use dolphin_domain::OptionalPackageInfo;

    #[test]
    fn build_download_request_trims_fields() {
        let dl = build_download_request(
            "game_a",
            "/games/game_a",
            "/games/game_a/game.exe",
            "/prefixes/game_a",
            true,
            false,
        );
        assert_eq!(dl.game_id, "game_a");
        assert_eq!(dl.install_dir, "/games/game_a");
        assert_eq!(dl.executable_path, "/games/game_a/game.exe");
        assert_eq!(dl.prefix_dir, "/prefixes/game_a");
        assert!(dl.existing_install);
        assert!(!dl.skip_hash);

        let dl_blank = build_download_request(
            "game_b",
            "/games/game_b",
            "",
            "/prefixes/game_b",
            false,
            false,
        );
        assert_eq!(dl_blank.executable_path, "");
    }

    #[test]
    fn folder_import_rules_hide_exe_by_default_and_open_override_on_ambiguity() {
        let mut rules = ImportFormState::default();
        assert!(!rules.show_executable_override());
        assert!(!rules.is_import_ready("   "));
        assert!(rules.is_import_ready("/games/WuWa"));

        let req_folder_only = build_modal_submit_request(
            "wuwa",
            "/games/WuWa/Client/Binaries/Win64",
            "/games/WuWa/ignored.exe",
            "/prefixes/SHARED",
            true,
            false,
            false,
            &[],
            &rules,
        );
        assert_eq!(
            req_folder_only.install_dir,
            "/games/WuWa/Client/Binaries/Win64"
        );
        assert_eq!(
            req_folder_only.executable_path, "",
            "Folder-first import must leave executable_path empty when override is disabled"
        );

        rules.reveal_exe_override(Some("Multiple game executables found".into()));
        assert!(rules.show_executable_override());
        assert_eq!(
            rules.error_message(),
            Some("Multiple game executables found")
        );

        let req_with_override = build_modal_submit_request(
            "custom",
            "/games/Custom",
            "/games/Custom/GameB.exe",
            "/prefixes/SHARED",
            true,
            false,
            true,
            &["hd".to_string()],
            &rules,
        );
        assert_eq!(req_with_override.install_dir, "/games/Custom");
        assert_eq!(
            req_with_override.executable_path,
            "/games/Custom/GameB.exe"
        );
        assert!(req_with_override.verify_on_import);
        assert_eq!(
            req_with_override.selected_optional_packages,
            vec!["hd".to_string()]
        );

        let req_direct = build_modal_submit_request(
            "wuwa",
            "/games/WuWa",
            "/games/WuWa/ignored.exe",
            "/prefixes/SHARED",
            false,
            true,
            true,
            &["audio-jp".to_string()],
            &rules,
        );
        assert_eq!(req_direct.executable_path, "");
        assert!(!req_direct.verify_on_import);
        assert_eq!(
            req_direct.selected_optional_packages,
            vec!["audio-jp".to_string()]
        );

        rules.toggle_exe_override();
        assert!(!rules.show_executable_override());
        assert_eq!(rules.error_message(), None);

        assert!(should_reveal_exe_override_on_error(
            "Multiple game executables found in /games/Custom. Select the main executable manually."
        ));
        assert!(should_reveal_exe_override_on_error(
            "No game executable found in /games/Custom."
        ));
        assert!(!should_reveal_exe_override_on_error("Network timeout"));
    }

    #[test]
    fn wizard_paths_preflight_generation_and_optional_packages() {
        assert_eq!(default_install_path("hsr", "/games"), "/games/hsr");
        assert_eq!(default_install_path("hsr", ""), "/home/games/hsr");
        assert_eq!(default_prefix_path("/prefixes"), "/prefixes/SHARED");
        assert_eq!(default_prefix_path(""), "/home/prefixes/SHARED");

        let mut wiz = DownloadWizardState::new();
        let (install_dir, prefix_dir) = wiz.reset_for_game("hsr", "/games/", "/prefixes/");
        assert_eq!(install_dir, "/games/hsr");
        assert_eq!(prefix_dir, "/prefixes/SHARED");

        let gen1 = wiz.begin_preflight();
        let gen2 = wiz.begin_preflight();
        assert_ne!(gen1, gen2);
        assert!(wiz.is_loading_preflight);

        let info = GamePreflightInfo {
            game_id: "hsr".into(),
            latest_version: "3.0.0".into(),
            supports_direct_download: true,
            download_size_bytes: 1000,
            required_disk_bytes: 2000,
            available_disk_bytes: 5000,
            total_disk_bytes: 9000,
            optional_packages: vec![OptionalPackageInfo {
                id: "vo-jp".into(),
                label: "Japanese Audio".into(),
                download_size_bytes: 300,
                required_disk_bytes: 600,
            }],
        };

        // Stale generation is ignored.
        assert!(!wiz.apply_preflight_result(gen1, Ok(info.clone())));
        assert!(wiz.is_loading_preflight);

        // Current generation applies.
        assert!(wiz.apply_preflight_result(gen2, Ok(info)));
        assert!(!wiz.is_loading_preflight);
        assert_eq!(wiz.disk_estimate.used_bytes, 4000);
        assert_eq!(wiz.effective_download_bytes(), 1000);
        assert_eq!(wiz.effective_required_bytes(), 2000);

        wiz.toggle_optional_package("vo-jp");
        assert_eq!(wiz.effective_download_bytes(), 1300);
        assert_eq!(wiz.effective_required_bytes(), 2600);
    }

    #[test]
    fn wizard_submit_validation_and_dropdown_sync() {
        let mut wiz = DownloadWizardState::new();
        wiz.reset_for_game("wuwa", "/games", "/prefixes");

        let err = wiz
            .validate_and_build_submit_request(
                "   ",
                "",
                "/prefixes/SHARED",
                true,
                false,
                false,
            )
            .unwrap_err();
        assert_eq!(err, "Please select an existing game directory.");
        assert_eq!(wiz.import_state.error_message(), Some(err.as_str()));

        wiz.handle_submit_error(true, "Ambiguous executable in folder");
        assert!(wiz.import_state.show_executable_override());

        wiz.handle_submit_success();
        assert!(!wiz.is_submitting);
        assert!(!wiz.import_state.show_executable_override());
        assert_eq!(wiz.import_state.error_message(), None);
    }

    #[test]
    fn wuwa_quality_packs_and_audio_packs_are_multi_select() {
        let mut wiz = DownloadWizardState::default();
        wiz.toggle_optional_package("sd");
        assert!(wiz.selected_optional_packages.contains("sd"));

        wiz.toggle_optional_package("hd");
        assert!(wiz.selected_optional_packages.contains("sd"));
        assert!(wiz.selected_optional_packages.contains("hd"));

        // Clicking already-selected quality pack toggles it off
        wiz.toggle_optional_package("hd");
        assert!(!wiz.selected_optional_packages.contains("hd"));
        assert!(wiz.selected_optional_packages.contains("sd"));

        wiz.toggle_optional_package("UHD");
        assert!(wiz.selected_optional_packages.contains("sd"));
        assert!(wiz.selected_optional_packages.contains("UHD"));

        // Audio packs remain multi-select
        wiz.toggle_optional_package("ja-jp");
        wiz.toggle_optional_package("en-us");
        assert!(wiz.selected_optional_packages.contains("UHD"));
        assert!(wiz.selected_optional_packages.contains("ja-jp"));
        assert!(wiz.selected_optional_packages.contains("en-us"));

        wiz.toggle_optional_package("ja-jp");
        assert!(!wiz.selected_optional_packages.contains("ja-jp"));
        assert!(wiz.selected_optional_packages.contains("en-us"));
    }

    #[test]
    fn toggle_optional_package_in_set_allows_multi_select_and_import_preserves_packs() {
        let mut selected = HashSet::new();
        toggle_optional_package_in_set(&mut selected, "   ");
        assert!(selected.is_empty());

        toggle_optional_package_in_set(&mut selected, "sd");
        toggle_optional_package_in_set(&mut selected, "HD");
        toggle_optional_package_in_set(&mut selected, "ja-jp");
        toggle_optional_package_in_set(&mut selected, "zh-cn");

        assert!(selected.contains("sd"));
        assert!(selected.contains("HD"));
        assert!(selected.contains("ja-jp"));
        assert!(selected.contains("zh-cn"));

        toggle_optional_package_in_set(&mut selected, "uhd");
        assert!(selected.contains("HD"));
        assert!(selected.contains("uhd"));

        toggle_optional_package_in_set(&mut selected, "HD");
        assert!(!selected.contains("HD"));
        assert!(selected.contains("uhd"));

        toggle_optional_package_in_set(&mut selected, "ja-jp");
        assert!(!selected.contains("ja-jp"));
        assert!(selected.contains("zh-cn"));

        let mut wiz = DownloadWizardState::new();
        wiz.reset_for_game("wuwa", "/games", "/prefixes");
        wiz.toggle_optional_package("uhd");
        wiz.toggle_optional_package("ja-jp");

        let req = wiz
            .validate_and_build_submit_request(
                "/games/WuWa",
                "",
                "/prefixes/SHARED",
                true,
                false,
                true,
            )
            .expect("valid import request");
        assert!(req.existing_install);
        assert!(req.verify_on_import);
        let req_packs: HashSet<String> = req.selected_optional_packages.into_iter().collect();
        assert_eq!(
            req_packs,
            HashSet::from(["uhd".to_string(), "ja-jp".to_string()])
        );
    }

    #[test]
    fn reset_for_game_invalidates_inflight_preflight_generation() {
        let mut wiz = DownloadWizardState::new();
        wiz.reset_for_game("game_a", "/games", "/prefixes");
        let gen_a = wiz.begin_preflight();

        wiz.reset_for_game("game_b", "/games", "/prefixes");
        let stale = GamePreflightInfo {
            game_id: "game_a".into(),
            latest_version: "1.0.0".into(),
            supports_direct_download: true,
            download_size_bytes: 123,
            required_disk_bytes: 456,
            available_disk_bytes: 999,
            total_disk_bytes: 2000,
            optional_packages: Vec::new(),
        };

        let applied = wiz.apply_preflight_result(gen_a, Ok(stale));
        assert!(!applied, "stale preflight from game_a must be rejected");
        assert!(wiz.preflight.is_none());
    }
}
