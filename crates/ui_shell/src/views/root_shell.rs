//! Root shell view coordinating the multi-layer Z-stack launcher interface.

use std::sync::{Arc, Mutex};

use gpui::{
    AppContext, Context, ElementId, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, StatefulInteractiveElement, Styled, Window,
    div,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{ActivePopup, Route};
use hyperx_ui_kit::button::{Button, ButtonTone};
use hyperx_ui_kit::tokens::ThemeExt;

use crate::assets::BackgroundCache;
use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::state::queue::QueueUiEntity;
use crate::state::runners::RunnersEntity;
use crate::state::session::SessionEntity;
use crate::views::background_controls::BackgroundControls;
use crate::views::background_stage::BackgroundStage;
use crate::views::install_context_menu::InstallContextMenu;
use crate::views::manifests_drawer::ManifestsDrawer;
use crate::views::resolve_background_asset_path;
use crate::views::sidebar::Sidebar;

/// Root view assembling Layer 0 through Layer 6 of HyperX Gaming Launcher.
pub struct RootShell {
    _backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    library: Entity<LibraryEntity>,
    _queue: Entity<QueueUiEntity>,
    _runners: Entity<RunnersEntity>,
    session: Entity<SessionEntity>,
    _background_cache: Arc<Mutex<BackgroundCache>>,
    focus_handle: FocusHandle,
    background_stage: Entity<BackgroundStage>,
    background_controls: Entity<BackgroundControls>,
    sidebar: Entity<Sidebar>,
    manifests_drawer: Entity<ManifestsDrawer>,
    install_context_menu: Entity<InstallContextMenu>,
}

impl RootShell {
    /// Creates and wires the complete root shell hierarchy.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        runners: Entity<RunnersEntity>,
        session: Entity<SessionEntity>,
        background_cache: Arc<Mutex<BackgroundCache>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let initial_preset = 1;

        // Layer 0: Background Stage
        let bg_cache_clone = Arc::clone(&background_cache);
        let initial_bg_path = resolve_background_asset_path(None, Some(initial_preset));
        let background_stage = cx.new(|cx| {
            BackgroundStage::new(bg_cache_clone, Some(initial_bg_path), cx)
        });

        // Layer 1 Floating Controls: Background variation switcher
        let bg_stage_for_controls = background_stage.clone();
        let background_controls = cx.new(|_| {
            BackgroundControls::new(initial_preset).on_select(move |preset, _window, cx| {
                let path = resolve_background_asset_path(None, Some(preset));
                bg_stage_for_controls.update(cx, |stage, cx| {
                    stage.set_background(path, cx);
                });
            })
        });

        // Layer 4: Floating Install Context Menu
        let initial_anchor = cx.tokens().scale.pixels(0.0);
        let install_context_menu = cx.new(|_| {
            InstallContextMenu::new(
                None,
                initial_anchor,
                Arc::clone(&backend),
                navigation.clone(),
                library.clone(),
            )
        });

        // Layer 2: Persistent Sidebar
        let sidebar = cx.new(|_| {
            Sidebar::new(
                Arc::clone(&backend),
                library.clone(),
                navigation.clone(),
                queue.clone(),
                install_context_menu.clone(),
            )
        });

        // Layer 3: Manifests Drawer
        let manifests_drawer = cx.new(|cx| {
            ManifestsDrawer::new(
                library.clone(),
                navigation.clone(),
                Arc::clone(&backend),
                cx,
            )
        });

        // 1. Observe library active installation changes to update background stage and re-render
        let bg_stage_for_lib = background_stage.clone();
        cx.observe(&library, move |_this, lib_entity, cx| {
            let lib = lib_entity.read(cx);
            if let Some(active_card) = lib.active_install() {
                let custom_path = active_card.background_path.as_deref();
                let resolved = resolve_background_asset_path(custom_path, None);
                bg_stage_for_lib.update(cx, |stage, cx| {
                    stage.set_background(resolved, cx);
                });
            }
            cx.notify();
        })
        .detach();

        // 2. Observe navigation state for reactive layer dismissals and route switching
        cx.observe(&navigation, |_this, _, cx| {
            cx.notify();
        })
        .detach();

        // 3. Observe queue for reactive download progress ring, counters, and telemetry
        cx.observe(&queue, |_this, _, cx| {
            cx.notify();
        })
        .detach();

        // 4. Observe session for reactive toast notifications and connectivity banners
        cx.observe(&session, |_this, _, cx| {
            cx.notify();
        })
        .detach();

        // 5. Observe runners for reactive runner installation progress
        cx.observe(&runners, |_this, _, cx| {
            cx.notify();
        })
        .detach();

        Self {
            _backend: backend,
            navigation,
            library,
            _queue: queue,
            _runners: runners,
            session,
            _background_cache: background_cache,
            focus_handle,
            background_stage,
            background_controls,
            sidebar,
            manifests_drawer,
            install_context_menu,
        }
    }

    /// Accessor for the active background stage entity.
    pub fn background_stage(&self) -> &Entity<BackgroundStage> {
        &self.background_stage
    }

    /// Accessor for the persistent sidebar entity.
    pub fn sidebar(&self) -> &Entity<Sidebar> {
        &self.sidebar
    }

    /// Accessor for the manifests drawer entity.
    pub fn manifests_drawer(&self) -> &Entity<ManifestsDrawer> {
        &self.manifests_drawer
    }

    /// Accessor for the install context menu entity.
    pub fn install_context_menu(&self) -> &Entity<InstallContextMenu> {
        &self.install_context_menu
    }
}

