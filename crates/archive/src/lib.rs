//! Unified safe pure-Rust tar archive extractor with bounded multi-threaded `.tar.xz`
//! decompression, explicit symlink policies, buffered I/O, and real progress reporting.

mod progress;
mod validation;
mod xz_index;

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use flate2::read::GzDecoder;
use lzma_rust2::{XzReader, XzReaderMt};

use crate::progress::{CancelReader, ProgressReader};
pub use crate::validation::{
    validate_archive_rel_path, validate_archive_symlink_target, validate_recorded_symlinks,
};
use crate::xz_index::compute_xz_mt_workers;

pub const DEFAULT_BUF_READER_BYTES: usize = 2 * 1024 * 1024;
pub const DEFAULT_PROGRESS_THROTTLE_MS: u64 = 120;
pub const MAX_XZ_THREADS: usize = 6;
pub const MAX_XZ_INFLIGHT_RAM_BYTES: u64 = 1024 * 1024 * 1024;
pub const DEFAULT_PROTON_SYMLINK_ALLOWLIST: &[&str] = &["/etc/drirc"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Tar,
    TarGz,
    TarXz,
    TarZst,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymlinkPolicy<'a> {
    ForbidLinks,
    RelativeOnly,
    RelativeAndAllowlist(&'a [&'a str]),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedSymlink {
    pub entry_rel_path: PathBuf,
    pub link_target: PathBuf,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ExtractReport {
    pub symlinks: Vec<RecordedSymlink>,
    pub total_compressed_bytes: u64,
}

/// Detects the supported tar archive format from the filename extension.
pub fn detect_archive_format(path: &Path) -> Option<ArchiveFormat> {
    let lower = path
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)?;
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Some(ArchiveFormat::TarGz)
    } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
        Some(ArchiveFormat::TarXz)
    } else if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") {
        Some(ArchiveFormat::TarZst)
    } else if lower.ends_with(".tar") {
        Some(ArchiveFormat::Tar)
    } else {
        None
    }
}

/// Safely extracts `archive_path` into `staging_dir`, enforcing `policy`, cancellation,
/// and emitting throttled monotonic `(bytes_done, total_bytes)` progress callbacks.
pub fn extract_archive_into(
    archive_path: &Path,
    staging_dir: &Path,
    format: ArchiveFormat,
    policy: SymlinkPolicy<'_>,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<ExtractReport, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Extraction cancelled".to_string());
    }

    let mut file = File::open(archive_path)
        .map_err(|e| format!("Failed opening archive {}: {e}", archive_path.display()))?;
    let total_bytes = file
        .metadata()
        .map_err(|e| format!("Failed reading archive metadata {}: {e}", archive_path.display()))?
        .len();

    let mut symlinks = Vec::new();

    match format {
        ArchiveFormat::Tar => {
            let mut progress = ProgressReader::new(file, total_bytes, cancel, on_progress);
            progress.emit_initial();
            let reader = BufReader::with_capacity(DEFAULT_BUF_READER_BYTES, progress);
            unpack_tar_entries(reader, staging_dir, policy, cancel, &mut symlinks)?;
        }
        ArchiveFormat::TarGz => {
            let mut progress = ProgressReader::new(file, total_bytes, cancel, on_progress);
            progress.emit_initial();
            let buf = BufReader::with_capacity(DEFAULT_BUF_READER_BYTES, progress);
            let decoder = GzDecoder::new(buf);
            unpack_tar_entries(decoder, staging_dir, policy, cancel, &mut symlinks)?;
        }
        ArchiveFormat::TarZst => {
            let mut progress = ProgressReader::new(file, total_bytes, cancel, on_progress);
            progress.emit_initial();
            let buf = BufReader::with_capacity(DEFAULT_BUF_READER_BYTES, progress);
            let decoder = zstd::stream::read::Decoder::new(buf)
                .map_err(|e| format!("Failed initializing zstd decoder: {e}"))?;
            unpack_tar_entries(decoder, staging_dir, policy, cancel, &mut symlinks)?;
        }
        ArchiveFormat::TarXz => {
            let mt_workers = compute_xz_mt_workers(&mut file);
            file.seek(SeekFrom::Start(0))
                .map_err(|e| format!("Failed rewinding archive {}: {e}", archive_path.display()))?;

            let mut progress = ProgressReader::new(file, total_bytes, cancel, on_progress);
            progress.emit_initial();

            let available = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
                .clamp(1, MAX_XZ_THREADS);

            if let Some(budget_workers) = mt_workers {
                let threads = available.min(budget_workers).max(1);
                if threads >= 2 {
                    match XzReaderMt::new(progress, false, threads as u32) {
                        Ok(decoder) => {
                            let reader = CancelReader::new(decoder, cancel);
                            unpack_tar_entries(
                                reader,
                                staging_dir,
                                policy,
                                cancel,
                                &mut symlinks,
                            )?;
                            on_progress(total_bytes, total_bytes);
                            return Ok(ExtractReport {
                                symlinks,
                                total_compressed_bytes: total_bytes,
                            });
                        }
                        Err(_) => {
                            // Fall back to streaming single-threaded lzma-rust2 decoder below.
                        }
                    }
                    // Re-open because XzReaderMt::new consumed `progress` on Err.
                    let mut fallback_file = File::open(archive_path).map_err(|e| {
                        format!("Failed reopening archive {}: {e}", archive_path.display())
                    })?;
                    fallback_file.seek(SeekFrom::Start(0)).map_err(|e| {
                        format!("Failed rewinding archive {}: {e}", archive_path.display())
                    })?;
                    let mut fallback_progress =
                        ProgressReader::new(fallback_file, total_bytes, cancel, on_progress);
                    fallback_progress.emit_initial();
                    let buf = BufReader::with_capacity(DEFAULT_BUF_READER_BYTES, fallback_progress);
                    let decoder = XzReader::new(buf, true);
                    unpack_tar_entries(decoder, staging_dir, policy, cancel, &mut symlinks)?;
                } else {
                    let buf = BufReader::with_capacity(DEFAULT_BUF_READER_BYTES, progress);
                    let decoder = XzReader::new(buf, true);
                    unpack_tar_entries(decoder, staging_dir, policy, cancel, &mut symlinks)?;
                }
            } else {
                progress
                    .inner_mut()
                    .seek(SeekFrom::Start(0))
                    .map_err(|e| format!("Failed rewinding archive: {e}"))?;
                let buf = BufReader::with_capacity(DEFAULT_BUF_READER_BYTES, progress);
                let decoder = XzReader::new(buf, true);
                unpack_tar_entries(decoder, staging_dir, policy, cancel, &mut symlinks)?;
            }
        }
    }

    if cancel.load(Ordering::Acquire) {
        return Err("Extraction cancelled".to_string());
    }

    on_progress(total_bytes, total_bytes);
    Ok(ExtractReport {
        symlinks,
        total_compressed_bytes: total_bytes,
    })
}

