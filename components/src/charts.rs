use std::cell::Cell;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::rc::Rc;

use gpui::{
    App, Bounds, ElementId, Hsla, InteractiveElement, IntoElement, MouseExitEvent, MouseMoveEvent,
    PaintQuad, ParentElement, PathBuilder, Pixels, Point, RenderOnce, StatefulInteractiveElement,
    Styled, Window, canvas, div, point, size,
};
use dolphin_domain::TelemetrySample;

use crate::tokens::ThemeExt;

/// Maximum number of historical samples rendered in the telemetry speed window.
pub const MAX_CHART_SAMPLES: usize = 120;

/// Clamps ring progress fraction safely into range `0.0..=1.0`, handling `NaN` and infinites.
pub fn clamp_ring_fraction(fraction: f32) -> f32 {
    if fraction.is_nan() || fraction <= 0.0 {
        0.0
    } else if fraction >= 1.0 {
        1.0
    } else {
        fraction
    }
}

/// Resolves the nearest sample index from a relative cursor coordinate within the chart width.
pub fn hover_sample_index(cursor_x: f32, width: f32, sample_count: usize) -> Option<usize> {
    if sample_count == 0 || width <= 0.0 || !cursor_x.is_finite() || !width.is_finite() {
        return None;
    }
    if cursor_x < 0.0 || cursor_x > width {
        return None;
    }
    if sample_count == 1 {
        return Some(0);
    }
    let ratio = (cursor_x / width).clamp(0.0, 1.0);
    let index = (ratio * (sample_count - 1) as f32).round() as usize;
    Some(index.min(sample_count - 1))
}

/// Helper to resolve cursor position against chart bounds and dispatch hover state if changed.
pub fn dispatch_chart_hover(
    cursor_position: Point<Pixels>,
    bounds: Option<Bounds<Pixels>>,
    sample_count: usize,
    last_hovered: &mut Option<usize>,
    mut handler: impl FnMut(Option<usize>),
) -> bool {
    let new_hover = bounds.and_then(|b| {
        let x_in_bounds =
            cursor_position.x >= b.origin.x && cursor_position.x <= b.origin.x + b.size.width;
        let y_in_bounds =
            cursor_position.y >= b.origin.y && cursor_position.y <= b.origin.y + b.size.height;
        if !x_in_bounds || !y_in_bounds {
            return None;
        }
        let cursor_x = (cursor_position.x - b.origin.x).as_f32();
        let width = b.size.width.as_f32();
        hover_sample_index(cursor_x, width, sample_count)
    });

    if *last_hovered != new_hover {
        *last_hovered = new_hover;
        handler(new_hover);
        true
    } else {
        false
    }
}

/// Computed 2D canvas coordinates for network and disk throughput curves.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartGeometry {
    pub net_points: Vec<(f32, f32)>,
    pub disk_points: Vec<(f32, f32)>,
    pub max_bytes_per_sec: u64,
}

impl ChartGeometry {
    /// Computes normalized plot points for the given telemetry samples within specified bounds.
    pub fn from_samples(samples: &[TelemetrySample], width: f32, height: f32) -> Self {
        if width <= 0.0
            || height <= 0.0
            || !width.is_finite()
            || !height.is_finite()
            || samples.is_empty()
        {
            let max_val = samples
                .iter()
                .map(|s| s.net_bps.max(s.disk_bps))
                .max()
                .unwrap_or(0);
            return Self {
                net_points: Vec::new(),
                disk_points: Vec::new(),
                max_bytes_per_sec: max_val.max(1),
            };
        }

        let window_samples = if samples.len() > MAX_CHART_SAMPLES {
            &samples[samples.len() - MAX_CHART_SAMPLES..]
        } else {
            samples
        };

        let max_val = window_samples
            .iter()
            .map(|s| s.net_bps.max(s.disk_bps))
            .max()
            .unwrap_or(0);
        let max_bytes_per_sec = max_val.max(1);

        let n = window_samples.len();
        let mut net_points = Vec::with_capacity(n);
        let mut disk_points = Vec::with_capacity(n);

        for (i, sample) in window_samples.iter().enumerate() {
            let x = if n > 1 {
                (i as f32 / (n - 1) as f32) * width
            } else {
                0.0
            };
            let net_ratio =
                (sample.net_bps as f64 / max_bytes_per_sec as f64).clamp(0.0, 1.0) as f32;
            let disk_ratio =
                (sample.disk_bps as f64 / max_bytes_per_sec as f64).clamp(0.0, 1.0) as f32;

            let net_y = (height - net_ratio * height).clamp(0.0, height);
            let disk_y = (height - disk_ratio * height).clamp(0.0, height);

            net_points.push((x, net_y));
            disk_points.push((x, disk_y));
        }

        Self {
            net_points,
            disk_points,
            max_bytes_per_sec,
        }
    }

