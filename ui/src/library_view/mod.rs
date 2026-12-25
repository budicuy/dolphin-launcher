//! Full-stage Library page with real-time search, category filters, and visual game cards.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext, ColorExt, Context, ElementId, Entity, Focusable,
    InteractiveElement, IntoElement, ObjectFit, ParentElement, Render, ScrollHandle,
    StatefulInteractiveElement, Styled, StyledImage, Window, div, img, linear_color_stop,
    linear_gradient, point, svg,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::action_card::ActionCard;
use dolphin_components::button::{Button, ButtonSize};
use dolphin_components::card::SurfaceRadius;
use dolphin_components::focus::{
    FocusDirection, FocusEngine, FocusGroup, FocusNodeId, FocusScope, FocusScopeId, ScopeLayer,
    SpilloverPolicy, TabActivationMode, init_focus_engine, is_node_editing,
};
use dolphin_components::tab_item::TabItem;
use dolphin_components::text_input::TextInput;
use dolphin_components::tokens::DesignTokens;
use dolphin_components::{ActiveLocale, ComponentSfxEvent, LocaleExt, ThemeExt};
use dolphin_domain::{GlobalSettingsPatch, InstallId, LibraryLayoutMode};
use dolphin_local_game::library_filter::{LibraryFilter, LibraryGridItem, filter_library_items};

use crate::entities::{LibraryEntity, NavigationEntity, SessionEntity};
use crate::{inner_corner_radius, render_game_icon_badge_with_grayscale};

/// Shared open/close animation duration (ms) for Library overlay across Desktop and Gamepad modes.
pub const LIBRARY_OVERLAY_ANIM_MS: f32 = 180.0;
/// Shared vertical slide offset (px) for Library overlay across Desktop and Gamepad modes.
pub const LIBRARY_OVERLAY_SLIDE_PX: f32 = 24.0;

/// Computes `(opacity, translate_y_px)` for the shared Library open/close slide-fade transition.
pub fn compute_library_overlay_anim(elapsed_ms: f32, opening: bool) -> (f32, f32) {
    let t = (elapsed_ms / LIBRARY_OVERLAY_ANIM_MS).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t).powi(3);
    if opening {
        (eased, LIBRARY_OVERLAY_SLIDE_PX * (1.0 - eased))
    } else {
        (1.0 - eased, LIBRARY_OVERLAY_SLIDE_PX * eased)
    }
}

const FILTER_OPTIONS: [(LibraryFilter, &str, &str); 4] = [
    (LibraryFilter::All, "All", "library.filter_all"),
    (LibraryFilter::Installed, "Installed", "library.filter_installed"),
    (LibraryFilter::Local, "Local", "library.filter_local"),
    (LibraryFilter::Catalog, "Catalog", "library.filter_catalog"),
];

const LAYOUT_OPTIONS: [(LibraryLayoutMode, &str, &str); 3] = [
    (LibraryLayoutMode::Grid, "Grid", "icons/layout-grid.svg"),
    (LibraryLayoutMode::Table, "Table", "icons/table.svg"),
    (LibraryLayoutMode::List, "List", "icons/list.svg"),
];

/// Callback invoked when a game card is selected in gamepad overlay mode.
pub type LibraryGameSelectCallback =
    Rc<dyn Fn(Option<InstallId>, String, &mut Window, &mut App)>;

/// Callback invoked silently when `FocusEngine` dismisses the `library_view` scope.
pub type LibraryDismissCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Focus scope identifier for [`LibraryView`].
pub const LIBRARY_SCOPE_ID: &str = "library_view";
/// Focus node identifier for the Library search input.
pub const LIBRARY_SEARCH_INPUT_ID: &str = "lib_search_input";

/// Returns the deterministic [`FocusNodeId`] for a Library game card/row across layouts.
fn library_card_focus_id(item_id: &str) -> FocusNodeId {
    FocusNodeId::from(format!("lib_card_{item_id}"))
}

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
    session: Entity<SessionEntity>,
    search_input: Entity<TextInput>,
    active_filter: LibraryFilter,
    gamepad_overlay_mode: bool,
    on_game_selected: Option<LibraryGameSelectCallback>,
    on_request_close: Option<LibraryDismissCallback>,
    scope_active: bool,
    scroll_handle: ScrollHandle,
}

