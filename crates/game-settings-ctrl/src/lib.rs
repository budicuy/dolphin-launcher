//! Pure headless Game Settings controller, 5-tab metadata, FPS/args validation,
//! optional packs tracking, and uninstall confirmation gating (zero GPUI).

use std::collections::HashSet;

use hyperx_domain::{
    GameSettingTab, InstallSettingPatch, InstallSettings, OptionalPackageInfo, UninstallOptions,
};

/// Complete canonical list of all 5 Linux GameSettings tabs.
pub const GAME_SETTING_TABS: [GameSettingTab; 5] = [
    GameSettingTab::Launch,
    GameSettingTab::Fps,
    GameSettingTab::Compat,
    GameSettingTab::Manage,
    GameSettingTab::Uninstall,
];

/// Returns the display label for a [`GameSettingTab`].
pub fn game_setting_tab_label(tab: GameSettingTab) -> &'static str {
    match tab {
        GameSettingTab::Launch => "Launch",
        GameSettingTab::Fps => "FPS Unlock",
        GameSettingTab::Compat => "Compatibility",
        GameSettingTab::Manage => "Manage",
        GameSettingTab::Uninstall => "Uninstall",
    }
}

/// Computes the next tab index under Left / Right arrow wrapping.
pub fn next_tab_index(current_idx: usize, reverse: bool) -> usize {
    let len = GAME_SETTING_TABS.len();
    let idx = current_idx % len;
    if reverse {
        if idx == 0 {
            len - 1
        } else {
            idx - 1
        }
    } else {
        (idx + 1) % len
    }
}

/// Strictly gates confirmation of destructive game uninstallation.
pub fn can_confirm_uninstall(ack_checked: bool) -> bool {
    ack_checked
}

/// Focus scoping helper computing the next index under Tab / Shift+Tab wrap-around.
pub fn next_focus_index(current: Option<usize>, count: usize, reverse: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }

    match (current, reverse) {
        (None, false) => Some(0),
        (None, true) => Some(count - 1),
        (Some(idx), _) if idx >= count => Some(if reverse { count - 1 } else { 0 }),
        (Some(idx), false) => Some((idx + 1) % count),
        (Some(idx), true) => Some(if idx == 0 { count - 1 } else { idx - 1 }),
    }
}

/// Normalizes a WuWa quality tier string (`sd`, `hd`, `uhd`, case-insensitive).
pub fn normalize_wuwa_quality(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "sd" => Some("sd"),
        "hd" => Some("hd"),
        "uhd" => Some("uhd"),
        _ => None,
    }
}

/// Resolves the active WuWa quality tier from `wuwa_quality` and `installed_packages`.
/// If `wuwa_quality` is valid and either `installed_packages` is empty or contains it, returns it.
/// Otherwise falls back to the highest installed tier (`uhd` > `hd` > `sd`), or `None`.
pub fn resolve_active_wuwa_quality(
    wuwa_quality: &str,
    installed_packages: &HashSet<String>,
) -> Option<&'static str> {
    if let Some(q) = normalize_wuwa_quality(wuwa_quality)
        && (installed_packages.is_empty()
            || installed_packages.iter().any(|p| p.eq_ignore_ascii_case(q)))
    {
        return Some(q);
    }
    ["uhd", "hd", "sd"].into_iter().find(|&tier| {
        installed_packages
            .iter()
            .any(|p| p.eq_ignore_ascii_case(tier))
    })
}

/// Returns default fallback [`InstallSettings`] when none are stored for `install_id`.
pub fn default_install_settings(install_id: &str) -> InstallSettings {
    InstallSettings {
        install_id: install_id.to_string(),
        executable_path: String::new(),
        launch_args: String::new(),
        env_vars: String::new(),
        prefix_path: format!("/home/prefixes/{install_id}"),
        enable_mangohud: false,
        enable_gamemode: false,
        enable_gamescope: false,
        gamescope_args: String::new(),
        fps_unlock: false,
        target_fps: 144,
        wuwa_quality: String::new(),
    }
}

/// Validates target FPS input when FPS unlock is enabled or a value is supplied.
pub fn validate_target_fps(
    raw_fps: &str,
    fps_unlock_checked: bool,
) -> Result<Option<u32>, &'static str> {
    let trimmed = raw_fps.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    match trimmed.parse::<u32>() {
        Ok(v) if v > 0 || !fps_unlock_checked => Ok(Some(v)),
        _ => Err("Target FPS must be a number greater than 0."),
    }
}

