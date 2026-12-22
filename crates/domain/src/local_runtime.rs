//! Local game runtime domain models, Proton/SteamRT metadata, and UI DTOs.
//!
//! Pure `std` only — zero external runtime dependencies.

use std::collections::BTreeMap;
use std::fmt;

/// Upstream GitHub releases API for `Open-Wine-Components/umu-launcher`.
pub const UMU_LAUNCHER_RELEASES_API: &str =
    "https://api.github.com/repos/Open-Wine-Components/umu-launcher/releases";

/// Upstream GitHub latest release API for `Faugus/components` (`be.tar.gz`, `eac.tar.gz`).
pub const FAUGUS_COMPONENTS_LATEST_API: &str =
    "https://api.github.com/repos/Faugus/components/releases/latest";

/// Pinned Hugging Face URL for Piper TTS `en_US-libritts_r-medium.onnx`.
pub const PIPER_VOICE_ONNX_URL: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/7d1912925c997866f80a3948d2122926c87a6058/en/en_US/libritts_r/medium/en_US-libritts_r-medium.onnx";

/// Pinned Hugging Face URL for Piper TTS `en_US-libritts_r-medium.onnx.json`.
pub const PIPER_VOICE_JSON_URL: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/7d1912925c997866f80a3948d2122926c87a6058/en/en_US/libritts_r/medium/en_US-libritts_r-medium.onnx.json";

/// Curated Proton variants managed inside Dolphin's isolated `local-runtime` directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProtonVariant {
    Ge,
    CachyOs,
    Dw,
    Wineland,
}

impl ProtonVariant {
    /// All 4 supported Proton variants in UI display order.
    pub const ALL: [Self; 4] = [Self::Ge, Self::CachyOs, Self::Dw, Self::Wineland];

