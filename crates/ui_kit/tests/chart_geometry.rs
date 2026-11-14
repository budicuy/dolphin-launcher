use hyperx_domain::TelemetrySample;
use hyperx_ui_kit::charts::{
    clamp_ring_fraction, hover_sample_index, ChartGeometry, CircularProgressRing,
    SpeedChartCanvas, MAX_CHART_SAMPLES,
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
fn elements_can_be_constructed_without_panics() {
    let samples = vec![TelemetrySample { net_bps: 100, disk_bps: 200 }];
    let _chart = SpeedChartCanvas::new(samples.clone()).hover_index(Some(0));
    let _ring = CircularProgressRing::new(0.75);
}
