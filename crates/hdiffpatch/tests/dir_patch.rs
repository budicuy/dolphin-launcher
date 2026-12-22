use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use dolphin_hdiffpatch::{DirPatchRequest, PatchError, apply_dir_patch};
use md5::{Digest, Md5};
use tempfile::tempdir;

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn md5_hex(bytes: &[u8]) -> String {
    hex::encode(Md5::digest(bytes))
}

#[test]
fn apply_dir_patch_modifies_single_file() {
    let tmp = tempdir().unwrap();
    let old_dir = tmp.path().join("old");
    let new_dir = tmp.path().join("new");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::create_dir_all(&new_dir).unwrap();

    let old_bytes = b"hello old world\n".repeat(64);
    let expected_new = b"hello new world!\n".repeat(64);
    std::fs::write(old_dir.join("a.bin"), &old_bytes).unwrap();

    let diff = fixture_path("modify_1to1.krpdiff");
    let req = DirPatchRequest {
        diff_file: &diff,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &["a.bin".to_string()],
        allowed_dst_files: &["a.bin".to_string()],
        cancel_flag: None,
        verify_diff_checksum: true,
        verify_old_checksum: true,
        on_progress: None,
    };
    let report = apply_dir_patch(&req).expect("patch should succeed");

    assert_eq!(std::fs::read(new_dir.join("a.bin")).unwrap(), expected_new);
    assert_eq!(std::fs::read(old_dir.join("a.bin")).unwrap(), old_bytes);
    assert_eq!(report.bytes_written, expected_new.len() as u64);
    assert_eq!(report.file_md5s.get("a.bin").unwrap(), &md5_hex(&expected_new));
}

#[test]
fn apply_dir_patch_merges_multiple_src_to_single_dst() {
    let tmp = tempdir().unwrap();
    let old_dir = tmp.path().join("old");
    let new_dir = tmp.path().join("new");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::create_dir_all(&new_dir).unwrap();

    let mut p1 = b"HEADER-1:".to_vec();
    p1.extend(std::iter::repeat_n(b'A', 512));
    let mut p2 = b"HEADER-2:".to_vec();
    p2.extend(std::iter::repeat_n(b'B', 512));
    std::fs::write(old_dir.join("part1.bin"), &p1).unwrap();
    std::fs::write(old_dir.join("part2.bin"), &p2).unwrap();

    let mut expected = b"MERGED-V2:".to_vec();
    expected.extend(std::iter::repeat_n(b'A', 512));
    expected.push(b'|');
    expected.extend(std::iter::repeat_n(b'B', 512));
    expected.extend_from_slice(b":END");

    let diff = fixture_path("merge_2to1.krpdiff");
    let req = DirPatchRequest {
        diff_file: &diff,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &["part1.bin".to_string(), "part2.bin".to_string()],
        allowed_dst_files: &["merged.bin".to_string()],
        cancel_flag: None,
        verify_diff_checksum: true,
        verify_old_checksum: true,
        on_progress: None,
    };
    let report = apply_dir_patch(&req).expect("merge patch should succeed");

    assert_eq!(std::fs::read(new_dir.join("merged.bin")).unwrap(), expected);
    assert_eq!(report.bytes_written, expected.len() as u64);
    assert_eq!(
        report.file_md5s.get("merged.bin").unwrap(),
        &md5_hex(&expected)
    );
}

#[test]
fn apply_dir_patch_renames_across_versioned_dirs() {
    let tmp = tempdir().unwrap();
    let old_dir = tmp.path().join("old");
    let new_dir = tmp.path().join("new");
    let src_rel = "Client/Saved/Resources/3.8.0/Option_Pack_Test/pakchunk50.pak";
    let dst_rel = "Client/Saved/Resources/4.0.0/Option_Pack_Test/pakchunk50.pak";
    let src_path = old_dir.join(src_rel);
    std::fs::create_dir_all(src_path.parent().unwrap()).unwrap();
    std::fs::create_dir_all(&new_dir).unwrap();

    let old_bytes = b"OPTION-PACK-PAYLOAD-380-".repeat(40);
    let expected_new = b"OPTION-PACK-PAYLOAD-400-".repeat(42);
    std::fs::write(&src_path, &old_bytes).unwrap();

    let diff = fixture_path("rename_dir.krpdiff");
    let req = DirPatchRequest {
        diff_file: &diff,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &[src_rel.to_string()],
        allowed_dst_files: &[dst_rel.to_string()],
        cancel_flag: None,
        verify_diff_checksum: true,
        verify_old_checksum: true,
        on_progress: None,
    };
    let report = apply_dir_patch(&req).expect("rename patch should succeed");

    assert_eq!(std::fs::read(new_dir.join(dst_rel)).unwrap(), expected_new);
    assert_eq!(std::fs::read(&src_path).unwrap(), old_bytes);
    assert_eq!(report.bytes_written, expected_new.len() as u64);
    assert_eq!(
        report.file_md5s.get(dst_rel).unwrap(),
        &md5_hex(&expected_new)
    );
}