impl Focusable for RootShell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RootShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        let nav_read = self.navigation.read(cx);
        let active_route = nav_read.route;
        let drawer_open = nav_read.manifests_drawer_open;
        let context_menu_open = nav_read.context_menu_open;
        let active_popup = nav_read.popup.clone();

        let library_read = self.library.read(cx);
        let has_no_installs = library_read.installs.is_empty();
        let active_card_opt = library_read.active_install().cloned();

        let mut root = div()
            .id("hyperx_root_shell")
            .track_focus(&self.focus_handle)
            .key_context("root_shell")
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(t.colors.bg_canvas)
            // Global keyboard dismiss dispatcher
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.navigation.update(cx, |nav, _| {
                        nav.dismiss_top_layer();
                    });
                }
            }));

        // Layer 0: Background Stage
        root = root.child(self.background_stage.clone());

        // Layer 1: HomeStage or PageHost
        match active_route {
            Route::Home => {
                let mut home_stage = div()
                    .id("home_stage_layer")
                    .size_full()
                    .absolute()
                    .inset_0()
                    .pl(t.scale.sidebar_width());

                if has_no_installs {
                    // Welcome Cue for clean / empty launcher state
                    let welcome_card = div()
                        .id("welcome_empty_state")
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(t.scale.space_md())
                        .p(t.scale.space_xxl())
                        .child(
                            div()
                                .text_size(t.typography.hero())
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.colors.text_primary)
                                .child("Welcome to HyperX"),
                        )
                        .child(
                            div()
                                .text_size(t.typography.body())
                                .text_color(t.colors.text_secondary)
                                .child("No games installed yet. Click the + icon on the sidebar to browse available game manifests."),
                        )
                        .child(
                            Button::primary("Browse Available Games")
                                .tone(ButtonTone::Primary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.navigation.update(cx, |nav, _| {
                                        nav.set_manifests_drawer(true);
                                    });
                                })),
                        );
                    home_stage = home_stage.child(welcome_card);
                } else if let Some(card) = active_card_opt {
                    // Active game overlay slot (Task 8 plugs GameInfoOverlay, ActionBar, PlayStatsOverlay here)
                    let active_slot = div()
                        .id("active_game_info_slot")
                        .absolute()
                        .left(t.scale.space_xl())
                        .bottom(t.scale.space_xl())
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xs())
                        .child(
                            div()
                                .text_size(t.typography.heading())
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.colors.text_primary)
                                .child(card.display_name),
                        )
                        .child(
                            div()
                                .text_size(t.typography.sm())
                                .text_color(t.colors.text_muted)
                                .child(format!("Version: {}", card.installed_version)),
                        );
                    home_stage = home_stage.child(active_slot);
                }

                // Floating Background Controls at top-right
                let controls_anchor = div()
                    .id("background_controls_anchor")
                    .absolute()
                    .top(t.scale.space_md())
                    .right(t.scale.space_md())
                    .child(self.background_controls.clone());
                home_stage = home_stage.child(controls_anchor);

                root = root.child(home_stage);
            }
            route => {
                // PageHost placeholder (Task 9 replaces with DownloadsPage, RunnersPage, SettingsPage)
                let page_title = match route {
                    Route::Downloads => "Downloads & Queue Management",
                    Route::Runners => "Linux Runners & Compatibility",
                    Route::Settings => "Launcher Settings",
                    _ => "Page Host",
                };

                let page_host = div()
                    .id("page_host_panel")
                    .size_full()
                    .absolute()
                    .inset_0()
                    .pl(t.scale.sidebar_width())
                    .p(t.scale.space_xxl())
                    .bg(t.colors.bg_surface)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_md())
                    .child(
                        div()
                            .text_size(t.typography.heading())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.colors.text_primary)
                            .child(page_title),
                    )
                    .child(
                        div()
                            .text_size(t.typography.body())
                            .text_color(t.colors.text_secondary)
                            .child("Full view implementation loaded in Task 9."),
                    )
                    .child(
                        div().pt(t.scale.space_md()).child(
                            Button::secondary("Return to Home")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.navigation.update(cx, |nav, _| {
                                        nav.navigate_to(Route::Home);
                                    });
                                })),
                        ),
                    );
                root = root.child(page_host);
            }
        }

        // Layer 2: Persistent Sidebar Rail
        root = root.child(self.sidebar.clone());

        // Layer 3: Manifests Drawer
        if drawer_open {
            root = root.child(self.manifests_drawer.clone());
        }

        // Layer 4: Context Menu
        if context_menu_open {
            root = root.child(self.install_context_menu.clone());
        }

        // Layer 5 / Toast Notifications Banner
        let session_read = self.session.read(cx);
        if !session_read.toasts.is_empty() {
            let mut toast_container = div()
                .id("toast_notifications_stack")
                .absolute()
                .bottom(t.scale.space_lg())
                .right(t.scale.space_lg())
                .flex()
                .flex_col()
                .gap(t.scale.space_xs())
                .w(t.scale.toast_width());

            for toast in &session_read.toasts {
                let toast_id = toast.id;
                let is_error = toast.is_error;
                let toast_item = div()
                    .id(ElementId::Name(format!("toast_{}", toast_id).into()))
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_modal)
                    .border_1()
                    .border_color(if is_error {
                        t.colors.danger
                    } else {
                        t.colors.border_subtle
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(if is_error {
                                t.colors.danger
                            } else {
                                t.colors.text_primary
                            })
                            .child(toast.message.clone()),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("toast_dismiss_{}", toast_id).into()))
                            .px(t.scale.space_xs())
                            .py(t.scale.space_xxs())
                            .rounded(t.radius.xs)
                            .hover(|s| s.bg(t.colors.bg_surface_hover))
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.session.update(cx, |sess, _| {
                                    sess.dismiss_toast(toast_id);
                                });
                            }))
                            .child("×"),
                    );
                toast_container = toast_container.child(toast_item);
            }
            root = root.child(toast_container);
        }

        // Layer 6: Popup Modal Host Slot (Tasks 9/10 populate full dialogs)
        if active_popup != ActivePopup::None {
            let popup_desc = format!("Modal Host Active: {:?}", active_popup);
            let modal_placeholder = div()
                .id("popup_modal_placeholder")
                .absolute()
                .inset_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(t.colors.bg_overlay_dim)
                .child(
                    div()
                        .p(t.scale.space_xl())
                        .bg(t.colors.bg_modal)
                        .border_1()
                        .border_color(t.colors.border_focus)
                        .rounded(t.radius.lg)
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_md())
                        .child(
                            div()
                                .text_size(t.typography.title())
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.colors.text_primary)
                                .child("Popup Modal Host"),
                        )
                        .child(
                            div()
                                .text_size(t.typography.body())
                                .text_color(t.colors.text_secondary)
                                .child(popup_desc),
                        )
                        .child(
                            Button::secondary("Close")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.navigation.update(cx, |nav, _| {
                                        nav.close_popup();
                                    });
                                })),
                        ),
                );
            root = root.child(modal_placeholder);
        }

        root
    }
}