    /// Resolves the nearest sample index from relative cursor coordinate within the chart geometry.
    pub fn hover_index(&self, cursor_x: f32, width: f32) -> Option<usize> {
        hover_sample_index(cursor_x, width, self.net_points.len())
    }
}

/// Pure GPUI circular progress ring driven by `gpui::canvas` and `PathBuilder::arc_to`.
#[derive(IntoElement)]
pub struct CircularProgressRing {
    progress: f32,
    size: Option<Pixels>,
    stroke_width: Option<Pixels>,
    track_color: Option<Hsla>,
    fill_color: Option<Hsla>,
}

impl CircularProgressRing {
    /// Creates a new progress ring with given fraction in range `0.0..=1.0`.
    pub fn new(progress: f32) -> Self {
        Self {
            progress,
            size: None,
            stroke_width: None,
            track_color: None,
            fill_color: None,
        }
    }

    /// Sets outer diameter dimension.
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = Some(size);
        self
    }

    /// Sets line stroke width.
    pub fn stroke_width(mut self, width: Pixels) -> Self {
        self.stroke_width = Some(width);
        self
    }

    /// Overrides background track color.
    pub fn track_color(mut self, color: Hsla) -> Self {
        self.track_color = Some(color);
        self
    }

    /// Overrides progress fill stroke color.
    pub fn fill_color(mut self, color: Hsla) -> Self {
        self.fill_color = Some(color);
        self
    }
}

impl RenderOnce for CircularProgressRing {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = *cx.tokens();
        let ring_size = self.size.unwrap_or(t.scale.ring_size());
        let stroke_width = self.stroke_width.unwrap_or(t.scale.ring_stroke());
        let track_color = self.track_color.unwrap_or(t.colors.ring_track);
        let fill_color = self.fill_color.unwrap_or(t.colors.ring_fill);
        let fraction = clamp_ring_fraction(self.progress);

        canvas(
            move |_bounds, _window, _cx| {},
            move |bounds, _, window, _cx| {
                let w = bounds.size.width;
                let h = bounds.size.height;
                let min_dim = if w < h { w } else { h };
                let radius = (min_dim - stroke_width) / 2.0;
                if radius <= Pixels::ZERO {
                    return;
                }

                let center_x = bounds.origin.x + w / 2.0;
                let center_y = bounds.origin.y + h / 2.0;
                let top = point(center_x, center_y - radius);
                let bottom = point(center_x, center_y + radius);

                // Draw background track ring
                let mut track_builder = PathBuilder::stroke(stroke_width);
                track_builder.move_to(top);
                track_builder.arc_to(point(radius, radius), Pixels::ZERO, false, true, bottom);
                track_builder.arc_to(point(radius, radius), Pixels::ZERO, false, true, top);
                if let Ok(track_path) = track_builder.build() {
                    window.paint_path(track_path, track_color);
                }

                // Draw active progress arc
                if fraction >= 0.999 {
                    let mut fill_builder = PathBuilder::stroke(stroke_width);
                    fill_builder.move_to(top);
                    fill_builder.arc_to(point(radius, radius), Pixels::ZERO, false, true, bottom);
                    fill_builder.arc_to(point(radius, radius), Pixels::ZERO, false, true, top);
                    if let Ok(fill_path) = fill_builder.build() {
                        window.paint_path(fill_path, fill_color);
                    }
                } else if fraction > 0.001 {
                    let mut fill_builder = PathBuilder::stroke(stroke_width);
                    let angle = -FRAC_PI_2 + fraction * TAU;
                    let end_x = center_x + radius * angle.cos();
                    let end_y = center_y + radius * angle.sin();
                    let large_arc = fraction > 0.5;
                    fill_builder.move_to(top);
                    fill_builder.arc_to(
                        point(radius, radius),
                        Pixels::ZERO,
                        large_arc,
                        true,
                        point(end_x, end_y),
                    );
                    if let Ok(fill_path) = fill_builder.build() {
                        window.paint_path(fill_path, fill_color);
                    }
                }
            },
        )
        .size(ring_size)
    }
}

