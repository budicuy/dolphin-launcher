//! Unified catalog game compatibility rules (single source of truth for direct & XXMI launches).

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink};
use std::path::{Component, Path, PathBuf};

/// Maximum safe expansion count for a single [`PrefixSymlinkRule`] entry.
pub const MAX_PREFIX_SYMLINK_EXPANSION: u16 = 256;

/// Environment keys that `env_remove` must never strip from the launcher/runner contract.
pub const PROTECTED_UNSET_ENV: &[&str] = &[
    "PATH",
    "WINEPREFIX",
    "WINEARCH",
    "WINEDLLPATH",
    "WINEDLLOVERRIDES",
    "STEAM_COMPAT_DATA_PATH",
    "STEAM_COMPAT_SHADER_PATH",
    "DOLPHIN_SESSION_ID",
];

/// Declarative file-creation rule relative to the real game executable directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnsureFileRule {
    pub if_exists_rel: PathBuf,
    pub create_rel: PathBuf,
}

/// Whitelisted target roots for [`PrefixSymlinkRule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SymlinkTargetRoot {
    DevShm,
}

/// Declarative rule mapping files (or indexed range `0..count`) under
/// `drive_c/users/<user>/<user_dir_rel>` to a whitelisted target root.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PrefixSymlinkRule {
    pub user_dir_rel: PathBuf,
    pub name_prefix: String,
    pub count: Option<u16>,
    pub target_root: SymlinkTargetRoot,
}

/// Evaluated compatibility rule bundle for a catalog game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameRuleEvaluation {
    pub env: BTreeMap<String, String>,
    pub unset_env: Vec<String>,
    pub dll_overrides: Vec<String>,
    pub ensure_files: Vec<EnsureFileRule>,
    pub prefix_symlinks: Vec<PrefixSymlinkRule>,
}

/// Returns the single-source-of-truth compatibility rules for `game_id` (case-insensitive).
pub fn evaluate_game_rules(game_id: &str) -> GameRuleEvaluation {
    match game_id.trim().to_ascii_lowercase().as_str() {
        "wuwa" => GameRuleEvaluation {
            env: BTreeMap::from([
                ("SteamGameId".to_string(), "3513350".to_string()),
                ("SteamAppId".to_string(), "3513350".to_string()),
                ("STEAM_COMPAT_APP_ID".to_string(), "3513350".to_string()),
                ("DOLPHIN_PROTON_NO_STEAM_SHIM".to_string(), "1".to_string()),
            ]),
            unset_env: vec!["SteamOS".to_string(), "SteamDeck".to_string()],
            dll_overrides: vec!["KRSDKExternal.exe=d".to_string()],
            ensure_files: vec![
                EnsureFileRule {
                    if_exists_rel: PathBuf::from(
                        "ThirdParty/KrPcSdk_Global/KRSDKRes/KRSDKWebViewOSR/KRWebClient.exe",
                    ),
                    create_rel: PathBuf::from(
                        "ThirdParty/KrPcSdk_Global/KRSDKRes/KRSDKWebViewOSR/usebitmap.flag",
                    ),
                },
                EnsureFileRule {
                    if_exists_rel: PathBuf::from(
                        "ThirdParty/KrPcSdk_CN/KRSDKRes/KRSDKWebViewOSR/KRWebClient.exe",
                    ),
                    create_rel: PathBuf::from(
                        "ThirdParty/KrPcSdk_CN/KRSDKRes/KRSDKWebViewOSR/usebitmap.flag",
                    ),
                },
            ],
            prefix_symlinks: Vec::new(),
        },
        "hsr" | "hi3" | "petit_planet" => GameRuleEvaluation {
            env: BTreeMap::from([(
                "DOLPHIN_PROTON_FORCE_STEAM_SHIM".to_string(),
                "1".to_string(),
            )]),
            ..GameRuleEvaluation::default()
        },
        "genshin" => GameRuleEvaluation {
            env: BTreeMap::from([
                ("WINE_ENABLE_TIMEOUT_FIX".to_string(), "1".to_string()),
                ("WINE_DISABLE_VULKAN_OPWR".to_string(), "1".to_string()),
                ("DOLPHIN_PROTON_FORCE_STEAM_SHIM".to_string(), "1".to_string()),
            ]),
            ..GameRuleEvaluation::default()
        },
        "zzz" => GameRuleEvaluation {
            env: BTreeMap::from([
                ("WINE_DISABLE_VULKAN_OPWR".to_string(), "1".to_string()),
                ("DOLPHIN_PROTON_FORCE_STEAM_SHIM".to_string(), "1".to_string()),
            ]),
            ..GameRuleEvaluation::default()
        },
        "endfield" => GameRuleEvaluation {
            env: BTreeMap::from([("DOLPHIN_PROTON_NO_STEAM_SHIM".to_string(), "1".to_string())]),
            prefix_symlinks: vec![PrefixSymlinkRule {
                user_dir_rel: PathBuf::from("AppData/LocalLow"),
                name_prefix: "HG_IL2CPP_MMAP".to_string(),
                count: Some(64),
                target_root: SymlinkTargetRoot::DevShm,
            }],
            ..GameRuleEvaluation::default()
        },
        "nte" => GameRuleEvaluation {
            // Official NTEGlobalGame.exe defaults to zh-cn when the host locale
            // (e.g. id_ID) is absent from SupportLanguages in Config.ini.
            env: BTreeMap::from([
                ("LANG".to_string(), "en_US.UTF-8".to_string()),
                ("LC_ALL".to_string(), "en_US.UTF-8".to_string()),
                ("LANGUAGE".to_string(), "en_US:en".to_string()),
            ]),
            // Setting SteamAppId/SteamGameId/STEAM_COMPAT_APP_ID=0 breaks NTE's
            // launcher<->game login IPC (global login never fires on Start).
            unset_env: vec![
                "SteamAppId".to_string(),
                "SteamGameId".to_string(),
                "STEAM_COMPAT_APP_ID".to_string(),
            ],
            ..GameRuleEvaluation::default()
        },
        _ => GameRuleEvaluation::default(),
    }
}

