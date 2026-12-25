//! Unified catalog game compatibility rules (single source of truth for direct & XXMI launches).
//!
//! Intended flow & precedence contract:
//! - Rules are fetched from the `budicuy/dolphin-proton` `rules-dist/bundle.json` feed
//!   (falling back to `embedded_rules.json` offline) and supply compatibility defaults only.
//! - User overrides always take precedence over remote/embedded rules (`User > Rule`).
//! - Rules intentionally set or unset `STEAM_COMPAT_APP_ID`, `SteamAppId`, and `SteamGameId`
//!   (for example, `wuwa` sets them while `nte` unsets them), so never block `STEAM_COMPAT_*`
//!   as a wildcard.
//! - Do not misread this design as forbidding rule overrides altogether; when hardening `env`
//!   validation, restrict only malformed keys and launcher path/OS contract vars (`PATH`,
//!   `LD_PRELOAD`, `LD_LIBRARY_PATH`, `WINEPREFIX`, `WINEARCH`, `WINEDLLPATH`,
//!   `STEAM_COMPAT_DATA_PATH`, `STEAM_COMPAT_INSTALL_PATH`, `STEAM_COMPAT_TOOL_PATHS`,
//!   `STEAM_COMPAT_SHADER_PATH`, `DOLPHIN_SESSION_ID`).

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, symlink};
use std::path::{Component, Path, PathBuf};

use dolphin_domain::GraphicsApi;
use serde::Deserialize;

const EMBEDDED_RULES_JSON: &str = include_str!("../assets/embedded_rules.json");

/// Maximum safe expansion count for a single [`PrefixSymlinkRule`] entry.
pub const MAX_PREFIX_SYMLINK_EXPANSION: u16 = 256;

/// Supported schema version for remote/embedded `bundle.json`.
pub const RULES_BUNDLE_SCHEMA_VERSION: u32 = 1;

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

/// Runner family identifier used to gate `runner_overrides.<key>` deltas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerKind {
    DolphinProton,
    GeProton,
    ProtonCachyos,
    DwProton,
    Wine,
    Other,
}

impl RunnerKind {
    /// Returns the canonical key used in `runner_overrides`.
    pub fn as_key(self) -> &'static str {
        match self {
            RunnerKind::DolphinProton => "dolphin_proton",
            RunnerKind::GeProton => "ge_proton",
            RunnerKind::ProtonCachyos => "proton_cachyos",
            RunnerKind::DwProton => "dw_proton",
            RunnerKind::Wine => "wine",
            RunnerKind::Other => "other",
        }
    }
}

/// Evaluated compatibility rule bundle for a catalog game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameRuleEvaluation {
    pub default_graphics_api: Option<GraphicsApi>,
    pub default_wayland: Option<bool>,
    pub launch_args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub unset_env: Vec<String>,
    pub dll_overrides: Vec<String>,
    pub ensure_files: Vec<EnsureFileRule>,
    pub prefix_symlinks: Vec<PrefixSymlinkRule>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct RuleDelta {
    default_graphics_api: Option<GraphicsApi>,
    default_wayland: Option<bool>,
    launch_args: Vec<String>,
    env: BTreeMap<String, String>,
    unset_env: Vec<String>,
    dll_overrides: Vec<String>,
    ensure_files: Vec<EnsureFileRule>,
    prefix_symlinks: Vec<PrefixSymlinkRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct GameRuleEntry {
    base: RuleDelta,
    runner_overrides: BTreeMap<String, RuleDelta>,
}

/// Validated, immutable catalog of per-game compatibility rules loaded from
/// either the embedded snapshot or a remote `rules-dist/bundle.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameRulesCatalog {
    source_commit: Option<String>,
    games: BTreeMap<String, GameRuleEntry>,
}

#[derive(Debug, Deserialize)]
struct RawRulesBundle {
    schema_version: u32,
    #[serde(default)]
    source_commit: Option<String>,
    #[serde(default)]
    games: BTreeMap<String, RawGameRule>,
}

