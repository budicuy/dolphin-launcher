use gpui::prelude::FluentBuilder;
use gpui::{
    div, ease_out_quint, img, linear_color_stop, linear_gradient, point, Animation,
    AnimationExt, AnyElement, BoxShadow, CursorStyle, ImageSource, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ObjectFit, ParentElement, RenderOnce,
    ScrollWheelEvent, StatefulInteractiveElement, Styled, StyledImage,
};
use dolphin_components::LocaleExt;
use dolphin_components::focus::{
    FocusCallback, FocusDirection, FocusGroup, FocusGroupHandler, FocusNode, FocusNodeId,
    FocusRole, SpilloverPolicy,
};
use dolphin_components::tokens::{DesignTokens, focus_glow_shadow};
use dolphin_components::ComponentSfxEvent;
use dolphin_ui_controllers::gamepad_ui::CardMorphPhase;

#[derive(gpui::IntoElement)]
struct LocalizedText {
    key: &'static str,
}

impl RenderOnce for LocalizedText {
    fn render(self, _window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        cx.tr(self.key)
    }
}

use crate::assets::CachedImageHandle;
use crate::render_game_icon_badge_with_grayscale;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone)]
pub struct CarouselCardItem {
    pub title: String,
    pub description: String,
    pub icon_path: Option<String>,
    pub poster_image: Option<CachedImageHandle>,
    pub is_installed: bool,
    pub is_local_game: bool,
}

/// Returns the vertical bleed padding (`px`) reserved inside the carousel viewport so
/// `focus_glow_shadow` is never clipped at the top or bottom card edges.
pub(crate) fn carousel_viewport_glow_pad(t: &DesignTokens) -> gpui::Pixels {
    t.scale.space_xl()
}

/// Returns the gap (`px`) between the hero caption and carousel viewport so the viewport's
/// negative top margin never overlaps the hero caption hit-box.
pub(crate) fn carousel_caption_gap(t: &DesignTokens) -> gpui::Pixels {
    t.scale.space_xl()
}

/// Returns the horizontal stride (`px`) between adjacent cards in the Gamepad Mode carousel.
pub fn carousel_step_px(t: &DesignTokens) -> f32 {
    f32::from(t.scale.gamepad_card_width()) + f32::from(t.scale.gamepad_card_gap())
}

/// Computes the horizontal scroll offset (`px`) of the carousel track so the focused card glides
/// into the prime left-anchor focal slot while earlier cards smoothly slide past the left edge.
pub fn carousel_track_offset(focused_idx: usize, t: &DesignTokens) -> f32 {
    if focused_idx == 0 {
        return 0.0;
    }
    let step = carousel_step_px(t);
    (focused_idx as f32 * step - 44.0).max(0.0)
}

/// Computes deterministic bottom-anchored on-screen card rectangle for the focused card
/// (accounting for the live horizontal track offset and bottom controller guide bar).
pub fn carousel_card_rect_in_viewport(
    card_idx: usize,
    focused_idx: usize,
    viewport_height: f32,
    t: &DesignTokens,
) -> CardRect {
    let focused_w = f32::from(t.scale.gamepad_card_focused_width());
    let focused_h = f32::from(t.scale.gamepad_card_focused_height());
    let unfocused_w = f32::from(t.scale.gamepad_card_width());
    let unfocused_h = f32::from(t.scale.gamepad_card_height());
    let gap = f32::from(t.scale.gamepad_card_gap());
    let pad_x = f32::from(t.scale.space_xxl());
    let pad_bottom = f32::from(t.scale.space_xl()) + f32::from(t.scale.gamepad_guide_bar_height());
    let track_offset = carousel_track_offset(focused_idx, t);

    let mut x = pad_x - track_offset;
    for i in 0..card_idx {
        let w = if i == focused_idx {
            focused_w
        } else {
            unfocused_w
        };
        x += w + gap;
    }

    let (width, height) = if card_idx == focused_idx {
        (focused_w, focused_h)
    } else {
        (unfocused_w, unfocused_h)
    };

    let y = (viewport_height - pad_bottom - height).max(0.0);

    CardRect {
        x: x.max(0.0),
        y,
        width,
        height,
    }
}

/// Convenience helper using standard 720p reference viewport height for unit tests.
pub fn carousel_card_rect(card_idx: usize, focused_idx: usize, t: &DesignTokens) -> CardRect {
    carousel_card_rect_in_viewport(card_idx, focused_idx, t.scale.window_min_height_px, t)
}

