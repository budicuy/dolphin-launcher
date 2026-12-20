use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    App, Context, ElementId, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    PathPromptOptions, StatefulInteractiveElement, Styled, StyledImage, Window, div, img,
};
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::tokens::DesignTokens;
use dolphin_components::LocaleExt;
use dolphin_domain::{
    ArtworkImageOption, ArtworkProviderKind, ArtworkSearchKind, ArtworkSource,
};

use crate::popups::game_settings::SettingsFocusTarget;
use crate::popups::GameSettingsModal;

/// Tracks pending artwork modifications in the Appearance tab.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PendingArtworkChange {
    #[default]
    Unchanged,
    Reset,
    Set(ArtworkSource),
}

/// Pure patch fields produced by [`build_appearance_patch`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppearancePatchFields {
    pub display_name: Option<String>,
    pub custom_icon: Option<Option<ArtworkSource>>,
    pub custom_background: Option<Option<ArtworkSource>>,
}

/// Builds the Appearance-related fields for `InstallSettingPatch` without sending
/// unchanged `custom_icon` or `custom_background` values.
pub fn build_appearance_patch(
    initial_display_name: &str,
    current_display_name: &str,
    pending_icon: &PendingArtworkChange,
    pending_background: &PendingArtworkChange,
) -> AppearancePatchFields {
    let trimmed = current_display_name.trim();
    let display_name = if !trimmed.is_empty() && trimmed != initial_display_name.trim() {
        Some(trimmed.to_string())
    } else {
        None
    };

    let map_change = |change: &PendingArtworkChange| -> Option<Option<ArtworkSource>> {
        match change {
            PendingArtworkChange::Unchanged => None,
            PendingArtworkChange::Reset => Some(None),
            PendingArtworkChange::Set(src) => Some(Some(src.clone())),
        }
    };

    AppearancePatchFields {
        display_name,
        custom_icon: map_change(pending_icon),
        custom_background: map_change(pending_background),
    }
}

impl GameSettingsModal {
    pub(crate) fn is_sgdb_api_key_empty(&self, cx: &App) -> bool {
        self.session
            .read(cx)
            .global_settings
            .steamgriddb_api_key
            .trim()
            .is_empty()
    }

    pub(crate) fn close_appearance_search(&mut self, cx: &mut Context<Self>) {
        let prev_kind = self.appearance_search_kind.take();
        self.appearance_search_gen = self.appearance_search_gen.wrapping_add(1);
        self.appearance_search_loading = false;
        self.appearance_search_error = None;
        self.appearance_search_results.clear();
        if matches!(
            self.gamepad_focus,
            Some(
                SettingsFocusTarget::AppearanceSearchProviderSteam
                    | SettingsFocusTarget::AppearanceSearchProviderSgdb
                    | SettingsFocusTarget::AppearanceSearchQuery
                    | SettingsFocusTarget::AppearanceSearchSubmit
                    | SettingsFocusTarget::AppearanceSearchClose
                    | SettingsFocusTarget::AppearanceAddSgdbKey
                    | SettingsFocusTarget::AppearanceSearchResult(_)
            )
        ) {
            self.gamepad_focus = Some(match prev_kind {
                Some(ArtworkSearchKind::Background) => SettingsFocusTarget::AppearanceBgSearch,
                _ => SettingsFocusTarget::AppearanceIconSearch,
            });
            self.pending_scroll_to_focus = true;
        }
        cx.notify();
    }

    pub(crate) fn open_steamgriddb_settings_from_appearance(&mut self, cx: &mut Context<Self>) {
        self.edit_state.reset();
        let embedded = self.embedded_mode;
        self.navigation.update(cx, |nav, cx| {
            if !embedded {
                nav.close_popup();
            }
            nav.request_open_steamgriddb_settings();
            cx.notify();
        });
    }

