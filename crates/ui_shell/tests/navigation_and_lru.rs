use hyperx_domain::{ActivePopup, DialogRequest, Route, TelemetrySample};
use hyperx_ui_shell::assets::{decode_and_downscale_image, BackgroundCache};
use hyperx_ui_shell::state::{NavigationState, QueueState};

#[test]
fn dismiss_top_layer_closes_one_layer_in_exact_priority_order() {
    let mut nav = NavigationState {
        route: Route::Settings,
        popup: ActivePopup::AddRepo,
        manifests_drawer_open: true,
        context_menu_open: true,
        dialog_queue: vec![DialogRequest::confirm("Delete?", "Confirm")],
    };
    assert!(nav.dismiss_top_layer());
    assert!(nav.dialog_queue.is_empty());

    assert!(nav.dismiss_top_layer());
    assert!(!nav.context_menu_open);

    assert!(nav.dismiss_top_layer());
    assert!(matches!(nav.popup, ActivePopup::RepoManager));

    assert!(nav.dismiss_top_layer());
    assert!(matches!(nav.popup, ActivePopup::None));

    assert!(nav.dismiss_top_layer());
    assert!(!nav.manifests_drawer_open);

    assert!(nav.dismiss_top_layer());
    assert_eq!(nav.route, Route::Home);
    assert!(!nav.dismiss_top_layer());
}

#[test]
fn telemetry_caps_at_120_and_lru_evicts_and_rejects_corrupt_bytes() {
    let mut q = QueueState::default();
    for i in 0..150u64 {
        q.push_telemetry(TelemetrySample {
            net_bps: i,
            disk_bps: i * 2,
        });
    }
    assert_eq!(q.telemetry_samples().len(), 120);
    assert_eq!(q.telemetry_samples().front().unwrap().net_bps, 30);

    let mut cache = BackgroundCache::new(4);
    assert!(cache.insert_or_decode_bytes("broken", b"not-an-image").is_err());

    let mut png_bytes = Vec::new();
    let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([120, 80, 220, 255]));
    img.write_to(
        &mut std::io::Cursor::new(&mut png_bytes),
        image::ImageFormat::Png,
    )
    .unwrap();
    for k in 0..6 {
        cache
            .insert_or_decode_bytes(&format!("bg_{k}"), &png_bytes)
            .unwrap();
    }
    assert_eq!(cache.len(), 4);
    assert!(!cache.contains("bg_0"));
    assert!(cache.contains("bg_5"));
}

#[test]
fn lru_cache_refreshes_on_access_and_avoids_evicting_accessed_item() {
    let mut cache = BackgroundCache::new(4);
    let mut png_bytes = Vec::new();
    let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([100, 150, 200, 255]));
    img.write_to(
        &mut std::io::Cursor::new(&mut png_bytes),
        image::ImageFormat::Png,
    )
    .unwrap();

    for k in 0..4 {
        cache
            .insert_or_decode_bytes(&format!("bg_{k}"), &png_bytes)
            .unwrap();
    }
    assert_eq!(cache.len(), 4);

    // Touch bg_0 so it becomes MRU
    assert!(cache.get("bg_0").is_some());

    // Insert bg_4: bg_1 should be evicted, keeping bg_0
    cache.insert_or_decode_bytes("bg_4", &png_bytes).unwrap();
    assert_eq!(cache.len(), 4);
    assert!(cache.contains("bg_0"));
    assert!(!cache.contains("bg_1"));
    assert!(cache.contains("bg_4"));

    // Corrupt bytes rejection preserves existing valid cache entries
    assert!(cache.insert_or_decode_bytes("corrupt", b"junk").is_err());
    assert_eq!(cache.len(), 4);
    assert!(cache.contains("bg_0"));
    assert!(cache.contains("bg_4"));
}

#[test]
fn decode_and_downscale_image_caps_oversized_images_to_full_hd() {
    assert!(decode_and_downscale_image(b"not-valid-image").is_err());

    let mut oversized_png = Vec::new();
    let img = image::RgbaImage::from_pixel(2400, 1600, image::Rgba([20, 40, 60, 255]));
    img.write_to(
        &mut std::io::Cursor::new(&mut oversized_png),
        image::ImageFormat::Png,
    )
    .unwrap();

    let handle = decode_and_downscale_image(&oversized_png).unwrap();
    let size = handle.size(0);
    assert!(
        size.width.0 <= 1920 && size.height.0 <= 1080,
        "expected oversized background to be downscaled to <= 1920x1080, got {}x{}",
        size.width.0,
        size.height.0
    );
}