impl LibraryView {
    /// Creates a new `LibraryView` observing library, session, and theme updates for Desktop Mode.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_internal(backend, library, navigation, session, false, None, cx)
    }

    /// Creates a new `LibraryView` configured for Gamepad Mode overlay with a custom selection
    /// callback instead of navigating to Desktop Game Stage.
    pub fn new_for_gamepad_overlay(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        on_game_selected: LibraryGameSelectCallback,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_internal(
            backend,
            library,
            navigation,
            session,
            true,
            Some(on_game_selected),
            cx,
        )
    }

    /// Registers a silent close callback invoked by `FocusEngine` after emitting `Back`.
    pub fn set_on_request_close(&mut self, handler: impl Fn(&mut Window, &mut App) + 'static) {
        self.on_request_close = Some(Rc::new(handler));
    }

    fn new_internal(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        gamepad_overlay_mode: bool,
        on_game_selected: Option<LibraryGameSelectCallback>,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_placeholder = cx.tr("library.search_placeholder");
        let search_input = cx.new(|cx| {
            TextInput::new(cx)
                .focus_id(LIBRARY_SEARCH_INPUT_ID)
                .placeholder(search_placeholder)
        });

        cx.observe(&search_input, |_, _, cx| {
            cx.notify();
        })
        .detach();

        cx.observe(&library, |_, _, cx| {
            cx.notify();
        })
        .detach();

        cx.observe(&session, |_, _, cx| {
            cx.notify();
        })
        .detach();

        cx.observe_global::<DesignTokens>(|_, cx| {
            cx.notify();
        })
        .detach();

        cx.observe_global::<ActiveLocale>(|this, cx| {
            let placeholder = cx.tr("library.search_placeholder");
            this.search_input
                .update(cx, |input, cx| input.set_placeholder(placeholder, cx));
            cx.notify();
        })
        .detach();

        Self {
            backend,
            library,
            navigation,
            session,
            search_input,
            active_filter: LibraryFilter::All,
            gamepad_overlay_mode,
            on_game_selected,
            on_request_close: None,
            scope_active: true,
            scroll_handle: ScrollHandle::new(),
        }
    }

    fn filtered_items(&self, cx: &App) -> Vec<LibraryGridItem> {
        let query = self.search_input.read(cx).text().to_string();
        let lib = self.library.read(cx);
        filter_library_items(&lib.installs, &lib.catalog, self.active_filter, &query)
    }

    /// Resets search, filter, scroll, and initial focus when opening the Library overlay.
    pub fn reset_for_overlay_open(&mut self, cx: &mut Context<Self>) {
        self.search_input.update(cx, |input, cx| {
            input.set_text("", cx);
        });
        self.active_filter = LibraryFilter::All;
        self.scroll_handle
            .set_offset(point(gpui::Pixels::ZERO, gpui::Pixels::ZERO));
        let default_node = self
            .filtered_items(cx)
            .first()
            .map(|item| library_card_focus_id(&item.id))
            .unwrap_or_else(|| FocusNodeId::from("lib_add_local_btn"));
        init_focus_engine(cx);
        let engine = cx.global_mut::<FocusEngine>();
        engine.exit_text_edit(Some(&FocusNodeId::from(LIBRARY_SEARCH_INPUT_ID)));
        engine.set_active_node(&FocusScopeId::from(LIBRARY_SCOPE_ID), &default_node);
        cx.notify();
    }

    /// Controls whether this view mounts its `FocusScope` (disabled during closing fade-outs
    /// so focus immediately returns to the underlying base screen).
    pub fn set_scope_active(&mut self, active: bool) {
        self.scope_active = active;
    }

    /// Exits text-editing state when closing the Library overlay.
    pub fn clear_gamepad_focus(&mut self, cx: &mut Context<Self>) {
        init_focus_engine(cx);
        cx.global_mut::<FocusEngine>()
            .exit_text_edit(Some(&FocusNodeId::from(LIBRARY_SEARCH_INPUT_ID)));
        cx.notify();
    }

    /// Returns `true` while the search input is being edited via `FocusEngine`
    /// or currently focused by mouse click.
    pub fn is_capturing_back(&self, window: &Window, cx: &App) -> bool {
        is_node_editing(cx, &FocusNodeId::from(LIBRARY_SEARCH_INPUT_ID))
            || self.search_input.focus_handle(cx).is_focused(window)
    }

    fn make_activate_callback(&self, item: &LibraryGridItem) -> impl Fn(&mut Window, &mut App) + 'static {
        let backend = Arc::clone(&self.backend);
        let library = self.library.clone();
        let navigation = self.navigation.clone();
        let overlay_mode = self.gamepad_overlay_mode;
        let on_game_selected = self.on_game_selected.clone();
        let install_id = item.install_id.clone();
        let game_id = item.game_id.clone();
        move |window, cx| {
            if overlay_mode {
                if let Some(cb) = &on_game_selected {
                    cb(install_id.clone(), game_id.clone(), window, cx);
                }
                return;
            }
            NavigationEntity::update_and_notify(&navigation, cx, |nav| {
                nav.show_game_stage();
            });
            if let Some(iid) = install_id.clone() {
                let b = Arc::clone(&backend);
                cx.spawn(async move |_cx| {
                    let _ = b.select_install(&iid).await;
                })
                .detach();
            } else {
                let gid = game_id.clone();
                library.update(cx, |lib, cx| {
                    lib.select_catalog_game(gid);
                    cx.notify();
                });
            }
        }
    }

    fn active_layout(&self, cx: &App) -> LibraryLayoutMode {
        self.session.read(cx).global_settings.library_layout
    }

    fn set_layout_mode(&mut self, mode: LibraryLayoutMode, cx: &mut Context<Self>) {
        if self.active_layout(cx) == mode {
            return;
        }
        self.session.update(cx, |sess, cx| {
            sess.global_settings.library_layout = mode;
            cx.notify();
        });
        let backend = Arc::clone(&self.backend);
        let patch = GlobalSettingsPatch {
            library_layout: Some(mode),
            ..Default::default()
        };
        cx.background_executor()
            .spawn(async move {
                let _ = backend.update_global_settings(patch).await;
            })
            .detach();
        cx.notify();
    }

    fn resolve_item_extra(&self, item: &LibraryGridItem, cx: &App) -> (String, String, String) {
        let lib = self.library.read(cx);
        let details = item
            .install_id
            .as_deref()
            .and_then(|iid| lib.details.get(iid));
        let catalog = lib.catalog.iter().find(|g| g.id == item.game_id);

        let publisher = if item.is_local_game && catalog.is_none() {
            cx.tr("home.overview_local_game").to_string()
        } else {
            catalog
                .and_then(|g| g.overview.publisher.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("\u{2014}")
                .to_string()
        };

        let description = if item.is_local_game && catalog.is_none() {
            cx.tr("home.local_game_desc").to_string()
        } else {
            catalog
                .map(|g| g.description.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| cx.tr("home.default_managed_desc").to_string())
        };

        let size_bytes = if item.is_installed {
            details.map(|d| d.installed_size_bytes).unwrap_or(0)
        } else {
            catalog
                .map(|g| {
                    if g.download_size_bytes > 0 {
                        g.download_size_bytes
                    } else {
                        g.installed_size_bytes
                    }
                })
                .unwrap_or(0)
        };
        let size_label = if size_bytes > 0 {
            dolphin_app_state::format_gb(size_bytes)
        } else {
            "\u{2014}".to_string()
        };

        (publisher, description, size_label)
    }

    fn render_status_badge(item: &LibraryGridItem, t: &DesignTokens, cx: &App) -> AnyElement {
        let (status_label, status_bg, status_fg) = if item.is_local_game {
            (
                cx.tr("common.local"),
                t.colors.accent_primary,
                t.colors.text_on_accent,
            )
        } else if item.is_installed {
            (
                if item.version_label.trim().is_empty() {
                    cx.tr("common.installed")
                } else {
                    item.version_label.as_str()
                },
                t.colors.success,
                t.colors.text_on_accent,
            )
        } else {
            (
                cx.tr("library.filter_catalog"),
                t.colors.bg_surface_elevated,
                t.colors.text_on_accent,
            )
        };

        div()
            .px(t.scale.space_xs())
            .py(t.scale.pixels(2.0))
            .rounded(t.radius.sm)
            .bg(status_bg)
            .border_1()
            .border_color(t.colors.border_subtle)
            .text_size(t.typography.xs())
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(status_fg)
            .child(status_label.to_string())
            .into_any_element()
    }

    fn render_card(
        &self,
        item: LibraryGridItem,
        card_height_px: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = *cx.tokens();
        let card_height = gpui::Pixels::from(card_height_px);
        let border_w = t.scale.border_focus();
        let inner_radius = inner_corner_radius(t.radius.lg, border_w);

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
                    .rounded(inner_radius)
                    .object_fit(ObjectFit::Cover)
                    .grayscale(!item.is_installed)
                    .into_any_element()
            }
            None if item.is_local_game => img("backgrounds/setup-wall.jpg")
                .size_full()
                .rounded(inner_radius)
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .size_full()
                .rounded(inner_radius)
                .bg(linear_gradient(
                    135.0,
                    linear_color_stop(t.colors.bg_surface_elevated, 0.0),
                    linear_color_stop(t.colors.bg_canvas, 1.0),
                ))
                .into_any_element(),
        };

        let status_badge = Self::render_status_badge(&item, &t, cx);
        let icon_badge = render_game_icon_badge_with_grayscale(
            item.icon_path.as_deref(),
            t.scale.control_height_md(),
            t.radius.md,
            t.scale.icon_md(),
            t.colors.bg_surface_elevated,
            !item.is_installed,
            &t,
        );
        let on_activate = self.make_activate_callback(&item);
        let inner = div()
            .id(ElementId::Name(format!("library_card_{}", item.id).into()))
            .relative()
            .w_full()
            .h(card_height)
            .rounded(inner_radius)
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded(inner_radius)
                    .child(bg_layer),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded(inner_radius)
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
            );

        ActionCard::new(library_card_focus_id(&item.id))
            .radius(SurfaceRadius::Lg)
            .full_width(true)
            .sfx(Some(ComponentSfxEvent::Confirm))
            .on_activate(on_activate)
            .child(inner)
    }

    fn render_table_row(
        &self,
        item: LibraryGridItem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *cx.tokens();
        let (publisher, _, size_label) = self.resolve_item_extra(&item, cx);
        let status_badge = Self::render_status_badge(&item, &t, cx);
        let icon_badge = render_game_icon_badge_with_grayscale(
            item.icon_path.as_deref(),
            t.scale.control_height_sm(),
            t.radius.sm,
            t.scale.icon_sm(),
            t.colors.bg_surface_elevated,
            !item.is_installed,
            &t,
        );
        let on_activate = self.make_activate_callback(&item);
        let row = div()
            .id(ElementId::Name(format!("library_table_row_{}", item.id).into()))
            .w_full()
            .px(t.scale.space_md())
            .py(t.scale.space_sm())
            .flex()
            .items_center()
            .gap(t.scale.space_md())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_sm())
                    .child(icon_badge)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(t.typography.body())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child(item.title),
                    ),
            )
            .child(
                div()
                    .w(t.scale.pixels(180.0))
                    .flex_shrink_0()
                    .truncate()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_secondary)
                    .child(publisher),
            )
            .child(
                div()
                    .w(t.scale.pixels(110.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .child(status_badge),
            )
            .child(
                div()
                    .w(t.scale.pixels(96.0))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .text_size(t.typography.xs())
                    .font_family(t.typography.font_mono)
                    .text_color(t.colors.text_secondary)
                    .child(size_label),
            );

        ActionCard::new(library_card_focus_id(&item.id))
            .radius(SurfaceRadius::Md)
            .full_width(true)
            .sfx(Some(ComponentSfxEvent::Confirm))
            .on_activate(on_activate)
            .child(row)
            .into_any_element()
    }

    fn render_list_row(
        &self,
        item: LibraryGridItem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *cx.tokens();
        let (publisher, description, size_label) = self.resolve_item_extra(&item, cx);
        let status_badge = Self::render_status_badge(&item, &t, cx);
        let icon_badge = render_game_icon_badge_with_grayscale(
            item.icon_path.as_deref(),
            t.scale.hud_game_icon_size(),
            t.radius.md,
            t.scale.icon_md(),
            t.colors.bg_surface_elevated,
            !item.is_installed,
            &t,
        );
        let on_activate = self.make_activate_callback(&item);
        let row = div()
            .id(ElementId::Name(format!("library_list_row_{}", item.id).into()))
            .w_full()
            .p(t.scale.space_md())
            .flex()
            .items_center()
            .gap(t.scale.space_md())
            .child(icon_badge)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(
                                div()
                                    .truncate()
                                    .text_size(t.typography.body())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(item.title),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child("\u{00b7}"),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_secondary)
                                    .child(publisher),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(description),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_family(t.typography.font_mono)
                            .text_color(t.colors.text_secondary)
                            .child(size_label),
                    )
                    .child(status_badge),
            );

        ActionCard::new(library_card_focus_id(&item.id))
            .radius(SurfaceRadius::Lg)
            .full_width(true)
            .sfx(Some(ComponentSfxEvent::Confirm))
            .on_activate(on_activate)
            .child(row)
            .into_any_element()
    }
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let viewport_w: f32 = window.viewport_size().width.into();
        let sidebar_w: f32 = if self.gamepad_overlay_mode {
            0.0
        } else {
            t.scale.sidebar_width().into()
        };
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
        let active_layout = self.active_layout(cx);
        let default_node = items
            .first()
            .map(|item| library_card_focus_id(&item.id))
            .unwrap_or_else(|| FocusNodeId::from("lib_add_local_btn"));

        let mut filter_pills = div().flex().items_center().gap(t.scale.space_xs());
        for (filter, filter_id, label_key) in FILTER_OPTIONS {
            let selected = self.active_filter == filter;
            let weak_self = cx.entity().downgrade();
            let pill = TabItem::new(format!("lib_filter_{filter_id}"), cx.tr(label_key))
                .active(selected)
                .activation_mode(TabActivationMode::ConfirmToActivate)
                .sfx(ComponentSfxEvent::Move)
                .on_select(move |_, cx| {
                    let _ = weak_self.update(cx, |this, cx| {
                        this.active_filter = filter;
                        cx.notify();
                    });
                });
            filter_pills = filter_pills.child(pill);
        }

        let nav_for_add = self.navigation.clone();
        let session_for_add = self.session.clone();
        let add_local_btn = Button::primary(cx.tr("library.add_local_game"))
            .id("library_add_local_game_btn")
            .focus_id("lib_add_local_btn")
            .size(ButtonSize::Md)
            .on_activate(move |_, cx| {
                crate::popups::open_add_local_game_or_gate(
                    &nav_for_add,
                    &session_for_add,
                    cx,
                );
            });

        let search_wrap = div()
            .id("library_search_input_wrap")
            .w(t.scale.pixels(320.0))
            .max_w_full()
            .child(self.search_input.clone());

        let mut layout_switcher = div()
            .flex()
            .items_center()
            .gap(t.scale.space_xxs())
            .p(t.scale.pixels(2.0))
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle);

        for (mode, label, icon_path) in LAYOUT_OPTIONS {
            let selected = active_layout == mode;
            let weak_self = cx.entity().downgrade();
            let btn = TabItem::new(format!("lib_layout_{label}"), "")
                .active(selected)
                .activation_mode(TabActivationMode::ConfirmToActivate)
                .sfx(ComponentSfxEvent::Move)
                .icon(
                    svg()
                        .path(icon_path)
                        .size(t.scale.icon_sm())
                        .text_color(if selected {
                            t.colors.accent_primary
                        } else {
                            t.colors.text_secondary
                        }),
                )
                .on_select(move |_, cx| {
                    let _ = weak_self.update(cx, |this, cx| {
                        this.set_layout_mode(mode, cx);
                    });
                });
            layout_switcher = layout_switcher.child(btn);
        }

        let right_controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.scale.space_md())
            .child(filter_pills)
            .child(layout_switcher);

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
                            .child(cx.tr("library.title")),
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
                    .child(search_wrap)
                    .child(right_controls),
            );
        let toolbar_group = FocusGroup::new("library.toolbar", header).spillover(
            FocusDirection::Down,
            "library.games",
            SpilloverPolicy::LastFocusedOrNearest,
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
                let clear_btn = Button::secondary(cx.tr("library.clear_search"))
                    .id("library_clear_search_btn")
                    .focus_id("lib_clear_search_btn")
                    .size(ButtonSize::Md)
                    .sfx(Some(ComponentSfxEvent::Back))
                    .on_activate(move |_, cx| {
                        search_input.update(cx, |input, cx| {
                            input.set_text("", cx);
                        });
                    });

                empty_box = empty_box
                    .child(
                        div()
                            .text_size(t.typography.body())
                            .text_color(t.colors.text_secondary)
                            .child(cx.tf("library.empty_search", &[("query", &trimmed)])),
                    )
                    .child(clear_btn);
            } else {
                empty_box = empty_box.child(
                    div()
                        .text_size(t.typography.body())
                        .text_color(t.colors.text_secondary)
                        .child(cx.tr("library.empty_category")),
                );
            }
            empty_box.into_any_element()
        } else {
            let bottom_pad = if self.gamepad_overlay_mode {
                t.scale.space_xl() + t.scale.space_lg()
            } else {
                t.scale.space_xl()
            };
            match active_layout {
                LibraryLayoutMode::Grid => {
                    let mut grid = div()
                        .id("library_cards_grid")
                        .w_full()
                        .grid()
                        .grid_cols(grid_cols)
                        .gap(t.scale.space_md())
                        .pb(bottom_pad);
                    for item in items {
                        grid = grid.child(self.render_card(item, card_height_px, cx));
                    }
                    grid.into_any_element()
                }
                LibraryLayoutMode::Table => {
                    let table_header = div()
                        .w_full()
                        .px(t.scale.space_md())
                        .py(t.scale.space_xs())
                        .flex()
                        .items_center()
                        .gap(t.scale.space_md())
                        .text_size(t.typography.xs())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.colors.text_muted)
                        .child(div().flex_1().min_w_0().child(cx.tr("library.col_game")))
                        .child(div().w(t.scale.pixels(180.0)).flex_shrink_0().child(cx.tr("library.col_publisher")))
                        .child(div().w(t.scale.pixels(110.0)).flex_shrink_0().child(cx.tr("library.col_version")))
                        .child(
                            div()
                                .w(t.scale.pixels(96.0))
                                .flex_shrink_0()
                                .flex()
                                .justify_end()
                                .child(cx.tr("library.col_size")),
                        );

                    let mut table = div()
                        .id("library_cards_table")
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xs())
                        .pb(bottom_pad)
                        .child(table_header);
                    for item in items {
                        table = table.child(self.render_table_row(item, cx));
                    }
                    table.into_any_element()
                }
                LibraryLayoutMode::List => {
                    let mut list = div()
                        .id("library_cards_list")
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_sm())
                        .pb(bottom_pad);
                    for item in items {
                        list = list.child(self.render_list_row(item, cx));
                    }
                    list.into_any_element()
                }
            }
        };
        let games_group = FocusGroup::new("library.games", content)
            .scroll_handle(self.scroll_handle.clone())
            .spillover(
                FocusDirection::Up,
                "library.toolbar",
                SpilloverPolicy::LastFocusedOrNearest,
            );

        let on_request_close = self.on_request_close.clone();
        let nav_for_dismiss = self.navigation.clone();
        let lib_for_dismiss = self.library.clone();
        let root = div()
            .id("library_view_root")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(t.colors.bg_canvas)
            // Layer 1: Setup screen wall background dimmed & blurred
            .child(
                img("backgrounds/setup-wall.jpg")
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .backdrop_blur(t.scale.pixels(4.0))
                    .bg(t.colors.bg_canvas.opacity(0.18)),
            )
            // Layer 2: Foreground Library header & scrollable content
            .child(
                div()
                    .relative()
                    .size_full()
                    .pt(t.scale.control_height_lg() + t.scale.space_lg())
                    .px(t.scale.space_xl())
                    .pb(t.scale.space_lg())
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_lg())
                    .child(toolbar_group)
                    .child(
                        div()
                            .id("library_view_scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_handle)
                            .child(games_group),
                    ),
            );

        if !self.scope_active
            || (!self.gamepad_overlay_mode
                && self.navigation.read(cx).main_view != dolphin_domain::MainView::Library)
        {
            return root.into_any_element();
        }

        FocusScope::new(LIBRARY_SCOPE_ID, ScopeLayer::Overlay, root)
            .default_node(default_node)
            .on_dismiss(move |window, cx| {
                if let Some(ref cb) = on_request_close {
                    cb(window, cx);
                    return;
                }
                let can_show_stage = {
                    let lib = lib_for_dismiss.read(cx);
                    !lib.installs.is_empty()
                        || lib.active_install_id.is_some()
                        || lib.selected_catalog_game_id.is_some()
                };
                if can_show_stage {
                    NavigationEntity::update_and_notify(&nav_for_dismiss, cx, |nav| {
                        nav.show_game_stage();
                    });
                }
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use dolphin_local_game::library_filter::LibraryFilter;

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

    fn make_test_installs(count: usize) -> Vec<dolphin_domain::InstallCard> {
        (0..count)
            .map(|i| dolphin_domain::InstallCard {
                id: format!("inst-{i}"),
                game_id: format!("game-{i}"),
                display_name: format!("Game {i}"),
                icon_path: None,
                background_image_path: None,
                installed_version: "1.0.0".into(),
                latest_version: "1.0.0".into(),
                sort_order: i as u16,
                is_local_game: i % 2 == 1,
                has_custom_background: false,
                last_played_at: None,
            })
            .collect()
    }

    #[test]
    fn library_filter_pills_do_not_mutate_on_focus_move_until_activated() {
        use std::sync::{Arc, Mutex};
        use dolphin_components::focus::{
            FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusScopeId,
            init_focus_engine,
        };
        use dolphin_components::{ComponentSfxEvent, ComponentSfxSink};
        use dolphin_components::tokens::DesignTokens;
        use gpui::{AppContext, Bounds, QuitMode, WindowBounds, WindowOptions, size};
        use crate::entities::{LibraryEntity, NavigationEntity, SessionEntity};
        use super::LibraryView;

        let sfx_events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
        let sfx_log = Arc::clone(&sfx_events);
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(move |cx| {
                let sfx_events = Arc::clone(&sfx_events);
                cx.spawn(async move |cx| {
                    let (win, view) = cx.update(|cx| {
                        let t = DesignTokens::default();
                        cx.set_global(t);
                        init_focus_engine(cx);
                        let sink_log = Arc::clone(&sfx_log);
                        cx.set_global(ComponentSfxSink(Arc::new(move |ev| {
                            sink_log.lock().unwrap().push(ev);
                        })));
                        let backend = crate::global_hud::settings_panel::test_mock_backend();
                        let library = cx.new(|_| {
                            let mut lib = LibraryEntity::default();
                            lib.0.installs = make_test_installs(6);
                            lib
                        });
                        let navigation = cx.new(|_| {
                            let mut nav = NavigationEntity::default();
                            nav.open_library();
                            nav
                        });
                        let session = cx.new(|_| SessionEntity::new());
                        let win = cx
                            .open_window(
                                WindowOptions {
                                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                        None,
                                        size(t.scale.pixels(1280.0), t.scale.pixels(800.0)),
                                        cx,
                                    ))),
                                    ..Default::default()
                                },
                                move |_, cx| {
                                    cx.new(|cx| LibraryView::new(backend, library, navigation, session, cx))
                                },
                            )
                            .expect("open LibraryView window");
                        let view = win.entity(cx).expect("LibraryView entity");
                        (win, view)
                    });
                    let any_win: gpui::AnyWindowHandle = win.into();

                    cx.update(|cx| {
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = win.draw(cx);
                        });
                        let engine = cx.global::<FocusEngine>();
                        let scope = FocusScopeId::from("library_view");
                        assert_eq!(engine.top_scope_id(), Some(&scope));
                    });

                    // Move Up from first card into Search input, then Right across All -> Installed -> Local.
                    cx.update(|cx| {
                        sfx_events.lock().unwrap().clear();
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Up),
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                        assert_eq!(
                            cx.global::<FocusEngine>()
                                .active_node(&FocusScopeId::from("library_view"))
                                .map(|n| n.as_str()),
                            Some("lib_search_input")
                        );
                    });

                    cx.update(|cx| {
                        sfx_events.lock().unwrap().clear();
                        for expected_id in ["lib_filter_All", "lib_filter_Installed", "lib_filter_Local"] {
                            let _ = cx.update_window(any_win, |_, win, cx| {
                                let _ = FocusEngine::dispatch_command(
                                    FocusCommand::Navigate(FocusDirection::Right),
                                    FocusInputMode::Gamepad,
                                    win,
                                    cx,
                                );
                            });
                            assert_eq!(
                                cx.global::<FocusEngine>()
                                    .active_node(&FocusScopeId::from("library_view"))
                                    .map(|n| n.as_str()),
                                Some(expected_id)
                            );
                            assert_eq!(view.read(cx).active_filter, LibraryFilter::All);
                        }
                        assert_eq!(
                            *sfx_events.lock().unwrap(),
                            vec![
                                ComponentSfxEvent::Focus,
                                ComponentSfxEvent::Focus,
                                ComponentSfxEvent::Focus,
                            ]
                        );
                    });

                    cx.update(|cx| {
                        sfx_events.lock().unwrap().clear();
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                    });
                    cx.update(|cx| {
                        assert_eq!(view.read(cx).active_filter, LibraryFilter::Local);
                        assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Move]);
                        cx.quit();
                    });
                })
                .detach();
            });
    }

    #[test]
    fn library_search_edit_captures_keys_and_escape_exits_edit_before_closing_library() {
        use std::sync::{Arc, Mutex};
        use dolphin_components::focus::{
            FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusScopeId,
            init_focus_engine,
        };
        use dolphin_components::{ComponentSfxEvent, ComponentSfxSink};
        use dolphin_components::tokens::DesignTokens;
        use dolphin_domain::MainView;
        use gpui::{AppContext, Bounds, Keystroke, QuitMode, WindowBounds, WindowOptions, size};
        use crate::entities::{LibraryEntity, NavigationEntity, SessionEntity};
        use super::LibraryView;

        let sfx_events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
        let sfx_log = Arc::clone(&sfx_events);
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(move |cx| {
                let sfx_events = Arc::clone(&sfx_events);
                cx.spawn(async move |cx| {
                    let (win, view, navigation) = cx.update(|cx| {
                        let t = DesignTokens::default();
                        cx.set_global(t);
                        init_focus_engine(cx);
                        let sink_log = Arc::clone(&sfx_log);
                        cx.set_global(ComponentSfxSink(Arc::new(move |ev| {
                            sink_log.lock().unwrap().push(ev);
                        })));
                        let backend = crate::global_hud::settings_panel::test_mock_backend();
                        let library = cx.new(|_| {
                            let mut lib = LibraryEntity::default();
                            lib.0.installs = make_test_installs(4);
                            lib
                        });
                        let navigation = cx.new(|_| {
                            let mut nav = NavigationEntity::default();
                            nav.open_library();
                            nav
                        });
                        let session = cx.new(|_| SessionEntity::new());
                        let nav_for_view = navigation.clone();
                        let win = cx
                            .open_window(
                                WindowOptions {
                                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                        None,
                                        size(t.scale.pixels(1280.0), t.scale.pixels(800.0)),
                                        cx,
                                    ))),
                                    ..Default::default()
                                },
                                move |_, cx| {
                                    cx.new(|cx| LibraryView::new(backend, library, nav_for_view, session, cx))
                                },
                            )
                            .expect("open LibraryView window");
                        let view = win.entity(cx).expect("LibraryView entity");
                        (win, view, navigation)
                    });
                    let any_win: gpui::AnyWindowHandle = win.into();

                    cx.update(|cx| {
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = win.draw(cx);
                        });
                        let scope = FocusScopeId::from("library_view");
                        assert_eq!(cx.global::<FocusEngine>().top_scope_id(), Some(&scope));
                    });

                    // Enter search edit via Up -> Activate.
                    cx.update(|cx| {
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Up),
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                    });

                    cx.update(|cx| {
                        assert!(cx.global::<FocusEngine>().is_capturing_text());
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            win.dispatch_keystroke(Keystroke::parse("l").unwrap(), cx);
                            win.dispatch_keystroke(Keystroke::parse("d").unwrap(), cx);
                            win.dispatch_keystroke(Keystroke::parse("n").unwrap(), cx);
                        });
                        assert_eq!(navigation.read(cx).main_view, MainView::Library);
                        assert_eq!(view.read(cx).search_input.read(cx).text(), "ldn");
                    });

                    // First Back exits search edit without closing Library.
                    cx.update(|cx| {
                        sfx_events.lock().unwrap().clear();
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Keyboard,
                                win,
                                cx,
                            );
                        });
                    });
                    cx.update(|cx| {
                        assert!(!cx.global::<FocusEngine>().is_capturing_text());
                        assert_eq!(navigation.read(cx).main_view, MainView::Library);
                        assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Back]);
                    });

                    // Second Back closes Library with a single Back SFX.
                    cx.update(|cx| {
                        sfx_events.lock().unwrap().clear();
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Keyboard,
                                win,
                                cx,
                            );
                        });
                    });
                    cx.update(|cx| {
                        assert_eq!(navigation.read(cx).main_view, MainView::GameStage);
                        assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Back]);
                        cx.quit();
                    });
                })
                .detach();
            });
    }

    #[test]
    fn library_grid_and_list_cards_navigate_2d_and_select_game_with_confirm_sfx() {
        use std::rc::Rc;
        use std::sync::{Arc, Mutex};
        use dolphin_components::focus::{
            FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusScopeId,
            init_focus_engine,
        };
        use dolphin_components::{ComponentSfxEvent, ComponentSfxSink};
        use dolphin_components::tokens::DesignTokens;
        use dolphin_domain::{InstallId, LibraryLayoutMode};
        use gpui::{AppContext, Bounds, QuitMode, WindowBounds, WindowOptions, size};
        use crate::entities::{LibraryEntity, NavigationEntity, SessionEntity};
        use super::LibraryView;

        let sfx_events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
        let sfx_log = Arc::clone(&sfx_events);
        let selected = Arc::new(Mutex::new(Vec::<(Option<InstallId>, String)>::new()));
        let selected_log = Arc::clone(&selected);
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(move |cx| {
                let sfx_events = Arc::clone(&sfx_events);
                let selected = Arc::clone(&selected);
                cx.spawn(async move |cx| {
                    let (win, session) = cx.update(|cx| {
                        let t = DesignTokens::default();
                        cx.set_global(t);
                        init_focus_engine(cx);
                        let sink_log = Arc::clone(&sfx_log);
                        cx.set_global(ComponentSfxSink(Arc::new(move |ev| {
                            sink_log.lock().unwrap().push(ev);
                        })));
                        let backend = crate::global_hud::settings_panel::test_mock_backend();
                        let library = cx.new(|_| {
                            let mut lib = LibraryEntity::default();
                            lib.0.installs = make_test_installs(6);
                            lib
                        });
                        let navigation = cx.new(|_| {
                            let mut nav = NavigationEntity::default();
                            nav.open_library();
                            nav
                        });
                        let session = cx.new(|_| SessionEntity::new());
                        let sess_for_view = session.clone();
                        let cb_log = Arc::clone(&selected_log);
                        let cb = Rc::new(move |install_id, game_id, _w: &mut _, _cx: &mut _| {
                            cb_log.lock().unwrap().push((install_id, game_id));
                        });
                        let win = cx
                            .open_window(
                                WindowOptions {
                                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                        None,
                                        size(t.scale.pixels(1280.0), t.scale.pixels(800.0)),
                                        cx,
                                    ))),
                                    ..Default::default()
                                },
                                move |_, cx| {
                                    cx.new(|cx| {
                                        LibraryView::new_for_gamepad_overlay(
                                            backend,
                                            library,
                                            navigation,
                                            sess_for_view,
                                            cb,
                                            cx,
                                        )
                                    })
                                },
                            )
                            .expect("open LibraryView overlay window");
                        (win, session)
                    });
                    let any_win: gpui::AnyWindowHandle = win.into();

                    cx.update(|cx| {
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = win.draw(cx);
                        });
                        let scope = FocusScopeId::from("library_view");
                        assert_eq!(cx.global::<FocusEngine>().top_scope_id(), Some(&scope));
                        assert_eq!(
                            cx.global::<FocusEngine>().active_node(&scope).map(|n| n.as_str()),
                            Some("lib_card_inst-0")
                        );
                    });

                    // 2D Grid navigation: Right -> inst-1, Down -> inst-5, Left -> inst-4, Up -> inst-0.
                    cx.update(|cx| {
                        sfx_events.lock().unwrap().clear();
                        let scope = FocusScopeId::from("library_view");
                        for (dir, expected) in [
                            (FocusDirection::Right, "lib_card_inst-1"),
                            (FocusDirection::Down, "lib_card_inst-5"),
                            (FocusDirection::Left, "lib_card_inst-4"),
                            (FocusDirection::Up, "lib_card_inst-0"),
                        ] {
                            let _ = cx.update_window(any_win, |_, win, cx| {
                                let _ = FocusEngine::dispatch_command(
                                    FocusCommand::Navigate(dir),
                                    FocusInputMode::Gamepad,
                                    win,
                                    cx,
                                );
                            });
                            assert_eq!(
                                cx.global::<FocusEngine>().active_node(&scope).map(|n| n.as_str()),
                                Some(expected)
                            );
                        }
                        assert_eq!(
                            *sfx_events.lock().unwrap(),
                            vec![ComponentSfxEvent::Focus; 4]
                        );
                    });

                    // Activate card 0 -> Confirm SFX + callback with inst-0/game-0.
                    cx.update(|cx| {
                        sfx_events.lock().unwrap().clear();
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                    });
                    cx.update(|_cx| {
                        assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Confirm]);
                        assert_eq!(
                            *selected.lock().unwrap(),
                            vec![(Some("inst-0".to_string()), "game-0".to_string())]
                        );
                    });

                    // Switch to List layout, redraw, Down moves to inst-1, Activate selects it.
                    cx.update(|cx| {
                        session.update(cx, |s, cx| {
                            s.global_settings.library_layout = LibraryLayoutMode::List;
                            cx.notify();
                        });
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = win.draw(cx);
                        });
                        sfx_events.lock().unwrap().clear();
                        selected.lock().unwrap().clear();
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                        assert_eq!(
                            cx.global::<FocusEngine>()
                                .active_node(&FocusScopeId::from("library_view"))
                                .map(|n| n.as_str()),
                            Some("lib_card_inst-1")
                        );
                        assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Focus]);
                    });
                    cx.update(|cx| {
                        sfx_events.lock().unwrap().clear();
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Activate,
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                    });
                    cx.update(|cx| {
                        assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Confirm]);
                        assert_eq!(
                            *selected.lock().unwrap(),
                            vec![(Some("inst-1".to_string()), "game-1".to_string())]
                        );
                        cx.quit();
                    });
                })
                .detach();
            });
    }
}
