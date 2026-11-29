use gpui::{Bounds, ElementId, point, px, size};
use dolphin_domain::TelemetrySample;
use dolphin_components::charts::{
    clamp_ring_fraction, dispatch_chart_hover, hover_sample_index, ChartGeometry,
    CircularProgressRing, SpeedChartCanvas, MAX_CHART_SAMPLES,
};

#[test]
fn empty_single_and_zero_speed_samples_produce_finite_coordinates() {
    let empty = ChartGeometry::from_samples(&[], 400.0, 120.0);
    assert!(empty.net_points.is_empty());
    assert!(empty.disk_points.is_empty());
    assert!(empty.max_bytes_per_sec >= 1);

    let zeros = vec![
        TelemetrySample { net_bps: 0, disk_bps: 0 },
        TelemetrySample { net_bps: 0, disk_bps: 0 },
    ];
    let geom = ChartGeometry::from_samples(&zeros, 400.0, 120.0);
    assert!(geom.max_bytes_per_sec >= 1);
    assert_eq!(geom.net_points.len(), 2);
    assert_eq!(geom.disk_points.len(), 2);
    for (x, y) in geom.net_points.iter().chain(&geom.disk_points) {
        assert!(x.is_finite() && y.is_finite());
    }

    let single = vec![TelemetrySample {
        net_bps: 10_000,
        disk_bps: 5_000,
    }];
    let geom_single = ChartGeometry::from_samples(&single, 400.0, 120.0);
    assert_eq!(geom_single.net_points.len(), 1);
    assert_eq!(geom_single.disk_points.len(), 1);
    assert_eq!(geom_single.max_bytes_per_sec, 10_000);
    for (x, y) in geom_single.net_points.iter().chain(&geom_single.disk_points) {
        assert!(x.is_finite() && y.is_finite());
    }

    assert_eq!(clamp_ring_fraction(f32::NAN), 0.0);
    assert_eq!(clamp_ring_fraction(-0.5), 0.0);
    assert_eq!(clamp_ring_fraction(0.0), 0.0);
    assert_eq!(clamp_ring_fraction(0.42), 0.42);
    assert_eq!(clamp_ring_fraction(1.0), 1.0);
    assert_eq!(clamp_ring_fraction(1.4), 1.0);
    assert_eq!(clamp_ring_fraction(f32::INFINITY), 1.0);
    assert_eq!(clamp_ring_fraction(f32::NEG_INFINITY), 0.0);
}

#[test]
fn over_120_samples_caps_at_max_window_and_produces_finite_coordinates() {
    let samples: Vec<_> = (0..150)
        .map(|i| TelemetrySample {
            net_bps: i * 1_000,
            disk_bps: i * 500,
        })
        .collect();

    let geom = ChartGeometry::from_samples(&samples, 500.0, 200.0);
    assert_eq!(geom.net_points.len(), MAX_CHART_SAMPLES);
    assert_eq!(geom.disk_points.len(), MAX_CHART_SAMPLES);
    assert!(geom.max_bytes_per_sec >= 149_000);

    for (x, y) in geom.net_points.iter().chain(&geom.disk_points) {
        assert!(x.is_finite() && y.is_finite());
        assert!(*x >= 0.0 && *x <= 500.0);
        assert!(*y >= 0.0 && *y <= 200.0);
    }

    let first_x = geom.net_points.first().unwrap().0;
    let last_x = geom.net_points.last().unwrap().0;
    assert_eq!(first_x, 0.0);
    assert_eq!(last_x, 500.0);
}

#[test]
fn zero_or_negative_or_nan_canvas_bounds_guard_safely() {
    let samples = vec![TelemetrySample {
        net_bps: 100,
        disk_bps: 200,
    }];

    let geom_zero_w = ChartGeometry::from_samples(&samples, 0.0, 120.0);
    assert!(geom_zero_w.net_points.is_empty());
    assert!(geom_zero_w.disk_points.is_empty());

    let geom_zero_h = ChartGeometry::from_samples(&samples, 400.0, 0.0);
    assert!(geom_zero_h.net_points.is_empty());
    assert!(geom_zero_h.disk_points.is_empty());

    let geom_neg_w = ChartGeometry::from_samples(&samples, -100.0, 120.0);
    assert!(geom_neg_w.net_points.is_empty());

    let geom_neg_h = ChartGeometry::from_samples(&samples, 400.0, -120.0);
    assert!(geom_neg_h.net_points.is_empty());

    let geom_nan_w = ChartGeometry::from_samples(&samples, f32::NAN, 120.0);
    assert!(geom_nan_w.net_points.is_empty());

    let geom_nan_h = ChartGeometry::from_samples(&samples, 400.0, f32::NAN);
    assert!(geom_nan_h.net_points.is_empty());
}

