//! Pure headless Game Settings controller, 5-tab metadata, args validation,
//! optional packs tracking, shader cache state, and uninstall confirmation gating (zero GPUI).

use std::collections::HashSet;

use dolphin_domain::{
    DEFAULT_SHADER_CACHE_SIZE_GB, GameSettingTab, GraphicsApi, InstallSettingPatch,
    InstallSettings, OptionalPackageInfo, SHADER_CACHE_SIZE_OPTIONS_GB, ShaderCacheInfo,
    UninstallOptions, WuwaQualityTier, normalize_shader_cache_size_gb,
};

/// Complete canonical list of visible Linux GameSettings tabs for catalog games.
pub const GAME_SETTING_TABS: [GameSettingTab; 7] = [
    GameSettingTab::Overview,
    GameSettingTab::Launch,
    GameSettingTab::Compat,
    GameSettingTab::Shader,
    GameSettingTab::Manage,
    GameSettingTab::Appearance,
    GameSettingTab::Uninstall,
];

/// Complete canonical list of visible Linux GameSettings tabs for local `.exe` games.
pub const GAME_SETTING_TABS_LOCAL: [GameSettingTab; 7] = [
    GameSettingTab::LocalRuntime,
    GameSettingTab::Launch,
    GameSettingTab::Compat,
    GameSettingTab::Shader,
    GameSettingTab::Manage,
    GameSettingTab::Appearance,
    GameSettingTab::Uninstall,
];

/// Returns the ordered GameSettings tabs for a catalog or local game.
///
/// Catalog games never include [`GameSettingTab::LocalRuntime`].
pub fn game_setting_tabs_for(is_local_game: bool) -> &'static [GameSettingTab] {
    if is_local_game {
        &GAME_SETTING_TABS_LOCAL
    } else {
        &GAME_SETTING_TABS
    }
}

/// Returns the display label for a [`GameSettingTab`].
pub fn game_setting_tab_label(tab: GameSettingTab) -> &'static str {
    match tab {
        GameSettingTab::Overview => "Overview",
        GameSettingTab::Launch => "Launch",
        GameSettingTab::Compat => "Compatibility",
        GameSettingTab::LocalRuntime => "Local Runtime",
        GameSettingTab::Shader => "Shader",
        GameSettingTab::Manage => "Manage",
        GameSettingTab::Appearance => "Appearance",
        GameSettingTab::Uninstall => "Uninstall",
    }
}

/// Computes the next tab index under Left / Right arrow wrapping.
pub fn next_tab_index(current_idx: usize, reverse: bool) -> usize {
    next_tab_index_for(current_idx, reverse, GAME_SETTING_TABS.len())
}

/// Computes the next tab index under Left / Right arrow wrapping for an arbitrary tab count.
pub fn next_tab_index_for(current_idx: usize, reverse: bool, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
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

/// Resolves the active WuWa quality tier from `wuwa_quality` and `installed_packages`.
/// If `wuwa_quality` is `Some(q)` and either `installed_packages` is empty or contains it, returns it.
/// Otherwise falls back to the highest installed tier (`Uhd` > `Hd` > `Sd`), or `None`.
pub fn resolve_active_wuwa_quality(
    wuwa_quality: Option<WuwaQualityTier>,
    installed_packages: &HashSet<String>,
) -> Option<WuwaQualityTier> {
    if let Some(q) = wuwa_quality
        && (installed_packages.is_empty()
            || installed_packages
                .iter()
                .any(|p| p.eq_ignore_ascii_case(q.as_str())))
    {
        return Some(q);
    }
    [
        WuwaQualityTier::Uhd,
        WuwaQualityTier::Hd,
        WuwaQualityTier::Sd,
    ]
    .into_iter()
    .find(|&tier| {
        installed_packages
            .iter()
            .any(|p| p.eq_ignore_ascii_case(tier.as_str()))
    })
}

/// Formats shader cache size in bytes as a dynamic MB string (e.g. `"387.4 MB"`).
pub fn format_shader_cache_size_mb(size_bytes: u64) -> String {
    format!("{:.1} MB", size_bytes as f64 / 1_048_576.0)
}

/// Returns the display label for a shader cache size option in GB.
pub fn shader_cache_size_option_label(size_gb: u8) -> &'static str {
    match normalize_shader_cache_size_gb(size_gb) {
        1 => "1 GB",
        2 => "2 GB (Default)",
        4 => "4 GB",
        8 => "8 GB",
        10 => "10 GB",
        100 => "100 GB",
        _ => "2 GB (Default)",
    }
}