/// Optional callback handler type for chart hover events.
pub type ChartHoverHandler = Rc<dyn Fn(Option<usize>, &mut Window, &mut App) + 'static>;

/// Pure GPUI dual-curve bandwidth & disk I/O throughput chart canvas.
#[derive(IntoElement)]
pub struct SpeedChartCanvas {
    id: Option<ElementId>,
    samples: Vec<TelemetrySample>,
    hover_index: Option<usize>,
    on_hover: Option<ChartHoverHandler>,
    show_grid: bool,
    show_fill: bool,
    net_stroke: Option<Hsla>,
    disk_stroke: Option<Hsla>,
    net_fill: Option<Hsla>,
    disk_fill: Option<Hsla>,
}

impl SpeedChartCanvas {
    /// Creates a chart canvas with historical throughput samples.
    pub fn new(samples: impl Into<Vec<TelemetrySample>>) -> Self {
        Self {
            id: None,
            samples: samples.into(),
            hover_index: None,
            on_hover: None,
            show_grid: true,
            show_fill: true,
            net_stroke: None,
            disk_stroke: None,
            net_fill: None,
            disk_fill: None,
        }
    }

    /// Sets element ID for interactive state tracking.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets hovered sample index indicator.
    pub fn hover_index(mut self, index: Option<usize>) -> Self {
        self.hover_index = index;
        self
    }

    /// Attaches hover handler callback.
    pub fn on_hover(
        mut self,
        handler: impl Fn(Option<usize>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_hover = Some(Rc::new(handler));
        self
    }

    /// Controls visibility of horizontal grid lines.
    pub fn show_grid(mut self, show: bool) -> Self {
        self.show_grid = show;
        self
    }

    /// Controls visibility of translucent gradient area fill below curves.
    pub fn show_fill(mut self, show: bool) -> Self {
        self.show_fill = show;
        self
    }

    /// Overrides network stroke line color.
    pub fn net_stroke(mut self, color: Hsla) -> Self {
        self.net_stroke = Some(color);
        self
    }

    /// Overrides disk stroke line color.
    pub fn disk_stroke(mut self, color: Hsla) -> Self {
        self.disk_stroke = Some(color);
        self
    }

    /// Overrides network area fill color.
    pub fn net_fill(mut self, color: Hsla) -> Self {
        self.net_fill = Some(color);
        self
    }

    /// Overrides disk area fill color.
    pub fn disk_fill(mut self, color: Hsla) -> Self {
        self.disk_fill = Some(color);
        self
    }
}

impl RenderOnce for SpeedChartCanvas {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = *cx.tokens();
        let scale = t.scale;
        let samples = self.samples;
        let hover_index = self.hover_index;
        let show_grid = self.show_grid;
        let show_fill = self.show_fill;
        let net_stroke = self.net_stroke.unwrap_or(t.colors.chart_network_stroke);
        let disk_stroke = self.disk_stroke.unwrap_or(t.colors.chart_disk_stroke);
        let net_fill = self.net_fill.unwrap_or(t.colors.chart_network_fill);
        let disk_fill = self.disk_fill.unwrap_or(t.colors.chart_disk_fill);
        let grid_color = t.colors.chart_grid_line;
        let marker_color = t.colors.border_strong;
        let stroke_width = t.scale.chart_stroke();
        let border_thin = t.scale.border_thin();
        let dot_size = t.scale.chart_dot_size();
        let half_dot = dot_size / 2.0;
        let dot_radius = t.radius.full;

        let bounds_cell = Rc::new(Cell::new(None));
        let bounds_for_prepaint = bounds_cell.clone();

