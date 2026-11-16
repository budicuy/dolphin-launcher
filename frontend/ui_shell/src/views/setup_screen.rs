//! First-run setup screen shown before entering the main launcher when `setup_completed == false`.

use std::sync::Arc;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, PathPromptOptions, Render, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Window, div, img, svg,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_domain::{GlobalSettingsPatch, RunnerGroup};
use hyperx_ui_kit::{
    Button, ButtonSize, ButtonTone, DesignTokens, SelectDropdown, TextInput, ThemeExt,
};

use crate::state::profile::{PRESET_AVATAR_PATHS, ProfileAvatar, UserProfileStore};
use crate::state::runners::RunnersEntity;
use crate::state::session::SessionEntity;
use crate::views::render_avatar_circle;

/// Collects all catalog runner version strings for first-run setup selection.
fn collect_setup_proton_options(groups: &[RunnerGroup]) -> Vec<String> {
    groups
        .iter()
        .flat_map(|g| g.versions.iter().map(|v| v.version.clone()))
        .collect()
}

/// Picks the default Proton choice index: an already-installed runner if present,
/// otherwise the latest `Proton-CachyOS` entry, otherwise index `0`.
fn default_setup_proton_index(groups: &[RunnerGroup], options: &[String]) -> Option<usize> {
    if options.is_empty() {
        return None;
    }
    if let Some(installed) = groups
        .iter()
        .flat_map(|g| g.versions.iter())
        .find(|v| v.installed)
        && let Some(idx) = options.iter().position(|o| o == &installed.version)
    {
        return Some(idx);
    }
    if let Some(cachy) = groups
        .iter()
        .find(|g| g.name == "Proton-CachyOS")
        .and_then(|g| g.versions.first())
        && let Some(idx) = options.iter().position(|o| o == &cachy.version)
    {
        return Some(idx);
    }
    Some(0)
}

/// First-run onboarding view configuring user profile, mandatory Steam Linux Runtime 3/4,
/// and optional Proton version selection before entering the launcher.
pub struct SetupScreen {
    backend: Arc<dyn LauncherBackend>,
    runners: Entity<RunnersEntity>,
    session: Entity<SessionEntity>,
    profile_store: UserProfileStore,
    focus_handle: FocusHandle,
    name_input: Entity<TextInput>,
    proton_dropdown: Entity<SelectDropdown<String>>,
    install_proton_checked: bool,
    last_synced_options: Vec<String>,
    submitting: bool,
    validation_error: Option<String>,
}

impl SetupScreen {
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        runners: Entity<RunnersEntity>,
        session: Entity<SessionEntity>,
        profile_store: UserProfileStore,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_name = session.read(cx).user_profile.display_name.clone();
        let name_input = cx.new(|cx| {
            let mut input = TextInput::new(cx).placeholder("Masukkan nama tampilan...");
            if !initial_name.trim().is_empty() {
                input.set_text(initial_name, cx);
            }
            input
        });

        let groups = runners.read(cx).runner_groups.clone();
        let options = collect_setup_proton_options(&groups);
        let initial_idx = default_setup_proton_index(&groups, &options);
        let proton_dropdown = cx.new(|cx| {
            let mut dd = SelectDropdown::new(
                options.clone(),
                |v: &String| SharedString::from(v.clone()),
                cx,
            )
            .placeholder("Memuat katalog Proton...");
            dd.set_selected_index(initial_idx, cx);
            dd
        });