#[test]
fn apply_dir_patch_handles_empty_src() {
    let tmp = tempdir().unwrap();
    let old_dir = tmp.path().join("old");
    let new_dir = tmp.path().join("new");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::create_dir_all(&new_dir).unwrap();

    let exp_a = b"brand new file alpha\n".repeat(32);
    let exp_b = b"brand new file beta\n".repeat(32);

    let diff = fixture_path("empty_src.krpdiff");
    let req = DirPatchRequest {
        diff_file: &diff,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &[],
        allowed_dst_files: &[
            "new_dir/created_a.bin".to_string(),
            "new_dir/created_b.bin".to_string(),
        ],
        cancel_flag: None,
        verify_diff_checksum: true,
        verify_old_checksum: true,
        on_progress: None,
    };
    let report = apply_dir_patch(&req).expect("empty_src patch should succeed");

    assert_eq!(std::fs::read(new_dir.join("new_dir/created_a.bin")).unwrap(), exp_a);
    assert_eq!(std::fs::read(new_dir.join("new_dir/created_b.bin")).unwrap(), exp_b);
    assert_eq!(report.bytes_written, (exp_a.len() + exp_b.len()) as u64);
    assert_eq!(
        report.file_md5s.get("new_dir/created_a.bin").unwrap(),
        &md5_hex(&exp_a)
    );
    assert_eq!(
        report.file_md5s.get("new_dir/created_b.bin").unwrap(),
        &md5_hex(&exp_b)
    );
}

#[test]
fn apply_dir_patch_rejects_unlisted_src_and_dst_paths() {
    let tmp = tempdir().unwrap();
    let old_dir = tmp.path().join("old");
    let new_dir = tmp.path().join("new");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::create_dir_all(&new_dir).unwrap();
    std::fs::write(old_dir.join("a.bin"), b"hello old world\n".repeat(64)).unwrap();

    let diff = fixture_path("modify_1to1.krpdiff");
    let err_src = apply_dir_patch(&DirPatchRequest {
        diff_file: &diff,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &[],
        allowed_dst_files: &["a.bin".to_string()],
        cancel_flag: None,
        verify_diff_checksum: true,
        verify_old_checksum: true,
        on_progress: None,
    })
    .expect_err("unlisted src must be rejected");
    assert!(
        matches!(err_src, PatchError::PathNotAllowed(_)),
        "got {err_src:?}"
    );
    assert!(!new_dir.join("a.bin").exists());

    let err_dst = apply_dir_patch(&DirPatchRequest {
        diff_file: &diff,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &["a.bin".to_string()],
        allowed_dst_files: &[],
        cancel_flag: None,
        verify_diff_checksum: true,
        verify_old_checksum: true,
        on_progress: None,
    })
    .expect_err("unlisted dst must be rejected");
    assert!(
        matches!(err_dst, PatchError::PathNotAllowed(_)),
        "got {err_dst:?}"
    );
    assert!(!new_dir.join("a.bin").exists());
}

#[test]
fn apply_dir_patch_rejects_corrupt_diff() {
    let tmp = tempdir().unwrap();
    let old_dir = tmp.path().join("old");
    let new_dir = tmp.path().join("new");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::create_dir_all(&new_dir).unwrap();
    std::fs::write(old_dir.join("a.bin"), b"hello old world\n".repeat(64)).unwrap();

    let mut bad = std::fs::read(fixture_path("modify_1to1.krpdiff")).unwrap();
    let last = bad.len() - 1;
    bad[last] ^= 0xFF;
    let bad_path = tmp.path().join("corrupt.krpdiff");
    std::fs::write(&bad_path, &bad).unwrap();

    let err = apply_dir_patch(&DirPatchRequest {
        diff_file: &bad_path,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &["a.bin".to_string()],
        allowed_dst_files: &["a.bin".to_string()],
        cancel_flag: None,
        verify_diff_checksum: true,
        verify_old_checksum: true,
        on_progress: None,
    })
    .expect_err("corrupt diff must fail");
    assert!(
        matches!(
            err,
            PatchError::CorruptOrChecksum(_) | PatchError::UnsupportedFormat(_)
        ),
        "got {err:?}"
    );
}