#[derive(Debug, Deserialize)]
struct RawGameRule {
    #[serde(default)]
    defaults: Option<RawRuleDefaults>,
    #[serde(default)]
    launch_args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    unset_env: Vec<String>,
    #[serde(default)]
    dll_overrides: Vec<String>,
    #[serde(default)]
    ensure_files: Vec<RawEnsureFileRule>,
    #[serde(default)]
    prefix_symlinks: Vec<RawPrefixSymlinkRule>,
    #[serde(default)]
    runner_overrides: BTreeMap<String, RawRuleDelta>,
}

#[derive(Debug, Deserialize)]
struct RawRuleDelta {
    #[serde(default)]
    defaults: Option<RawRuleDefaults>,
    #[serde(default)]
    launch_args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    unset_env: Vec<String>,
    #[serde(default)]
    dll_overrides: Vec<String>,
    #[serde(default)]
    ensure_files: Vec<RawEnsureFileRule>,
    #[serde(default)]
    prefix_symlinks: Vec<RawPrefixSymlinkRule>,
}

#[derive(Debug, Deserialize)]
struct RawRuleDefaults {
    #[serde(default)]
    graphics_api: Option<String>,
    #[serde(default)]
    wayland: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct RawEnsureFileRule {
    if_exists_rel: String,
    create_rel: String,
}

#[derive(Debug, Deserialize)]
struct RawPrefixSymlinkRule {
    user_dir_rel: String,
    name_prefix: String,
    #[serde(default)]
    count: Option<u16>,
    target_root: String,
}

fn parse_optional_graphics_api(raw: Option<&str>) -> Option<GraphicsApi> {
    match raw?.trim().to_ascii_lowercase().as_str() {
        "auto" => Some(GraphicsApi::Auto),
        "dx11" => Some(GraphicsApi::Dx11),
        "dx12" => Some(GraphicsApi::Dx12),
        _ => None,
    }
}

struct RawRuleDeltaFields {
    defaults: Option<RawRuleDefaults>,
    launch_args: Vec<String>,
    env: BTreeMap<String, String>,
    unset_env: Vec<String>,
    dll_overrides: Vec<String>,
    ensure_files: Vec<RawEnsureFileRule>,
    prefix_symlinks: Vec<RawPrefixSymlinkRule>,
}

fn validate_and_convert_delta(
    ctx: &str,
    fields: RawRuleDeltaFields,
) -> Result<RuleDelta, String> {
    let RawRuleDeltaFields {
        defaults,
        launch_args,
        env,
        unset_env,
        dll_overrides,
        ensure_files,
        prefix_symlinks,
    } = fields;
    let (default_graphics_api, default_wayland) = match defaults {
        Some(d) => (
            parse_optional_graphics_api(d.graphics_api.as_deref()),
            d.wayland,
        ),
        None => (None, None),
    };

    for (idx, arg) in launch_args.iter().enumerate() {
        if arg.trim().is_empty() {
            return Err(format!("{ctx}.launch_args[{idx}] must not be empty or whitespace"));
        }
    }

    // Note: `env` is not yet validated here (unlike `unset_env` below). If adding validation,
    // keep `STEAM_COMPAT_APP_ID`, `SteamAppId`, `SteamGameId`, `WINE_*`, `PROTON_*`, `DXVK_*`,
    // `VKD3D_*`, `DOLPHIN_PROTON_*`, and locale vars allowed — only reject malformed keys
    // (empty, `=`, `\0`) and launcher path/OS contract keys listed in the module header.
    for (idx, key) in unset_env.iter().enumerate() {
        let trimmed = key.trim();
        if trimmed.is_empty() || trimmed.contains('=') || trimmed.contains('\0') {
            return Err(format!("{ctx}.unset_env[{idx}] is invalid: {key:?}"));
        }
        if PROTECTED_UNSET_ENV.contains(&trimmed) {
            return Err(format!(
                "{ctx}.unset_env[{idx}] forbids protected env var {trimmed:?}"
            ));
        }
    }

    let mut validated_ensure = Vec::with_capacity(ensure_files.len());
    for (idx, entry) in ensure_files.into_iter().enumerate() {
        let if_exists = PathBuf::from(&entry.if_exists_rel);
        let create = PathBuf::from(&entry.create_rel);
        if is_safe_relative_path(&if_exists).is_none() || entry.if_exists_rel.contains('\\') {
            return Err(format!(
                "{ctx}.ensure_files[{idx}].if_exists_rel is unsafe: {:?}",
                entry.if_exists_rel
            ));
        }
        if is_safe_relative_path(&create).is_none() || entry.create_rel.contains('\\') {
            return Err(format!(
                "{ctx}.ensure_files[{idx}].create_rel is unsafe: {:?}",
                entry.create_rel
            ));
        }
        validated_ensure.push(EnsureFileRule {
            if_exists_rel: if_exists,
            create_rel: create,
        });
    }

    let mut validated_symlinks = Vec::with_capacity(prefix_symlinks.len());
    for (idx, entry) in prefix_symlinks.into_iter().enumerate() {
        let user_dir_rel = PathBuf::from(&entry.user_dir_rel);
        if is_safe_user_dir_rel(&user_dir_rel).is_none() {
            return Err(format!(
                "{ctx}.prefix_symlinks[{idx}].user_dir_rel is unsafe: {:?}",
                entry.user_dir_rel
            ));
        }
        if !is_safe_single_name(&entry.name_prefix) {
            return Err(format!(
                "{ctx}.prefix_symlinks[{idx}].name_prefix is unsafe: {:?}",
                entry.name_prefix
            ));
        }
        if let Some(count) = entry.count
            && (count == 0 || count > MAX_PREFIX_SYMLINK_EXPANSION)
        {
            return Err(format!(
                "{ctx}.prefix_symlinks[{idx}].count out of range 1..={MAX_PREFIX_SYMLINK_EXPANSION}: {count}"
            ));
        }
        let target_root = match entry.target_root.as_str() {
            "dev_shm" => SymlinkTargetRoot::DevShm,
            other => {
                return Err(format!(
                    "{ctx}.prefix_symlinks[{idx}].target_root is not whitelisted: {other:?}"
                ));
            }
        };
        validated_symlinks.push(PrefixSymlinkRule {
            user_dir_rel,
            name_prefix: entry.name_prefix,
            count: entry.count,
            target_root,
        });
    }

    Ok(RuleDelta {
        default_graphics_api,
        default_wayland,
        launch_args,
        env,
        unset_env,
        dll_overrides,
        ensure_files: validated_ensure,
        prefix_symlinks: validated_symlinks,
    })
}

fn push_unique<T: PartialEq + Clone>(target: &mut Vec<T>, items: &[T]) {
    for item in items {
        if !target.contains(item) {
            target.push(item.clone());
        }
    }
}

impl RuleDelta {
    fn apply_into(&self, eval: &mut GameRuleEvaluation) {
        if let Some(api) = self.default_graphics_api {
            eval.default_graphics_api = Some(api);
        }
        if let Some(wayland) = self.default_wayland {
            eval.default_wayland = Some(wayland);
        }
        push_unique(&mut eval.launch_args, &self.launch_args);
        for (k, v) in &self.env {
            eval.env.insert(k.clone(), v.clone());
        }
        push_unique(&mut eval.unset_env, &self.unset_env);
        push_unique(&mut eval.dll_overrides, &self.dll_overrides);
        push_unique(&mut eval.ensure_files, &self.ensure_files);
        push_unique(&mut eval.prefix_symlinks, &self.prefix_symlinks);
    }
}

impl GameRulesCatalog {
    /// Returns the compile-time embedded fallback snapshot.
    pub fn embedded() -> Self {
        Self::from_bundle_json(EMBEDDED_RULES_JSON)
            .expect("embedded_rules.json must always be a valid schema_version 1 bundle")
    }

