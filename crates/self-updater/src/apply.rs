use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use flate2::read::GzDecoder;
use dolphin_domain::{AppUpdateOperationState, BackendError, UpdateChannel};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::manifest::{ReleaseManifest, validate_manifest};

const ICON_SIZES: [&str; 8] = [
    "16x16", "24x24", "32x32", "48x48", "64x64", "128x128", "256x256", "512x512",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallLayout {
    pub data_home: PathBuf,
    pub bin_dir: PathBuf,
    pub install_root: PathBuf,
    pub active_binary: PathBuf,
    pub backup_binary: PathBuf,
    pub meta_file: PathBuf,
    pub symlink_path: PathBuf,
    pub desktop_file: PathBuf,
    pub icons_hicolor_dir: PathBuf,
}

impl InstallLayout {
    pub fn resolve_from_env() -> Self {
        let home = std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);

        let data_home = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".local/share")))
            .unwrap_or_else(|| PathBuf::from("/tmp/dolphin-launcher-data"));

        let bin_dir = home
            .map(|h| h.join(".local/bin"))
            .unwrap_or_else(|| PathBuf::from("/tmp/dolphin-launcher-bin"));

        Self::from_roots(data_home, bin_dir)
    }

    pub fn from_roots(data_home: PathBuf, bin_dir: PathBuf) -> Self {
        let install_root = data_home.join("dolphin-launcher");
        let bin_sub = install_root.join("bin");
        Self {
            active_binary: bin_sub.join("dolphin-launcher"),
            backup_binary: bin_sub.join("dolphin-launcher.prev"),
            meta_file: install_root.join("meta.json"),
            symlink_path: bin_dir.join("dolphin-launcher"),
            desktop_file: data_home
                .join("applications")
                .join("dolphin-launcher.desktop"),
            icons_hicolor_dir: data_home.join("icons").join("hicolor"),
            data_home,
            bin_dir,
            install_root,
        }
    }
}

mod channel_serde {
    use dolphin_domain::UpdateChannel;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(channel: &UpdateChannel, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(channel.as_str())
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<UpdateChannel, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        UpdateChannel::from_str_lossy(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown update channel: {s}")))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallMeta {
    #[serde(with = "channel_serde")]
    pub channel: UpdateChannel,
    pub version: String,
    pub commit_sha: String,
    pub managed_by: String,
    pub updated_at: String,
}

pub fn read_install_meta(path: &Path) -> Option<InstallMeta> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn write_install_meta(path: &Path, meta: &InstallMeta) -> Result<(), BackendError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| BackendError::Io(format!("Failed to create meta dir: {e}")))?;
    }
    let json = serde_json::to_string_pretty(meta)
        .map_err(|e| BackendError::Io(format!("Failed to serialize meta.json: {e}")))?;
    fs::write(path, format!("{json}\n"))
        .map_err(|e| BackendError::Io(format!("Failed to write meta.json: {e}")))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallManageability {
    Managed,
    Unmanaged(String),
}

fn sanitize_deleted_exe_suffix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(stripped) = raw.strip_suffix(" (deleted)") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

fn is_dir_writable(dir: &Path) -> bool {
    dir.is_dir() && tempfile::tempfile_in(dir).is_ok()
}

pub fn detect_install_manageability(
    current_exe: &Path,
    layout: &InstallLayout,
) -> InstallManageability {
    if std::env::var_os("FLATPAK_ID").is_some_and(|v| !v.is_empty()) {
        return InstallManageability::Unmanaged("Managed by Flatpak".to_string());
    }

    if std::env::var("DOLPHIN_SELF_UPDATE_ALLOW_CUSTOM_PATH")
        .ok()
        .as_deref()
        == Some("1")
    {
        return InstallManageability::Managed;
    }

    let sanitized_exe = sanitize_deleted_exe_suffix(current_exe);
    let exe_str = sanitized_exe.to_string_lossy();
    let is_system_or_dev = sanitized_exe.starts_with("/usr/local/bin")
        || sanitized_exe.starts_with("/usr/bin")
        || sanitized_exe.starts_with("/bin")
        || sanitized_exe.starts_with("/opt")
        || exe_str.contains("/target/debug/")
        || exe_str.contains("/target/release/");

    if is_system_or_dev {
        return InstallManageability::Unmanaged(
            "Installed outside user-managed directory (use your installer or rebuild)".to_string(),
        );
    }

    let matches_active = sanitized_exe == layout.active_binary
        || matches!(
            (fs::canonicalize(&sanitized_exe), fs::canonicalize(&layout.active_binary)),
            (Ok(a), Ok(b)) if a == b
        );

    if matches_active {
        let bin_dir = layout
            .active_binary
            .parent()
            .unwrap_or(&layout.install_root);
        if !is_dir_writable(&layout.install_root) || !is_dir_writable(bin_dir) {
            return InstallManageability::Unmanaged(
                "Install directory is read-only or not writable by current user".to_string(),
            );
        }
        InstallManageability::Managed
    } else {
        InstallManageability::Unmanaged(
            "Installed outside user-managed directory (use your installer or rebuild)".to_string(),
        )
    }
}

