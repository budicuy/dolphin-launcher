//! Download / Import Existing game installation modal dialog for Linux.

use std::collections::HashSet;
use std::sync::Arc;

use gpui::{App, AppContext, Context, Entity, FocusHandle, Focusable, ScrollHandle, Window};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::ComponentSfxEvent;
use dolphin_components::text_input::PathInput;
use dolphin_components::toggle_switch::ToggleSwitch;
use dolphin_components::tokens::DesignTokens;
use dolphin_components::{ActiveLocale, LocaleExt};
use dolphin_domain::{DiskSpaceEstimate, GamePreflightInfo};
pub use dolphin_ui_controllers::download_wizard::import_rules;
use dolphin_ui_controllers::download_wizard::{
    compute_disk_estimate_from_preflight, default_disk_estimate, default_install_path,
    effective_download_bytes, effective_required_bytes,
    import_rules::{ImportFormState, build_modal_submit_request, should_reveal_exe_override_on_error},
    toggle_optional_package_in_set,
};

use crate::entities::{LibraryEntity, NavigationEntity, SessionEntity};

/// Modal view for installing or importing an existing game on Linux.
pub mod view;

/// Focus scope identifier for [`DownloadGameModal`].
pub const DOWNLOAD_WIZARD_SCOPE_ID: &str = "download_wizard";

pub struct DownloadGameModal {
    pub(super) backend: Arc<dyn LauncherBackend>,
    pub(super) library: Entity<LibraryEntity>,
    pub(super) navigation: Entity<NavigationEntity>,
    pub(super) session: Entity<SessionEntity>,
    pub(super) game_id: String,
    pub(super) install_dir_input: Entity<PathInput>,
    pub(super) executable_path_input: Entity<PathInput>,
    pub(super) prefix_dir_input: Entity<PathInput>,
    pub(super) auto_default_install_dir: String,
    pub(super) existing_install_toggle: Entity<ToggleSwitch>,
    pub(super) skip_hash_toggle: Entity<ToggleSwitch>,
    pub(super) verify_on_import_toggle: Entity<ToggleSwitch>,
    pub(super) import_state: ImportFormState,
    pub(super) disk_estimate: DiskSpaceEstimate,
    pub(super) preflight: Option<GamePreflightInfo>,
    pub(super) is_loading_preflight: bool,
    pub(super) preflight_error: Option<String>,
    pub(super) selected_optional_packages: HashSet<String>,
    pub(super) preflight_generation: u64,
    pub(super) is_submitting: bool,
    pub(super) focus_handle: FocusHandle,
    pub(super) body_scroll: ScrollHandle,
    pub(super) pending_existing_install_mode: Option<bool>,
}

impl DownloadGameModal {
    /// Sets whether the modal is in "Import existing installation" (`true`) or "Install" (`false`) mode.
    pub fn set_existing_install_mode(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.pending_existing_install_mode = Some(enabled);
        self.existing_install_toggle.update(cx, |t, cx| {
            t.checked = enabled;
            cx.notify();
        });
        cx.notify();
    }

    /// Creates a new `DownloadGameModal` allocating all child entities once.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        library: Entity<LibraryEntity>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<ActiveLocale>(|_, cx| cx.notify())
            .detach();

        let focus_handle = cx.focus_handle();

