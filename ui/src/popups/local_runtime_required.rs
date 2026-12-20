//! 4-step first-time Setup Wizard modal shown when the user tries to add a local game
//! before the isolated local runtime (`python3`, `umu-run`, `SteamRT`, `>=1 Proton`) is ready.

use std::sync::Arc;
use std::time::Duration;

use dolphin_app_state::format_bytes_compact;
use dolphin_backend_api::LauncherBackend;
use dolphin_components::button::{Button, ButtonSize, ButtonTone};
use dolphin_components::tokens::{DesignTokens, ThemeExt};
use dolphin_components::{ActiveLocale, LocaleExt};
use dolphin_domain::{
    ActivePopup, BackendError, LocalRuntimeOpState, LocalRuntimeOverview, LocalRuntimeStatus,
    ProtonVariant, RemoteReleaseInfo, SteamRtVariant,
};
use dolphin_gamepad::{Direction, GamepadCommand};
use dolphin_ui_sfx::UiSfxKind;
use gpui::prelude::FluentBuilder;
use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, relative,
};

use super::{cycle_modal_focus, focusable_button};
use crate::entities::{NavigationEntity, SessionEntity};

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

fn render_indeterminate_progress_bar(id: &'static str, t: &DesignTokens) -> AnyElement {
    div()
        .w_full()
        .h(t.scale.pixels(6.0))
        .rounded(t.radius.full)
        .bg(t.colors.bg_input)
        .overflow_hidden()
        .relative()
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(relative(0.38))
                .rounded(t.radius.full)
                .bg(t.colors.accent_primary)
                .with_animation(
                    id,
                    Animation::new(Duration::from_millis(1400)).repeat(),
                    |el, delta| el.left(relative(-0.38 + delta * 1.38)),
                ),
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

fn step_subtitle(step: WizardStep, cx: &App) -> &'static str {
    match step {
        WizardStep::Bridge => cx.tr("local_runtime.wizard_step_bridge_sub"),
        WizardStep::SteamRt => cx.tr("local_runtime.wizard_step_steamrt_sub"),
        WizardStep::Proton => cx.tr("local_runtime.wizard_step_proton_sub"),
        WizardStep::Addons => cx.tr("local_runtime.wizard_step_addons_sub"),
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

/// 4-step first-time setup wizard modal for Local Game Runtime.
pub struct LocalRuntimeRequiredModal {
    backend: Arc<dyn LauncherBackend>,
    navigation: Entity<NavigationEntity>,
    session: Entity<SessionEntity>,
    active_step: WizardStep,
    selected_proton_variant: ProtonVariant,
    was_open: bool,
    focus_handle: FocusHandle,
    back_button_focus: FocusHandle,
    primary_button_focus: FocusHandle,
    focused_button_idx: Option<usize>,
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
            back_button_focus: cx.focus_handle(),
            primary_button_focus: cx.focus_handle(),
            focused_button_idx: None,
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

    /// Moves to `step` if it is unlocked or the runtime is already ready.
    pub fn set_step(&mut self, step: WizardStep, cx: &mut Context<Self>) -> bool {
        let status = &self.session.read(cx).local_runtime.status;
        if !is_step_unlocked(step, status) {
            return false;
        }
        if self.active_step != step {
            crate::play_ui_sfx(cx, UiSfxKind::Move);
            self.active_step = step;
            cx.notify();
        }
        true
    }

    /// Navigates one step backward inside the wizard.
    pub fn prev_step(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(prev) = self.active_step.prev() {
            crate::play_ui_sfx(cx, UiSfxKind::Back);
            self.active_step = prev;
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Advances to the next step if allowed; on Step 4 finishes straight into `AddLocalGame`.
    pub fn next_step(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.can_advance(cx) {
            return false;
        }
        if let Some(next) = self.active_step.next() {
            crate::play_ui_sfx(cx, UiSfxKind::Confirm);
            self.active_step = next;
            cx.notify();
            true
        } else {
            self.finish_and_add_local_game(cx);
            true
        }
    }

    /// Switches the active Proton variant tab in Step 3.
    pub fn select_proton_variant(&mut self, variant: ProtonVariant, cx: &mut Context<Self>) {
        if self.selected_proton_variant != variant {
            crate::play_ui_sfx(cx, UiSfxKind::Move);
            self.selected_proton_variant = variant;
            cx.notify();
        }
    }

    /// Moves initial focus to the primary forward button.
    pub fn focus_initial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.primary_button_focus.focus(window, cx);
        self.focused_button_idx = Some(1);
        cx.notify();
    }

    /// Dismisses the wizard without opening `AddLocalGame`.
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        crate::play_ui_sfx(cx, UiSfxKind::Back);
        self.navigation.update(cx, |nav, cx| {
            nav.close_popup();
            cx.notify();
        });
        cx.notify();
    }

    /// Closes the wizard and opens `ActivePopup::AddLocalGame` directly.
    pub fn finish_and_add_local_game(&mut self, cx: &mut Context<Self>) {
        crate::play_ui_sfx(cx, UiSfxKind::Confirm);
        self.navigation.update(cx, |nav, cx| {
            nav.open_popup(ActivePopup::AddLocalGame);
            cx.notify();
        });
        cx.notify();
    }

    /// Cycles focus between the footer secondary (`Cancel`/`Back`) and primary (`Next`/`Skip`/`Finish`) buttons.
    pub fn cycle_focus(&mut self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let handles = [
            self.back_button_focus.clone(),
            self.primary_button_focus.clone(),
        ];
        cycle_modal_focus(&mut self.focused_button_idx, &handles, reverse, window, cx);
        cx.notify();
    }

    /// Handles gamepad commands while the wizard modal is active.
    pub fn handle_gamepad_command(
        &mut self,
        cmd: GamepadCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.navigation.read(cx).popup != ActivePopup::LocalRuntimeRequired {
            return false;
        }
        match cmd {
            GamepadCommand::Navigate(Direction::Left | Direction::Up) => {
                crate::play_ui_sfx(cx, UiSfxKind::Move);
                self.cycle_focus(true, window, cx);
                true
            }
            GamepadCommand::Navigate(Direction::Right | Direction::Down) => {
                crate::play_ui_sfx(cx, UiSfxKind::Move);
                self.cycle_focus(false, window, cx);
                true
            }
            GamepadCommand::PrevTab => {
                self.prev_step(cx);
                true
            }
            GamepadCommand::NextTab => {
                if let Some(next) = self.active_step.next() {
                    self.set_step(next, cx);
                }
                true
            }
            GamepadCommand::Back => {
                if !self.prev_step(cx) {
                    self.cancel(cx);
                }
                true
            }
            GamepadCommand::Confirm => {
                if self.focused_button_idx == Some(0) {
                    if !self.prev_step(cx) {
                        self.cancel(cx);
                    }
                } else {
                    self.next_step(cx);
                }
                true
            }
            _ => true,
        }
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
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Ghost)
                                        .on_click(move |_, _, cx| {
                                            entity.update(cx, |m, cx| m.cancel_active_op(cx));
                                        }),
                                ),
                        )
                        .child(bar_el)
                        .into_any_element(),
                )
            }
            LocalRuntimeOpState::Extracting { target } => {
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
                                        .child(
                                            cx.tf("local_runtime.op_extracting", &[("target", target)]),
                                        ),
                                )
                                .child(
                                    Button::secondary(cx.tr("local_runtime.action_cancel"))
                                        .id("wizard_cancel_extract_btn")
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Ghost)
                                        .on_click(move |_, _, cx| {
                                            entity.update(cx, |m, cx| m.cancel_active_op(cx));
                                        }),
                                ),
                        )
                        .child(render_indeterminate_progress_bar("wizard_extract_bar_anim", t))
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
                                        .size(ButtonSize::Sm)
                                        .tone(ButtonTone::Ghost)
                                        .on_click(move |_, _, cx| {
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
                    .size(ButtonSize::Sm)
                    .disabled(op_active || !status.has_python3)
                    .on_click(move |_, _, cx| {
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
                        .size(ButtonSize::Sm)
                        .disabled(op_active)
                        .on_click(move |_, _, cx| {
                            entity_upd.update(cx, |m, cx| m.install_or_update_umu(cx));
                        }),
                )
                .child(
                    Button::secondary(cx.tr("local_runtime.action_repair"))
                        .id("wizard_umu_repair_btn")
                        .size(ButtonSize::Sm)
                        .disabled(op_active)
                        .on_click(move |_, _, cx| {
                            entity_rep.update(cx, |m, cx| m.install_or_update_umu(cx));
                        }),
                );
        } else {
            let entity = cx.entity();
            actions = actions.child(
                Button::secondary(cx.tr("local_runtime.action_repair"))
                    .id("wizard_umu_repair_btn")
                    .size(ButtonSize::Sm)
                    .disabled(op_active)
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |m, cx| m.install_or_update_umu(cx));
                    }),
            );
        }

        let py_indicator = if status.has_python3 {
            ("\u{2713}", t.colors.success)
        } else {
            ("\u{2022}", t.colors.danger)
        };
        let runtime_dir_display = if status.runtime_dir.trim().is_empty() {
            "-".to_string()
        } else {
            status.runtime_dir.clone()
        };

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
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(t.scale.space_sm())
                                .pt(t.scale.pixels(4.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(t.scale.pixels(4.0))
                                        .text_size(t.typography.xs())
                                        .child(
                                            div()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(py_indicator.1)
                                                .child(py_indicator.0),
                                        )
                                        .child(
                                            div()
                                                .text_color(t.colors.text_secondary)
                                                .child(cx.tr("local_runtime.req_python3")),
                                        ),
                                )
                                .child(
                                    div()
                                        .max_w_full()
                                        .px(t.scale.space_xs())
                                        .py(t.scale.pixels(2.0))
                                        .rounded(t.radius.xs)
                                        .bg(t.colors.bg_input)
                                        .border_1()
                                        .border_color(t.colors.border_subtle)
                                        .font_family("monospace")
                                        .text_size(t.typography.xs())
                                        .text_color(t.colors.text_secondary)
                                        .truncate()
                                        .child(runtime_dir_display),
                                ),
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
            let btn = if installed {
                Button::secondary(cx.tr("local_runtime.action_repair"))
                    .id(SharedString::from(format!(
                        "wizard_steamrt_{}_repair_btn",
                        variant.folder_name()
                    )))
                    .size(ButtonSize::Sm)
                    .disabled(op_active)
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |m, cx| m.install_or_update_steamrt(variant, cx));
                    })
            } else if is_recommended {
                Button::primary(cx.tr("local_runtime.action_install"))
                    .id(SharedString::from(format!(
                        "wizard_steamrt_{}_install_btn",
                        variant.folder_name()
                    )))
                    .size(ButtonSize::Sm)
                    .disabled(op_active)
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |m, cx| m.install_or_update_steamrt(variant, cx));
                    })
            } else {
                Button::secondary(cx.tr("local_runtime.action_install"))
                    .id(SharedString::from(format!(
                        "wizard_steamrt_{}_install_btn",
                        variant.folder_name()
                    )))
                    .size(ButtonSize::Sm)
                    .disabled(op_active)
                    .on_click(move |_, _, cx| {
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
            tabs = tabs.child(
                div()
                    .id(SharedString::from(format!(
                        "wizard_proton_tab_{}",
                        variant.slug()
                    )))
                    .flex_1()
                    .min_w_0()
                    .py(t.scale.pixels(6.0))
                    .px(t.scale.space_xs())
                    .rounded(t.radius.sm)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(if active {
                        t.colors.bg_surface_elevated
                    } else {
                        t.colors.transparent
                    })
                    .border_1()
                    .border_color(if active {
                        t.colors.accent_primary
                    } else {
                        t.colors.transparent
                    })
                    .text_size(t.typography.xs())
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active {
                        t.colors.text_primary
                    } else {
                        t.colors.text_secondary
                    })
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |m, cx| m.select_proton_variant(variant, cx));
                    })
                    .child(proton_tab_label(variant, cx)),
            );
        }

        let entries = overview
            .releases
            .get(&self.selected_proton_variant)
            .map(|cat| visible_proton_releases(&cat.entries))
            .unwrap_or(&[]);

        let mut grid = div().flex().flex_col().gap(t.scale.space_xs());
        if entries.is_empty() {
            grid = grid.child(
                div()
                    .p(t.scale.space_md())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface)
                    .border_1()
                    .border_color(t.colors.border_subtle)
                    .text_size(t.typography.xs())
                    .text_color(t.colors.text_muted)
                    .child(cx.tr("local_runtime.wizard_proton_hint")),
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
                    Button::primary(cx.tr("local_runtime.action_install"))
                        .id(SharedString::from(format!(
                            "wizard_proton_install_{}_{}",
                            variant.slug(),
                            release.tag_name
                        )))
                        .size(ButtonSize::Sm)
                        .disabled(op_active)
                        .on_click(move |_, _, cx| {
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

                grid = grid.child(
                    div()
                        .w_full()
                        .min_w_0()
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
                                        .flex_col()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(t.scale.space_xs())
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
                                                }),
                                        )
                                        .when(!size_label.is_empty(), |el| {
                                            el.child(
                                                div()
                                                    .text_size(t.typography.xs())
                                                    .text_color(t.colors.text_muted)
                                                    .child(size_label),
                                            )
                                        }),
                                ),
                        )
                        .child(right_el),
                );
            }
        }

        div()
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(tabs)
            .child(grid)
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
                          on_install: Box<dyn Fn(&Self, &mut Context<Self>) + 'static>,
                          on_remove: Box<dyn Fn(&Self, &mut Context<Self>) + 'static>,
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
                btns = btns
                    .child(
                        Button::secondary(cx.tr("local_runtime.action_repair"))
                            .id(SharedString::from(format!("{id_prefix}_repair_btn")))
                            .size(ButtonSize::Sm)
                            .disabled(op_active)
                            .on_click(move |_, _, cx| {
                                e_rep.update(cx, |m, cx| on_install(m, cx));
                            }),
                    )
                    .child(
                        Button::secondary(cx.tr("local_runtime.action_uninstall"))
                            .id(SharedString::from(format!("{id_prefix}_uninstall_btn")))
                            .size(ButtonSize::Sm)
                            .tone(ButtonTone::Danger)
                            .disabled(op_active)
                            .on_click(move |_, _, cx| {
                                e_rem.update(cx, |m, cx| on_remove(m, cx));
                            }),
                    );
            } else {
                let e_inst = cx.entity();
                btns = btns.child(
                    Button::primary(cx.tr("local_runtime.action_install"))
                        .id(SharedString::from(format!("{id_prefix}_install_btn")))
                        .size(ButtonSize::Sm)
                        .disabled(op_active)
                        .on_click(move |_, _, cx| {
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

        // Build interactive stepper bar with click handlers bound to this entity.
        let mut stepper = div().flex().w_full().gap(t.scale.space_xs());
        for step in WizardStep::ALL {
            let is_active = self.active_step == step;
            let is_done = is_step_complete(step, status);
            let unlocked = is_step_unlocked(step, status);

            let (bg, border) = if is_active {
                (t.colors.accent_soft, t.colors.accent_primary)
            } else if is_done {
                (t.colors.bg_surface_elevated, t.colors.success)
            } else {
                (t.colors.bg_surface, t.colors.border_subtle)
            };
            let (num_bg, num_fg, num_border, num_text) = if is_active {
                (
                    t.colors.accent_primary,
                    t.colors.text_on_accent,
                    t.colors.accent_primary,
                    SharedString::from((step.index() + 1).to_string()),
                )
            } else if is_done {
                (
                    t.colors.success_soft,
                    t.colors.success,
                    t.colors.success,
                    SharedString::from("\u{2713}"),
                )
            } else {
                (
                    t.colors.bg_surface_elevated,
                    t.colors.text_secondary,
                    t.colors.border_strong,
                    SharedString::from((step.index() + 1).to_string()),
                )
            };

            let entity = cx.entity();
            let item = div()
                .id(SharedString::from(format!("wizard_step_{}", step.index())))
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(t.scale.space_xs())
                .px(t.scale.space_sm())
                .py(t.scale.space_xs())
                .rounded(t.radius.md)
                .bg(bg)
                .border_1()
                .border_color(border)
                .when(!unlocked && !is_active, |el| el.opacity(0.55))
                .when(unlocked, |el| {
                    el.cursor_pointer().on_click(move |_, _, cx| {
                        entity.update(cx, |m, cx| {
                            m.set_step(step, cx);
                        });
                    })
                })
                .child(
                    div()
                        .flex_shrink_0()
                        .w(t.scale.pixels(22.0))
                        .h(t.scale.pixels(22.0))
                        .rounded(t.radius.full)
                        .bg(num_bg)
                        .border_1()
                        .border_color(num_border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(t.typography.xs())
                        .font_weight(FontWeight::BOLD)
                        .text_color(num_fg)
                        .child(num_text),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.colors.text_primary)
                                .truncate()
                                .child(step_title(step, cx)),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_muted)
                                .truncate()
                                .child(step_subtitle(step, cx)),
                        ),
                );
            stepper = stepper.child(item);
        }

        // Active step body
        let step_body = match self.active_step {
            WizardStep::Bridge => self.render_step_bridge(status, op_active, &t, cx),
            WizardStep::SteamRt => self.render_step_steamrt(status, op_active, &t, cx),
            WizardStep::Proton => self.render_step_proton(&overview, op_active, &t, cx),
            WizardStep::Addons => self.render_step_addons(status, op_active, &t, cx),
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

        let left_btn = focusable_button(
            "wizard_footer_back_btn",
            &self.back_button_focus,
            Button::secondary(left_label)
                .size(ButtonSize::Md)
                .tone(ButtonTone::Ghost),
            window,
            cx,
            {
                let entity = cx.entity();
                move |_, cx| {
                    entity.update(cx, |m, cx| {
                        if !m.prev_step(cx) {
                            m.cancel(cx);
                        }
                    });
                }
            },
        );

        let right_btn = focusable_button(
            "wizard_footer_next_btn",
            &self.primary_button_focus,
            Button::primary(right_label)
                .id("wizard_footer_next_inner")
                .size(ButtonSize::Md)
                .disabled(!can_advance),
            window,
            cx,
            {
                let entity = cx.entity();
                move |_, cx| {
                    entity.update(cx, |m, cx| {
                        m.next_step(cx);
                    });
                }
            },
        );

        let close_entity = cx.entity();
        let backdrop_entity = cx.entity();

        div()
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
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        this.cancel(cx);
                        cx.stop_propagation();
                    }
                    "tab" => {
                        this.cycle_focus(event.keystroke.modifiers.shift, window, cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .id("local_runtime_required_frame")
                    .w(t.scale.pixels(720.0))
                    .max_w(t.scale.pixels(760.0))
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
                                    .size(ButtonSize::Sm)
                                    .tone(ButtonTone::Ghost)
                                    .on_click(move |_, _, cx| {
                                        close_entity.update(cx, |m, cx| m.cancel(cx));
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .p(t.scale.space_lg())
                            .flex()
                            .flex_col()
                            .gap(t.scale.space_md())
                            .child(stepper)
                            .child(step_body)
                            .when_some(op_banner, |el, banner| el.child(banner))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .pt(t.scale.space_sm())
                                    .border_t_1()
                                    .border_color(t.colors.border_subtle)
                                    .child(left_btn)
                                    .child(right_btn),
                            ),
                    ),
            )
    }
}