    /// Parses and validates a `bundle.json` payload fail-closed while tolerating
    /// additive unknown JSON fields, unknown `runner_overrides` keys, and unknown
    /// optional `defaults.graphics_api` values.
    pub fn from_bundle_json(raw: &str) -> Result<Self, String> {
        let bundle: RawRulesBundle =
            serde_json::from_str(raw).map_err(|err| format!("invalid rules bundle JSON: {err}"))?;
        if bundle.schema_version != RULES_BUNDLE_SCHEMA_VERSION {
            return Err(format!(
                "unsupported rules bundle schema_version {} (expected {RULES_BUNDLE_SCHEMA_VERSION})",
                bundle.schema_version
            ));
        }

        let mut games = BTreeMap::new();
        for (game_id, raw_game) in bundle.games {
            let key = game_id.trim().to_ascii_lowercase();
            let base = validate_and_convert_delta(
                &format!("games.{key}"),
                RawRuleDeltaFields {
                    defaults: raw_game.defaults,
                    launch_args: raw_game.launch_args,
                    env: raw_game.env,
                    unset_env: raw_game.unset_env,
                    dll_overrides: raw_game.dll_overrides,
                    ensure_files: raw_game.ensure_files,
                    prefix_symlinks: raw_game.prefix_symlinks,
                },
            )?;
            let mut runner_overrides = BTreeMap::new();
            for (runner_key, raw_delta) in raw_game.runner_overrides {
                let delta = validate_and_convert_delta(
                    &format!("games.{key}.runner_overrides.{runner_key}"),
                    RawRuleDeltaFields {
                        defaults: raw_delta.defaults,
                        launch_args: raw_delta.launch_args,
                        env: raw_delta.env,
                        unset_env: raw_delta.unset_env,
                        dll_overrides: raw_delta.dll_overrides,
                        ensure_files: raw_delta.ensure_files,
                        prefix_symlinks: raw_delta.prefix_symlinks,
                    },
                )?;
                runner_overrides.insert(runner_key.trim().to_ascii_lowercase(), delta);
            }
            games.insert(
                key,
                GameRuleEntry {
                    base,
                    runner_overrides,
                },
            );
        }

        Ok(Self {
            source_commit: bundle.source_commit,
            games,
        })
    }

