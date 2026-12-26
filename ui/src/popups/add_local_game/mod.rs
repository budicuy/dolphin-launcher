//! Modal dialog for adding a local `.exe` game with autocomplete metadata and artwork selection.

pub mod state;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, AppContext, Context, ElementId, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ObjectFit, ParentElement, PathPromptOptions, Render, ScrollHandle, Styled,
    StyledImage, Window, div, img,
};
use dolphin_backend_api::LauncherBackend;
use dolphin_components::action_card::ActionCard;
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::card::SurfaceRadius;
use dolphin_components::focus::{
    FocusScope, ScopeLayer, is_node_editing,
};
use dolphin_components::modal::{ModalBackdrop, PopupFrame};
use dolphin_components::text_input::{PathInput, TextInput};
use dolphin_components::tokens::DesignTokens;
use dolphin_components::{
    ActiveLocale, ComponentSfxEvent, FocusScrollArea, LocaleExt, ThemeExt,
};
use dolphin_domain::{
    ArtworkCandidate, ArtworkImageOption, ArtworkProviderKind, ArtworkSearchKind, ArtworkSource,
};

use crate::entities::{NavigationEntity, SessionEntity};
use state::AddLocalGameFormState;

const AUTOCOMPLETE_DEBOUNCE: Duration = Duration::from_millis(400);
const ALLOWED_IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "ico"];
/// Focus scope identifier for [`AddLocalGameModal`].
pub const ADD_LOCAL_GAME_SCOPE_ID: &str = "add_local_game";

/// Modal popup for importing an external `.exe` game as a Local Game.
pub struct AddLocalGameModal {
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    session: Entity<SessionEntity>,
    exe_path_input: Entity<PathInput>,
    prefix_dir_input: Entity<PathInput>,
    title_input: Entity<TextInput>,
    image_search_input: Entity<TextInput>,
    form_state: AddLocalGameFormState,
    recommendations: Vec<ArtworkCandidate>,
    recommendation_thumbnails: HashMap<String, String>,
    is_searching_recommendations: bool,
    show_recommendations: bool,
    search_generation: u64,
    active_image_search: Option<ArtworkSearchKind>,
    image_search_provider: ArtworkProviderKind,
    image_search_results: Vec<ArtworkImageOption>,
    image_search_thumbnails: HashMap<String, String>,
    image_search_error: Option<String>,
    is_searching_images: bool,
    image_search_generation: u64,
    is_submitting: bool,
    submit_error: Option<String>,
    suppress_title_observer: bool,
    suppress_exe_observer: bool,
    body_scroll: ScrollHandle,
    recommendations_scroll: ScrollHandle,
    artwork_grid_scroll: ScrollHandle,
    focus_handle: FocusHandle,
}

