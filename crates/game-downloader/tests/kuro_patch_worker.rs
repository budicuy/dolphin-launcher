use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use dolphin_game_cdn::{
    DirectFileEntry, KuroPatchGroup, KuroPatchPack, KuroPatchRelease, kuro::KuroFilePlan,
};
use dolphin_game_downloader::{
    DolphinManagedManifest, DownloadJobOutcome, DownloadPlan, GameDownloadMode,
    PersistedDownloadState, kuro_patch_worker::KURO_PATCH_STAGING_DIR_NAME,
    load_incomplete_download_states, load_managed_manifest, run_game_download_job,
    save_managed_manifest,
};
use dolphin_queue_engine::JobControl;
use md5::{Digest, Md5};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn md5_hex(data: &[u8]) -> String {
    hex::encode(Md5::digest(data))
}

fn fixture_bytes(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("hdiffpatch")
        .join("tests")
        .join("fixtures")
        .join(name);
    std::fs::read(p).expect("fixture exists")
}

fn file_plan(dest: &str, bytes: &[u8]) -> KuroFilePlan {
    KuroFilePlan {
        dest: dest.to_string(),
        md5: md5_hex(bytes),
        size: bytes.len() as u64,
    }
}

fn mod_old() -> Vec<u8> {
    b"hello old world\n".repeat(64)
}
fn mod_new() -> Vec<u8> {
    b"hello new world!\n".repeat(64)
}
fn merge_p1() -> Vec<u8> {
    let mut v = b"HEADER-1:".to_vec();
    v.extend(std::iter::repeat_n(b'A', 512));
    v
}
fn merge_p2() -> Vec<u8> {
    let mut v = b"HEADER-2:".to_vec();
    v.extend(std::iter::repeat_n(b'B', 512));
    v
}
fn merge_new() -> Vec<u8> {
    let mut v = b"MERGED-V2:".to_vec();
    v.extend(std::iter::repeat_n(b'A', 512));
    v.push(b'|');
    v.extend(std::iter::repeat_n(b'B', 512));
    v.extend_from_slice(b":END");
    v
}
fn ren_old() -> Vec<u8> {
    b"OPTION-PACK-PAYLOAD-380-".repeat(40)
}
fn ren_new() -> Vec<u8> {
    b"OPTION-PACK-PAYLOAD-400-".repeat(42)
}
fn empty_a() -> Vec<u8> {
    b"brand new file alpha\n".repeat(32)
}
fn empty_b() -> Vec<u8> {
    b"brand new file beta\n".repeat(32)
}

async fn start_server(
    routes: HashMap<String, (u16, Vec<u8>)>,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let hits = Arc::new(Mutex::new(Vec::new()));
    let hits_c = Arc::clone(&hits);
    let routes = Arc::new(routes);
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let routes = Arc::clone(&routes);
            let hits_c = Arc::clone(&hits_c);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                let range_start: Option<usize> = req.lines().find_map(|l| {
                    let lower = l.to_ascii_lowercase();
                    if lower.starts_with("range: bytes=") {
                        let rest = lower.trim_start_matches("range: bytes=");
                        rest.split('-').next().and_then(|s| s.parse::<usize>().ok())
                    } else {
                        None
                    }
                });
                hits_c.lock().unwrap().push(path.clone());
                if let Some((status, body)) = routes.get(&path) {
                    if *status == 200
                        && let Some(start) = range_start
                        && start < body.len()
                    {
                        let slice = &body[start..];
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                            slice.len(),
                            start,
                            body.len() - 1,
                            body.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(slice).await;
                    } else {
                        let hdr = format!(
                            "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(body).await;
                    }
                } else {
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        )
                        .await;
                }
            });
        }
    });
    (base, hits, srv)
}

#[tokio::test]
async fn kuro_patch_full_update_modify_merge_rename_empty_src_non_krp_and_delete() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    let ren_src = "Client/Saved/Resources/3.8.0/Option_Pack_Test/pakchunk50.pak";
    let ren_dst = "Client/Saved/Resources/4.0.0/Option_Pack_Test/pakchunk50.pak";

    std::fs::create_dir_all(install_dir.join(ren_src).parent().unwrap()).unwrap();
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();
    std::fs::write(install_dir.join("part1.bin"), merge_p1()).unwrap();
    std::fs::write(install_dir.join("part2.bin"), merge_p2()).unwrap();
    std::fs::write(install_dir.join(ren_src), ren_old()).unwrap();
    std::fs::write(install_dir.join("legacy.txt"), b"remove-me").unwrap();
    std::fs::write(install_dir.join("obsolete_manifest.txt"), b"old-managed").unwrap();

    save_managed_manifest(
        &install_dir,
        &DolphinManagedManifest {
            game_id: "wuwa".into(),
            version: "3.8.0".into(),
            selected_components: vec![],
            managed_files: vec![
                "a.bin".into(),
                "part1.bin".into(),
                "part2.bin".into(),
                ren_src.into(),
                "obsolete_manifest.txt".into(),
            ],
            file_sizes: HashMap::new(),
        },
    )
    .unwrap();

    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let d_merge = fixture_bytes("merge_2to1.krpdiff");
    let d_ren = fixture_bytes("rename_dir.krpdiff");
    let d_empty = fixture_bytes("empty_src.krpdiff");
    let non_krp = b"direct-non-krp-file".to_vec();

    let mut routes = HashMap::new();
    routes.insert("/patch/g_mod.krpdiff".into(), (200, d_mod.clone()));
    routes.insert("/patch/g_merge.krpdiff".into(), (200, d_merge.clone()));
    routes.insert("/patch/g_ren.krpdiff".into(), (200, d_ren.clone()));
    routes.insert("/patch/g_empty.krpdiff".into(), (200, d_empty.clone()));
    routes.insert("/full/extra.bin".into(), (200, non_krp.clone()));
    let (base, _hits, srv) = start_server(routes).await;

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: (d_mod.len() + d_merge.len() + d_ren.len() + d_empty.len() + non_krp.len()) as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![
                KuroPatchGroup {
                    group_id: "common:g_mod.krpdiff".into(),
                    diff_dest: "g_mod.krpdiff".into(),
                    diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                    diff_md5: md5_hex(&d_mod),
                    diff_size: d_mod.len() as u64,
                    src_files: vec![file_plan("a.bin", &mod_old())],
                    dst_files: vec![file_plan("a.bin", &mod_new())],
                },
                KuroPatchGroup {
                    group_id: "common:g_merge.krpdiff".into(),
                    diff_dest: "g_merge.krpdiff".into(),
                    diff_url_rel_path: "patch/g_merge.krpdiff".into(),
                    diff_md5: md5_hex(&d_merge),
                    diff_size: d_merge.len() as u64,
                    src_files: vec![
                        file_plan("part1.bin", &merge_p1()),
                        file_plan("part2.bin", &merge_p2()),
                    ],
                    dst_files: vec![file_plan("merged.bin", &merge_new())],
                },
                KuroPatchGroup {
                    group_id: "common:g_ren.krpdiff".into(),
                    diff_dest: "g_ren.krpdiff".into(),
                    diff_url_rel_path: "patch/g_ren.krpdiff".into(),
                    diff_md5: md5_hex(&d_ren),
                    diff_size: d_ren.len() as u64,
                    src_files: vec![file_plan(ren_src, &ren_old())],
                    dst_files: vec![file_plan(ren_dst, &ren_new())],
                },
                KuroPatchGroup {
                    group_id: "common:g_empty.krpdiff".into(),
                    diff_dest: "g_empty.krpdiff".into(),
                    diff_url_rel_path: "patch/g_empty.krpdiff".into(),
                    diff_md5: md5_hex(&d_empty),
                    diff_size: d_empty.len() as u64,
                    src_files: vec![],
                    dst_files: vec![
                        file_plan("new_dir/created_a.bin", &empty_a()),
                        file_plan("new_dir/created_b.bin", &empty_b()),
                    ],
                },
            ],
            direct_files: vec![DirectFileEntry {
                dest: "extra.bin".into(),
                url_rel_path: "full/extra.bin".into(),
                source_offset: None,
                md5: md5_hex(&non_krp),
                size: non_krp.len() as u64,
            }],
            delete_files: vec!["legacy.txt".into(), "part1.bin".into(), "part2.bin".into(), ren_src.into()],
        }],
        fallback_files: vec![],
    });

    let ctrl = Arc::new(JobControl::default());
    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-wuwa",
        "wuwa",
        &[],
        &install_dir,
        "job-1",
        2,
        0,
        ctrl,
        |_| {},
    )
    .await
    .unwrap();
    srv.abort();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { ref version, .. } if version == "4.0.0"));
    assert_eq!(std::fs::read(install_dir.join("a.bin")).unwrap(), mod_new());
    assert_eq!(std::fs::read(install_dir.join("merged.bin")).unwrap(), merge_new());
    assert_eq!(std::fs::read(install_dir.join(ren_dst)).unwrap(), ren_new());
    assert_eq!(std::fs::read(install_dir.join("new_dir/created_a.bin")).unwrap(), empty_a());
    assert_eq!(std::fs::read(install_dir.join("new_dir/created_b.bin")).unwrap(), empty_b());
    assert_eq!(std::fs::read(install_dir.join("extra.bin")).unwrap(), non_krp);
    assert!(!install_dir.join("legacy.txt").exists());
    assert!(!install_dir.join("obsolete_manifest.txt").exists());
    assert!(!install_dir.join(ren_src).exists());
    assert!(!install_dir.join("Client/Saved/Resources/3.8.0").exists());
    assert!(install_dir.exists());
    assert!(!install_dir.join(KURO_PATCH_STAGING_DIR_NAME).exists());

    let manifest = load_managed_manifest(&install_dir).unwrap();
    assert_eq!(manifest.version, "4.0.0");
    let mf: HashSet<_> = manifest.managed_files.iter().map(String::as_str).collect();
    for expected in [
        "a.bin",
        "merged.bin",
        ren_dst,
        "new_dir/created_a.bin",
        "new_dir/created_b.bin",
        "extra.bin",
    ] {
        assert!(mf.contains(expected), "missing {expected} in manifest {mf:?}");
    }
}

