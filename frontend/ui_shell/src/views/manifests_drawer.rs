//! Manifests and game catalog drawer sliding from the sidebar.

use std::sync::Arc;

use gpui::{
    Animation, AnimationExt, AppContext, Context, ElementId, Entity, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, StatefulInteractiveElement, Styled, Task,
    Window, div, ease_out_quint, svg,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{ActivePopup, GameEntry, GameId};
use hyperx_ui_kit::button::{Button, ButtonSize, ButtonTone};
use hyperx_ui_kit::text_input::TextInput;
use hyperx_ui_kit::tokens::DesignTokens;
use hyperx_ui_kit::ThemeExt;

use crate::formatting::format_gb;
use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::views::{filter_catalog_entries, render_game_icon_badge};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DrawerAnimPhase {
    Closed,
    Opening,
    Closing,
}

/// Sliding drawer displaying installable game manifests and search filtering.
pub struct ManifestsDrawer {
    search_query: String,
    search_input: Entity<TextInput>,
    library: Entity<LibraryEntity>,
    navigation: Entity<NavigationEntity>,
    backend: Arc<dyn LauncherBackend>,
    anim_phase: DrawerAnimPhase,
    anim_epoch: u64,
    _anim_task: Option<Task<()>>,
}

impl ManifestsDrawer {
    /// Creates a new `ManifestsDrawer` entity.
    pub fn new(
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        backend: Arc<dyn LauncherBackend>,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_input = cx.new(|cx| {
            TextInput::new(cx).placeholder("Search available games...")
        });

        // Listen for search input changes
        let search_input_sub = search_input.clone();
        cx.observe(&search_input_sub, |this, input, cx| {
            let text = input.read(cx).buffer.text();
            if this.search_query != text {
                this.search_query = text.to_string();
                cx.notify();
            }
        })
        .detach();

        cx.observe(&library, |_, _, cx| cx.notify()).detach();
        cx.observe(&navigation, |this, nav, cx| {
            let open = nav.read(cx).manifests_drawer_open;
            this.sync_drawer_phase(open, cx);
            cx.notify();
        })
        .detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        let initial_phase = if navigation.read(cx).manifests_drawer_open {
            DrawerAnimPhase::Opening
        } else {
            DrawerAnimPhase::Closed
        };

        Self {
            search_query: String::new(),
            search_input,
            library,
            navigation,
            backend,
            anim_phase: initial_phase,
            anim_epoch: 0,
            _anim_task: None,
        }
    }

    /// Returns whether the drawer should remain mounted (open or playing close animation).
    pub fn is_visible(&self) -> bool {
        self.anim_phase != DrawerAnimPhase::Closed
    }

    fn sync_drawer_phase(&mut self, open: bool, cx: &mut Context<Self>) {
        if open {
            if self.anim_phase != DrawerAnimPhase::Opening {
                self.anim_phase = DrawerAnimPhase::Opening;
                self.anim_epoch = self.anim_epoch.wrapping_add(1);
                self._anim_task = None;
            }
            return;
        }

        if self.anim_phase == DrawerAnimPhase::Opening {
            self.anim_phase = DrawerAnimPhase::Closing;
            self.anim_epoch = self.anim_epoch.wrapping_add(1);
            let epoch = self.anim_epoch;
            let duration = cx.tokens().motion.normal();
            self._anim_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(duration).await;
                let _ = this.update(cx, |drawer, cx| {
                    if drawer.anim_epoch == epoch && drawer.anim_phase == DrawerAnimPhase::Closing {
                        drawer.anim_phase = DrawerAnimPhase::Closed;
                        drawer._anim_task = None;
                        cx.notify();
                    }
                });
            }));
        }
    }

    /// Sets the search filter query string.
    pub fn set_search_query(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        self.search_query = query.into();
        cx.notify();
    }

    /// Returns the current search query string.
    pub fn search_query(&self) -> &str {
        &self.search_query
    }

    /// Closes this manifests drawer.
    fn close_drawer(&self, cx: &mut Context<Self>) {
        NavigationEntity::update_and_notify(&self.navigation, cx, |nav| {
            nav.set_manifests_drawer(false);
        });
    }
}

