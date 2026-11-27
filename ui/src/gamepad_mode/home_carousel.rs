use gpui::prelude::FluentBuilder;
use gpui::{
    Animation, AnimationExt, AnyElement, BoxShadow, ImageSource, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, StatefulInteractiveElement, Styled, StyledImage, div,
    ease_out_quint, img, linear_color_stop, linear_gradient, point, svg,
};
use hyperx_components::tokens::DesignTokens;

use crate::assets::CachedImageHandle;
use crate::render_game_icon_badge;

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
}

/// Computes deterministic bottom-anchored card rectangle for the focused card to anchor the Shared-Element Morph.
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
    let pad_bottom = f32::from(t.scale.space_xxl());

    let mut x = pad_x;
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
        x,
        y,
        width,
        height,
    }
}

/// Convenience helper using standard 720p reference viewport height for unit tests.
pub fn carousel_card_rect(card_idx: usize, focused_idx: usize, t: &DesignTokens) -> CardRect {
    carousel_card_rect_in_viewport(card_idx, focused_idx, t.scale.window_min_height_px, t)
}

#[allow(clippy::too_many_arguments)]
pub fn render_home_carousel(
    items: &[CarouselCardItem],
    focused_index: usize,
    prev_focused_index: usize,
    focus_anim_gen: usize,
    morph_hidden_card_idx: Option<usize>,
    home_hidden_for_detail: bool,
    on_select_card: impl Fn(usize, &mut gpui::Window, &mut gpui::App) + Clone + 'static,
    on_open_add_game: impl Fn(&mut gpui::Window, &mut gpui::App) + Clone + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let focused_item = items.get(focused_index);
    let focus_dur = t.motion.card_focus();
    let unfocused_w = f32::from(t.scale.gamepad_card_width());
    let unfocused_h = f32::from(t.scale.gamepad_card_height());
    let focused_w = f32::from(t.scale.gamepad_card_focused_width());
    let focused_h = f32::from(t.scale.gamepad_card_focused_height());

    let focus_shadow = vec![BoxShadow {
        color: t.colors.accent_glow.into(),
        offset: point(t.scale.pixels(0.0), t.scale.pixels(4.0)),
        blur_radius: t.scale.space_xl(),
        spread_radius: t.scale.border_focus(),
        inset: false,
    }];

    let card_shadow_idle = vec![BoxShadow {
        color: t.colors.bg_overlay_dim.into(),
        offset: point(t.scale.pixels(0.0), t.scale.space_sm()),
        blur_radius: t.scale.space_xl(),
        spread_radius: t.scale.pixels(0.0),
        inset: false,
    }];

    let content = div()
        .w_full()
        .flex_1()
        .relative()
        .flex()
        .flex_col()
        .justify_end()
        .when(home_hidden_for_detail, |this| this.opacity(0.0))
        // Cinematic bottom vignette scrim so hero title & description read crisply over bright artwork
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
                .px(t.scale.space_xxl())
                .pb(t.scale.space_xxl())
                .flex()
                .flex_col()
                .gap(t.scale.space_lg())
                // Hero Caption: 64x64 icon + Game Title + short description ONLY (smooth crossfade on focus change)
                .child(render_hero_caption(focused_item, focus_anim_gen, t))
                // Single horizontal row of 16:10 Wide Poster Cards + Add/Import card at end
                .child(
                    div()
                        .w_full()
                        .h(t.scale.gamepad_card_focused_height())
                        .flex()
                        .items_end()
                        .gap(t.scale.gamepad_card_gap())
                        .children(items.iter().enumerate().map(|(idx, item)| {
                            let is_focused = idx == focused_index;
                            let was_focused = idx == prev_focused_index;
                            let on_select = on_select_card.clone();

                            let from_w = if was_focused { focused_w } else { unfocused_w };
                            let to_w = if is_focused { focused_w } else { unfocused_w };
                            let from_h = if was_focused { focused_h } else { unfocused_h };
                            let to_h = if is_focused { focused_h } else { unfocused_h };
                            let should_animate =
                                focus_anim_gen > 0 && (is_focused != was_focused);

                            let icon_size = if is_focused {
                                t.scale.gamepad_card_icon_focused()
                            } else {
                                t.scale.gamepad_card_icon()
                            };

                            let card = div()
                                .id(("gamepad-carousel-card", idx))
                                .cursor_pointer()
                                .when(morph_hidden_card_idx == Some(idx), |d| d.opacity(0.0))
                                .w(t.scale.pixels(to_w))
                                .h(t.scale.pixels(to_h))
                                .flex_shrink_0()
                                .relative()
                                .rounded(t.radius.card_gamepad())
                                .overflow_hidden()
                                .bg(t.colors.bg_gamepad_card)
                                .border_2()
                                .border_color(if is_focused {
                                    t.colors.border_gamepad_card_focus
                                } else {
                                    t.colors.border_subtle
                                })
                                .shadow(if is_focused {
                                    focus_shadow.clone()
                                } else {
                                    card_shadow_idle.clone()
                                })
                                .on_click(move |_, window, cx| on_select(idx, window, cx))
                                // Full-bleed poster artwork decoded to GPU RenderImage
                                .when_some(item.poster_image.clone(), |this, handle| {
                                    this.child(
                                        img(ImageSource::Render(handle))
                                            .absolute()
                                            .inset_0()
                                            .size_full()
                                            .rounded(t.radius.card_gamepad())
                                            .object_fit(ObjectFit::Cover),
                                    )
                                })
                                // Smooth transparent-to-dark bottom gradient + small game icon + title ONLY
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
                                        .child(render_game_icon_badge(
                                            item.icon_path.as_deref(),
                                            icon_size,
                                            t.radius.md,
                                            t.scale.icon_sm(),
                                            t.colors.bg_surface_elevated,
                                            t,
                                        ))
                                        .child(
                                            div()
                                                .when(is_focused, |d| {
                                                    d.text_base()
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                })
                                                .when(!is_focused, |d| {
                                                    d.text_sm()
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                })
                                                .text_color(t.colors.text_primary)
                                                .truncate()
                                                .child(item.title.clone()),
                                        ),
                                );

                            if should_animate {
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
                            }
                        }))
                        // + Add / Import Game card at end (matches unfocused card height 155px, grows smoothly if focused)
                        .child({
                            let is_focused = focused_index >= items.len();
                            let was_focused = prev_focused_index >= items.len();
                            let from_w = if was_focused { focused_w } else { unfocused_w };
                            let to_w = if is_focused { focused_w } else { unfocused_w };
                            let from_h = if was_focused { focused_h } else { unfocused_h };
                            let to_h = if is_focused { focused_h } else { unfocused_h };
                            let should_animate =
                                focus_anim_gen > 0 && (is_focused != was_focused);

                            let add_card = div()
                                .id("gamepad-carousel-add-card")
                                .cursor_pointer()
                                .w(t.scale.pixels(to_w))
                                .h(t.scale.pixels(to_h))
                                .flex_shrink_0()
                                .rounded(t.radius.card_gamepad())
                                .bg(t.colors.bg_hud_pill)
                                .border_2()
                                .border_color(if is_focused {
                                    t.colors.border_gamepad_card_focus
                                } else {
                                    t.colors.border_strong
                                })
                                .when(is_focused, |d| d.shadow(focus_shadow.clone()))
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap(t.scale.space_sm())
                                .on_click(move |_, window, cx| on_open_add_game(window, cx))
                                .child(
                                    div()
                                        .size(t.scale.gamepad_add_icon_box())
                                        .rounded(t.radius.md)
                                        .bg(t.colors.accent_soft)
                                        .border_1()
                                        .border_color(t.colors.border_subtle)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            svg()
                                                .path("icons/plus.svg")
                                                .size(t.scale.icon_md())
                                                .text_color(t.colors.accent_primary),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.colors.text_secondary)
                                        .child("Add / Import Game"),
                                );

                            if should_animate {
                                add_card
                                    .with_animation(
                                        ("gp-add-card-focus", focus_anim_gen),
                                        Animation::new(focus_dur).with_easing(ease_out_quint()),
                                        move |this, delta| {
                                            let w = from_w + (to_w - from_w) * delta;
                                            let h = from_h + (to_h - from_h) * delta;
                                            this.w(gpui::Pixels::from(w)).h(gpui::Pixels::from(h))
                                        },
                                    )
                                    .into_any_element()
                            } else {
                                add_card.into_any_element()
                            }
                        }),
                ),
        );

    content.into_any_element()
}

fn render_hero_caption(
    item: Option<&CarouselCardItem>,
    focus_anim_gen: usize,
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
                    .child("Add or Import a Game"),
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
                .child(render_game_icon_badge(
                    item.icon_path.as_deref(),
                    t.scale.gamepad_hero_icon(),
                    t.radius.card_gamepad(),
                    t.scale.icon_lg(),
                    t.colors.bg_surface_elevated,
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
                            .text_sm()
                            .text_color(t.colors.text_secondary)
                            .line_clamp(2)
                            .child(item.description.clone()),
                    )
                }),
        );

    if focus_anim_gen > 0 {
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
    use hyperx_components::tokens::DesignTokens;

    #[test]
    fn carousel_card_rect_computes_deterministic_morph_origin() {
        let t = DesignTokens::default();
        let rect = carousel_card_rect(0, 0, &t);
        assert_eq!(rect.width, 356.0);
        assert_eq!(rect.height, 222.0);
        assert!(rect.x >= 0.0);
        assert!(rect.y >= 0.0);
    }
}