#[tokio::test]
async fn kuro_patch_skips_group_already_at_target_md5() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::write(install_dir.join("a.bin"), mod_new()).unwrap();

    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let (base, hits, srv) = start_server(HashMap::new()).await;

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: d_mod.len() as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![KuroPatchGroup {
                group_id: "common:g_mod.krpdiff".into(),
                diff_dest: "g_mod.krpdiff".into(),
                diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                diff_md5: md5_hex(&d_mod),
                diff_size: d_mod.len() as u64,
                src_files: vec![file_plan("a.bin", &mod_old())],
                dst_files: vec![file_plan("a.bin", &mod_new())],
            }],
            direct_files: vec![],
            delete_files: vec![],
        }],
        fallback_files: vec![],
    });

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-skip",
        "wuwa",
        &[],
        &install_dir,
        "job-skip",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();
    srv.abort();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert!(hits.lock().unwrap().is_empty(), "expected zero HTTP requests");
}

#[tokio::test]
async fn kuro_patch_partial_dst_does_not_skip_empty_src_group() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(install_dir.join("new_dir")).unwrap();
    std::fs::write(install_dir.join("new_dir/created_a.bin"), empty_a()).unwrap();

    let d_empty = fixture_bytes("empty_src.krpdiff");
    let (base, hits, srv) = start_server(HashMap::from([(
        "/patch/g_empty.krpdiff".into(),
        (200, d_empty.clone()),
    )]))
    .await;

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "7.0.0".into(),
        from_version: "4.9.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: d_empty.len() as u64,
        packs: vec![KuroPatchPack {
            pack_id: "default".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![KuroPatchGroup {
                group_id: "default:g_empty.krpdiff".into(),
                diff_dest: "g_empty.krpdiff".into(),
                diff_url_rel_path: "patch/g_empty.krpdiff".into(),
                diff_md5: md5_hex(&d_empty),
                diff_size: d_empty.len() as u64,
                src_files: vec![],
                dst_files: vec![
                    file_plan("new_dir/created_a.bin", &empty_a()),
                    file_plan("new_dir/created_b.bin", &empty_b()),
                ],
            }],
            direct_files: vec![],
            delete_files: vec![],
        }],
        fallback_files: vec![],
    });

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-pgr",
        "pgr",
        &[],
        &install_dir,
        "job-pgr",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();
    srv.abort();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_dir.join("new_dir/created_b.bin")).unwrap(), empty_b());
    assert!(hits.lock().unwrap().iter().any(|p| p == "/patch/g_empty.krpdiff"));
}

#[tokio::test]
async fn kuro_patch_per_group_fallback_on_corrupt_src() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(&install_dir).unwrap();
    // Group A (modify) healthy; Group B (merge) has corrupt part1.bin
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();
    std::fs::write(install_dir.join("part1.bin"), b"CORRUPTED").unwrap();
    std::fs::write(install_dir.join("part2.bin"), merge_p2()).unwrap();

    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let d_merge = fixture_bytes("merge_2to1.krpdiff");
    let (base, hits, srv) = start_server(HashMap::from([
        ("/patch/g_mod.krpdiff".into(), (200, d_mod.clone())),
        ("/patch/g_merge.krpdiff".into(), (200, d_merge.clone())),
        ("/full/merged.bin".into(), (200, merge_new())),
    ]))
    .await;

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: (d_mod.len() + d_merge.len()) as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![
                KuroPatchGroup {
                    group_id: "common:g_mod.krpdiff".into(),
                    diff_dest: "g_mod.krpdiff".into(),
                    diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                    diff_md5: md5_hex(&d_mod),
                    diff_size: d_mod.len() as u64,
                    src_files: vec![file_plan("a.bin", &mod_old())],
                    dst_files: vec![file_plan("a.bin", &mod_new())],
                },
                KuroPatchGroup {
                    group_id: "common:g_merge.krpdiff".into(),
                    diff_dest: "g_merge.krpdiff".into(),
                    diff_url_rel_path: "patch/g_merge.krpdiff".into(),
                    diff_md5: md5_hex(&d_merge),
                    diff_size: d_merge.len() as u64,
                    src_files: vec![
                        file_plan("part1.bin", &merge_p1()),
                        file_plan("part2.bin", &merge_p2()),
                    ],
                    dst_files: vec![file_plan("merged.bin", &merge_new())],
                },
            ],
            direct_files: vec![],
            delete_files: vec![],
        }],
        fallback_files: vec![],
    });

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-fb",
        "wuwa",
        &[],
        &install_dir,
        "job-fb",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();
    srv.abort();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_dir.join("a.bin")).unwrap(), mod_new());
    assert_eq!(std::fs::read(install_dir.join("merged.bin")).unwrap(), merge_new());
    let h = hits.lock().unwrap();
    assert!(h.iter().any(|p| p == "/patch/g_mod.krpdiff"));
    assert!(!h.iter().any(|p| p == "/full/a.bin"));
    assert!(!h.iter().any(|p| p == "/patch/g_merge.krpdiff"));
    assert!(h.iter().any(|p| p == "/full/merged.bin"));
}