impl Render for ManifestsDrawer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        // Backdrop: semi-transparent dismiss overlay covering the screen behind the drawer
        let backdrop = div()
            .id("manifests_drawer_backdrop")
            .size_full()
            .absolute()
            .inset_0()
            .bg(t.colors.transparent)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_drawer(cx);
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_drawer(cx);
            }));

        // Drawer Panel positioned inside the clipped viewport flush with the sidebar
        let mut panel = div()
            .id("manifests_drawer_panel")
            .w(t.scale.drawer_width())
            .h_full()
            .bg(t.colors.bg_surface_elevated)
            .border_r_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .flex_col()
            .p(t.scale.space_md())
            .gap(t.scale.space_md())
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            });

        // Header: Title and action buttons
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(t.typography.title())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_primary)
                    .child("Available Games"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .child(
                        Button::secondary("Sources")
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(|this, _, _, cx| {
                                NavigationEntity::update_and_notify(&this.navigation, cx, |nav| {
                                    nav.set_manifests_drawer(false);
                                    nav.open_popup(ActivePopup::RepoManager);
                                });
                            })),
                    )
                    .child(
                        div()
                            .id("close_drawer_btn")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(t.scale.control_height_sm())
                            .rounded(t.radius.sm)
                            .hover(|s| s.bg(t.colors.bg_surface_hover))
                            .child(
                                svg()
                                    .path("icons/x.svg")
                                    .size(t.scale.icon_sm())
                                    .text_color(t.colors.text_secondary),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_drawer(cx);
                            })),
                    ),
            );
        panel = panel.child(header);

        // Search Input Bar
        panel = panel.child(
            div()
                .id("drawer_search_container")
                .w_full()
                .child(self.search_input.clone()),
        );

        // Catalog entries list
        let library_read = self.library.read(cx);
        let catalog = &library_read.catalog;
        let filtered: Vec<&GameEntry> = filter_catalog_entries(catalog, &self.search_query);

        let mut list_container = div()
            .id("drawer_catalog_list")
            .flex_1()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm());

        if filtered.is_empty() {
            let empty_cue = div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .py(t.scale.space_xxl())
                .gap(t.scale.space_xs())
                .child(
                    div()
                        .text_size(t.typography.body())
                        .text_color(t.colors.text_secondary)
                        .child("No game manifests found"),
                )
                .child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child("Add a repository source or adjust your search filter."),
                );
            list_container = list_container.child(empty_cue);
        } else {
            for entry in filtered {
                let entry_id: GameId = entry.id.clone();
                let is_installed = library_read
                    .installs
                    .iter()
                    .any(|i| i.game_id == entry.id);

                let mut card = div()
                    .id(ElementId::Name(format!("manifest_entry_{}", entry.id).into()))
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs());

                // Top: Icon, Title, and Version
                let icon_badge = render_game_icon_badge(
                    entry.icon_url.as_deref(),
                    t.scale.control_height_sm(),
                    t.radius.sm,
                    t.scale.icon_md(),
                    t.colors.bg_surface_elevated,
                    &t,
                );

                let title_row = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_sm())
                            .min_w_0()
                            .child(icon_badge)
                            .child(
                                div()
                                    .text_size(t.typography.body())
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_primary)
                                    .truncate()
                                    .child(entry.title.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(format!("v{}", entry.latest_version)),
                    );
                card = card.child(title_row);

                // Description preview
                let desc = div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_secondary)
                    .child(entry.description.clone());
                card = card.child(desc);

                // Bottom: Action / Status Button + Dynamic Size in GB
                let action_row = div().flex().items_center().justify_between().pt(t.scale.space_xs());
                let installed_card = library_read
                    .installs
                    .iter()
                    .find(|c| c.game_id == entry_id);
                let genuinely_installed = is_installed
                    && installed_card.is_none_or(|c| c.installed_version != "0.0.0");
                let size_bytes = if genuinely_installed {
                    library_read
                        .details
                        .values()
                        .find(|d| d.game_id == entry_id)
                        .map(|d| d.installed_size_bytes)
                        .filter(|&b| b > 0)
                        .unwrap_or(entry.installed_size_bytes)
                } else {
                    entry.download_size_bytes
                };
                let size_pill = div()
                    .flex()
                    .items_center()
                    .gap(t.scale.space_xxs())
                    .text_size(t.typography.xs())
                    .font_family(t.typography.font_mono)
                    .text_color(t.colors.text_muted)
                    .child(
                        svg()
                            .path(if genuinely_installed {
                                "icons/folder.svg"
                            } else {
                                "icons/download.svg"
                            })
                            .size(t.scale.icon_sm())
                            .text_color(t.colors.text_muted),
                    )
                    .child(format_gb(size_bytes));

                if is_installed {
                    let installed_badge = div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_xxs())
                        .text_size(t.typography.xs())
                        .text_color(t.colors.success)
                        .child(
                            svg()
                                .path("icons/check.svg")
                                .size(t.scale.icon_sm())
                                .text_color(t.colors.success),
                        )
                        .child("Installed");

                    let left_meta = div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_sm())
                        .child(installed_badge)
                        .child(size_pill);

                    let select_btn = Button::secondary("Select")
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener({
                            let game_id = entry_id.clone();
                            move |this, _, _, cx| {
                                let library = this.library.read(cx);
                                if let Some(card) = library.installs.iter().find(|c| c.game_id == game_id) {
                                    let install_id = card.id.clone();
                                    let backend = Arc::clone(&this.backend);
                                    cx.spawn(async move |_entity, _cx| {
                                        let _ = backend.select_install(&install_id).await;
                                    })
                                    .detach();
                                }
                                this.close_drawer(cx);
                            }
                        }));

                    card = card.child(action_row.child(left_meta).child(select_btn));
                } else {
                    let id_for_download = entry_id.clone();
                    let install_btn = Button::primary("Install")
                        .size(ButtonSize::Sm)
                        .tone(ButtonTone::Primary)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let gid = id_for_download.clone();
                            NavigationEntity::update_and_notify(&this.navigation, cx, |nav| {
                                nav.set_manifests_drawer(false);
                                nav.open_popup(ActivePopup::DownloadGame { game_id: gid });
                            });
                        }));

                    let manifest_label = div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child("Ready to configure");

                    let left_meta = div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_sm())
                        .child(manifest_label)
                        .child(size_pill);

                    card = card.child(action_row.child(left_meta).child(install_btn));
                }

                list_container = list_container.child(card);
            }
        }

        panel = panel.child(list_container);

        let scale = t.scale;
        let is_closing = self.anim_phase == DrawerAnimPhase::Closing;
        let anim_id = ElementId::Name(format!("manifests_drawer_slide_{}", self.anim_epoch).into());
        let animated_panel = panel.with_animation(
            anim_id,
            Animation::new(t.motion.normal()).with_easing(ease_out_quint()),
            move |el, delta| {
                let progress = if is_closing { 1.0 - delta } else { delta };
                el.opacity(progress)
                    .ml(scale.pixels(-((1.0 - progress) * scale.drawer_width_px)))
            },
        );

        let drawer_viewport = div()
            .id("manifests_drawer_viewport")
            .absolute()
            .top_0()
            .bottom_0()
            .left(t.scale.sidebar_width())
            .w(t.scale.drawer_width())
            .overflow_hidden()
            .child(animated_panel);

        backdrop.child(drawer_viewport).into_any_element()
    }
}