    /// Stable lowercase identifier used in cache filenames and UI state.
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Ge => "ge",
            Self::CachyOs => "cachyos",
            Self::Dw => "dw",
            Self::Wineland => "wineland",
        }
    }

    /// Human-readable label shown in the Proton Manager UI.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ge => "GE-Proton",
            Self::CachyOs => "Proton-CachyOS",
            Self::Dw => "DW-Proton",
            Self::Wineland => "Proton-Wineland",
        }
    }

    /// Upstream release API endpoint (GitHub or Forgejo/Gitea).
    pub const fn api_url(self) -> &'static str {
        match self {
            Self::Ge => "https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases",
            Self::CachyOs => "https://api.github.com/repos/CachyOS/proton-cachyos/releases",
            Self::Dw => "https://dawn.wine/api/v1/repos/dawn-winery/dwproton/releases",
            Self::Wineland => "https://api.github.com/repos/nanomatters/proton-cachyos/releases",
        }
    }

    /// Optional fallback release API endpoint used when `api_url()` fails or is rate-limited.
    pub const fn fallback_api_url(self) -> Option<&'static str> {
        match self {
            Self::Dw => Some("https://api.github.com/repos/dawn-winery/dwproton-mirror/releases"),
            _ => None,
        }
    }

    /// Builds a direct GitHub mirror download URL for variants that maintain a release mirror.
    pub fn mirror_download_url(self, tag_name: &str, asset_name: &str) -> Option<String> {
        let tag = tag_name.trim();
        let asset = asset_name.trim();
        let is_safe_segment = |s: &str| {
            !s.is_empty()
                && s != "."
                && s != ".."
                && !s.contains(['/', '\\', '?', '#', ' ', '\t', '\r', '\n'])
                && !s.contains("..")
        };
        if !is_safe_segment(tag) || !is_safe_segment(asset) {
            return None;
        }
        match self {
            Self::Dw => Some(format!(
                "https://github.com/dawn-winery/dwproton-mirror/releases/download/{tag}/{asset}"
            )),
            _ => None,
        }
    }

    /// Returns ordered download URL candidates for a release asset.
    ///
    /// For `DW-Proton`, `dawn.wine` / `git.dawn.wine` attachment redirects currently hit an S3
    /// backend returning `403 InvalidAccessKeyId`, so the GitHub mirror asset URL is tried first
    /// (direct release downloads do not consume GitHub REST API rate limits) with the original
    /// URL retained as fallback.
    pub fn candidate_download_urls(
        self,
        primary_url: &str,
        tag_name: &str,
        asset_name: &str,
    ) -> Vec<String> {
        let primary = primary_url.trim();
        let Some(mirror) = self.mirror_download_url(tag_name, asset_name) else {
            return if primary.is_empty() {
                Vec::new()
            } else {
                vec![primary.to_string()]
            };
        };

        if primary.is_empty() || primary == mirror {
            return vec![mirror];
        }

        let is_dawn_wine = starts_with_ignore_ascii_case(primary, "https://dawn.wine/")
            || starts_with_ignore_ascii_case(primary, "https://git.dawn.wine/");
        if is_dawn_wine {
            vec![mirror, primary.to_string()]
        } else {
            vec![primary.to_string(), mirror]
        }
    }

    /// Expected release tag prefix when filtering upstream releases (`""` matches all).
    pub const fn tag_prefix(self) -> &'static str {
        match self {
            Self::Ge => "GE-Proton",
            Self::CachyOs => "cachyos-",
            Self::Dw => "dwproton-",
            Self::Wineland => "",
        }
    }

    /// Accepted archive filename extensions for this variant.
    pub const fn archive_exts(self) -> &'static [&'static str] {
        match self {
            Self::Ge => &[".tar.xz", ".tar.gz"],
            Self::CachyOs | Self::Dw | Self::Wineland => &[".tar.xz"],
        }
    }

    /// Folder name prefixes used to classify installed Proton builds.
    pub const fn installed_prefixes(self) -> &'static [&'static str] {
        match self {
            Self::Ge => &["GE-Proton", "ge-proton"],
            Self::CachyOs => &["Proton-CachyOS-", "proton-cachyos-"],
            Self::Dw => &["DW-Proton-", "dw-proton-"],
            Self::Wineland => &["Proton-Wineland-", "proton-wineland-"],
        }
    }

    /// Formats an upstream release tag into Dolphin's canonical display / folder name.
    pub fn tag_to_display(self, tag: &str) -> String {
        let trimmed = tag.trim();
        match self {
            Self::Ge => {
                if starts_with_ignore_ascii_case(trimmed, "GE-Proton") {
                    trimmed.to_string()
                } else {
                    format!("GE-Proton{trimmed}")
                }
            }
            Self::CachyOs => {
                let ver = strip_prefix_ignore_ascii_case(trimmed, "cachyos-").unwrap_or(trimmed);
                format!("Proton-CachyOS-{ver}")
            }
            Self::Dw => {
                let ver = strip_prefix_ignore_ascii_case(trimmed, "dwproton-").unwrap_or(trimmed);
                format!("DW-Proton-{ver}")
            }
            Self::Wineland => {
                let ver = strip_prefix_ignore_ascii_case(trimmed, "proton-wineland-")
                    .or_else(|| strip_prefix_ignore_ascii_case(trimmed, "wineland-"))
                    .or_else(|| strip_prefix_ignore_ascii_case(trimmed, "cachyos-"))
                    .unwrap_or(trimmed);
                format!("Proton-Wineland-{ver}")
            }
        }
    }

    /// Classifies an installed folder name inside `compatibilitytools.d/`.
    pub fn detect_from_folder_name(folder_name: &str) -> Option<Self> {
        let trimmed = folder_name.trim();
        Self::ALL.into_iter().find(|variant| {
            variant
                .installed_prefixes()
                .iter()
                .any(|prefix| starts_with_ignore_ascii_case(trimmed, prefix))
        })
    }

    /// Parses a variant from its lowercase slug.
    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim().to_ascii_lowercase().as_str() {
            "ge" | "ge-proton" => Some(Self::Ge),
            "cachyos" | "proton-cachyos" => Some(Self::CachyOs),
            "dw" | "dw-proton" | "dwproton" => Some(Self::Dw),
            "wineland" | "proton-wineland" => Some(Self::Wineland),
            _ => None,
        }
    }
}

impl fmt::Display for ProtonVariant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Steam Linux Runtime channel managed through `umu-run`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SteamRtVariant {
    #[default]
    SteamRt4,
    SteamRt3,
}

impl SteamRtVariant {
    /// All supported SteamRT variants in UI display order.
    pub const ALL: [Self; 2] = [Self::SteamRt4, Self::SteamRt3];