/// Validates form inputs and produces an [`InstallSettingPatch`] ready to persist.
#[allow(clippy::too_many_arguments)]
pub fn build_install_setting_patch(
    executable_path: &str,
    launch_args: &str,
    env_vars: &str,
    prefix_path: &str,
    enable_mangohud: bool,
    enable_gamemode: bool,
    enable_gamescope: bool,
    gamescope_args: &str,
    fps_unlock: bool,
    raw_target_fps: &str,
    wuwa_quality: &str,
) -> Result<InstallSettingPatch, &'static str> {
    let target_fps = validate_target_fps(raw_target_fps, fps_unlock)?;
    Ok(InstallSettingPatch {
        executable_path: Some(executable_path.to_string()),
        launch_args: Some(launch_args.to_string()),
        env_vars: Some(env_vars.to_string()),
        prefix_path: Some(prefix_path.to_string()),
        enable_mangohud: Some(enable_mangohud),
        enable_gamemode: Some(enable_gamemode),
        enable_gamescope: Some(enable_gamescope),
        gamescope_args: Some(gamescope_args.to_string()),
        fps_unlock: Some(fps_unlock),
        target_fps,
        wuwa_quality: Some(normalize_wuwa_quality(wuwa_quality).unwrap_or("").to_string()),
    })
}

/// Applies an [`InstallSettingPatch`] in-place to an [`InstallSettings`] record.
pub fn apply_install_setting_patch(settings: &mut InstallSettings, patch: &InstallSettingPatch) {
    if let Some(ref ep) = patch.executable_path {
        settings.executable_path = ep.clone();
    }
    if let Some(ref la) = patch.launch_args {
        settings.launch_args = la.clone();
    }
    if let Some(ref ev) = patch.env_vars {
        settings.env_vars = ev.clone();
    }
    if let Some(ref pp) = patch.prefix_path {
        settings.prefix_path = pp.clone();
    }
    if let Some(mh) = patch.enable_mangohud {
        settings.enable_mangohud = mh;
    }
    if let Some(gm) = patch.enable_gamemode {
        settings.enable_gamemode = gm;
    }
    if let Some(gs) = patch.enable_gamescope {
        settings.enable_gamescope = gs;
    }
    if let Some(ref gsa) = patch.gamescope_args {
        settings.gamescope_args = gsa.clone();
    }
    if let Some(fu) = patch.fps_unlock {
        settings.fps_unlock = fu;
    }
    if let Some(tf) = patch.target_fps {
        settings.target_fps = tf;
    }
    if let Some(ref wq) = patch.wuwa_quality {
        settings.wuwa_quality = wq.clone();
    }
}

/// Constructs [`UninstallOptions`] when acknowledgement is confirmed.
pub fn build_uninstall_options(
    ack_checked: bool,
    delete_game_files: bool,
    delete_prefix_data: bool,
) -> Option<UninstallOptions> {
    if !can_confirm_uninstall(ack_checked) {
        return None;
    }
    Some(UninstallOptions {
        delete_game_files,
        delete_prefix_data,
        acknowledged: true,
    })
}

/// Headless state controller for Game Settings modal tabs, uninstall flag, and optional packs.
#[derive(Debug, Clone, PartialEq)]
pub struct GameSettingsController {
    pub install_id: String,
    pub active_tab: GameSettingTab,
    pub is_uninstalling: bool,
    pub available_optional_packages: Vec<OptionalPackageInfo>,
    pub installed_optional_packages: HashSet<String>,
    pub is_loading_packs: bool,
    pub packs_error: Option<String>,
    pub packs_generation: u64,
    pub active_wuwa_quality: String,
    pub pending_quality_download: Option<String>,
    pub pending_pack_removal: Option<(String, String)>,
}

impl Default for GameSettingsController {
    fn default() -> Self {
        Self {
            install_id: String::new(),
            active_tab: GameSettingTab::Launch,
            is_uninstalling: false,
            available_optional_packages: Vec::new(),
            installed_optional_packages: HashSet::new(),
            is_loading_packs: false,
            packs_error: None,
            packs_generation: 0,
            active_wuwa_quality: String::new(),
            pending_quality_download: None,
            pending_pack_removal: None,
        }
    }
}

impl GameSettingsController {
    /// Resets controller state for `install_id` and returns the new preflight generation.
    pub fn begin_sync_for_install(
        &mut self,
        install_id: &str,
        initial_tab: GameSettingTab,
        installed_packs: impl IntoIterator<Item = String>,
        has_details: bool,
    ) -> u64 {
        self.install_id = install_id.to_string();
        self.active_tab = initial_tab;
        self.is_uninstalling = false;
        self.installed_optional_packages = installed_packs.into_iter().collect();
        self.available_optional_packages.clear();
        self.packs_generation = self.packs_generation.wrapping_add(1);
        self.is_loading_packs = has_details;
        self.packs_error = None;
        self.pending_quality_download = None;
        self.pending_pack_removal = None;
        self.packs_generation
    }