#[tokio::test]
async fn kuro_patch_per_group_fallback_on_hpatch_failure() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();

    // Valid MD5 for download, but invalid HDiffPatch payload so apply_dir_patch fails
    let bogus_diff = b"NOT-A-VALID-HDIFF19-STREAM".to_vec();
    let (base, hits, srv) = start_server(HashMap::from([
        ("/patch/g_bad.krpdiff".into(), (200, bogus_diff.clone())),
        ("/full/a.bin".into(), (200, mod_new())),
    ]))
    .await;

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: bogus_diff.len() as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![KuroPatchGroup {
                group_id: "common:g_bad.krpdiff".into(),
                diff_dest: "g_bad.krpdiff".into(),
                diff_url_rel_path: "patch/g_bad.krpdiff".into(),
                diff_md5: md5_hex(&bogus_diff),
                diff_size: bogus_diff.len() as u64,
                src_files: vec![file_plan("a.bin", &mod_old())],
                dst_files: vec![file_plan("a.bin", &mod_new())],
            }],
            direct_files: vec![],
            delete_files: vec![],
        }],
        fallback_files: vec![],
    });

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-hpfail",
        "wuwa",
        &[],
        &install_dir,
        "job-hpfail",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();
    srv.abort();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_dir.join("a.bin")).unwrap(), mod_new());
    let h = hits.lock().unwrap();
    assert!(h.iter().any(|p| p == "/patch/g_bad.krpdiff"));
    assert!(h.iter().any(|p| p == "/full/a.bin"));
}

#[tokio::test]
async fn kuro_patch_corrupt_krpdiff_triggers_cdn_failover_and_replaces_oversized_hxpart() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();

    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let part_path = install_dir
        .join(KURO_PATCH_STAGING_DIR_NAME)
        .join("common_0_g_mod.krpdiff.hxpart");
    std::fs::create_dir_all(part_path.parent().unwrap()).unwrap();
    std::fs::write(&part_path, vec![0xAA; d_mod.len() + 10]).unwrap();

    let (bad_base, _h1, srv1) = start_server(HashMap::from([(
        "/patch/g_mod.krpdiff".into(),
        (200, vec![0xBB; d_mod.len()]),
    )]))
    .await;
    let (good_base, _h2, srv2) = start_server(HashMap::from([(
        "/patch/g_mod.krpdiff".into(),
        (200, d_mod.clone()),
    )]))
    .await;

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![bad_base, good_base],
        total_download_bytes: d_mod.len() as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![KuroPatchGroup {
                group_id: "common:g_mod.krpdiff".into(),
                diff_dest: "g_mod.krpdiff".into(),
                diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                diff_md5: md5_hex(&d_mod),
                diff_size: d_mod.len() as u64,
                src_files: vec![file_plan("a.bin", &mod_old())],
                dst_files: vec![file_plan("a.bin", &mod_new())],
            }],
            direct_files: vec![],
            delete_files: vec![],
        }],
        fallback_files: vec![],
    });

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-cdn",
        "wuwa",
        &[],
        &install_dir,
        "job-cdn",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();
    srv1.abort();
    srv2.abort();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_dir.join("a.bin")).unwrap(), mod_new());
    assert!(!part_path.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn kuro_patch_delete_files_protects_dst_rejects_traversal_and_symlink_and_normalizes() {
    let tmp = tempdir().unwrap();
    let outside = tmp.path().join("outside_secret.txt");
    std::fs::write(&outside, b"KEEP-ME").unwrap();

    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(install_dir.join("dir")).unwrap();
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();
    std::fs::write(install_dir.join("dir/target.bin"), b"keep-target").unwrap();
    std::fs::write(install_dir.join("obsolete.bin"), b"delete-me").unwrap();
    std::os::unix::fs::symlink(&outside, install_dir.join("escape_link")).unwrap();

    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let (base, _h, srv) = start_server(HashMap::from([
        ("/patch/g_mod.krpdiff".into(), (200, d_mod.clone())),
        ("/full/dir/target.bin".into(), (200, b"keep-target".to_vec())),
    ]))
    .await;

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: d_mod.len() as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![KuroPatchGroup {
                group_id: "common:g_mod.krpdiff".into(),
                diff_dest: "g_mod.krpdiff".into(),
                diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                diff_md5: md5_hex(&d_mod),
                diff_size: d_mod.len() as u64,
                src_files: vec![file_plan("a.bin", &mod_old())],
                dst_files: vec![file_plan("a.bin", &mod_new())],
            }],
            direct_files: vec![DirectFileEntry {
                dest: "dir/target.bin".into(),
                url_rel_path: "full/dir/target.bin".into(),
                source_offset: None,
                md5: md5_hex(b"keep-target"),
                size: 11,
            }],
            delete_files: vec![
                "".into(),
                ".".into(),
                "/dir/target.bin".into(),
                "dir/target.bin".into(),
                "../outside_secret.txt".into(),
                "escape_link".into(),
                "obsolete.bin".into(),
                "obsolete.bin".into(),
            ],
        }],
        fallback_files: vec![],
    });

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-del",
        "wuwa",
        &[],
        &install_dir,
        "job-del",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();
    srv.abort();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert!(install_dir.join("dir/target.bin").exists());
    assert!(outside.exists());
    assert_eq!(std::fs::read(&outside).unwrap(), b"KEEP-ME");
    assert!(!install_dir.join("obsolete.bin").exists());
}

#[tokio::test]
async fn kuro_patch_stale_completed_keys_reverified_on_disk() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::create_dir_all(&state_dir).unwrap();
    // Target a.bin is missing on disk, even though persisted state claims group is done!
    let stale_state = PersistedDownloadState {
        install_id: "inst-stale".into(),
        game_id: "wuwa".into(),
        install_dir: install_dir.clone(),
        target_version: "4.0.0".into(),
        mode: GameDownloadMode::Update,
        selected_components: vec![],
        completed_keys: HashSet::from(["common:g_mod.krpdiff".to_string()]),
        created_files: vec![],
        part_files: HashSet::new(),
        temp_dirs: vec![],
        verified_files: HashMap::new(),
    };
    std::fs::write(
        state_dir.join("inst-stale.json"),
        serde_json::to_vec(&stale_state).unwrap(),
    )
    .unwrap();

    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let (base, _h, srv) = start_server(HashMap::from([(
        "/full/a.bin".into(),
        (200, mod_new()),
    )]))
    .await;

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: d_mod.len() as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![KuroPatchGroup {
                group_id: "common:g_mod.krpdiff".into(),
                diff_dest: "g_mod.krpdiff".into(),
                diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                diff_md5: md5_hex(&d_mod),
                diff_size: d_mod.len() as u64,
                src_files: vec![file_plan("a.bin", &mod_old())],
                dst_files: vec![file_plan("a.bin", &mod_new())],
            }],
            direct_files: vec![],
            delete_files: vec![],
        }],
        fallback_files: vec![],
    });

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-stale",
        "wuwa",
        &[],
        &install_dir,
        "job-stale",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();
    srv.abort();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_dir.join("a.bin")).unwrap(), mod_new());
}