fn normalize_dll_key(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    lower.strip_suffix(".dll").unwrap_or(&lower).to_string()
}

fn append_wine_dll_override(env_map: &mut BTreeMap<String, String>, entry: &str) {
    let trimmed_entry = entry.trim();
    if trimmed_entry.is_empty() {
        return;
    }
    let Some((dll_part, _mode)) = trimmed_entry.split_once('=') else {
        return;
    };
    let target_key = normalize_dll_key(dll_part);
    if target_key.is_empty() {
        return;
    }

    match env_map.get_mut("WINEDLLOVERRIDES") {
        Some(existing) if !existing.trim().is_empty() => {
            let already_present = existing.split(';').any(|part| {
                let p = part.trim();
                p.split_once('=')
                    .is_some_and(|(k, _)| normalize_dll_key(k) == target_key)
            });
            if !already_present {
                existing.push(';');
                existing.push_str(trimmed_entry);
            }
        }
        _ => {
            env_map.insert("WINEDLLOVERRIDES".to_string(), trimmed_entry.to_string());
        }
    }
}

/// Applies `eval` into `env_map` preserving `User > Rule` precedence and returns
/// the effective `env_remove` list (skipping keys explicitly set by the user).
///
/// Always injects `DOLPHIN_PROTON_NO_RULES=1` if absent so older `dolphin-proton`
/// builds (<= v0.2.4) do not re-apply legacy in-runner rules.
pub fn apply_game_rule_env(
    eval: &GameRuleEvaluation,
    env_map: &mut BTreeMap<String, String>,
) -> Vec<String> {
    env_map
        .entry("DOLPHIN_PROTON_NO_RULES".to_string())
        .or_insert_with(|| "1".to_string());

    let user_set_steam_shim = env_map.contains_key("DOLPHIN_PROTON_FORCE_STEAM_SHIM")
        || env_map.contains_key("DOLPHIN_PROTON_NO_STEAM_SHIM");

    for (key, value) in &eval.env {
        if user_set_steam_shim
            && (key == "DOLPHIN_PROTON_FORCE_STEAM_SHIM"
                || key == "DOLPHIN_PROTON_NO_STEAM_SHIM")
        {
            continue;
        }
        env_map
            .entry(key.clone())
            .or_insert_with(|| value.clone());
    }

    for entry in &eval.dll_overrides {
        append_wine_dll_override(env_map, entry);
    }

    let mut env_remove = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw_key in &eval.unset_env {
        let key = raw_key.trim();
        if key.is_empty()
            || PROTECTED_UNSET_ENV.contains(&key)
            || env_map.contains_key(key)
        {
            continue;
        }
        if seen.insert(key.to_string()) {
            env_remove.push(key.to_string());
        }
    }
    env_remove
}

