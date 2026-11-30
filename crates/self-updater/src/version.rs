use std::cmp::Ordering;

use dolphin_domain::UpdateChannel;

use crate::manifest::ReleaseManifest;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildInfo {
    pub version: &'static str,
    pub commit: &'static str,
    pub channel: &'static str,
    pub built_at: &'static str,
    pub release_date: &'static str,
}

impl BuildInfo {
    pub fn current() -> Self {
        Self {
            version: option_env!("DOLPHIN_BUILD_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")),
            commit: option_env!("DOLPHIN_BUILD_COMMIT").unwrap_or("dev"),
            channel: option_env!("DOLPHIN_BUILD_CHANNEL").unwrap_or("dev"),
            built_at: option_env!("DOLPHIN_BUILD_TIMESTAMP").unwrap_or(""),
            release_date: option_env!("DOLPHIN_BUILD_DATE").unwrap_or(""),
        }
    }

    pub fn format_cli_version(&self) -> String {
        format!(
            "Dolphin Launcher {} ({}, channel: {})",
            self.version, self.commit, self.channel
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateEvaluation {
    pub update_available: bool,
    pub is_channel_switch: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreId {
    Numeric(u64),
    Alpha(String),
}

impl Ord for PreId {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::Alpha(_)) => Ordering::Less,
            (Self::Alpha(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<PreId>,
}

impl SemVer {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim().trim_start_matches(['v', 'V']);
        let without_build = trimmed.split('+').next()?;
        let (core, pre_str) = match without_build.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (without_build, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = parts.next()?.parse::<u64>().ok()?;
        let patch = parts.next()?.parse::<u64>().ok()?;
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre_str {
            Some(p) if !p.is_empty() => p
                .split('.')
                .map(|id| match id.parse::<u64>() {
                    Ok(n) => PreId::Numeric(n),
                    Err(_) => PreId::Alpha(id.to_string()),
                })
                .collect(),
            _ => Vec::new(),
        };
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn is_newer_semver(current: &str, candidate: &str) -> bool {
    match (SemVer::parse(current), SemVer::parse(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

fn commits_differ(current: &str, manifest_commit: &str) -> bool {
    let cur = current.trim();
    let cand = manifest_commit.trim();
    !cand.is_empty() && !cand.eq_ignore_ascii_case(cur)
}

fn normalize_managed_channel(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "stable" => Some("stable"),
        "beta" | "rolling" => Some("beta"),
        _ => None,
    }
}

fn extract_yyyymmdd(explicit_date: &str, iso_timestamp: &str) -> Option<String> {
    let explicit = explicit_date.trim();
    if explicit.len() == 8 && explicit.chars().all(|c| c.is_ascii_digit()) {
        return Some(explicit.to_string());
    }
    let date_part = iso_timestamp.trim().split('T').next()?;
    let digits: String = date_part.chars().filter(|c| *c != '-').collect();
    if digits.len() == 8 && digits.chars().all(|c| c.is_ascii_digit()) {
        return Some(digits);
    }
    None
}

fn evaluate_beta_update(build: &BuildInfo, manifest: &ReleaseManifest) -> bool {
    match (SemVer::parse(build.version), SemVer::parse(&manifest.version)) {
        (Some(cur), Some(cand)) => match cand.cmp(&cur) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => {
                let cur_date = extract_yyyymmdd(build.release_date, build.built_at);
                let cand_date = extract_yyyymmdd(&manifest.release_date, &manifest.published_at);
                if let (Some(cur_d), Some(cand_d)) = (cur_date.as_deref(), cand_date.as_deref()) {
                    match cand_d.cmp(cur_d) {
                        Ordering::Greater => return true,
                        Ordering::Less => return false,
                        Ordering::Equal => {}
                    }
                }
                if !commits_differ(build.commit, &manifest.commit_sha) {
                    return false;
                }
                let published = manifest.published_at.trim();
                let built = build.built_at.trim();
                published.is_empty() || built.is_empty() || published >= built
            }
        },
        _ => commits_differ(build.commit, &manifest.commit_sha),
    }
}

pub fn evaluate_update(
    build: &BuildInfo,
    target_channel: UpdateChannel,
    manifest: &ReleaseManifest,
) -> UpdateEvaluation {
    let target_str = target_channel.as_str();
    let build_channel = normalize_managed_channel(build.channel);
    let is_channel_switch = build_channel.is_some_and(|ch| ch != target_str);

    if is_channel_switch {
        let manifest_channel = normalize_managed_channel(&manifest.channel);
        let update_available =
            commits_differ(build.commit, &manifest.commit_sha) || manifest_channel != build_channel;
        return UpdateEvaluation {
            update_available,
            is_channel_switch: true,
        };
    }

    let update_available = match target_channel {
        UpdateChannel::Stable => is_newer_semver(build.version, &manifest.version),
        UpdateChannel::Beta => evaluate_beta_update(build, manifest),
    };

    UpdateEvaluation {
        update_available,
        is_channel_switch: false,
    }
}