/// Computes continuous `[0.0, 1.0]` focus weight for card `idx` relative to a continuous
/// `virtual_focused_idx` (Steam Big Picture style smooth grow/shrink while dragging).
pub fn carousel_card_focus_weight(idx: usize, virtual_focused_idx: f32) -> f32 {
    let linear = (1.0 - (idx as f32 - virtual_focused_idx).abs()).clamp(0.0, 1.0);
    // Smoothstep easing so cards ease into/out of full size without sharp corners
    linear * linear * (3.0 - 2.0 * linear)
}

#[allow(clippy::too_many_arguments)]
pub fn render_home_carousel(
    items: &[CarouselCardItem],
    focused_index: usize,
    prev_focused_index: usize,
    focus_anim_gen: usize,
    morph_hidden_card_idx: Option<usize>,
    detail_morph_phase: CardMorphPhase,
    morph_gen: usize,
    drag_offset_px: f32,
    is_dragging: bool,
    snap_from_offset: Option<f32>,
    snap_from_virtual_idx: Option<f32>,
    carousel_ring_focused: bool,
    virtual_handler: Option<FocusGroupHandler>,
    on_activate_focused: Option<FocusCallback>,
    on_select_card: impl Fn(usize, &mut gpui::Window, &mut gpui::App) + Clone + 'static,
    on_drag_start: impl Fn(&MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    on_scroll_wheel: impl Fn(&ScrollWheelEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let focused_item = items.get(focused_index);
    let focus_dur = t.motion.card_focus();
    let track_dur = t.motion.card_morph();
    let unfocused_w = f32::from(t.scale.gamepad_card_width());
    let unfocused_h = f32::from(t.scale.gamepad_card_height());
    let focused_w = f32::from(t.scale.gamepad_card_focused_width());
    let focused_h = f32::from(t.scale.gamepad_card_focused_height());
    let step_px = carousel_step_px(t).max(1.0);

    let morph_active = detail_morph_phase != CardMorphPhase::Closed;
    let active_drag = is_dragging || drag_offset_px.abs() > 0.5;
    let prev_track_offset = snap_from_offset.unwrap_or_else(|| carousel_track_offset(prev_focused_index, t));
    let next_track_offset = carousel_track_offset(focused_index, t);
    let track_should_slide = !morph_active
        && !active_drag
        && focus_anim_gen > 0
        && (prev_track_offset - next_track_offset).abs() > 0.5;

    let max_idx_f = items.len().saturating_sub(1) as f32;
    let virtual_drag_idx = (focused_index as f32 - drag_offset_px / step_px).clamp(0.0, max_idx_f);
    let start_virtual_idx = snap_from_virtual_idx.unwrap_or(prev_focused_index as f32);

    let card_shadow_idle = vec![BoxShadow {
        color: t.colors.bg_overlay_dim.into(),
        offset: point(t.scale.pixels(0.0), t.scale.space_sm()),
        blur_radius: t.scale.space_xl(),
        spread_radius: t.scale.pixels(0.0),
        inset: false,
    }];

    // Sliding horizontal track (can glide smoothly off left & right screen edges!)
    let track_base = div()
        .id("gamepad-carousel-track")
        .pl(t.scale.space_xxl())
        .pr(t.scale.space_xxl())
        .h(t.scale.gamepad_card_focused_height())
        .flex()
        .items_end()
        .gap(t.scale.gamepad_card_gap())
        .when(!track_should_slide, |this| {
            this.ml(gpui::Pixels::from(-next_track_offset + drag_offset_px))
        })
        .children(items.iter().enumerate().map(|(idx, item)| {
            let is_focused = idx == focused_index;
            let on_select = on_select_card.clone();

            let (from_weight, to_weight) = if active_drag {
                let w = carousel_card_focus_weight(idx, virtual_drag_idx);
                (w, w)
            } else {
                (
                    carousel_card_focus_weight(idx, start_virtual_idx),
                    if is_focused { 1.0 } else { 0.0 },
                )
            };

            let from_w = unfocused_w + (focused_w - unfocused_w) * from_weight;
            let to_w = unfocused_w + (focused_w - unfocused_w) * to_weight;
            let from_h = unfocused_h + (focused_h - unfocused_h) * from_weight;
            let to_h = unfocused_h + (focused_h - unfocused_h) * to_weight;
            let should_animate = !morph_active
                && !active_drag
                && focus_anim_gen > 0
                && (from_weight - to_weight).abs() > 0.01;

            let visual_focused = if active_drag {
                to_weight >= 0.5
            } else {
                is_focused
            };
            let icon_size = if visual_focused {
                t.scale.gamepad_card_icon_focused()
            } else {
                t.scale.gamepad_card_icon()
            };

            let hide_card_for_morph = morph_hidden_card_idx == Some(idx)
                && detail_morph_phase != CardMorphPhase::Collapsing;

            let activate_focused_cb = on_activate_focused.clone();
            let card = div()
                .id(("gamepad-carousel-card", idx))
                .cursor(if is_dragging {
                    CursorStyle::ClosedHand
                } else {
                    CursorStyle::PointingHand
                })
                .when(hide_card_for_morph, |d| d.opacity(0.0))
                .w(t.scale.pixels(to_w))
                .h(t.scale.pixels(to_h))
                .flex_shrink_0()
                .relative()
                .rounded(t.radius.card_gamepad())
                .overflow_hidden()
                .bg(t.colors.bg_gamepad_card)
                .border_2()
                .border_color(if is_focused && carousel_ring_focused {
                    t.colors.border_focus
                } else if visual_focused {
                    if item.is_installed {
                        t.colors.border_gamepad_card_focus
                    } else {
                        t.colors.border_strong
                    }
                } else {
                    t.colors.border_subtle
                })
                .shadow(if is_focused && carousel_ring_focused {
                    focus_glow_shadow(t)
                } else {
                    card_shadow_idle.clone()
                })
                .on_click(move |_, window, cx| on_select(idx, window, cx))
                .child(match item.poster_image.clone() {
                    Some(handle) => img(ImageSource::Render(handle))
                        .absolute()
                        .inset_0()
                        .size_full()
                        .rounded(t.radius.card_gamepad())
                        .object_fit(ObjectFit::Cover)
                        .grayscale(!item.is_installed)
                        .into_any_element(),
                    None if item.is_local_game => img("backgrounds/setup-wall.jpg")
                        .absolute()
                        .inset_0()
                        .size_full()
                        .rounded(t.radius.card_gamepad())
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    None => div().into_any_element(),
                })
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .pt(t.scale.space_xxl())
                        .pb(t.scale.space_md())
                        .px(t.scale.space_md())
                        .bg(linear_gradient(
                            180.0,
                            linear_color_stop(t.colors.transparent, 0.0),
                            linear_color_stop(t.colors.bg_canvas, 1.0),
                        ))
                        .flex()
                        .items_center()
                        .gap(t.scale.space_sm())
                        .child(render_game_icon_badge_with_grayscale(
                            item.icon_path.as_deref(),
                            icon_size,
                            t.radius.md,
                            t.scale.icon_sm(),
                            t.colors.bg_surface_elevated,
                            !item.is_installed,
                            t,
                        ))
                        .child(
                            div()
                                .when(visual_focused, |d| {
                                    d.text_size(t.typography.body())
                                        .font_weight(gpui::FontWeight::BOLD)
                                })
                                .when(!visual_focused, |d| {
                                    d.text_size(t.typography.sm())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                })
                                .text_color(if item.is_installed {
                                    t.colors.text_primary
                                } else {
                                    t.colors.text_muted
                                })
                                .truncate()
                                .child(item.title.clone()),
                        ),
                );

            let card_el: AnyElement = if should_animate {
                card.with_animation(
                    ("gp-card-focus", idx * 1024 + (focus_anim_gen % 1024)),
                    Animation::new(focus_dur).with_easing(ease_out_quint()),
                    move |this, delta| {
                        let w = from_w + (to_w - from_w) * delta;
                        let h = from_h + (to_h - from_h) * delta;
                        this.w(gpui::Pixels::from(w)).h(gpui::Pixels::from(h))
                    },
                )
                .into_any_element()
            } else {
                card.into_any_element()
            };

            // Keep `gamepad.carousel.active` registered while DetailView Overlay is open so
            // `repair_active()` never reassigns `gamepad_home`'s active node to a TopBar chip.
            if is_focused {
                let mut node = FocusNode::new(
                    FocusNodeId::from("gamepad.carousel.active"),
                    FocusRole::Action,
                    card_el,
                )
                .activate_sfx(Some(ComponentSfxEvent::Confirm));
                if let Some(cb) = activate_focused_cb {
                    node = node.on_activate(move |w, cx| cb(w, cx));
                }
                node.into_any_element()
            } else {
                card_el
            }
        }));

    let track_el: AnyElement = if track_should_slide {
        track_base
            .with_animation(
                ("gp-carousel-track", focus_anim_gen),
                Animation::new(track_dur).with_easing(ease_out_quint()),
                move |this, delta| {
                    let cur_offset =
                        prev_track_offset + (next_track_offset - prev_track_offset) * delta;
                    this.ml(gpui::Pixels::from(-cur_offset))
                },
            )
            .into_any_element()
    } else {
        track_base.into_any_element()
    };

    let content = div()
        .id("gamepad-home-carousel-content")
        .w_full()
        .flex_1()
        .relative()
        .overflow_hidden()
        .flex()
        .flex_col()
        .justify_end()
        // Cinematic bottom vignette scrim behind Hero Caption & Carousel
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(t.scale.gamepad_downloads_drawer_max_height())
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(t.colors.transparent, 0.0),
                    linear_color_stop(t.colors.bg_canvas, 1.0),
                )),
        )
        .child(
            div()
                .w_full()
                .relative()
                .pb(t.scale.space_xl())
                .mb(t.scale.gamepad_guide_bar_height())
                .flex()
                .flex_col()
                .gap(carousel_caption_gap(t))
                // Hero Caption aligned cleanly at left margin
                .child(div().px(t.scale.space_xxl()).child(render_hero_caption(
                    focused_item,
                    focus_anim_gen,
                    !morph_active,
                    t,
                )))
                // Full-bleed carousel viewport allowing cards to slide smoothly off left/right screen edges
                // with direct mouse grab-drag, wheel scroll, and touchscreen horizontal swipe.
                // Vertical padding + canceling negative margin keep focus glow shadows unclipped above/below.
                .child({
                    let glow_pad = carousel_viewport_glow_pad(t);
                    let viewport = div()
                        .id("gamepad-carousel-viewport")
                        .w_full()
                        .py(glow_pad)
                        .my(-glow_pad)
                        .overflow_hidden()
                        .cursor(if is_dragging {
                            CursorStyle::ClosedHand
                        } else {
                            CursorStyle::OpenHand
                        })
                        .on_mouse_down(MouseButton::Left, on_drag_start)
                        .on_scroll_wheel(on_scroll_wheel)
                        .child(track_el);
                    let mut group = FocusGroup::new("gamepad.carousel", viewport).spillover(
                        FocusDirection::Up,
                        "gamepad.topbar",
                        SpilloverPolicy::LastFocusedOrNearest,
                    );
                    if let Some(handler) = virtual_handler {
                        group = group.virtual_handler(handler);
                    }
                    group
                }),
        );

    let fade_dur = if morph_active {
        t.motion.card_morph()
    } else {
        std::time::Duration::ZERO
    };
    content
        .with_animation(
            ("gp-home-detail-fade", morph_gen),
            Animation::new(fade_dur).with_easing(ease_out_quint()),
            move |this, delta| {
                let opacity = match detail_morph_phase {
                    CardMorphPhase::Closed => 1.0,
                    CardMorphPhase::Open => 0.0,
                    CardMorphPhase::Expanding => (1.0 - delta).clamp(0.0, 1.0),
                    CardMorphPhase::Collapsing => delta.clamp(0.0, 1.0),
                };
                this.opacity(opacity)
            },
        )
        .into_any_element()
}

