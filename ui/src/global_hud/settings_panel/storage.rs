//! Storage settings category rendering.

use super::*;

impl SettingsPanel {
    pub(super) fn render_storage_category(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let settings = &self.session.read(cx).global_settings;
        let not_configured = cx.tr("common.not_configured");
        let install_dir = if settings.default_install_dir.trim().is_empty() {
            not_configured.to_string()
        } else {
            settings.default_install_dir.clone()
        };
        let prefix_dir = if settings.default_prefix_dir.trim().is_empty() {
            not_configured.to_string()
        } else {
            settings.default_prefix_dir.clone()
        };

        vec![
            self.render_path_row(
                "gp_set_row_install_dir",
                SettingsRow::DefaultInstallDir,
                cx.tr("settings.storage_default_install_dir"),
                install_dir,
                true,
                cx,
            ),
            self.render_path_row(
                "gp_set_row_prefix_dir",
                SettingsRow::DefaultPrefixDir,
                cx.tr("settings.storage_default_prefix_dir"),
                prefix_dir,
                false,
                cx,
            ),
        ]
    }

}