pub async fn download_and_apply_update<F>(
    client: &reqwest::Client,
    manifest: &ReleaseManifest,
    layout: &InstallLayout,
    mut on_progress: F,
) -> Result<(), BackendError>
where
    F: FnMut(AppUpdateOperationState) + Send,
{
    validate_manifest(manifest)?;

    fs::create_dir_all(&layout.install_root)
        .map_err(|e| BackendError::Io(format!("Failed to create install root: {e}")))?;

    let staging_prefix = format!(".staging-{}-", std::process::id());
    let staging_dir = tempfile::Builder::new()
        .prefix(&staging_prefix)
        .tempdir_in(&layout.install_root)
        .map_err(|e| BackendError::Io(format!("Failed to create staging dir: {e}")))?;

    let archive_path = staging_dir.path().join("release.tar.gz");

    let mut resp = client
        .get(&manifest.download_url)
        .send()
        .await
        .map_err(|e| BackendError::Network(format!("Failed to download update archive: {e}")))?;

    if !resp.status().is_success() {
        return Err(BackendError::Network(format!(
            "Update download failed with HTTP {}",
            resp.status()
        )));
    }

    let total_bytes = resp.content_length().unwrap_or(manifest.size_bytes);
    on_progress(AppUpdateOperationState::Downloading {
        bytes_downloaded: 0,
        total_bytes,
        speed_bps: 0,
    });

    let mut writer = BufWriter::new(
        File::create(&archive_path)
            .map_err(|e| BackendError::Io(format!("Failed to create staging archive: {e}")))?,
    );
    let mut hasher = Sha256::new();
    let mut bytes_downloaded: u64 = 0;
    let started_at = Instant::now();
    let mut last_emit = Instant::now();

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| BackendError::Network(format!("Download stream interrupted: {e}")))?
    {
        writer
            .write_all(&chunk)
            .map_err(|e| BackendError::Io(format!("Failed to write staging archive: {e}")))?;
        hasher.update(&chunk);
        bytes_downloaded += chunk.len() as u64;

        if last_emit.elapsed().as_millis() >= 100 {
            let elapsed_secs = started_at.elapsed().as_secs_f64().max(0.001);
            let speed_bps = (bytes_downloaded as f64 / elapsed_secs) as u64;
            on_progress(AppUpdateOperationState::Downloading {
                bytes_downloaded,
                total_bytes,
                speed_bps,
            });
            last_emit = Instant::now();
        }
    }

    writer
        .flush()
        .map_err(|e| BackendError::Io(format!("Failed to flush staging archive: {e}")))?;
    drop(writer);

    let elapsed_secs = started_at.elapsed().as_secs_f64().max(0.001);
    on_progress(AppUpdateOperationState::Downloading {
        bytes_downloaded,
        total_bytes,
        speed_bps: (bytes_downloaded as f64 / elapsed_secs) as u64,
    });

    on_progress(AppUpdateOperationState::Verifying);
    let actual_sha = hex::encode(hasher.finalize());
    if !actual_sha.eq_ignore_ascii_case(manifest.sha256.trim()) {
        return Err(BackendError::Validation(format!(
            "SHA-256 mismatch: expected {}, got {actual_sha}",
            manifest.sha256
        )));
    }

    on_progress(AppUpdateOperationState::Applying);
    let extract_root = staging_dir.path().join("extracted");
    fs::create_dir_all(&extract_root)
        .map_err(|e| BackendError::Io(format!("Failed to create extract dir: {e}")))?;

    extract_tar_gz_safely(&archive_path, &extract_root)?;

    let bundle_root = extract_root.join("dolphin-launcher");
    let staging_bin = bundle_root.join("bin/dolphin-launcher");
    let bin_meta = fs::metadata(&staging_bin).map_err(|e| {
        BackendError::Validation(format!(
            "Update archive missing bin/dolphin-launcher: {e}"
        ))
    })?;
    if bin_meta.len() == 0 {
        return Err(BackendError::Validation(
            "Extracted binary is empty".to_string(),
        ));
    }

    fs::set_permissions(&staging_bin, fs::Permissions::from_mode(0o755))
        .map_err(|e| BackendError::Io(format!("Failed to chmod staged binary: {e}")))?;

    if let Some(bin_parent) = layout.active_binary.parent() {
        fs::create_dir_all(bin_parent)
            .map_err(|e| BackendError::Io(format!("Failed to create bin dir: {e}")))?;
    }

    let had_existing = layout.active_binary.exists();
    if had_existing {
        fs::copy(&layout.active_binary, &layout.backup_binary).map_err(|e| {
            BackendError::Io(format!("Failed to backup existing binary to .prev: {e}"))
        })?;
    }

    if let Err(err) = fs::rename(&staging_bin, &layout.active_binary) {
        if had_existing && layout.backup_binary.exists() {
            let _ = fs::copy(&layout.backup_binary, &layout.active_binary);
        }
        return Err(BackendError::Io(format!(
            "Failed to atomically replace binary: {err}"
        )));
    }

    refresh_icons_and_desktop(&bundle_root, layout)?;

    let channel = UpdateChannel::from_str_lossy(&manifest.channel).unwrap_or_default();
    let meta = InstallMeta {
        channel,
        version: manifest.version.clone(),
        commit_sha: manifest.commit_sha.clone(),
        managed_by: "self-updater".to_string(),
        updated_at: chrono::Utc::now().to_rfc3339(),
    };
    write_install_meta(&layout.meta_file, &meta)?;

    refresh_desktop_caches_best_effort(layout);

    staging_dir
        .close()
        .map_err(|e| BackendError::Io(format!("Failed to clean staging dir: {e}")))?;

    Ok(())
}