        cx.observe(&runners, |this, runners_ent, cx| {
            let groups = runners_ent.read(cx).runner_groups.clone();
            this.sync_proton_options(&groups, cx);
            cx.notify();
        })
        .detach();
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            runners,
            session,
            profile_store,
            focus_handle: cx.focus_handle(),
            name_input,
            proton_dropdown,
            install_proton_checked: true,
            last_synced_options: options,
            submitting: false,
            validation_error: None,
        }
    }

    fn sync_proton_options(&mut self, groups: &[RunnerGroup], cx: &mut Context<Self>) {
        let options = collect_setup_proton_options(groups);
        if options == self.last_synced_options {
            return;
        }
        self.last_synced_options = options.clone();
        let next_idx = default_setup_proton_index(groups, &options);
        self.proton_dropdown.update(cx, |dd, cx| {
            let current = dd.selected_item().cloned();
            dd.items = options.clone();
            let preserved = current.and_then(|c| options.iter().position(|o| o == &c));
            dd.set_selected_index(preserved.or(next_idx), cx);
        });
    }

    fn pick_custom_avatar(&self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Pilih Foto Profil".into()),
        });
        let session = self.session.clone();
        let store = self.profile_store.clone();
        cx.spawn(async move |_this, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await
                && let Some(path) = paths.into_iter().next()
            {
                let mut profile = session.read_with(cx, |sess, _| sess.user_profile.clone());
                if store.import_custom_avatar(&path, &mut profile).is_ok() {
                    let _ = store.save(&profile);
                    session.update(cx, |sess, cx| {
                        sess.user_profile = profile;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn select_preset_avatar(&self, preset_path: &str, cx: &mut Context<Self>) {
        let mut profile = self.session.read(cx).user_profile.clone();
        profile.avatar = ProfileAvatar::EmbeddedPreset(preset_path.to_string());
        if self.profile_store.save(&profile).is_ok() {
            self.session.update(cx, |sess, cx| {
                sess.user_profile = profile;
                cx.notify();
            });
        }
    }

    fn reset_avatar(&self, cx: &mut Context<Self>) {
        let mut profile = self.session.read(cx).user_profile.clone();
        profile.avatar = ProfileAvatar::DefaultInitial;
        if self.profile_store.save(&profile).is_ok() {
            self.session.update(cx, |sess, cx| {
                sess.user_profile = profile;
                cx.notify();
            });
        }
    }

    fn submit_setup(&mut self, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        let display_name = self.name_input.read(cx).text().trim().to_string();
        if display_name.is_empty() {
            self.validation_error = Some("Nama tampilan tidak boleh kosong.".to_string());
            cx.notify();
            return;
        }

        let groups = self.runners.read(cx).runner_groups.clone();
        let has_any_installed_proton = groups
            .iter()
            .any(|g| g.versions.iter().any(|v| v.installed));

        let selected_proton = if self.install_proton_checked {
            self.proton_dropdown.read(cx).selected_item().cloned()
        } else {
            None
        };

        if !has_any_installed_proton && selected_proton.is_none() {
            self.validation_error =
                Some("Centang dan pilih minimal satu Proton untuk dilanjutkan.".to_string());
            cx.notify();
            return;
        }

        self.validation_error = None;
        self.submitting = true;
        cx.notify();

        // 1. Persist user profile name
        let mut profile = self.session.read(cx).user_profile.clone();
        profile.display_name = display_name;
        let _ = self.profile_store.save(&profile);
        self.session.update(cx, |sess, cx| {
            sess.user_profile = profile;
            cx.notify();
        });

        // 2. Check whether selected Proton is already installed on disk
        let selected_needs_install = selected_proton.as_ref().is_some_and(|ver| {
            !groups
                .iter()
                .flat_map(|g| g.versions.iter())
                .any(|v| v.installed && &v.version == ver)
        });

        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        cx.spawn(async move |this, cx| {
            let patch = GlobalSettingsPatch {
                setup_completed: Some(true),
                ..Default::default()
            };
            if let Err(err) = backend.update_global_settings(patch).await {
                let _ = this.update(cx, |view, cx| {
                    view.submitting = false;
                    view.validation_error = Some(err.to_string());
                    cx.notify();
                });
                return;
            }

            if selected_needs_install && let Some(ver) = selected_proton {
                let backend_dl = Arc::clone(&backend);
                let session_dl = session.clone();
                cx.spawn(async move |cx| {
                    if let Err(err) = backend_dl.install_runner(&ver).await {
                        session_dl.update(cx, |sess, cx| {
                            sess.push_notification(
                                "Gagal mengunduh Proton",
                                true,
                                Some(err.to_string()),
                                "ui::setup",
                            );
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
        })
        .detach();
    }
}

impl Focusable for SetupScreen {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SetupScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let sess = self.session.read(cx);
        let profile = sess.user_profile.clone();
        let runtime_ready = sess.global_settings.runtime_ready;
        let groups = self.runners.read(cx).runner_groups.clone();
        let installed_proton = groups
            .iter()
            .flat_map(|g| g.versions.iter())
            .find(|v| v.installed)
            .map(|v| v.version.clone());

        let runtime_badge_text = if runtime_ready {
            "Sudah terpasang"
        } else {
            "Akan diunduh"
        };
        let runtime_badge_color = if runtime_ready {
            t.colors.accent_primary
        } else {
            t.colors.warning
        };

        let proton_status_text = if let Some(ref inst) = installed_proton {
            format!("Terpasang: {inst}")
        } else {
            "Belum terpasang — akan diunduh".to_string()
        };

        let mut preset_row = div().flex().items_center().gap(t.scale.space_xs());
        for (idx, preset) in PRESET_AVATAR_PATHS.iter().enumerate() {
            let preset_owned = (*preset).to_string();
            let is_selected = matches!(
                &profile.avatar,
                crate::state::profile::ProfileAvatar::EmbeddedPreset(p) if p == preset
            );
            preset_row = preset_row.child(
                div()
                    .id(("setup_avatar_preset", idx))
                    .size(t.scale.control_height_sm())
                    .rounded(t.radius.full)
                    .overflow_hidden()
                    .border_2()
                    .border_color(if is_selected {
                        t.colors.accent_primary
                    } else {
                        t.colors.border_subtle
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_preset_avatar(&preset_owned, cx);
                    }))
                    .child(img(*preset).size_full().object_fit(gpui::ObjectFit::Cover)),
            );
        }

        let card = div()
            .w(t.scale.island_menu_width())
            .max_w_full()
            .p(t.scale.space_xl())
            .rounded(t.radius.xl)
            .bg(t.colors.bg_surface_elevated)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .flex_col()
            .gap(t.scale.space_lg())
            // Header
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.lg())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.colors.text_primary)
                            .child("Selamat Datang di HyperX Launcher"),
                    )
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .text_color(t.colors.text_secondary)
                            .child("Lengkapi profil dan pilih komponen runtime Linux sebelum memulai."),
                    ),
            )
            // Profile section
            .child(
                div()
                    .p(t.scale.space_md())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_primary)
                            .child("Profil Pengguna"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_md())
                            .child(render_avatar_circle(
                                &profile,
                                t.scale.control_height_lg(),
                                t.colors.border_subtle,
                                &t,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(t.scale.space_xs())
                                    .child(self.name_input.clone())
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .flex_wrap()
                                            .gap(t.scale.space_xs())
                                            .child(preset_row)
                                            .child(
                                                Button::secondary("Pilih Foto")
                                                    .size(ButtonSize::Sm)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.pick_custom_avatar(cx);
                                                    })),
                                            )
                                            .child(
                                                Button::secondary("Reset")
                                                    .size(ButtonSize::Sm)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.reset_avatar(cx);
                                                    })),
                                            ),
                                    ),
                            ),
                    ),
            )
            // Mandatory Steam Linux Runtime 3 & 4 (Locked)
            .child(
                div()
                    .p(t.scale.space_md())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .size(t.scale.control_height_sm())
                                    .rounded(t.radius.sm)
                                    .bg(t.colors.accent_soft)
                                    .border_1()
                                    .border_color(t.colors.accent_primary)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        svg()
                                            .path("icons/check.svg")
                                            .size(t.scale.icon_sm())
                                            .text_color(t.colors.accent_primary),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(t.typography.sm())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.colors.text_primary)
                                            .child("Steam Linux Runtime 3 & 4 + UMU Runtime"),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(runtime_badge_color)
                                            .child(format!("Wajib • Terkunci ({runtime_badge_text})")),
                                    ),
                            ),
                    ),
            )
            // Proton Selection (User-selectable)
            .child(
                div()
                    .p(t.scale.space_md())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .id("setup_proton_checkbox")
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_sm())
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.install_proton_checked = !this.install_proton_checked;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .size(t.scale.control_height_sm())
                                            .rounded(t.radius.sm)
                                            .bg(if self.install_proton_checked {
                                                t.colors.accent_soft
                                            } else {
                                                t.colors.bg_input
                                            })
                                            .border_1()
                                            .border_color(if self.install_proton_checked {
                                                t.colors.accent_primary
                                            } else {
                                                t.colors.border_subtle
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .children(self.install_proton_checked.then(|| {
                                                svg()
                                                    .path("icons/check.svg")
                                                    .size(t.scale.icon_sm())
                                                    .text_color(t.colors.accent_primary)
                                            })),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.sm())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.colors.text_primary)
                                            .child("Proton Compatibility Runner"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(if installed_proton.is_some() {
                                        t.colors.accent_primary
                                    } else {
                                        t.colors.text_muted
                                    })
                                    .child(proton_status_text),
                            ),
                    )
                    .children(
                        self.install_proton_checked
                            .then(|| self.proton_dropdown.clone()),
                    ),
            )
            .children(self.validation_error.as_ref().map(|err| {
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(err.clone())
            }))
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .child(
                        Button::primary(if self.submitting {
                            "Menyiapkan..."
                        } else {
                            "Lanjutkan"
                        })
                        .tone(ButtonTone::Primary)
                        .size(ButtonSize::Md)
                        .disabled(self.submitting)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.submit_setup(cx);
                        })),
                    ),
            );

        div()
            .id("setup_screen_root")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(t.scale.space_xl())
            .bg(t.colors.transparent)
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyperx_domain::RunnerVersion;

    #[test]
    fn setup_proton_default_prefers_installed_then_cachyos() {
        let groups_none_installed = vec![
            RunnerGroup {
                name: "UMU-Proton".into(),
                description: "".into(),
                versions: vec![RunnerVersion {
                    version: "UMU-Proton-10.0-4".into(),
                    installed: false,
                    downloading: false,
                    progress: 0.0,
                }],
            },
            RunnerGroup {
                name: "Proton-CachyOS".into(),
                description: "".into(),
                versions: vec![RunnerVersion {
                    version: "proton-cachyos-10.0-slr".into(),
                    installed: false,
                    downloading: false,
                    progress: 0.0,
                }],
            },
        ];
        let opts = collect_setup_proton_options(&groups_none_installed);
        assert_eq!(default_setup_proton_index(&groups_none_installed, &opts), Some(1));

        let mut groups_with_installed = groups_none_installed;
        groups_with_installed[0].versions[0].installed = true;
        assert_eq!(default_setup_proton_index(&groups_with_installed, &opts), Some(0));
    }
}