fn is_safe_relative_path(path: &Path) -> Option<&Path> {
    if path.as_os_str().is_empty() || path.is_absolute() {
        return None;
    }
    for comp in path.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(path)
}

/// Applies `EnsureFileRule` entries relative to `exe_dir`. Fail-soft.
pub fn apply_ensure_files(exe_dir: &Path, rules: &[EnsureFileRule]) -> usize {
    let mut created_count = 0usize;
    for rule in rules {
        let Some(if_exists) = is_safe_relative_path(&rule.if_exists_rel) else {
            continue;
        };
        let Some(create_rel) = is_safe_relative_path(&rule.create_rel) else {
            continue;
        };

        if !exe_dir.join(if_exists).exists() {
            continue;
        }

        let target = exe_dir.join(create_rel);
        if target.exists() {
            continue;
        }

        if let Some(parent) = target.parent()
            && fs::create_dir_all(parent).is_err()
        {
            continue;
        }

        if OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&target)
            .is_ok()
        {
            created_count += 1;
        }
    }
    created_count
}

fn is_safe_user_dir_rel(path: &Path) -> Option<Vec<&OsStr>> {
    let bytes = path.as_os_str().as_bytes();
    if bytes.is_empty()
        || path.is_absolute()
        || bytes.contains(&b'\\')
        || bytes.contains(&0)
        || bytes.split(|&b| b == b'/').any(|seg| seg.is_empty())
    {
        return None;
    }

    let mut normals = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => normals.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if normals.is_empty() {
        return None;
    }
    Some(normals)
}

fn is_safe_single_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
        && name.chars().all(|c| c.is_ascii_graphic())
}

fn is_reserved_windows_user(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "public" | "all users" | "default" | "default user"
    )
}

fn normalize_path_for_hash(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };

    let mut cur = abs.as_path();
    let mut tail: Vec<&OsStr> = Vec::new();
    loop {
        if let Ok(canon) = fs::canonicalize(cur) {
            let mut out = canon;
            for seg in tail.into_iter().rev() {
                out.push(seg);
            }
            return out;
        }
        let Some(parent) = cur.parent() else {
            return abs;
        };
        if let Some(name) = cur.file_name() {
            tail.push(name);
        }
        if parent == cur {
            return abs;
        }
        cur = parent;
    }
}

fn fnv1a_64_hex(bytes: &[u8]) -> String {
    const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x00000100000001b3;
    let mut hash = FNV_OFFSET_BASIS;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("{hash:016x}")
}

fn ensure_owned_0700_dir(dir: &Path, euid: u32) -> bool {
    match DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
        Err(_) => return false,
    }
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != euid {
        return false;
    }
    fs::set_permissions(dir, Permissions::from_mode(0o700)).is_ok()
}

fn prepare_shm_scope_dir(dev_shm_root: &Path, wineprefix: &Path) -> Option<PathBuf> {
    if !fs::metadata(dev_shm_root)
        .map(|m| m.is_dir())
        .unwrap_or(false)
    {
        return None;
    }
    let euid = unsafe { libc::geteuid() };
    let uid_dir = dev_shm_root.join(format!("dolphin-launcher-{euid}"));
    if !ensure_owned_0700_dir(&uid_dir, euid) {
        return None;
    }
    let normalized = normalize_path_for_hash(wineprefix);
    let pfx_hash16 = fnv1a_64_hex(normalized.as_os_str().as_bytes());
    let scope_dir = uid_dir.join(pfx_hash16);
    if !ensure_owned_0700_dir(&scope_dir, euid) {
        return None;
    }
    Some(scope_dir)
}

fn ensure_safe_dir_chain(base: &Path, segments: &[&OsStr]) -> Option<PathBuf> {
    let mut cur = base.to_path_buf();
    for seg in segments {
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return None;
                }
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                if fs::create_dir(&cur).is_err() {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    Some(cur)
}

fn resolve_prefix_user_dirs(wineprefix: &Path, active_user: Option<&str>) -> Vec<String> {
    let mut users = Vec::new();

    let drive_c = wineprefix.join("drive_c");
    let users_dir = drive_c.join("users");
    let drive_c_safe = fs::symlink_metadata(&drive_c)
        .map(|m| !m.file_type().is_symlink() && m.is_dir())
        .unwrap_or(false);
    let users_dir_safe = drive_c_safe
        && fs::symlink_metadata(&users_dir)
            .map(|m| !m.file_type().is_symlink() && m.is_dir())
            .unwrap_or(false);

    if users_dir_safe && let Ok(entries) = fs::read_dir(&users_dir) {
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if !is_reserved_windows_user(&name) {
                users.push(name);
            }
        }
    }

    if let Some(raw_user) = active_user {
        let trimmed = raw_user.trim();
        if is_safe_single_name(trimmed) && !is_reserved_windows_user(trimmed) {
            users.push(trimmed.to_string());
        }
    }

    if users.is_empty() {
        users.push("steamuser".to_string());
    }

    users.sort();
    users.dedup();
    users
}

