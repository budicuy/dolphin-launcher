use dolphin_domain::ManifestProviderKind;
use dolphin_game_manifest::{builtin_game_manifests, GameManifestRegistry};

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
fn test_from_specs_builds_registry() {
    let mut specs = builtin_game_manifests();
    specs.truncate(2);
    let reg = GameManifestRegistry::from_specs(specs);
    assert_eq!(reg.all().len(), 2);
    assert!(reg.get("genshin").is_some());
    assert!(reg.get("hsr").is_some());
    assert!(reg.get("zzz").is_none());
}