fn unpack_tar_entries<R: Read>(
    reader: R,
    staging_dir: &Path,
    policy: SymlinkPolicy<'_>,
    cancel: &AtomicBool,
    recorded_symlinks: &mut Vec<RecordedSymlink>,
) -> Result<(), String> {
    let mut archive = tar::Archive::new(reader);
    let entries = archive
        .entries()
        .map_err(|e| map_archive_io_error("Failed reading archive entries", e, cancel))?;

    for entry_res in entries {
        if cancel.load(Ordering::Acquire) {
            return Err("Extraction cancelled".to_string());
        }
        let mut entry =
            entry_res.map_err(|e| map_archive_io_error("Corrupt archive entry", e, cancel))?;
        let entry_type = entry.header().entry_type();
        let rel_path = entry
            .path()
            .map_err(|e| format!("Invalid path in archive: {e}"))?
            .into_owned();

        validate_archive_rel_path(&rel_path)?;
        if rel_path.as_os_str().is_empty()
            || matches!(rel_path.components().next(), Some(Component::CurDir))
                && rel_path.components().count() == 1
        {
            continue;
        }

        match policy {
            SymlinkPolicy::ForbidLinks => {
                if entry_type.is_symlink() || entry_type.is_hard_link() {
                    return Err("Archive contains forbidden symlink or hardlink entry".to_string());
                }
                if !entry_type.is_file() && !entry_type.is_dir() {
                    return Err(format!(
                        "Archive contains unsupported entry type: {entry_type:?}"
                    ));
                }
            }
            SymlinkPolicy::RelativeOnly | SymlinkPolicy::RelativeAndAllowlist(_) => {
                if let Some(link_name) = entry
                    .link_name()
                    .map_err(|e| format!("Invalid link target in archive: {e}"))?
                {
                    if entry_type.is_symlink() {
                        validate_archive_symlink_target(&rel_path, &link_name, policy)?;
                        recorded_symlinks.push(RecordedSymlink {
                            entry_rel_path: rel_path.clone(),
                            link_target: link_name.into_owned(),
                        });
                    } else {
                        validate_archive_rel_path(&link_name)?;
                    }
                }
            }
        }

        entry
            .unpack_in(staging_dir)
            .map_err(|e| map_archive_io_error("Failed unpacking archive entry", e, cancel))?;
    }

    Ok(())
}

