//! Streaming HTTP download and safe atomic `.tar.gz` / `.tar.xz` extraction.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flate2::read::GzDecoder;
use xz2::read::XzDecoder;

use crate::cache::build_no_auth_binary_request;

const CHUNK_STALL_TIMEOUT_SECS: u64 = 90;

/// Validates that a relative archive entry path cannot escape the extraction directory.
pub fn validate_archive_rel_path(path: &Path) -> Result<(), String> {
    if path.is_absolute() {
        return Err(format!("Absolute path rejected in archive: {}", path.display()));
    }
    for comp in path.components() {
        if matches!(comp, Component::ParentDir | Component::RootDir | Component::Prefix(_)) {
            return Err(format!("Path traversal rejected in archive: {}", path.display()));
        }
    }
    Ok(())
}

/// Validates that a symlink target inside an archive cannot escape the extraction root.
pub fn validate_archive_symlink_target(
    entry_rel_path: &Path,
    link_target: &Path,
) -> Result<(), String> {
    if link_target.is_absolute() {
        return Err(format!(
            "Absolute symlink target rejected in archive: {}",
            link_target.display()
        ));
    }

    let mut stack: Vec<&std::ffi::OsStr> = Vec::new();
    if let Some(parent) = entry_rel_path.parent() {
        for comp in parent.components() {
            match comp {
                Component::Normal(seg) => stack.push(seg),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(format!(
                        "Path traversal rejected in archive: {}",
                        entry_rel_path.display()
                    ));
                }
            }
        }
    }

    for comp in link_target.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => stack.push(seg),
            Component::ParentDir => {
                if stack.pop().is_none() {
                    return Err(format!(
                        "Symlink path traversal rejected in archive: {}",
                        link_target.display()
                    ));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "Absolute symlink target rejected in archive: {}",
                    link_target.display()
                ));
            }
        }
    }

    if stack.is_empty() {
        return Err(format!(
            "Symlink path traversal rejected in archive: {}",
            link_target.display()
        ));
    }

    Ok(())
}

