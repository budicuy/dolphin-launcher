//! 4-step first-time Setup Wizard modal shown when the user tries to add a local game
//! before the isolated local runtime (`python3`, `umu-run`, `SteamRT`, `>=1 Proton`) is ready.

use std::sync::Arc;

use dolphin_app_state::format_bytes_compact;
use dolphin_backend_api::LauncherBackend;
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::focus::{
    FocusDirection, FocusEngine, FocusGroup, FocusNodeId, FocusScope, FocusScopeId, ScopeLayer,
    SpilloverPolicy, TabActivationMode, init_focus_engine,
};
use dolphin_components::tab_item::TabItem;
use dolphin_components::tokens::{DesignTokens, ThemeExt};
use dolphin_components::{ActiveLocale, ComponentSfxEvent, FocusScrollArea, LocaleExt};
use dolphin_domain::{
    ActivePopup, BackendError, LocalRuntimeOpState, LocalRuntimeOverview, LocalRuntimeStatus,
    ProtonVariant, RemoteReleaseInfo, SteamRtVariant,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Pixels, Render, ScrollHandle, SharedString, Styled,
    Window, div, point, relative,
};

use crate::entities::{NavigationEntity, SessionEntity};

/// Focus scope identifier for [`LocalRuntimeRequiredModal`].
pub const LOCAL_RUNTIME_REQUIRED_SCOPE_ID: &str = "local_runtime_required";

/// Maximum number of latest Proton releases displayed per variant tab inside the wizard.
pub const WIZARD_MAX_PROTON_RELEASES: usize = 8;

/// Opens `ActivePopup::AddLocalGame` when the isolated local runtime is ready,
/// or `ActivePopup::LocalRuntimeRequired` (the 4-step setup wizard) otherwise.
pub fn open_add_local_game_or_gate(
    nav: &Entity<NavigationEntity>,
    session: &Entity<SessionEntity>,
    cx: &mut App,
) {
    let is_ready = session.read(cx).local_runtime.status.is_ready;
    NavigationEntity::update_and_notify(nav, cx, |n| {
        if is_ready {
            n.open_popup(ActivePopup::AddLocalGame);
        } else {
            n.open_popup(ActivePopup::LocalRuntimeRequired);
        }
    });
}

/// Ordered steps in the first-time Local Game Runtime Setup Wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum WizardStep {
    #[default]
    Bridge = 0,
    SteamRt = 1,
    Proton = 2,
    Addons = 3,
}

impl WizardStep {
    /// All 4 wizard steps in display order.
    pub const ALL: [Self; 4] = [Self::Bridge, Self::SteamRt, Self::Proton, Self::Addons];

    /// Zero-based index of this step.
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Previous step, if any.
    pub const fn prev(self) -> Option<Self> {
        match self {
            Self::Bridge => None,
            Self::SteamRt => Some(Self::Bridge),
            Self::Proton => Some(Self::SteamRt),
            Self::Addons => Some(Self::Proton),
        }
    }

    /// Next step, if any.
    pub const fn next(self) -> Option<Self> {
        match self {
            Self::Bridge => Some(Self::SteamRt),
            Self::SteamRt => Some(Self::Proton),
            Self::Proton => Some(Self::Addons),
            Self::Addons => None,
        }
    }
}

/// Returns `true` when the given wizard step's requirements are satisfied.
pub fn is_step_complete(step: WizardStep, status: &LocalRuntimeStatus) -> bool {
    match step {
        WizardStep::Bridge => status.has_python3 && status.umu_installed,
        WizardStep::SteamRt => status.steamrt4_installed || status.steamrt3_installed,
        WizardStep::Proton => !status.installed_protons.is_empty(),
        WizardStep::Addons => status.anticheat_installed && status.voices_installed,
    }
}

/// Returns `true` when the user may advance past `step` via the Next/Skip button.
pub fn can_advance_from(step: WizardStep, status: &LocalRuntimeStatus) -> bool {
    match step {
        WizardStep::Bridge | WizardStep::SteamRt | WizardStep::Proton => {
            is_step_complete(step, status)
        }
        WizardStep::Addons => true,
    }
}

/// Returns `true` when `step` is reachable via the stepper bar.
pub fn is_step_unlocked(step: WizardStep, status: &LocalRuntimeStatus) -> bool {
    if status.is_ready {
        return true;
    }
    match step {
        WizardStep::Bridge => true,
        WizardStep::SteamRt => is_step_complete(WizardStep::Bridge, status),
        WizardStep::Proton => {
            is_step_complete(WizardStep::Bridge, status)
                && is_step_complete(WizardStep::SteamRt, status)
        }
        WizardStep::Addons => {
            is_step_complete(WizardStep::Bridge, status)
                && is_step_complete(WizardStep::SteamRt, status)
                && is_step_complete(WizardStep::Proton, status)
        }
    }
}

/// Selects the first incomplete required step, or `WizardStep::Addons` if core runtime is ready.
pub fn initial_step_for_status(status: &LocalRuntimeStatus) -> WizardStep {
    if !is_step_complete(WizardStep::Bridge, status) {
        WizardStep::Bridge
    } else if !is_step_complete(WizardStep::SteamRt, status) {
        WizardStep::SteamRt
    } else if !is_step_complete(WizardStep::Proton, status) {
        WizardStep::Proton
    } else {
        WizardStep::Addons
    }
}

fn format_steamrt_friendly_phase(variant: SteamRtVariant, raw_msg: &str, cx: &App) -> String {
    let lower = raw_msg.to_ascii_lowercase();
    let v = variant.folder_name();
    if lower.contains("sha256") || lower.contains("mtree") || lower.contains("verify") {
        cx.tf("local_runtime.op_verifying_steamrt", &[("variant", v)])
    } else if lower.contains("extract") || lower.contains("unpack") {
        cx.tf("local_runtime.op_extracting_steamrt", &[("variant", v)])
    } else if lower.contains("download") {
        cx.tf("local_runtime.op_downloading_steamrt", &[("variant", v)])
    } else {
        cx.tf("local_runtime.op_setting_up_steamrt", &[("variant", v)])
    }
}

fn render_indeterminate_progress_bar(_id: &'static str, t: &DesignTokens) -> AnyElement {
    div()
        .w_full()
        .h(t.scale.pixels(6.0))
        .rounded(t.radius.full)
        .bg(t.colors.bg_input)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(0.42))
                .rounded(t.radius.full)
                .bg(t.colors.accent_primary),
        )
        .into_any_element()
}

/// Caps a slice of Proton releases to [`WIZARD_MAX_PROTON_RELEASES`] (`8`).
pub fn visible_proton_releases(entries: &[RemoteReleaseInfo]) -> &[RemoteReleaseInfo] {
    let cap = entries.len().min(WIZARD_MAX_PROTON_RELEASES);
    &entries[..cap]
}

fn is_op_active(op: &LocalRuntimeOpState) -> bool {
    !matches!(
        op,
        LocalRuntimeOpState::Idle | LocalRuntimeOpState::Failed { .. }
    )
}

