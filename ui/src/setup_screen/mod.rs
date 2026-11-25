//! First-run setup screen shown before entering the main launcher when `setup_completed == false`.

use std::sync::Arc;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, PathPromptOptions, Render, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Window, div, img, prelude::FluentBuilder, svg,
};
use hyperx_backend_api::LauncherBackend;
use hyperx_components::{
    Button, ButtonSize, ButtonTone, DesignTokens, PathInput, SurfaceCard, SurfacePadding,
    TextInput, ThemeExt, ToggleSwitch, TooltipWrapper,
};
use hyperx_setup_wizard::{SetupSubmitInput, validate_and_build_setup_patch};

use crate::dynamic_island::render_avatar_circle;
use crate::entities::{PRESET_AVATAR_PATHS, ProfileAvatar, SessionEntity, UserProfileStore};

fn make_setup_info_badge(
    tooltip_text: impl Into<SharedString>,
    cx: &mut Context<SetupScreen>,
) -> Entity<TooltipWrapper> {
    cx.new(|_| {
        TooltipWrapper::new(
            |_, cx| {
                let t = cx.tokens();
                div()
                    .size(t.scale.icon_md())
                    .rounded(t.radius.full)
                    .bg(t.colors.bg_surface_elevated)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_muted)
                    .cursor_pointer()
                    .child("i")
            },
            tooltip_text,
        )
    })
}

/// First-run onboarding view configuring user profile, native `HyperX-Proton` status,
/// install/prefix paths, and shared-prefix mode.
pub struct SetupScreen {
    backend: Arc<dyn LauncherBackend>,
    session: Entity<SessionEntity>,
    profile_store: UserProfileStore,
    focus_handle: FocusHandle,
    name_input: Entity<TextInput>,
    default_install_dir_input: Entity<PathInput>,
    default_prefix_dir_input: Entity<PathInput>,
    use_shared_prefix_toggle: Entity<ToggleSwitch>,
    info_profile: Entity<TooltipWrapper>,
    info_proton: Entity<TooltipWrapper>,
    info_install_dir: Entity<TooltipWrapper>,
    info_prefix_dir: Entity<TooltipWrapper>,
    info_shared_prefix: Entity<TooltipWrapper>,
    submitting: bool,
    validation_error: Option<String>,
}

impl SetupScreen {
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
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

