use hyperx_backend_linux::game_manifest::{
    builtin_game_manifests, validate_repo_manifest_url, GameManifestRegistry, PersistedRepoSpec,
};
use hyperx_domain::{BackendError, ManifestProviderKind};

#[test]
fn test_builtin_manifests_cover_4_global_games() {
    let specs = builtin_game_manifests();
    assert_eq!(specs.len(), 4);

    let reg = GameManifestRegistry::from_builtin();

    let genshin = reg.get("genshin").expect("genshin manifest");
    assert_eq!(genshin.provider, ManifestProviderKind::HoyoverseSophon);
    assert_eq!(genshin.global_app_id, "gopR6Cufr3");
    assert_eq!(genshin.executable_rel_path, "GenshinImpact.exe");

    let hsr = reg.get("hsr").expect("hsr manifest");
    assert_eq!(hsr.provider, ManifestProviderKind::HoyoverseSophon);
    assert_eq!(hsr.global_app_id, "4ziysqXOQ8");
    assert_eq!(hsr.executable_rel_path, "StarRail.exe");

    let zzz = reg.get("zzz").expect("zzz manifest");
    assert_eq!(zzz.provider, ManifestProviderKind::HoyoverseSophon);
    assert_eq!(zzz.global_app_id, "U5hbdsT9W7");
    assert_eq!(zzz.executable_rel_path, "ZenlessZoneZero.exe");

    let wuwa = reg.get("wuwa").expect("wuwa manifest");
    assert_eq!(wuwa.provider, ManifestProviderKind::KuroCdn);
    assert_eq!(wuwa.global_app_id, "G153");
    assert_eq!(
        wuwa.executable_rel_path,
        "Client/Binaries/Win64/Client-Win64-Shipping.exe"
    );

    assert!(reg.get("endfield").is_none(), "endfield is import-only");
}

#[test]
fn test_validate_repo_url_rejects_git_ssh_and_public_http() {
    assert!(matches!(
        validate_repo_manifest_url("git@github.com:user/repo.git", None),
        Err(BackendError::Validation(_))
    ));
    assert!(matches!(
        validate_repo_manifest_url("http://example.com/manifests.json", None),
        Err(BackendError::Validation(_))
    ));

    let direct = validate_repo_manifest_url("https://example.com/manifests.json", None).unwrap();
    assert_eq!(direct.fetch_url, "https://example.com/manifests.json");

    let gh = validate_repo_manifest_url("https://github.com/myorg/my-manifests", Some("dev"))
        .unwrap();
    assert_eq!(
        gh.fetch_url,
        "https://raw.githubusercontent.com/myorg/my-manifests/dev/manifest.json"
    );

    let local = validate_repo_manifest_url("http://127.0.0.1:8080/m.json", None).unwrap();
    assert_eq!(local.fetch_url, "http://127.0.0.1:8080/m.json");
}

#[test]
fn test_repo_override_precedence_and_toggle() {
    let mut override_wuwa = builtin_game_manifests()
        .into_iter()
        .find(|s| s.game_id == "wuwa")
        .unwrap();
    override_wuwa.executable_rel_path = "Wuthering Waves.exe".to_string();

    let repo1 = PersistedRepoSpec {
        id: "repo-1".into(),
        name: "Repo 1".into(),
        url: "https://example.com/r1.json".into(),
        branch: "main".into(),
        enabled: true,
        manifests: vec![override_wuwa.clone().into()],
    };

    let mut override_wuwa_2 = override_wuwa;
    override_wuwa_2.executable_rel_path = "CustomWuWa.exe".to_string();
    let repo2 = PersistedRepoSpec {
        id: "repo-2".into(),
        name: "Repo 2".into(),
        url: "https://example.com/r2.json".into(),
        branch: "main".into(),
        enabled: true,
        manifests: vec![override_wuwa_2.into()],
    };

    let reg = GameManifestRegistry::merge_repositories(&[repo1.clone(), repo2.clone()]);
    assert_eq!(
        reg.get("wuwa").unwrap().executable_rel_path,
        "CustomWuWa.exe"
    );

    let mut repo2_disabled = repo2;
    repo2_disabled.enabled = false;
    let reg_after = GameManifestRegistry::merge_repositories(&[repo1, repo2_disabled]);
    assert_eq!(
        reg_after.get("wuwa").unwrap().executable_rel_path,
        "Wuthering Waves.exe"
    );
}