    pub(crate) fn set_appearance_search_provider(
        &mut self,
        provider: ArtworkProviderKind,
        cx: &mut Context<Self>,
    ) {
        if self.appearance_search_provider == provider {
            return;
        }
        self.appearance_search_provider = provider;
        self.appearance_search_gen = self.appearance_search_gen.wrapping_add(1);
        self.appearance_search_loading = false;
        self.appearance_search_error = None;
        self.appearance_search_results.clear();

        if provider == ArtworkProviderKind::SteamGridDb && self.is_sgdb_api_key_empty(cx) {
            cx.notify();
            return;
        }

        if self.appearance_search_kind.is_some()
            && !self.appearance_search_input.read(cx).text().trim().is_empty()
        {
            self.run_appearance_artwork_search(cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn toggle_appearance_search(
        &mut self,
        kind: ArtworkSearchKind,
        cx: &mut Context<Self>,
    ) {
        if self.appearance_search_kind == Some(kind) {
            self.close_appearance_search(cx);
            return;
        }

        self.appearance_search_kind = Some(kind);
        self.appearance_search_error = None;
        self.appearance_search_results.clear();

        let current_query = self.appearance_search_input.read(cx).text();
        if current_query.trim().is_empty() {
            let name = self.appearance_display_name_input.read(cx).text();
            let fallback_name = name.trim().to_string();
            if !fallback_name.is_empty() {
                self.appearance_search_input.update(cx, |ti, cx| {
                    ti.set_text(fallback_name, cx);
                });
            }
        }

        if self.appearance_search_provider == ArtworkProviderKind::SteamGridDb
            && self.is_sgdb_api_key_empty(cx)
        {
            self.appearance_search_loading = false;
            if self.embedded_mode || self.gamepad_focus.is_some() {
                self.gamepad_focus = Some(SettingsFocusTarget::AppearanceAddSgdbKey);
                self.pending_scroll_to_focus = true;
            }
            cx.notify();
            return;
        }

        if self.embedded_mode || self.gamepad_focus.is_some() {
            self.gamepad_focus = Some(match self.appearance_search_provider {
                ArtworkProviderKind::SteamGridDb => {
                    SettingsFocusTarget::AppearanceSearchProviderSgdb
                }
                ArtworkProviderKind::SteamStore => {
                    SettingsFocusTarget::AppearanceSearchProviderSteam
                }
            });
            self.pending_scroll_to_focus = true;
        }

        self.run_appearance_artwork_search(cx);
    }

    pub(crate) fn run_appearance_artwork_search(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.appearance_search_kind else {
            return;
        };
        let provider = self.appearance_search_provider;
        if provider == ArtworkProviderKind::SteamGridDb && self.is_sgdb_api_key_empty(cx) {
            self.appearance_search_gen = self.appearance_search_gen.wrapping_add(1);
            self.appearance_search_loading = false;
            self.appearance_search_error = None;
            self.appearance_search_results.clear();
            cx.notify();
            return;
        }

        let query = self.appearance_search_input.read(cx).text().trim().to_string();
        if query.is_empty() {
            self.appearance_search_loading = false;
            self.appearance_search_error =
                Some(cx.tr("game_settings.appearance_enter_title_err").into());
            self.appearance_search_results.clear();
            cx.notify();
            return;
        }

        self.appearance_search_gen = self.appearance_search_gen.wrapping_add(1);
        let gen_id = self.appearance_search_gen;
        self.appearance_search_loading = true;
        self.appearance_search_error = None;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let task = cx.background_executor().spawn(async move {
            backend
                .search_artwork_images_with_provider(&query, kind, Some(provider))
                .await
        });

        cx.spawn(async move |weak, cx| {
            let res = task.await;
            let _ = weak.update(cx, |this, cx| {
                if this.appearance_search_gen != gen_id {
                    return;
                }
                this.appearance_search_loading = false;
                match res {
                    Ok(options) => {
                        this.appearance_search_error = None;
                        let preview_urls: Vec<String> = options
                            .iter()
                            .take(12)
                            .map(|o| o.thumbnail_url.clone())
                            .filter(|u| !u.is_empty() && !this.appearance_preview_cache.contains_key(u))
                            .collect();
                        let has_results = !options.is_empty();
                        this.appearance_search_results = options;
                        if has_results
                            && (this.embedded_mode || this.gamepad_focus.is_some())
                            && matches!(
                                this.gamepad_focus,
                                Some(
                                    SettingsFocusTarget::AppearanceIconSearch
                                        | SettingsFocusTarget::AppearanceBgSearch
                                        | SettingsFocusTarget::AppearanceSearchProviderSteam
                                        | SettingsFocusTarget::AppearanceSearchProviderSgdb
                                        | SettingsFocusTarget::AppearanceSearchSubmit
                                )
                            )
                        {
                            this.gamepad_focus =
                                Some(SettingsFocusTarget::AppearanceSearchResult(0));
                            this.pending_scroll_to_focus = true;
                        }
                        cx.notify();

                        for url in preview_urls {
                            let backend = Arc::clone(&this.backend);
                            let url_for_task = url.clone();
                            let task = cx.background_executor().spawn(async move {
                                backend.fetch_artwork_preview(&url_for_task).await
                            });
                            cx.spawn(async move |weak_inner, cx| {
                                if let Ok(local_path) = task.await {
                                    let _ = weak_inner.update(cx, |modal, cx| {
                                        modal.appearance_preview_cache.insert(url, local_path);
                                        cx.notify();
                                    });
                                }
                            })
                            .detach();
                        }
                    }
                    Err(err) => {
                        this.appearance_search_results.clear();
                        this.appearance_search_error = Some(err.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn select_appearance_search_option(
        &mut self,
        kind: ArtworkSearchKind,
        opt: ArtworkImageOption,
        cx: &mut Context<Self>,
    ) {
        let cached_thumb = self.appearance_preview_cache.get(&opt.thumbnail_url).cloned();
        match kind {
            ArtworkSearchKind::Icon => {
                self.appearance_pending_icon =
                    PendingArtworkChange::Set(ArtworkSource::RemoteUrl(opt.image_url.clone()));
                self.appearance_icon_preview = cached_thumb;
            }
            ArtworkSearchKind::Background => {
                self.appearance_pending_bg =
                    PendingArtworkChange::Set(ArtworkSource::RemoteUrl(opt.image_url.clone()));
                self.appearance_bg_preview = cached_thumb;
            }
        }

        // Fetch full image preview if not already cached
        let full_url = opt.image_url.clone();
        if let Some(local) = self.appearance_preview_cache.get(&full_url).cloned() {
            match kind {
                ArtworkSearchKind::Icon => self.appearance_icon_preview = Some(local),
                ArtworkSearchKind::Background => self.appearance_bg_preview = Some(local),
            }
        } else {
            let backend = Arc::clone(&self.backend);
            let url_for_task = full_url.clone();
            let task = cx
                .background_executor()
                .spawn(async move { backend.fetch_artwork_preview(&url_for_task).await });
            cx.spawn(async move |weak, cx| {
                if let Ok(local_path) = task.await {
                    let _ = weak.update(cx, |this, cx| {
                        this.appearance_preview_cache
                            .insert(full_url, local_path.clone());
                        match kind {
                            ArtworkSearchKind::Icon => {
                                this.appearance_icon_preview = Some(local_path);
                            }
                            ArtworkSearchKind::Background => {
                                this.appearance_bg_preview = Some(local_path);
                            }
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
        }

        self.close_appearance_search(cx);
        self.save_settings_silent(cx);
    }

    pub(crate) fn import_appearance_file(
        &mut self,
        kind: ArtworkSearchKind,
        cx: &mut Context<Self>,
    ) {
        let prompt = match kind {
            ArtworkSearchKind::Icon => cx.tr("game_settings.appearance_select_icon_file"),
            ArtworkSearchKind::Background => cx.tr("game_settings.appearance_select_bg_file"),
        };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });

        cx.spawn(async move |weak, cx| {
            if let Some(path) = rx
                .await
                .ok()
                .and_then(|res| res.ok())
                .flatten()
                .and_then(|paths| paths.into_iter().next())
            {
                let path_str = path.to_string_lossy().to_string();
                let is_supported_image = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "png" | "jpg" | "jpeg" | "webp" | "ico"
                        )
                    });
                let _ = weak.update(cx, |this, cx| {
                    if !is_supported_image {
                        this.appearance_search_error = Some(
                            cx.tr("game_settings.appearance_unsupported_file")
                                .to_string(),
                        );
                        cx.notify();
                        return;
                    }
                    this.appearance_search_error = None;
                    match kind {
                        ArtworkSearchKind::Icon => {
                            this.appearance_pending_icon = PendingArtworkChange::Set(
                                ArtworkSource::LocalFile(path_str.clone()),
                            );
                            this.appearance_icon_preview = Some(path_str);
                        }
                        ArtworkSearchKind::Background => {
                            this.appearance_pending_bg = PendingArtworkChange::Set(
                                ArtworkSource::LocalFile(path_str.clone()),
                            );
                            this.appearance_bg_preview = Some(path_str);
                        }
                    }
                    this.save_settings_silent(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn reset_appearance_artwork(
        &mut self,
        kind: ArtworkSearchKind,
        cx: &mut Context<Self>,
    ) {
        match kind {
            ArtworkSearchKind::Icon => {
                self.appearance_pending_icon = PendingArtworkChange::Reset;
                self.appearance_icon_preview = None;
            }
            ArtworkSearchKind::Background => {
                self.appearance_pending_bg = PendingArtworkChange::Reset;
                self.appearance_bg_preview = None;
            }
        }
        self.save_settings_silent(cx);
        cx.notify();
    }

    pub(crate) fn render_appearance_tab(
        &mut self,
        t: &DesignTokens,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let install_id = self.ctrl.install_id.clone();
        let (current_icon_path, current_bg_path) = {
            let lib = self.library.read(cx);
            let card = lib.installs.iter().find(|c| c.id == install_id);
            let detail = lib.details.get(&install_id);
            let icon = detail
                .and_then(|d| d.icon_url.clone())
                .or_else(|| card.and_then(|c| c.icon_path.clone()));
            let bg = detail
                .and_then(|d| d.background_image_path.clone())
                .or_else(|| card.and_then(|c| c.background_image_path.clone()));
            (icon, bg)
        };

        let effective_icon_preview: Option<String> = match &self.appearance_pending_icon {
            PendingArtworkChange::Unchanged => current_icon_path,
            PendingArtworkChange::Reset => None,
            PendingArtworkChange::Set(ArtworkSource::LocalFile(p)) => Some(p.clone()),
            PendingArtworkChange::Set(ArtworkSource::RemoteUrl(_)) => {
                self.appearance_icon_preview.clone()
            }
        };

        let effective_bg_preview: Option<String> = match &self.appearance_pending_bg {
            PendingArtworkChange::Unchanged => current_bg_path,
            PendingArtworkChange::Reset => None,
            PendingArtworkChange::Set(ArtworkSource::LocalFile(p)) => Some(p.clone()),
            PendingArtworkChange::Set(ArtworkSource::RemoteUrl(_)) => {
                self.appearance_bg_preview.clone()
            }
        };

        let icon_status_text = match &self.appearance_pending_icon {
            PendingArtworkChange::Unchanged => cx.tr("game_settings.appearance_current_icon"),
            PendingArtworkChange::Reset => cx.tr("game_settings.appearance_pending_reset"),
            PendingArtworkChange::Set(_) => cx.tr("game_settings.appearance_pending_icon"),
        };
        let bg_status_text = match &self.appearance_pending_bg {
            PendingArtworkChange::Unchanged => cx.tr("game_settings.appearance_current_bg"),
            PendingArtworkChange::Reset => cx.tr("game_settings.appearance_pending_reset"),
            PendingArtworkChange::Set(_) => cx.tr("game_settings.appearance_pending_bg"),
        };

        let icon_preview_box = div()
            .size(t.scale.pixels(64.0))
            .flex_shrink_0()
            .rounded(t.radius.md)
            .bg(t.colors.bg_surface_elevated)
            .border_1()
            .border_color(t.colors.border_subtle)
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .child(crate::render_game_icon(
                effective_icon_preview.as_deref(),
                t.scale.pixels(36.0),
                t.radius.md,
                t,
            ));

        let bg_preview_box = {
            let mut frame = div()
                .w(t.scale.pixels(160.0))
                .h(t.scale.pixels(100.0))
                .flex_shrink_0()
                .rounded(t.radius.md)
                .bg(t.colors.bg_surface_elevated)
                .border_1()
                .border_color(t.colors.border_subtle)
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center();

            if let Some(bg_path) = effective_bg_preview.as_deref() {
                let image = if std::path::Path::new(bg_path).is_absolute() {
                    img(PathBuf::from(bg_path))
                } else {
                    img(bg_path.to_string())
                };
                frame = frame.child(
                    image
                        .size_full()
                        .rounded(t.radius.md)
                        .object_fit(ObjectFit::Cover),
                );
            } else if self.is_active_local_game(cx) {
                frame = frame.child(
                    img("backgrounds/setup-wall.jpg")
                        .size_full()
                        .rounded(t.radius.md)
                        .object_fit(ObjectFit::Cover),
                );
            } else {
                frame = frame.child(
                    div()
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child(cx.tr("common.default")),
                );
            }
            frame
        };

        let icon_card = div()
            .p(t.scale.space_md())
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
            .rounded(t.radius.md)
            .flex()
            .items_center()
            .gap(t.scale.space_md())
            .child(icon_preview_box)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("game_settings.appearance_icon_title")),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(icon_status_text),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(self.gamepad_focus_ring(
                                SettingsFocusTarget::AppearanceIconSearch,
                                t,
                                cx,
                                Button::secondary(cx.tr("common.search"))
                                    .id("gs_appearance_icon_search_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(
                                        if self.appearance_search_kind
                                            == Some(ArtworkSearchKind::Icon)
                                        {
                                            ButtonTone::Primary
                                        } else {
                                            ButtonTone::Blue
                                        },
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_appearance_search(ArtworkSearchKind::Icon, cx);
                                    })),
                            ))
                            .child(self.gamepad_focus_ring(
                                SettingsFocusTarget::AppearanceIconImport,
                                t,
                                cx,
                                Button::secondary(cx.tr("common.import_file"))
                                    .id("gs_appearance_icon_import_btn")
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.import_appearance_file(ArtworkSearchKind::Icon, cx);
                                    })),
                            ))
                            .child(self.gamepad_focus_ring(
                                SettingsFocusTarget::AppearanceIconClear,
                                t,
                                cx,
                                Button::secondary(cx.tr("game_settings.appearance_reset_default"))
                                    .id("gs_appearance_icon_reset_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(ButtonTone::Ghost)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reset_appearance_artwork(ArtworkSearchKind::Icon, cx);
                                    })),
                            )),
                    ),
            );

        let bg_card = div()
            .p(t.scale.space_md())
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
            .rounded(t.radius.md)
            .flex()
            .items_center()
            .gap(t.scale.space_md())
            .child(bg_preview_box)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_size(t.typography.body())
                                    .text_color(t.colors.text_primary)
                                    .child(cx.tr("game_settings.appearance_bg_title")),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .child(bg_status_text),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .child(self.gamepad_focus_ring(
                                SettingsFocusTarget::AppearanceBgSearch,
                                t,
                                cx,
                                Button::secondary(cx.tr("common.search"))
                                    .id("gs_appearance_bg_search_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(
                                        if self.appearance_search_kind
                                            == Some(ArtworkSearchKind::Background)
                                        {
                                            ButtonTone::Primary
                                        } else {
                                            ButtonTone::Blue
                                        },
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_appearance_search(
                                            ArtworkSearchKind::Background,
                                            cx,
                                        );
                                    })),
                            ))
                            .child(self.gamepad_focus_ring(
                                SettingsFocusTarget::AppearanceBgImport,
                                t,
                                cx,
                                Button::secondary(cx.tr("common.import_file"))
                                    .id("gs_appearance_bg_import_btn")
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.import_appearance_file(
                                            ArtworkSearchKind::Background,
                                            cx,
                                        );
                                    })),
                            ))
                            .child(self.gamepad_focus_ring(
                                SettingsFocusTarget::AppearanceBgClear,
                                t,
                                cx,
                                Button::secondary(cx.tr("game_settings.appearance_reset_default"))
                                    .id("gs_appearance_bg_reset_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(ButtonTone::Ghost)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reset_appearance_artwork(
                                            ArtworkSearchKind::Background,
                                            cx,
                                        );
                                    })),
                            )),
                    ),
            );