/// Applies all `PrefixSymlinkRule` entries onto `wineprefix` using `/dev/shm`. Fail-soft.
pub fn apply_prefix_symlinks(
    wineprefix: &Path,
    rules: &[PrefixSymlinkRule],
    active_user: Option<&str>,
) -> usize {
    apply_prefix_symlinks_with_root(wineprefix, rules, active_user, Path::new("/dev/shm"))
}

/// Deterministic variant with an explicit `dev_shm_root` for testing.
pub fn apply_prefix_symlinks_with_root(
    wineprefix: &Path,
    rules: &[PrefixSymlinkRule],
    active_user: Option<&str>,
    dev_shm_root: &Path,
) -> usize {
    if rules.is_empty() {
        return 0;
    }

    let mut updated_count = 0usize;
    let mut dev_shm_scope: Option<Option<PathBuf>> = None;
    let mut prefix_ready = false;
    let mut user_dirs: Option<Vec<String>> = None;

    for rule in rules {
        let Some(rel_segments) = is_safe_user_dir_rel(&rule.user_dir_rel) else {
            continue;
        };
        if !is_safe_single_name(&rule.name_prefix) {
            continue;
        }

        let filenames: Vec<String> = match rule.count {
            None => vec![rule.name_prefix.clone()],
            Some(0) => continue,
            Some(n) if n > MAX_PREFIX_SYMLINK_EXPANSION => continue,
            Some(n) => (0..n).map(|i| format!("{}{i}", rule.name_prefix)).collect(),
        };

        let target_dir = match rule.target_root {
            SymlinkTargetRoot::DevShm => {
                let cached = dev_shm_scope
                    .get_or_insert_with(|| prepare_shm_scope_dir(dev_shm_root, wineprefix));
                let Some(dir) = cached.as_deref() else {
                    continue;
                };
                dir
            }
        };

        if !prefix_ready {
            if !wineprefix.exists() && fs::create_dir_all(wineprefix).is_err() {
                return updated_count;
            }
            if !fs::metadata(wineprefix).map(|m| m.is_dir()).unwrap_or(false) {
                return updated_count;
            }
            prefix_ready = true;
        }

        let users =
            user_dirs.get_or_insert_with(|| resolve_prefix_user_dirs(wineprefix, active_user));

        for user in users.iter() {
            let mut segments = Vec::with_capacity(3 + rel_segments.len());
            segments.push(OsStr::new("drive_c"));
            segments.push(OsStr::new("users"));
            segments.push(OsStr::new(user.as_str()));
            segments.extend_from_slice(&rel_segments);

            let Some(parent_dir) = ensure_safe_dir_chain(wineprefix, &segments) else {
                continue;
            };

            for fname in &filenames {
                let link_path = parent_dir.join(fname);
                let target_path = target_dir.join(fname);

                match fs::symlink_metadata(&link_path) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() {
                            if fs::read_link(&link_path).ok().as_deref()
                                == Some(target_path.as_path())
                            {
                                continue;
                            }
                            if fs::remove_file(&link_path).is_err() {
                                continue;
                            }
                        } else if meta.is_dir() || fs::remove_file(&link_path).is_err() {
                            continue;
                        }
                    }
                    Err(err) if err.kind() == ErrorKind::NotFound => {}
                    Err(_) => continue,
                }

                if symlink(&target_path, &link_path).is_ok() {
                    updated_count += 1;
                }
            }
        }
    }

    updated_count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluate_game_rules_covers_all_seven_catalog_games_case_insensitively() {
        let wuwa = evaluate_game_rules("WuWa");
        assert_eq!(wuwa.env.get("SteamGameId").map(String::as_str), Some("3513350"));
        assert_eq!(wuwa.env.get("SteamAppId").map(String::as_str), Some("3513350"));
        assert_eq!(
            wuwa.env.get("STEAM_COMPAT_APP_ID").map(String::as_str),
            Some("3513350")
        );
        assert_eq!(
            wuwa.env.get("DOLPHIN_PROTON_NO_STEAM_SHIM").map(String::as_str),
            Some("1")
        );
        assert_eq!(wuwa.unset_env, vec!["SteamOS", "SteamDeck"]);
        assert_eq!(wuwa.dll_overrides, vec!["KRSDKExternal.exe=d"]);
        assert_eq!(wuwa.ensure_files.len(), 2);

        for shim_game in ["hsr", "HSR", "hi3", "petit_planet"] {
            let eval = evaluate_game_rules(shim_game);
            assert_eq!(
                eval.env
                    .get("DOLPHIN_PROTON_FORCE_STEAM_SHIM")
                    .map(String::as_str),
                Some("1")
            );
        }

        let genshin = evaluate_game_rules("genshin");
        assert_eq!(
            genshin.env.get("WINE_ENABLE_TIMEOUT_FIX").map(String::as_str),
            Some("1")
        );
        assert_eq!(
            genshin.env.get("WINE_DISABLE_VULKAN_OPWR").map(String::as_str),
            Some("1")
        );
        assert_eq!(
            genshin
                .env
                .get("DOLPHIN_PROTON_FORCE_STEAM_SHIM")
                .map(String::as_str),
            Some("1")
        );

        let zzz = evaluate_game_rules("zzz");
        assert_eq!(
            zzz.env.get("WINE_DISABLE_VULKAN_OPWR").map(String::as_str),
            Some("1")
        );
        assert_eq!(
            zzz.env
                .get("DOLPHIN_PROTON_FORCE_STEAM_SHIM")
                .map(String::as_str),
            Some("1")
        );

        let endfield = evaluate_game_rules("ENDFIELD");
        assert_eq!(
            endfield
                .env
                .get("DOLPHIN_PROTON_NO_STEAM_SHIM")
                .map(String::as_str),
            Some("1")
        );
        assert_eq!(endfield.prefix_symlinks.len(), 1);
        assert_eq!(endfield.prefix_symlinks[0].count, Some(64));
        assert_eq!(endfield.prefix_symlinks[0].name_prefix, "HG_IL2CPP_MMAP");

        let nte = evaluate_game_rules("NTE");
        assert_eq!(nte.env.get("LANG").map(String::as_str), Some("en_US.UTF-8"));
        assert_eq!(nte.env.get("LC_ALL").map(String::as_str), Some("en_US.UTF-8"));
        assert_eq!(nte.env.get("LANGUAGE").map(String::as_str), Some("en_US:en"));
        assert_eq!(
            nte.unset_env,
            vec!["SteamAppId", "SteamGameId", "STEAM_COMPAT_APP_ID"]
        );

        assert_eq!(evaluate_game_rules("unknown"), GameRuleEvaluation::default());
    }

    #[test]
    fn apply_game_rule_env_respects_user_over_rule_and_injects_no_rules_default() {
        // Default WuWa -> injects DOLPHIN_PROTON_NO_RULES=1 and removes SteamOS + SteamDeck
        let wuwa = evaluate_game_rules("wuwa");
        let mut env = BTreeMap::new();
        let remove = apply_game_rule_env(&wuwa, &mut env);
        assert_eq!(
            env.get("DOLPHIN_PROTON_NO_RULES").map(String::as_str),
            Some("1")
        );
        assert_eq!(env.get("SteamGameId").map(String::as_str), Some("3513350"));
        assert_eq!(
            env.get("WINEDLLOVERRIDES").map(String::as_str),
            Some("KRSDKExternal.exe=d")
        );
        assert_eq!(remove, vec!["SteamOS", "SteamDeck"]);

        // User sets SteamOS=1, DOLPHIN_PROTON_NO_RULES=0, KRSDKExternal.exe=n, and forces steam shim
        let mut user_env = BTreeMap::from([
            ("SteamOS".to_string(), "1".to_string()),
            ("DOLPHIN_PROTON_NO_RULES".to_string(), "0".to_string()),
            ("DOLPHIN_PROTON_FORCE_STEAM_SHIM".to_string(), "1".to_string()),
            ("WINEDLLOVERRIDES".to_string(), "krsdkexternal.exe=n".to_string()),
        ]);
        let user_remove = apply_game_rule_env(&wuwa, &mut user_env);
        assert_eq!(
            user_env.get("DOLPHIN_PROTON_NO_RULES").map(String::as_str),
            Some("0")
        );
        assert_eq!(
            user_env.get("DOLPHIN_PROTON_NO_STEAM_SHIM"),
            None,
            "mutual exclusivity must not add NO_STEAM_SHIM when user set FORCE_STEAM_SHIM"
        );
        assert_eq!(
            user_env.get("WINEDLLOVERRIDES").map(String::as_str),
            Some("krsdkexternal.exe=n")
        );
        assert_eq!(
            user_remove,
            vec!["SteamDeck"],
            "SteamOS explicitly set by user must NOT be stripped"
        );

        // Protected keys can never be emitted in env_remove
        let evil = GameRuleEvaluation {
            unset_env: vec![
                "WINEPREFIX".to_string(),
                "PATH".to_string(),
                "DOLPHIN_SESSION_ID".to_string(),
                "CUSTOM_UNSET".to_string(),
            ],
            ..GameRuleEvaluation::default()
        };
        let mut empty = BTreeMap::new();
        assert_eq!(apply_game_rule_env(&evil, &mut empty), vec!["CUSTOM_UNSET"]);
    }

    #[test]
    fn apply_ensure_files_creates_wuwa_global_and_cn_flags_and_rejects_traversal() {
        let tmp = tempfile::tempdir().unwrap();
        let exe_dir = tmp.path().join("game");
        let global_sdk = exe_dir.join("ThirdParty/KrPcSdk_Global/KRSDKRes/KRSDKWebViewOSR");
        let cn_sdk = exe_dir.join("ThirdParty/KrPcSdk_CN/KRSDKRes/KRSDKWebViewOSR");
        fs::create_dir_all(&global_sdk).unwrap();
        fs::create_dir_all(&cn_sdk).unwrap();
        fs::write(global_sdk.join("KRWebClient.exe"), b"bin").unwrap();
        fs::write(cn_sdk.join("KRWebClient.exe"), b"bin").unwrap();

        let mut rules = evaluate_game_rules("wuwa").ensure_files;
        rules.push(EnsureFileRule {
            if_exists_rel: PathBuf::from(
                "ThirdParty/KrPcSdk_Global/KRSDKRes/KRSDKWebViewOSR/KRWebClient.exe",
            ),
            create_rel: PathBuf::from("../escape.flag"),
        });

        let created = apply_ensure_files(&exe_dir, &rules);
        assert_eq!(created, 2);
        assert!(global_sdk.join("usebitmap.flag").is_file());
        assert!(cn_sdk.join("usebitmap.flag").is_file());
        assert!(!tmp.path().join("escape.flag").exists());
    }

    #[test]
    fn apply_prefix_symlinks_endfield_isolates_under_dolphin_launcher_and_blocks_escape() {
        let tmp = tempfile::tempdir().unwrap();
        let shm_root = tmp.path().join("dev_shm");
        fs::create_dir_all(&shm_root).unwrap();

        let pfx = tmp.path().join("endfield_pfx");
        fs::create_dir_all(pfx.join("drive_c/users/steamuser")).unwrap();

        let rules = evaluate_game_rules("endfield").prefix_symlinks;
        let created = apply_prefix_symlinks_with_root(&pfx, &rules, Some("player"), &shm_root);
        assert_eq!(created, 128);

        let link0 = pfx.join("drive_c/users/steamuser/AppData/LocalLow/HG_IL2CPP_MMAP0");
        let target0 = fs::read_link(&link0).unwrap();
        let scope_dir = target0.parent().unwrap();
        let uid_dir = scope_dir.parent().unwrap();
        assert!(
            uid_dir
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("dolphin-launcher-")
        );
        assert_eq!(
            fs::symlink_metadata(uid_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::symlink_metadata(scope_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );

        // Idempotent second call
        assert_eq!(
            apply_prefix_symlinks_with_root(&pfx, &rules, Some("player"), &shm_root),
            0
        );

        // Symlink escape rejected on both existing user dirs
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        let escape_pfx = tmp.path().join("escape_pfx");
        fs::create_dir_all(escape_pfx.join("drive_c/users/player")).unwrap();
        symlink(&outside, escape_pfx.join("drive_c/users/player/Documents")).unwrap();
        let escape_rule = PrefixSymlinkRule {
            user_dir_rel: PathBuf::from("Documents"),
            name_prefix: "ESCAPED".to_string(),
            count: None,
            target_root: SymlinkTargetRoot::DevShm,
        };
        assert_eq!(
            apply_prefix_symlinks_with_root(&escape_pfx, &[escape_rule], Some("player"), &shm_root),
            0
        );
        assert!(!outside.join("ESCAPED").exists());
    }
}