/// Streams an unauthenticated HTTP download into `dest_part` with progress and cancellation.
pub async fn download_file_with_progress(
    http: &reqwest::Client,
    url: &str,
    dest_part: &Path,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Download cancelled".to_string());
    }
    if let Some(parent) = dest_part.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating parent dir: {e}"))?;
    }

    let mut resp = tokio::time::timeout(
        Duration::from_secs(CHUNK_STALL_TIMEOUT_SECS),
        build_no_auth_binary_request(http, url).send(),
    )
    .await
    .map_err(|_| "Download request timed out waiting for server response".to_string())?
    .map_err(|e| format!("Download request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Download server returned HTTP {}", resp.status()));
    }

    let total_bytes = resp.content_length();
    let mut file = File::create(dest_part)
        .map_err(|e| format!("Failed creating download file {}: {e}", dest_part.display()))?;

    let mut downloaded: u64 = 0;
    on_progress(0, total_bytes);

    let result = async {
        while let Some(chunk) = tokio::time::timeout(
            Duration::from_secs(CHUNK_STALL_TIMEOUT_SECS),
            resp.chunk(),
        )
        .await
        .map_err(|_| "Download stalled (no data received before timeout)".to_string())?
        .map_err(|e| format!("Download stream error: {e}"))?
        {
            if cancel.load(Ordering::Acquire) {
                return Err("Download cancelled".to_string());
            }
            file.write_all(&chunk)
                .map_err(|e| format!("Failed writing download chunk: {e}"))?;
            downloaded += chunk.len() as u64;
            on_progress(downloaded, total_bytes);
        }
        file.flush()
            .map_err(|e| format!("Failed flushing download file: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("Failed syncing download file: {e}"))?;
        Ok(())
    }
    .await;

    if result.is_err() {
        drop(file);
        let _ = fs::remove_file(dest_part);
    }
    result
}

/// Downloads a single file into a staging sibling and atomically renames it into `dest`.
pub async fn download_single_file_atomic(
    http: &reqwest::Client,
    url: &str,
    dest: &Path,
    chmod_exec: bool,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
) -> Result<(), String> {
    let parent = dest
        .parent()
        .ok_or_else(|| format!("Destination has no parent directory: {}", dest.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("Failed creating dir: {e}"))?;

    let name = dest
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ts = now_millis();
    let part = parent.join(format!(".staging-{name}-{ts}.part"));

    download_file_with_progress(http, url, &part, cancel, on_progress).await?;

    if chmod_exec {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(e) = fs::set_permissions(&part, fs::Permissions::from_mode(0o755)) {
                let _ = fs::remove_file(&part);
                return Err(format!("Failed setting executable permissions: {e}"));
            }
        }
    }

    if let Err(e) = fs::rename(&part, dest) {
        let _ = fs::remove_file(&part);
        return Err(format!("Failed installing {}: {e}", dest.display()));
    }
    Ok(())
}

/// Safely extracts a Proton `.tar.gz` or `.tar.xz` archive into `compat_dir/<target_folder_name>`.
pub fn extract_proton_archive_atomic(
    archive_path: &Path,
    compat_dir: &Path,
    target_folder_name: &str,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    validate_target_folder_name(target_folder_name)?;
    fs::create_dir_all(compat_dir)
        .map_err(|e| format!("Failed creating compat directory: {e}"))?;

    let ts = now_millis();
    let staging_dir = compat_dir.join(format!(".staging-{target_folder_name}-{ts}"));
    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("Failed creating staging directory: {e}"))?;

    let res = (|| -> Result<PathBuf, String> {
        extract_archive_into(archive_path, &staging_dir, cancel)?;

        let extracted_root = locate_proton_root(&staging_dir).ok_or_else(|| {
            "Proton archive does not contain a valid 'proton' binary with 'compatibilitytool.vdf' or 'version'.".to_string()
        })?;
        validate_extracted_symlinks(&extracted_root)?;

        let target_dir = compat_dir.join(target_folder_name);
        swap_dir_with_backup(&extracted_root, &target_dir, compat_dir, target_folder_name)?;
        Ok(target_dir)
    })();

    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    res
}

/// Safely extracts a component archive (`be.tar.gz` / `eac.tar.gz`) into `target_dir`.
pub fn extract_component_archive_atomic(
    archive_path: &Path,
    target_dir: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let parent = target_dir
        .parent()
        .ok_or_else(|| format!("Target dir has no parent: {}", target_dir.display()))?;
    let name = target_dir
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Invalid component target dir: {}", target_dir.display()))?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("Failed creating component parent dir: {e}"))?;

    let ts = now_millis();
    let staging_dir = parent.join(format!(".staging-{name}-{ts}"));
    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("Failed creating component staging dir: {e}"))?;

    let res = (|| -> Result<(), String> {
        extract_archive_into(archive_path, &staging_dir, cancel)?;

        let entries: Vec<PathBuf> = fs::read_dir(&staging_dir)
            .map_err(|e| format!("Failed reading extracted staging dir: {e}"))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect();

        if entries.is_empty() {
            return Err("Component archive extracted to an empty directory.".to_string());
        }

        // Unwrap a single top-level directory (e.g. `be/...` -> `components/be/...`).
        let extracted_root = if entries.len() == 1
            && entries[0]
                .symlink_metadata()
                .is_ok_and(|m| m.file_type().is_dir())
        {
            entries[0].clone()
        } else {
            staging_dir.clone()
        };
        validate_extracted_symlinks(&extracted_root)?;

        swap_dir_with_backup(&extracted_root, target_dir, parent, name)
    })();

    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    res
}