/// Returns the index of `size_gb` in [`SHADER_CACHE_SIZE_OPTIONS_GB`], falling back to the default `2 GB` index.
pub fn shader_cache_size_index(size_gb: u8) -> usize {
    let normalized = normalize_shader_cache_size_gb(size_gb);
    SHADER_CACHE_SIZE_OPTIONS_GB
        .iter()
        .position(|&opt| opt == normalized)
        .unwrap_or(1)
}

/// Returns default fallback [`InstallSettings`] when none are stored for `install_id`.
pub fn default_install_settings(install_id: &str) -> InstallSettings {
    InstallSettings {
        install_id: install_id.to_string(),
        executable_path: String::new(),
        launch_args: String::new(),
        env_vars: String::new(),
        enable_mangohud: false,
        enable_dolphin_hud: false,
        enable_gamemode: false,
        enable_gamescope: false,
        gamescope_args: String::new(),
        enable_wayland: false,
        skip_official_launcher: false,
        wuwa_quality: None,
        graphics_api: GraphicsApi::Auto,
        shader_cache_size_gb: DEFAULT_SHADER_CACHE_SIZE_GB,
        local_runtime: Default::default(),
    }
}

/// Produces an [`InstallSettingPatch`] from form inputs ready to persist.
#[allow(clippy::too_many_arguments)]
pub fn build_install_setting_patch(
    executable_path: &str,
    launch_args: &str,
    env_vars: &str,
    enable_mangohud: bool,
    enable_gamemode: bool,
    enable_gamescope: bool,
    gamescope_args: &str,
    wuwa_quality: Option<WuwaQualityTier>,
    shader_cache_size_gb: u8,
) -> InstallSettingPatch {
    InstallSettingPatch {
        executable_path: Some(executable_path.to_string()),
        launch_args: Some(launch_args.to_string()),
        env_vars: Some(env_vars.to_string()),
        enable_mangohud: Some(enable_mangohud),
        enable_dolphin_hud: None,
        enable_gamemode: Some(enable_gamemode),
        enable_gamescope: Some(enable_gamescope),
        gamescope_args: Some(gamescope_args.to_string()),
        enable_wayland: None,
        skip_official_launcher: None,
        wuwa_quality: Some(wuwa_quality),
        graphics_api: None,
        shader_cache_size_gb: Some(normalize_shader_cache_size_gb(shader_cache_size_gb)),
        display_name: None,
        custom_icon: None,
        custom_background: None,
        local_runtime: None,
    }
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
    if let Some(mh) = patch.enable_mangohud {
        settings.enable_mangohud = mh;
    }
    if let Some(dh) = patch.enable_dolphin_hud {
        settings.enable_dolphin_hud = dh;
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
    if let Some(ew) = patch.enable_wayland {
        settings.enable_wayland = ew;
    }
    if let Some(sl) = patch.skip_official_launcher {
        settings.skip_official_launcher = sl;
    }
    if let Some(wq) = patch.wuwa_quality {
        settings.wuwa_quality = wq;
    }
    if let Some(api) = patch.graphics_api {
        settings.graphics_api = api;
    }
    if let Some(sc) = patch.shader_cache_size_gb {
        settings.shader_cache_size_gb = normalize_shader_cache_size_gb(sc);
    }
    if let Some(ref lr) = patch.local_runtime {
        settings.local_runtime = lr.clone();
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

/// Headless state controller for Game Settings modal tabs, uninstall flag, optional packs, and shader cache.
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
    pub active_wuwa_quality: Option<WuwaQualityTier>,
    pub pending_quality_download: Option<WuwaQualityTier>,
    pub pending_pack_removal: Option<(String, String)>,
    pub active_shader_cache_size_gb: u8,
    pub shader_cache_info: Option<ShaderCacheInfo>,
    pub is_loading_shader_info: bool,
    pub is_clearing_shader_cache: bool,
    pub shader_info_error: Option<String>,
    pub shader_info_generation: u64,
    pub pending_shader_clear: bool,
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
            active_wuwa_quality: None,
            pending_quality_download: None,
            pending_pack_removal: None,
            active_shader_cache_size_gb: DEFAULT_SHADER_CACHE_SIZE_GB,
            shader_cache_info: None,
            is_loading_shader_info: false,
            is_clearing_shader_cache: false,
            shader_info_error: None,
            shader_info_generation: 0,
            pending_shader_clear: false,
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
        self.active_shader_cache_size_gb = DEFAULT_SHADER_CACHE_SIZE_GB;
        self.shader_cache_info = None;
        self.is_loading_shader_info = false;
        self.is_clearing_shader_cache = false;
        self.shader_info_error = None;
        self.shader_info_generation = self.shader_info_generation.wrapping_add(1);
        self.pending_shader_clear = false;
        self.packs_generation
    }

    /// Starts a new shader cache info load and returns its generation token.
    pub fn begin_shader_info_load(&mut self) -> u64 {
        self.shader_info_generation = self.shader_info_generation.wrapping_add(1);
        self.is_loading_shader_info = true;
        self.shader_info_error = None;
        self.shader_info_generation
    }

    /// Applies resolved shader cache info if `generation` and `target_install_id` still match.
    pub fn apply_shader_info(
        &mut self,
        generation: u64,
        target_install_id: &str,
        result: Result<ShaderCacheInfo, String>,
    ) -> bool {
        if self.shader_info_generation != generation || self.install_id != target_install_id {
            return false;
        }
        self.is_loading_shader_info = false;
        match result {
            Ok(info) => {
                self.shader_info_error = None;
                self.shader_cache_info = Some(info);
            }
            Err(err) => {
                self.shader_info_error = Some(err);
            }
        }
        true
    }

    /// Marks a pending shader cache clear confirmation.
    pub fn request_clear_shader_cache(&mut self) {
        self.pending_shader_clear = true;
    }

    /// Cancels a pending shader cache clear confirmation.
    pub fn cancel_clear_shader_cache(&mut self) {
        self.pending_shader_clear = false;
    }

    /// Consumes and returns the pending shader cache clear confirmation flag.
    pub fn take_clear_shader_cache_confirmation(&mut self) -> bool {
        let confirmed = self.pending_shader_clear;
        self.pending_shader_clear = false;
        confirmed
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

    /// Steps active tab forward or backward with wrap-around across catalog tabs.
    pub fn step_tab(&mut self, reverse: bool) -> GameSettingTab {
        self.step_tab_for(reverse, false)
    }

    /// Steps active tab forward or backward with wrap-around for catalog or local games.
    pub fn step_tab_for(&mut self, reverse: bool, is_local_game: bool) -> GameSettingTab {
        let tabs = game_setting_tabs_for(is_local_game);
        let current_idx = tabs.iter().position(|&t| t == self.active_tab).unwrap_or(0);
        let next_idx = next_tab_index_for(current_idx, reverse, tabs.len());
        self.active_tab = tabs[next_idx];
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
        assert_eq!(GAME_SETTING_TABS.len(), 7);
        assert_eq!(GAME_SETTING_TABS[0], GameSettingTab::Overview);
        assert_eq!(GAME_SETTING_TABS[1], GameSettingTab::Launch);
        assert_eq!(GAME_SETTING_TABS[2], GameSettingTab::Compat);
        assert_eq!(GAME_SETTING_TABS[3], GameSettingTab::Shader);
        assert_eq!(GAME_SETTING_TABS[4], GameSettingTab::Manage);
        assert_eq!(GAME_SETTING_TABS[5], GameSettingTab::Appearance);
        assert_eq!(GAME_SETTING_TABS[6], GameSettingTab::Uninstall);
        assert_eq!(game_setting_tab_label(GameSettingTab::Overview), "Overview");
        assert!(GAME_SETTING_TABS.contains(&GameSettingTab::Compat));
        assert_eq!(game_setting_tab_label(GameSettingTab::Shader), "Shader");
        assert_eq!(
            game_setting_tab_label(GameSettingTab::Appearance),
            "Appearance"
        );

        for tab in [
            GameSettingTab::Overview,
            GameSettingTab::Launch,
            GameSettingTab::Compat,
            GameSettingTab::Shader,
            GameSettingTab::Manage,
            GameSettingTab::Appearance,
            GameSettingTab::Uninstall,
        ] {
            assert!(GAME_SETTING_TABS.contains(&tab));
            assert!(!game_setting_tab_label(tab).is_empty());
        }

        assert_eq!(next_tab_index(0, true), 6);
        assert_eq!(next_tab_index(6, false), 0);
    }

    #[test]
    fn game_setting_tabs_for_filters_local_runtime_tab() {
        let catalog_tabs = game_setting_tabs_for(false);
        assert_eq!(catalog_tabs.len(), 7);
        assert!(!catalog_tabs.contains(&GameSettingTab::LocalRuntime));

        let local_tabs = game_setting_tabs_for(true);
        assert_eq!(local_tabs.len(), 7);
        assert!(!local_tabs.contains(&GameSettingTab::Overview));
        assert!(local_tabs.contains(&GameSettingTab::LocalRuntime));
        assert_eq!(local_tabs[0], GameSettingTab::LocalRuntime);
        assert_eq!(local_tabs[1], GameSettingTab::Launch);
        assert_eq!(local_tabs[2], GameSettingTab::Compat);
        assert_eq!(
            game_setting_tab_label(GameSettingTab::LocalRuntime),
            "Local Runtime"
        );

        let mut ctrl = GameSettingsController {
            active_tab: GameSettingTab::Compat,
            ..Default::default()
        };
        assert_eq!(ctrl.step_tab_for(false, false), GameSettingTab::Shader);

        ctrl.active_tab = GameSettingTab::LocalRuntime;
        assert_eq!(ctrl.step_tab_for(false, true), GameSettingTab::Launch);
        assert_eq!(ctrl.step_tab_for(false, true), GameSettingTab::Compat);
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
        let empty = HashSet::new();
        assert_eq!(
            resolve_active_wuwa_quality(Some(WuwaQualityTier::Hd), &empty),
            Some(WuwaQualityTier::Hd)
        );
        assert_eq!(resolve_active_wuwa_quality(None, &empty), None);

        let both = HashSet::from(["hd".to_string(), "uhd".to_string()]);
        assert_eq!(
            resolve_active_wuwa_quality(Some(WuwaQualityTier::Hd), &both),
            Some(WuwaQualityTier::Hd)
        );

        let only_sd_hd = HashSet::from(["sd".to_string(), "hd".to_string()]);
        assert_eq!(
            resolve_active_wuwa_quality(Some(WuwaQualityTier::Uhd), &only_sd_hd),
            Some(WuwaQualityTier::Hd)
        );
        assert_eq!(
            resolve_active_wuwa_quality(None, &only_sd_hd),
            Some(WuwaQualityTier::Hd)
        );
    }

    #[test]
    fn patch_and_optional_packs_controller() {
        let patch = build_install_setting_patch(
            "/games/wuwa/game.exe",
            "-dx11",
            "FOO=1",
            true,
            true,
            false,
            "",
            Some(WuwaQualityTier::Hd),
            2,
        );
        let mut settings = default_install_settings("wuwa-1");
        apply_install_setting_patch(&mut settings, &patch);
        assert_eq!(settings.wuwa_quality, Some(WuwaQualityTier::Hd));
        assert!(settings.enable_mangohud);
        assert!(settings.enable_gamemode);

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
        assert_eq!(ctrl.step_tab(false), GameSettingTab::Appearance);
        assert_eq!(ctrl.step_tab(false), GameSettingTab::Uninstall);
        assert_eq!(ctrl.step_tab(false), GameSettingTab::Overview);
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

    #[test]
    fn format_shader_cache_size_mb_formats_dynamically() {
        assert_eq!(format_shader_cache_size_mb(0), "0.0 MB");
        assert_eq!(format_shader_cache_size_mb(1_048_576), "1.0 MB");
        assert_eq!(format_shader_cache_size_mb(406_218_342), "387.4 MB");
        assert_eq!(format_shader_cache_size_mb(1_309_253_632), "1248.6 MB");
    }

    #[test]
    fn shader_cache_size_labels_and_indices() {
        assert_eq!(shader_cache_size_option_label(1), "1 GB");
        assert_eq!(shader_cache_size_option_label(2), "2 GB (Default)");
        assert_eq!(shader_cache_size_option_label(4), "4 GB");
        assert_eq!(shader_cache_size_option_label(8), "8 GB");
        assert_eq!(shader_cache_size_option_label(10), "10 GB");
        assert_eq!(shader_cache_size_option_label(100), "100 GB");
        assert_eq!(shader_cache_size_option_label(99), "2 GB (Default)");

        assert_eq!(shader_cache_size_index(1), 0);
        assert_eq!(shader_cache_size_index(2), 1);
        assert_eq!(shader_cache_size_index(100), 5);
        assert_eq!(shader_cache_size_index(0), 1);
        assert_eq!(shader_cache_size_index(99), 1);
    }

    #[test]
    fn shader_info_generation_guard_ignores_stale_results_and_handles_clear_confirm() {
        let mut ctrl = GameSettingsController::default();
        ctrl.begin_sync_for_install("wuwa", GameSettingTab::Shader, [], false);
        let gen1 = ctrl.begin_shader_info_load();
        let gen2 = ctrl.begin_shader_info_load();
        assert!(ctrl.is_loading_shader_info);

        let info = dolphin_domain::ShaderCacheInfo {
            path: "/tmp/shadercache/wuwa".into(),
            size_bytes: 406_218_342,
            exists: true,
        };
        assert!(!ctrl.apply_shader_info(gen1, "wuwa", Ok(info.clone())));
        assert!(ctrl.is_loading_shader_info);
        assert_eq!(ctrl.shader_cache_info, None);

        assert!(ctrl.apply_shader_info(gen2, "wuwa", Ok(info.clone())));
        assert!(!ctrl.is_loading_shader_info);
        assert_eq!(ctrl.shader_cache_info, Some(info));
        assert_eq!(ctrl.shader_info_error, None);

        ctrl.request_clear_shader_cache();
        assert!(ctrl.pending_shader_clear);
        ctrl.cancel_clear_shader_cache();
        assert!(!ctrl.pending_shader_clear);

        ctrl.request_clear_shader_cache();
        assert!(ctrl.take_clear_shader_cache_confirmation());
        assert!(!ctrl.pending_shader_clear);
        assert!(!ctrl.take_clear_shader_cache_confirmation());
    }

    #[test]
    fn build_and_apply_patch_preserves_shader_cache_size_gb() {
        let patch_100 = build_install_setting_patch(
            "/games/wuwa/game.exe",
            "",
            "",
            false,
            false,
            false,
            "",
            None,
            100,
        );
        let mut settings = default_install_settings("wuwa-1");
        assert_eq!(settings.shader_cache_size_gb, 2);
        apply_install_setting_patch(&mut settings, &patch_100);
        assert_eq!(settings.shader_cache_size_gb, 100);

        let patch_invalid = build_install_setting_patch(
            "/games/wuwa/game.exe",
            "",
            "",
            false,
            false,
            false,
            "",
            None,
            99,
        );
        apply_install_setting_patch(&mut settings, &patch_invalid);
        assert_eq!(settings.shader_cache_size_gb, 2);
    }

    #[test]
    fn apply_patch_updates_enable_wayland() {
        let mut settings = default_install_settings("pp-1");
        assert!(!settings.enable_wayland);
        let patch_on = InstallSettingPatch {
            enable_wayland: Some(true),
            ..Default::default()
        };
        apply_install_setting_patch(&mut settings, &patch_on);
        assert!(settings.enable_wayland);

        let patch_off = InstallSettingPatch {
            enable_wayland: Some(false),
            ..Default::default()
        };
        apply_install_setting_patch(&mut settings, &patch_off);
        assert!(!settings.enable_wayland);
    }

    #[test]
    fn apply_patch_updates_local_runtime() {
        let mut settings = default_install_settings("local-1");
        let patch = InstallSettingPatch {
            local_runtime: Some(dolphin_domain::LocalGameRuntimeSettings {
                proton_name: Some("GE-Proton9-25".into()),
                enable_anticheat: true,
                enable_voices: true,
                prefer_sdl: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        apply_install_setting_patch(&mut settings, &patch);
        assert_eq!(
            settings.local_runtime.proton_name.as_deref(),
            Some("GE-Proton9-25")
        );
        assert!(settings.local_runtime.enable_anticheat);
        assert!(settings.local_runtime.enable_voices);
        assert!(settings.local_runtime.prefer_sdl);
    }
}