    /// Directory name under `<data_dir>/local-runtime/umu/`.
    pub const fn folder_name(self) -> &'static str {
        match self {
            Self::SteamRt4 => "steamrt4",
            Self::SteamRt3 => "steamrt3",
        }
    }

    /// Expected `*_platform_*` subdirectory prefix confirming an unpacked SteamRT payload.
    pub const fn platform_prefix(self) -> &'static str {
        match self {
            Self::SteamRt4 => "steamrt4_platform_",
            Self::SteamRt3 => "sniper_platform_",
        }
    }

    /// Runtime identifier passed via `RUNTIMEPATH` to `umu-run` (`"steamrt4"` / `"steamrt3"`).
    pub const fn runtime_id(self) -> &'static str {
        match self {
            Self::SteamRt4 => "steamrt4",
            Self::SteamRt3 => "steamrt3",
        }
    }

    /// Human-readable label shown in Settings and Game Settings.
    pub const fn label(self) -> &'static str {
        match self {
            Self::SteamRt4 => "SteamRT 4 (Recommended)",
            Self::SteamRt3 => "SteamRT 3 (Sniper)",
        }
    }

    /// Parses a SteamRT variant string case-insensitively.
    pub fn from_str_lossy(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "steamrt4" => Some(Self::SteamRt4),
            "steamrt3" | "sniper" => Some(Self::SteamRt3),
            _ => None,
        }
    }
}

impl fmt::Display for SteamRtVariant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Active setup/download/extraction operation inside `dolphin-local-runtime`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum LocalRuntimeOpState {
    #[default]
    Idle,
    Downloading {
        target: String,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        message: String,
    },
    Extracting {
        target: String,
        bytes_done: u64,
        total_bytes: u64,
    },
    SettingUpSteamRt {
        variant: SteamRtVariant,
        message: String,
    },
    Failed {
        message: String,
    },
}

/// Global defaults for launching local `.exe` games via `umu-run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalRuntimeSettings {
    pub default_proton_name: Option<String>,
    pub default_steamrt: SteamRtVariant,
    pub default_anticheat_enabled: bool,
    pub default_voices_enabled: bool,
}

impl Default for LocalRuntimeSettings {
    fn default() -> Self {
        Self {
            default_proton_name: None,
            default_steamrt: SteamRtVariant::SteamRt4,
            default_anticheat_enabled: false,
            default_voices_enabled: false,
        }
    }
}

/// Per-install runtime overrides for a local `.exe` game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalGameRuntimeSettings {
    pub proton_name: Option<String>,
    pub steamrt: Option<SteamRtVariant>,
    pub prefix_path: Option<String>,
    pub enable_wayland: bool,
    pub prefer_sdl: bool,
    pub use_wow64: bool,
    pub enable_anticheat: bool,
    pub enable_voices: bool,
}

/// Metadata for a Proton build installed strictly inside Dolphin's isolated compat dir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledProtonInfo {
    pub folder_name: String,
    pub variant: Option<ProtonVariant>,
    pub version: Option<String>,
    pub path: String,
    pub size_bytes: u64,
}

/// Cached upstream release metadata for a downloadable Proton build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteReleaseInfo {
    pub tag_name: String,
    pub display_name: String,
    pub asset_name: String,
    pub download_url: String,
    pub size_bytes: u64,
    pub published_at: String,
}

/// Cached catalog state for a single [`ProtonVariant`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReleaseCatalogState {
    pub entries: Vec<RemoteReleaseInfo>,
    pub fetched_at_unix: u64,
    pub next_refresh_in_secs: u64,
    pub is_stale: bool,
    pub error_notice: Option<String>,
}

/// Current local disk probe status and readiness calculation for local game execution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalRuntimeStatus {
    pub runtime_dir: String,
    pub has_python3: bool,
    pub umu_installed: bool,
    pub umu_version: Option<String>,
    pub umu_latest_version: Option<String>,
    pub umu_latest_size_bytes: Option<u64>,
    pub steamrt4_installed: bool,
    pub steamrt3_installed: bool,
    pub steamrt4_version: Option<String>,
    pub steamrt3_version: Option<String>,
    pub steamrt4_download_size_bytes: Option<u64>,
    pub steamrt3_download_size_bytes: Option<u64>,
    pub installed_protons: Vec<InstalledProtonInfo>,
    pub anticheat_installed: bool,
    pub anticheat_version: Option<String>,
    pub voices_installed: bool,
    pub is_ready: bool,
    pub missing_requirements: Vec<String>,
    pub total_size_bytes: u64,
}

impl LocalRuntimeStatus {
    /// Returns `true` when `umu-run` is installed and a newer/different latest version is known,
    /// comparing trimmed versions with an optional leading `'v'`/`'V'` stripped.
    pub fn is_umu_outdated(&self) -> bool {
        if !self.umu_installed {
            return false;
        }
        let Some(installed) = self
            .umu_version
            .as_deref()
            .map(normalize_version_tag)
            .filter(|s| !s.is_empty())
        else {
            return false;
        };
        let Some(latest) = self
            .umu_latest_version
            .as_deref()
            .map(normalize_version_tag)
            .filter(|s| !s.is_empty())
        else {
            return false;
        };
        installed != latest
    }