/// Safely extracts strictly the regular `umu/umu-run` entry from an official
/// `Open-Wine-Components/umu-launcher` zipapp `.tar` archive into `dest_bin`,
/// validates all archive entry paths/symlinks, sets `0o755` on Unix, and
/// atomically renames a temp sibling file into place.
pub fn extract_umu_run_from_zipapp_tar(tar_path: &Path, dest_bin: &Path) -> Result<(), String> {
    let parent = dest_bin
        .parent()
        .ok_or_else(|| format!("Destination has no parent directory: {}", dest_bin.display()))?;
    let name = dest_bin
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("umu-run");

    let file = File::open(tar_path)
        .map_err(|e| format!("Failed opening zipapp archive {}: {e}", tar_path.display()))?;
    let mut archive = tar::Archive::new(file);
    let entries = archive
        .entries()
        .map_err(|e| format!("Failed reading zipapp tar entries: {e}"))?;

    let mut staged_part: Option<PathBuf> = None;
    let mut bytes_written: u64 = 0;

    let res = (|| -> Result<(), String> {
        for entry_res in entries {
            let mut entry = entry_res.map_err(|e| format!("Corrupt tar entry: {e}"))?;
            let entry_type = entry.header().entry_type();
            let rel_path = entry
                .path()
                .map_err(|e| format!("Invalid tar entry path: {e}"))?
                .into_owned();
            validate_archive_rel_path(&rel_path)?;

            if let Some(link_name) = entry
                .link_name()
                .map_err(|e| format!("Invalid tar link target: {e}"))?
            {
                if entry_type.is_symlink() {
                    validate_archive_symlink_target(&rel_path, &link_name)?;
                } else {
                    validate_archive_rel_path(&link_name)?;
                }
            }

            let normal_segs: Vec<&std::ffi::OsStr> = rel_path
                .components()
                .filter_map(|c| match c {
                    Component::Normal(s) => Some(s),
                    _ => None,
                })
                .collect();
            let is_umu_run = normal_segs.ends_with(&[
                std::ffi::OsStr::new("umu"),
                std::ffi::OsStr::new("umu-run"),
            ]);
            if !is_umu_run {
                continue;
            }

            if !entry_type.is_file() {
                return Err(format!(
                    "Zipapp entry '{}' must be a regular file (symlinks/special entries rejected).",
                    rel_path.display()
                ));
            }
            if staged_part.is_some() {
                return Err("Zipapp archive contains duplicate 'umu/umu-run' entries.".to_string());
            }

            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating parent dir {}: {e}", parent.display()))?;
            let ts = now_millis();
            let part = parent.join(format!(".staging-{name}-{ts}.part"));
            let mut out = File::create(&part)
                .map_err(|e| format!("Failed creating temp file {}: {e}", part.display()))?;
            staged_part = Some(part);

            let copied = std::io::copy(&mut entry, &mut out)
                .map_err(|e| format!("Failed extracting 'umu/umu-run': {e}"))?;
            out.flush()
                .map_err(|e| format!("Failed flushing temp file: {e}"))?;
            out.sync_all()
                .map_err(|e| format!("Failed syncing temp file: {e}"))?;
            bytes_written = copied;
        }

        let part = staged_part.as_ref().ok_or_else(|| {
            "Zipapp archive does not contain a regular 'umu/umu-run' file.".to_string()
        })?;
        if bytes_written == 0 {
            return Err("Extracted 'umu/umu-run' file is empty.".to_string());
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(part, fs::Permissions::from_mode(0o755))
                .map_err(|e| format!("Failed setting executable permissions on umu-run: {e}"))?;
        }

        fs::rename(part, dest_bin)
            .map_err(|e| format!("Failed installing {}: {e}", dest_bin.display()))?;
        Ok(())
    })();

    if res.is_err()
        && let Some(part) = staged_part
    {
        let _ = fs::remove_file(part);
    }
    res
}

fn validate_target_folder_name(name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return Err(format!("Invalid Proton target folder name: '{name}'"));
    }
    Ok(())
}

