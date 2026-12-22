use dolphin_backend_linux::ops::download_ops::{
    release_paths, resolve_update_from_version,
};
use dolphin_game_cdn::{
    KuroPatchGroup, KuroPatchPack, KuroPatchRelease, UnifiedResolvedRelease,
    kuro::KuroFilePlan, DirectFileEntry,
};
use dolphin_game_manifest::builtin_game_manifests;
use tempfile::tempdir;

fn wuwa_spec() -> dolphin_domain::GameManifestSpec {
    builtin_game_manifests()
        .into_iter()
        .find(|m| m.game_id == "wuwa")
        .expect("wuwa spec")
}

#[test]
fn prefers_dolphin_manifest_over_launcher_config_and_stored() {
    let tmp = tempdir().unwrap();
    std::fs::write(
        tmp.path().join(".dolphin-manifest.json"),
        r#"{"version":"3.8.0"}"#,
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("launcherDownloadConfig.json"),
        r#"{"version":"3.7.0"}"#,
    )
    .unwrap();
    assert_eq!(
        resolve_update_from_version(&wuwa_spec(), tmp.path(), "3.6.0").as_deref(),
        Some("3.8.0")
    );
}

#[test]
fn falls_back_to_launcher_download_config_when_manifest_missing() {
    let tmp = tempdir().unwrap();
    std::fs::write(
        tmp.path().join("launcherDownloadConfig.json"),
        r#"{"version":"3.7.2"}"#,
    )
    .unwrap();
    assert_eq!(
        resolve_update_from_version(&wuwa_spec(), tmp.path(), "3.6.0").as_deref(),
        Some("3.7.2")
    );
}

#[test]
fn falls_back_to_stored_version_when_files_missing() {
    let tmp = tempdir().unwrap();
    assert_eq!(
        resolve_update_from_version(&wuwa_spec(), tmp.path(), "3.8.0").as_deref(),
        Some("3.8.0")
    );
}

#[test]
fn ignores_empty_and_zero_versions() {
    let tmp = tempdir().unwrap();
    assert_eq!(resolve_update_from_version(&wuwa_spec(), tmp.path(), ""), None);
    assert_eq!(
        resolve_update_from_version(&wuwa_spec(), tmp.path(), "   "),
        None
    );
    assert_eq!(
        resolve_update_from_version(&wuwa_spec(), tmp.path(), "0.0.0"),
        None
    );
}

#[test]
fn falls_back_to_launcher_config_when_dolphin_manifest_is_zero_version() {
    let tmp = tempdir().unwrap();
    std::fs::write(
        tmp.path().join(".dolphin-manifest.json"),
        r#"{"version":"0.0.0"}"#,
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("launcherDownloadConfig.json"),
        r#"{"version":"3.8.0"}"#,
    )
    .unwrap();
    assert_eq!(
        resolve_update_from_version(&wuwa_spec(), tmp.path(), "3.7.0").as_deref(),
        Some("3.8.0")
    );
}

#[test]
fn release_paths_collects_all_kuro_patch_targets() {
    let rel = UnifiedResolvedRelease::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![],
        total_download_bytes: 0,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "p".into(),
            full_base_path: "f".into(),
            required_disk_bytes: 0,
            groups: vec![KuroPatchGroup {
                group_id: "common:g0.krpdiff".into(),
                diff_dest: "g0.krpdiff".into(),
                diff_url_rel_path: "p/g0.krpdiff".into(),
                diff_md5: String::new(),
                diff_size: 0,
                src_files: vec![],
                dst_files: vec![KuroFilePlan {
                    dest: "a.pak".into(),
                    md5: String::new(),
                    size: 1,
                }],
            }],
            direct_files: vec![DirectFileEntry {
                dest: "b.exe".into(),
                url_rel_path: "f/b.exe".into(),
                source_offset: None,
                md5: String::new(),
                size: 1,
            }],
            delete_files: vec!["old.txt".into()],
        }],
        fallback_files: vec![DirectFileEntry {
            dest: "c.pak".into(),
            url_rel_path: "f/c.pak".into(),
            source_offset: None,
            md5: String::new(),
            size: 1,
        }],
    });
    let paths = release_paths(rel);
    assert_eq!(paths, vec!["a.pak", "b.exe", "c.pak"]);
}