        let chart = canvas(
            {
                let samples = samples.clone();
                move |bounds, _window, _cx| {
                    bounds_for_prepaint.set(Some(bounds));
                    let w = bounds.size.width.as_f32();
                    let h = bounds.size.height.as_f32();
                    ChartGeometry::from_samples(&samples, w, h)
                }
            },
            move |bounds, geom, window, _cx| {
                let w = bounds.size.width;
                let h = bounds.size.height;
                if w <= Pixels::ZERO || h <= Pixels::ZERO {
                    return;
                }

                // 1. Horizontal grid lines (25%, 50%, 75%)
                if show_grid {
                    for fraction in [0.25f32, 0.50f32, 0.75f32] {
                        let y = bounds.origin.y + h * fraction;
                        let line_bounds = Bounds {
                            origin: point(bounds.origin.x, y),
                            size: size(w, border_thin),
                        };
                        window.paint_quad(PaintQuad::new(line_bounds).background(grid_color));
                    }
                }

                // 2. Area fills under curves
                if show_fill && geom.net_points.len() >= 2 {
                    let bottom_y = bounds.origin.y + h;
                    let first_x = bounds.origin.x + scale.pixels(geom.net_points[0].0);
                    let last_x = bounds.origin.x + scale.pixels(geom.net_points.last().unwrap().0);

                    // Network fill
                    let mut net_fill_builder = PathBuilder::fill();
                    net_fill_builder.move_to(point(first_x, bottom_y));
                    for &(x, y) in &geom.net_points {
                        net_fill_builder.line_to(point(
                            bounds.origin.x + scale.pixels(x),
                            bounds.origin.y + scale.pixels(y),
                        ));
                    }
                    net_fill_builder.line_to(point(last_x, bottom_y));
                    net_fill_builder.close();
                    if let Ok(path) = net_fill_builder.build() {
                        window.paint_path(path, net_fill);
                    }

                    // Disk fill
                    let mut disk_fill_builder = PathBuilder::fill();
                    disk_fill_builder.move_to(point(first_x, bottom_y));
                    for &(x, y) in &geom.disk_points {
                        disk_fill_builder.line_to(point(
                            bounds.origin.x + scale.pixels(x),
                            bounds.origin.y + scale.pixels(y),
                        ));
                    }
                    disk_fill_builder.line_to(point(last_x, bottom_y));
                    disk_fill_builder.close();
                    if let Ok(path) = disk_fill_builder.build() {
                        window.paint_path(path, disk_fill);
                    }
                }

                // 3. Stroke lines
                if geom.net_points.len() >= 2 {
                    let mut net_line = PathBuilder::stroke(stroke_width);
                    net_line.move_to(point(
                        bounds.origin.x + scale.pixels(geom.net_points[0].0),
                        bounds.origin.y + scale.pixels(geom.net_points[0].1),
                    ));
                    for &(x, y) in &geom.net_points[1..] {
                        net_line.line_to(point(
                            bounds.origin.x + scale.pixels(x),
                            bounds.origin.y + scale.pixels(y),
                        ));
                    }
                    if let Ok(path) = net_line.build() {
                        window.paint_path(path, net_stroke);
                    }

                    let mut disk_line = PathBuilder::stroke(stroke_width);
                    disk_line.move_to(point(
                        bounds.origin.x + scale.pixels(geom.disk_points[0].0),
                        bounds.origin.y + scale.pixels(geom.disk_points[0].1),
                    ));
                    for &(x, y) in &geom.disk_points[1..] {
                        disk_line.line_to(point(
                            bounds.origin.x + scale.pixels(x),
                            bounds.origin.y + scale.pixels(y),
                        ));
                    }
                    if let Ok(path) = disk_line.build() {
                        window.paint_path(path, disk_stroke);
                    }
                } else if geom.net_points.len() == 1 {
                    let x = bounds.origin.x + scale.pixels(geom.net_points[0].0);
                    let net_y = bounds.origin.y + scale.pixels(geom.net_points[0].1);
                    let disk_y = bounds.origin.y + scale.pixels(geom.disk_points[0].1);

                    let dot_net = Bounds {
                        origin: point(x - half_dot, net_y - half_dot),
                        size: size(dot_size, dot_size),
                    };
                    window.paint_quad(
                        PaintQuad::new(dot_net)
                            .corner_radii(dot_radius)
                            .background(net_stroke),
                    );

                    let dot_disk = Bounds {
                        origin: point(x - half_dot, disk_y - half_dot),
                        size: size(dot_size, dot_size),
                    };
                    window.paint_quad(
                        PaintQuad::new(dot_disk)
                            .corner_radii(dot_radius)
                            .background(disk_stroke),
                    );
                }

                // 4. Hover vertical marker and point highlights
                if let Some(hover_idx) =
                    hover_index.filter(|&idx| idx < geom.net_points.len())
                {
                    let hx = bounds.origin.x + scale.pixels(geom.net_points[hover_idx].0);
                    let vline_bounds = Bounds {
                        origin: point(hx, bounds.origin.y),
                        size: size(border_thin, h),
                    };
                    window.paint_quad(PaintQuad::new(vline_bounds).background(marker_color));

                    let net_y = bounds.origin.y + scale.pixels(geom.net_points[hover_idx].1);
                    let disk_y = bounds.origin.y + scale.pixels(geom.disk_points[hover_idx].1);

                    let dot_net = Bounds {
                        origin: point(hx - half_dot, net_y - half_dot),
                        size: size(dot_size, dot_size),
                    };
                    window.paint_quad(
                        PaintQuad::new(dot_net)
                            .corner_radii(dot_radius)
                            .background(net_stroke),
                    );

                    let dot_disk = Bounds {
                        origin: point(hx - half_dot, disk_y - half_dot),
                        size: size(dot_size, dot_size),
                    };
                    window.paint_quad(
                        PaintQuad::new(dot_disk)
                            .corner_radii(dot_radius)
                            .background(disk_stroke),
                    );
                }
            },
        )
        .size_full();