    /// Applies resolved optional packages if `generation` and `target_install_id` still match.
    pub fn apply_preflight_packs(
        &mut self,
        generation: u64,
        target_install_id: &str,
        packages: Result<Vec<OptionalPackageInfo>, String>,
    ) -> bool {
        if self.packs_generation != generation || self.install_id != target_install_id {
            return false;
        }
        self.is_loading_packs = false;
        match packages {
            Ok(pkgs) => {
                self.packs_error = None;
                self.available_optional_packages = pkgs;
            }
            Err(err) => {
                self.packs_error = Some(err);
            }
        }
        true
    }

    /// Returns true if at least one optional package is currently installed.
    pub fn can_verify_with_optional_packs(&self) -> bool {
        !self.installed_optional_packages.is_empty()
    }

    /// Replaces `installed_optional_packages` from reactive backend updates.
    pub fn sync_installed_optional_packages(&mut self, installed: impl IntoIterator<Item = String>) {
        self.installed_optional_packages = installed.into_iter().collect();
    }

    /// Switches to `tab`.
    pub fn select_tab(&mut self, tab: GameSettingTab) {
        self.active_tab = tab;
    }

    /// Steps active tab forward or backward with wrap-around.
    pub fn step_tab(&mut self, reverse: bool) -> GameSettingTab {
        let current_idx = GAME_SETTING_TABS
            .iter()
            .position(|&t| t == self.active_tab)
            .unwrap_or(0);
        let next_idx = next_tab_index(current_idx, reverse);
        self.active_tab = GAME_SETTING_TABS[next_idx];
        self.active_tab
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uninstall_ack_validation() {
        assert!(!can_confirm_uninstall(false));
        assert!(can_confirm_uninstall(true));
        assert_eq!(build_uninstall_options(false, true, true), None);
        assert_eq!(
            build_uninstall_options(true, true, true),
            Some(UninstallOptions {
                delete_game_files: true,
                delete_prefix_data: true,
                acknowledged: true,
            })
        );
        assert_eq!(
            build_uninstall_options(true, false, true),
            Some(UninstallOptions {
                delete_game_files: false,
                delete_prefix_data: true,
                acknowledged: true,
            })
        );
    }

    #[test]
    fn focus_scoping_wrap_around_test() {
        assert_eq!(next_focus_index(None, 0, false), None);
        assert_eq!(next_focus_index(Some(0), 0, false), None);

        assert_eq!(next_focus_index(None, 3, false), Some(0));
        assert_eq!(next_focus_index(Some(0), 3, false), Some(1));
        assert_eq!(next_focus_index(Some(1), 3, false), Some(2));
        assert_eq!(next_focus_index(Some(2), 3, false), Some(0));

        assert_eq!(next_focus_index(None, 3, true), Some(2));
        assert_eq!(next_focus_index(Some(2), 3, true), Some(1));
        assert_eq!(next_focus_index(Some(1), 3, true), Some(0));
        assert_eq!(next_focus_index(Some(0), 3, true), Some(2));

        assert_eq!(next_focus_index(Some(10), 3, true), Some(2));
        assert_eq!(next_focus_index(Some(3), 3, true), Some(2));

        assert_eq!(next_focus_index(Some(10), 3, false), Some(0));
        assert_eq!(next_focus_index(Some(3), 3, false), Some(0));
    }

    #[test]
    fn game_setting_tabs_completeness() {
        assert_eq!(GAME_SETTING_TABS.len(), 5);
        assert_eq!(GAME_SETTING_TABS[0], GameSettingTab::Launch);
        assert_eq!(GAME_SETTING_TABS[1], GameSettingTab::Fps);
        assert_eq!(GAME_SETTING_TABS[2], GameSettingTab::Compat);
        assert_eq!(GAME_SETTING_TABS[3], GameSettingTab::Manage);
        assert_eq!(GAME_SETTING_TABS[4], GameSettingTab::Uninstall);

        for tab in [
            GameSettingTab::Launch,
            GameSettingTab::Fps,
            GameSettingTab::Compat,
            GameSettingTab::Manage,
            GameSettingTab::Uninstall,
        ] {
            assert!(GAME_SETTING_TABS.contains(&tab));
            assert!(!game_setting_tab_label(tab).is_empty());
        }

        assert_eq!(next_tab_index(0, true), 4);
        assert_eq!(next_tab_index(4, false), 0);
    }

    #[test]
    fn per_pack_controller_helpers_and_pending_removal_reset() {
        let mut ctrl = GameSettingsController::default();
        assert!(!ctrl.can_verify_with_optional_packs());
        assert_eq!(ctrl.pending_pack_removal, None);

        ctrl.sync_installed_optional_packages(["hd".into(), "ja-jp".into()]);
        assert!(ctrl.can_verify_with_optional_packs());
        assert!(ctrl.installed_optional_packages.contains("hd"));
        assert!(ctrl.installed_optional_packages.contains("ja-jp"));

        ctrl.sync_installed_optional_packages(std::iter::empty());
        assert!(!ctrl.can_verify_with_optional_packs());

        ctrl.pending_pack_removal = Some(("hd".into(), "HD Textures".into()));
        ctrl.begin_sync_for_install("wuwa-1", GameSettingTab::Manage, ["sd".into()], false);
        assert_eq!(ctrl.pending_pack_removal, None);
        assert!(ctrl.can_verify_with_optional_packs());
        assert!(ctrl.installed_optional_packages.contains("sd"));
        assert!(!ctrl.installed_optional_packages.contains("hd"));
    }

    #[test]
    fn resolve_active_wuwa_quality_handles_active_and_fallback_tiers() {
        assert_eq!(normalize_wuwa_quality(" HD "), Some("hd"));
        assert_eq!(normalize_wuwa_quality("unknown"), None);

        let empty = HashSet::new();
        assert_eq!(resolve_active_wuwa_quality("hd", &empty), Some("hd"));
        assert_eq!(resolve_active_wuwa_quality("", &empty), None);

        let both = HashSet::from(["hd".to_string(), "uhd".to_string()]);
        assert_eq!(resolve_active_wuwa_quality("hd", &both), Some("hd"));

        let only_sd_hd = HashSet::from(["sd".to_string(), "hd".to_string()]);
        assert_eq!(
            resolve_active_wuwa_quality("uhd", &only_sd_hd),
            Some("hd")
        );
        assert_eq!(
            resolve_active_wuwa_quality("", &only_sd_hd),
            Some("hd")
        );
    }

    #[test]
    fn fps_validation_patch_and_optional_packs_controller() {
        assert_eq!(validate_target_fps("", true), Ok(None));
        assert_eq!(validate_target_fps("144", true), Ok(Some(144)));
        assert_eq!(validate_target_fps("0", false), Ok(Some(0)));
        assert!(validate_target_fps("0", true).is_err());
        assert!(validate_target_fps("abc", true).is_err());

        let patch = build_install_setting_patch(
            "/games/wuwa/game.exe",
            "-dx11",
            "FOO=1",
            "/prefixes/SHARED",
            true,
            true,
            false,
            "",
            true,
            "120",
            "HD",
        )
        .expect("valid patch");
        let mut settings = default_install_settings("wuwa-1");
        apply_install_setting_patch(&mut settings, &patch);
        assert_eq!(settings.target_fps, 120);
        assert_eq!(settings.wuwa_quality, "hd");
        assert!(settings.enable_mangohud);
        assert!(settings.fps_unlock);

        let mut ctrl = GameSettingsController::default();
        let g1 =
            ctrl.begin_sync_for_install("wuwa-1", GameSettingTab::Manage, ["hd".into()], true);
        assert!(ctrl.is_loading_packs);
        assert!(!ctrl.apply_preflight_packs(g1 + 99, "wuwa-1", Ok(vec![])));
        assert!(ctrl.apply_preflight_packs(
            g1,
            "wuwa-1",
            Ok(vec![OptionalPackageInfo {
                id: "jp".into(),
                label: "JP Audio".into(),
                download_size_bytes: 10,
                required_disk_bytes: 20,
            }])
        ));
        assert!(!ctrl.is_loading_packs);
        assert_eq!(ctrl.step_tab(false), GameSettingTab::Uninstall);
        assert_eq!(ctrl.step_tab(false), GameSettingTab::Launch);
    }

    #[test]
    fn preflight_packs_error_state_and_recovery() {
        let mut ctrl = GameSettingsController::default();
        let g1 =
            ctrl.begin_sync_for_install("wuwa-1", GameSettingTab::Manage, ["hd".into()], true);
        assert!(ctrl.is_loading_packs);
        assert_eq!(ctrl.packs_error, None);

        assert!(ctrl.apply_preflight_packs(g1, "wuwa-1", Err("network timeout".into())));
        assert!(!ctrl.is_loading_packs);
        assert_eq!(ctrl.packs_error.as_deref(), Some("network timeout"));

        assert!(ctrl.apply_preflight_packs(
            g1,
            "wuwa-1",
            Ok(vec![OptionalPackageInfo {
                id: "jp".into(),
                label: "JP Audio".into(),
                download_size_bytes: 10,
                required_disk_bytes: 20,
            }])
        ));
        assert!(!ctrl.is_loading_packs);
        assert_eq!(ctrl.packs_error, None);
        assert_eq!(ctrl.available_optional_packages.len(), 1);
    }
}
