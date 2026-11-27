pub mod detail_morph;
pub mod drawers;
pub mod home_carousel;
pub mod overview_tab;
pub mod poster_cache;
pub mod top_bar;

pub use overview_tab::validate_official_link_url;

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Styled, Task, Window, div,
};
use hyperx_app_state::format_bytes;
use hyperx_home_stage::{ActiveActionState, resolve_active_action_state};
use hyperx_backend_api::LauncherBackend;
use hyperx_components::tokens::DesignTokens;
use hyperx_domain::{
    ButtonType, GameAction, GameSettingTab, InstallId, QueueCommand, RunningState,
};
use hyperx_gamepad::{Direction, GamepadCommand};
use hyperx_gamepad_ui_ctrl::{
    CardMorphPhase, GamepadDetailTab, GamepadSurface, GamepadUiController, GamepadUiEffect,
};
use hyperx_ui_sfx::{UiSfxEngine, UiSfxKind};

use crate::dynamic_island::panels::downloads_panel::IslandDownloadsPanel;
use crate::dynamic_island::panels::settings_panel::IslandSettingsPanel;
use crate::entities::{LibraryEntity, NavigationEntity, QueueUiEntity, SessionEntity};
use crate::popups::game_settings::GameSettingsModal;

use self::detail_morph::{DetailMorphProps, render_detail_morph};
use self::drawers::{render_downloads_drawer, render_settings_drawer};
use self::home_carousel::{CarouselCardItem, carousel_card_rect, render_home_carousel};
use self::overview_tab::OverviewViewModel;
use self::poster_cache::PosterCache;
use self::top_bar::render_top_bar;

pub struct GamepadShell {
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    library: Entity<LibraryEntity>,
    queue: Entity<QueueUiEntity>,
    session: Entity<SessionEntity>,
    sfx: Arc<UiSfxEngine>,
    controller: GamepadUiController,
    poster_cache: PosterCache,
    opened_install_id: Option<InstallId>,
    morph_gen: usize,
    morph_timer_task: Option<Task<()>>,
    _clock_task: Task<()>,
    downloads_panel: Entity<IslandDownloadsPanel>,
    settings_panel: Entity<IslandSettingsPanel>,
    game_settings_modal: Entity<GameSettingsModal>,
    focus_handle: FocusHandle,
}