impl AddLocalGameModal {
    /// Creates a new `AddLocalGameModal`.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let exe_path_input = cx.new(|cx| {
            let mut input = PathInput::new(false, cx);
            input.set_focus_ids("add_local_exe_text", "add_local_exe_browse", cx);
            input
        });
        let prefix_dir_input = cx.new(|cx| {
            let mut input = PathInput::new(true, cx);
            input.set_focus_ids("add_local_prefix_text", "add_local_prefix_browse", cx);
            input
        });
        let title_input = cx.new(|cx| {
            TextInput::new(cx)
                .focus_id("add_local_title_input")
                .placeholder(cx.tr("add_local.game_title_placeholder"))
        });
        let image_search_input = cx.new(|cx| {
            TextInput::new(cx)
                .focus_id("add_local_img_search_input")
                .placeholder(cx.tr("add_local.search_artwork_placeholder"))
        });
        let focus_handle = cx.focus_handle();

        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<ActiveLocale>(|this, cx| {
            let title_ph = cx.tr("add_local.game_title_placeholder");
            let search_ph = cx.tr("add_local.search_artwork_placeholder");
            this.title_input
                .update(cx, |ti, cx| ti.set_placeholder(title_ph, cx));
            this.image_search_input
                .update(cx, |ti, cx| ti.set_placeholder(search_ph, cx));
            cx.notify();
        })
        .detach();
        cx.observe(&session, |_, _, cx| cx.notify()).detach();

        cx.observe(&exe_path_input, |this, input, cx| {
            if this.suppress_exe_observer {
                return;
            }
            let raw = input.read(cx).path(cx).to_string();
            if raw == this.form_state.exe_path {
                return;
            }
            this.submit_error = None;
            if let Some(derived_title) = this.form_state.set_exe_path(&raw) {
                this.suppress_title_observer = true;
                this.title_input.update(cx, |ti, cx| {
                    ti.set_text(derived_title.clone(), cx);
                });
                this.suppress_title_observer = false;
                this.schedule_recommendation_search(derived_title, cx);
            }
            cx.notify();
        })
        .detach();

        cx.observe(&prefix_dir_input, |this, input, cx| {
            let raw = input.read(cx).path(cx).to_string();
            if raw == this.form_state.prefix_dir {
                return;
            }
            this.submit_error = None;
            this.form_state.set_prefix_dir(&raw);
            cx.notify();
        })
        .detach();

        cx.observe(&title_input, |this, input, cx| {
            if this.suppress_title_observer {
                return;
            }
            let raw = input.read(cx).text().to_string();
            if raw == this.form_state.title {
                return;
            }
            this.form_state.set_title(&raw, true);
            this.schedule_recommendation_search(raw, cx);
            cx.notify();
        })
        .detach();

        Self {
            backend,
            navigation,
            session,
            exe_path_input,
            prefix_dir_input,
            title_input,
            image_search_input,
            form_state: AddLocalGameFormState::default(),
            recommendations: Vec::new(),
            recommendation_thumbnails: HashMap::new(),
            is_searching_recommendations: false,
            show_recommendations: false,
            search_generation: 0,
            active_image_search: None,
            image_search_provider: ArtworkProviderKind::SteamStore,
            image_search_results: Vec::new(),
            image_search_thumbnails: HashMap::new(),
            image_search_error: None,
            is_searching_images: false,
            image_search_generation: 0,
            is_submitting: false,
            submit_error: None,
            suppress_title_observer: false,
            suppress_exe_observer: false,
            body_scroll: ScrollHandle::new(),
            recommendations_scroll: ScrollHandle::new(),
            artwork_grid_scroll: ScrollHandle::new(),
            focus_handle,
        }
    }

    /// Resets all form inputs and transient search results.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.form_state = AddLocalGameFormState::default();
        self.recommendations.clear();
        self.recommendation_thumbnails.clear();
        self.is_searching_recommendations = false;
        self.show_recommendations = false;
        self.search_generation = self.search_generation.wrapping_add(1);
        self.active_image_search = None;
        self.image_search_provider = ArtworkProviderKind::SteamStore;
        self.image_search_results.clear();
        self.image_search_thumbnails.clear();
        self.image_search_error = None;
        self.is_searching_images = false;
        self.image_search_generation = self.image_search_generation.wrapping_add(1);
        self.is_submitting = false;
        self.submit_error = None;

        self.suppress_exe_observer = true;
        self.exe_path_input.update(cx, |pi, cx| pi.set_path("", cx));
        self.suppress_exe_observer = false;

        self.prefix_dir_input
            .update(cx, |pi, cx| pi.set_path("", cx));

        self.suppress_title_observer = true;
        self.title_input.update(cx, |ti, cx| ti.set_text("", cx));
        self.suppress_title_observer = false;

        self.image_search_input
            .update(cx, |ti, cx| ti.set_text("", cx));
        cx.notify();
    }

    /// Focuses the modal's title input or root handle when opened.
    pub fn focus_initial(&self, window: &mut Window, cx: &mut App) {
        self.title_input.read(cx).focus_handle(cx).focus(window, cx);
    }

    /// Returns `true` when any text field inside the modal is capturing text input.
    pub fn is_editing_text(&self, window: &Window, cx: &App) -> bool {
        is_node_editing(cx, &"add_local_title_input".into())
            || is_node_editing(cx, &"add_local_img_search_input".into())
            || is_node_editing(cx, &"add_local_exe_text".into())
            || is_node_editing(cx, &"add_local_prefix_text".into())
            || self.title_input.read(cx).focus_handle(cx).is_focused(window)
            || self
                .image_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }

    fn close_modal_silent(&self, cx: &mut Context<Self>) {
        NavigationEntity::update_and_notify(&self.navigation, cx, |nav| {
            nav.close_popup();
        });
    }

    fn schedule_recommendation_search(&mut self, query: String, cx: &mut Context<Self>) {
        self.search_generation = self.search_generation.wrapping_add(1);
        let generation = self.search_generation;
        let trimmed = query.trim().to_string();

        if trimmed.chars().count() < 2 {
            self.recommendations.clear();
            self.is_searching_recommendations = false;
            self.show_recommendations = false;
            return;
        }

        self.is_searching_recommendations = true;
        self.show_recommendations = true;

        let backend = Arc::clone(&self.backend);
        cx.spawn(async move |weak_self, cx| {
            cx.background_executor().timer(AUTOCOMPLETE_DEBOUNCE).await;

            let still_current = weak_self
                .update(cx, |this, _| this.search_generation == generation)
                .unwrap_or(false);
            if !still_current {
                return;
            }

            let candidates = backend.search_game_artwork(&trimmed).await.unwrap_or_default();

            let urls: Vec<String> = candidates
                .iter()
                .filter_map(|c| {
                    c.thumbnail_url
                        .clone()
                        .or_else(|| c.icon_url.clone())
                        .or_else(|| c.background_url.clone())
                })
                .collect();

            let updated = weak_self
                .update(cx, |this, cx| {
                    if this.search_generation != generation {
                        return false;
                    }
                    this.is_searching_recommendations = false;
                    this.recommendations = candidates;
                    this.show_recommendations = !this.recommendations.is_empty();
                    cx.notify();
                    true
                })
                .unwrap_or(false);

            if !updated {
                return;
            }

            for url in urls {
                let b = Arc::clone(&backend);
                if let Ok(local_path) = b.fetch_artwork_preview(&url).await {
                    let _ = weak_self.update(cx, |this, cx| {
                        if this.search_generation == generation {
                            this.recommendation_thumbnails.insert(url, local_path);
                            cx.notify();
                        }
                    });
                }
            }
        })
        .detach();
    }

    fn apply_candidate(&mut self, candidate: ArtworkCandidate, cx: &mut Context<Self>) {
        self.form_state.apply_candidate(&candidate);
        self.suppress_title_observer = true;
        self.title_input.update(cx, |ti, cx| {
            ti.set_text(self.form_state.title.clone(), cx);
        });
        self.suppress_title_observer = false;
        self.show_recommendations = false;
        self.is_searching_recommendations = false;

        if let Some(ArtworkSource::RemoteUrl(url)) = self.form_state.icon_source.clone() {
            self.fetch_slot_preview(ArtworkSearchKind::Icon, url, cx);
        }
        if let Some(ArtworkSource::RemoteUrl(url)) = self.form_state.background_source.clone() {
            self.fetch_slot_preview(ArtworkSearchKind::Background, url, cx);
        }
        cx.notify();
    }

    fn fetch_slot_preview(
        &self,
        kind: ArtworkSearchKind,
        url: String,
        cx: &mut Context<Self>,
    ) {
        let backend = Arc::clone(&self.backend);
        cx.spawn(async move |weak_self, cx| {
            if let Ok(local_path) = backend.fetch_artwork_preview(&url).await {
                let _ = weak_self.update(cx, |this, cx| {
                    match kind {
                        ArtworkSearchKind::Icon => {
                            if this.form_state.icon_source.as_ref()
                                == Some(&ArtworkSource::RemoteUrl(url.clone()))
                            {
                                this.form_state.icon_preview_path = Some(local_path);
                            }
                        }
                        ArtworkSearchKind::Background => {
                            if this.form_state.background_source.as_ref()
                                == Some(&ArtworkSource::RemoteUrl(url.clone()))
                            {
                                this.form_state.background_preview_path = Some(local_path);
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn is_steamgriddb_key_empty(&self, cx: &App) -> bool {
        self.session
            .read(cx)
            .global_settings
            .steamgriddb_api_key
            .trim()
            .is_empty()
    }

    fn open_steamgriddb_settings(&self, cx: &mut Context<Self>) {
        NavigationEntity::update_and_notify(&self.navigation, cx, |nav| {
            nav.close_popup();
            nav.request_open_steamgriddb_settings();
        });
    }

    fn select_image_search_provider(
        &mut self,
        provider: ArtworkProviderKind,
        cx: &mut Context<Self>,
    ) {
        if self.image_search_provider == provider {
            return;
        }
        self.image_search_provider = provider;
        self.image_search_results.clear();
        self.image_search_thumbnails.clear();
        self.image_search_error = None;
        self.is_searching_images = false;
        self.image_search_generation = self.image_search_generation.wrapping_add(1);

        if provider == ArtworkProviderKind::SteamGridDb && self.is_steamgriddb_key_empty(cx) {
            cx.notify();
            return;
        }

        if let Some(kind) = self.active_image_search {
            let query = self.image_search_input.read(cx).text().trim().to_string();
            if !query.is_empty() {
                self.run_image_search(query, kind, cx);
                return;
            }
        }
        cx.notify();
    }

    fn open_image_search(&mut self, kind: ArtworkSearchKind, cx: &mut Context<Self>) {
        self.active_image_search = Some(kind);
        let initial_query = self.form_state.title.trim().to_string();
        self.image_search_input.update(cx, |ti, cx| {
            ti.set_text(initial_query.clone(), cx);
        });
        self.image_search_results.clear();
        self.image_search_thumbnails.clear();
        self.image_search_error = None;
        self.is_searching_images = false;
        self.image_search_generation = self.image_search_generation.wrapping_add(1);
        let skip_sgdb = self.image_search_provider == ArtworkProviderKind::SteamGridDb
            && self.is_steamgriddb_key_empty(cx);
        if !initial_query.is_empty() && !skip_sgdb {
            self.run_image_search(initial_query, kind, cx);
        }
        cx.notify();
    }

    fn run_image_search(
        &mut self,
        query: String,
        kind: ArtworkSearchKind,
        cx: &mut Context<Self>,
    ) {
        let trimmed = query.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        let provider = self.image_search_provider;
        if provider == ArtworkProviderKind::SteamGridDb && self.is_steamgriddb_key_empty(cx) {
            self.image_search_generation = self.image_search_generation.wrapping_add(1);
            self.is_searching_images = false;
            self.image_search_results.clear();
            self.image_search_thumbnails.clear();
            self.image_search_error = None;
            cx.notify();
            return;
        }

        self.image_search_generation = self.image_search_generation.wrapping_add(1);
        let generation = self.image_search_generation;
        self.is_searching_images = true;
        self.image_search_error = None;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let backend_for_search = Arc::clone(&backend);
        let search_task = cx.background_executor().spawn(async move {
            backend_for_search
                .search_artwork_images_with_provider(&trimmed, kind, Some(provider))
                .await
        });

        cx.spawn(async move |weak_self, cx| {
            let thumbs = match search_task.await {
                Ok(results) => {
                    let thumbs: Vec<String> =
                        results.iter().map(|r| r.thumbnail_url.clone()).collect();
                    let active = weak_self
                        .update(cx, |this, cx| {
                            if this.image_search_generation != generation {
                                return false;
                            }
                            this.is_searching_images = false;
                            this.image_search_error = None;
                            this.image_search_results = results;
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if active { Some(thumbs) } else { None }
                }
                Err(err) => {
                    let _ = weak_self.update(cx, |this, cx| {
                        if this.image_search_generation != generation {
                            return;
                        }
                        this.is_searching_images = false;
                        this.image_search_results.clear();
                        this.image_search_thumbnails.clear();
                        this.image_search_error = Some(err.to_string());
                        cx.notify();
                    });
                    None
                }
            };

            if let Some(thumbs) = thumbs {
                for thumb_url in thumbs {
                    let b = Arc::clone(&backend);
                    let url_for_task = thumb_url.clone();
                    let preview_task = cx
                        .background_executor()
                        .spawn(async move { b.fetch_artwork_preview(&url_for_task).await });
                    if let Ok(local_path) = preview_task.await {
                        let _ = weak_self.update(cx, |this, cx| {
                            if this.image_search_generation == generation {
                                this.image_search_thumbnails.insert(thumb_url, local_path);
                                cx.notify();
                            }
                        });
                    }
                }
            }
        })
        .detach();
    }

    fn import_local_image(&mut self, kind: ArtworkSearchKind, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(cx.tr("add_local.select_image").into()),
        });
        let session = self.session.clone();
        cx.spawn(async move |weak_self, cx| {
            let Some(path) = rx
                .await
                .ok()
                .and_then(|res| res.ok())
                .flatten()
                .and_then(|paths| paths.into_iter().next())
            else {
                return;
            };

            let ext_ok = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| {
                    ALLOWED_IMAGE_EXTENSIONS
                        .iter()
                        .any(|allowed| e.eq_ignore_ascii_case(allowed))
                });

            if !ext_ok || !path.is_file() {
                session.update(cx, |sess, cx| {
                    sess.push_toast(cx.tr("add_local.unsupported_image_err"), true);
                    cx.notify();
                });
                return;
            }

            let path_str = path.to_string_lossy().to_string();
            let _ = weak_self.update(cx, |this, cx| {
                let source = ArtworkSource::LocalFile(path_str.clone());
                match kind {
                    ArtworkSearchKind::Icon => {
                        this.form_state.set_custom_icon(source, Some(path_str));
                    }
                    ArtworkSearchKind::Background => {
                        this.form_state
                            .set_custom_background(source, Some(path_str));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.is_submitting {
            return;
        }
        let req = match self.form_state.build_create_request() {
            Ok(req) => req,
            Err(err) => {
                self.submit_error = Some(err);
                cx.notify();
                return;
            }
        };

        self.is_submitting = true;
        self.submit_error = None;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        let navigation = self.navigation.clone();
        let session = self.session.clone();
        cx.spawn(async move |weak_self, cx| {
            let result = backend.add_install(req).await;
            let _ = weak_self.update(cx, |this, cx| {
                this.is_submitting = false;
                match result {
                    Ok(_) => {
                        this.reset(cx);
                        NavigationEntity::update_and_notify(&navigation, cx, |nav| {
                            nav.close_popup();
                            nav.show_game_stage();
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        this.submit_error = Some(msg.clone());
                        session.update(cx, |sess, cx| {
                            sess.push_toast(msg, true);
                            cx.notify();
                        });
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn render_artwork_card(
        &self,
        kind: ArtworkSearchKind,
        label: &str,
        preview_path: Option<&str>,
        has_selection: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = *cx.tokens();
        let is_icon = kind == ArtworkSearchKind::Icon;
        let preview_box = if is_icon {
            div()
                .size(t.scale.pixels(88.0))
                .rounded(t.radius.md)
                .overflow_hidden()
                .bg(t.colors.bg_canvas)
                .border_1()
                .border_color(t.colors.border_subtle)
                .flex()
                .items_center()
                .justify_center()
        } else {
            div()
                .w(t.scale.pixels(156.0))
                .h(t.scale.pixels(88.0))
                .rounded(t.radius.md)
                .overflow_hidden()
                .bg(t.colors.bg_canvas)
                .border_1()
                .border_color(t.colors.border_subtle)
                .flex()
                .items_center()
                .justify_center()
        };

        let preview_content = match preview_path.map(str::trim).filter(|p| !p.is_empty()) {
            Some(path) => {
                let image = if Path::new(path).is_absolute() {
                    img(PathBuf::from(path))
                } else {
                    img(path.to_string())
                };
                image
                    .size_full()
                    .rounded(t.radius.md)
                    .object_fit(ObjectFit::Cover)
                    .into_any_element()
            }
            None if has_selection => div()
                .text_size(t.typography.xs())
                .text_color(t.colors.text_muted)
                .child(cx.tr("common.loading_ellipsis"))
                .into_any_element(),
            None => img(if is_icon {
                "icons/dolphin-logo.png"
            } else {
                "backgrounds/setup-wall.jpg"
            })
            .size_full()
            .rounded(t.radius.md)
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        };

        let id_prefix = if is_icon { "icon" } else { "bg" };

        div()
            .flex_1()
            .min_w(t.scale.pixels(220.0))
            .p(t.scale.space_md())
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
            .rounded(t.radius.md)
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child(label.to_string()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(preview_box.child(preview_content)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .child({
                        let weak = cx.entity().downgrade();
                        Button::secondary(cx.tr("common.search"))
                            .id(ElementId::Name(format!("add_local_{id_prefix}_search").into()))
                            .focus_id(format!("add_local_{id_prefix}_search"))
                            .size(ButtonSize::Sm)
                            .on_activate(move |_, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.open_image_search(kind, cx);
                                });
                            })
                    })
                    .child({
                        let weak = cx.entity().downgrade();
                        Button::secondary(cx.tr("common.import_file"))
                            .id(ElementId::Name(format!("add_local_{id_prefix}_import").into()))
                            .focus_id(format!("add_local_{id_prefix}_import"))
                            .size(ButtonSize::Sm)
                            .on_activate(move |_, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.import_local_image(kind, cx);
                                });
                            })
                    })
                    .child({
                        let weak = cx.entity().downgrade();
                        Button::secondary(cx.tr("common.clear"))
                            .id(ElementId::Name(format!("add_local_{id_prefix}_clear").into()))
                            .focus_id(format!("add_local_{id_prefix}_clear"))
                            .size(ButtonSize::Sm)
                            .disabled(!has_selection)
                            .sfx(Some(ComponentSfxEvent::Back))
                            .on_activate(move |_, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    match kind {
                                        ArtworkSearchKind::Icon => this.form_state.clear_icon(),
                                        ArtworkSearchKind::Background => {
                                            this.form_state.clear_background()
                                        }
                                    }
                                    cx.notify();
                                });
                            })
                    }),
            )
    }
}

impl Focusable for AddLocalGameModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for AddLocalGameModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let can_submit = self.form_state.can_submit() && !self.is_submitting;

        let mut body = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_md())
            .w_full();

        // 1. Executable (.exe)
        let mut exe_section = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child(cx.tr("add_local.executable_label")),
            )
            .child(self.exe_path_input.clone());

        if let Some(err) = &self.form_state.exe_error {
            exe_section = exe_section.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(err.clone()),
            );
        }
        body = body.child(exe_section);

        // 1b. Optional Prefix & Shader Location
        let mut prefix_section = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child(cx.tr("prefix_location.label")),
            )
            .child(self.prefix_dir_input.clone())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("prefix_location.helper")),
            );
        if self.form_state.prefix_error.is_some() {
            prefix_section = prefix_section.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(cx.tr("prefix_location.error_relative")),
            );
        }
        body = body.child(prefix_section);

        // 2. Game Title + Autocomplete dropdown
        let mut title_section = div()
            .flex()
            .flex_col()
            .gap(t.scale.space_xxs())
            .child(
                div()
                    .text_size(t.typography.xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child(cx.tr("add_local.game_title_label")),
            )
            .child(self.title_input.clone());

        if self.show_recommendations {
            let mut dropdown = FocusScrollArea::new(
                "add_local_recommendations_dropdown",
                self.recommendations_scroll.clone(),
            )
            .mt(t.scale.space_xxs())
            .max_h(t.scale.pixels(180.0))
            .bg(t.colors.bg_surface_elevated)
                .border_1()
                .border_color(t.colors.border_strong)
                .rounded(t.radius.md)
                .p(t.scale.space_xs())
                .flex()
                .flex_col()
                .gap(t.scale.space_xxs());

            if self.is_searching_recommendations {
                dropdown = dropdown.child(
                    div()
                        .px(t.scale.space_sm())
                        .py(t.scale.space_xs())
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child(cx.tr("add_local.searching_metadata")),
                );
            } else {
                for (idx, candidate) in self.recommendations.iter().cloned().enumerate() {
                    let thumb_url = candidate
                        .thumbnail_url
                        .as_deref()
                        .or(candidate.icon_url.as_deref())
                        .or(candidate.background_url.as_deref());
                    let local_thumb = thumb_url
                        .and_then(|u| self.recommendation_thumbnails.get(u))
                        .cloned();

                    let source_badge = match candidate.source {
                        ArtworkProviderKind::SteamStore => cx.tr("add_local.provider_steam_short"),
                        ArtworkProviderKind::SteamGridDb => cx.tr("add_local.provider_sgdb_short"),
                    };

                    let thumb_el = match local_thumb {
                        Some(path) => img(PathBuf::from(path))
                            .size(t.scale.control_height_sm())
                            .rounded(t.radius.sm)
                            .object_fit(ObjectFit::Cover)
                            .into_any_element(),
                        None => div()
                            .size(t.scale.control_height_sm())
                            .rounded(t.radius.sm)
                            .bg(t.colors.bg_surface)
                            .into_any_element(),
                    };

                    let cand_for_click = candidate.clone();
                    let weak = cx.entity().downgrade();
                    dropdown = dropdown.child(
                        ActionCard::new(format!("add_local_cand_{idx}"))
                            .radius(SurfaceRadius::Sm)
                            .full_width(true)
                            .sfx(Some(ComponentSfxEvent::Confirm))
                            .on_activate(move |_, cx| {
                                let cand = cand_for_click.clone();
                                let _ = weak.update(cx, |this, cx| {
                                    this.apply_candidate(cand, cx);
                                });
                            })
                            .child(
                                div()
                                    .id(ElementId::Name(format!("add_local_cand_{idx}").into()))
                                    .w_full()
                                    .px(t.scale.space_sm())
                                    .py(t.scale.space_xs())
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
                                            .child(thumb_el)
                                            .child(
                                                div()
                                                    .text_size(t.typography.sm())
                                                    .text_color(t.colors.text_primary)
                                                    .child(candidate.title),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .px(t.scale.space_xs())
                                            .py(t.scale.pixels(2.0))
                                            .rounded(t.radius.xs)
                                            .bg(t.colors.accent_soft)
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.accent_primary)
                                            .child(source_badge),
                                    ),
                            ),
                    );
                }
            }
            title_section = title_section.child(dropdown);
        }

        body = body.child(title_section);

        // 3. Side-by-side Icon & Background preview cards
        let artwork_row = div()
            .flex()
            .flex_wrap()
            .gap(t.scale.space_md())
            .child(self.render_artwork_card(
                ArtworkSearchKind::Icon,
                cx.tr("add_local.icon_ratio"),
                self.form_state.icon_preview_path.as_deref(),
                self.form_state.icon_source.is_some(),
                cx,
            ))
            .child(self.render_artwork_card(
                ArtworkSearchKind::Background,
                cx.tr("add_local.bg_ratio"),
                self.form_state.background_preview_path.as_deref(),
                self.form_state.background_source.is_some(),
                cx,
            ));

        body = body.child(artwork_row);

        // 4. Optional inline artwork image search sub-panel
        if let Some(kind) = self.active_image_search {
            let kind_label = match kind {
                ArtworkSearchKind::Icon => cx.tr("add_local.search_icon_artwork"),
                ArtworkSearchKind::Background => cx.tr("add_local.search_bg_artwork"),
            };
            let is_steam_store = self.image_search_provider == ArtworkProviderKind::SteamStore;
            let is_sgdb = self.image_search_provider == ArtworkProviderKind::SteamGridDb;
            let needs_sgdb_key = is_sgdb && self.is_steamgriddb_key_empty(cx);

            let mut panel = div()
                .id("add_local_image_search_panel")
                .p(t.scale.space_md())
                .bg(t.colors.bg_surface_elevated)
                .border_1()
                .border_color(t.colors.border_strong)
                .rounded(t.radius.md)
                .flex()
                .flex_col()
                .gap(t.scale.space_sm())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(t.typography.sm())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .child(kind_label),
                        )
                        .child({
                            let weak = cx.entity().downgrade();
                            Button::secondary(cx.tr("common.close"))
                                .id("add_local_img_search_close")
                                .focus_id("add_local_img_search_close")
                                .size(ButtonSize::Sm)
                                .sfx(Some(ComponentSfxEvent::Back))
                                .on_activate(move |_, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        this.active_image_search = None;
                                        this.is_searching_images = false;
                                        this.image_search_error = None;
                                        this.image_search_generation =
                                            this.image_search_generation.wrapping_add(1);
                                        cx.notify();
                                    });
                                })
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_xs())
                        .child({
                            let weak = cx.entity().downgrade();
                            Button::new(cx.tr("add_local.provider_steam"))
                                .id("add_local_img_provider_steam")
                                .focus_id("add_local_img_provider_steam")
                                .tone(if is_steam_store {
                                    ButtonTone::Primary
                                } else {
                                    ButtonTone::Secondary
                                })
                                .size(ButtonSize::Sm)
                                .on_activate(move |_, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        this.select_image_search_provider(
                                            ArtworkProviderKind::SteamStore,
                                            cx,
                                        );
                                    });
                                })
                        })
                        .child({
                            let weak = cx.entity().downgrade();
                            Button::new(cx.tr("add_local.provider_sgdb"))
                                .id("add_local_img_provider_sgdb")
                                .focus_id("add_local_img_provider_sgdb")
                                .tone(if is_sgdb {
                                    ButtonTone::Primary
                                } else {
                                    ButtonTone::Secondary
                                })
                                .size(ButtonSize::Sm)
                                .on_activate(move |_, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        this.select_image_search_provider(
                                            ArtworkProviderKind::SteamGridDb,
                                            cx,
                                        );
                                    });
                                })
                        }),
                );

            if needs_sgdb_key {
                let weak = cx.entity().downgrade();
                panel = panel.child(
                    div().flex().items_center().child(
                        Button::primary(cx.tr("add_local.add_sgdb_key"))
                            .id("add_local_img_add_sgdb_key")
                            .focus_id("add_local_img_add_sgdb_key")
                            .size(ButtonSize::Sm)
                            .on_activate(move |_, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.open_steamgriddb_settings(cx);
                                });
                            }),
                    ),
                );
            } else {
                let weak = cx.entity().downgrade();
                panel = panel.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(t.scale.space_xs())
                        .child(div().flex_1().child(self.image_search_input.clone()))
                        .child(
                            Button::primary(cx.tr("common.search"))
                                .id("add_local_img_search_go")
                                .focus_id("add_local_img_search_go")
                                .size(ButtonSize::Sm)
                                .on_activate(move |_, cx| {
                                    let _ = weak.update(cx, |this, cx| {
                                        let q =
                                            this.image_search_input.read(cx).text().to_string();
                                        this.run_image_search(q, kind, cx);
                                    });
                                }),
                        ),
                );

                if self.is_searching_images {
                    panel = panel.child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("add_local.searching_artwork")),
                    );
                } else if let Some(err) = &self.image_search_error {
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
                    if is_sgdb {
                        let weak = cx.entity().downgrade();
                        err_box = err_box.child(
                            div().flex().items_center().child(
                                Button::secondary(cx.tr("add_local.open_settings"))
                                    .id("add_local_img_open_settings")
                                    .focus_id("add_local_img_open_settings")
                                    .size(ButtonSize::Sm)
                                    .on_activate(move |_, cx| {
                                        let _ = weak.update(cx, |this, cx| {
                                            this.open_steamgriddb_settings(cx);
                                        });
                                    }),
                            ),
                        );
                    }
                    panel = panel.child(err_box);
                } else if self.image_search_results.is_empty() {
                    panel = panel.child(
                        div()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.text_muted)
                            .child(cx.tr("add_local.no_artwork_results")),
                    );
                } else {
                    let mut grid = FocusScrollArea::new(
                        "add_local_img_grid",
                        self.artwork_grid_scroll.clone(),
                    )
                    .flex()
                    .flex_wrap()
                    .gap(t.scale.space_xs())
                    .max_h(t.scale.pixels(180.0));

                    for (idx, opt) in self.image_search_results.iter().cloned().enumerate() {
                        let thumb_local = self
                            .image_search_thumbnails
                            .get(&opt.thumbnail_url)
                            .cloned();
                        let (w, h) = if kind == ArtworkSearchKind::Icon {
                            (t.scale.pixels(64.0), t.scale.pixels(64.0))
                        } else {
                            (t.scale.pixels(128.0), t.scale.pixels(72.0))
                        };
                        let thumb = match thumb_local {
                            Some(path) => img(PathBuf::from(path))
                                .size_full()
                                .object_fit(ObjectFit::Cover)
                                .into_any_element(),
                            None => div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .child(opt.label.clone())
                                .into_any_element(),
                        };
                        let chosen_url = opt.image_url.clone();
                        let weak = cx.entity().downgrade();
                        grid = grid.child(
                            ActionCard::new(format!("add_local_img_opt_{idx}"))
                                .radius(SurfaceRadius::Sm)
                                .sfx(Some(ComponentSfxEvent::Confirm))
                                .on_activate(move |_, cx| {
                                    let url = chosen_url.clone();
                                    let _ = weak.update(cx, |this, cx| {
                                        let source = ArtworkSource::RemoteUrl(url.clone());
                                        match kind {
                                            ArtworkSearchKind::Icon => {
                                                this.form_state.set_custom_icon(source, None);
                                            }
                                            ArtworkSearchKind::Background => {
                                                this.form_state
                                                    .set_custom_background(source, None);
                                            }
                                        }
                                        this.fetch_slot_preview(kind, url, cx);
                                        this.active_image_search = None;
                                        this.is_searching_images = false;
                                        this.image_search_error = None;
                                        cx.notify();
                                    });
                                })
                                .child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("add_local_img_opt_{idx}").into(),
                                        ))
                                        .w(w)
                                        .h(h)
                                        .overflow_hidden()
                                        .child(thumb),
                                ),
                        );
                    }
                    panel = panel.child(grid);
                }
            }

            body = body.child(panel);
        }

        if let Some(err) = &self.submit_error {
            body = body.child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.danger)
                    .child(err.clone()),
            );
        }

        let weak_cancel = cx.entity().downgrade();
        let weak_submit = cx.entity().downgrade();
        let footer = div()
            .flex()
            .items_center()
            .gap(t.scale.space_sm())
            .child(
                Button::secondary(cx.tr("common.cancel"))
                    .id("add_local_cancel_btn")
                    .focus_id("add_local_cancel_btn")
                    .size(ButtonSize::Md)
                    .sfx(Some(ComponentSfxEvent::Back))
                    .on_activate(move |_, cx| {
                        let _ = weak_cancel.update(cx, |this, cx| {
                            this.reset(cx);
                            this.close_modal_silent(cx);
                        });
                    }),
            )
            .child(
                Button::primary(if self.is_submitting {
                    cx.tr("add_local.adding_ellipsis")
                } else {
                    cx.tr("add_local.title")
                })
                .id("add_local_submit_btn")
                .focus_id("add_local_submit_btn")
                .size(ButtonSize::Md)
                .disabled(!can_submit)
                .sfx(Some(ComponentSfxEvent::Confirm))
                .on_activate(move |_, cx| {
                    let _ = weak_submit.update(cx, |this, cx| {
                        this.submit(cx);
                    });
                }),
            );

        let frame = PopupFrame::new(cx.tr("add_local.title"), body)
            .body_scroll(self.body_scroll.clone())
            .max_width(t.scale.pixels(640.0))
            .footer(footer)
            .on_close({
                let nav = self.navigation.clone();
                move |_, cx| {
                    dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Back);
                    NavigationEntity::update_and_notify(&nav, cx, |nav| {
                        nav.close_popup();
                    });
                }
            });

        let nav_dismiss = self.navigation.clone();
        let backdrop = ModalBackdrop::new(frame)
            .id("add_local_game_backdrop")
            .on_close({
                let nav = self.navigation.clone();
                move |_, cx| {
                    dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Back);
                    NavigationEntity::update_and_notify(&nav, cx, |nav| {
                        nav.close_popup();
                    });
                }
            });

        FocusScope::new(ADD_LOCAL_GAME_SCOPE_ID, ScopeLayer::Modal, backdrop)
            .default_node("add_local_title_input")
            .on_dismiss(move |_, cx| {
                NavigationEntity::update_and_notify(&nav_dismiss, cx, |nav| {
                    nav.close_popup();
                });
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use dolphin_backend_api::BackendFuture;
    use dolphin_domain::{
        BackendError, BackendEvent, BootstrapSnapshot, CreateInstallRequest, ExternalTarget,
        GameAction, GamePreflightInfo, GlobalSettingsPatch, InstallDetails, InstallId,
        InstallSettingPatch, NativeProtonStatus, OptionalPackAction, QueueCommand, ShaderCacheInfo,
        UninstallOptions, VerifyScope,
    };

    struct MockAddLocalBackend {
        search_calls: AtomicUsize,
        event_rx: async_channel::Receiver<BackendEvent>,
    }

    impl MockAddLocalBackend {
        fn new() -> Self {
            let (_tx, event_rx) = async_channel::unbounded();
            Self {
                search_calls: AtomicUsize::new(0),
                event_rx,
            }
        }
    }

    impl LauncherBackend for MockAddLocalBackend {
        fn bootstrap(&self) -> BackendFuture<Result<BootstrapSnapshot, BackendError>> {
            Box::pin(std::future::ready(Err(BackendError::Runtime("unused".into()))))
        }
        fn select_install(&self, _: &str) -> BackendFuture<Result<InstallDetails, BackendError>> {
            Box::pin(std::future::ready(Err(BackendError::Runtime("unused".into()))))
        }
        fn add_install(&self, _: CreateInstallRequest) -> BackendFuture<Result<InstallId, BackendError>> {
            Box::pin(std::future::ready(Err(BackendError::Runtime("unused".into()))))
        }
        fn reorder_installs(&self, _: Vec<InstallId>) -> BackendFuture<Result<(), BackendError>> {
            Box::pin(std::future::ready(Ok(())))
        }
        fn update_install_setting(
            &self,
            _: &str,
            _: InstallSettingPatch,
        ) -> BackendFuture<Result<(), BackendError>> {
            Box::pin(std::future::ready(Ok(())))
        }
        fn remove_install(
            &self,
            _: &str,
            _: UninstallOptions,
        ) -> BackendFuture<Result<(), BackendError>> {
            Box::pin(std::future::ready(Ok(())))
        }
        fn resolve_game_preflight(
            &self,
            _: &str,
            _: &str,
        ) -> BackendFuture<Result<GamePreflightInfo, BackendError>> {
            Box::pin(std::future::ready(Err(BackendError::Runtime("unused".into()))))
        }
        fn verify_install(&self, _: &str, _: VerifyScope) -> BackendFuture<Result<(), BackendError>> {
            Box::pin(std::future::ready(Ok(())))
        }
        fn manage_optional_package(
            &self,
            _: &str,
            _: &str,
            _: OptionalPackAction,
        ) -> BackendFuture<Result<(), BackendError>> {
            Box::pin(std::future::ready(Ok(())))
        }
        fn trigger_game_action(&self, _: &str, _: GameAction) -> BackendFuture<Result<(), BackendError>> {
            Box::pin(std::future::ready(Ok(())))
        }
        fn queue_command(&self, _: QueueCommand) -> BackendFuture<Result<(), BackendError>> {
            Box::pin(std::future::ready(Ok(())))
        }
        fn delete_prefix(&self, _: &str) -> BackendFuture<Result<(), BackendError>> {
            Box::pin(std::future::ready(Ok(())))
        }
        fn delete_game_data_in_prefix(&self, _: &str, _: &str) -> BackendFuture<Result<(), BackendError>> {
            Box::pin(std::future::ready(Ok(())))
        }
        fn update_global_settings(
            &self,
            _: GlobalSettingsPatch,
        ) -> BackendFuture<Result<(), BackendError>> {
            Box::pin(std::future::ready(Ok(())))
        }
        fn open_external(&self, _: ExternalTarget) -> BackendFuture<Result<(), BackendError>> {
            Box::pin(std::future::ready(Ok(())))
        }
        fn get_shader_cache_info(&self, _: &str) -> BackendFuture<Result<ShaderCacheInfo, BackendError>> {
            Box::pin(std::future::ready(Err(BackendError::Runtime("unused".into()))))
        }
        fn open_shader_cache_dir(&self, _: &str) -> BackendFuture<Result<(), BackendError>> {
            Box::pin(std::future::ready(Ok(())))
        }
        fn clear_shader_cache(&self, _: &str) -> BackendFuture<Result<ShaderCacheInfo, BackendError>> {
            Box::pin(std::future::ready(Err(BackendError::Runtime("unused".into()))))
        }
        fn check_proton_update(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
            Box::pin(std::future::ready(Err(BackendError::Runtime("unused".into()))))
        }
        fn install_or_update_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
            Box::pin(std::future::ready(Err(BackendError::Runtime("unused".into()))))
        }
        fn repair_proton(&self) -> BackendFuture<Result<NativeProtonStatus, BackendError>> {
            Box::pin(std::future::ready(Err(BackendError::Runtime("unused".into()))))
        }
        fn search_artwork_images_with_provider(
            &self,
            _query: &str,
            _kind: ArtworkSearchKind,
            _provider: Option<ArtworkProviderKind>,
        ) -> BackendFuture<Result<Vec<ArtworkImageOption>, BackendError>> {
            self.search_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(std::future::ready(Ok(Vec::new())))
        }
        fn subscribe_events(&self) -> async_channel::Receiver<BackendEvent> {
            self.event_rx.clone()
        }
    }

    #[test]
    fn add_local_game_provider_defaults_reset_and_empty_sgdb_skips_network() {
        let backend = Arc::new(MockAddLocalBackend::new());
        let backend_c = Arc::clone(&backend);

        gpui_platform::headless().run(move |cx| {
            cx.spawn(async move |cx| {
                cx.update(|cx| {
                    cx.set_global(DesignTokens::default());
                    let nav = cx.new(|_| NavigationEntity::new());
                    let session = cx.new(|_| SessionEntity::default());
                    let modal = cx.new(|cx| {
                        AddLocalGameModal::new(
                            backend_c.clone(),
                            nav.clone(),
                            session.clone(),
                            cx,
                        )
                    });

                    modal.update(cx, |m, cx| {
                        // Default provider is SteamStore with no error
                        assert_eq!(m.image_search_provider, ArtworkProviderKind::SteamStore);
                        assert!(m.image_search_error.is_none());

                        // Seed stale results and error, then switch to SteamGridDb with empty key
                        m.active_image_search = Some(ArtworkSearchKind::Icon);
                        m.image_search_input.update(cx, |ti, cx| {
                            ti.set_text("Hades".to_string(), cx);
                        });
                        m.image_search_results.push(ArtworkImageOption {
                            source: ArtworkProviderKind::SteamStore,
                            label: "Old".to_string(),
                            thumbnail_url: "https://example.com/thumb.png".to_string(),
                            image_url: "https://example.com/img.png".to_string(),
                        });
                        m.image_search_error = Some("stale error".to_string());
                        let gen_before = m.image_search_generation;

                        m.select_image_search_provider(ArtworkProviderKind::SteamGridDb, cx);

                        assert_eq!(m.image_search_provider, ArtworkProviderKind::SteamGridDb);
                        assert!(m.image_search_results.is_empty());
                        assert!(m.image_search_error.is_none());
                        assert!(!m.is_searching_images);
                        assert_ne!(m.image_search_generation, gen_before);
                        assert_eq!(
                            backend_c.search_calls.load(Ordering::SeqCst),
                            0,
                            "switching to SteamGridDB with empty key must not issue network calls"
                        );

                        // Redirect helper closes popup and sets one-shot SteamGridDB deep-link
                        NavigationEntity::update_and_notify(&nav, cx, |n| {
                            n.open_popup(dolphin_domain::ActivePopup::AddLocalGame);
                        });
                        m.open_steamgriddb_settings(cx);
                        assert_eq!(nav.read(cx).popup, dolphin_domain::ActivePopup::None);
                        assert!(nav.update(cx, |n, _| n.take_open_steamgriddb_settings()));

                        // Reset restores SteamStore and clears error
                        m.image_search_error = Some("some error".to_string());
                        m.reset(cx);
                        assert_eq!(m.image_search_provider, ArtworkProviderKind::SteamStore);
                        assert!(m.image_search_error.is_none());
                    });
                });

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    #[test]
    fn add_local_game_form_nodes_inherit_body_scroll_handle() {
        use dolphin_components::focus::{FocusEngine, FocusScopeId, init_focus_engine};
        use gpui::{Bounds, QuitMode, WindowBounds, WindowOptions, size};

        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(|cx| {
                cx.spawn(async move |cx| {
                    let win = cx.update(|cx| {
                        let t = DesignTokens::default();
                        cx.set_global(t);
                        init_focus_engine(cx);
                        let backend = Arc::new(MockAddLocalBackend::new());
                        let nav = cx.new(|_| {
                            let mut n = NavigationEntity::default();
                            n.open_popup(dolphin_domain::ActivePopup::AddLocalGame);
                            n
                        });
                        let session = cx.new(|_| SessionEntity::new());
                        cx.open_window(
                            WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(t.scale.pixels(1024.0), t.scale.pixels(768.0)),
                                    cx,
                                ))),
                                ..Default::default()
                            },
                            move |_, cx| {
                                cx.new(|cx| AddLocalGameModal::new(backend, nav, session, cx))
                            },
                        )
                        .expect("open AddLocalGameModal window")
                    });
                    let any_win: gpui::AnyWindowHandle = win.into();
                    cx.update(|cx| {
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = win.draw(cx);
                        });
                        let nodes = cx
                            .global::<FocusEngine>()
                            .scope_nodes(&FocusScopeId::from(ADD_LOCAL_GAME_SCOPE_ID));
                        let title_node = nodes
                            .iter()
                            .find(|n| n.id.as_str() == "add_local_title_input")
                            .expect("add_local_title_input registered");
                        assert!(
                            title_node.scroll_handle.is_some(),
                            "AddLocalGameModal form fields must inherit PopupFrame body_scroll handle"
                        );
                        cx.quit();
                    });
                })
                .detach();
            });
    }
}