fn proton_tab_label(variant: ProtonVariant, cx: &App) -> &'static str {
    match variant {
        ProtonVariant::Ge => cx.tr("local_runtime.proton_tab_ge"),
        ProtonVariant::CachyOs => cx.tr("local_runtime.proton_tab_cachyos"),
        ProtonVariant::Dw => cx.tr("local_runtime.proton_tab_dw"),
        ProtonVariant::Wineland => cx.tr("local_runtime.proton_tab_wineland"),
    }
}

fn is_release_installed(
    release: &RemoteReleaseInfo,
    variant: ProtonVariant,
    status: &LocalRuntimeStatus,
) -> bool {
    let expected = variant.tag_to_display(&release.tag_name);
    status.installed_protons.iter().any(|installed| {
        installed.folder_name == release.display_name
            || installed.folder_name == expected
            || installed.folder_name == release.tag_name
            || installed.version.as_deref() == Some(release.tag_name.as_str())
    })
}

fn step_title(step: WizardStep, cx: &App) -> &'static str {
    match step {
        WizardStep::Bridge => cx.tr("local_runtime.wizard_step_bridge"),
        WizardStep::SteamRt => cx.tr("local_runtime.wizard_step_steamrt"),
        WizardStep::Proton => cx.tr("local_runtime.wizard_step_proton"),
        WizardStep::Addons => cx.tr("local_runtime.wizard_step_addons"),
    }
}

#[derive(Clone, Copy)]
enum BadgeKind {
    Ok,
    Update,
    Muted,
}

fn render_badge(label: impl Into<SharedString>, kind: BadgeKind, t: &DesignTokens) -> AnyElement {
    let fg = match kind {
        BadgeKind::Ok => t.colors.success,
        BadgeKind::Update => t.colors.accent_primary,
        BadgeKind::Muted => t.colors.text_secondary,
    };
    div()
        .px(t.scale.space_xs())
        .py(t.scale.space_xxs())
        .rounded(t.radius.sm)
        .bg(t.colors.bg_surface_elevated)
        .text_size(t.typography.xs())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .whitespace_nowrap()
        .child(label.into())
        .into_any_element()
}

/// Optional add-on cards shown on Step 4 of the Setup Wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WizardAddonKind {
    Anticheat,
    Voices,
}

type AddonActionCallback =
    Box<dyn Fn(&LocalRuntimeRequiredModal, &mut Context<LocalRuntimeRequiredModal>) + 'static>;

/// 4-step first-time setup wizard modal for Local Game Runtime.
pub struct LocalRuntimeRequiredModal {
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    session: Entity<SessionEntity>,
    active_step: WizardStep,
    selected_proton_variant: ProtonVariant,
    was_open: bool,
    focus_handle: FocusHandle,
    body_scroll_handle: ScrollHandle,
    proton_scroll_handle: ScrollHandle,
}

impl LocalRuntimeRequiredModal {
    /// Creates a new `LocalRuntimeRequiredModal`.
    pub fn new(
        backend: Arc<dyn LauncherBackend>,
        navigation: Entity<NavigationEntity>,
        session: Entity<SessionEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_step = initial_step_for_status(&session.read(cx).local_runtime.status);
        let was_open = navigation.read(cx).popup == ActivePopup::LocalRuntimeRequired;

        cx.observe(&navigation, |this, nav, cx| {
            let is_open = nav.read(cx).popup == ActivePopup::LocalRuntimeRequired;
            if is_open && !this.was_open {
                let status = this.session.read(cx).local_runtime.status.clone();
                this.active_step = initial_step_for_status(&status);
                this.refresh_overview_async(cx);
            }
            this.was_open = is_open;
            cx.notify();
        })
        .detach();
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        cx.observe_global::<DesignTokens>(|_, cx| cx.notify())
            .detach();
        cx.observe_global::<ActiveLocale>(|_, cx| cx.notify())
            .detach();

        Self {
            backend,
            navigation,
            session,
            active_step: initial_step,
            selected_proton_variant: ProtonVariant::Ge,
            was_open,
            focus_handle: cx.focus_handle(),
            body_scroll_handle: ScrollHandle::new(),
            proton_scroll_handle: ScrollHandle::new(),
        }
    }

    /// Currently active wizard step.
    pub fn active_step(&self) -> WizardStep {
        self.active_step
    }

    /// Currently selected Proton variant tab in Step 3.
    pub fn selected_proton_variant(&self) -> ProtonVariant {
        self.selected_proton_variant
    }

    /// Returns `true` when the active step's forward action is unlocked.
    pub fn can_advance(&self, cx: &App) -> bool {
        can_advance_from(self.active_step, &self.session.read(cx).local_runtime.status)
    }

    /// Returns `true` when the `Update` button should be shown for `umu-run` on Step 1.
    pub fn has_umu_update_action(&self, cx: &App) -> bool {
        self.session.read(cx).local_runtime.status.is_umu_outdated()
    }

    /// Returns `true` when Step 4 should show `Finish & Add Local Game` instead of `Skip & Add Local Game`.
    pub fn is_primary_finish_label(&self, cx: &App) -> bool {
        let status = &self.session.read(cx).local_runtime.status;
        status.anticheat_installed && status.voices_installed
    }

    /// Returns up to [`WIZARD_MAX_PROTON_RELEASES`] (`8`) cached releases for the active variant tab.
    pub fn visible_releases_for_active_variant(&self, cx: &App) -> Vec<RemoteReleaseInfo> {
        let overview = &self.session.read(cx).local_runtime;
        overview
            .releases
            .get(&self.selected_proton_variant)
            .map(|cat| visible_proton_releases(&cat.entries).to_vec())
            .unwrap_or_default()
    }

    fn default_focus_node_for_step(&self, status: &LocalRuntimeStatus) -> FocusNodeId {
        match self.active_step {
            WizardStep::Bridge => {
                if !status.umu_installed {
                    FocusNodeId::from("wizard_umu_install_btn")
                } else if status.is_umu_outdated() {
                    FocusNodeId::from("wizard_umu_update_btn")
                } else {
                    FocusNodeId::from("wizard_umu_repair_btn")
                }
            }
            WizardStep::SteamRt => {
                if status.steamrt4_installed {
                    FocusNodeId::from("wizard_steamrt_steamrt4_repair_btn")
                } else {
                    FocusNodeId::from("wizard_steamrt_steamrt4_install_btn")
                }
            }
            WizardStep::Proton => FocusNodeId::from(format!(
                "wizard_proton_tab_{}",
                self.selected_proton_variant.slug()
            )),
            WizardStep::Addons => {
                if status.anticheat_installed {
                    FocusNodeId::from("wizard_anticheat_repair_btn")
                } else {
                    FocusNodeId::from("wizard_anticheat_install_btn")
                }
            }
        }
    }

    fn sync_default_node_for_active_step(&self, cx: &mut App) {
        let status = self.session.read(cx).local_runtime.status.clone();
        let node = self.default_focus_node_for_step(&status);
        init_focus_engine(cx);
        cx.global_mut::<FocusEngine>()
            .set_active_node(&FocusScopeId::from(LOCAL_RUNTIME_REQUIRED_SCOPE_ID), &node);
    }