fn render_hero_caption(
    item: Option<&CarouselCardItem>,
    focus_anim_gen: usize,
    animate_caption: bool,
    t: &DesignTokens,
) -> AnyElement {
    let Some(item) = item else {
        return div()
            .flex()
            .items_center()
            .gap(t.scale.space_md())
            .child(
                div()
                    .text_size(t.scale.gamepad_hero_title())
                    .font_weight(gpui::FontWeight::EXTRA_BOLD)
                    .text_color(t.colors.text_primary)
                    .child(LocalizedText {
                        key: "home.add_or_import_game",
                    }),
            )
            .into_any_element();
    };

    let caption_shadow = vec![BoxShadow {
        color: t.colors.bg_overlay_dim.into(),
        offset: point(t.scale.pixels(0.0), t.scale.space_sm()),
        blur_radius: t.scale.space_xl(),
        spread_radius: t.scale.pixels(0.0),
        inset: false,
    }];

    let caption = div()
        .id("gamepad-hero-caption")
        .flex()
        .items_center()
        .gap(t.scale.space_lg())
        .max_w(t.scale.gamepad_hero_caption_max_w())
        .child(
            div()
                .rounded(t.radius.card_gamepad())
                .shadow(caption_shadow)
                .child(render_game_icon_badge_with_grayscale(
                    item.icon_path.as_deref(),
                    t.scale.gamepad_hero_icon(),
                    t.radius.card_gamepad(),
                    t.scale.icon_lg(),
                    t.colors.bg_surface_elevated,
                    !item.is_installed,
                    t,
                )),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(t.scale.space_xxs())
                .child(
                    div()
                        .text_size(t.scale.gamepad_hero_title())
                        .line_height(t.scale.gamepad_hero_title())
                        .font_weight(gpui::FontWeight::EXTRA_BOLD)
                        .text_color(t.colors.text_primary)
                        .child(item.title.clone()),
                )
                .when(!item.description.trim().is_empty(), |this| {
                    this.child(
                        div()
                            .text_size(t.typography.sm())
                            .text_color(t.colors.text_secondary)
                            .line_clamp(2)
                            .child(item.description.clone()),
                    )
                }),
        );

    if animate_caption && focus_anim_gen > 0 {
        let dur = t.motion.card_focus();
        caption
            .with_animation(
                ("gp-hero-caption-fade", focus_anim_gen),
                Animation::new(dur).with_easing(ease_out_quint()),
                |this, delta| {
                    let lift = (1.0 - delta) * 10.0;
                    this.opacity(delta.clamp(0.0, 1.0))
                        .mt(gpui::Pixels::from(lift))
                },
            )
            .into_any_element()
    } else {
        caption.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolphin_components::tokens::DesignTokens;
use dolphin_ui_controllers::gamepad_ui::CardMorphPhase;

    #[test]
    fn carousel_card_rect_computes_deterministic_morph_origin() {
        let t = DesignTokens::default();
        let rect = carousel_card_rect(0, 0, &t);
        assert_eq!(rect.width, 356.0);
        assert_eq!(rect.height, 222.0);
        assert!(rect.x >= 0.0);
        assert!(rect.y >= 0.0);

        assert_eq!(carousel_track_offset(0, &t), 0.0);
        assert!(carousel_track_offset(1, &t) > 200.0);
        assert!(carousel_track_offset(2, &t) > carousel_track_offset(1, &t));
    }

    #[test]
    fn render_home_carousel_handles_installed_and_uninstalled_items() {
        let t = DesignTokens::default();
        let items = vec![
            CarouselCardItem {
                title: "Installed Game".to_string(),
                description: "Ready to play".to_string(),
                icon_path: None,
                poster_image: None,
                is_installed: true,
                is_local_game: false,
            },
            CarouselCardItem {
                title: "Uninstalled Game".to_string(),
                description: "Available in catalog".to_string(),
                icon_path: None,
                poster_image: None,
                is_installed: false,
                is_local_game: false,
            },
        ];

        let _installed_focused = render_home_carousel(
            &items,
            0,
            0,
            0,
            None,
            CardMorphPhase::Closed,
            0,
            0.0,
            false,
            None,
            None,
            false,
            None,
            None,
            |_, _, _| {},
            |_, _, _| {},
            |_, _, _| {},
            &t,
        );
        let _uninstalled_focused = render_home_carousel(
            &items,
            1,
            0,
            1,
            None,
            CardMorphPhase::Closed,
            0,
            0.0,
            false,
            None,
            None,
            false,
            None,
            None,
            |_, _, _| {},
            |_, _, _| {},
            |_, _, _| {},
            &t,
        );
    }

    #[test]
    fn carousel_card_focus_weight_interpolates_continuously_between_adjacent_cards() {
        assert!((carousel_card_focus_weight(0, 0.0) - 1.0).abs() < 1e-5);
        assert!((carousel_card_focus_weight(1, 0.0) - 0.0).abs() < 1e-5);
        // Halfway between card 0 and card 1 gives equal 0.5 smoothstep weight
        assert!((carousel_card_focus_weight(0, 0.5) - 0.5).abs() < 1e-5);
        assert!((carousel_card_focus_weight(1, 0.5) - 0.5).abs() < 1e-5);
        // Distant cards stay at 0.0
        assert!((carousel_card_focus_weight(3, 0.5) - 0.0).abs() < 1e-5);
    }

    #[test]
    fn carousel_viewport_glow_pad_clears_focus_shadow_bleed() {
        let t = DesignTokens::default();
        let pad = f32::from(carousel_viewport_glow_pad(&t));
        let max_bleed = focus_glow_shadow(&t)
            .into_iter()
            .map(|s| f32::from(s.blur_radius) + f32::from(s.spread_radius))
            .fold(0.0f32, f32::max);
        assert!(
            pad > max_bleed,
            "carousel glow pad ({pad}) must exceed max focus shadow bleed ({max_bleed})"
        );
        let gap = f32::from(carousel_caption_gap(&t));
        assert!(
            gap >= pad,
            "caption gap ({gap}) must clear carousel glow pad ({pad}) so viewport never overlaps hero caption"
        );
    }
}
