//! Full-stage Library page with real-time search, category filters, and visual game cards.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    AppContext, Context, ElementId, Entity, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Render, StatefulInteractiveElement, Styled, StyledImage, Window, div, img,
    linear_color_stop, linear_gradient, px,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::ThemeExt;
use dolphin_components::button::{Button, ButtonSize};
use dolphin_components::text_input::TextInput;
use dolphin_components::tokens::DesignTokens;
use dolphin_domain::ActivePopup;
use dolphin_local_game::library_filter::{LibraryFilter, LibraryGridItem, filter_library_items};
use dolphin_ui_sfx::UiSfxKind;

use crate::entities::{LibraryEntity, NavigationEntity};
use crate::render_game_icon_badge_with_grayscale;

const FILTER_OPTIONS: [(LibraryFilter, &str); 4] = [
    (LibraryFilter::All, "All"),
    (LibraryFilter::Installed, "Installed"),
    (LibraryFilter::Local, "Local"),
    (LibraryFilter::Catalog, "Catalog"),
];

/// Computes responsive `(columns, card_height_px)` for the Library card grid so cards
/// always fill the full available width without leaving trailing empty space on wide/fullscreen windows.
fn compute_library_grid_layout(
    viewport_width_px: f32,
    sidebar_width_px: f32,
    horizontal_padding_px: f32,
    min_card_width_px: f32,
    gap_px: f32,
) -> (u16, f32) {
    let available = (viewport_width_px - sidebar_width_px - horizontal_padding_px * 2.0).max(0.0);
    let cols = if available <= min_card_width_px {
        1
    } else {
        (((available + gap_px) / (min_card_width_px + gap_px)).floor() as u16).clamp(1, 8)
    };
    let col_width = if cols > 0 {
        ((available - gap_px * f32::from(cols.saturating_sub(1))) / f32::from(cols))
            .max(min_card_width_px)
    } else {
        min_card_width_px
    };
    let card_height = (col_width * 0.58).clamp(min_card_width_px * 0.54, min_card_width_px * 0.78);
    (cols, card_height)
}

/// Full-stage Library workspace showing installed, local, and catalog games.
pub struct LibraryView {
    backend: Arc<dyn LauncherBackend>,
    library: Entity<LibraryEntity>,
    navigation: Entity<NavigationEntity>,
    search_input: Entity<TextInput>,
    active_filter: LibraryFilter,
}

impl LibraryView {
    /// Creates a new `LibraryView` observing library and theme updates.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_input = cx.new(|cx| TextInput::new(cx).placeholder("Search games..."));

        cx.observe(&search_input, |_, _, cx| {
            cx.notify();
        })
        .detach();

        cx.observe(&library, |_, _, cx| {
            cx.notify();
        })
        .detach();

        cx.observe_global::<DesignTokens>(|_, cx| {
            cx.notify();
        })
        .detach();