    /// Moves to `step` if unlocked without emitting SFX (caller or `FocusEngine` emits once).
    pub fn set_step_silent(&mut self, step: WizardStep, cx: &mut Context<Self>) -> bool {
        let status = &self.session.read(cx).local_runtime.status;
        if !is_step_unlocked(step, status) {
            return false;
        }
        if self.active_step != step {
            self.active_step = step;
            self.sync_default_node_for_active_step(cx);
            cx.notify();
        }
        true
    }

    /// Moves to `step` if unlocked and emits `ComponentSfxEvent::Move`.
    pub fn set_step(&mut self, step: WizardStep, cx: &mut Context<Self>) -> bool {
        let prev = self.active_step;
        let ok = self.set_step_silent(step, cx);
        if ok && prev != self.active_step {
            dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Move);
        }
        ok
    }

    /// Navigates one step backward without emitting SFX.
    pub fn prev_step_silent(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(prev) = self.active_step.prev() {
            self.active_step = prev;
            self.sync_default_node_for_active_step(cx);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Navigates one step backward inside the wizard and emits `ComponentSfxEvent::Back`.
    pub fn prev_step(&mut self, cx: &mut Context<Self>) -> bool {
        let moved = self.prev_step_silent(cx);
        if moved {
            dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Back);
        }
        moved
    }

    /// Advances to the next step (or finishes into `AddLocalGame`) without emitting SFX.
    pub fn next_step_silent(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.can_advance(cx) {
            return false;
        }
        if let Some(next) = self.active_step.next() {
            self.active_step = next;
            self.sync_default_node_for_active_step(cx);
            cx.notify();
            true
        } else {
            self.finish_and_add_local_game_silent(cx);
            true
        }
    }

    /// Advances to the next step if allowed and emits `ComponentSfxEvent::Confirm`.
    pub fn next_step(&mut self, cx: &mut Context<Self>) -> bool {
        let moved = self.next_step_silent(cx);
        if moved {
            dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
        }
        moved
    }

    /// Switches the active Proton variant tab in Step 3 without emitting SFX.
    pub fn select_proton_variant_silent(&mut self, variant: ProtonVariant, cx: &mut Context<Self>) {
        if self.selected_proton_variant != variant {
            self.selected_proton_variant = variant;
            self.proton_scroll_handle
                .set_offset(point(Pixels::ZERO, Pixels::ZERO));
            cx.notify();
        }
    }

    /// Switches the active Proton variant tab in Step 3 and emits `ComponentSfxEvent::Move`.
    pub fn select_proton_variant(&mut self, variant: ProtonVariant, cx: &mut Context<Self>) {
        if self.selected_proton_variant != variant {
            dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Move);
            self.select_proton_variant_silent(variant, cx);
        }
    }

    /// Moves focus to the modal's root handle when opened.
    pub fn focus_initial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    /// Dismisses the wizard without opening `AddLocalGame` or emitting SFX.
    pub fn cancel_silent(&mut self, cx: &mut Context<Self>) {
        self.navigation.update(cx, |nav, cx| {
            nav.close_popup();
            cx.notify();
        });
        cx.notify();
    }

    /// Dismisses the wizard without opening `AddLocalGame` and emits `ComponentSfxEvent::Back`.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Back);
        self.cancel_silent(cx);
    }

    /// Closes the wizard and opens `ActivePopup::AddLocalGame` silently.
    pub fn finish_and_add_local_game_silent(&mut self, cx: &mut Context<Self>) {
        self.navigation.update(cx, |nav, cx| {
            nav.open_popup(ActivePopup::AddLocalGame);
            cx.notify();
        });
        cx.notify();
    }

    /// Closes the wizard and opens `ActivePopup::AddLocalGame` directly.
    pub fn finish_and_add_local_game(&mut self, cx: &mut Context<Self>) {
        dolphin_components::emit_component_sfx(cx, ComponentSfxEvent::Confirm);
        self.finish_and_add_local_game_silent(cx);
    }

    /// Triggers an asynchronous silent refresh of `LocalRuntimeOverview`.
    pub fn refresh_overview_async(&self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let session = self.session.clone();
        let task = cx
            .background_executor()
            .spawn(async move { backend.get_local_runtime_overview().await });
        cx.spawn(async move |_weak, cx| {
            if let Ok(overview) = task.await {
                session.update(cx, |s, cx| {
                    s.set_local_runtime(overview);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn spawn_overview_action<F>(&self, fut: F, cx: &mut Context<Self>)
    where
        F: std::future::Future<Output = Result<LocalRuntimeOverview, BackendError>>
            + Send
            + 'static,
    {
        let session = self.session.clone();
        let task = cx.background_executor().spawn(fut);
        cx.spawn(async move |_weak, cx| match task.await {
            Ok(overview) => {
                session.update(cx, |s, cx| {
                    s.set_local_runtime(overview);
                    cx.notify();
                });
            }
            Err(err) => {
                session.update(cx, |s, cx| {
                    s.push_toast(err.to_string(), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Installs, updates, or repairs `umu-run`.
    pub fn install_or_update_umu(&self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        self.spawn_overview_action(async move { backend.install_or_update_umu().await }, cx);
    }

    /// Installs or repairs the selected `SteamRtVariant` (`steamrt4` or `steamrt3`).
    pub fn install_or_update_steamrt(&self, variant: SteamRtVariant, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        self.spawn_overview_action(
            async move { backend.install_or_update_steamrt(variant).await },
            cx,
        );
    }

    /// Installs a specific Proton release build.
    pub fn install_proton_release(
        &self,
        variant: ProtonVariant,
        tag: String,
        cx: &mut Context<Self>,
    ) {
        let backend = Arc::clone(&self.backend);
        self.spawn_overview_action(
            async move { backend.install_proton_release(variant, tag).await },
            cx,
        );
    }

    /// Installs or repairs the Anti-Cheat Runtime (`BE + EAC`).
    pub fn install_or_update_anticheat(&self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        self.spawn_overview_action(
            async move { backend.install_or_update_anticheat().await },
            cx,
        );
    }

    /// Uninstalls the Anti-Cheat Runtime (`BE + EAC`).
    pub fn remove_anticheat(&self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        self.spawn_overview_action(async move { backend.remove_anticheat().await }, cx);
    }

    /// Installs or repairs Proton Voice Files (`Piper TTS`).
    pub fn install_or_update_voices(&self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        self.spawn_overview_action(async move { backend.install_or_update_voices().await }, cx);
    }

    /// Uninstalls Proton Voice Files (`Piper TTS`).
    pub fn remove_voices(&self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        self.spawn_overview_action(async move { backend.remove_voices().await }, cx);
    }

    /// Cancels any active local runtime operation.
    pub fn cancel_active_op(&self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let task = cx
            .background_executor()
            .spawn(async move { backend.cancel_local_runtime_operation().await });
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            let _ = weak.update(cx, |this, cx| {
                if let Err(err) = res {
                    this.session.update(cx, |s, cx| {
                        s.push_toast(err.to_string(), true);
                        cx.notify();
                    });
                }
                this.refresh_overview_async(cx);
            });
        })
        .detach();
    }

    fn render_op_banner(
        &self,
        op_state: &LocalRuntimeOpState,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match op_state {
            LocalRuntimeOpState::Idle => None,
            LocalRuntimeOpState::Failed { message } => Some(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .px(t.scale.space_sm())
                    .py(t.scale.space_xs())
                    .rounded(t.radius.md)
                    .bg(t.colors.danger_soft)
                    .border_1()
                    .border_color(t.colors.danger)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(t.typography.xs())
                            .text_color(t.colors.danger)
                            .child(cx.tf("local_runtime.op_failed", &[("message", message)])),
                    )
                    .into_any_element(),
            ),
            LocalRuntimeOpState::Downloading {
                target,
                downloaded_bytes,
                total_bytes,
                message,
            } => {
                let pct = total_bytes
                    .filter(|&tot| tot > 0)
                    .map(|tot| ((*downloaded_bytes as f32) / (tot as f32)).clamp(0.0, 1.0));
                let title = if !message.is_empty() {
                    SharedString::from(message.clone())
                } else {
                    SharedString::from(
                        cx.tf("local_runtime.op_downloading", &[("target", target)]),
                    )
                };
                let pct_label = match (pct, total_bytes.filter(|&tot| tot > 0)) {
                    (Some(p), Some(tot)) => format!(
                        "{:.0}% · {} / {}",
                        p * 100.0,
                        format_bytes_compact(*downloaded_bytes),
                        format_bytes_compact(tot)
                    ),
                    _ => format_bytes_compact(*downloaded_bytes),
                };
                let bar_el = if let Some(p) = pct {
                    div()
                        .w_full()
                        .h(t.scale.pixels(6.0))
                        .rounded(t.radius.full)
                        .bg(t.colors.bg_input)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(p))
                                .rounded(t.radius.full)
                                .bg(t.colors.accent_primary),
                        )
                        .into_any_element()
                } else {
                    render_indeterminate_progress_bar("wizard_dl_indeterminate_anim", t)
                };
                let entity = cx.entity();
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xs())
                        .px(t.scale.space_sm())
                        .py(t.scale.space_sm())
                        .rounded(t.radius.md)
                        .bg(t.colors.bg_surface_elevated)
                        .border_1()
                        .border_color(t.colors.accent_primary)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(t.scale.space_sm())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_primary)
                                        .truncate()
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(t.typography.xs())
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.colors.accent_primary)
                                        .whitespace_nowrap()
                                        .child(pct_label),
                                )
                                .child(
                                    Button::secondary(cx.tr("local_runtime.action_cancel"))
                                        .id("wizard_cancel_op_btn")
                                        .focus_id("wizard_cancel_op_btn")
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Ghost)
                                        .on_activate(move |_, cx| {
                                            entity.update(cx, |m, cx| m.cancel_active_op(cx));
                                        }),
                                ),
                        )
                        .child(bar_el)
                        .into_any_element(),
                )
            }
            LocalRuntimeOpState::Extracting {
                target,
                bytes_done,
                total_bytes,
            } => {
                let entity = cx.entity();
                let (ratio, pct) =
                    crate::global_hud::local_game_settings::extract_progress_ratio_and_pct(
                        *bytes_done,
                        *total_bytes,
                    );
                let label = if *total_bytes > 0 {
                    format!(
                        "{} ({pct}%)",
                        cx.tf("local_runtime.op_extracting", &[("target", target)])
                    )
                } else {
                    cx.tf("local_runtime.op_extracting", &[("target", target)])
                        .to_string()
                };
                let bar_el = if *total_bytes > 0 {
                    div()
                        .w_full()
                        .h(t.scale.pixels(6.0))
                        .rounded_full()
                        .bg(t.colors.bg_surface_hover)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(ratio))
                                .rounded_full()
                                .bg(t.colors.accent_primary),
                        )
                        .into_any_element()
                } else {
                    render_indeterminate_progress_bar("wizard_extract_bar_anim", t)
                };
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xs())
                        .px(t.scale.space_sm())
                        .py(t.scale.space_sm())
                        .rounded(t.radius.md)
                        .bg(t.colors.bg_surface_elevated)
                        .border_1()
                        .border_color(t.colors.accent_primary)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(t.scale.space_sm())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_primary)
                                        .truncate()
                                        .child(label),
                                )
                                .child(
                                    Button::secondary(cx.tr("local_runtime.action_cancel"))
                                        .id("wizard_cancel_extract_btn")
                                        .focus_id("wizard_cancel_extract_btn")
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Ghost)
                                        .on_activate(move |_, cx| {
                                            entity.update(cx, |m, cx| m.cancel_active_op(cx));
                                        }),
                                ),
                        )
                        .child(bar_el)
                        .into_any_element(),
                )
            }
            LocalRuntimeOpState::SettingUpSteamRt { variant, message } => {
                let text = format_steamrt_friendly_phase(*variant, message, cx);
                let entity = cx.entity();
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xs())
                        .px(t.scale.space_sm())
                        .py(t.scale.space_sm())
                        .rounded(t.radius.md)
                        .bg(t.colors.bg_surface_elevated)
                        .border_1()
                        .border_color(t.colors.accent_primary)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(t.scale.space_sm())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_primary)
                                        .truncate()
                                        .child(text),
                                )
                                .child(
                                    Button::secondary(cx.tr("local_runtime.action_cancel"))
                                        .id("wizard_cancel_steamrt_btn")
                                        .focus_id("wizard_cancel_steamrt_btn")
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Ghost)
                                        .on_activate(move |_, cx| {
                                            entity.update(cx, |m, cx| m.cancel_active_op(cx));
                                        }),
                                ),
                        )
                        .child(render_indeterminate_progress_bar("wizard_steamrt_bar_anim", t))
                        .into_any_element(),
                )
            }
        }
    }

    fn render_step_bridge(
        &self,
        status: &LocalRuntimeStatus,
        op_active: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_outdated = status.is_umu_outdated();
        let badge = if !status.umu_installed {
            render_badge(
                cx.tr("local_runtime.badge_not_installed"),
                BadgeKind::Muted,
                t,
            )
        } else if is_outdated {
            render_badge(
                cx.tr("local_runtime.badge_update_available"),
                BadgeKind::Update,
                t,
            )
        } else {
            let label = match status.umu_version.as_deref() {
                Some(ver) if !ver.trim().is_empty() => {
                    format!("{} \u{00b7} {}", cx.tr("local_runtime.badge_up_to_date"), ver)
                }
                _ => cx.tr("local_runtime.badge_up_to_date").to_string(),
            };
            render_badge(label, BadgeKind::Ok, t)
        };

        let mut actions = div().flex().items_center().gap(t.scale.space_xs());
        if !status.umu_installed {
            let entity = cx.entity();
            actions = actions.child(
                Button::primary(cx.tr("local_runtime.action_install"))
                    .id("wizard_umu_install_btn")
                    .focus_id("wizard_umu_install_btn")
                    .size(ButtonSize::Sm)
                    .disabled(op_active || !status.has_python3)
                    .on_activate(move |_, cx| {
                        entity.update(cx, |m, cx| m.install_or_update_umu(cx));
                    }),
            );
        } else if is_outdated {
            let entity_upd = cx.entity();
            let entity_rep = cx.entity();
            actions = actions
                .child(
                    Button::primary(cx.tr("local_runtime.action_update"))
                        .id("wizard_umu_update_btn")
                        .focus_id("wizard_umu_update_btn")
                        .size(ButtonSize::Sm)
                        .disabled(op_active)
                        .on_activate(move |_, cx| {
                            entity_upd.update(cx, |m, cx| m.install_or_update_umu(cx));
                        }),
                )
                .child(
                    Button::secondary(cx.tr("local_runtime.action_repair"))
                        .id("wizard_umu_repair_btn")
                        .focus_id("wizard_umu_repair_btn")
                        .size(ButtonSize::Sm)
                        .disabled(op_active)
                        .on_activate(move |_, cx| {
                            entity_rep.update(cx, |m, cx| m.install_or_update_umu(cx));
                        }),
                );
        } else {
            let entity = cx.entity();
            actions = actions.child(
                Button::secondary(cx.tr("local_runtime.action_repair"))
                    .id("wizard_umu_repair_btn")
                    .focus_id("wizard_umu_repair_btn")
                    .size(ButtonSize::Sm)
                    .disabled(op_active)
                    .on_activate(move |_, cx| {
                        entity.update(cx, |m, cx| m.install_or_update_umu(cx));
                    }),
            );
        }

        let mut container = div().flex().flex_col().gap(t.scale.space_sm()).child(
            div()
                .p(t.scale.space_md())
                .rounded(t.radius.md)
                .bg(t.colors.bg_surface)
                .border_1()
                .border_color(t.colors.border_subtle)
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs())
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(t.scale.space_xs())
                                .child(
                                    div()
                                        .text_size(t.typography.sm())
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.colors.text_primary)
                                        .child(cx.tr("local_runtime.umu_title")),
                                )
                                .child(badge)
                                .when_some(
                                    status.umu_latest_size_bytes.filter(|&s| s > 0),
                                    |el, sz| {
                                        el.child(render_badge(
                                            format_bytes_compact(sz),
                                            BadgeKind::Muted,
                                            t,
                                        ))
                                    },
                                ),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child(cx.tr("local_runtime.umu_desc")),
                        ),
                )
                .child(actions),
        );

        if !status.has_python3 {
            container = container.child(
                div()
                    .px(t.scale.space_sm())
                    .py(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.warning_soft)
                    .border_1()
                    .border_color(t.colors.warning)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.warning)
                    .child(cx.tr("local_runtime.python3_missing_notice")),
            );
        }

        container.into_any_element()
    }

    fn render_step_steamrt(
        &self,
        status: &LocalRuntimeStatus,
        op_active: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rt_card = |variant: SteamRtVariant,
                       installed: bool,
                       download_size: Option<u64>,
                       title: &'static str,
                       desc: &'static str,
                       is_recommended: bool,
                       cx: &mut Context<Self>| {
            let badge = if installed {
                render_badge(
                    cx.tr("local_runtime.badge_up_to_date").to_string(),
                    BadgeKind::Ok,
                    t,
                )
            } else if is_recommended {
                render_badge(cx.tr("local_runtime.badge_recommended"), BadgeKind::Ok, t)
            } else {
                render_badge(cx.tr("local_runtime.badge_optional"), BadgeKind::Muted, t)
            };

            let entity = cx.entity();
            let btn_id = if installed {
                format!("wizard_steamrt_{}_repair_btn", variant.folder_name())
            } else {
                format!("wizard_steamrt_{}_install_btn", variant.folder_name())
            };
            let btn = if installed {
                Button::secondary(cx.tr("local_runtime.action_repair"))
                    .id(SharedString::from(btn_id.clone()))
                    .focus_id(btn_id)
                    .size(ButtonSize::Sm)
                    .disabled(op_active)
                    .on_activate(move |_, cx| {
                        entity.update(cx, |m, cx| m.install_or_update_steamrt(variant, cx));
                    })
            } else if is_recommended {
                Button::primary(cx.tr("local_runtime.action_install"))
                    .id(SharedString::from(btn_id.clone()))
                    .focus_id(btn_id)
                    .size(ButtonSize::Sm)
                    .disabled(op_active)
                    .on_activate(move |_, cx| {
                        entity.update(cx, |m, cx| m.install_or_update_steamrt(variant, cx));
                    })
            } else {
                Button::secondary(cx.tr("local_runtime.action_install"))
                    .id(SharedString::from(btn_id.clone()))
                    .focus_id(btn_id)
                    .size(ButtonSize::Sm)
                    .disabled(op_active)
                    .on_activate(move |_, cx| {
                        entity.update(cx, |m, cx| m.install_or_update_steamrt(variant, cx));
                    })
            };

            div()
                .p(t.scale.space_md())
                .rounded(t.radius.md)
                .bg(t.colors.bg_surface)
                .border_1()
                .border_color(if installed {
                    t.colors.success
                } else {
                    t.colors.border_subtle
                })
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs())
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(t.scale.space_xs())
                                .child(
                                    div()
                                        .text_size(t.typography.sm())
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.colors.text_primary)
                                        .child(title),
                                )
                                .child(badge)
                                .when_some(download_size.filter(|&s| s > 0), |el, sz| {
                                    el.child(render_badge(
                                        format_bytes_compact(sz),
                                        BadgeKind::Muted,
                                        t,
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child(desc),
                        ),
                )
                .child(btn)
        };

        let rt4 = rt_card(
            SteamRtVariant::SteamRt4,
            status.steamrt4_installed,
            status.steamrt4_download_size_bytes,
            cx.tr("local_runtime.steamrt4_label"),
            cx.tr("local_runtime.steamrt4_desc"),
            true,
            cx,
        );
        let rt3 = rt_card(
            SteamRtVariant::SteamRt3,
            status.steamrt3_installed,
            status.steamrt3_download_size_bytes,
            cx.tr("local_runtime.steamrt3_label"),
            cx.tr("local_runtime.steamrt3_desc"),
            false,
            cx,
        );

        div()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(rt4)
            .child(rt3)
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("local_runtime.wizard_steamrt_hint")),
            )
            .into_any_element()
    }

    fn render_step_proton(
        &self,
        overview: &LocalRuntimeOverview,
        op_active: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Full-width segmented 4-variant tabs (ZERO Refresh buttons and ZERO cooldown text).
        let mut tabs = div()
            .flex()
            .w_full()
            .gap(t.scale.pixels(4.0))
            .p(t.scale.pixels(4.0))
            .rounded(t.radius.md)
            .bg(t.colors.bg_input)
            .border_1()
            .border_color(t.colors.border_subtle);

        for variant in ProtonVariant::ALL {
            let active = variant == self.selected_proton_variant;
            let entity = cx.entity();
            let tab_el = div().flex_1().min_w_0().child(
                TabItem::new(
                    format!("wizard_proton_tab_{}", variant.slug()),
                    proton_tab_label(variant, cx),
                )
                .full_width(true)
                .active(active)
                .activation_mode(TabActivationMode::ImmediateOnFocus)
                .sfx(ComponentSfxEvent::Move)
                .on_select(move |_, cx| {
                    entity.update(cx, |m, cx| m.select_proton_variant_silent(variant, cx));
                }),
            );
            tabs = tabs.child(tab_el);
        }
        let tabs_group = FocusGroup::new("wizard.proton_tabs", tabs)
            .spillover(
                FocusDirection::Up,
                "wizard.stepper",
                SpilloverPolicy::LastFocusedOrNearest,
            )
            .spillover(
                FocusDirection::Down,
                "wizard.proton_list",
                SpilloverPolicy::LastFocusedOrNearest,
            );

        let entries = overview
            .releases
            .get(&self.selected_proton_variant)
            .map(|cat| visible_proton_releases(&cat.entries))
            .unwrap_or(&[]);

        let mut list = FocusScrollArea::new(
            "wizard_proton_scroll_list",
            self.proton_scroll_handle.clone(),
        )
        .w_full()
        .max_h(t.scale.pixels(280.0))
        .flex()
            .flex_col()
            .gap(t.scale.space_xs())
            .pr(t.scale.pixels(4.0));

        if entries.is_empty() {
            list = list.child(
                div()
                    .p(t.scale.space_md())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("common.loading_ellipsis")),
            );
        } else {
            for (idx, release) in entries.iter().enumerate() {
                let rank = idx + 1;
                let is_latest = rank == 1;
                let installed = is_release_installed(
                    release,
                    self.selected_proton_variant,
                    &overview.status,
                );
                let display_name = if !release.display_name.trim().is_empty() {
                    release.display_name.clone()
                } else {
                    self.selected_proton_variant
                        .tag_to_display(&release.tag_name)
                };
                let size_label = if release.size_bytes > 0 {
                    format_bytes_compact(release.size_bytes)
                } else {
                    String::new()
                };

                let right_el: AnyElement = if installed {
                    render_badge(
                        cx.tr("local_runtime.action_installed").to_string(),
                        BadgeKind::Ok,
                        t,
                    )
                } else {
                    let entity = cx.entity();
                    let variant = self.selected_proton_variant;
                    let tag = release.tag_name.clone();
                    let btn_id = format!("wizard_proton_install_{}_{}", variant.slug(), tag);
                    Button::primary(cx.tr("local_runtime.action_install"))
                        .id(SharedString::from(btn_id.clone()))
                        .focus_id(btn_id)
                        .size(ButtonSize::Sm)
                        .disabled(op_active)
                        .on_activate(move |_, cx| {
                            entity.update(cx, |m, cx| {
                                m.install_proton_release(variant, tag.clone(), cx);
                            });
                        })
                        .into_any_element()
                };

                let rank_badge = div()
                    .w(t.scale.pixels(22.0))
                    .h(t.scale.pixels(22.0))
                    .rounded(t.radius.sm)
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(if is_latest {
                        t.colors.accent_soft
                    } else {
                        t.colors.bg_surface_elevated
                    })
                    .border_1()
                    .border_color(if is_latest {
                        t.colors.accent_primary
                    } else {
                        t.colors.border_subtle
                    })
                    .text_size(t.typography.xs())
                    .font_weight(FontWeight::BOLD)
                    .text_color(if is_latest {
                        t.colors.accent_primary
                    } else {
                        t.colors.text_secondary
                    })
                    .child(rank.to_string());

                let row_el = div()
                    .id(SharedString::from(format!(
                        "wizard_proton_row_{}_{}",
                        self.selected_proton_variant.slug(),
                        release.tag_name
                    )))
                    .w_full()
                    .flex_shrink_0()
                    .px(t.scale.space_sm())
                    .py(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_input)
                    .border_1()
                    .border_color(if installed {
                        t.colors.success
                    } else {
                        t.colors.border_subtle
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(t.scale.space_xs())
                            .flex_1()
                            .min_w_0()
                            .child(rank_badge)
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(t.scale.space_xs())
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.colors.text_primary)
                                            .truncate()
                                            .child(display_name),
                                    )
                                    .when(is_latest, |el| {
                                        el.child(render_badge(
                                            cx.tr("local_runtime.badge_latest"),
                                            BadgeKind::Ok,
                                            t,
                                        ))
                                    })
                                    .when(!size_label.is_empty(), |el| {
                                        el.child(render_badge(size_label, BadgeKind::Muted, t))
                                    }),
                            ),
                    )
                    .child(right_el);
                list = list.child(row_el);
            }
        }
        let list_group = FocusGroup::new("wizard.proton_list", list)
            .scroll_handle(self.proton_scroll_handle.clone())
            .spillover(
                FocusDirection::Up,
                "wizard.proton_tabs",
                SpilloverPolicy::LastFocusedOrNearest,
            )
            .spillover(
                FocusDirection::Down,
                "wizard.footer",
                SpilloverPolicy::LastFocusedOrNearest,
            );

        div()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(tabs_group)
            .child(list_group)
            .child(
                div()
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("local_runtime.wizard_proton_hint")),
            )
            .into_any_element()
    }

    fn render_step_addons(
        &self,
        status: &LocalRuntimeStatus,
        op_active: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let addon_card = |id_prefix: &'static str,
                          title: &'static str,
                          desc: &'static str,
                          installed: bool,
                          on_install: AddonActionCallback,
                          on_remove: AddonActionCallback,
                          cx: &mut Context<Self>| {
            let badge = if installed {
                render_badge(
                    cx.tr("local_runtime.badge_up_to_date").to_string(),
                    BadgeKind::Ok,
                    t,
                )
            } else {
                render_badge(cx.tr("local_runtime.badge_optional"), BadgeKind::Muted, t)
            };

            let mut btns = div().flex().items_center().gap(t.scale.space_xs());
            if installed {
                let e_rep = cx.entity();
                let e_rem = cx.entity();
                let on_install = std::rc::Rc::new(on_install);
                let on_remove = std::rc::Rc::new(on_remove);
                let rep_id = format!("{id_prefix}_repair_btn");
                let rem_id = format!("{id_prefix}_uninstall_btn");
                btns = btns
                    .child(
                        Button::secondary(cx.tr("local_runtime.action_repair"))
                            .id(SharedString::from(rep_id.clone()))
                            .focus_id(rep_id)
                            .size(ButtonSize::Sm)
                            .disabled(op_active)
                            .on_activate(move |_, cx| {
                                e_rep.update(cx, |m, cx| on_install(m, cx));
                            }),
                    )
                    .child(
                        Button::secondary(cx.tr("local_runtime.action_uninstall"))
                            .id(SharedString::from(rem_id.clone()))
                            .focus_id(rem_id)
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Danger)
                            .disabled(op_active)
                            .on_activate(move |_, cx| {
                                e_rem.update(cx, |m, cx| on_remove(m, cx));
                            }),
                    );
            } else {
                let e_inst = cx.entity();
                let inst_id = format!("{id_prefix}_install_btn");
                btns = btns.child(
                    Button::primary(cx.tr("local_runtime.action_install"))
                        .id(SharedString::from(inst_id.clone()))
                        .focus_id(inst_id)
                        .size(ButtonSize::Sm)
                        .disabled(op_active)
                        .on_activate(move |_, cx| {
                            e_inst.update(cx, |m, cx| on_install(m, cx));
                        }),
                );
            }

            div()
                .p(t.scale.space_md())
                .rounded(t.radius.md)
                .bg(t.colors.bg_surface)
                .border_1()
                .border_color(if installed {
                    t.colors.success
                } else {
                    t.colors.border_subtle
                })
                .flex()
                .items_center()
                .justify_between()
                .gap(t.scale.space_md())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.scale.space_xxs())
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(t.scale.space_xs())
                                .child(
                                    div()
                                        .text_size(t.typography.sm())
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.colors.text_primary)
                                        .child(title),
                                )
                                .child(badge),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_secondary)
                                .child(desc),
                        ),
                )
                .child(btns)
        };

        let ac_card = addon_card(
            "wizard_anticheat",
            cx.tr("local_runtime.anticheat_title"),
            cx.tr("local_runtime.anticheat_desc"),
            status.anticheat_installed,
            Box::new(|m, cx| m.install_or_update_anticheat(cx)),
            Box::new(|m, cx| m.remove_anticheat(cx)),
            cx,
        );
        let voices_card = addon_card(
            "wizard_voices",
            cx.tr("local_runtime.voices_title"),
            cx.tr("local_runtime.voices_desc"),
            status.voices_installed,
            Box::new(|m, cx| m.install_or_update_voices(cx)),
            Box::new(|m, cx| m.remove_voices(cx)),
            cx,
        );

        div()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(ac_card)
            .child(voices_card)
            .into_any_element()
    }
}

impl Focusable for LocalRuntimeRequiredModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for LocalRuntimeRequiredModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *cx.tokens();
        let overview = self.session.read(cx).local_runtime.clone();
        let status = &overview.status;
        let op_active = is_op_active(&overview.op_state);
        let can_advance = can_advance_from(self.active_step, status);
        let default_node = self.default_focus_node_for_step(status);

        let mut stepper = div().flex().w_full().gap(t.scale.space_xs());
        for step in WizardStep::ALL {
            let is_active = self.active_step == step;
            let is_done = is_step_complete(step, status);
            let unlocked = is_step_unlocked(step, status);
            let entity = cx.entity();
            let item = div().flex_1().min_w_0().child(
                TabItem::new(format!("wizard_step_{}", step.index()), step_title(step, cx))
                    .full_width(true)
                    .active(is_active)
                    .disabled(!unlocked && !is_active)
                    .activation_mode(TabActivationMode::ConfirmToActivate)
                    .sfx(ComponentSfxEvent::Move)
                    .badge(if is_done {
                        Some(SharedString::from("\u{2713}"))
                    } else {
                        None
                    })
                    .on_select(move |_, cx| {
                        entity.update(cx, |m, cx| {
                            m.set_step_silent(step, cx);
                        });
                    }),
            );
            stepper = stepper.child(item);
        }
        let stepper_down_target = if self.active_step == WizardStep::Proton {
            "wizard.proton_tabs"
        } else {
            "wizard.body"
        };
        let footer_up_target = if self.active_step == WizardStep::Proton {
            "wizard.proton_list"
        } else {
            "wizard.body"
        };
        let stepper_group = FocusGroup::new("wizard.stepper", stepper).spillover(
            FocusDirection::Down,
            stepper_down_target,
            SpilloverPolicy::LastFocusedOrNearest,
        );

        // Active step body
        let step_body: AnyElement = match self.active_step {
            WizardStep::Bridge => FocusGroup::new(
                "wizard.body",
                self.render_step_bridge(status, op_active, &t, cx),
            )
            .spillover(
                FocusDirection::Up,
                "wizard.stepper",
                SpilloverPolicy::LastFocusedOrNearest,
            )
            .spillover(
                FocusDirection::Down,
                "wizard.footer",
                SpilloverPolicy::LastFocusedOrNearest,
            )
            .into_any_element(),
            WizardStep::SteamRt => FocusGroup::new(
                "wizard.body",
                self.render_step_steamrt(status, op_active, &t, cx),
            )
            .spillover(
                FocusDirection::Up,
                "wizard.stepper",
                SpilloverPolicy::LastFocusedOrNearest,
            )
            .spillover(
                FocusDirection::Down,
                "wizard.footer",
                SpilloverPolicy::LastFocusedOrNearest,
            )
            .into_any_element(),
            WizardStep::Proton => self.render_step_proton(&overview, op_active, &t, cx).into_any_element(),
            WizardStep::Addons => FocusGroup::new(
                "wizard.body",
                self.render_step_addons(status, op_active, &t, cx),
            )
            .spillover(
                FocusDirection::Up,
                "wizard.stepper",
                SpilloverPolicy::LastFocusedOrNearest,
            )
            .spillover(
                FocusDirection::Down,
                "wizard.footer",
                SpilloverPolicy::LastFocusedOrNearest,
            )
            .into_any_element(),
        };

        let op_banner = self.render_op_banner(&overview.op_state, &t, cx);

        // Footer buttons
        let left_label = match self.active_step {
            WizardStep::Bridge => SharedString::from(cx.tr("local_runtime.action_cancel")),
            _ => SharedString::from(format!("\u{2190} {}", cx.tr("local_runtime.action_back"))),
        };
        let right_label = match self.active_step {
            WizardStep::Addons => {
                if self.is_primary_finish_label(cx) {
                    SharedString::from(format!(
                        "{} \u{2192}",
                        cx.tr("local_runtime.action_finish_and_add")
                    ))
                } else {
                    SharedString::from(format!(
                        "{} \u{2192}",
                        cx.tr("local_runtime.action_skip_and_add")
                    ))
                }
            }
            _ => SharedString::from(format!("{} \u{2192}", cx.tr("local_runtime.action_next"))),
        };

        let entity_back = cx.entity();
        let left_btn = Button::secondary(left_label)
            .id("wizard_footer_back_btn")
            .focus_id("wizard_footer_back_btn")
            .size(ButtonSize::Md)
            .tone(ButtonTone::Ghost)
            .sfx(Some(ComponentSfxEvent::Back))
            .on_activate(move |_, cx| {
                entity_back.update(cx, |m, cx| {
                    if !m.prev_step_silent(cx) {
                        m.cancel_silent(cx);
                    }
                });
            });

        let entity_next = cx.entity();
        let right_btn = Button::primary(right_label)
            .id("wizard_footer_next_btn")
            .focus_id("wizard_footer_next_btn")
            .size(ButtonSize::Md)
            .disabled(!can_advance)
            .sfx(Some(ComponentSfxEvent::Confirm))
            .on_activate(move |_, cx| {
                entity_next.update(cx, |m, cx| {
                    m.next_step_silent(cx);
                });
            });

        let close_entity = cx.entity();
        let backdrop_entity = cx.entity();
        let dismiss_entity = cx.entity();
        let cycle_entity = cx.entity();
        let viewport = window.viewport_size();
        let margin = t.scale.pixels(32.0);
        let max_modal_h = (viewport.height - margin).max(t.scale.pixels(240.0));
        let modal_w = (viewport.width - margin)
            .min(t.scale.pixels(720.0))
            .max(t.scale.pixels(320.0));

        let root = div()
            .id("local_runtime_required_backdrop")
            .track_focus(&self.focus_handle)
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.colors.bg_overlay_dim)
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                backdrop_entity.update(cx, |m, cx| m.cancel(cx));
            })
            .child(
                div()
                    .id("local_runtime_required_frame")
                    .w(modal_w)
                    .max_w(t.scale.pixels(760.0))
                    .max_h(max_modal_h)
                    .rounded(t.radius.lg)
                    .bg(t.colors.bg_modal)
                    .border_1()
                    .border_color(t.colors.border_strong)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(t.scale.space_sm())
                            .px(t.scale.space_lg())
                            .py(t.scale.space_md())
                            .bg(t.colors.bg_surface)
                            .border_b_1()
                            .border_color(t.colors.border_subtle)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(t.scale.space_sm())
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(t.scale.pixels(1.0))
                                            .child(
                                                div()
                                                    .font_family(t.typography.font_sans)
                                                    .text_size(t.typography.lg())
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(t.colors.text_primary)
                                                    .child(cx.tr("local_runtime.wizard_title")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(t.typography.xs())
                                                    .text_color(t.colors.text_secondary)
                                                    .child(cx.tr("local_runtime.wizard_subtitle")),
                                            ),
                                    ),
                            )
                            .child(
                                Button::secondary("\u{2715}")
                                    .id("wizard_close_btn")
                                    .focus_id("wizard_close_btn")
                                    .size(ButtonSize::Sm)
                                    .tone(ButtonTone::Ghost)
                                    .sfx(Some(ComponentSfxEvent::Back))
                                    .on_activate(move |_, cx| {
                                        close_entity.update(cx, |m, cx| m.cancel_silent(cx));
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .p(t.scale.space_lg())
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_md())
                            .child(stepper_group.into_any_element())
                            .child(
                                FocusScrollArea::new(
                                    "wizard_step_scroll_body",
                                    self.body_scroll_handle.clone(),
                                )
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .gap(t.scale.space_md())
                                .child(step_body),
                            )
                            .when_some(op_banner, |el, banner| {
                                el.child(div().flex_shrink_0().child(banner))
                            })
                            .child(
                                FocusGroup::new(
                                    "wizard.footer",
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .pt(t.scale.space_sm())
                                        .border_t_1()
                                        .border_color(t.colors.border_subtle)
                                        .child(left_btn)
                                        .child(right_btn),
                                )
                                .spillover(
                                    FocusDirection::Up,
                                    footer_up_target,
                                    SpilloverPolicy::LastFocusedOrNearest,
                                ),
                            ),
                    ),
            );

        FocusScope::new(LOCAL_RUNTIME_REQUIRED_SCOPE_ID, ScopeLayer::Modal, root)
            .default_node(default_node)
            .on_cycle_tab(move |delta, _, cx| {
                cycle_entity.update(cx, |m, cx| {
                    if delta < 0 {
                        let _ = m.prev_step_silent(cx);
                    } else if let Some(next) = m.active_step.next() {
                        let _ = m.set_step_silent(next, cx);
                    }
                });
            })
            .on_dismiss(move |_, cx| {
                dismiss_entity.update(cx, |m, cx| {
                    if !m.prev_step_silent(cx) {
                        m.cancel_silent(cx);
                    }
                });
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    use dolphin_components::focus::{
        FocusCommand, FocusDirection, FocusEngine, FocusInputMode, FocusScopeId, init_focus_engine,
    };
    use dolphin_components::{ComponentSfxEvent, ComponentSfxSink};
    use gpui::{AppContext, Bounds, QuitMode, WindowBounds, WindowOptions, size};

    #[test]
    fn local_runtime_required_variant_tabs_and_install_actions_navigate_via_focus_engine() {
        let sfx_events = Arc::new(Mutex::new(Vec::<ComponentSfxEvent>::new()));
        let sfx_log = Arc::clone(&sfx_events);
        gpui_platform::headless()
            .with_quit_mode(QuitMode::Explicit)
            .run(move |cx| {
                let sfx_events = Arc::clone(&sfx_events);
                cx.spawn(async move |cx| {
                    let (win, nav, modal) = cx.update(|cx| {
                        let t = DesignTokens::default();
                        cx.set_global(t);
                        init_focus_engine(cx);
                        let sink_log = Arc::clone(&sfx_log);
                        cx.set_global(ComponentSfxSink(Arc::new(move |ev| {
                            sink_log.lock().unwrap().push(ev);
                        })));
                        let backend = crate::global_hud::settings_panel::test_mock_backend();
                        let nav = cx.new(|_| {
                            let mut n = NavigationEntity::default();
                            n.open_popup(ActivePopup::LocalRuntimeRequired);
                            n
                        });
                        let mut overview = LocalRuntimeOverview::default();
                        overview.status.umu_installed = true;
                        overview.status.steamrt4_installed = true;
                        overview.releases.insert(
                            ProtonVariant::Ge,
                            dolphin_domain::ReleaseCatalogState {
                                entries: vec![RemoteReleaseInfo {
                                    tag_name: "GE-Proton9-20".into(),
                                    display_name: "GE-Proton 9-20".into(),
                                    asset_name: "GE-Proton9-20.tar.gz".into(),
                                    download_url: "https://example.invalid/ge.tar.gz".into(),
                                    size_bytes: 400_000_000,
                                    published_at: "2026-01-01T00:00:00Z".into(),
                                }],
                                ..Default::default()
                            },
                        );
                        let session = cx.new(|_| {
                            let mut s = SessionEntity::new();
                            s.set_local_runtime(overview);
                            s
                        });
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
                                        let mut m = LocalRuntimeRequiredModal::new(
                                            backend, nav_w, session, cx,
                                        );
                                        m.active_step = WizardStep::Proton;
                                        m
                                    })
                                },
                            )
                            .expect("open LocalRuntimeRequiredModal window");
                        let modal = win.entity(cx).expect("wizard entity");
                        (win, nav, modal)
                    });
                    let any_win: gpui::AnyWindowHandle = win.into();

                    cx.update(|cx| {
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = win.draw(cx);
                        });
                        let scope = FocusScopeId::from("local_runtime_required");
                        assert_eq!(cx.global::<FocusEngine>().top_scope_id(), Some(&scope));
                        assert_eq!(
                            cx.global::<FocusEngine>().active_node(&scope).map(|n| n.as_str()),
                            Some("wizard_proton_tab_ge")
                        );
                    });

                    // Right switches Proton variant tab immediately to CachyOS with Move SFX.
                    cx.update(|cx| {
                        sfx_events.lock().unwrap().clear();
                        let _ = cx.update_window(any_win, |_, win, cx| {
                            let _ = FocusEngine::dispatch_command(
                                FocusCommand::Navigate(FocusDirection::Right),
                                FocusInputMode::Gamepad,
                                win,
                                cx,
                            );
                        });
                    });
                    cx.update(|cx| {
                        assert_eq!(
                            modal.read(cx).selected_proton_variant(),
                            ProtonVariant::CachyOs
                        );
                        assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Move]);
                    });

                    // Back steps back from Proton -> SteamRt (single Back SFX) rather than closing modal immediately.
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
                        assert_eq!(modal.read(cx).active_step(), WizardStep::SteamRt);
                        assert_eq!(nav.read(cx).popup, ActivePopup::LocalRuntimeRequired);
                        assert_eq!(*sfx_events.lock().unwrap(), vec![ComponentSfxEvent::Back]);
                        cx.quit();
                    });
                })
                .detach();
            });
    }
}