#[test]
fn hover_sample_index_lookup_handles_bounds_and_edge_cases() {
    assert_eq!(hover_sample_index(0.0, 100.0, 0), None);
    assert_eq!(hover_sample_index(50.0, 0.0, 10), None);
    assert_eq!(hover_sample_index(50.0, -100.0, 10), None);
    assert_eq!(hover_sample_index(f32::NAN, 100.0, 10), None);
    assert_eq!(hover_sample_index(-5.0, 100.0, 10), None);
    assert_eq!(hover_sample_index(105.0, 100.0, 10), None);

    // Single sample always resolves to index 0 when inside bounds
    assert_eq!(hover_sample_index(0.0, 100.0, 1), Some(0));
    assert_eq!(hover_sample_index(50.0, 100.0, 1), Some(0));
    assert_eq!(hover_sample_index(100.0, 100.0, 1), Some(0));

    // Multi sample interpolation: 5 samples = indices 0, 1, 2, 3, 4
    assert_eq!(hover_sample_index(0.0, 100.0, 5), Some(0));
    assert_eq!(hover_sample_index(25.0, 100.0, 5), Some(1));
    assert_eq!(hover_sample_index(50.0, 100.0, 5), Some(2));
    assert_eq!(hover_sample_index(75.0, 100.0, 5), Some(3));
    assert_eq!(hover_sample_index(100.0, 100.0, 5), Some(4));

    // Method on ChartGeometry
    let samples = vec![
        TelemetrySample { net_bps: 10, disk_bps: 10 },
        TelemetrySample { net_bps: 20, disk_bps: 20 },
        TelemetrySample { net_bps: 30, disk_bps: 30 },
    ];
    let geom = ChartGeometry::from_samples(&samples, 200.0, 100.0);
    assert_eq!(geom.hover_index(0.0, 200.0), Some(0));
    assert_eq!(geom.hover_index(100.0, 200.0), Some(1));
    assert_eq!(geom.hover_index(200.0, 200.0), Some(2));
    assert_eq!(geom.hover_index(250.0, 200.0), None);
}

#[test]
fn dispatch_chart_hover_wiring_and_bounds_emission() {
    let bounds = Some(Bounds {
        origin: point(px(100.0), px(50.0)),
        size: size(px(400.0), px(120.0)),
    });
    let sample_count = 5;
    let mut last_hovered = None;
    let mut events = Vec::new();

    // 1. Move inside bounds at origin (x=100.0, y=60.0) -> index 0
    let changed = dispatch_chart_hover(
        point(px(100.0), px(60.0)),
        bounds,
        sample_count,
        &mut last_hovered,
        |idx| events.push(idx),
    );
    assert!(changed);
    assert_eq!(last_hovered, Some(0));
    assert_eq!(events, vec![Some(0)]);

    // 2. Micro movement within same sample index -> no change, no redundant emission
    let changed = dispatch_chart_hover(
        point(px(105.0), px(60.0)),
        bounds,
        sample_count,
        &mut last_hovered,
        |idx| events.push(idx),
    );
    assert!(!changed);
    assert_eq!(events, vec![Some(0)]);

    // 3. Move across to quarter width (x=200.0, y=60.0 -> rel_x=100.0, width=400.0) -> index 1
    let changed = dispatch_chart_hover(
        point(px(200.0), px(60.0)),
        bounds,
        sample_count,
        &mut last_hovered,
        |idx| events.push(idx),
    );
    assert!(changed);
    assert_eq!(last_hovered, Some(1));
    assert_eq!(events, vec![Some(0), Some(1)]);

    // 4. Move horizontally outside bounds (x=550.0) -> emits None
    let changed = dispatch_chart_hover(
        point(px(550.0), px(60.0)),
        bounds,
        sample_count,
        &mut last_hovered,
        |idx| events.push(idx),
    );
    assert!(changed);
    assert_eq!(last_hovered, None);
    assert_eq!(events, vec![Some(0), Some(1), None]);

    // 5. Move back in bounds -> emits Some(1)
    let changed = dispatch_chart_hover(
        point(px(200.0), px(60.0)),
        bounds,
        sample_count,
        &mut last_hovered,
        |idx| events.push(idx),
    );
    assert!(changed);
    assert_eq!(last_hovered, Some(1));
    assert_eq!(events, vec![Some(0), Some(1), None, Some(1)]);

    // 6. Move vertically outside bounds (y=200.0 > 50 + 120) -> emits None
    let changed = dispatch_chart_hover(
        point(px(200.0), px(200.0)),
        bounds,
        sample_count,
        &mut last_hovered,
        |idx| events.push(idx),
    );
    assert!(changed);
    assert_eq!(last_hovered, None);
    assert_eq!(events, vec![Some(0), Some(1), None, Some(1), None]);

    // 7. None bounds -> emits None safely
    last_hovered = Some(2);
    let changed = dispatch_chart_hover(
        point(px(200.0), px(60.0)),
        None,
        sample_count,
        &mut last_hovered,
        |idx| events.push(idx),
    );
    assert!(changed);
    assert_eq!(last_hovered, None);

    // 8. Zero samples -> emits None safely
    last_hovered = Some(1);
    let changed = dispatch_chart_hover(
        point(px(200.0), px(60.0)),
        bounds,
        0,
        &mut last_hovered,
        |idx| events.push(idx),
    );
    assert!(changed);
    assert_eq!(last_hovered, None);
}

#[test]
fn elements_can_be_constructed_without_panics() {
    let samples = vec![TelemetrySample { net_bps: 100, disk_bps: 200 }];
    let _chart = SpeedChartCanvas::new(samples.clone())
        .id(ElementId::Name("test_chart".into()))
        .hover_index(Some(0))
        .on_hover(|_idx, _window, _cx| {});
    let _ring = CircularProgressRing::new(0.75);
}