fn extract_tar_gz_safely(archive_path: &Path, extract_root: &Path) -> Result<(), BackendError> {
    let file = File::open(archive_path)
        .map_err(|e| BackendError::Io(format!("Failed to open staged archive: {e}")))?;
    let gz = GzDecoder::new(file);
    let mut archive = tar::Archive::new(gz);

    let entries = archive
        .entries()
        .map_err(|e| BackendError::Validation(format!("Invalid tar archive: {e}")))?;

    for entry_res in entries {
        let mut entry = entry_res
            .map_err(|e| BackendError::Validation(format!("Corrupt tar entry: {e}")))?;

        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err(BackendError::Validation(
                "Archive contains forbidden symlink or hardlink entry".to_string(),
            ));
        }
        if !entry_type.is_file() && !entry_type.is_dir() {
            return Err(BackendError::Validation(format!(
                "Archive contains unsupported entry type: {entry_type:?}"
            )));
        }

        let rel_path = entry
            .path()
            .map_err(|e| BackendError::Validation(format!("Invalid tar entry path: {e}")))?
            .into_owned();

        let mut clean_rel = PathBuf::new();
        for comp in rel_path.components() {
            match comp {
                Component::Normal(part) => clean_rel.push(part),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(BackendError::Validation(format!(
                        "Archive entry escapes staging root: {}",
                        rel_path.display()
                    )));
                }
            }
        }

        if clean_rel.as_os_str().is_empty() {
            continue;
        }

        let dest = extract_root.join(&clean_rel);
        if entry_type.is_dir() {
            fs::create_dir_all(&dest).map_err(|e| {
                BackendError::Io(format!("Failed to create extracted dir: {e}"))
            })?;
        } else {
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    BackendError::Io(format!("Failed to create extracted parent dir: {e}"))
                })?;
            }
            entry.unpack(&dest).map_err(|e| {
                BackendError::Io(format!("Failed to unpack {}: {e}", clean_rel.display()))
            })?;
        }
    }

    Ok(())
}

fn refresh_icons_and_desktop(
    bundle_root: &Path,
    layout: &InstallLayout,
) -> Result<(), BackendError> {
    for size in ICON_SIZES {
        let src = bundle_root
            .join("share/icons/hicolor")
            .join(size)
            .join("apps/dolphin-launcher.png");
        if src.is_file() {
            let dst = layout
                .icons_hicolor_dir
                .join(size)
                .join("apps/dolphin-launcher.png");
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| BackendError::Io(format!("Failed to create icon dir: {e}")))?;
            }
            fs::copy(&src, &dst)
                .map_err(|e| BackendError::Io(format!("Failed to copy icon {size}: {e}")))?;
        }
    }

    let icon_512 = layout
        .icons_hicolor_dir
        .join("512x512/apps/dolphin-launcher.png");
    let desktop_in = bundle_root.join("share/applications/dolphin-launcher.desktop.in");
    let desktop_content = if desktop_in.is_file() {
        fs::read_to_string(&desktop_in)
            .map_err(|e| BackendError::Io(format!("Failed to read desktop template: {e}")))?
            .replace("@EXEC_PATH@", &layout.active_binary.display().to_string())
            .replace("@ICON_PATH@", &icon_512.display().to_string())
    } else {
        format!(
            "[Desktop Entry]\nType=Application\nVersion=1.5\nName=Dolphin Launcher\nGenericName=Linux Game Launcher\nComment=Launch and manage PC games on Linux with Proton\nExec={} %u\nIcon={}\nTerminal=false\nCategories=Game;Utility;\nKeywords=game;launcher;proton;wine;dolphin;\nStartupNotify=true\nStartupWMClass=dolphin-launcher\n",
            layout.active_binary.display(),
            icon_512.display()
        )
    };

    if let Some(parent) = layout.desktop_file.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| BackendError::Io(format!("Failed to create desktop dir: {e}")))?;
    }
    fs::write(&layout.desktop_file, desktop_content)
        .map_err(|e| BackendError::Io(format!("Failed to write desktop file: {e}")))?;

    Ok(())
}

pub(crate) fn refresh_desktop_caches_best_effort(layout: &InstallLayout) {
    if let Some(apps_dir) = layout.desktop_file.parent() {
        let _ = Command::new("update-desktop-database")
            .arg(apps_dir)
            .output();
    }
    let _ = Command::new("gtk-update-icon-cache")
        .args(["-f", "-t"])
        .arg(&layout.icons_hicolor_dir)
        .output();
}
