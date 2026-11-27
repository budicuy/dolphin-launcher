use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage, div, img, svg,
};
use hyperx_components::tokens::DesignTokens;

use crate::render_game_icon_badge;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone)]
pub struct CarouselCardItem {
    pub title: String,
    pub description: String,
    pub icon_path: Option<String>,
    pub poster_path: Option<String>,
}

/// Computes deterministic card rectangle for the focused card to anchor the Shared-Element Morph.
pub fn carousel_card_rect(card_idx: usize, focused_idx: usize, t: &DesignTokens) -> CardRect {
    let focused_w = f32::from(t.scale.gamepad_card_focused_width());
    let focused_h = f32::from(t.scale.gamepad_card_focused_height());
    let unfocused_w = f32::from(t.scale.gamepad_card_width());
    let unfocused_h = f32::from(t.scale.gamepad_card_height());
    let gap = f32::from(t.scale.gamepad_card_gap());
    let base_x = 48.0_f32;
    let base_y = 420.0_f32;

    let mut x = base_x;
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
    let _ = t;

    CardRect {
        x,
        y: base_y,
        width,
        height,
    }
}

pub fn render_home_carousel(
    items: &[CarouselCardItem],
    focused_index: usize,
    on_select_card: impl Fn(usize, &mut gpui::Window, &mut gpui::App) + Clone + 'static,
    on_open_add_game: impl Fn(&mut gpui::Window, &mut gpui::App) + Clone + 'static,
    t: &DesignTokens,
) -> AnyElement {
    let focused_item = items.get(focused_index);

    div()
        .w_full()
        .flex_1()
        .flex()
        .flex_col()
        .justify_end()
        .px(t.scale.space_xl())
        .pb(t.scale.space_xl())
        .gap(t.scale.space_lg())
        // Hero Caption: 64x64 icon + Game Title + short description ONLY
        .child(render_hero_caption(focused_item, t))
        // Single horizontal row of 16:10 Wide Poster Cards + Add/Import card at end
        .child(
            div()
                .w_full()
                .flex()
                .items_end()
                .gap(t.scale.space_md())
                .overflow_hidden()
                .children(items.iter().enumerate().map(|(idx, item)| {
                    let is_focused = idx == focused_index;
                    let card_w = if is_focused {
                        t.scale.gamepad_card_focused_width()
                    } else {
                        t.scale.gamepad_card_width()
                    };
                    let card_h = if is_focused {
                        t.scale.gamepad_card_focused_height()
                    } else {
                        t.scale.gamepad_card_height()
                    };
                    let on_select = on_select_card.clone();

                    div()
                        .id(("gamepad-carousel-card", idx))
                        .cursor_pointer()
                        .w(card_w)
                        .h(card_h)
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
                        .on_click(move |_, window, cx| on_select(idx, window, cx))
                        .when_some(item.poster_path.clone(), |this, poster| {
                            this.child(
                                img(poster)
                                    .size_full()
                                    .rounded(t.radius.card_gamepad())
                                    .object_fit(ObjectFit::Cover),
                            )
                        })
                        // Bottom gradient + small game icon + game title ONLY
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .p(t.scale.space_sm())
                                .bg(t.colors.bg_sidebar)
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xs())
                                .child(render_game_icon_badge(
                                    item.icon_path.as_deref(),
                                    t.scale.pixels(24.0),
                                    t.radius.card_gamepad(),
                                    t.scale.icon_sm(),
                                    t.colors.bg_surface,
                                    t,
                                ))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.colors.text_primary)
                                        .truncate()
                                        .child(item.title.clone()),
                                ),
                        )
                }))
                // + Add / Import Game card at end
                .child({
                    let is_focused = focused_index >= items.len();
                    let card_w = if is_focused {
                        t.scale.gamepad_card_focused_width()
                    } else {
                        t.scale.gamepad_card_width()
                    };
                    let card_h = if is_focused {
                        t.scale.gamepad_card_focused_height()
                    } else {
                        t.scale.gamepad_card_height()
                    };
                    div()
                        .id("gamepad-carousel-add-card")
                        .cursor_pointer()
                        .w(card_w)
                        .h(card_h)
                        .flex_shrink_0()
                        .rounded(t.radius.card_gamepad())
                        .bg(t.colors.bg_gamepad_card)
                        .border_2()
                        .border_color(if is_focused {
                            t.colors.border_gamepad_card_focus
                        } else {
                            t.colors.border_subtle
                        })
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(t.scale.space_sm())
                        .on_click(move |_, window, cx| on_open_add_game(window, cx))
                        .child(
                            svg()
                                .path("icons/plus.svg")
                                .size(t.scale.icon_lg())
                                .text_color(t.colors.text_primary),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .child("Add / Import Game"),
                        )
                }),
        )
        .into_any_element()
}

fn render_hero_caption(item: Option<&CarouselCardItem>, t: &DesignTokens) -> AnyElement {
    let Some(item) = item else {
        return div()
            .flex()
            .items_center()
            .gap(t.scale.space_md())
            .child(
                div()
                    .text_xl()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_primary)
                    .child("Add or Import a Game"),
            )
            .into_any_element();
    };

    div()
        .flex()
        .items_center()
        .gap(t.scale.space_md())
        .max_w(t.scale.pixels(680.0))
        .child(render_game_icon_badge(
            item.icon_path.as_deref(),
            t.scale.gamepad_hero_icon(),
            t.radius.card_gamepad(),
            t.scale.icon_lg(),
            t.colors.bg_surface_elevated,
            t,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(t.scale.space_xxs())
                .child(
                    div()
                        .text_2xl()
                        .font_weight(gpui::FontWeight::BOLD)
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
        )
        .into_any_element()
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