impl GamepadShell {
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        library: Entity<LibraryEntity>,
        queue: Entity<QueueUiEntity>,
        session: Entity<SessionEntity>,
        sfx: Arc<UiSfxEngine>,
        cx: &mut Context<Self>,
    ) -> Self {
        let downloads_panel = cx.new(|cx| {
            IslandDownloadsPanel::new(
                Arc::clone(&backend),
                queue.clone(),
                library.clone(),
                session.clone(),
                cx,
            )
        });
        let settings_panel =
            cx.new(|cx| IslandSettingsPanel::new(Arc::clone(&backend), session.clone(), cx));
        let game_settings_modal = cx.new(|cx| {
            let mut modal = GameSettingsModal::new(
                Arc::clone(&backend),
                navigation.clone(),
                session.clone(),
                library.clone(),
                cx,
            );
            modal.set_embedded_mode(true, cx);
            modal
        });

        cx.observe(&library, |this, library, cx| {
            let lib = library.read(cx);
            let game_count = lib.installs.len();
            let opened_exists = this
                .opened_install_id
                .as_ref()
                .is_some_and(|id| lib.installs.iter().any(|i| &i.id == id));
            this.controller.sync_game_count(game_count, opened_exists);
            if !opened_exists {
                this.opened_install_id = None;
                this.morph_timer_task = None;
            }
            cx.notify();
        })
        .detach();

        cx.observe(&queue, |_, _, cx| cx.notify()).detach();
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        let clock_session = session.clone();
        let clock_task = cx.spawn(async move |weak_self, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                let is_idle =
                    clock_session.read_with(cx, |s, _| s.running_state == RunningState::Idle);
                if is_idle {
                    let _ = weak_self.update(cx, |_, cx| cx.notify());
                }
            }
        });

        Self {
            backend,
            navigation,
            library,
            queue,
            session,
            sfx,
            controller: GamepadUiController::new(),
            poster_cache: PosterCache::new(64),
            opened_install_id: None,
            morph_gen: 0,
            morph_timer_task: None,
            _clock_task: clock_task,
            downloads_panel,
            settings_panel,
            game_settings_modal,
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn active_surface(&self) -> GamepadSurface {
        self.controller.surface()
    }

    pub fn reset_overlays(&mut self, cx: &mut Context<Self>) {
        self.controller = GamepadUiController::new();
        self.opened_install_id = None;
        self.morph_timer_task = None;
        cx.notify();
    }

    pub fn handle_escape(&mut self, cx: &mut Context<Self>) -> bool {
        match self.controller.surface() {
            GamepadSurface::Home => false,
            GamepadSurface::Detail => {
                if self.controller.active_detail_tab() != GamepadDetailTab::Overview
                    && self
                        .game_settings_modal
                        .update(cx, |m, cx| m.dismiss_back_capture(cx))
                {
                    self.play_sfx(Some(UiSfxKind::Back));
                    cx.notify();
                    return true;
                }
                let res = self.controller.begin_collapse_detail();
                self.play_sfx(res.sfx);
                self.start_morph_timer(true, cx);
                cx.notify();
                true
            }
            GamepadSurface::DownloadsDrawer => {
                let res = self.controller.toggle_downloads_drawer(false);
                self.play_sfx(res.sfx);
                cx.notify();
                true
            }
            GamepadSurface::SettingsDrawer => {
                if self
                    .settings_panel
                    .update(cx, |p, cx| p.dismiss_back_capture(cx))
                {
                    self.play_sfx(Some(UiSfxKind::Back));
                    cx.notify();
                    return true;
                }
                let res = self.controller.toggle_settings_drawer(false);
                self.play_sfx(res.sfx);
                cx.notify();
                true
            }
        }
    }

    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let game_count = self.library.read(cx).installs.len();
        let embedded_capturing_back = match self.controller.surface() {
            GamepadSurface::SettingsDrawer => {
                let panel = self.settings_panel.read(cx);
                panel.is_editing_text() || panel.has_inline_confirmation()
            }
            GamepadSurface::Detail
                if self.controller.active_detail_tab() != GamepadDetailTab::Overview =>
            {
                self.game_settings_modal.read(cx).is_capturing_back()
            }
            _ => false,
        };

        let result = self
            .controller
            .handle_command(cmd, game_count, embedded_capturing_back);
        self.play_sfx(result.sfx);

        match result.effect {
            GamepadUiEffect::None => return false,
            GamepadUiEffect::SelectCard(idx) => {
                if let Some(install) = self.library.read(cx).installs.get(idx).cloned() {
                    self.sync_selected_install(&install.id, cx);
                }
            }
            GamepadUiEffect::OpenAddGameModal => {
                NavigationEntity::update_and_notify(&self.navigation, cx, |nav| {
                    nav.popup = hyperx_domain::ActivePopup::DownloadGame {
                        game_id: String::new(),
                    };
                });
            }
            GamepadUiEffect::EnterDetail { card_idx } => {
                if let Some(install) = self.library.read(cx).installs.get(card_idx).cloned() {
                    self.opened_install_id = Some(install.id.clone());
                    self.sync_selected_install(&install.id, cx);
                    self.game_settings_modal.update(cx, |modal, cx| {
                        modal.sync_for_install(&install.id, GameSettingTab::Launch, cx);
                    });
                    self.start_morph_timer(false, cx);
                }
            }
            GamepadUiEffect::CollapseDetail => {
                self.start_morph_timer(true, cx);
            }
            GamepadUiEffect::SwitchDetailTab(tab) => {
                if let Some(mapped) = map_detail_tab_to_game_setting_tab(tab) {
                    self.game_settings_modal.update(cx, |modal, cx| {
                        modal.set_active_tab(mapped, cx);
                    });
                }
            }
            GamepadUiEffect::TriggerPrimaryAction => {
                self.trigger_primary_cta(cx);
            }
            GamepadUiEffect::OpenGameFolder => {
                self.game_settings_modal.update(cx, |modal, cx| {
                    modal.trigger_open_install_dir(cx);
                });
            }
            GamepadUiEffect::OpenDownloadsDrawer | GamepadUiEffect::CloseDownloadsDrawer => {}
            GamepadUiEffect::OpenSettingsDrawer | GamepadUiEffect::CloseSettingsDrawer => {}
            GamepadUiEffect::DelegateToEmbeddedSettings(sub_cmd) => {
                self.game_settings_modal.update(cx, |modal, cx| {
                    modal.handle_gamepad_command(sub_cmd, window, cx);
                });
            }
            GamepadUiEffect::DelegateToDownloads(sub_cmd) => {
                self.downloads_panel.update(cx, |panel, cx| {
                    panel.handle_gamepad_command(sub_cmd, window, cx);
                });
            }
            GamepadUiEffect::DelegateToSettings(sub_cmd) => {
                self.settings_panel.update(cx, |panel, cx| {
                    panel.handle_gamepad_command(sub_cmd, window, cx);
                });
            }
        }

        cx.notify();
        true
    }

    fn start_morph_timer(&mut self, clear_opened_on_finish: bool, cx: &mut Context<Self>) {
        self.morph_gen = self.morph_gen.wrapping_add(1);
        let dur = cx.global::<DesignTokens>().motion.card_morph();
        self.morph_timer_task = Some(cx.spawn(async move |weak_self, cx| {
            cx.background_executor().timer(dur).await;
            let _ = weak_self.update(cx, |this, cx| {
                this.controller.finish_morph_animation();
                if clear_opened_on_finish && this.controller.surface() == GamepadSurface::Home {
                    this.opened_install_id = None;
                }
                this.morph_timer_task = None;
                cx.notify();
            });
        }));
    }

    fn sync_selected_install(&self, install_id: &str, cx: &mut Context<Self>) {
        let id = install_id.to_string();
        self.library.update(cx, |lib, cx| {
            lib.active_install_id = Some(id.clone());
            cx.notify();
        });
        let fut = self.backend.select_install(&id);
        let library = self.library.clone();
        let task = cx.background_executor().spawn(fut);
        cx.spawn(async move |_, cx| {
            if let Ok(details) = task.await {
                library.update(cx, |lib, cx| {
                    lib.details.insert(id, details);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn play_sfx(&self, sfx: Option<UiSfxKind>) {
        if let Some(kind) = sfx {
            self.sfx.play(kind);
        }
    }

    fn trigger_primary_cta(&self, cx: &mut Context<Self>) {
        let Some(install_id) = self.opened_install_id.clone() else {
            return;
        };
        let lib = self.library.read(cx);
        let Some(install) = lib.installs.iter().find(|i| i.id == install_id).cloned() else {
            return;
        };
        let _game = lib.catalog.iter().find(|g| g.id == install.game_id).cloned();
        let queue = self.queue.read(cx);
        let action_state: ActiveActionState =
            resolve_active_action_state(&install, None, None, queue);
        let btn_type = action_state.button_type;

        let running_state = self.session.read(cx).running_state;
        if btn_type == ButtonType::Launch && running_state != RunningState::Idle {
            return;
        }

        let sfx_kind = GamepadUiController::primary_cta_sfx(btn_type);
        self.sfx.play(sfx_kind);

        match btn_type {
            ButtonType::Launch => {
                let fut = self
                    .backend
                    .trigger_game_action(&install.id, GameAction::Launch);
                self.dispatch_backend_error_toast(fut, cx);
            }
            ButtonType::Update => {
                let fut = self
                    .backend
                    .trigger_game_action(&install.id, GameAction::Update);
                self.dispatch_backend_error_toast(fut, cx);
            }
            ButtonType::Download => {
                NavigationEntity::update_and_notify(&self.navigation, cx, |nav| {
                    nav.popup = hyperx_domain::ActivePopup::DownloadGame {
                        game_id: install.game_id.clone(),
                    };
                });
            }
            ButtonType::Resume => {
                if let Some(job_id) = action_state.active_job_id {
                    let fut = self.backend.queue_command(QueueCommand::Resume(job_id));
                    self.dispatch_backend_error_toast(fut, cx);
                }
            }
            ButtonType::Pause => {
                if let Some(job_id) = action_state.active_job_id {
                    let fut = self.backend.queue_command(QueueCommand::Pause(job_id));
                    self.dispatch_backend_error_toast(fut, cx);
                }
            }
            ButtonType::Queued => {}
        }
    }

    fn dispatch_backend_error_toast<T: Send + 'static>(
        &self,
        fut: hyperx_backend_api::BackendFuture<Result<T, hyperx_domain::events::BackendError>>,
        cx: &mut Context<Self>,
    ) {
        let session = self.session.clone();
        let task = cx.background_executor().spawn(fut);
        cx.spawn(async move |_, cx| {
            if let Err(err) = task.await {
                session.update(cx, |sess, cx| {
                    sess.push_toast(err.to_string(), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let is_editing = self.game_settings_modal.read(cx).is_editing_text()
            || self.settings_panel.read(cx).is_editing_text();
        if is_editing && key != "escape" {
            return;
        }
        let cmd = match key {
            "left" => Some(GamepadCommand::Navigate(Direction::Left)),
            "right" => Some(GamepadCommand::Navigate(Direction::Right)),
            "up" => Some(GamepadCommand::Navigate(Direction::Up)),
            "down" => Some(GamepadCommand::Navigate(Direction::Down)),
            "enter" | "space" => Some(GamepadCommand::Confirm),
            "escape" | "backspace" => Some(GamepadCommand::Back),
            "[" => Some(GamepadCommand::PrevTab),
            "]" | "tab" => Some(GamepadCommand::NextTab),
            _ => None,
        };
        if let Some(cmd) = cmd
            && self.handle_gamepad_command(cmd, window, cx)
        {
            cx.stop_propagation();
        }
    }
}

impl Focusable for GamepadShell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for GamepadShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.global::<DesignTokens>();
        let lib = self.library.read(cx);
        let queue = self.queue.read(cx);
        let active_download_count =
            queue.snapshot.queued.len() + usize::from(queue.snapshot.running.is_some());

        let cards: Vec<CarouselCardItem> = lib
            .installs
            .iter()
            .map(|install| {
                let game = lib.catalog.iter().find(|g| g.id == install.game_id);
                let poster_raw = install
                    .poster_image_path
                    .as_deref()
                    .or_else(|| game.and_then(|g| g.poster_image_path.as_deref()));
                let poster_path = self
                    .poster_cache
                    .resolve(poster_raw)
                    .map(|p| p.to_string_lossy().into_owned());
                CarouselCardItem {
                    title: install.display_name.clone(),
                    description: game.map(|g| g.description.clone()).unwrap_or_default(),
                    icon_path: install.icon_path.clone(),
                    poster_path,
                }
            })
            .collect();

        let card_count = cards.len();
        let focused_index = self.controller.focused_index();
        let surface = self.controller.surface();
        let morph_phase = self.controller.morph_phase();
        let active_detail_tab = self.controller.active_detail_tab();

        let downloads_btn_entity = cx.entity().clone();
        let settings_btn_entity = cx.entity().clone();
        let carousel_entity = cx.entity().clone();
        let add_entity = cx.entity().clone();

        let mut root = div()
            .id("gamepad-shell-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .child(render_top_bar(
                active_download_count,
                move |_, cx| {
                    downloads_btn_entity.update(cx, |this, cx| {
                        let res = this.controller.toggle_downloads_drawer(true);
                        this.play_sfx(res.sfx);
                        cx.notify();
                    });
                },
                move |_, cx| {
                    settings_btn_entity.update(cx, |this, cx| {
                        let res = this.controller.toggle_settings_drawer(true);
                        this.play_sfx(res.sfx);
                        cx.notify();
                    });
                },
                &t,
            ))
            .child(render_home_carousel(
                &cards,
                focused_index,
                move |idx, window, cx| {
                    carousel_entity.update(cx, |this, cx| {
                        if this.controller.focused_index() == idx {
                            this.handle_gamepad_command(GamepadCommand::Confirm, window, cx);
                        } else if let Some(sfx) =
                            this.controller.set_focused_index(idx, card_count)
                        {
                            if let Some(install) =
                                this.library.read(cx).installs.get(idx).cloned()
                            {
                                this.sync_selected_install(&install.id, cx);
                            }
                            this.play_sfx(Some(sfx));
                            cx.notify();
                        }
                    });
                },
                move |_, cx| {
                    add_entity.update(cx, |this, cx| {
                        this.play_sfx(Some(UiSfxKind::Confirm));
                        NavigationEntity::update_and_notify(&this.navigation, cx, |nav| {
                            nav.popup = hyperx_domain::ActivePopup::DownloadGame {
                                game_id: String::new(),
                            };
                        });
                    });
                },
                &t,
            ));

        if (surface == GamepadSurface::Detail || morph_phase != CardMorphPhase::Closed)
            && let Some(install_id) = &self.opened_install_id
            && let Some(install) = lib.installs.iter().find(|i| &i.id == install_id)
        {
            let game = lib.catalog.iter().find(|g| g.id == install.game_id);
            let action_state = resolve_active_action_state(install, None, None, queue);
            let btn_type = action_state.button_type;
            let size_bytes = lib
                .details
                .get(&install.id)
                .map(|d| d.installed_size_bytes)
                .filter(|&b| b > 0)
                .or_else(|| game.map(|g| g.installed_size_bytes).filter(|&b| b > 0));
            let size_str = size_bytes
                .map(format_bytes)
                .unwrap_or_else(|| "—".to_string());
            let status_str = match btn_type {
                ButtonType::Launch => "Ready to Play",
                ButtonType::Update => "Update Available",
                ButtonType::Pause => "Downloading",
                ButtonType::Resume => "Paused",
                ButtonType::Queued => "Queued",
                ButtonType::Download => "Not Installed",
            };
            let overview_vm = OverviewViewModel::from_sources(
                game.map(|g| &g.overview),
                Some(install.installed_version.as_str()),
                Some(size_str.as_str()),
            );
            let origin_rect = carousel_card_rect(focused_index, focused_index, &t);

            let cta_entity = cx.entity().clone();
            let verify_entity = cx.entity().clone();
            let folder_entity = cx.entity().clone();
            let settings_tab_entity = cx.entity().clone();
            let tab_entity = cx.entity().clone();

            root = root.child(render_detail_morph(
                DetailMorphProps {
                    phase: morph_phase,
                    morph_gen: self.morph_gen,
                    origin_rect,
                    title: &install.display_name,
                    description: game.map(|g| g.description.as_str()).unwrap_or(""),
                    icon_path: install.icon_path.as_deref(),
                    button_type: btn_type,
                    version_label: &install.installed_version,
                    size_label: &size_str,
                    status_label: status_str,
                    active_tab: active_detail_tab,
                    overview_vm: &overview_vm,
                    game_settings_modal: &self.game_settings_modal,
                },
                move |_, cx| {
                    cta_entity.update(cx, |this, cx| this.trigger_primary_cta(cx));
                },
                move |_, cx| {
                    verify_entity.update(cx, |this, cx| {
                        let sfx = this.controller.set_detail_tab(GamepadDetailTab::Manage);
                        this.play_sfx(sfx);
                        this.game_settings_modal.update(cx, |modal, cx| {
                            modal.set_active_tab(GameSettingTab::Manage, cx);
                        });
                        cx.notify();
                    });
                },
                move |_, cx| {
                    folder_entity.update(cx, |this, cx| {
                        this.play_sfx(Some(UiSfxKind::Confirm));
                        this.game_settings_modal.update(cx, |modal, cx| {
                            modal.trigger_open_install_dir(cx);
                        });
                    });
                },
                move |_, cx| {
                    settings_tab_entity.update(cx, |this, cx| {
                        let sfx = this.controller.set_detail_tab(GamepadDetailTab::Launch);
                        this.play_sfx(sfx);
                        this.game_settings_modal.update(cx, |modal, cx| {
                            modal.set_active_tab(GameSettingTab::Launch, cx);
                        });
                        cx.notify();
                    });
                },
                move |tab, _, cx| {
                    tab_entity.update(cx, |this, cx| {
                        let sfx = this.controller.set_detail_tab(tab);
                        this.play_sfx(sfx);
                        if let Some(mapped) = map_detail_tab_to_game_setting_tab(tab) {
                            this.game_settings_modal.update(cx, |modal, cx| {
                                modal.set_active_tab(mapped, cx);
                            });
                        }
                        cx.notify();
                    });
                },
                &t,
            ));
        }

        if surface == GamepadSurface::DownloadsDrawer {
            let close_entity = cx.entity().clone();
            root = root.child(render_downloads_drawer(
                &self.downloads_panel,
                move |_, cx| {
                    close_entity.update(cx, |this, cx| {
                        let res = this.controller.toggle_downloads_drawer(false);
                        this.play_sfx(res.sfx);
                        cx.notify();
                    });
                },
                &t,
            ));
        } else if surface == GamepadSurface::SettingsDrawer {
            let close_entity = cx.entity().clone();
            root = root.child(render_settings_drawer(
                &self.settings_panel,
                move |_, cx| {
                    close_entity.update(cx, |this, cx| {
                        let res = this.controller.toggle_settings_drawer(false);
                        this.play_sfx(res.sfx);
                        cx.notify();
                    });
                },
                &t,
            ));
        }

        root
    }
}

fn map_detail_tab_to_game_setting_tab(tab: GamepadDetailTab) -> Option<GameSettingTab> {
    match tab {
        GamepadDetailTab::Overview => None,
        GamepadDetailTab::Launch => Some(GameSettingTab::Launch),
        GamepadDetailTab::Compatibility => Some(GameSettingTab::Compat),
        GamepadDetailTab::Shader => Some(GameSettingTab::Shader),
        GamepadDetailTab::Manage => Some(GameSettingTab::Manage),
        GamepadDetailTab::Uninstall => Some(GameSettingTab::Uninstall),
    }
}