        let initial_global = session.read(cx).global_settings.clone();
        let default_install_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_path(&initial_global.default_install_dir, cx);
            input
        });
        let default_prefix_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_path(&initial_global.default_prefix_dir, cx);
            input
        });
        // Default: shared prefix aktif agar hemat ruang disk, user bebas mematikannya.
        let use_shared_prefix_toggle = cx.new(|_| ToggleSwitch::new(true));

        let info_profile = make_setup_info_badge(
            "Atur nama tampilan dan foto profil yang muncul di Dynamic Island.",
            cx,
        );
        let info_proton = make_setup_info_badge(
            "Runner HyperX-Proton native Arch Linux untuk menjalankan game Windows secara langsung.",
            cx,
        );
        let info_install_dir = make_setup_info_badge(
            "Folder default tempat game baru diunduh dan dipasang. Biarkan bawaan atau ubah sesuai drive Anda.",
            cx,
        );
        let info_prefix_dir = make_setup_info_badge(
            "Folder default penyimpanan prefix Wine/Proton (registry, AppData, dan dependensi Windows).",
            cx,
        );
        let info_shared_prefix = make_setup_info_badge(
            "Aktif secara default: semua game berbagi satu prefix bersama agar hemat disk. Matikan untuk prefix terpisah per game.",
            cx,
        );

        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            session,
            profile_store,
            focus_handle: cx.focus_handle(),
            name_input,
            default_install_dir_input,
            default_prefix_dir_input,
            use_shared_prefix_toggle,
            info_profile,
            info_proton,
            info_install_dir,
            info_prefix_dir,
            info_shared_prefix,
            submitting: false,
            validation_error: None,
        }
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
        let input = SetupSubmitInput {
            display_name: self.name_input.read(cx).text().to_string(),
            default_install_dir: self.default_install_dir_input.read(cx).path(cx).to_string(),
            default_prefix_dir: self.default_prefix_dir_input.read(cx).path(cx).to_string(),
            use_shared_prefix: self.use_shared_prefix_toggle.read(cx).checked,
        };

        let validated = match validate_and_build_setup_patch(&input) {
            Ok(res) => res,
            Err(err) => {
                self.validation_error = Some(err);
                cx.notify();
                return;
            }
        };

        self.validation_error = None;
        self.submitting = true;
        cx.notify();

        let mut profile = self.session.read(cx).user_profile.clone();
        let _ = validated.persist_profile_name(&self.profile_store, &mut profile);
        self.session.update(cx, |sess, cx| {
            sess.user_profile = profile;
            cx.notify();
        });

        let backend = Arc::clone(&self.backend);
        let patch = validated.global_settings_patch;
        cx.spawn(async move |this, cx| {
            if let Err(err) = backend.update_global_settings(patch).await {
                let _ = this.update(cx, |view, cx| {
                    view.submitting = false;
                    view.validation_error = Some(err.to_string());
                    cx.notify();
                });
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
        let native_proton = sess.native_proton.clone();

        let proton_badge_text = if native_proton.installed {
            let ver = native_proton.version.as_deref().unwrap_or("Native");
            format!("Terpasang ({ver})")
        } else {
            "HyperX-Proton belum terpasang".to_string()
        };
        let proton_badge_color = if native_proton.installed {
            t.colors.accent_primary
        } else {
            t.colors.warning
        };

        let mut preset_row = div().flex().items_center().gap(t.scale.space_xs());
        for (idx, preset) in PRESET_AVATAR_PATHS.iter().enumerate() {
            let preset_owned = (*preset).to_string();
            let is_selected = matches!(
                &profile.avatar,
                ProfileAvatar::EmbeddedPreset(p) if p == preset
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
            .id("setup_screen_card")
            .w(t.scale.island_menu_width())
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .p(t.scale.space_xl())
            .rounded(t.radius.xl)
            .bg(t.colors.bg_surface_elevated)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .flex_col()
            .gap(t.scale.space_lg())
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
                            .child("Lengkapi profil, direktori penyimpanan, dan runtime Linux sebelum memulai."),
                    ),
            )
            .child(
                SurfaceCard::new().padding(SurfacePadding::Md).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xs())
                                .child(
                                    div()
                                        .text_size(t.typography.sm())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.colors.text_primary)
                                        .child("Profil Pengguna"),
                                )
                                .child(self.info_profile.clone()),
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
                ),
            )
            .child(
                SurfaceCard::new().padding(SurfacePadding::Md).child(
                    div()
                        .id("setup_native_proton_card")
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
                                                .flex()
                                                .items_center()
                                                .gap(t.scale.space_xs())
                                                .child(
                                                    div()
                                                        .text_size(t.typography.sm())
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(t.colors.text_primary)
                                                        .child("HyperX-Proton (Native)"),
                                                )
                                                .child(self.info_proton.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.typography.xs())
                                                .text_color(proton_badge_color)
                                                .child(proton_badge_text),
                                        )
                                        .when(
                                            native_proton.health
                                                == hyperx_domain::ProtonHealth::NotInstalled,
                                            |col| {
                                                col.child(
                                                    div()
                                                        .id("setup_native_proton_auto_download_hint")
                                                        .text_size(t.typography.xs())
                                                        .text_color(t.colors.text_muted)
                                                        .child("HyperX-Proton akan diunduh otomatis di sebelah folder prefix pilihan Anda segera setelah setup selesai."),
                                                )
                                            },
                                        ),
                                ),
                        ),
                ),
            )
            .child(
                SurfaceCard::new().padding(SurfacePadding::Md).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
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
                                                .text_size(t.typography.sm())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.colors.text_primary)
                                                .child("Direktori Instalasi Game (Opsional)"),
                                        )
                                        .child(self.info_install_dir.clone()),
                                )
                                .child(self.default_install_dir_input.clone()),
                        )
                        .child(
                            div()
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
                                                .text_size(t.typography.sm())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.colors.text_primary)
                                                .child("Lokasi Wine / Proton Prefix (Opsional)"),
                                        )
                                        .child(self.info_prefix_dir.clone()),
                                )
                                .child(self.default_prefix_dir_input.clone()),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(t.scale.space_sm())
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(t.scale.space_xs())
                                        .child(
                                            div()
                                                .text_size(t.typography.sm())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.colors.text_primary)
                                                .child("Shared Wine Prefix"),
                                        )
                                        .child(self.info_shared_prefix.clone()),
                                )
                                .child(self.use_shared_prefix_toggle.clone()),
                        ),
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