#[tokio::test]
async fn kuro_patch_pause_resume_preserves_staging_and_cancel_keeps_committed_files() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();
    std::fs::write(install_dir.join("part1.bin"), merge_p1()).unwrap();
    std::fs::write(install_dir.join("part2.bin"), merge_p2()).unwrap();

    let staging_part = install_dir
        .join(KURO_PATCH_STAGING_DIR_NAME)
        .join("krp/common/g_merge.krpdiff.hxpart");
    std::fs::create_dir_all(staging_part.parent().unwrap()).unwrap();
    std::fs::write(&staging_part, b"partial-bytes").unwrap();

    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let d_merge = fixture_bytes("merge_2to1.krpdiff");
    let (base, _h, srv) = start_server(HashMap::from([
        ("/patch/g_mod.krpdiff".into(), (200, d_mod.clone())),
        ("/patch/g_merge.krpdiff".into(), (200, d_merge.clone())),
    ]))
    .await;

    let release = KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: (d_mod.len() + d_merge.len()) as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![
                KuroPatchGroup {
                    group_id: "common:g_mod.krpdiff".into(),
                    diff_dest: "g_mod.krpdiff".into(),
                    diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                    diff_md5: md5_hex(&d_mod),
                    diff_size: d_mod.len() as u64,
                    src_files: vec![file_plan("a.bin", &mod_old())],
                    dst_files: vec![file_plan("a.bin", &mod_new())],
                },
                KuroPatchGroup {
                    group_id: "common:g_merge.krpdiff".into(),
                    diff_dest: "g_merge.krpdiff".into(),
                    diff_url_rel_path: "patch/g_merge.krpdiff".into(),
                    diff_md5: md5_hex(&d_merge),
                    diff_size: d_merge.len() as u64,
                    src_files: vec![
                        file_plan("part1.bin", &merge_p1()),
                        file_plan("part2.bin", &merge_p2()),
                    ],
                    dst_files: vec![file_plan("merged.bin", &merge_new())],
                },
            ],
            direct_files: vec![],
            delete_files: vec![],
        }],
        fallback_files: vec![],
    };

    // Pause before starting execution preserves staging & state
    let ctrl_pause = Arc::new(JobControl::default());
    ctrl_pause.set_paused(true);
    let paused = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        DownloadPlan::KuroPatch(release.clone()),
        GameDownloadMode::Update,
        "inst-pc",
        "wuwa",
        &[],
        &install_dir,
        "job-pc",
        2,
        0,
        ctrl_pause,
        |_| {},
    )
    .await
    .unwrap();
    assert!(matches!(paused, DownloadJobOutcome::Paused));
    assert!(staging_part.exists());
    assert!(!load_incomplete_download_states(&state_dir).is_empty());

    // Simulate group 1 already committed, then cancel -> staging removed, committed & src preserved
    std::fs::write(install_dir.join("a.bin"), mod_new()).unwrap();
    let ctrl_cancel = Arc::new(JobControl::default());
    ctrl_cancel.cancel();
    let cancelled = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        DownloadPlan::KuroPatch(release),
        GameDownloadMode::Update,
        "inst-pc",
        "wuwa",
        &[],
        &install_dir,
        "job-pc",
        2,
        0,
        ctrl_cancel,
        |_| {},
    )
    .await
    .unwrap();
    srv.abort();

    assert!(matches!(cancelled, DownloadJobOutcome::Cancelled));
    assert!(!install_dir.join(KURO_PATCH_STAGING_DIR_NAME).exists());
    assert_eq!(std::fs::read(install_dir.join("a.bin")).unwrap(), mod_new());
    assert_eq!(std::fs::read(install_dir.join("part1.bin")).unwrap(), merge_p1());
    assert!(load_incomplete_download_states(&state_dir).is_empty());
}

#[tokio::test]
async fn kuro_patch_fatal_error_skips_delete_files_and_preserves_src() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::write(install_dir.join("part1.bin"), b"corrupt-src").unwrap();
    std::fs::write(install_dir.join("part2.bin"), merge_p2()).unwrap();
    std::fs::write(install_dir.join("legacy.txt"), b"must-survive").unwrap();

    save_managed_manifest(
        &install_dir,
        &DolphinManagedManifest {
            game_id: "wuwa".into(),
            version: "3.8.0".into(),
            selected_components: vec![],
            managed_files: vec!["part1.bin".into(), "part2.bin".into()],
            file_sizes: HashMap::new(),
        },
    )
    .unwrap();

    let d_merge = fixture_bytes("merge_2to1.krpdiff");
    let (base, _h, srv) = start_server(HashMap::new()).await; // 404 on fallback

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: d_merge.len() as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![KuroPatchGroup {
                group_id: "common:g_merge.krpdiff".into(),
                diff_dest: "g_merge.krpdiff".into(),
                diff_url_rel_path: "patch/g_merge.krpdiff".into(),
                diff_md5: md5_hex(&d_merge),
                diff_size: d_merge.len() as u64,
                src_files: vec![
                    file_plan("part1.bin", &merge_p1()),
                    file_plan("part2.bin", &merge_p2()),
                ],
                dst_files: vec![file_plan("merged.bin", &merge_new())],
            }],
            direct_files: vec![],
            delete_files: vec!["legacy.txt".into()],
        }],
        fallback_files: vec![],
    });

    let err = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-err",
        "wuwa",
        &[],
        &install_dir,
        "job-err",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .expect_err("all CDNs 404 must fail job");
    srv.abort();

    let _ = err;
    assert!(install_dir.join("legacy.txt").exists());
    assert_eq!(std::fs::read(install_dir.join("part2.bin")).unwrap(), merge_p2());
    assert_eq!(load_managed_manifest(&install_dir).unwrap().version, "3.8.0");
}

#[cfg(unix)]
#[tokio::test]
async fn kuro_patch_rejects_parent_symlink_escape_on_dst_commit() {
    let tmp = tempdir().unwrap();
    let outside_dir = tmp.path().join("outside_dir");
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::write(outside_dir.join("created_a.bin"), b"KEEP-OUTSIDE").unwrap();

    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(&install_dir).unwrap();
    std::os::unix::fs::symlink(&outside_dir, install_dir.join("new_dir")).unwrap();

    let d_empty = fixture_bytes("empty_src.krpdiff");
    let (base, _h, srv) = start_server(HashMap::from([(
        "/patch/g_empty.krpdiff".into(),
        (200, d_empty.clone()),
    )]))
    .await;

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: d_empty.len() as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![KuroPatchGroup {
                group_id: "common:g_empty.krpdiff".into(),
                diff_dest: "g_empty.krpdiff".into(),
                diff_url_rel_path: "patch/g_empty.krpdiff".into(),
                diff_md5: md5_hex(&d_empty),
                diff_size: d_empty.len() as u64,
                src_files: vec![],
                dst_files: vec![
                    file_plan("new_dir/created_a.bin", &empty_a()),
                    file_plan("new_dir/created_b.bin", &empty_b()),
                ],
            }],
            direct_files: vec![],
            delete_files: vec![],
        }],
        fallback_files: vec![],
    });

    let err = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-symdst",
        "wuwa",
        &[],
        &install_dir,
        "job-symdst",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .expect_err("parent symlink escape on dst must fail");
    srv.abort();
    let _ = err;
    assert_eq!(
        std::fs::read(outside_dir.join("created_a.bin")).unwrap(),
        b"KEEP-OUTSIDE"
    );
    assert!(!outside_dir.join("created_b.bin").exists());
}