fn extract_archive_into(
    archive_path: &Path,
    staging_dir: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Extraction cancelled".to_string());
    }

    let lower = archive_path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let file = File::open(archive_path)
        .map_err(|e| format!("Failed opening archive {}: {e}", archive_path.display()))?;

    if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        let decoder = XzDecoder::new(file);
        unpack_tar_safely(decoder, staging_dir, cancel)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        let decoder = GzDecoder::new(file);
        unpack_tar_safely(decoder, staging_dir, cancel)
    } else {
        Err(format!(
            "Unsupported archive format (expected .tar.gz or .tar.xz): {}",
            archive_path.display()
        ))
    }
}

fn unpack_tar_safely<R: Read>(
    reader: R,
    staging_dir: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut archive = tar::Archive::new(reader);
    let entries = archive
        .entries()
        .map_err(|e| format!("Failed reading tar entries: {e}"))?;

    for entry_res in entries {
        if cancel.load(Ordering::Acquire) {
            return Err("Extraction cancelled".to_string());
        }
        let mut entry = entry_res.map_err(|e| format!("Corrupt tar entry: {e}"))?;
        let entry_type = entry.header().entry_type();
        let rel_path = entry
            .path()
            .map_err(|e| format!("Invalid tar entry path: {e}"))?
            .into_owned();
        validate_archive_rel_path(&rel_path)?;

        if let Some(link_name) = entry
            .link_name()
            .map_err(|e| format!("Invalid tar link target: {e}"))?
        {
            if entry_type.is_symlink() {
                validate_archive_symlink_target(&rel_path, &link_name)?;
            } else {
                validate_archive_rel_path(&link_name)?;
            }
        }

        entry
            .unpack_in(staging_dir)
            .map_err(|e| format!("Failed extracting {}: {e}", rel_path.display()))?;
    }
    Ok(())
}

fn validate_extracted_symlinks(root: &Path) -> Result<(), String> {
    fn walk(root: &Path, dir: &Path) -> Result<(), String> {
        let entries = fs::read_dir(dir)
            .map_err(|e| format!("Failed scanning extracted directory {}: {e}", dir.display()))?;
        for entry in entries {
            let entry =
                entry.map_err(|e| format!("Failed reading extracted entry in {}: {e}", dir.display()))?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)
                .map_err(|e| format!("Failed inspecting {}: {e}", path.display()))?;
            let ft = meta.file_type();
            if ft.is_symlink() {
                let rel = path
                    .strip_prefix(root)
                    .map_err(|e| format!("Invalid extracted path {}: {e}", path.display()))?;
                let target = fs::read_link(&path)
                    .map_err(|e| format!("Failed reading symlink {}: {e}", path.display()))?;
                validate_archive_symlink_target(rel, &target)?;
            } else if ft.is_dir() {
                walk(root, &path)?;
            }
        }
        Ok(())
    }

    walk(root, root)
}

fn has_proton_markers(dir: &Path) -> bool {
    dir.join("proton").is_file()
        && (dir.join("compatibilitytool.vdf").is_file() || dir.join("version").is_file())
}

fn locate_proton_root(staging_dir: &Path) -> Option<PathBuf> {
    if has_proton_markers(staging_dir) {
        return Some(staging_dir.to_path_buf());
    }
    let entries = fs::read_dir(staging_dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.symlink_metadata().is_ok_and(|m| m.file_type().is_dir()) && has_proton_markers(&p) {
            return Some(p);
        }
    }
    None
}

