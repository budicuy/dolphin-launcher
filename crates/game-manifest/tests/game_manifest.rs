use dolphin_domain::ManifestProviderKind;
use dolphin_game_manifest::{builtin_game_manifests, GameManifestRegistry};

#[test]
fn test_builtin_manifests_cover_8_global_games_without_static_versions() {
    let specs = builtin_game_manifests();
    assert_eq!(specs.len(), 8);

    for spec in &specs {
        assert!(
            spec.latest_version.is_none(),
            "{} must resolve live version from API, not static version",
            spec.game_id
        );
    }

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
    assert!(
        wuwa.secondary_endpoint_url
            .as_deref()
            .is_some_and(|u| u.ends_with("/index.json")),
        "wuwa must have dynamic Kuro index.json secondary endpoint for live version checks"
    );
    assert!(
        !wuwa.pack_index_urls.is_empty(),
        "wuwa must preserve pack_index_urls for SD/HD/UHD quality packs"
    );

    let hi3 = reg.get("hi3").expect("hi3 manifest");
    assert_eq!(hi3.provider, ManifestProviderKind::HoyoverseSophon);
    assert_eq!(hi3.global_app_id, "5TIVvvcwtM");
    assert_eq!(hi3.executable_rel_path, "BH3.exe");

    let pgr = reg.get("pgr").expect("pgr manifest");
    assert_eq!(pgr.provider, ManifestProviderKind::KuroCdn);
    assert_eq!(pgr.global_app_id, "G143");
    assert_eq!(pgr.executable_rel_path, "PGR.exe");

    let endfield = reg.get("endfield").expect("endfield manifest missing");
    assert_eq!(endfield.provider, ManifestProviderKind::GryphlineCdn);
    assert_eq!(endfield.global_app_id, "YDUTE5gscDZ229CW");
    assert_eq!(endfield.executable_rel_path, "Endfield.exe");

    let nte = reg.get("nte").expect("nte manifest missing");
    assert_eq!(nte.provider, ManifestProviderKind::PerfectWorldCdn);
    assert_eq!(nte.global_app_id, "3000001");
    assert_eq!(
        nte.executable_rel_path,
        "Client/WindowsNoEditor/HT/Binaries/Win64/HTGame.exe"
    );
}

#[test]
fn test_from_specs_builds_registry() {
    let mut specs = builtin_game_manifests();
    specs.truncate(2);
    let reg = GameManifestRegistry::from_specs(specs);
    assert_eq!(reg.all().len(), 2);
    assert!(reg.get("genshin").is_some());
    assert!(reg.get("hsr").is_some());
    assert!(reg.get("zzz").is_none());
}