#[tokio::test]
async fn kuro_patch_prev_manifest_dot_slash_does_not_delete_new_target() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(install_dir.join("dir")).unwrap();
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();
    std::fs::write(install_dir.join("dir/target.bin"), b"keep-target").unwrap();

    save_managed_manifest(
        &install_dir,
        &DolphinManagedManifest {
            game_id: "wuwa".into(),
            version: "3.8.0".into(),
            selected_components: vec![],
            managed_files: vec!["./dir/target.bin".into(), "./a.bin".into()],
            file_sizes: HashMap::new(),
        },
    )
    .unwrap();

    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let (base, _h, srv) = start_server(HashMap::from([(
        "/patch/g_mod.krpdiff".into(),
        (200, d_mod.clone()),
    )]))
    .await;

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: d_mod.len() as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![KuroPatchGroup {
                group_id: "common:g_mod.krpdiff".into(),
                diff_dest: "g_mod.krpdiff".into(),
                diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                diff_md5: md5_hex(&d_mod),
                diff_size: d_mod.len() as u64,
                src_files: vec![file_plan("a.bin", &mod_old())],
                dst_files: vec![file_plan("a.bin", &mod_new())],
            }],
            direct_files: vec![DirectFileEntry {
                dest: "dir/target.bin".into(),
                url_rel_path: "full/dir/target.bin".into(),
                source_offset: None,
                md5: md5_hex(b"keep-target"),
                size: 11,
            }],
            delete_files: vec![],
        }],
        fallback_files: vec![],
    });

    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-dotslash",
        "wuwa",
        &[],
        &install_dir,
        "job-dotslash",
        2,
        0,
        Arc::new(JobControl::default()),
        |_| {},
    )
    .await
    .unwrap();
    srv.abort();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_dir.join("dir/target.bin")).unwrap(), b"keep-target");
    assert_eq!(std::fs::read(install_dir.join("a.bin")).unwrap(), mod_new());
}

#[tokio::test]
async fn kuro_patch_phase1_verify_does_not_double_count_dst_and_src_or_grow_total() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    let ren_src = "Client/Saved/Resources/3.8.0/Option_Pack_Test/pakchunk50.pak";
    let ren_dst = "Client/Saved/Resources/4.0.0/Option_Pack_Test/pakchunk50.pak";

    // Only srcFiles exist on disk (dstFiles do not exist yet, just like WuWa 3.8.0 -> 4.0.0)
    std::fs::create_dir_all(install_dir.join(ren_src).parent().unwrap()).unwrap();
    let old_bytes = ren_old();
    std::fs::write(install_dir.join(ren_src), &old_bytes).unwrap();
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();

    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let d_ren = fixture_bytes("rename_dir.krpdiff");
    let non_krp = b"direct-non-krp-file".to_vec();
    let (base, _h, srv) = start_server(HashMap::from([
        ("/patch/g_mod.krpdiff".into(), (200, d_mod.clone())),
        ("/patch/g_ren.krpdiff".into(), (200, d_ren.clone())),
        ("/full/extra.bin".into(), (200, non_krp.clone())),
    ]))
    .await;

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: (d_mod.len() + d_ren.len() + non_krp.len()) as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![
                KuroPatchGroup {
                    group_id: "common:g_mod.krpdiff".into(),
                    diff_dest: "g_mod.krpdiff".into(),
                    diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                    diff_md5: md5_hex(&d_mod),
                    diff_size: d_mod.len() as u64,
                    src_files: vec![file_plan("a.bin", &mod_old())],
                    dst_files: vec![file_plan("a.bin", &mod_new())],
                },
                KuroPatchGroup {
                    group_id: "common:g_ren.krpdiff".into(),
                    diff_dest: "g_ren.krpdiff".into(),
                    diff_url_rel_path: "patch/g_ren.krpdiff".into(),
                    diff_md5: md5_hex(&d_ren),
                    diff_size: d_ren.len() as u64,
                    src_files: vec![file_plan(ren_src, &old_bytes)],
                    dst_files: vec![file_plan(ren_dst, &ren_new())],
                },
            ],
            direct_files: vec![DirectFileEntry {
                dest: "extra.bin".into(),
                url_rel_path: "full/extra.bin".into(),
                source_offset: None,
                md5: md5_hex(&non_krp),
                size: non_krp.len() as u64,
            }],
            delete_files: vec![],
        }],
        fallback_files: vec![],
    });

    let verify_totals = Arc::new(Mutex::new(Vec::<u64>::new()));
    let verify_totals_c = Arc::clone(&verify_totals);
    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-p1cnt",
        "wuwa",
        &[],
        &install_dir,
        "job-p1cnt",
        2,
        0,
        Arc::new(JobControl::default()),
        move |ev| {
            if let dolphin_domain::BackendEvent::JobProgress(sample) = ev
                && sample.phase.as_deref() == Some("Verifying local files")
            {
                verify_totals_c.lock().unwrap().push(sample.total_bytes);
            }
        },
    )
    .await
    .unwrap();
    srv.abort();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    let expected_on_disk = (mod_old().len() + old_bytes.len()) as u64;
    let totals = verify_totals.lock().unwrap();
    assert!(!totals.is_empty(), "expected Phase 1 progress events");
    for &t in totals.iter() {
        assert_eq!(
            t, expected_on_disk,
            "Phase 1 total must equal exact on-disk bytes to hash ({expected_on_disk}), got {t} (events: {totals:?})"
        );
    }
}

#[tokio::test]
async fn kuro_patch_phase1_persists_fingerprints_and_skips_rehash_on_resume() {
    use dolphin_game_downloader::kuro_patch_worker::{KuroPatchOptions, run_kuro_patch_job_for_test};

    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();

    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let make_release = |base: String| KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: d_mod.len() as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![KuroPatchGroup {
                group_id: "common:g_mod.krpdiff".into(),
                diff_dest: "g_mod.krpdiff".into(),
                diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                diff_md5: md5_hex(&d_mod),
                diff_size: d_mod.len() as u64,
                src_files: vec![file_plan("a.bin", &mod_old())],
                dst_files: vec![file_plan("a.bin", &mod_new())],
            }],
            direct_files: vec![],
            delete_files: vec![],
        }],
        fallback_files: vec![],
    };

    // Run 1: server returns 404 for both patch & full, so Phase 1 persists verified_files
    // and the job fails in deferred fallback leaving the state JSON on disk.
    let (bad_base, _h1, srv1) = start_server(HashMap::new()).await;
    let verify_events_run1 = Arc::new(Mutex::new(Vec::<u64>::new()));
    let v1_c = Arc::clone(&verify_events_run1);
    let err1 = run_kuro_patch_job_for_test(
        &reqwest::Client::new(),
        &install_dir,
        &state_dir,
        &make_release(bad_base),
        "inst-fp",
        "wuwa",
        "job-fp-1",
        2,
        Arc::new(JobControl::default()),
        KuroPatchOptions::default(),
        move |ev| {
            if let dolphin_domain::BackendEvent::JobProgress(s) = ev
                && s.phase.as_deref() == Some("Verifying local files")
            {
                v1_c.lock().unwrap().push(s.bytes_downloaded);
            }
        },
    )
    .await;
    srv1.abort();
    assert!(err1.is_err(), "run 1 should fail with 404");
    assert!(
        !verify_events_run1.lock().unwrap().is_empty(),
        "run 1 must hash a.bin during Phase 1"
    );

    let saved = load_incomplete_download_states(&state_dir);
    assert_eq!(saved.len(), 1);
    assert!(
        saved[0].verified_files.contains_key("a.bin"),
        "Phase 1 must persist verified fingerprint for a.bin"
    );

    // Run 2: same unchanged file + persisted state -> cache hit, zero Phase 1 verify events.
    let (good_base, _h2, srv2) = start_server(HashMap::from([(
        "/patch/g_mod.krpdiff".into(),
        (200, d_mod.clone()),
    )]))
    .await;
    let verify_events_run2 = Arc::new(Mutex::new(Vec::<u64>::new()));
    let v2_c = Arc::clone(&verify_events_run2);
    let res2 = run_kuro_patch_job_for_test(
        &reqwest::Client::new(),
        &install_dir,
        &state_dir,
        &make_release(good_base),
        "inst-fp",
        "wuwa",
        "job-fp-2",
        2,
        Arc::new(JobControl::default()),
        KuroPatchOptions::default(),
        move |ev| {
            if let dolphin_domain::BackendEvent::JobProgress(s) = ev
                && s.phase.as_deref() == Some("Verifying local files")
            {
                v2_c.lock().unwrap().push(s.bytes_downloaded);
            }
        },
    )
    .await
    .unwrap();
    srv2.abort();
    assert!(res2.is_some());
    assert!(
        verify_events_run2.lock().unwrap().is_empty(),
        "run 2 must skip re-hashing unchanged cached file, got {:?}",
        verify_events_run2.lock().unwrap()
    );
    assert_eq!(std::fs::read(install_dir.join("a.bin")).unwrap(), mod_new());

    // Run 3: corrupt content + stale fingerprint entry -> invalidates cache and re-hashes.
    std::fs::write(install_dir.join("a.bin"), vec![0xEE; mod_old().len()]).unwrap();
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::write(
        state_dir.join("inst-fp3.json"),
        serde_json::to_vec(&PersistedDownloadState {
            install_id: "inst-fp3".into(),
            game_id: "wuwa".into(),
            install_dir: install_dir.clone(),
            target_version: "4.0.0".into(),
            mode: GameDownloadMode::Update,
            selected_components: vec![],
            completed_keys: HashSet::new(),
            created_files: vec![],
            part_files: HashSet::new(),
            temp_dirs: vec![],
            verified_files: saved[0].verified_files.clone(),
        })
        .unwrap(),
    )
    .unwrap();
    let (fb_base, fb_hits, srv3) = start_server(HashMap::from([(
        "/full/a.bin".into(),
        (200, mod_new()),
    )]))
    .await;
    let verify_events_run3 = Arc::new(Mutex::new(Vec::<u64>::new()));
    let v3_c = Arc::clone(&verify_events_run3);
    let res3 = run_kuro_patch_job_for_test(
        &reqwest::Client::new(),
        &install_dir,
        &state_dir,
        &make_release(fb_base),
        "inst-fp3",
        "wuwa",
        "job-fp-3",
        2,
        Arc::new(JobControl::default()),
        KuroPatchOptions::default(),
        move |ev| {
            if let dolphin_domain::BackendEvent::JobProgress(s) = ev
                && s.phase.as_deref() == Some("Verifying local files")
            {
                v3_c.lock().unwrap().push(s.bytes_downloaded);
            }
        },
    )
    .await
    .unwrap();
    srv3.abort();
    assert!(res3.is_some());
    assert!(
        !verify_events_run3.lock().unwrap().is_empty(),
        "run 3 must re-hash after content/mtime change"
    );
    assert!(fb_hits.lock().unwrap().iter().any(|p| p == "/full/a.bin"));
    assert_eq!(std::fs::read(install_dir.join("a.bin")).unwrap(), mod_new());
}