        let artwork_cards = if self.embedded_mode {
            div()
                .w_full()
                .grid()
                .grid_cols(2)
                .gap(t.scale.space_md())
                .child(icon_card)
                .child(bg_card)
        } else {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(t.scale.space_md())
                .child(icon_card)
                .child(bg_card)
        };

        let mut container = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.scale.space_xxs())
                    .child(
                        div()
                            .text_size(t.typography.xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.text_secondary)
                            .child(cx.tr("game_settings.appearance_display_name")),
                    )
                    .child(self.gamepad_focus_ring(
                        SettingsFocusTarget::AppearanceDisplayName,
                        t,
                        cx,
                        self.appearance_display_name_input.clone(),
                    )),
            )
            .child(artwork_cards);

        if let Some(kind) = self.appearance_search_kind {
            let picker_title = match kind {
                ArtworkSearchKind::Icon => cx.tr("game_settings.appearance_search_icon"),
                ArtworkSearchKind::Background => cx.tr("game_settings.appearance_search_bg"),
            };
            let active_provider = self.appearance_search_provider;
            let sgdb_missing_key = active_provider == ArtworkProviderKind::SteamGridDb
                && self.is_sgdb_api_key_empty(cx);

            let mut picker = div()
                .p(t.scale.space_md())
                .bg(t.colors.bg_surface)
                .border_1()
                .border_color(t.colors.border_strong)
                .rounded(t.radius.md)
                .flex()
                .flex_col()
                .gap(t.scale.space_sm())
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_xs())
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_size(t.typography.sm())
                                .text_color(t.colors.text_primary)
                                .child(picker_title),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(t.scale.space_xs())
                                .child(self.gamepad_focus_ring(
                                    SettingsFocusTarget::AppearanceSearchProviderSteam,
                                    t,
                                    cx,
                                    Button::secondary(cx.tr("add_local.provider_steam"))
                                        .id("gs_appearance_provider_steam_btn")
                                        .size(ButtonSize::Sm)
                                        .tone(if active_provider == ArtworkProviderKind::SteamStore {
                                            ButtonTone::Primary
                                        } else {
                                            ButtonTone::Ghost
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.set_appearance_search_provider(
                                                ArtworkProviderKind::SteamStore,
                                                cx,
                                            );
                                        })),
                                ))
                                .child(self.gamepad_focus_ring(
                                    SettingsFocusTarget::AppearanceSearchProviderSgdb,
                                    t,
                                    cx,
                                    Button::secondary(cx.tr("add_local.provider_sgdb"))
                                        .id("gs_appearance_provider_sgdb_btn")
                                        .size(ButtonSize::Sm)
                                        .tone(if active_provider == ArtworkProviderKind::SteamGridDb {
                                            ButtonTone::Primary
                                        } else {
                                            ButtonTone::Ghost
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.set_appearance_search_provider(
                                                ArtworkProviderKind::SteamGridDb,
                                                cx,
                                            );
                                        })),
                                ))
                                .child(self.gamepad_focus_ring(
                                    SettingsFocusTarget::AppearanceSearchClose,
                                    t,
                                    cx,
                                    Button::secondary(cx.tr("common.close"))
                                        .id("gs_appearance_picker_close_btn")
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Ghost)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.close_appearance_search(cx);
                                        })),
                                )),
                        ),
                );

            if sgdb_missing_key {
                picker = picker.child(
                    div()
                        .flex()
                        .items_center()
                        .child(self.gamepad_focus_ring(
                            SettingsFocusTarget::AppearanceAddSgdbKey,
                            t,
                            cx,
                            Button::primary(cx.tr("add_local.add_sgdb_key"))
                                .id("gs_appearance_add_sgdb_key_btn")
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_steamgriddb_settings_from_appearance(cx);
                                })),
                        )),
                );
            } else {
                picker = picker.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_xs())
                        .child(div().flex_1().child(self.gamepad_focus_ring(
                            SettingsFocusTarget::AppearanceSearchQuery,
                            t,
                            cx,
                            self.appearance_search_input.clone(),
                        )))
                        .child(self.gamepad_focus_ring(
                            SettingsFocusTarget::AppearanceSearchSubmit,
                            t,
                            cx,
                            Button::primary(cx.tr("common.search"))
                                .id("gs_appearance_picker_submit_btn")
                                .size(ButtonSize::Sm)
                                .disabled(self.appearance_search_loading)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.run_appearance_artwork_search(cx);
                                })),
                        )),
                );

                if self.appearance_search_loading {
                    picker = picker.child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("game_settings.appearance_searching")),
                    );
                } else if let Some(err) = &self.appearance_search_error {
                    let mut err_box = div()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xs())
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.danger)
                                .child(err.clone()),
                        );
                    if active_provider == ArtworkProviderKind::SteamGridDb {
                        err_box = err_box.child(
                            div()
                                .flex()
                                .items_center()
                                .child(self.gamepad_focus_ring(
                                    SettingsFocusTarget::AppearanceAddSgdbKey,
                                    t,
                                    cx,
                                    Button::secondary(cx.tr("add_local.open_settings"))
                                        .id("gs_appearance_sgdb_error_settings_btn")
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Primary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.open_steamgriddb_settings_from_appearance(cx);
                                        })),
                                )),
                        );
                    }
                    picker = picker.child(err_box);
                } else if self.appearance_search_results.is_empty() {
                    picker = picker.child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("game_settings.appearance_no_results")),
                    );
                } else {
                    let mut results_grid = div().flex().flex_wrap().gap(t.scale.space_xs());
                    for (idx, opt) in self.appearance_search_results.iter().take(12).enumerate() {
                        let opt_clone = opt.clone();
                        let thumb_local =
                            self.appearance_preview_cache.get(&opt.thumbnail_url).cloned();
                        let badge = match opt.source {
                            ArtworkProviderKind::SteamStore => {
                                cx.tr("add_local.provider_steam_short")
                            }
                            ArtworkProviderKind::SteamGridDb => {
                                cx.tr("add_local.provider_sgdb_short")
                            }
                        };
                        let (thumb_w, thumb_h) = match kind {
                            ArtworkSearchKind::Icon => {
                                (t.scale.pixels(56.0), t.scale.pixels(56.0))
                            }
                            ArtworkSearchKind::Background => {
                                (t.scale.pixels(120.0), t.scale.pixels(68.0))
                            }
                        };

                        let thumb_el = if let Some(local_path) = thumb_local {
                            img(PathBuf::from(local_path))
                                .size_full()
                                .rounded(t.radius.sm)
                                .object_fit(ObjectFit::Cover)
                                .into_any_element()
                        } else {
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child("...")
                                .into_any_element()
                        };

                        let item_card = div()
                            .id(ElementId::NamedInteger(
                                "gs_appearance_result".into(),
                                idx as u64,
                            ))
                            .p(t.scale.space_xs())
                            .rounded(t.radius.sm)
                            .bg(t.colors.bg_surface_elevated)
                            .border_1()
                            .border_color(t.colors.border_subtle)
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.colors.accent_primary))
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_xxs())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_appearance_search_option(
                                    kind,
                                    opt_clone.clone(),
                                    cx,
                                );
                            }))
                            .child(
                                div()
                                    .w(thumb_w)
                                    .h(thumb_h)
                                    .rounded(t.radius.sm)
                                    .bg(t.colors.bg_input)
                                    .overflow_hidden()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(thumb_el),
                            )
                            .child(
                                div()
                                    .w(thumb_w)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(t.scale.space_xxs())
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_primary)
                                            .child(opt.label.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.accent_primary)
                                            .child(badge),
                                    ),
                            );

                        results_grid = results_grid.child(self.gamepad_focus_ring(
                            SettingsFocusTarget::AppearanceSearchResult(idx),
                            t,
                            cx,
                            item_card,
                        ));
                    }
                    picker = picker.child(results_grid);
                }
            }

            container = container.child(picker);
        }

        container
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_appearance_patch_omits_unchanged_fields() {
        let patch = build_appearance_patch(
            "Hades II",
            "  Hades II ",
            &PendingArtworkChange::Unchanged,
            &PendingArtworkChange::Unchanged,
        );
        assert_eq!(patch.display_name, None);
        assert_eq!(patch.custom_icon, None);
        assert_eq!(patch.custom_background, None);
    }

    #[test]
    fn build_appearance_patch_emits_reset_and_set_values() {
        let patch = build_appearance_patch(
            "Hades II",
            "Hades 2",
            &PendingArtworkChange::Reset,
            &PendingArtworkChange::Set(ArtworkSource::RemoteUrl(
                "https://cdn.example/hero.jpg".into(),
            )),
        );
        assert_eq!(patch.display_name.as_deref(), Some("Hades 2"));
        assert_eq!(patch.custom_icon, Some(None));
        assert_eq!(
            patch.custom_background,
            Some(Some(ArtworkSource::RemoteUrl(
                "https://cdn.example/hero.jpg".into()
            )))
        );
    }

    #[test]
    fn build_appearance_patch_ignores_blank_display_name() {
        let patch = build_appearance_patch(
            "Hades II",
            "   ",
            &PendingArtworkChange::Set(ArtworkSource::LocalFile("/tmp/icon.png".into())),
            &PendingArtworkChange::Unchanged,
        );
        assert_eq!(patch.display_name, None);
        assert_eq!(
            patch.custom_icon,
            Some(Some(ArtworkSource::LocalFile("/tmp/icon.png".into())))
        );
        assert_eq!(patch.custom_background, None);
    }
}
