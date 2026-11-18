//! Root shell view coordinating the multi-layer Z-stack launcher interface.

use std::sync::{Arc, Mutex};

use gpui::{
    Animation, AnimationExt as _, AppContext, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, Styled, Window, div,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{ActivePopup, RunningState};
use hyperx_ui_kit::tokens::{DesignTokens, ThemeExt};

use crate::assets::BackgroundCache;
use crate::popups::{
    AddRepoModal, DialogOverlay, DownloadGameModal, GameSettingsModal, RepoManagerModal,
};
use crate::state::library::LibraryEntity;
use crate::state::navigation::NavigationEntity;
use crate::state::queue::QueueUiEntity;
use crate::state::runners::RunnersEntity;
use crate::state::session::SessionEntity;
use crate::state::profile::{UserProfileStore, resolve_profile_dir};
use crate::views::notification_island::{IslandHubDeps, NotificationIsland};
use crate::views::background_stage::BackgroundStage;
use crate::views::home_overlays::HomeOverlaysView;
use crate::views::install_context_menu::InstallContextMenu;
use crate::views::manifests_drawer::ManifestsDrawer;
use crate::views::resolve_background_asset_path;
use crate::views::setup_screen::SetupScreen;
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
    _session: Entity<SessionEntity>,
    _background_cache: Arc<Mutex<BackgroundCache>>,
    focus_handle: FocusHandle,
    last_active_overlay: ActiveOverlay,
    background_stage: Entity<BackgroundStage>,
    notification_island: Entity<NotificationIsland>,
    home_overlays: Entity<HomeOverlaysView>,
    sidebar: Entity<Sidebar>,
    manifests_drawer: Entity<ManifestsDrawer>,
    install_context_menu: Entity<InstallContextMenu>,
    repo_manager_modal: Entity<RepoManagerModal>,
    add_repo_modal: Entity<AddRepoModal>,
    download_game_modal: Entity<DownloadGameModal>,
    game_settings_modal: Entity<GameSettingsModal>,
    dialog_overlay: Entity<DialogOverlay>,
    setup_screen: Entity<SetupScreen>,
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
        Self::new_with_profile_store(
            backend,
            navigation,
            library,
            queue,
            runners,
            session,
            background_cache,
            UserProfileStore::new(resolve_profile_dir()),
            cx,
        )
    }

    /// Creates and wires the complete root shell hierarchy using an explicit profile store.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_profile_store(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        runners: Entity<RunnersEntity>,
        session: Entity<SessionEntity>,
        background_cache: Arc<Mutex<BackgroundCache>>,
        profile_store: UserProfileStore,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();

        // Layer 0: Background Stage
        let bg_cache_clone = Arc::clone(&background_cache);
        let initial_bg_path = resolve_background_asset_path(None, None);
        let background_stage = cx.new(|cx| {
            BackgroundStage::new(bg_cache_clone, Some(initial_bg_path), cx)
        });

        // Layer 7: Top-Center Dynamic Island (Notifications, Live Clock, Profile, Unified Menu Hub)
        let island_session = session.clone();
        let hub_deps = IslandHubDeps {
            backend: Arc::clone(&backend),
            library: library.clone(),
            queue: queue.clone(),
            runners: runners.clone(),
        };
        let setup_screen = cx.new(|cx| {
            SetupScreen::new(
                Arc::clone(&backend),
                runners.clone(),
                session.clone(),
                profile_store.clone(),
                cx,
            )
        });

        let notification_island = cx.new(|cx| {
            NotificationIsland::new(island_session, profile_store, cx).with_hub_deps(hub_deps, cx)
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
        let sess_for_lib = session.clone();
        cx.observe(&library, move |_this, lib_entity, cx| {
            let lib = lib_entity.read(cx);
            let default_mode = sess_for_lib.read(cx).global_settings.default_background_mode;
            let active_card = lib.active_install();
            let resolved_img = match active_card.map(|c| c.background_path.clone()) {
                Some(custom_path) => {
                    resolve_background_asset_path(custom_path.as_deref(), None)
                }
                None => {
                    let cat_bg = lib
                        .active_catalog_entry()
                        .and_then(|e| e.banner_url.as_deref());
                    resolve_background_asset_path(cat_bg, None)
                }
            };
            let video_path = active_card
                .and_then(|c| c.background_video_path.clone())
                .or_else(|| {
                    lib.active_catalog_entry()
                        .and_then(|e| e.background_video_path.clone())
                });
            let mode = lib
                .active_details()
                .map(|d| d.media_mode)
                .unwrap_or(default_mode);
            bg_stage_for_lib.update(cx, |stage, cx| {
                stage.set_background_media(resolved_img, video_path, mode, cx);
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
                    let use_shared_prefix = sess.global_settings.use_shared_prefix;
                    let gid = game_id.clone();
                    dl_modal_for_nav.update(cx, |modal, cx| {
                        modal.set_game(gid, &def_install, &def_prefix, use_shared_prefix, cx);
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

        // 4. Observe runners for reactive runner installation progress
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
            _session: session,
            _background_cache: background_cache,
            focus_handle,
            last_active_overlay: ActiveOverlay::None,
            background_stage,
            notification_island,
            home_overlays,
            sidebar,
            manifests_drawer,
            install_context_menu,
            repo_manager_modal,
            add_repo_modal,
            download_game_modal,
            game_settings_modal,
            dialog_overlay,
            setup_screen,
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

    /// Accessor for the Layer 7 Dynamic Island HUD entity.
    pub fn notification_island(&self) -> &Entity<NotificationIsland> {
        &self.notification_island
    }

    fn focus_active_overlay(
        &self,
        overlay: &ActiveOverlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match overlay {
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
}

impl Focusable for RootShell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RootShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();

        if !self._session.read(cx).global_settings.setup_completed {
            return div()
                .id("hyperx_root_shell_setup")
                .size_full()
                .relative()
                .overflow_hidden()
                .bg(t.colors.bg_canvas)
                .child(self.background_stage.clone())
                .child(self.setup_screen.clone())
                .into_any_element();
        }

        let (context_menu_open, active_popup, has_dialog) = {
            let nav_read = self.navigation.read(cx);
            (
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

        let stale_input_focus = self
            .notification_island
            .read(cx)
            .active_inactive_input_focus_handles(cx)
            .into_iter()
            .any(|h| h.is_focused(window));
        if current_overlay != self.last_active_overlay
            || stale_input_focus
            || window.focused(cx).is_none()
        {
            self.last_active_overlay = current_overlay.clone();
            self.focus_active_overlay(&current_overlay, window, cx);
        }

        let mut root = div()
            .id("hyperx_root_shell")
            .track_focus(&self.focus_handle)
            .key_context("root_shell")
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(t.colors.bg_canvas)
            // Layer 7 Dynamic Island Esc priority (dropdown -> expanded island -> underlying modals)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    let dismissed_dropdown = this
                        .notification_island
                        .update(cx, |island, cx| island.dismiss_open_dropdown(cx));
                    if dismissed_dropdown {
                        cx.stop_propagation();
                        return;
                    }
                    let collapsed = this
                        .notification_island
                        .update(cx, |island, cx| island.collapse_if_expanded(cx));
                    if collapsed {
                        let overlay = this.last_active_overlay.clone();
                        this.focus_active_overlay(&overlay, window, cx);
                        cx.stop_propagation();
                    }
                }
            }))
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

        // Layer 0.5: Animated Frosted Glass Effect while a game session is running
        if self._session.read(cx).running_state != RunningState::Idle {
            let glass_tint = t.colors.bg_hud_pill;
            let glass_glow = t.colors.accent_soft;
            let glass_overlay = div()
                .id("session_running_glass_layer")
                .size_full()
                .absolute()
                .inset_0()
                .bg(glass_tint)
                .child(
                    div()
                        .size_full()
                        .bg(glass_glow)
                        .with_animation(
                            "session_glass_breathe",
                            Animation::new(std::time::Duration::from_millis(2400)).repeat(),
                            move |el, delta| {
                                let wave = (delta * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                                el.opacity(0.18 + wave * 0.32)
                            },
                        ),
                );
            root = root.child(glass_overlay);
        }

        // Layer 1: HomeStage
        let home_stage = div()
            .id("home_stage_layer")
            .size_full()
            .absolute()
            .inset_0()
            .pl(t.scale.sidebar_width())
            .child(self.home_overlays.clone());
        root = root.child(home_stage);

        // Layer 2: Persistent Sidebar Dock Rail
        root = root.child(self.sidebar.clone());

        // Layer 4: Context Menu
        if context_menu_open {
            root = root.child(self.install_context_menu.clone());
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

        // Layer 6: Dialog Overlay
        if has_dialog {
            root = root.child(self.dialog_overlay.clone());
        }

        // Layer 7: Top-Center Dynamic Island (Highest interactive HUD, transparent pass-through)
        root = root.child(
            div()
                .id("layer_7_notification_island")
                .absolute()
                .top(t.scale.space_md())
                .left_0()
                .right_0()
                .flex()
                .flex_col()
                .items_center()
                .child(self.notification_island.clone()),
        );

        root.into_any_element()
    }
}