#[tokio::test]
async fn kuro_patch_phase2_uses_single_unified_total_without_per_group_resets() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    let ren_src = "Client/Saved/Resources/3.8.0/Option_Pack_Test/pakchunk50.pak";
    let ren_dst = "Client/Saved/Resources/4.0.0/Option_Pack_Test/pakchunk50.pak";
    std::fs::create_dir_all(install_dir.join(ren_src).parent().unwrap()).unwrap();
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();
    std::fs::write(install_dir.join(ren_src), ren_old()).unwrap();

    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let d_ren = fixture_bytes("rename_dir.krpdiff");
    let direct = b"direct-file-payload-123456".to_vec();
    let expected_total = (direct.len() + d_mod.len() + d_ren.len()) as u64;

    let (base, _h, srv) = start_server(HashMap::from([
        ("/full/direct.bin".into(), (200, direct.clone())),
        ("/patch/g_mod.krpdiff".into(), (200, d_mod.clone())),
        ("/patch/g_ren.krpdiff".into(), (200, d_ren.clone())),
    ]))
    .await;

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: expected_total,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![
                KuroPatchGroup {
                    group_id: "common:g_mod.krpdiff".into(),
                    diff_dest: "g_mod.krpdiff".into(),
                    diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                    diff_md5: md5_hex(&d_mod),
                    diff_size: d_mod.len() as u64,
                    src_files: vec![file_plan("a.bin", &mod_old())],
                    dst_files: vec![file_plan("a.bin", &mod_new())],
                },
                KuroPatchGroup {
                    group_id: "common:g_ren.krpdiff".into(),
                    diff_dest: "g_ren.krpdiff".into(),
                    diff_url_rel_path: "patch/g_ren.krpdiff".into(),
                    diff_md5: md5_hex(&d_ren),
                    diff_size: d_ren.len() as u64,
                    src_files: vec![file_plan(ren_src, &ren_old())],
                    dst_files: vec![file_plan(ren_dst, &ren_new())],
                },
            ],
            direct_files: vec![DirectFileEntry {
                dest: "direct.bin".into(),
                url_rel_path: "full/direct.bin".into(),
                source_offset: None,
                md5: md5_hex(&direct),
                size: direct.len() as u64,
            }],
            delete_files: vec![ren_src.into()],
        }],
        fallback_files: vec![],
    });

    let p2_samples = Arc::new(Mutex::new(Vec::<(u64, u64)>::new()));
    let p2_c = Arc::clone(&p2_samples);
    let outcome = run_game_download_job(
        reqwest::Client::new(),
        &state_dir,
        plan,
        GameDownloadMode::Update,
        "inst-uni",
        "wuwa",
        &[],
        &install_dir,
        "job-uni",
        2,
        0,
        Arc::new(JobControl::default()),
        move |ev| {
            if let dolphin_domain::BackendEvent::JobProgress(s) = ev
                && s.phase.as_deref() == Some("Downloading update")
            {
                p2_c.lock().unwrap().push((s.bytes_downloaded, s.total_bytes));
            }
        },
    )
    .await
    .unwrap();
    srv.abort();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    let samples = p2_samples.lock().unwrap();
    assert!(!samples.is_empty(), "expected Phase 2 progress events");
    let mut prev_done = 0u64;
    for &(done, total) in samples.iter() {
        assert_eq!(
            total, expected_total,
            "Phase 2 total must remain unified ({expected_total}), got {total} in {samples:?}"
        );
        assert!(
            done >= prev_done,
            "Phase 2 bytes_downloaded must be monotonically non-decreasing: {samples:?}"
        );
        prev_done = done;
    }
}