    /// Evaluates compatibility rules and defaults for `game_id` (case-insensitive)
    /// and merges `runner_overrides.<runner>` when present.
    pub fn evaluate(&self, game_id: &str, runner: RunnerKind) -> GameRuleEvaluation {
        let key = game_id.trim().to_ascii_lowercase();
        let Some(entry) = self.games.get(&key) else {
            return GameRuleEvaluation::default();
        };
        let mut eval = GameRuleEvaluation::default();
        entry.base.apply_into(&mut eval);
        if let Some(delta) = entry.runner_overrides.get(runner.as_key()) {
            delta.apply_into(&mut eval);
        }
        eval
    }

    /// Returns the optional git commit SHA embedded in the bundle metadata.
    pub fn source_commit(&self) -> Option<&str> {
        self.source_commit.as_deref()
    }
}

/// Returns the single-source-of-truth compatibility rules for `game_id` (case-insensitive)
/// from the embedded snapshot targeting `RunnerKind::DolphinProton`.
pub fn evaluate_game_rules(game_id: &str) -> GameRuleEvaluation {
    GameRulesCatalog::embedded().evaluate(game_id, RunnerKind::DolphinProton)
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
/// By design, remote/embedded `dolphin-proton` rules only fill gaps via `or_insert_with`;
/// explicit user env vars (and either `DOLPHIN_PROTON_{FORCE,NO}_STEAM_SHIM` override)
/// always win over rules.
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

    #[test]
    fn embedded_catalog_matches_all_migrated_catalog_rules_and_runner_overrides() {
        let catalog = GameRulesCatalog::embedded();

        let hsr_dp = catalog.evaluate("hsr", RunnerKind::DolphinProton);
        assert_eq!(hsr_dp.env.get("BLOCK_FIRST_REQ").map(String::as_str), Some("1"));
        assert_eq!(hsr_dp.env.get("STUB_WINTRUST").map(String::as_str), Some("1"));
        assert_eq!(
            hsr_dp
                .env
                .get("DOLPHIN_PROTON_FORCE_STEAM_SHIM")
                .map(String::as_str),
            Some("1")
        );

        let hsr_ge = catalog.evaluate("hsr", RunnerKind::GeProton);
        assert!(!hsr_ge.env.contains_key("BLOCK_FIRST_REQ"));
        assert!(!hsr_ge.env.contains_key("STUB_WINTRUST"));
        assert!(!hsr_ge.env.contains_key("DOLPHIN_PROTON_FORCE_STEAM_SHIM"));

        let wuwa_ge = catalog.evaluate("wuwa", RunnerKind::GeProton);
        assert_eq!(wuwa_ge.env.get("SteamGameId").map(String::as_str), Some("3513350"));
        assert!(!wuwa_ge.env.contains_key("DOLPHIN_PROTON_NO_STEAM_SHIM"));

        let pp_ge = catalog.evaluate("petit_planet", RunnerKind::GeProton);
        assert_eq!(pp_ge.default_wayland, Some(true));

        let gfl2_ge = catalog.evaluate("gfl2", RunnerKind::GeProton);
        assert_eq!(gfl2_ge.default_wayland, Some(true));

        let genshin_ge = catalog.evaluate("genshin", RunnerKind::GeProton);
        assert_eq!(
            genshin_ge
                .env
                .get("WINE_DISABLE_VULKAN_OPWR")
                .map(String::as_str),
            Some("1")
        );
        assert!(!genshin_ge.env.contains_key("WINE_ENABLE_TIMEOUT_FIX"));
    }

    #[test]
    fn from_bundle_json_rejects_whole_bundle_on_schema_or_security_violation() {
        let bad_payloads = [
            r#"{"schema_version": 2, "games": {}}"#,
            r#"{"schema_version": 1, "games": {"wuwa": {"game_id": "wuwa", "unset_env": ["WINEPREFIX"]}}}"#,
            r#"{"schema_version": 1, "games": {"wuwa": {"game_id": "wuwa", "ensure_files": [{"if_exists_rel": "ok", "create_rel": "../evil"}]}}}"#,
            r#"{"schema_version": 1, "games": {"endfield": {"game_id": "endfield", "prefix_symlinks": [{"user_dir_rel": "AppData", "name_prefix": "X", "count": 257, "target_root": "dev_shm"}]}}}"#,
            r#"{"schema_version": 1, "games": {"endfield": {"game_id": "endfield", "prefix_symlinks": [{"user_dir_rel": "AppData", "name_prefix": "X", "target_root": "tmp"}]}}}"#,
            r#"{"schema_version": 1, "games": {"wuwa": {"game_id": "wuwa", "launch_args": ["  "]}}}"#,
        ];
        for raw in bad_payloads {
            assert!(
                GameRulesCatalog::from_bundle_json(raw).is_err(),
                "expected rejection for payload: {raw}"
            );
        }
    }

    #[test]
    fn from_bundle_json_ignores_unknown_fields_runner_keys_and_graphics_api_values() {
        let raw = r#"{
            "schema_version": 1,
            "source_commit": "abc123",
            "extra_top_level": true,
            "games": {
                "wuwa": {
                    "game_id": "wuwa",
                    "notes": "forward compatible field",
                    "defaults": {
                        "graphics_api": "vulkan",
                        "wayland": true
                    },
                    "runner_overrides": {
                        "proton_future": {
                            "env": {"FUTURE": "1"}
                        }
                    }
                }
            }
        }"#;
        let catalog = GameRulesCatalog::from_bundle_json(raw).expect("should parse forward-compat bundle");
        assert_eq!(catalog.source_commit(), Some("abc123"));
        let eval = catalog.evaluate("wuwa", RunnerKind::DolphinProton);
        assert_eq!(eval.default_graphics_api, None);
        assert_eq!(eval.default_wayland, Some(true));
        assert!(!eval.env.contains_key("FUTURE"));
    }
}
