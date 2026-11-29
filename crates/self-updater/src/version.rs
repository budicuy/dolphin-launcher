use std::cmp::Ordering;

use dolphin_domain::UpdateChannel;

use crate::manifest::ReleaseManifest;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildInfo {
    pub version: &'static str,
    pub commit: &'static str,
    pub channel: &'static str,
    pub built_at: &'static str,
}

impl BuildInfo {
    pub fn current() -> Self {
        Self {
            version: option_env!("DOLPHIN_BUILD_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")),
            commit: option_env!("DOLPHIN_BUILD_COMMIT").unwrap_or("dev"),
            channel: option_env!("DOLPHIN_BUILD_CHANNEL").unwrap_or("dev"),
            built_at: option_env!("DOLPHIN_BUILD_TIMESTAMP").unwrap_or(""),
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
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<PreId>,
}

impl SemVer {
    fn parse(raw: &str) -> Option<Self> {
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

pub fn evaluate_update(
    build: &BuildInfo,
    target_channel: UpdateChannel,
    manifest: &ReleaseManifest,
) -> UpdateEvaluation {
    let build_channel = build.channel.trim().to_ascii_lowercase();
    let target_str = target_channel.as_str();

    let is_managed_channel = build_channel == "stable" || build_channel == "rolling";
    let is_channel_switch = is_managed_channel && build_channel != target_str;

    if is_channel_switch {
        let manifest_channel = manifest.channel.trim().to_ascii_lowercase();
        let update_available =
            commits_differ(build.commit, &manifest.commit_sha) || manifest_channel != build_channel;
        return UpdateEvaluation {
            update_available,
            is_channel_switch: true,
        };
    }

    let update_available = match target_channel {
        UpdateChannel::Stable => is_newer_semver(build.version, &manifest.version),
        UpdateChannel::Rolling => commits_differ(build.commit, &manifest.commit_sha),
    };

    UpdateEvaluation {
        update_available,
        is_channel_switch: false,
    }
}