#[tokio::test]
async fn kuro_patch_reclaims_obsolete_src_files_immediately_and_protects_non_delete_and_shared_src() {
    use dolphin_game_downloader::kuro_patch_worker::{KuroPatchOptions, run_kuro_patch_job_for_test};
    use dolphin_hdiffpatch::apply_dir_patch;

    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    let ren_src = "Client/Saved/Resources/3.8.0/Option_Pack_Test/pakchunk50.pak";
    let ren_dst = "Client/Saved/Resources/4.0.0/Option_Pack_Test/pakchunk50.pak";

    std::fs::create_dir_all(install_dir.join(ren_src).parent().unwrap()).unwrap();
    std::fs::write(install_dir.join(ren_src), ren_old()).unwrap();
    // Group 2 modifies a.bin (NOT in deleteFiles -> must survive).
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();
    // Shared/skip obsolete files:
    // - skip_obs.bin is src of a Skip group (dst already exists) and in deleteFiles -> reclaimed pre-preflight.
    std::fs::write(install_dir.join("skip_obs.bin"), b"skip-old").unwrap();
    std::fs::write(install_dir.join("skip_dst.bin"), b"skip-new").unwrap();
    // - part1.bin / part2.bin used by merge_2to1 (in deleteFiles)
    std::fs::write(install_dir.join("part1.bin"), merge_p1()).unwrap();
    std::fs::write(install_dir.join("part2.bin"), merge_p2()).unwrap();
    // - stale out_* dir in staging must be removed pre-preflight.
    let stale_out = install_dir
        .join(KURO_PATCH_STAGING_DIR_NAME)
        .join("out_stale_old");
    std::fs::create_dir_all(&stale_out).unwrap();
    std::fs::write(stale_out.join("leftover.bin"), b"trash").unwrap();

    let d_ren = fixture_bytes("rename_dir.krpdiff");
    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let d_merge = fixture_bytes("merge_2to1.krpdiff");
    let (base, _h, srv) = start_server(HashMap::from([
        ("/patch/g_ren.krpdiff".into(), (200, d_ren.clone())),
        ("/patch/g_mod.krpdiff".into(), (200, d_mod.clone())),
        ("/patch/g_merge.krpdiff".into(), (200, d_merge.clone())),
    ]))
    .await;

    let release = KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: (d_ren.len() + d_mod.len() + d_merge.len()) as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![
                KuroPatchGroup {
                    group_id: "common:g_skip.krpdiff".into(),
                    diff_dest: "g_skip.krpdiff".into(),
                    diff_url_rel_path: "patch/g_skip.krpdiff".into(),
                    diff_md5: md5_hex(b"unused"),
                    diff_size: 6,
                    src_files: vec![file_plan("skip_obs.bin", b"skip-old")],
                    dst_files: vec![file_plan("skip_dst.bin", b"skip-new")],
                },
                KuroPatchGroup {
                    group_id: "common:g_mod.krpdiff".into(),
                    diff_dest: "g_mod.krpdiff".into(),
                    diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                    diff_md5: md5_hex(&d_mod),
                    diff_size: d_mod.len() as u64,
                    src_files: vec![file_plan("a.bin", &mod_old())],
                    dst_files: vec![file_plan("a.bin", &mod_new())],
                },
                KuroPatchGroup {
                    group_id: "common:g_ren.krpdiff".into(),
                    diff_dest: "g_ren.krpdiff".into(),
                    diff_url_rel_path: "patch/g_ren.krpdiff".into(),
                    diff_md5: md5_hex(&d_ren),
                    diff_size: d_ren.len() as u64,
                    src_files: vec![file_plan(ren_src, &ren_old())],
                    dst_files: vec![file_plan(ren_dst, &ren_new())],
                },
                KuroPatchGroup {
                    group_id: "common:g_merge.krpdiff".into(),
                    diff_dest: "g_merge.krpdiff".into(),
                    diff_url_rel_path: "patch/g_merge.krpdiff".into(),
                    diff_md5: md5_hex(&d_merge),
                    diff_size: d_merge.len() as u64,
                    src_files: vec![
                        file_plan("part1.bin", &merge_p1()),
                        file_plan("part2.bin", &merge_p2()),
                    ],
                    dst_files: vec![file_plan("merged.bin", &merge_new())],
                },
            ],
            direct_files: vec![],
            // Notice: a.bin is NOT in delete_files; ren_src, skip_obs.bin, part1.bin, part2.bin ARE.
            delete_files: vec![
                ren_src.into(),
                "skip_obs.bin".into(),
                "part1.bin".into(),
                "part2.bin".into(),
            ],
        }],
        fallback_files: vec![],
    };

    // Observe filesystem state right as each group runs to confirm ordering + immediate reclamation.
    let order = Arc::new(Mutex::new(Vec::<String>::new()));
    let order_c = Arc::clone(&order);
    let inst_c = install_dir.clone();
    let stale_out_c = stale_out.clone();
    let ren_src_s = ren_src.to_string();
    let opts = KuroPatchOptions {
        apply_patch_fn: Arc::new(move |req| {
            let dst = req.allowed_dst_files.join(",");
            if order_c.lock().unwrap().is_empty() {
                // Pre-preflight cleanup must already have removed Skip-group obsolete src & stale out_*.
                assert!(
                    !inst_c.join("skip_obs.bin").exists(),
                    "Skip-group obsolete src must be reclaimed pre-preflight"
                );
                assert!(
                    !stale_out_c.exists(),
                    "stale out_* dir must be cleaned pre-preflight"
                );
            }
            if dst == "a.bin" {
                // Because merge_2to1 and rename_dir reclaim more obsolete bytes than mod_1to1,
                // both ren_src and part1/part2 must already be deleted before mod_1to1 runs.
                assert!(
                    !inst_c.join(&ren_src_s).exists(),
                    "rename_dir obsolete src must be deleted immediately upon commit, before later groups"
                );
            }
            if dst == "merged.bin" || dst == ren_dst {
                // Non-deleteFiles src a.bin must remain intact while earlier groups run.
                assert!(inst_c.join("a.bin").exists());
            }
            order_c.lock().unwrap().push(dst);
            apply_dir_patch(req)
        }),
        ..KuroPatchOptions::default()
    };

    let res = run_kuro_patch_job_for_test(
        &reqwest::Client::new(),
        &install_dir,
        &state_dir,
        &release,
        "inst-reclaim",
        "wuwa",
        "job-reclaim",
        2,
        Arc::new(JobControl::default()),
        opts,
        |_| {},
    )
    .await
    .unwrap();
    srv.abort();

    assert!(res.is_some());
    assert_eq!(std::fs::read(install_dir.join("a.bin")).unwrap(), mod_new());
    assert_eq!(std::fs::read(install_dir.join(ren_dst)).unwrap(), ren_new());
    assert_eq!(std::fs::read(install_dir.join("merged.bin")).unwrap(), merge_new());
    assert!(!install_dir.join(ren_src).exists());
    assert!(!install_dir.join("part1.bin").exists());
    assert!(!install_dir.join("part2.bin").exists());
    let recorded_order = order.lock().unwrap().clone();
    assert_eq!(
        recorded_order.last().map(String::as_str),
        Some("a.bin"),
        "expected reclaiming groups before non-reclaiming a.bin, got {recorded_order:?}"
    );
}

#[tokio::test]
async fn kuro_patch_out_of_space_fails_fast_with_zero_fallback_requests() {
    use dolphin_domain::BackendError;
    use dolphin_game_downloader::kuro_patch_worker::{KuroPatchOptions, run_kuro_patch_job_for_test};
    use dolphin_hdiffpatch::PatchError;

    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(&install_dir).unwrap();
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();

    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let (base, hits, srv) = start_server(HashMap::from([
        ("/patch/g_mod.krpdiff".into(), (200, d_mod.clone())),
        ("/full/a.bin".into(), (200, mod_new())),
    ]))
    .await;

    let release = KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: d_mod.len() as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![KuroPatchGroup {
                group_id: "common:g_mod.krpdiff".into(),
                diff_dest: "g_mod.krpdiff".into(),
                diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                diff_md5: md5_hex(&d_mod),
                diff_size: d_mod.len() as u64,
                src_files: vec![file_plan("a.bin", &mod_old())],
                dst_files: vec![file_plan("a.bin", &mod_new())],
            }],
            direct_files: vec![],
            delete_files: vec![],
        }],
        fallback_files: vec![],
    };

    let opts = KuroPatchOptions {
        apply_patch_fn: Arc::new(|_| Err(PatchError::OutOfSpace("No space left on device".into()))),
        ..KuroPatchOptions::default()
    };

    let err = run_kuro_patch_job_for_test(
        &reqwest::Client::new(),
        &install_dir,
        &state_dir,
        &release,
        "inst-enospc",
        "wuwa",
        "job-enospc",
        2,
        Arc::new(JobControl::default()),
        opts,
        |_| {},
    )
    .await
    .expect_err("OutOfSpace must fail fast");
    srv.abort();

    assert!(
        matches!(err, BackendError::Io(_)),
        "expected BackendError::Io, got {err:?}"
    );
    let h = hits.lock().unwrap();
    assert!(
        !h.iter().any(|p| p.starts_with("/full/")),
        "OutOfSpace must NEVER fall back to /full/, got hits: {h:?}"
    );
    assert_eq!(std::fs::read(install_dir.join("a.bin")).unwrap(), mod_old());
}