#[cfg(unix)]
#[test]
fn apply_dir_patch_rejects_symlink_escape_in_src() {
    let tmp = tempdir().unwrap();
    let outside = tmp.path().join("outside.bin");
    std::fs::write(&outside, b"hello old world\n".repeat(64)).unwrap();

    let old_dir = tmp.path().join("old");
    let new_dir = tmp.path().join("new");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::create_dir_all(&new_dir).unwrap();
    std::os::unix::fs::symlink(&outside, old_dir.join("a.bin")).unwrap();

    let diff = fixture_path("modify_1to1.krpdiff");
    let err = apply_dir_patch(&DirPatchRequest {
        diff_file: &diff,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &["a.bin".to_string()],
        allowed_dst_files: &["a.bin".to_string()],
        cancel_flag: None,
        verify_diff_checksum: true,
        verify_old_checksum: true,
        on_progress: None,
    })
    .expect_err("symlink escape must be rejected");
    assert!(
        matches!(err, PatchError::InvalidPath(_) | PatchError::PathNotAllowed(_)),
        "got {err:?}"
    );
    assert!(!new_dir.join("a.bin").exists());
}

#[test]
fn apply_dir_patch_respects_cancel_flag() {
    let tmp = tempdir().unwrap();
    let old_dir = tmp.path().join("old");
    let new_dir = tmp.path().join("new");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::create_dir_all(&new_dir).unwrap();
    std::fs::write(old_dir.join("a.bin"), b"hello old world\n".repeat(64)).unwrap();

    let flag = AtomicBool::new(true);
    let diff = fixture_path("modify_1to1.krpdiff");
    let err = apply_dir_patch(&DirPatchRequest {
        diff_file: &diff,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &["a.bin".to_string()],
        allowed_dst_files: &["a.bin".to_string()],
        cancel_flag: Some(&flag),
        verify_diff_checksum: true,
        verify_old_checksum: true,
        on_progress: None,
    })
    .expect_err("cancelled patch must abort");
    assert!(matches!(err, PatchError::Cancelled), "got {err:?}");
    assert!(!new_dir.join("a.bin").exists());
}

#[test]
fn apply_dir_patch_rejects_corrupt_header_compressed_zstd_without_hanging() {
    let tmp = tempdir().unwrap();
    let old_dir = tmp.path().join("old");
    let new_dir = tmp.path().join("new");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::create_dir_all(&new_dir).unwrap();
    std::fs::write(old_dir.join("a.bin"), b"hello old world\n".repeat(64)).unwrap();

    // Corrupt a byte inside the zstd-compressed body while keeping outer header recognizable
    let mut bad = std::fs::read(fixture_path("modify_1to1.krpdiff")).unwrap();
    let mid = bad.len() / 2;
    bad[mid] ^= 0x55;
    let bad_path = tmp.path().join("bad_zstd.krpdiff");
    std::fs::write(&bad_path, &bad).unwrap();

    let err = apply_dir_patch(&DirPatchRequest {
        diff_file: &bad_path,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &["a.bin".to_string()],
        allowed_dst_files: &["a.bin".to_string()],
        cancel_flag: None,
        verify_diff_checksum: true,
        verify_old_checksum: true,
        on_progress: None,
    })
    .expect_err("corrupt zstd stream must return error promptly");
    assert!(
        matches!(
            err,
            PatchError::CorruptOrChecksum(_) | PatchError::UnsupportedFormat(_)
        ),
        "got {err:?}"
    );
}

#[cfg(unix)]
#[test]
fn apply_dir_patch_rejects_preexisting_symlink_escape_in_staging() {
    let tmp = tempdir().unwrap();
    let outside = tmp.path().join("outside_dst.bin");
    std::fs::write(&outside, b"KEEP").unwrap();

    let old_dir = tmp.path().join("old");
    let new_dir = tmp.path().join("new");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::create_dir_all(&new_dir).unwrap();
    std::fs::write(old_dir.join("a.bin"), b"hello old world\n".repeat(64)).unwrap();
    std::os::unix::fs::symlink(&outside, new_dir.join("a.bin")).unwrap();

    let diff = fixture_path("modify_1to1.krpdiff");
    let err = apply_dir_patch(&DirPatchRequest {
        diff_file: &diff,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &["a.bin".to_string()],
        allowed_dst_files: &["a.bin".to_string()],
        cancel_flag: None,
        verify_diff_checksum: true,
        verify_old_checksum: true,
        on_progress: None,
    })
    .expect_err("pre-existing symlink escape in staging must be rejected");
    assert!(matches!(err, PatchError::InvalidPath(_)), "got {err:?}");
    assert_eq!(std::fs::read(&outside).unwrap(), b"KEEP");
}

