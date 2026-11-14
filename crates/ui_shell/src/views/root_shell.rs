//! Root shell view coordinating the multi-layer Z-stack launcher interface.

use std::sync::{Arc, Mutex};

use gpui::{
    AppContext, Context, ElementId, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, StatefulInteractiveElement, Styled, Window,
    div,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{ActivePopup, Route};
use hyperx_ui_kit::tokens::{DesignTokens, ThemeExt};

use crate::assets::BackgroundCache;
use crate::pages::{DownloadsPage, RunnersPage, SettingsPage};
use crate::popups::{
    AddRepoModal, DialogOverlay, DownloadGameModal, GameSettingsModal, RepoManagerModal,
};
use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::state::queue::QueueUiEntity;
use crate::state::runners::RunnersEntity;
use crate::state::session::SessionEntity;
use crate::views::background_controls::BackgroundControls;
use crate::views::background_stage::BackgroundStage;
use crate::views::home_overlays::HomeOverlaysView;
use crate::views::install_context_menu::InstallContextMenu;
use crate::views::manifests_drawer::ManifestsDrawer;
use crate::views::resolve_background_asset_path;
use crate::views::sidebar::Sidebar;

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActiveOverlay {
    None,
    Popup(ActivePopup),
    Dialog,
}

/// Root view assembling Layer 0 through Layer 6 of HyperX Gaming Launcher.
pub struct RootShell {
    _backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    _library: Entity<LibraryEntity>,
    _queue: Entity<QueueUiEntity>,
    _runners: Entity<RunnersEntity>,
    session: Entity<SessionEntity>,
    _background_cache: Arc<Mutex<BackgroundCache>>,
    focus_handle: FocusHandle,
    last_active_overlay: ActiveOverlay,
    background_stage: Entity<BackgroundStage>,
    background_controls: Entity<BackgroundControls>,
    home_overlays: Entity<HomeOverlaysView>,
    sidebar: Entity<Sidebar>,
    manifests_drawer: Entity<ManifestsDrawer>,
    install_context_menu: Entity<InstallContextMenu>,
    downloads_page: Entity<DownloadsPage>,
    runners_page: Entity<RunnersPage>,
    settings_page: Entity<SettingsPage>,
    repo_manager_modal: Entity<RepoManagerModal>,
    add_repo_modal: Entity<AddRepoModal>,
    download_game_modal: Entity<DownloadGameModal>,
    game_settings_modal: Entity<GameSettingsModal>,
    dialog_overlay: Entity<DialogOverlay>,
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
        let background_controls = cx.new(|cx| {
            BackgroundControls::new(initial_preset, cx).on_select(move |preset, _window, cx| {
                let path = resolve_background_asset_path(None, Some(preset));
                bg_stage_for_controls.update(cx, |stage, cx| {
                    stage.set_background(path, cx);
                });
            })
        });

        // Layer 4: Floating Install Context Menu
        let initial_anchor = cx.tokens().scale.pixels(0.0);
        let install_context_menu = cx.new(|cx| {
            InstallContextMenu::new(
                None,
                initial_anchor,
                Arc::clone(&backend),
                navigation.clone(),
                library.clone(),
                cx,
            )
        });

        // Layer 2: Persistent Sidebar
        let sidebar = cx.new(|cx| {
            Sidebar::new(
                Arc::clone(&backend),
                library.clone(),
                navigation.clone(),
                queue.clone(),
                install_context_menu.clone(),
                cx,
            )
        });

        // Layer 1: HomeStage HUD Overlays
        let home_overlays = cx.new(|cx| {
            HomeOverlaysView::new(
                Arc::clone(&backend),
                navigation.clone(),
                library.clone(),
                queue.clone(),
                session.clone(),
                cx,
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

        // Layer 1 Full Pages: Downloads, Runners, Settings
        let downloads_page = cx.new(|cx| {
            DownloadsPage::new(
                Arc::clone(&backend),
                queue.clone(),
                navigation.clone(),
                cx,
            )
        });

        let runners_page = cx.new(|cx| {
            RunnersPage::new(
                Arc::clone(&backend),
                runners.clone(),
                session.clone(),
                cx,
            )
        });

        let settings_page = cx.new(|cx| {
            SettingsPage::new(
                Arc::clone(&backend),
                session.clone(),
                runners.clone(),
                navigation.clone(),
                cx,
            )
        });

        // Layer 5 & 6 Modal Popups and Dialogs
        let repo_manager_modal = cx.new(|cx| {
            RepoManagerModal::new(
                Arc::clone(&backend),
                library.clone(),
                navigation.clone(),
                session.clone(),
                cx,
            )
        });

        let add_repo_modal = cx.new(|cx| {
            AddRepoModal::new(
                Arc::clone(&backend),
                navigation.clone(),
                session.clone(),
                library.clone(),
                cx,
            )
        });

        let download_game_modal = cx.new(|cx| {
            DownloadGameModal::new(
                Arc::clone(&backend),
                navigation.clone(),
                session.clone(),
                runners.clone(),
                cx,
            )
        });

        let game_settings_modal = cx.new(|cx| {
            GameSettingsModal::new(
                Arc::clone(&backend),
                navigation.clone(),
                session.clone(),
                library.clone(),
                runners.clone(),
                cx,
            )
        });

        let dialog_overlay = cx.new(|cx| DialogOverlay::new(navigation.clone(), cx));

        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        // 1. Observe library active installation changes to update background stage and re-render
        let bg_stage_for_lib = background_stage.clone();
        let bg_controls_for_lib = background_controls.clone();
        cx.observe(&library, move |_this, lib_entity, cx| {
            let active_custom_bg = lib_entity
                .read(cx)
                .active_install()
                .map(|card| card.background_path.clone());
            let resolved = match active_custom_bg {
                Some(custom_path) => {
                    resolve_background_asset_path(custom_path.as_deref(), None)
                }
                None => {
                    let preset = bg_controls_for_lib.read(cx).active_preset();
                    resolve_background_asset_path(None, Some(preset))
                }
            };
            bg_stage_for_lib.update(cx, |stage, cx| {
                stage.set_background(resolved, cx);
            });
            cx.notify();
        })
        .detach();

        // 2. Observe navigation state for reactive layer dismissals, popup syncing, and route switching
        let dl_modal_for_nav = download_game_modal.clone();
        let gs_modal_for_nav = game_settings_modal.clone();
        let rm_modal_for_nav = repo_manager_modal.clone();
        let ar_modal_for_nav = add_repo_modal.clone();
        let sess_for_nav = session.clone();

        cx.observe(&navigation, move |_this, nav_entity, cx| {
            let nav = nav_entity.read(cx);
            match &nav.popup {
                ActivePopup::DownloadGame { game_id } => {
                    let sess = sess_for_nav.read(cx);
                    let def_install = sess.global_settings.default_install_dir.clone();
                    let def_prefix = sess.global_settings.default_prefix_dir.clone();
                    let gid = game_id.clone();
                    dl_modal_for_nav.update(cx, |modal, cx| {
                        modal.set_game(gid, &def_install, &def_prefix, cx);
                    });
                }
                ActivePopup::GameSettings {
                    install_id,
                    initial_tab,
                } => {
                    let iid = install_id.clone();
                    let tab = *initial_tab;
                    gs_modal_for_nav.update(cx, |modal, cx| {
                        modal.sync_for_install(&iid, tab, cx);
                    });
                }
                ActivePopup::RepoManager => {
                    rm_modal_for_nav.update(cx, |modal, cx| {
                        modal.sync_repos(cx);
                    });
                }
                ActivePopup::AddRepo => {
                    ar_modal_for_nav.update(cx, |modal, cx| {
                        modal.reset_form(cx);
                    });
                }
                ActivePopup::None => {}
            }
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
            _library: library,
            _queue: queue,
            _runners: runners,
            session,
            _background_cache: background_cache,
            focus_handle,
            last_active_overlay: ActiveOverlay::None,
            background_stage,
            background_controls,
            home_overlays,
            sidebar,
            manifests_drawer,
            install_context_menu,
            downloads_page,
            runners_page,
            settings_page,
            repo_manager_modal,
            add_repo_modal,
            download_game_modal,
            game_settings_modal,
            dialog_overlay,
        }
    }

    /// Accessor for the active background stage entity.
    pub fn background_stage(&self) -> &Entity<BackgroundStage> {
        &self.background_stage
    }

    /// Accessor for the HomeStage HUD overlays entity.
    pub fn home_overlays(&self) -> &Entity<HomeOverlaysView> {
        &self.home_overlays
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

    /// Accessor for the downloads page entity.
    pub fn downloads_page(&self) -> &Entity<DownloadsPage> {
        &self.downloads_page
    }

    /// Accessor for the runners page entity.
    pub fn runners_page(&self) -> &Entity<RunnersPage> {
        &self.runners_page
    }

    /// Accessor for the settings page entity.
    pub fn settings_page(&self) -> &Entity<SettingsPage> {
        &self.settings_page
    }

    /// Accessor for the repo manager modal entity.
    pub fn repo_manager_modal(&self) -> &Entity<RepoManagerModal> {
        &self.repo_manager_modal
    }

    /// Accessor for the add repo modal entity.
    pub fn add_repo_modal(&self) -> &Entity<AddRepoModal> {
        &self.add_repo_modal
    }

    /// Accessor for the download game modal entity.
    pub fn download_game_modal(&self) -> &Entity<DownloadGameModal> {
        &self.download_game_modal
    }

    /// Accessor for the game settings modal entity.
    pub fn game_settings_modal(&self) -> &Entity<GameSettingsModal> {
        &self.game_settings_modal
    }

    /// Accessor for the dialog overlay entity.
    pub fn dialog_overlay(&self) -> &Entity<DialogOverlay> {
        &self.dialog_overlay
    }
}

impl Focusable for RootShell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RootShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        let (active_route, drawer_open, context_menu_open, active_popup, has_dialog) = {
            let nav_read = self.navigation.read(cx);
            (
                nav_read.route,
                nav_read.manifests_drawer_open,
                nav_read.context_menu_open,
                nav_read.popup.clone(),
                !nav_read.dialog_queue.is_empty(),
            )
        };

        let current_overlay = if has_dialog {
            ActiveOverlay::Dialog
        } else if active_popup != ActivePopup::None {
            ActiveOverlay::Popup(active_popup.clone())
        } else {
            ActiveOverlay::None
        };

        if current_overlay != self.last_active_overlay {
            self.last_active_overlay = current_overlay.clone();
            match &current_overlay {
                ActiveOverlay::Dialog => {
                    self.dialog_overlay
                        .update(cx, |dlg, cx| dlg.focus_initial(window, cx));
                }
                ActiveOverlay::Popup(ActivePopup::RepoManager) => {
                    self.repo_manager_modal
                        .update(cx, |m, cx| m.focus_initial(window, cx));
                }
                ActiveOverlay::Popup(ActivePopup::AddRepo) => {
                    self.add_repo_modal
                        .update(cx, |m, cx| m.focus_initial(window, cx));
                }
                ActiveOverlay::Popup(ActivePopup::DownloadGame { .. }) => {
                    self.download_game_modal
                        .update(cx, |m, cx| m.focus_initial(window, cx));
                }
                ActiveOverlay::Popup(ActivePopup::GameSettings { .. }) => {
                    self.game_settings_modal
                        .update(cx, |m, cx| m.focus_initial(window, cx));
                }
                ActiveOverlay::Popup(ActivePopup::None) | ActiveOverlay::None => {
                    self.focus_handle.focus(window, cx);
                }
            }
        }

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
                    this.navigation.update(cx, |nav, cx| {
                        nav.dismiss_top_layer();
                        cx.notify();
                    });
                }
            }));

        // Layer 0: Background Stage
        root = root.child(self.background_stage.clone());

        // Layer 1: HomeStage or PageHost
        match active_route {
            Route::Home => {
                // Floating Background Controls at top-right
                let controls_anchor = div()
                    .id("background_controls_anchor")
                    .absolute()
                    .top(t.scale.space_md())
                    .right(t.scale.space_md())
                    .child(self.background_controls.clone());

                let home_stage = div()
                    .id("home_stage_layer")
                    .size_full()
                    .absolute()
                    .inset_0()
                    .pl(t.scale.sidebar_width())
                    .child(self.home_overlays.clone())
                    .child(controls_anchor);

                root = root.child(home_stage);
            }
            Route::Downloads => {
                let page_host = div()
                    .id("page_host_downloads")
                    .size_full()
                    .absolute()
                    .inset_0()
                    .pl(t.scale.sidebar_width())
                    .child(self.downloads_page.clone());
                root = root.child(page_host);
            }
            Route::Runners => {
                let page_host = div()
                    .id("page_host_runners")
                    .size_full()
                    .absolute()
                    .inset_0()
                    .pl(t.scale.sidebar_width())
                    .child(self.runners_page.clone());
                root = root.child(page_host);
            }
            Route::Settings => {
                let page_host = div()
                    .id("page_host_settings")
                    .size_full()
                    .absolute()
                    .inset_0()
                    .pl(t.scale.sidebar_width())
                    .child(self.settings_page.clone());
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
                .bottom(t.scale.hud_toast_bottom_offset())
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
                                SessionEntity::update_and_notify(&this.session, cx, |sess| {
                                    sess.dismiss_toast(toast_id);
                                });
                            }))
                            .child("×"),
                    );
                toast_container = toast_container.child(toast_item);
            }
            root = root.child(toast_container);
        }

        // Layer 5: Popup Modal Host
        match &active_popup {
            ActivePopup::RepoManager => {
                root = root.child(self.repo_manager_modal.clone());
            }
            ActivePopup::AddRepo => {
                root = root.child(self.add_repo_modal.clone());
            }
            ActivePopup::DownloadGame { .. } => {
                root = root.child(self.download_game_modal.clone());
            }
            ActivePopup::GameSettings { .. } => {
                root = root.child(self.game_settings_modal.clone());
            }
            ActivePopup::None => {}
        }

        // Layer 6: Dialog Overlay (Topmost Layer)
        if has_dialog {
            root = root.child(self.dialog_overlay.clone());
        }

        root
    }
}