        let container = div()
            .id(self
                .id
                .unwrap_or_else(|| ElementId::Name("speed_chart_canvas".into())))
            .size_full()
            .relative()
            .child(chart);

        if let Some(on_hover) = self.on_hover {
            let sample_count = samples.len().min(MAX_CHART_SAMPLES);
            let bounds_cell_for_move = bounds_cell.clone();
            let last_hovered = Rc::new(Cell::new(None));
            let last_hovered_for_move = last_hovered.clone();
            let last_hovered_for_exit = last_hovered.clone();
            let on_hover_move = on_hover.clone();
            let on_hover_exit = on_hover.clone();

            container
                .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                    let mut current = last_hovered_for_move.get();
                    let changed = dispatch_chart_hover(
                        event.position,
                        bounds_cell_for_move.get(),
                        sample_count,
                        &mut current,
                        |idx| on_hover_move(idx, window, cx),
                    );
                    if changed {
                        last_hovered_for_move.set(current);
                    }
                })
                .on_mouse_exit(move |_event: &MouseExitEvent, window, cx| {
                    if last_hovered_for_exit.get().is_some() {
                        last_hovered_for_exit.set(None);
                        on_hover_exit(None, window, cx);
                    }
                })
                .on_hover(move |is_hovered: &bool, window, cx| {
                    if !*is_hovered && last_hovered.get().is_some() {
                        last_hovered.set(None);
                        on_hover(None, window, cx);
                    }
                })
        } else {
            container
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_geometry_preserves_precision_above_16mb_s() {
        let samples = vec![
            TelemetrySample {
                net_bps: 500_000_000,
                disk_bps: 250_000_000,
            },
            TelemetrySample {
                net_bps: 1_000_000_000,
                disk_bps: 999_999_900,
            },
        ];

        let geom = ChartGeometry::from_samples(&samples, 100.0, 100.0);
        assert_eq!(geom.max_bytes_per_sec, 1_000_000_000);
        assert!((geom.net_points[0].1 - 50.0).abs() < 1e-4);
        assert!((geom.disk_points[0].1 - 75.0).abs() < 1e-4);
        assert!((geom.net_points[1].1 - 0.0).abs() < 1e-4);
        assert!(geom.disk_points[1].1 > 0.0);
    }
}