#[tokio::test]
async fn kuro_patch_cdn_404_on_mid_sequence_krpdiff_defers_fallback_without_deadlocking_ordered_patcher() {
    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    let ren_src = "Client/Saved/Resources/3.8.0/Option_Pack_Test/pakchunk50.pak";
    let ren_dst = "Client/Saved/Resources/4.0.0/Option_Pack_Test/pakchunk50.pak";
    std::fs::create_dir_all(install_dir.join(ren_src).parent().unwrap()).unwrap();
    std::fs::write(install_dir.join(ren_src), ren_old()).unwrap();
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();

    let d_ren = fixture_bytes("rename_dir.krpdiff");
    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    // Group 0 (rename_dir, sorted first due to delete_files reclamation) returns 404 on .krpdiff;
    // Group 1 (modify_1to1) succeeds on .krpdiff.
    let (base, hits, srv) = start_server(HashMap::from([
        ("/patch/g_mod.krpdiff".into(), (200, d_mod.clone())),
        ("/full/".to_string() + ren_dst, (200, ren_new())),
    ]))
    .await;

    let plan = DownloadPlan::KuroPatch(KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: (d_ren.len() + d_mod.len()) as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![
                KuroPatchGroup {
                    group_id: "common:g_ren.krpdiff".into(),
                    diff_dest: "g_ren.krpdiff".into(),
                    diff_url_rel_path: "patch/g_ren.krpdiff".into(),
                    diff_md5: md5_hex(&d_ren),
                    diff_size: d_ren.len() as u64,
                    src_files: vec![file_plan(ren_src, &ren_old())],
                    dst_files: vec![file_plan(ren_dst, &ren_new())],
                },
                KuroPatchGroup {
                    group_id: "common:g_mod.krpdiff".into(),
                    diff_dest: "g_mod.krpdiff".into(),
                    diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                    diff_md5: md5_hex(&d_mod),
                    diff_size: d_mod.len() as u64,
                    src_files: vec![file_plan("a.bin", &mod_old())],
                    dst_files: vec![file_plan("a.bin", &mod_new())],
                },
            ],
            direct_files: vec![],
            delete_files: vec![ren_src.into()],
        }],
        fallback_files: vec![],
    });

    let outcome = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        run_game_download_job(
            reqwest::Client::new(),
            &state_dir,
            plan,
            GameDownloadMode::Update,
            "inst-defer",
            "wuwa",
            &[],
            &install_dir,
            "job-defer",
            2,
            0,
            Arc::new(JobControl::default()),
            |_| {},
        ),
    )
    .await
    .expect("ordered patcher must not deadlock on mid-sequence 404")
    .unwrap();
    srv.abort();

    assert!(matches!(outcome, DownloadJobOutcome::Completed { .. }));
    assert_eq!(std::fs::read(install_dir.join("a.bin")).unwrap(), mod_new());
    assert_eq!(std::fs::read(install_dir.join(ren_dst)).unwrap(), ren_new());
    assert!(!install_dir.join(ren_src).exists());
    let h = hits.lock().unwrap();
    assert!(h.iter().any(|p| p == "/patch/g_mod.krpdiff"));
    assert!(h.iter().any(|p| p == &format!("/full/{ren_dst}")));
}

#[tokio::test]
async fn kuro_patch_resumed_staged_krpdiff_charges_budget_without_deadlock_even_above_cap() {
    use dolphin_game_downloader::kuro_patch_worker::{KuroPatchOptions, run_kuro_patch_job_for_test};

    let tmp = tempdir().unwrap();
    let install_dir = tmp.path().join("game");
    let state_dir = tmp.path().join("state");
    let staging_dir = install_dir.join(KURO_PATCH_STAGING_DIR_NAME);
    std::fs::create_dir_all(&staging_dir).unwrap();
    std::fs::write(install_dir.join("a.bin"), mod_old()).unwrap();
    std::fs::write(install_dir.join("part1.bin"), merge_p1()).unwrap();
    std::fs::write(install_dir.join("part2.bin"), merge_p2()).unwrap();

    let d_mod = fixture_bytes("modify_1to1.krpdiff");
    let d_merge = fixture_bytes("merge_2to1.krpdiff");
    // Pre-place BOTH valid .krpdiff files in flat staging layout.
    std::fs::write(staging_dir.join("common_0_g_mod.krpdiff"), &d_mod).unwrap();
    std::fs::write(staging_dir.join("common_1_g_merge.krpdiff"), &d_merge).unwrap();

    // Server serves nothing: any HTTP fetch for these .krpdiff files fails the test!
    let (base, hits, srv) = start_server(HashMap::new()).await;

    let release = KuroPatchRelease {
        version: "4.0.0".into(),
        from_version: "3.8.0".into(),
        cdn_base_urls: vec![base],
        total_download_bytes: (d_mod.len() + d_merge.len()) as u64,
        packs: vec![KuroPatchPack {
            pack_id: "common".into(),
            patch_base_path: "patch".into(),
            full_base_path: "full".into(),
            required_disk_bytes: 0,
            groups: vec![
                KuroPatchGroup {
                    group_id: "common:g_mod.krpdiff".into(),
                    diff_dest: "g_mod.krpdiff".into(),
                    diff_url_rel_path: "patch/g_mod.krpdiff".into(),
                    diff_md5: md5_hex(&d_mod),
                    diff_size: d_mod.len() as u64,
                    src_files: vec![file_plan("a.bin", &mod_old())],
                    dst_files: vec![file_plan("a.bin", &mod_new())],
                },
                KuroPatchGroup {
                    group_id: "common:g_merge.krpdiff".into(),
                    diff_dest: "g_merge.krpdiff".into(),
                    diff_url_rel_path: "patch/g_merge.krpdiff".into(),
                    diff_md5: md5_hex(&d_merge),
                    diff_size: d_merge.len() as u64,
                    src_files: vec![
                        file_plan("part1.bin", &merge_p1()),
                        file_plan("part2.bin", &merge_p2()),
                    ],
                    dst_files: vec![file_plan("merged.bin", &merge_new())],
                },
            ],
            direct_files: vec![],
            delete_files: vec![],
        }],
        fallback_files: vec![],
    };

    // Tiny staging_budget_mib = 1 (smaller than 2 * 1 MiB cost_mib for two staged .krpdiff files).
    let opts = KuroPatchOptions {
        staging_budget_mib: 1,
        ..KuroPatchOptions::default()
    };

    let res = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        run_kuro_patch_job_for_test(
            &reqwest::Client::new(),
            &install_dir,
            &state_dir,
            &release,
            "inst-resume-cap",
            "wuwa",
            "job-resume-cap",
            2,
            Arc::new(JobControl::default()),
            opts,
            |_| {},
        ),
    )
    .await
    .expect("resumed staged .krpdiff above budget cap must not deadlock")
    .unwrap();
    srv.abort();

    assert!(res.is_some());
    assert!(
        hits.lock().unwrap().is_empty(),
        "expected zero HTTP requests for pre-existing staged .krpdiff files, got {:?}",
        hits.lock().unwrap()
    );
    assert_eq!(std::fs::read(install_dir.join("a.bin")).unwrap(), mod_new());
    assert_eq!(std::fs::read(install_dir.join("merged.bin")).unwrap(), merge_new());
}