        Self {
            backend,
            library,
            navigation,
            search_input,
            active_filter: LibraryFilter::All,
        }
    }

    fn render_card(
        &self,
        item: LibraryGridItem,
        card_height_px: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = *cx.tokens();
        let card_height = px(card_height_px);

        let bg_layer = match item
            .background_image_path
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            Some(path) => {
                let image = if Path::new(path).is_absolute() {
                    img(PathBuf::from(path))
                } else {
                    img(path.to_string())
                };
                image
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .grayscale(!item.is_installed)
                    .into_any_element()
            }
            None => div()
                .size_full()
                .bg(linear_gradient(
                    135.0,
                    linear_color_stop(t.colors.bg_surface_elevated, 0.0),
                    linear_color_stop(t.colors.bg_canvas, 1.0),
                ))
                .into_any_element(),
        };

        let (status_label, status_bg, status_fg) = if item.is_local_game {
            ("Local", t.colors.accent_primary, t.colors.text_on_accent)
        } else if item.is_installed {
            (
                if item.version_label.trim().is_empty() {
                    "Installed"
                } else {
                    item.version_label.as_str()
                },
                t.colors.success,
                t.colors.text_on_accent,
            )
        } else {
            ("Catalog", t.colors.bg_surface_elevated, t.colors.text_on_accent)
        };

        let status_badge = div()
            .px(t.scale.space_xs())
            .py(t.scale.pixels(2.0))
            .rounded(t.radius.sm)
            .bg(status_bg)
            .border_1()
            .border_color(t.colors.border_subtle)
            .text_size(t.typography.xs())
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(status_fg)
            .child(status_label.to_string());

        let icon_badge = render_game_icon_badge_with_grayscale(
            item.icon_path.as_deref(),
            t.scale.control_height_md(),
            t.radius.md,
            t.scale.icon_md(),
            t.colors.bg_surface_elevated,
            !item.is_installed,
            &t,
        );

        let backend_click = Arc::clone(&self.backend);
        let lib_click = self.library.clone();
        let nav_click = self.navigation.clone();
        let install_id = item.install_id.clone();
        let game_id = item.game_id.clone();

        div()
            .id(ElementId::Name(format!("library_card_{}", item.id).into()))
            .relative()
            .w_full()
            .h(card_height)
            .rounded(t.radius.lg)
            .overflow_hidden()
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
            .cursor_pointer()
            .hover(|s| s.border_color(t.colors.accent_primary))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .child(bg_layer),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(t.colors.transparent, 0.2),
                        linear_color_stop(t.colors.bg_canvas, 0.95),
                    )),
            )
            .child(
                div()
                    .relative()
                    .size_full()
                    .p(t.scale.space_md())
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .justify_end()
                            .child(status_badge),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_sm())
                            .child(icon_badge)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_size(t.typography.body())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(item.title),
                            ),
                    ),
            )
            .on_click(move |_, _, cx| {
                crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                NavigationEntity::update_and_notify(&nav_click, cx, |nav| {
                    nav.show_game_stage();
                });
                if let Some(iid) = install_id.clone() {
                    let b = Arc::clone(&backend_click);
                    cx.spawn(async move |_cx| {
                        let _ = b.select_install(&iid).await;
                    })
                    .detach();
                } else {
                    let gid = game_id.clone();
                    lib_click.update(cx, |lib, cx| {
                        lib.select_catalog_game(gid);
                        cx.notify();
                    });
                }
            })
    }
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let viewport_w: f32 = window.viewport_size().width.into();
        let sidebar_w: f32 = t.scale.sidebar_width().into();
        let pad_x: f32 = t.scale.space_xl().into();
        let min_card_w: f32 = t.scale.pixels(268.0).into();
        let gap_px: f32 = t.scale.space_md().into();
        let (grid_cols, card_height_px) =
            compute_library_grid_layout(viewport_w, sidebar_w, pad_x, min_card_w, gap_px);
        let query = self.search_input.read(cx).text().to_string();
        let items = {
            let lib = self.library.read(cx);
            filter_library_items(&lib.installs, &lib.catalog, self.active_filter, &query)
        };

        let mut filter_pills = div().flex().items_center().gap(t.scale.space_xs());
        for (filter, label) in FILTER_OPTIONS {
            let selected = self.active_filter == filter;
            let mut pill = div()
                .id(ElementId::Name(format!("library_filter_{label}").into()))
                .px(t.scale.space_md())
                .h(t.scale.control_height_sm())
                .flex()
                .items_center()
                .justify_center()
                .rounded(t.radius.full)
                .border_1()
                .text_size(t.typography.xs())
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .cursor_pointer()
                .child(label);

            if selected {
                pill = pill
                    .bg(t.colors.accent_soft)
                    .border_color(t.colors.accent_primary)
                    .text_color(t.colors.accent_primary);
            } else {
                pill = pill
                    .bg(t.colors.bg_surface)
                    .border_color(t.colors.border_subtle)
                    .text_color(t.colors.text_secondary)
                    .hover(|s| {
                        s.bg(t.colors.bg_surface_hover)
                            .border_color(t.colors.border_focus)
                    });
            }

            pill = pill.on_click(cx.listener(move |this, _, _, cx| {
                crate::play_ui_sfx(cx, UiSfxKind::Move);
                this.active_filter = filter;
                cx.notify();
            }));
            filter_pills = filter_pills.child(pill);
        }

        let nav_for_add = self.navigation.clone();
        let add_local_btn = Button::primary("+ Add Local Game")
            .id("library_add_local_game_btn")
            .size(ButtonSize::Md)
            .on_click(move |_, _, cx| {
                crate::play_ui_sfx(cx, UiSfxKind::Confirm);
                NavigationEntity::update_and_notify(&nav_for_add, cx, |nav| {
                    nav.open_popup(ActivePopup::AddLocalGame);
                });
            });

        let header = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .text_size(t.typography.title())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.colors.text_primary)
                            .child("Library"),
                    )
                    .child(add_local_btn),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .w(t.scale.pixels(320.0))
                            .max_w_full()
                            .child(self.search_input.clone()),
                    )
                    .child(filter_pills),
            );

        let content = if items.is_empty() {
            let trimmed = query.trim().to_string();
            let search_input = self.search_input.clone();
            let mut empty_box = div()
                .id("library_empty_state")
                .flex_1()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(t.scale.space_md())
                .py(t.scale.space_xl());

            if !trimmed.is_empty() {
                empty_box = empty_box
                    .child(
                        div()
                            .text_size(t.typography.body())
                            .text_color(t.colors.text_secondary)
                            .child(format!("No games match '{trimmed}'")),
                    )
                    .child(
                        Button::secondary("Clear Search")
                            .id("library_clear_search_btn")
                            .size(ButtonSize::Md)
                            .on_click(move |_, _, cx| {
                                crate::play_ui_sfx(cx, UiSfxKind::Back);
                                search_input.update(cx, |input, cx| {
                                    input.set_text("", cx);
                                });
                            }),
                    );
            } else {
                empty_box = empty_box.child(
                    div()
                        .text_size(t.typography.body())
                        .text_color(t.colors.text_secondary)
                        .child("No games in this category yet."),
                );
            }
            empty_box.into_any_element()
        } else {
            let mut grid = div()
                .id("library_cards_grid")
                .w_full()
                .grid()
                .grid_cols(grid_cols)
                .gap(t.scale.space_md())
                .pb(t.scale.space_xl());
            for item in items {
                grid = grid.child(self.render_card(item, card_height_px, cx));
            }
            grid.into_any_element()
        };

        div()
            .id("library_view_root")
            .size_full()
            .bg(t.colors.bg_canvas)
            .pt(t.scale.control_height_lg() + t.scale.space_lg())
            .px(t.scale.space_xl())
            .pb(t.scale.space_lg())
            .flex()
            .flex_col()
            .gap(t.scale.space_lg())
            .child(header)
            .child(
                div()
                    .id("library_view_scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(content),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::compute_library_grid_layout;

    #[test]
    fn compute_library_grid_layout_scales_columns_responsively_across_viewports() {
        let (cols_compact, h_compact) =
            compute_library_grid_layout(960.0, 64.0, 32.0, 268.0, 16.0);
        let (cols_medium, _) = compute_library_grid_layout(1024.0, 64.0, 32.0, 268.0, 16.0);
        let (cols_hd, _) = compute_library_grid_layout(1280.0, 64.0, 32.0, 268.0, 16.0);
        let (cols_fhd, h_fhd) = compute_library_grid_layout(1920.0, 64.0, 32.0, 268.0, 16.0);
        let (cols_qhd, _) = compute_library_grid_layout(2560.0, 64.0, 32.0, 268.0, 16.0);

        assert_eq!(cols_compact, 2);
        assert_eq!(cols_medium, 3);
        assert_eq!(cols_hd, 4);
        assert!(cols_fhd >= 6, "1080p fullscreen should fit at least 6 columns, got {cols_fhd}");
        assert!(cols_qhd >= 8, "1440p fullscreen should clamp cleanly at 8 columns, got {cols_qhd}");
        assert!(h_compact >= 140.0 && h_fhd >= 140.0);
    }
}