fn map_archive_io_error(prefix: &str, err: std::io::Error, cancel: &AtomicBool) -> String {
    if cancel.load(Ordering::Acquire) || err.kind() == std::io::ErrorKind::Interrupted {
        "Extraction cancelled".to_string()
    } else {
        format!("{prefix}: {err}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::Mutex;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use tempfile::TempDir;

    fn build_tar_bytes(configure: impl FnOnce(&mut tar::Builder<Vec<u8>>)) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        configure(&mut builder);
        builder.finish().unwrap();
        builder.into_inner().unwrap()
    }

    fn append_file(builder: &mut tar::Builder<Vec<u8>>, path: &str, content: &[u8]) {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o644);
        header.set_entry_type(tar::EntryType::Regular);
        header.set_cksum();
        builder.append_data(&mut header, path, content).unwrap();
    }

    fn append_symlink(builder: &mut tar::Builder<Vec<u8>>, path: &str, target: &str) {
        let mut header = tar::Header::new_gnu();
        header.set_size(0);
        header.set_mode(0o777);
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_cksum();
        builder.append_link(&mut header, path, target).unwrap();
    }

    fn append_hardlink(builder: &mut tar::Builder<Vec<u8>>, path: &str, target: &str) {
        let mut header = tar::Header::new_gnu();
        header.set_size(0);
        header.set_mode(0o644);
        header.set_entry_type(tar::EntryType::Link);
        header.set_cksum();
        builder.append_link(&mut header, path, target).unwrap();
    }

    fn build_multi_block_xz(data: &[u8], block_size: usize) -> Vec<u8> {
        let stream = xz2::stream::MtStreamBuilder::new()
            .threads(2)
            .preset(1)
            .block_size(block_size as u64)
            .encoder()
            .unwrap();
        let mut writer = xz2::write::XzEncoder::new_stream(Vec::new(), stream);
        writer.write_all(data).unwrap();
        writer.finish().unwrap()
    }

    #[test]
    fn extract_tar_gz_xz_single_and_multi_block_and_zst() {
        let dir = TempDir::new().unwrap();
        let payload = vec![b'A'; 64 * 1024];
        let tar_bytes = build_tar_bytes(|b| {
            append_file(b, "pkg/hello.txt", &payload);
        });

        // .tar
        let tar_path = dir.path().join("a.tar");
        std::fs::write(&tar_path, &tar_bytes).unwrap();
        let out_tar = dir.path().join("out_tar");
        std::fs::create_dir_all(&out_tar).unwrap();
        let report = extract_archive_into(
            &tar_path,
            &out_tar,
            ArchiveFormat::Tar,
            SymlinkPolicy::RelativeOnly,
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(report.total_compressed_bytes, tar_bytes.len() as u64);
        assert_eq!(std::fs::read(out_tar.join("pkg/hello.txt")).unwrap(), payload);

        // .tar.gz
        let gz_path = dir.path().join("a.tar.gz");
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(&tar_bytes).unwrap();
        std::fs::write(&gz_path, gz.finish().unwrap()).unwrap();
        let out_gz = dir.path().join("out_gz");
        std::fs::create_dir_all(&out_gz).unwrap();
        extract_archive_into(
            &gz_path,
            &out_gz,
            ArchiveFormat::TarGz,
            SymlinkPolicy::RelativeOnly,
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(std::fs::read(out_gz.join("pkg/hello.txt")).unwrap(), payload);

        // .tar.xz (single block fallback)
        let xz1_path = dir.path().join("single.tar.xz");
        let mut xz1 = xz2::write::XzEncoder::new(Vec::new(), 1);
        xz1.write_all(&tar_bytes).unwrap();
        std::fs::write(&xz1_path, xz1.finish().unwrap()).unwrap();
        let mut f1 = File::open(&xz1_path).unwrap();
        assert!(compute_xz_mt_workers(&mut f1).is_none());
        let out_xz1 = dir.path().join("out_xz1");
        std::fs::create_dir_all(&out_xz1).unwrap();
        extract_archive_into(
            &xz1_path,
            &out_xz1,
            ArchiveFormat::TarXz,
            SymlinkPolicy::RelativeOnly,
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(std::fs::read(out_xz1.join("pkg/hello.txt")).unwrap(), payload);

        // .tar.xz (multi-block parallel path + monotonic progress with no seek jump)
        let xz_mt_bytes = build_multi_block_xz(&tar_bytes, 16 * 1024);
        let xz_mt_path = dir.path().join("multi.tar.xz");
        std::fs::write(&xz_mt_path, &xz_mt_bytes).unwrap();
        let mut f_mt = File::open(&xz_mt_path).unwrap();
        assert!(compute_xz_mt_workers(&mut f_mt).unwrap() >= 2);
        let out_xz_mt = dir.path().join("out_xz_mt");
        std::fs::create_dir_all(&out_xz_mt).unwrap();
        let events = Mutex::new(Vec::<(u64, u64)>::new());
        extract_archive_into(
            &xz_mt_path,
            &out_xz_mt,
            ArchiveFormat::TarXz,
            SymlinkPolicy::RelativeOnly,
            &AtomicBool::new(false),
            &|done, total| events.lock().unwrap().push((done, total)),
        )
        .unwrap();
        assert_eq!(std::fs::read(out_xz_mt.join("pkg/hello.txt")).unwrap(), payload);
        let ev = events.lock().unwrap();
        assert_eq!(ev.first().copied(), Some((0, xz_mt_bytes.len() as u64)));
        assert_eq!(
            ev.last().copied(),
            Some((xz_mt_bytes.len() as u64, xz_mt_bytes.len() as u64))
        );
        for w in ev.windows(2) {
            assert!(w[0].0 <= w[1].0, "progress regressed: {w:?}");
        }

        // .tar.zst
        let zst_path = dir.path().join("a.tar.zst");
        let zst_bytes = zstd::stream::encode_all(std::io::Cursor::new(&tar_bytes), 1).unwrap();
        std::fs::write(&zst_path, zst_bytes).unwrap();
        let out_zst = dir.path().join("out_zst");
        std::fs::create_dir_all(&out_zst).unwrap();
        extract_archive_into(
            &zst_path,
            &out_zst,
            ArchiveFormat::TarZst,
            SymlinkPolicy::RelativeOnly,
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(std::fs::read(out_zst.join("pkg/hello.txt")).unwrap(), payload);
    }

    #[test]
    fn symlink_policies_and_allowlist_edge_cases() {
        let dir = TempDir::new().unwrap();

        // ForbidLinks rejects relative symlink, absolute symlink, and hardlink
        for (name, tar_bytes) in [
            (
                "rel.tar",
                build_tar_bytes(|b| append_symlink(b, "a", "b")),
            ),
            (
                "abs.tar",
                build_tar_bytes(|b| append_symlink(b, "a", "/etc/drirc")),
            ),
            (
                "hard.tar",
                build_tar_bytes(|b| append_hardlink(b, "a", "b")),
            ),
        ] {
            let p = dir.path().join(name);
            std::fs::write(&p, tar_bytes).unwrap();
            let out = dir.path().join(format!("out_{name}"));
            std::fs::create_dir_all(&out).unwrap();
            let err = extract_archive_into(
                &p,
                &out,
                ArchiveFormat::Tar,
                SymlinkPolicy::ForbidLinks,
                &AtomicBool::new(false),
                &|_, _| {},
            )
            .unwrap_err();
            assert_eq!(err, "Archive contains forbidden symlink or hardlink entry");
        }

        // RelativeOnly allows valid relative symlink and rejects ../, /etc/drirc, /etc/passwd
        assert!(
            validate_archive_symlink_target(
                Path::new("pkg/bin/link"),
                Path::new("../lib/foo.so"),
                SymlinkPolicy::RelativeOnly,
            )
            .is_ok()
        );
        assert!(
            validate_archive_symlink_target(
                Path::new("pkg/link"),
                Path::new("../../outside"),
                SymlinkPolicy::RelativeOnly,
            )
            .is_err()
        );
        assert_eq!(
            validate_archive_symlink_target(
                Path::new("pkg/drirc"),
                Path::new("/etc/drirc"),
                SymlinkPolicy::RelativeOnly,
            )
            .unwrap_err(),
            "Absolute symlink target rejected in archive: /etc/drirc"
        );
        assert_eq!(
            validate_archive_symlink_target(
                Path::new("pkg/passwd"),
                Path::new("/etc/passwd"),
                SymlinkPolicy::RelativeOnly,
            )
            .unwrap_err(),
            "Absolute symlink target rejected in archive: /etc/passwd"
        );

        // RelativeAndAllowlist allows exact /etc/drirc and unpacks verbatim
        let policy = SymlinkPolicy::RelativeAndAllowlist(DEFAULT_PROTON_SYMLINK_ALLOWLIST);
        let ok_tar = dir.path().join("drirc.tar");
        std::fs::write(
            &ok_tar,
            build_tar_bytes(|b| append_symlink(b, "proton/files/share/drirc", "/etc/drirc")),
        )
        .unwrap();
        let out_ok = dir.path().join("out_drirc");
        std::fs::create_dir_all(&out_ok).unwrap();
        let report = extract_archive_into(
            &ok_tar,
            &out_ok,
            ArchiveFormat::Tar,
            policy,
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
        assert_eq!(report.symlinks.len(), 1);
        assert_eq!(
            std::fs::read_link(out_ok.join("proton/files/share/drirc")).unwrap(),
            PathBuf::from("/etc/drirc")
        );

        // Reject normalization tricks and prefix matches
        for bad in [
            "/etc/passwd",
            "/etc/drirc/",
            "/etc/./drirc",
            "/etc/../etc/drirc",
            "/etc/drirc2",
        ] {
            let err = validate_archive_symlink_target(Path::new("pkg/x"), Path::new(bad), policy)
                .unwrap_err();
            assert_eq!(
                err,
                format!("Absolute symlink target rejected in archive: {bad}"),
                "unexpected error for {bad}"
            );
        }

        // Hardlink to /etc/drirc MUST still be rejected under RelativeAndAllowlist
        let hard_tar = dir.path().join("hard_drirc.tar");
        std::fs::write(
            &hard_tar,
            build_tar_bytes(|b| append_hardlink(b, "pkg/x", "/etc/drirc")),
        )
        .unwrap();
        let out_hard = dir.path().join("out_hard");
        std::fs::create_dir_all(&out_hard).unwrap();
        let err = extract_archive_into(
            &hard_tar,
            &out_hard,
            ArchiveFormat::Tar,
            policy,
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap_err();
        assert_eq!(err, "Absolute path rejected in archive: /etc/drirc");
    }

    #[test]
    fn xz_index_rejects_corrupt_truncated_and_oversized_without_panic() {
        assert!(compute_xz_mt_workers(&mut std::io::Cursor::new(&[][..])).is_none());
        assert!(compute_xz_mt_workers(&mut std::io::Cursor::new(&[0u8; 32][..])).is_none());
        let mut bad_footer = [0u8; 64];
        bad_footer[62] = b'Y';
        bad_footer[63] = b'Z';
        assert!(compute_xz_mt_workers(&mut std::io::Cursor::new(&bad_footer[..])).is_none());

        // Single-block valid xz -> None
        let mut single = xz2::write::XzEncoder::new(Vec::new(), 1);
        single.write_all(b"hello world").unwrap();
        let single_bytes = single.finish().unwrap();
        assert!(compute_xz_mt_workers(&mut std::io::Cursor::new(&single_bytes[..])).is_none());

        // Truncated valid multi-block xz -> None
        let multi = build_multi_block_xz(&vec![b'x'; 64 * 1024], 16 * 1024);
        assert!(compute_xz_mt_workers(&mut std::io::Cursor::new(&multi[..multi.len() - 5])).is_none());
    }

    #[test]
    fn validate_recorded_symlinks_catches_unwrap_escape() {
        let staging = Path::new("/tmp/staging");
        let extracted_root = staging.join("pkg");
        let symlinks = vec![RecordedSymlink {
            entry_rel_path: PathBuf::from("pkg/escape"),
            link_target: PathBuf::from("../outside"),
        }];
        let err = validate_recorded_symlinks(
            &extracted_root,
            staging,
            &symlinks,
            SymlinkPolicy::RelativeOnly,
        )
        .unwrap_err();
        assert!(err.contains("Symlink path traversal rejected in archive"));
    }

    #[test]
    fn cancel_and_zero_byte_archive_are_safe() {
        let dir = TempDir::new().unwrap();
        let tar_path = dir.path().join("ok.tar");
        std::fs::write(&tar_path, build_tar_bytes(|b| append_file(b, "a.txt", b"hi"))).unwrap();
        let out = dir.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        let err = extract_archive_into(
            &tar_path,
            &out,
            ArchiveFormat::Tar,
            SymlinkPolicy::RelativeOnly,
            &AtomicBool::new(true),
            &|_, _| {},
        )
        .unwrap_err();
        assert_eq!(err, "Extraction cancelled");

        // Empty 0-byte tar (two 512-byte zero blocks)
        let empty_tar = dir.path().join("empty.tar");
        std::fs::write(&empty_tar, vec![0u8; 1024]).unwrap();
        let out_empty = dir.path().join("out_empty");
        std::fs::create_dir_all(&out_empty).unwrap();
        extract_archive_into(
            &empty_tar,
            &out_empty,
            ArchiveFormat::Tar,
            SymlinkPolicy::RelativeOnly,
            &AtomicBool::new(false),
            &|_, _| {},
        )
        .unwrap();
    }
}