    /// Recomputes `missing_requirements` and `is_ready` from core component flags.
    ///
    /// Optional components (`anticheat_installed`, `voices_installed`) never block readiness.
    pub fn recompute_readiness(&mut self) {
        self.missing_requirements.clear();
        if !self.has_python3 {
            self.missing_requirements.push("python3".to_string());
        }
        if !self.umu_installed {
            self.missing_requirements.push("umu-run".to_string());
        }
        if !self.steamrt4_installed && !self.steamrt3_installed {
            self.missing_requirements.push("SteamRT".to_string());
        }
        if self.installed_protons.is_empty() {
            self.missing_requirements.push("Proton".to_string());
        }
        self.is_ready = self.missing_requirements.is_empty();
    }
}

/// Complete live snapshot of the isolated local game runtime sent to the UI.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalRuntimeOverview {
    pub status: LocalRuntimeStatus,
    pub settings: LocalRuntimeSettings,
    pub op_state: LocalRuntimeOpState,
    pub releases: BTreeMap<ProtonVariant, ReleaseCatalogState>,
    pub umu_refresh_in_secs: u64,
    pub components_refresh_in_secs: u64,
}

fn normalize_version_tag(raw: &str) -> &str {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
        .trim()
}

fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len()
        && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if starts_with_ignore_ascii_case(s, prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proton_variant_tag_to_display_and_urls_match_spec() {
        assert_eq!(ProtonVariant::ALL.len(), 4);
        assert_eq!(
            ProtonVariant::Ge.api_url(),
            "https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases"
        );
        assert_eq!(
            ProtonVariant::CachyOs.api_url(),
            "https://api.github.com/repos/CachyOS/proton-cachyos/releases"
        );
        assert_eq!(
            ProtonVariant::Dw.api_url(),
            "https://dawn.wine/api/v1/repos/dawn-winery/dwproton/releases"
        );
        assert_eq!(
            ProtonVariant::Dw.fallback_api_url(),
            Some("https://api.github.com/repos/dawn-winery/dwproton-mirror/releases")
        );
        assert_eq!(ProtonVariant::Ge.fallback_api_url(), None);
        assert_eq!(
            ProtonVariant::Dw.candidate_download_urls(
                "https://dawn.wine/dawn-winery/dwproton/releases/download/dwproton-11.0-19/dwproton-11.0-19-x86_64.tar.xz",
                "dwproton-11.0-19",
                "dwproton-11.0-19-x86_64.tar.xz",
            ),
            vec![
                "https://github.com/dawn-winery/dwproton-mirror/releases/download/dwproton-11.0-19/dwproton-11.0-19-x86_64.tar.xz".to_string(),
                "https://dawn.wine/dawn-winery/dwproton/releases/download/dwproton-11.0-19/dwproton-11.0-19-x86_64.tar.xz".to_string(),
            ]
        );
        assert_eq!(
            ProtonVariant::Dw.candidate_download_urls(
                "https://github.com/dawn-winery/dwproton-mirror/releases/download/dwproton-11.0-19/dwproton-11.0-19-x86_64.tar.xz",
                "dwproton-11.0-19",
                "dwproton-11.0-19-x86_64.tar.xz",
            ),
            vec![
                "https://github.com/dawn-winery/dwproton-mirror/releases/download/dwproton-11.0-19/dwproton-11.0-19-x86_64.tar.xz".to_string(),
            ]
        );
        assert_eq!(
            ProtonVariant::Dw.mirror_download_url("../evil", "a.tar.xz"),
            None
        );
        assert_eq!(
            ProtonVariant::Wineland.api_url(),
            "https://api.github.com/repos/nanomatters/proton-cachyos/releases"
        );

        assert_eq!(
            ProtonVariant::Ge.tag_to_display("GE-Proton9-25"),
            "GE-Proton9-25"
        );
        assert_eq!(
            ProtonVariant::CachyOs.tag_to_display("cachyos-9.0-20250101"),
            "Proton-CachyOS-9.0-20250101"
        );
        assert_eq!(
            ProtonVariant::Dw.tag_to_display("dwproton-10.0-1"),
            "DW-Proton-10.0-1"
        );
        assert_eq!(
            ProtonVariant::Wineland.tag_to_display("cachyos-9.0-wl1"),
            "Proton-Wineland-9.0-wl1"
        );

        assert_eq!(
            ProtonVariant::detect_from_folder_name("GE-Proton9-25"),
            Some(ProtonVariant::Ge)
        );
        assert_eq!(
            ProtonVariant::detect_from_folder_name("Proton-CachyOS-9.0"),
            Some(ProtonVariant::CachyOs)
        );
        assert_eq!(
            ProtonVariant::detect_from_folder_name("DW-Proton-10.0-1"),
            Some(ProtonVariant::Dw)
        );
        assert_eq!(
            ProtonVariant::detect_from_folder_name("Proton-Wineland-9.0"),
            Some(ProtonVariant::Wineland)
        );
        assert_eq!(
            ProtonVariant::detect_from_folder_name("Dolphin-Proton"),
            None
        );
    }

    #[test]
    fn steamrt_variant_ids_and_prefixes_match_spec() {
        assert_eq!(SteamRtVariant::default(), SteamRtVariant::SteamRt4);
        assert_eq!(
            SteamRtVariant::ALL,
            [SteamRtVariant::SteamRt4, SteamRtVariant::SteamRt3]
        );

        assert_eq!(SteamRtVariant::SteamRt4.folder_name(), "steamrt4");
        assert_eq!(
            SteamRtVariant::SteamRt4.platform_prefix(),
            "steamrt4_platform_"
        );
        assert_eq!(SteamRtVariant::SteamRt4.runtime_id(), "steamrt4");

        assert_eq!(SteamRtVariant::SteamRt3.folder_name(), "steamrt3");
        assert_eq!(
            SteamRtVariant::SteamRt3.platform_prefix(),
            "sniper_platform_"
        );
        assert_eq!(SteamRtVariant::SteamRt3.runtime_id(), "steamrt3");

        assert_eq!(
            SteamRtVariant::from_str_lossy("sniper"),
            Some(SteamRtVariant::SteamRt3)
        );
        assert_eq!(
            SteamRtVariant::from_str_lossy("steamrt3"),
            Some(SteamRtVariant::SteamRt3)
        );
        assert_eq!(
            SteamRtVariant::from_str_lossy("steamrt4"),
            Some(SteamRtVariant::SteamRt4)
        );
        assert_eq!(SteamRtVariant::from_str_lossy("unknown"), None);
    }

    #[test]
    fn local_runtime_status_missing_requirements() {
        let mut status = LocalRuntimeStatus::default();
        status.recompute_readiness();
        assert!(!status.is_ready);
        assert_eq!(
            status.missing_requirements,
            vec!["python3", "umu-run", "SteamRT", "Proton"]
        );

        status.has_python3 = true;
        status.umu_installed = true;
        status.steamrt4_installed = true;
        status.installed_protons.push(InstalledProtonInfo {
            folder_name: "GE-Proton9-25".into(),
            variant: Some(ProtonVariant::Ge),
            version: Some("9-25".into()),
            path: "/tmp/GE-Proton9-25".into(),
            size_bytes: 123,
        });
        status.recompute_readiness();
        assert!(status.is_ready);
        assert!(status.missing_requirements.is_empty());
        // Optional components do not block readiness
        assert!(!status.anticheat_installed);
        assert!(!status.voices_installed);
    }

    #[test]
    fn is_umu_outdated_normalizes_version_prefix_and_whitespace() {
        let mut status = LocalRuntimeStatus {
            umu_installed: true,
            umu_version: Some("1.4.4".into()),
            umu_latest_version: Some("1.4.4".into()),
            ..Default::default()
        };
        assert!(!status.is_umu_outdated());

        status.umu_version = Some(" v1.4.4 ".into());
        status.umu_latest_version = Some("1.4.4".into());
        assert!(!status.is_umu_outdated());

        status.umu_version = Some("1.4.4".into());
        status.umu_latest_version = Some("V1.4.4".into());
        assert!(!status.is_umu_outdated());

        status.umu_version = Some("1.4.3".into());
        status.umu_latest_version = Some("v1.4.4".into());
        assert!(status.is_umu_outdated());

        status.umu_latest_version = None;
        assert!(!status.is_umu_outdated());

        status.umu_latest_version = Some("   ".into());
        assert!(!status.is_umu_outdated());

        status.umu_version = Some("".into());
        status.umu_latest_version = Some("1.4.4".into());
        assert!(!status.is_umu_outdated());

        status.umu_installed = false;
        status.umu_version = Some("1.4.3".into());
        status.umu_latest_version = Some("1.4.4".into());
        assert!(!status.is_umu_outdated());
    }

    #[test]
    fn umu_launcher_releases_api_points_to_official_repo() {
        assert_eq!(
            UMU_LAUNCHER_RELEASES_API,
            "https://api.github.com/repos/Open-Wine-Components/umu-launcher/releases"
        );
        assert_eq!(
            FAUGUS_COMPONENTS_LATEST_API,
            "https://api.github.com/repos/Faugus/components/releases/latest"
        );
    }
}