#[test]
fn apply_dir_patch_supports_kuro_extended_krpdiff_head_tail() {
    let tmp = tempdir().unwrap();
    let old_dir = tmp.path().join("old");
    let new_dir = tmp.path().join("new");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::create_dir_all(&new_dir).unwrap();

    let mut p1 = b"HEADER-1:".to_vec();
    p1.extend(std::iter::repeat_n(b'A', 512));
    let mut p2 = b"HEADER-2:".to_vec();
    p2.extend(std::iter::repeat_n(b'B', 512));
    std::fs::write(old_dir.join("part1.bin"), &p1).unwrap();
    std::fs::write(old_dir.join("part2.bin"), &p2).unwrap();

    let mut expected = b"MERGED-V2:".to_vec();
    expected.extend(std::iter::repeat_n(b'A', 512));
    expected.push(b'|');
    expected.extend(std::iter::repeat_n(b'B', 512));
    expected.extend_from_slice(b":END");

    let diff = fixture_path("kuro_ext_merge_2to1.krpdiff");
    let report = apply_dir_patch(&DirPatchRequest {
        diff_file: &diff,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &["part1.bin".to_string(), "part2.bin".to_string()],
        allowed_dst_files: &["merged.bin".to_string()],
        cancel_flag: None,
        verify_diff_checksum: true,
        verify_old_checksum: true,
        on_progress: None,
    })
    .expect("kuro extended krpdiff patch should succeed");

    assert_eq!(std::fs::read(new_dir.join("merged.bin")).unwrap(), expected);
    assert_eq!(report.bytes_written, expected.len() as u64);
    assert_eq!(
        report.file_md5s.get("merged.bin").unwrap(),
        &md5_hex(&expected)
    );
}

#[test]
fn apply_dir_patch_invokes_progress_callback_summing_to_bytes_written() {
    let tmp = tempdir().unwrap();
    let old_dir = tmp.path().join("old");
    let new_dir = tmp.path().join("new");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::create_dir_all(&new_dir).unwrap();

    let src_rel = "Client/Saved/Resources/3.8.0/Option_Pack_Test/pakchunk50.pak";
    let dst_rel = "Client/Saved/Resources/4.0.0/Option_Pack_Test/pakchunk50.pak";
    let src_path = old_dir.join(src_rel);
    std::fs::create_dir_all(src_path.parent().unwrap()).unwrap();
    std::fs::write(&src_path, b"OPTION-PACK-PAYLOAD-380-".repeat(40)).unwrap();

    let sum = AtomicU64::new(0);
    let calls = AtomicU64::new(0);
    let cb = |delta: u64| {
        assert!(delta > 0);
        sum.fetch_add(delta, Ordering::Relaxed);
        calls.fetch_add(1, Ordering::Relaxed);
    };

    let diff = fixture_path("rename_dir.krpdiff");
    let report = apply_dir_patch(&DirPatchRequest {
        diff_file: &diff,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &[src_rel.to_string()],
        allowed_dst_files: &[dst_rel.to_string()],
        cancel_flag: None,
        verify_diff_checksum: true,
        verify_old_checksum: true,
        on_progress: Some(&cb),
    })
    .expect("patch should succeed");

    assert!(calls.load(Ordering::Relaxed) >= 1);
    assert_eq!(sum.load(Ordering::Relaxed), report.bytes_written);
}

#[test]
fn apply_dir_patch_skip_diff_and_old_checksum_still_verifies_new_ref_checksum() {
    let tmp = tempdir().unwrap();
    let old_dir = tmp.path().join("old");
    let new_dir = tmp.path().join("new");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::create_dir_all(&new_dir).unwrap();

    let valid_old = b"hello old world\n".repeat(64);
    std::fs::write(old_dir.join("a.bin"), &valid_old).unwrap();

    let diff = fixture_path("modify_1to1.krpdiff");
    let report = apply_dir_patch(&DirPatchRequest {
        diff_file: &diff,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &["a.bin".to_string()],
        allowed_dst_files: &["a.bin".to_string()],
        cancel_flag: None,
        verify_diff_checksum: false,
        verify_old_checksum: false,
        on_progress: None,
    })
    .expect("valid patch with skipped pre-checksums should succeed");
    assert_eq!(
        report.file_md5s.get("a.bin").unwrap(),
        &md5_hex(&b"hello new world!\n".repeat(64))
    );

    // Same size, corrupted old content -> must still fail newRef fadler64 check!
    let corrupt_old: Vec<u8> = valid_old.iter().map(|b| b ^ 0xFF).collect();
    std::fs::write(old_dir.join("a.bin"), &corrupt_old).unwrap();

    let err = apply_dir_patch(&DirPatchRequest {
        diff_file: &diff,
        old_root_dir: &old_dir,
        new_staging_dir: &new_dir,
        allowed_src_files: &["a.bin".to_string()],
        allowed_dst_files: &["a.bin".to_string()],
        cancel_flag: None,
        verify_diff_checksum: false,
        verify_old_checksum: false,
        on_progress: None,
    })
    .expect_err("corrupt old input must still fail newRef fadler64");
    assert!(
        matches!(err, PatchError::CorruptOrChecksum(_)),
        "got {err:?}"
    );
}