fn swap_dir_with_backup(
    source: &Path,
    target: &Path,
    parent: &Path,
    name: &str,
) -> Result<(), String> {
    let ts = now_millis();
    let backup = parent.join(format!(".backup-{name}-{ts}"));
    let had_existing = target.symlink_metadata().is_ok();
    if had_existing {
        fs::rename(target, &backup)
            .map_err(|e| format!("Failed backing up existing {}: {e}", target.display()))?;
    }

    if let Err(e) = fs::rename(source, target) {
        if had_existing {
            let _ = fs::rename(&backup, target);
        }
        return Err(format!("Failed moving extracted directory into place: {e}"));
    }

    if had_existing && let Ok(meta) = backup.symlink_metadata() {
        if meta.file_type().is_dir() {
            let _ = fs::remove_dir_all(&backup);
        } else {
            let _ = fs::remove_file(&backup);
        }
    }
    Ok(())
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use tar::{Builder, EntryType, Header};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use xz2::write::XzEncoder;

    use super::*;

    fn write_proton_tar_gz(path: &Path, top_dir: &str, include_proton: bool) {
        let file = File::create(path).unwrap();
        let enc = GzEncoder::new(file, Compression::fast());
        let mut tar = Builder::new(enc);
        append_proton_entries(&mut tar, top_dir, include_proton);
        tar.into_inner().unwrap().finish().unwrap();
    }

    fn write_proton_tar_xz(path: &Path, top_dir: &str, include_proton: bool) {
        let file = File::create(path).unwrap();
        let enc = XzEncoder::new(file, 1);
        let mut tar = Builder::new(enc);
        append_proton_entries(&mut tar, top_dir, include_proton);
        tar.into_inner().unwrap().finish().unwrap();
    }

    fn append_proton_entries<W: Write>(tar: &mut Builder<W>, top_dir: &str, include_proton: bool) {
        if include_proton {
            let content = b"#!/bin/sh\necho ok\n";
            let mut h = Header::new_gnu();
            h.set_size(content.len() as u64);
            h.set_mode(0o755);
            h.set_cksum();
            tar.append_data(&mut h, format!("{top_dir}/proton"), &content[..])
                .unwrap();
        }
        let ver = b"9-25\n";
        let mut h = Header::new_gnu();
        h.set_size(ver.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        tar.append_data(&mut h, format!("{top_dir}/version"), &ver[..])
            .unwrap();
    }

    fn assert_no_staging_leftovers(dir: &Path) {
        if !dir.exists() {
            return;
        }
        for entry in fs::read_dir(dir).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().to_string();
            assert!(
                !name.starts_with(".staging-") && !name.starts_with(".backup-"),
                "leftover temp dir: {name}"
            );
        }
    }

    #[test]
    fn extract_tar_gz_and_tar_xz_proton_archive_succeeds_and_swaps_atomically() {
        let tmp = tempfile::tempdir().unwrap();
        let compat = tmp.path().join("compat");
        let cancel = AtomicBool::new(false);

        let gz = tmp.path().join("ge.tar.gz");
        write_proton_tar_gz(&gz, "GE-Proton9-25", true);
        let out_gz = extract_proton_archive_atomic(&gz, &compat, "GE-Proton9-25", &cancel).unwrap();
        assert!(out_gz.join("proton").is_file());
        assert!(out_gz.join("version").is_file());
        assert_no_staging_leftovers(&compat);

        let xz = tmp.path().join("cachy.tar.xz");
        write_proton_tar_xz(&xz, "proton-cachyos-9.0", true);
        let out_xz =
            extract_proton_archive_atomic(&xz, &compat, "Proton-CachyOS-9.0", &cancel).unwrap();
        assert!(out_xz.join("proton").is_file());
        assert!(out_xz.join("version").is_file());
        assert_no_staging_leftovers(&compat);
    }

    #[test]
    fn extract_proton_replaces_dangling_symlink_target() {
        let tmp = tempfile::tempdir().unwrap();
        let compat = tmp.path().join("compat");
        fs::create_dir_all(&compat).unwrap();
        let target = compat.join("GE-Proton9-25");
        #[cfg(unix)]
        std::os::unix::fs::symlink(tmp.path().join("does-not-exist"), &target).unwrap();

        let gz = tmp.path().join("ge.tar.gz");
        write_proton_tar_gz(&gz, "GE-Proton9-25", true);
        let cancel = AtomicBool::new(false);
        let out = extract_proton_archive_atomic(&gz, &compat, "GE-Proton9-25", &cancel).unwrap();
        assert!(out.join("proton").is_file());
        assert_no_staging_leftovers(&compat);
    }

    #[test]
    fn extract_rejects_parent_dir_absolute_and_symlink_escape_and_cleans_staging() {
        let tmp = tempfile::tempdir().unwrap();
        let compat = tmp.path().join("compat");
        let cancel = AtomicBool::new(false);

        assert!(validate_archive_rel_path(Path::new("../evil")).is_err());
        assert!(validate_archive_rel_path(Path::new("a/../../evil")).is_err());
        assert!(validate_archive_rel_path(Path::new("/etc/passwd")).is_err());
        assert!(
            validate_archive_symlink_target(Path::new("pkg/bin/link"), Path::new("/etc/passwd"))
                .is_err()
        );
        assert!(
            validate_archive_symlink_target(Path::new("pkg/link"), Path::new("../../escape"))
                .is_err()
        );
        assert!(
            validate_archive_symlink_target(
                Path::new("pkg/bin/link"),
                Path::new("../lib/foo.so")
            )
            .is_ok()
        );

        let bad_gz = tmp.path().join("bad-symlink.tar.gz");
        {
            let file = File::create(&bad_gz).unwrap();
            let enc = GzEncoder::new(file, Compression::fast());
            let mut tar = Builder::new(enc);
            let mut h = Header::new_gnu();
            h.set_entry_type(EntryType::Symlink);
            h.set_size(0);
            h.set_cksum();
            tar.append_link(&mut h, "GE-Proton9-99/escape", "../../outside")
                .unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        assert!(extract_proton_archive_atomic(&bad_gz, &compat, "GE-Proton9-99", &cancel).is_err());
        assert!(!compat.join("GE-Proton9-99").exists());
        assert_no_staging_leftovers(&compat);
    }

    #[test]
    fn extract_rejects_missing_proton_binary_and_preserves_existing_install() {
        let tmp = tempfile::tempdir().unwrap();
        let compat = tmp.path().join("compat");
        let existing = compat.join("GE-Proton9-25");
        fs::create_dir_all(&existing).unwrap();
        fs::write(existing.join("proton"), b"old-proton").unwrap();
        fs::write(existing.join("version"), b"old").unwrap();

        let bad_xz = tmp.path().join("missing-proton.tar.xz");
        write_proton_tar_xz(&bad_xz, "GE-Proton9-25", false);
        let cancel = AtomicBool::new(false);

        assert!(extract_proton_archive_atomic(&bad_xz, &compat, "GE-Proton9-25", &cancel).is_err());
        assert_eq!(fs::read(existing.join("proton")).unwrap(), b"old-proton");
        assert_no_staging_leftovers(&compat);
    }

    #[test]
    fn extract_component_unwraps_single_top_dir_and_rejects_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("components/be");
        let cancel = AtomicBool::new(false);

        let gz = tmp.path().join("be.tar.gz");
        {
            let file = File::create(&gz).unwrap();
            let enc = GzEncoder::new(file, Compression::fast());
            let mut tar = Builder::new(enc);
            let data = b"battleye-runtime";
            let mut h = Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            tar.append_data(&mut h, "be/BEClient.so", &data[..]).unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        extract_component_archive_atomic(&gz, &target, &cancel).unwrap();
        assert!(target.join("BEClient.so").is_file());
        assert!(!target.join("be").exists());
        assert_no_staging_leftovers(tmp.path().join("components").as_path());

        let empty_gz = tmp.path().join("empty.tar.gz");
        {
            let file = File::create(&empty_gz).unwrap();
            let enc = GzEncoder::new(file, Compression::fast());
            let tar = Builder::new(enc);
            tar.into_inner().unwrap().finish().unwrap();
        }
        assert!(extract_component_archive_atomic(&empty_gz, &tmp.path().join("components/eac"), &cancel).is_err());
    }

    #[test]
    fn extract_rejects_symlink_escape_revealed_after_unwrapping_top_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);

        // Component archive: `be/escape -> ../outside` passes against staging_dir,
        // but escapes once `be/` is unwrapped into `components/be/`.
        let comp_gz = tmp.path().join("unwrap-escape-comp.tar.gz");
        {
            let file = File::create(&comp_gz).unwrap();
            let enc = GzEncoder::new(file, Compression::fast());
            let mut tar = Builder::new(enc);
            let mut h = Header::new_gnu();
            h.set_entry_type(EntryType::Symlink);
            h.set_size(0);
            h.set_cksum();
            tar.append_link(&mut h, "be/escape", "../outside").unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        let target_comp = tmp.path().join("components/be");
        assert!(extract_component_archive_atomic(&comp_gz, &target_comp, &cancel).is_err());
        assert!(!target_comp.exists());
        assert_no_staging_leftovers(&tmp.path().join("components"));

        // Proton archive: `GE-Proton9-99/escape -> ../outside` escapes once unwrapped.
        let proton_gz = tmp.path().join("unwrap-escape-proton.tar.gz");
        {
            let file = File::create(&proton_gz).unwrap();
            let enc = GzEncoder::new(file, Compression::fast());
            let mut tar = Builder::new(enc);
            append_proton_entries(&mut tar, "GE-Proton9-99", true);
            let mut h = Header::new_gnu();
            h.set_entry_type(EntryType::Symlink);
            h.set_size(0);
            h.set_cksum();
            tar.append_link(&mut h, "GE-Proton9-99/escape", "../outside")
                .unwrap();
            tar.into_inner().unwrap().finish().unwrap();
        }
        let compat = tmp.path().join("compat");
        assert!(
            extract_proton_archive_atomic(&proton_gz, &compat, "GE-Proton9-99", &cancel).is_err()
        );
        assert!(!compat.join("GE-Proton9-99").exists());
        assert_no_staging_leftovers(&compat);
    }

    #[tokio::test]
    async fn download_single_file_atomic_sets_exec_and_cleans_staging() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_req = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let seen_req_c = std::sync::Arc::clone(&seen_req);
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let n = socket.read(&mut buf).await.unwrap_or(0);
            *seen_req_c.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
            let body = b"#!/usr/bin/env python3\nprint('ok')\n";
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(body).await;
        });

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("bin/umu-run");
        let cancel = AtomicBool::new(false);
        let http = reqwest::Client::new();
        download_single_file_atomic(
            &http,
            &format!("http://{addr}/umu-run"),
            &dest,
            true,
            &cancel,
            &|_, _| {},
        )
        .await
        .unwrap();

        let raw_headers = seen_req.lock().unwrap().to_ascii_lowercase();
        assert!(
            !raw_headers.contains("accept: application/json"),
            "binary download must not send Accept: application/json: {raw_headers}"
        );
        assert!(
            !raw_headers.contains("\nauthorization:"),
            "binary download must not send Authorization header: {raw_headers}"
        );

        assert!(dest.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&dest).unwrap().permissions().mode();
            assert!(mode & 0o111 != 0);
        }
        assert_no_staging_leftovers(&tmp.path().join("bin"));
    }

    #[test]
    fn extract_umu_run_from_zipapp_tar_extracts_executable_and_allows_internal_symlink() {
        let tmp = tempfile::tempdir().unwrap();
        let tar_path = tmp.path().join("umu-launcher-1.4.4-zipapp.tar");
        let payload = b"#!/usr/bin/env python3\nprint('umu 1.4.4')\n";
        {
            let file = File::create(&tar_path).unwrap();
            let mut tar = Builder::new(file);
            let mut h = Header::new_gnu();
            h.set_size(payload.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            tar.append_data(&mut h, "umu/umu-run", &payload[..]).unwrap();

            let mut lh = Header::new_gnu();
            lh.set_entry_type(EntryType::Symlink);
            lh.set_size(0);
            lh.set_cksum();
            tar.append_link(&mut lh, "umu/umu_run.py", "umu-run").unwrap();
            tar.finish().unwrap();
        }

        let dest = tmp.path().join("bin/umu-run");
        extract_umu_run_from_zipapp_tar(&tar_path, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), payload);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755);
        }
        assert_no_staging_leftovers(&tmp.path().join("bin"));
    }

    #[test]
    fn extract_umu_run_from_zipapp_tar_rejects_traversal_symlinks_and_missing_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("bin/umu-run");
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::write(&dest, b"existing-umu").unwrap();

        // 1. Missing umu/umu-run
        let missing_tar = tmp.path().join("missing.tar");
        {
            let file = File::create(&missing_tar).unwrap();
            let mut tar = Builder::new(file);
            let data = b"other";
            let mut h = Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            tar.append_data(&mut h, "umu/README.txt", &data[..]).unwrap();
            tar.finish().unwrap();
        }
        assert!(extract_umu_run_from_zipapp_tar(&missing_tar, &dest).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"existing-umu");
        assert_no_staging_leftovers(&tmp.path().join("bin"));

        // 2. Path traversal entry anywhere in archive
        let traversal_tar = tmp.path().join("traversal.tar");
        {
            let file = File::create(&traversal_tar).unwrap();
            let mut tar = Builder::new(file);
            let data = b"#!/usr/bin/env python3\n";
            let mut h1 = Header::new_gnu();
            h1.set_size(data.len() as u64);
            h1.set_mode(0o755);
            h1.set_cksum();
            tar.append_data(&mut h1, "umu/umu-run", &data[..]).unwrap();

            let mut h2 = Header::new_gnu();
            h2.set_size(data.len() as u64);
            h2.set_mode(0o644);
            h2.set_cksum();
            // tar::Builder rejects `..` in append_data, so craft raw header path bytes via set_path_bytes helper.
            h2.as_gnu_mut().unwrap().name[..7].copy_from_slice(b"../evil");
            h2.set_cksum();
            tar.append(&h2, &data[..]).unwrap();
            tar.finish().unwrap();
        }
        assert!(extract_umu_run_from_zipapp_tar(&traversal_tar, &dest).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"existing-umu");
        assert_no_staging_leftovers(&tmp.path().join("bin"));

        // 3. umu/umu-run itself is a symlink (must be rejected)
        let sym_bin_tar = tmp.path().join("sym-bin.tar");
        {
            let file = File::create(&sym_bin_tar).unwrap();
            let mut tar = Builder::new(file);
            let mut lh = Header::new_gnu();
            lh.set_entry_type(EntryType::Symlink);
            lh.set_size(0);
            lh.set_cksum();
            tar.append_link(&mut lh, "umu/umu-run", "real-umu").unwrap();
            tar.finish().unwrap();
        }
        assert!(extract_umu_run_from_zipapp_tar(&sym_bin_tar, &dest).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"existing-umu");
        assert_no_staging_leftovers(&tmp.path().join("bin"));

        // 4. Escaping symlink anywhere in archive
        let esc_sym_tar = tmp.path().join("esc-sym.tar");
        {
            let file = File::create(&esc_sym_tar).unwrap();
            let mut tar = Builder::new(file);
            let mut lh = Header::new_gnu();
            lh.set_entry_type(EntryType::Symlink);
            lh.set_size(0);
            lh.set_cksum();
            tar.append_link(&mut lh, "umu/escape", "../../outside").unwrap();
            tar.finish().unwrap();
        }
        assert!(extract_umu_run_from_zipapp_tar(&esc_sym_tar, &dest).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"existing-umu");
        assert_no_staging_leftovers(&tmp.path().join("bin"));
    }
}