        let install_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_focus_ids("dl_install_dir_text", "dl_install_dir_browse", cx);
            input
        });
        let executable_path_input = cx.new(|cx| {
            let mut input = PathInput::new(false, cx);
            input.set_focus_ids("dl_exe_path_text", "dl_exe_path_browse", cx);
            input
        });
        let prefix_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_focus_ids("dl_prefix_dir_text", "dl_prefix_dir_browse", cx);
            input
        });

        let existing_install_toggle =
            cx.new(|_| ToggleSwitch::new(false).focus_id("dl_existing_toggle"));
        let skip_hash_toggle =
            cx.new(|_| ToggleSwitch::new(false).focus_id("dl_skip_hash_toggle"));
        let verify_on_import_toggle =
            cx.new(|_| ToggleSwitch::new(true).focus_id("dl_verify_toggle"));

        for toggle in [
            &existing_install_toggle,
            &skip_hash_toggle,
            &verify_on_import_toggle,
        ] {
            cx.observe(toggle, |_, _, cx| cx.notify()).detach();
        }

        cx.observe(&install_dir_input, |this, _, cx| {
            this.import_state.set_error(None);
            cx.notify();
        })
        .detach();

        cx.observe(&executable_path_input, |this, _, cx| {
            this.import_state.set_error(None);
            cx.notify();
        })
        .detach();

        cx.observe(&session, |_, _, cx| {
            cx.notify();
        })
        .detach();

        let disk_estimate = default_disk_estimate();

        Self {
            backend,
            library,
            navigation,
            session,
            game_id: String::new(),
            install_dir_input,
            executable_path_input,
            prefix_dir_input,
            auto_default_install_dir: String::new(),
            existing_install_toggle,
            skip_hash_toggle,
            verify_on_import_toggle,
            import_state: ImportFormState::default(),
            disk_estimate,
            preflight: None,
            is_loading_preflight: false,
            preflight_error: None,
            selected_optional_packages: HashSet::new(),
            preflight_generation: 0,
            is_submitting: false,
            focus_handle,
            body_scroll: ScrollHandle::new(),
            pending_existing_install_mode: None,
        }
    }

    /// Returns whether optional manual `.exe` override input is currently visible.
    pub fn show_executable_override(&self) -> bool {
        self.import_state.show_executable_override()
    }

    /// Toggles visibility of the optional manual `.exe` override field without emitting SFX.
    pub fn toggle_executable_override_silent(&mut self, cx: &mut Context<Self>) {
        self.import_state.toggle_exe_override();
        cx.notify();
    }

    /// Sets the optional executable override path without modifying `install_dir_input`.
    pub fn set_executable_path(&mut self, path: impl Into<String>, cx: &mut Context<Self>) {
        self.executable_path_input.update(cx, |pi, cx| {
            pi.set_path(path, cx);
        });
        self.import_state.set_error(None);
        cx.notify();
    }

    /// Returns the executable path input entity (for reactive testing).
    pub fn executable_path_input(&self) -> &Entity<PathInput> {
        &self.executable_path_input
    }

    /// Returns the install directory input entity.
    pub fn install_dir_input(&self) -> &Entity<PathInput> {
        &self.install_dir_input
    }

    /// Returns the prefix directory input entity.
    pub fn prefix_dir_input(&self) -> &Entity<PathInput> {
        &self.prefix_dir_input
    }

    /// Moves initial focus into the modal's default node when opened.
    pub fn focus_initial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// Returns the existing install toggle entity (for reactive testing).
    pub fn existing_install_toggle(&self) -> &Entity<ToggleSwitch> {
        &self.existing_install_toggle
    }

    /// Configures the active target game and populates default installation and prefix paths.
    pub fn set_game(
        &mut self,
        game_id: String,
        default_install_dir: &str,
        _default_prefix_dir: &str,
        cx: &mut Context<Self>,
    ) {
        self.game_id = game_id.clone();
        self.is_submitting = false;

        let install_path = default_install_path(&game_id, default_install_dir);
        self.auto_default_install_dir = install_path.clone();

        self.install_dir_input.update(cx, |pi, cx| {
            pi.set_path(install_path, cx);
        });

        self.prefix_dir_input.update(cx, |pi, cx| {
            // Keep blank by default so backend uses the isolated per-game default prefix
            // instead of submitting the legacy `SHARED` path.
            pi.set_path("", cx);
        });

        self.executable_path_input.update(cx, |pi, cx| {
            pi.set_path("", cx);
        });

        let existing = self.pending_existing_install_mode.take().unwrap_or(false);
        self.existing_install_toggle.update(cx, |t, cx| {
            t.checked = existing;
            cx.notify();
        });
        self.skip_hash_toggle.update(cx, |t, cx| {
            t.checked = false;
            cx.notify();
        });
        self.verify_on_import_toggle.update(cx, |t, cx| {
            t.checked = true;
            cx.notify();
        });
        self.import_state.reset();
        self.selected_optional_packages.clear();
        self.preflight = None;
        self.preflight_error = None;
        self.fetch_preflight(cx);

        cx.notify();
    }

    /// Fetches direct-download preflight sizing and optional audio packs for the active game.
    pub fn fetch_preflight(&mut self, cx: &mut Context<Self>) {
        self.preflight_generation = self.preflight_generation.wrapping_add(1);
        let generation = self.preflight_generation;
        self.is_loading_preflight = true;
        self.preflight_error = None;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let game_id = self.game_id.clone();
        let install_dir = self.install_dir_input.read(cx).path(cx).to_string();

        let task = cx
            .background_executor()
            .spawn(async move { backend.resolve_game_preflight(&game_id, &install_dir).await });

        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |modal, cx| {
                if modal.preflight_generation != generation {
                    return;
                }
                modal.is_loading_preflight = false;
                match res {
                    Ok(info) => {
                        modal.disk_estimate = compute_disk_estimate_from_preflight(&info);
                        modal.preflight = Some(info);
                        modal.preflight_error = None;
                    }
                    Err(err) => {
                        modal.preflight = None;
                        modal.preflight_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Computes total required disk space including selected optional audio packs.
    pub fn effective_required_bytes(&self) -> u64 {
        effective_required_bytes(
            self.preflight.as_ref(),
            &self.disk_estimate,
            &self.selected_optional_packages,
        )
    }

    /// Computes total network download size including selected optional audio packs.
    pub fn effective_download_bytes(&self) -> u64 {
        effective_download_bytes(self.preflight.as_ref(), &self.selected_optional_packages)
    }

    /// Toggles selection of an optional package (audio or quality pack) without emitting SFX.
    pub fn toggle_optional_package_silent(&mut self, pkg_id: &str, cx: &mut Context<Self>) {
        toggle_optional_package_in_set(&mut self.selected_optional_packages, pkg_id);
        cx.notify();
    }

    /// Submits the download or existing game import request without emitting SFX.
    pub fn submit_silent(&mut self, cx: &mut Context<Self>) {
        if self.is_submitting {
            return;
        }

        let install_dir = self.install_dir_input.read(cx).path(cx).to_string();
        let executable_path = self.executable_path_input.read(cx).path(cx).to_string();
        let prefix_dir = self.prefix_dir_input.read(cx).path(cx).to_string();
        let existing = self.existing_install_toggle.read(cx).checked;
        if existing && !self.import_state.is_import_ready(&install_dir) {
            self.import_state.set_error(Some(
                cx.tr("download_wizard.select_existing_dir_err").to_string(),
            ));
            cx.notify();
            return;
        }

        let skip_hash = self.skip_hash_toggle.read(cx).checked;
        let verify_on_import = self.verify_on_import_toggle.read(cx).checked;
        let selected_optional: Vec<String> = self.selected_optional_packages.iter().cloned().collect();

        let req = build_modal_submit_request(
            &self.game_id,
            &install_dir,
            &executable_path,
            &prefix_dir,
            existing,
            skip_hash,
            verify_on_import,
            &selected_optional,
            &self.import_state,
        );

        self.import_state.set_error(None);
        self.is_submitting = true;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let navigation = self.navigation.clone();
        let game_title = self.game_id.clone();

        let task = cx.background_executor().spawn(async move {
            backend.add_install(req).await
        });

        cx.spawn(async move |this, cx| {
            match task.await {
                Ok(_install_id) => {
                    let _ = this.update(cx, |modal, cx| {
                        modal.is_submitting = false;
                        modal.import_state.reset();
                        cx.notify();
                    });

                    session.update(cx, |sess, cx| {
                        let msg = if existing {
                            cx.tf(
                                "download_wizard.imported_success_toast",
                                &[("game", &game_title)],
                            )
                        } else {
                            cx.tf(
                                "download_wizard.install_started_toast",
                                &[("game", &game_title)],
                            )
                        };
                        sess.push_toast(msg, false);
                        cx.notify();
                    });

                    navigation.update(cx, |nav, cx| {
                        nav.close_popup();
                        cx.notify();
                    });
                }
                Err(err) => {
                    let err_msg = err.to_string();
                    let _ = this.update(cx, |modal, cx| {
                        modal.is_submitting = false;
                        if existing && should_reveal_exe_override_on_error(&err_msg) {
                            modal.import_state.reveal_exe_override(Some(err_msg.clone()));
                        } else {
                            modal.import_state.set_error(Some(err_msg.clone()));
                        }
                        cx.notify();
                    });

                    session.update(cx, |sess, cx| {
                        sess.push_toast(
                            cx.tf("download_wizard.install_failed_err", &[("err", &err_msg)]),
                            true,
                        );
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    /// Closes the download modal returning to `ActivePopup::None` without emitting SFX.
    pub fn close_silent(&mut self, cx: &mut Context<Self>) {
        self.is_submitting = false;
        self.navigation.update(cx, |nav, cx| {
            nav.close_popup();
            cx.notify();
        });
        cx.notify();
    }

    /// Closes the download modal and emits `ComponentSfxEvent::Back`.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Back);
        self.close_silent(cx);
    }

    /// Returns `true` when any text input inside the modal is capturing Back/B to exit editing.
    pub fn is_editing_text(&self) -> bool {
        false
    }
}

impl Focusable for DownloadGameModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_wizard_path_input_packs_and_buttons_navigate_2d_and_dismiss_on_back() {
        use std::sync::{Arc, Mutex};
        use dolphin_components::focus::{
            FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusScopeId,
            init_focus_engine,
        };
        use dolphin_components::{ComponentSfxEvent, ComponentSfxSink};
        use dolphin_domain::{ActivePopup, OptionalPackageInfo};
        use gpui::{Bounds, QuitMode, WindowBounds, WindowOptions, size};

        let sfx_events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
        let sfx_log = Arc::clone(&sfx_events);
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(move |cx| {
                let sfx_events = Arc::clone(&sfx_events);
                cx.spawn(async move |cx| {
                    let (win, nav) = cx.update(|cx| {
                        let t = DesignTokens::default();
                        cx.set_global(t);
                        init_focus_engine(cx);
                        let sink_log = Arc::clone(&sfx_log);
                        cx.set_global(ComponentSfxSink(Arc::new(move |ev| {
                            sink_log.lock().unwrap().push(ev);
                        })));
                        let backend = crate::global_hud::settings_panel::test_mock_backend();
                        let library = cx.new(|_| LibraryEntity::default());
                        let nav = cx.new(|_| {
                            let mut n = NavigationEntity::default();
                            n.open_popup(ActivePopup::DownloadGame {
                                game_id: "genshin".into(),
                            });
                            n
                        });
                        let session = cx.new(|_| SessionEntity::new());
                        let nav_w = nav.clone();
                        let win = cx
                            .open_window(
                                WindowOptions {
                                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                        None,
                                        size(t.scale.pixels(960.0), t.scale.pixels(760.0)),
                                        cx,
                                    ))),
                                    ..Default::default()
                                },
                                move |_, cx| {
                                    cx.new(|cx| {
                                        let mut modal = DownloadGameModal::new(
                                            backend, library, nav_w, session, cx,
                                        );
                                        modal.game_id = "genshin".into();
                                        modal.preflight = Some(GamePreflightInfo {
                                            supports_direct_download: true,
                                            optional_packages: vec![OptionalPackageInfo {
                                                id: "audio_jp".into(),
                                                label: "Japanese Audio".into(),
                                                download_size_bytes: 1_000_000,
                                                required_disk_bytes: 1_000_000,
                                            }],
                                            ..Default::default()
                                        });
                                        modal
                                    })
                                },
                            )
                            .expect("open DownloadGameModal window");
                        (win, nav)
                    });
                    let any_win: gpui::AnyWindowHandle = win.into();

                    cx.update(|cx| {
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = win.draw(cx);
                        });
                        let scope = FocusScopeId::from("download_wizard");
                        assert_eq!(cx.global::<FocusEngine>().top_scope_id(), Some(&scope));
                        assert_eq!(
                            cx.global::<FocusEngine>().active_node(&scope).map(|n| n.as_str()),
                            Some("dl_existing_toggle")
                        );
                    });

                    // Down from right-aligned toggle lands on browse button; Left moves into install dir text.
                    cx.update(|cx| {
                        sfx_events.lock().unwrap().clear();
                        let scope = FocusScopeId::from("download_wizard");
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Down),
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                        assert_eq!(
                            cx.global::<FocusEngine>().active_node(&scope).map(|n| n.as_str()),
                            Some("dl_install_dir_browse")
                        );
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Left),
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                        assert_eq!(
                            cx.global::<FocusEngine>().active_node(&scope).map(|n| n.as_str()),
                            Some("dl_install_dir_text")
                        );
                        assert_eq!(
                            *sfx_events.lock().unwrap(),
                            vec![ComponentSfxEvent::Focus, ComponentSfxEvent::Focus]
                        );
                    });

                    // Back dismisses DownloadGameModal with a single Back SFX.
                    cx.update(|cx| {
                        sfx_events.lock().unwrap().clear();
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Back,
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                    });
                    cx.update(|cx| {
                        assert_eq!(nav.read(cx).popup, ActivePopup::None);
                        assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Back]);
                        cx.quit();
                    });
                })
                .detach();
            });
    }
}

