//! Non-GPUI UI dropdown option builders and active preset matching helpers.

use hyperx_domain::EnvPreset;

/// Option entry for Environment Preset dropdowns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvPresetOption {
    pub id: Option<String>,
    pub label: String,
}

/// Builds ordered preset dropdown choices:
/// optional `Otomatis`, matching `game_id`, `universal-default`, then remaining & custom presets.
pub fn build_preset_dropdown_options(
    presets: &[EnvPreset],
    game_id: &str,
    include_auto: bool,
) -> Vec<EnvPresetOption> {
    let mut out = Vec::new();
    if include_auto {
        out.push(EnvPresetOption {
            id: None,
            label: "Otomatis (Deteksi Game / Universal Default)".to_string(),
        });
    }

    let mut push_preset = |p: &EnvPreset| {
        let tag = if !p.builtin { "[Custom] " } else { "" };
        out.push(EnvPresetOption {
            id: Some(p.id.clone()),
            label: format!("{tag}{}", p.name),
        });
    };

    for p in presets
        .iter()
        .filter(|p| p.game_id.as_deref() == Some(game_id))
    {
        push_preset(p);
    }
    if let Some(univ) = presets
        .iter()
        .find(|p| p.id == "universal-default" && p.game_id.as_deref() != Some(game_id))
    {
        push_preset(univ);
    }
    for p in presets
        .iter()
        .filter(|p| p.game_id.as_deref() != Some(game_id) && p.id != "universal-default")
    {
        push_preset(p);
    }
    out
}

/// Matches the active `env_vars` + `launch_args` back to a preset id, prioritizing presets
/// scoped to `game_id` before falling back to other presets with identical values.
pub fn match_preset_id_for_settings(
    presets: &[EnvPreset],
    game_id: &str,
    env_vars: &str,
    launch_args: &str,
) -> Option<String> {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let cur_env = norm(env_vars);
    let cur_args = norm(launch_args);

    presets
        .iter()
        .find(|p| {
            p.game_id.as_deref() == Some(game_id)
                && norm(&p.env_vars) == cur_env
                && norm(&p.launch_args) == cur_args
        })
        .or_else(|| {
            presets
                .iter()
                .find(|p| norm(&p.env_vars) == cur_env && norm(&p.launch_args) == cur_args)
        })
        .map(|p| p.id.clone())
}

#[cfg(test)]
mod tests {
    use super::{build_preset_dropdown_options, match_preset_id_for_settings};
    use crate::builtin_env_presets;
    use hyperx_domain::EnvPreset;

    #[test]
    fn match_preset_prefers_game_scoped_preset_when_env_and_args_tie() {
        let presets = vec![
            EnvPreset {
                id: "genshin".into(),
                name: "Genshin Impact".into(),
                game_id: Some("genshin".into()),
                description: String::new(),
                env_vars: "PROTONFIXES_DISABLE=1".into(),
                launch_args: String::new(),
                builtin: true,
            },
            EnvPreset {
                id: "zzz".into(),
                name: "Zenless Zone Zero".into(),
                game_id: Some("zzz".into()),
                description: String::new(),
                env_vars: "PROTONFIXES_DISABLE=1".into(),
                launch_args: String::new(),
                builtin: true,
            },
        ];

        assert_eq!(
            match_preset_id_for_settings(&presets, "zzz", "PROTONFIXES_DISABLE=1", ""),
            Some("zzz".into())
        );
        assert_eq!(
            match_preset_id_for_settings(&presets, "genshin", "PROTONFIXES_DISABLE=1", ""),
            Some("genshin".into())
        );
    }

    #[test]
    fn match_preset_normalizes_whitespace_and_returns_none_when_custom_unmatched() {
        let presets = builtin_env_presets();
        assert_eq!(
            match_preset_id_for_settings(
                &presets,
                "wuwa",
                "  WINEDLLOVERRIDES=\"lsteamclient=d;KRSDKExternal.exe=d\"  ",
                "-krqlv=hd   -SkipSplash",
            ),
            Some("wuwa".into())
        );
        assert_eq!(
            match_preset_id_for_settings(&presets, "wuwa", "CUSTOM_UNKNOWN=1", ""),
            None
        );
    }

    #[test]
    fn build_preset_dropdown_options_orders_auto_game_universal_and_custom() {
        let mut presets = builtin_env_presets();
        presets.push(EnvPreset {
            id: "my-custom".into(),
            name: "My Custom".into(),
            game_id: None,
            description: String::new(),
            env_vars: "FOO=1".into(),
            launch_args: String::new(),
            builtin: false,
        });

        let with_auto = build_preset_dropdown_options(&presets, "hsr", true);
        assert_eq!(with_auto[0].id, None);
        assert_eq!(with_auto[1].id.as_deref(), Some("hsr"));
        assert_eq!(with_auto[2].id.as_deref(), Some("universal-default"));
        assert!(with_auto
            .iter()
            .any(|o| o.id.as_deref() == Some("my-custom") && o.label == "[Custom] My Custom"));

        let without_auto = build_preset_dropdown_options(&presets, "hsr", false);
        assert_eq!(without_auto[0].id.as_deref(), Some("hsr"));
        assert_eq!(without_auto[1].id.as_deref(), Some("universal-default"));
    }
}
