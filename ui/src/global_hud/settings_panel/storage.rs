//! Unified Storage & Prefix Management settings category (v14).
//!
//! Keeps the simple two-folder model (`default_install_dir` and `default_prefix_dir`)
//! while displaying live game/prefix size breakdowns, real game icons, and `⋯`
//! dropdown management for both installed games and Wine prefixes.

use super::*;
use dolphin_components::tokens::StoragePalette;
use dolphin_components::{ActionMenu, ActionMenuItem};
use dolphin_domain::{InstallStorageSummary, PrefixEntryInfo, UninstallOptions};
use gpui::{ColorExt, Hsla};

type RowMenuAction = Rc<dyn Fn(&mut SettingsPanel, &mut Context<SettingsPanel>)>;
type RowMenuItem = (&'static str, &'static str, bool, RowMenuAction);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum StorageActiveTab {
    #[default]
    Games,
    Prefixes,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct BreakdownSegment {
    pub label: String,
    pub size_bytes: u64,
    pub color: Hsla,
}

/// Splits a formatted size string like `"556.5 GB"` into `("556.5", "GB")`.
pub(super) fn split_size_value_unit(bytes: u64) -> (String, String) {
    let formatted = format_bytes_compact(bytes);
    match formatted.split_once(' ') {
        Some((num, unit)) => (num.to_string(), unit.to_string()),
        None => (formatted, String::new()),
    }
}

/// Builds the Games hero card breakdown:
/// - Total is the sum of ALL installed games.
/// - Segments/legend: top 4 catalog games + 1 `Local Game` segment (when local games exist),
///   or up to top 5 catalog games when no local games exist.
/// - Intentionally NO `Lainnya`/`Other` catch-all segment.
pub(super) fn build_game_breakdown(
    summaries: &[InstallStorageSummary],
    local_label: &str,
) -> (u64, Vec<BreakdownSegment>) {
    let total: u64 = summaries.iter().map(|s| s.size_bytes).sum();

    let mut catalog: Vec<&InstallStorageSummary> =
        summaries.iter().filter(|s| !s.is_local_game).collect();
    catalog.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
    });

    let local_exists = summaries.iter().any(|s| s.is_local_game);
    let local_sum: u64 = summaries
        .iter()
        .filter(|s| s.is_local_game)
        .map(|s| s.size_bytes)
        .sum();

    let catalog_limit = if local_exists { 4 } else { 5 };
    let mut segments = Vec::new();
    for (idx, item) in catalog.into_iter().take(catalog_limit).enumerate() {
        if total > 0 && item.size_bytes == 0 {
            continue;
        }
        segments.push(BreakdownSegment {
            label: item.display_name.clone(),
            size_bytes: item.size_bytes,
            color: StoragePalette::GAME_SEGMENTS[idx % StoragePalette::GAME_SEGMENTS.len()],
        });
    }

    if local_exists && (local_sum > 0 || total == 0) {
        segments.push(BreakdownSegment {
            label: local_label.to_string(),
            size_bytes: local_sum,
            color: StoragePalette::LOCAL_SLATE,
        });
    }

    (total, segments)
}

/// Builds the Wine Prefixes hero card breakdown:
/// - Total is the sum of ALL prefixes (active + legacy).
/// - Segments/legend: top 4 active game prefixes + 1 `Legacy` segment when legacy prefixes exist.
/// - Intentionally NO `Lainnya`/`Other` catch-all segment.
pub(super) fn build_prefix_breakdown(
    prefixes: &[PrefixEntryInfo],
    name_for_prefix: impl Fn(&PrefixEntryInfo) -> String,
    legacy_label: &str,
) -> (u64, Vec<BreakdownSegment>) {
    let total: u64 = prefixes.iter().map(|p| p.size_bytes).sum();

    let mut active: Vec<&PrefixEntryInfo> = prefixes.iter().filter(|p| !p.is_legacy).collect();
    active.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    let legacy_exists = prefixes.iter().any(|p| p.is_legacy);
    let legacy_sum: u64 = prefixes
        .iter()
        .filter(|p| p.is_legacy)
        .map(|p| p.size_bytes)
        .sum();

    let active_limit = if legacy_exists { 4 } else { 5 };
    let mut segments = Vec::new();
    for (idx, pfx) in active.into_iter().take(active_limit).enumerate() {
        if total > 0 && pfx.size_bytes == 0 {
            continue;
        }
        segments.push(BreakdownSegment {
            label: name_for_prefix(pfx),
            size_bytes: pfx.size_bytes,
            color: StoragePalette::PREFIX_SEGMENTS[idx % StoragePalette::PREFIX_SEGMENTS.len()],
        });
    }

    if legacy_exists && (legacy_sum > 0 || total == 0) {
        segments.push(BreakdownSegment {
            label: legacy_label.to_string(),
            size_bytes: legacy_sum,
            color: StoragePalette::LEGACY_AMBER,
        });
    }

    (total, segments)
}

/// Returns `true` when a Storage row `⋯` dropdown should flip upward to avoid bottom clipping.
/// Leaves short 1–2 row lists opening downward (backed by generous bottom scroll padding)
/// and flips the last 2 rows upward on lists with 3 or more rows.
pub(super) fn should_open_menu_upward(row_index: usize, total_rows: usize) -> bool {
    total_rows >= 3 && row_index + 2 >= total_rows
}

fn short_legend_label(label: &str) -> String {
    let mut chars = label.chars();
    let preview: String = chars.by_ref().take(15).collect();
    if chars.next().is_some() {
        format!("{preview}…")
    } else {
        preview
    }
}

pub(super) fn effective_game_summaries_static(
    stored: &[InstallStorageSummary],
    backend: &dyn LauncherBackend,
    library: &LibraryEntity,
) -> Vec<InstallStorageSummary> {
    if !stored.is_empty() {
        return stored.to_vec();
    }
    let cached = backend.cached_storage_summary();
    if !cached.is_empty() {
        return cached;
    }
    let installs = &library.installs;
    let active_details = library.active_details();
    let mut fallback: Vec<InstallStorageSummary> = installs
        .iter()
        .map(|c| {
            let (install_path, size_bytes) = active_details
                .filter(|d| d.id == c.id)
                .map(|d| (d.install_path.clone(), d.installed_size_bytes))
                .unwrap_or_default();
            InstallStorageSummary {
                install_id: c.id.clone(),
                display_name: c.display_name.clone(),
                install_path,
                size_bytes,
                is_local_game: c.is_local_game,
            }
        })
        .collect();
    fallback.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
    });
    fallback
}

impl SettingsPanel {
    pub(super) fn storage_focus_rows(&self, cx: &App) -> Vec<SettingsRow> {
        let mut rows = vec![
            SettingsRow::StorageRefresh,
            SettingsRow::StorageGamesCard,
            SettingsRow::StorageGamesChangeDir,
            SettingsRow::StoragePrefixesCard,
            SettingsRow::StoragePrefixesChangeDir,
        ];
        match self.storage_active_tab {
            StorageActiveTab::Games => {
                for s in self.effective_game_summaries(cx) {
                    rows.push(SettingsRow::StorageGameRow(s.install_id));
                }
            }
            StorageActiveTab::Prefixes => {
                let prefixes = &self.session.read(cx).prefixes;
                for pfx in prefixes {
                    if !pfx.is_legacy {
                        rows.push(SettingsRow::StoragePrefixRow(pfx.name.clone()));
                    }
                }
                for pfx in prefixes {
                    if pfx.is_legacy {
                        rows.push(SettingsRow::StorageLegacyPrefixRow(pfx.name.clone()));
                    }
                }
            }
        }
        rows
    }

    pub(super) fn storage_game_menu_items(
        &self,
        summary: &InstallStorageSummary,
        cx: &App,
    ) -> Vec<RowMenuItem> {
        let open_path = summary.install_path.clone();
        let settings_id = summary.install_id.clone();
        let uninstall_id = summary.install_id.clone();
        let is_local = summary.is_local_game;

        let mut menu_items: Vec<RowMenuItem> = vec![(
            "icons/folder.svg",
            cx.tr("settings.storage_open_game_folder"),
            false,
            Rc::new(move |this, cx| {
                if !open_path.trim().is_empty() {
                    this.open_external_dir(open_path.clone(), cx);
                }
            }),
        )];

        if self.on_open_game_settings.is_some() {
            menu_items.push((
                "icons/settings.svg",
                cx.tr("settings.storage_game_settings"),
                false,
                Rc::new(move |this, cx| {
                    if let Some(cb) = this.on_open_game_settings.clone() {
                        let install_id = settings_id.clone();
                        // Defer the external callback outside this `SettingsPanel` update borrow
                        // too, since callers like Gamepad `open_settings_for_install` re-enter
                        // `settings_panel.update(...)` to close/reset the drawer.
                        cx.defer(move |cx| {
                            cb(install_id, cx);
                        });
                    }
                }),
            ));
        }

        menu_items.push((
            "icons/trash.svg",
            if is_local {
                cx.tr("settings.storage_remove_local_game")
            } else {
                cx.tr("settings.storage_uninstall_game")
            },
            true,
            Rc::new(move |this, _cx| {
                this.state.clear_all_delete_prompts();
                this.storage_confirm_uninstall_id = Some(uninstall_id.clone());
                this.inline_prompt_choice = 0;
                this.pending_scroll_to_focus = true;
            }),
        ));

        menu_items
    }

    pub(super) fn storage_prefix_menu_items(
        &self,
        pfx: &PrefixEntryInfo,
        cx: &App,
    ) -> Vec<RowMenuItem> {
        let open_path = pfx.path.clone();
        let pfx_clone = pfx.clone();
        vec![
            (
                "icons/folder.svg",
                cx.tr("settings.storage_open_prefix_folder"),
                false,
                Rc::new(move |this, cx| {
                    this.open_external_dir(open_path.clone(), cx);
                }),
            ),
            (
                "icons/trash.svg",
                cx.tr("settings.storage_delete_prefix"),
                true,
                Rc::new(move |this, _cx| {
                    this.storage_confirm_uninstall_id = None;
                    this.state.request_delete_prefix(pfx_clone.clone());
                    this.inline_prompt_choice = 0;
                    this.pending_scroll_to_focus = true;
                }),
            ),
        ]
    }

    fn storage_menu_items_for_key(&self, menu_key: &str, cx: &App) -> Vec<RowMenuItem> {
        if let Some(install_id) = menu_key.strip_prefix("game_") {
            self.effective_game_summaries(cx)
                .into_iter()
                .find(|s| s.install_id == install_id)
                .map(|s| self.storage_game_menu_items(&s, cx))
                .unwrap_or_default()
        } else if let Some(prefix_name) = menu_key.strip_prefix("pfx_") {
            self.session
                .read(cx)
                .prefixes
                .iter()
                .find(|p| p.name == prefix_name)
                .cloned()
                .map(|p| self.storage_prefix_menu_items(&p, cx))
                .unwrap_or_default()
        } else {
            Vec::new()
        }
    }

    pub(super) fn handle_storage_dropdown_gamepad(
        &mut self,
        cmd: GamepadCommand,
        cx: &mut Context<Self>,
    ) -> crate::PanelNavOutcome {
        let Some(menu_key) = self.storage_open_row_menu.clone() else {
            return crate::PanelNavOutcome::Ignored;
        };
        let items = self.storage_menu_items_for_key(&menu_key, cx);
        if items.is_empty() {
            self.storage_open_row_menu = None;
            self.storage_menu_index = 0;
            return crate::PanelNavOutcome::Ignored;
        }
        let count = items.len();
        match cmd {
            GamepadCommand::Navigate(Direction::Up) => {
                let next = (self.storage_menu_index + count - 1) % count;
                let changed = next != self.storage_menu_index;
                self.storage_menu_index = next;
                cx.notify();
                if changed {
                    crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                } else {
                    crate::PanelNavOutcome::ConsumedSilent
                }
            }
            GamepadCommand::Navigate(Direction::Down) => {
                let next = (self.storage_menu_index + 1) % count;
                let changed = next != self.storage_menu_index;
                self.storage_menu_index = next;
                cx.notify();
                if changed {
                    crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Focus)
                } else {
                    crate::PanelNavOutcome::ConsumedSilent
                }
            }
            GamepadCommand::Navigate(Direction::Left | Direction::Right) => {
                crate::PanelNavOutcome::ConsumedSilent
            }
            GamepadCommand::Confirm => {
                let idx = self.storage_menu_index.min(count - 1);
                self.storage_open_row_menu = None;
                self.storage_menu_index = 0;
                let action = Rc::clone(&items[idx].3);
                let entity = cx.entity();
                // Defer every row menu action outside `SettingsPanel::update` so actions
                // that close, reset, or navigate the drawer never panic re-entrantly.
                cx.defer(move |cx| {
                    let _ = entity.update(cx, |this, cx| {
                        action(this, cx);
                        cx.notify();
                    });
                });
                cx.notify();
                crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Confirm)
            }
            GamepadCommand::Back => {
                self.storage_open_row_menu = None;
                self.storage_menu_index = 0;
                cx.notify();
                crate::PanelNavOutcome::Consumed(dolphin_ui_sfx::UiSfxKind::Back)
            }
            _ => crate::PanelNavOutcome::ConsumedSilent,
        }
    }

    pub(super) fn refresh_storage_summary_async(&mut self, cx: &mut Context<Self>) {
        if self.storage_summaries.is_empty() {
            let cached = self.backend.cached_storage_summary();
            if !cached.is_empty() {
                self.storage_summaries = cached;
            }
        }
        if self.storage_is_refreshing {
            return;
        }
        self.storage_is_refreshing = true;
        cx.notify();

        let backend = Arc::clone(&self.backend);
        cx.spawn(async move |weak_self, cx| {
            let result = backend.refresh_storage_summary().await;
            let _ = weak_self.update(cx, |this, cx| {
                this.storage_is_refreshing = false;
                if let Ok(summaries) = result {
                    this.storage_summaries = summaries;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn execute_storage_uninstall(
        &mut self,
        install_id: String,
        is_local_game: bool,
        cx: &mut Context<Self>,
    ) {
        self.storage_confirm_uninstall_id = None;
        self.storage_open_row_menu = None;
        let backend = Arc::clone(&self.backend);
        let opts = UninstallOptions {
            delete_game_files: !is_local_game,
            delete_prefix_data: false,
            acknowledged: true,
        };
        cx.spawn(async move |weak_self, cx| {
            let result = backend.remove_install(&install_id, opts).await;
            let _ = weak_self.update(cx, |this, cx| {
                // Only drop the row after the backend confirms uninstall; otherwise keep the
                // row visible and surface the backend error so running-game rejections are clear.
                match result {
                    Ok(()) => {
                        this.storage_summaries.retain(|s| s.install_id != install_id);
                        this.refresh_storage_summary_async(cx);
                    }
                    Err(err) => {
                        this.session.update(cx, |sess, cx| {
                            sess.push_toast(err.to_string(), true);
                            cx.notify();
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn effective_game_summaries(&self, cx: &App) -> Vec<InstallStorageSummary> {
        effective_game_summaries_static(
            &self.storage_summaries,
            self.backend.as_ref(),
            self.library.read(cx),
        )
    }

    fn render_icon_stack(
        &self,
        icon_paths: Vec<Option<String>>,
        total_count: usize,
        t: &DesignTokens,
    ) -> AnyElement {
        let shown = icon_paths.len().min(4);
        let overflow = total_count.saturating_sub(shown);
        let mut row = div().flex().flex_row().items_center();
        for (i, path) in icon_paths.into_iter().take(4).enumerate() {
            let mut badge = crate::render_game_icon_badge(
                path.as_deref(),
                t.scale.pixels(24.0),
                t.radius.sm,
                t.scale.pixels(12.0),
                t.colors.bg_surface_elevated,
                t,
            )
            .border_2()
            .border_color(t.colors.bg_surface);
            if i > 0 {
                badge = badge.ml(t.scale.pixels(-6.0));
            }
            row = row.child(badge);
        }
        if overflow > 0 {
            row = row.child(
                div()
                    .ml(t.scale.pixels(-6.0))
                    .size(t.scale.pixels(24.0))
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_2()
                    .border_color(t.colors.bg_surface)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(t.scale.pixels(9.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_primary)
                    .child(format!("+{overflow}")),
            );
        }
        row.into_any_element()
    }

    fn render_breakdown_bar(&self, segments: &[BreakdownSegment], t: &DesignTokens) -> AnyElement {
        let sum: u64 = segments.iter().map(|s| s.size_bytes).sum();
        let mut bar = div()
            .w_full()
            .h(t.scale.pixels(6.0))
            .rounded_full()
            .bg(t.colors.bg_surface_elevated)
            .overflow_hidden()
            .flex()
            .flex_row()
            .gap(t.scale.pixels(2.0));

        if sum > 0 {
            for seg in segments {
                if seg.size_bytes == 0 {
                    continue;
                }
                let weight = (seg.size_bytes as f32 / sum as f32).max(0.03);
                bar = bar.child(
                    div()
                        .h_full()
                        .min_w(t.scale.pixels(6.0))
                        .flex_basis(gpui::relative(weight))
                        .flex_grow(1.0)
                        .rounded_full()
                        .bg(seg.color),
                );
            }
        }

        let mut legend = div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_x(t.scale.pixels(8.0))
            .gap_y(t.scale.pixels(3.0));

        for seg in segments {
            legend = legend.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(t.scale.pixels(4.0))
                    .child(
                        div()
                            .size(t.scale.pixels(6.0))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(seg.color),
                    )
                    .child(
                        div()
                            .text_size(t.scale.pixels(10.0))
                            .text_color(t.colors.text_muted)
                            .whitespace_nowrap()
                            .child(short_legend_label(&seg.label)),
                    ),
            );
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.scale.pixels(6.0))
            .child(bar)
            .child(legend)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_storage_hero_card(
        &self,
        card_id: &'static str,
        change_btn_id: &'static str,
        target_tab: StorageActiveTab,
        icon_path: &'static str,
        accent_hex: Hsla,
        title: &'static str,
        subtitle: String,
        total_bytes: u64,
        icon_paths: Vec<Option<String>>,
        icon_total_count: usize,
        segments: &[BreakdownSegment],
        footer_label: &'static str,
        footer_path: String,
        is_install_dir: bool,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.storage_active_tab == target_tab;
        let card_row = if is_install_dir {
            SettingsRow::StorageGamesCard
        } else {
            SettingsRow::StoragePrefixesCard
        };
        let change_row = if is_install_dir {
            SettingsRow::StorageGamesChangeDir
        } else {
            SettingsRow::StoragePrefixesChangeDir
        };
        let card_focused = self.is_row_focused(&card_row, cx);
        let bounds_map = Rc::clone(&self.focus_bounds);
        let (size_num, size_unit) = split_size_value_unit(total_bytes);
        let border_col = if card_focused {
            t.colors.border_focus
        } else if active {
            accent_hex.opacity(0.78)
        } else {
            t.colors.border_subtle
        };
        let bg_col = if active {
            t.colors.bg_surface_elevated
        } else {
            t.colors.bg_surface
        };

        let mut card = div()
            .id(card_id)
            .relative()
            .overflow_hidden()
            .flex_1()
            .min_w_0()
            .h_full()
            .p(t.scale.pixels(12.0))
            .rounded(t.radius.lg)
            .bg(bg_col)
            .border_2()
            .border_color(border_col)
            .cursor_pointer()
            .hover(|s| {
                s.border_color(if card_focused {
                    t.colors.border_focus
                } else if active {
                    accent_hex.opacity(0.9)
                } else {
                    t.colors.border_divider
                })
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.storage_active_tab != target_tab {
                    crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::Confirm);
                }
                this.storage_active_tab = target_tab;
                this.storage_open_row_menu = None;
                this.storage_menu_index = 0;
                this.storage_confirm_uninstall_id = None;
                this.state.clear_all_delete_prompts();
                cx.notify();
            }))
            .on_prepaint(move |info, _, _| {
                record_focus_bounds(&bounds_map, card_row.clone(), info.bounds);
            })
            .flex()
            .flex_col()
            .gap(t.scale.pixels(10.0));
        if card_focused {
            card = card.shadow(focus_glow_shadow(t));
        }

        if active {
            card = card.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(accent_hex.opacity(0.08)),
            );
        }

        card
            // Faint corner watermark
            .child(
                div()
                    .absolute()
                    .right(t.scale.pixels(-10.0))
                    .bottom(t.scale.pixels(-10.0))
                    .opacity(0.06)
                    .child(
                        svg()
                            .path(icon_path)
                            .size(t.scale.pixels(76.0))
                            .text_color(accent_hex),
                    ),
            )
            // Card header (icon + title + count — NO ⋯ menu)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(t.scale.pixels(10.0))
                    .child(
                        div()
                            .size(t.scale.pixels(32.0))
                            .rounded(t.radius.md)
                            .bg(accent_hex.opacity(0.16))
                            .border_1()
                            .border_color(accent_hex.opacity(0.35))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(icon_path)
                                    .size(t.scale.pixels(16.0))
                                    .text_color(accent_hex),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_primary)
                                    .truncate()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(t.typography.xs())
                                    .text_color(t.colors.text_muted)
                                    .truncate()
                                    .child(subtitle),
                            ),
                    ),
            )
            // Hero size + overlapping game icon stack
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_end()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_baseline()
                            .gap(t.scale.pixels(5.0))
                            .child(
                                div()
                                    .text_size(t.scale.pixels(26.0))
                                    .line_height(t.scale.pixels(30.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(size_num),
                            )
                            .child(
                                div()
                                    .text_size(t.scale.pixels(12.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(accent_hex)
                                    .child(size_unit),
                            ),
                    )
                    .child(self.render_icon_stack(icon_paths, icon_total_count, t)),
            )
            // Multi-color breakdown bar + dot legend (no Lainnya)
            .child(self.render_breakdown_bar(segments, t))
            // Default location footer (pinned to card bottom so both cards align)
            .child(
                div()
                    .w_full()
                    .mt_auto()
                    .pt(t.scale.space_xs())
                    .border_t_1()
                    .border_color(t.colors.border_divider)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(t.scale.pixels(2.0))
                            .child(
                                div()
                                    .text_size(t.scale.pixels(9.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_muted)
                                    .child(footer_label.to_uppercase()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(t.scale.pixels(4.0))
                                    .child(
                                        svg()
                                            .path("icons/folder.svg")
                                            .size(t.scale.pixels(11.0))
                                            .text_color(t.colors.text_muted),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(t.scale.pixels(11.0))
                                            .text_color(t.colors.text_secondary)
                                            .truncate()
                                            .child(footer_path),
                                    ),
                            ),
                    )
                    .child(
                        self.focus_button_wrap(&change_row, t, cx)
                            .id(SharedString::from(format!("{change_btn_id}_focus_wrap")))
                            .flex_shrink_0()
                            .on_prepaint({
                                let bounds_map = Rc::clone(&self.focus_bounds);
                                let r = change_row.clone();
                                move |info, _, _| {
                                    record_focus_bounds(&bounds_map, r.clone(), info.bounds);
                                }
                            })
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .child(
                                Button::new(cx.tr("settings.storage_change"))
                                    .id(change_btn_id)
                                    .tone(ButtonTone::Secondary)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.browse_directory(is_install_dir, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_row_menu_button(
        &self,
        menu_key: String,
        button_id: String,
        open_upward: bool,
        items: Vec<RowMenuItem>,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_open = self.storage_open_row_menu.as_deref() == Some(menu_key.as_str());
        let menu_key_toggle = menu_key.clone();
        let trigger_bounds = self
            .storage_menu_bounds
            .borrow_mut()
            .entry(menu_key.clone())
            .or_default()
            .clone();

        let trigger = div()
            .id(SharedString::from(button_id))
            .size(t.scale.pixels(28.0))
            .rounded(t.radius.sm)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(if is_open {
                t.colors.bg_surface_elevated
            } else {
                t.colors.transparent
            })
            .hover(|s| s.bg(t.colors.bg_surface_elevated))
            .text_size(t.scale.pixels(16.0))
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(t.colors.text_secondary)
            .child("⋯")
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if this.storage_open_row_menu.as_deref() == Some(menu_key_toggle.as_str()) {
                    this.storage_open_row_menu = None;
                    this.storage_menu_index = 0;
                    crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::Back);
                } else {
                    this.storage_open_row_menu = Some(menu_key_toggle.clone());
                    this.storage_menu_index = 0;
                    window.focus(&this.storage_menu_focus_handle, cx);
                    crate::play_ui_sfx(cx, dolphin_ui_sfx::UiSfxKind::Confirm);
                }
                cx.notify();
            }));

        let item_count = items.len();
        let panel_entity = cx.entity();
        let menu_items: Vec<ActionMenuItem> = items
            .into_iter()
            .enumerate()
            .map(|(idx, (icon_path, label, is_danger, action))| {
                let entity = panel_entity.clone();
                let item_id = SharedString::from(format!("gp_st_mi_{menu_key}_{idx}"));
                ActionMenuItem::new(label, move |_, cx| {
                    let action = Rc::clone(&action);
                    let entity = entity.clone();
                    entity.update(cx, |this, cx| {
                        this.storage_open_row_menu = None;
                        this.storage_menu_index = 0;
                        cx.notify();
                    });
                    // Run the action after releasing `SettingsPanel`'s borrow cleanly.
                    cx.defer(move |cx| {
                        let _ = entity.update(cx, |this, cx| {
                            action(this, cx);
                            cx.notify();
                        });
                    });
                })
                .id(item_id)
                .icon(icon_path)
                .danger(is_danger)
            })
            .collect();

        let dismiss_entity = panel_entity.clone();
        let nav_entity = panel_entity.clone();
        let confirm_entity = panel_entity;

        ActionMenu::new(
            SharedString::from(format!("gp_st_menu_{menu_key}")),
            trigger,
            trigger_bounds,
            menu_items,
        )
        .open(is_open)
        .open_upward(open_upward)
        .align_right(true)
        .width(t.scale.pixels(196.0))
        .highlighted_index(Some(self.storage_menu_index), should_show_focus_ring(cx))
        .track_focus(self.storage_menu_focus_handle.clone())
        .on_dismiss(move |_, cx| {
            dismiss_entity.update(cx, |this, cx| {
                if this.storage_open_row_menu.is_some() {
                    this.storage_open_row_menu = None;
                    this.storage_menu_index = 0;
                    cx.notify();
                }
            });
        })
        .on_navigate(move |delta, _, cx| {
            if item_count == 0 {
                return false;
            }
            nav_entity.update(cx, |this, cx| {
                let next =
                    (this.storage_menu_index as isize + delta).rem_euclid(item_count as isize)
                        as usize;
                let changed = next != this.storage_menu_index;
                this.storage_menu_index = next;
                cx.notify();
                changed
            })
        })
        .on_confirm(move |_, cx| {
            confirm_entity.update(cx, |this, cx| {
                this.handle_storage_dropdown_gamepad(GamepadCommand::Confirm, cx);
            });
        })
        .into_any_element()
    }

    fn render_games_list_panel(
        &self,
        summaries: &[InstallStorageSummary],
        total_bytes: u64,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let installs = self.library.read(cx).installs.clone();

        let header = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_primary)
                    .child(cx.tr("settings.storage_installed_games_header")),
            )
            .child(
                div()
                    .px(t.scale.pixels(8.0))
                    .py(t.scale.pixels(2.0))
                    .rounded_full()
                    .bg(t.colors.bg_surface_elevated)
                    .text_size(t.scale.pixels(11.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child(format!(
                        "{} · {}",
                        summaries.len(),
                        format_bytes_compact(total_bytes)
                    )),
            );

        let mut panel = div()
            .w_full()
            .p(t.scale.space_md())
            .rounded(t.radius.lg)
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(header);

        if summaries.is_empty() {
            return panel
                .child(
                    div()
                        .py(t.scale.space_md())
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child(cx.tr("settings.storage_no_games")),
                )
                .into_any_element();
        }

        let total_games = summaries.len();
        for (row_idx, summary) in summaries.iter().enumerate() {
            let icon_path = installs
                .iter()
                .find(|c| c.id == summary.install_id)
                .and_then(|c| c.icon_path.clone());
            let is_local = summary.is_local_game;
            let menu_items = self.storage_game_menu_items(summary, cx);
            let row_id = SettingsRow::StorageGameRow(summary.install_id.clone());
            let row_focused = self.is_row_focused(&row_id, cx);
            let row_bounds_map = Rc::clone(&self.focus_bounds);

            let row_key = format!("game_{}", summary.install_id);
            let mut row_el = div()
                .id(SharedString::from(format!("gp_st_game_row_{}", summary.install_id)))
                .w_full()
                .p(t.scale.space_sm())
                .rounded(t.radius.md)
                .bg(t.colors.bg_surface_elevated)
                .border_2()
                .border_color(if row_focused {
                    t.colors.border_focus
                } else {
                    t.colors.border_subtle
                })
                .on_prepaint(move |info, _, _| {
                    record_focus_bounds(&row_bounds_map, row_id.clone(), info.bounds);
                })
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(t.scale.space_sm());
            if row_focused {
                row_el = row_el.shadow(focus_glow_shadow(t));
            }
            panel = panel.child(
                row_el
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(t.scale.space_sm())
                            .child(crate::render_game_icon_badge(
                                icon_path.as_deref(),
                                t.scale.pixels(36.0),
                                t.radius.sm,
                                t.scale.pixels(18.0),
                                t.colors.bg_surface_elevated,
                                t,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(t.scale.pixels(2.0))
                                    .child(
                                        div()
                                            .text_size(t.typography.sm())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.colors.text_primary)
                                            .truncate()
                                            .child(summary.display_name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_muted)
                                            .truncate()
                                            .child(summary.install_path.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(t.scale.space_sm())
                            .child(
                                div()
                                    .text_size(t.typography.sm())
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(format_bytes_compact(summary.size_bytes)),
                            )
                            .child(self.render_row_menu_button(
                                row_key,
                                format!("gp_st_game_menu_{}", summary.install_id),
                                should_open_menu_upward(row_idx, total_games),
                                menu_items,
                                t,
                                cx,
                            )),
                    ),
            );

            if self.storage_confirm_uninstall_id.as_deref() == Some(summary.install_id.as_str()) {
                let msg = if is_local {
                    cx.tf(
                        "settings.storage_confirm_remove_local_desc",
                        &[("name", &summary.display_name)],
                    )
                } else {
                    cx.tf(
                        "settings.storage_confirm_uninstall_desc",
                        &[("name", &summary.display_name)],
                    )
                };
                let confirm_id = summary.install_id.clone();
                let confirm_label = if is_local {
                    cx.tr("settings.storage_remove_local_game")
                } else {
                    cx.tr("settings.storage_confirm_uninstall")
                };

                panel = panel.child(
                    div()
                        .id(SharedString::from(format!(
                            "gp_st_confirm_uninstall_{}",
                            summary.install_id
                        )))
                        .w_full()
                        .p(t.scale.space_sm())
                        .rounded(t.radius.md)
                        .bg(t.colors.danger.opacity(0.10))
                        .border_1()
                        .border_color(t.colors.danger.opacity(0.45))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(t.scale.space_sm())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(t.typography.xs())
                                .text_color(t.colors.text_primary)
                                .child(msg),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(t.scale.space_xs())
                                .child(
                                    div()
                                        .rounded(t.radius.sm)
                                        .border_2()
                                        .border_color(
                                            if should_show_focus_ring(cx)
                                                && self.inline_prompt_choice == 0
                                            {
                                                t.colors.border_focus
                                            } else {
                                                t.colors.transparent
                                            },
                                        )
                                        .child(
                                            Button::new(cx.tr("common.cancel"))
                                                .id(format!(
                                                    "gp_st_cancel_uninstall_{}",
                                                    summary.install_id
                                                ))
                                                .tone(ButtonTone::Secondary)
                                                .size(ButtonSize::Sm)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.storage_confirm_uninstall_id = None;
                                                    this.inline_prompt_choice = 0;
                                                    cx.notify();
                                                })),
                                        ),
                                )
                                .child(
                                    div()
                                        .rounded(t.radius.sm)
                                        .border_2()
                                        .border_color(
                                            if should_show_focus_ring(cx)
                                                && self.inline_prompt_choice == 1
                                            {
                                                t.colors.border_focus
                                            } else {
                                                t.colors.transparent
                                            },
                                        )
                                        .child(
                                            Button::new(confirm_label)
                                                .id(format!(
                                                    "gp_st_exec_uninstall_{}",
                                                    summary.install_id
                                                ))
                                                .tone(ButtonTone::Danger)
                                                .size(ButtonSize::Sm)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.execute_storage_uninstall(
                                                        confirm_id.clone(),
                                                        is_local,
                                                        cx,
                                                    );
                                                })),
                                        ),
                                ),
                        ),
                );
            }
        }

        panel.into_any_element()
    }

    fn render_prefixes_list_panel(
        &self,
        prefixes: &[PrefixEntryInfo],
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let installs = self.library.read(cx).installs.clone();
        let confirm_prefix_target = self.state.confirm_delete_prefix().cloned();

        let active_prefixes: Vec<&PrefixEntryInfo> =
            prefixes.iter().filter(|p| !p.is_legacy).collect();
        let legacy_prefixes: Vec<&PrefixEntryInfo> =
            prefixes.iter().filter(|p| p.is_legacy).collect();
        let total_active_bytes: u64 = active_prefixes.iter().map(|p| p.size_bytes).sum();

        let header = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(t.scale.space_xs())
            .child(
                div()
                    .text_size(t.typography.sm())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.colors.text_primary)
                    .child(cx.tr("settings.storage_game_prefixes_header")),
            )
            .child(
                div()
                    .px(t.scale.pixels(8.0))
                    .py(t.scale.pixels(2.0))
                    .rounded_full()
                    .bg(t.colors.bg_surface_elevated)
                    .text_size(t.scale.pixels(11.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.colors.text_secondary)
                    .child(format!(
                        "{} · {}",
                        active_prefixes.len(),
                        format_bytes_compact(total_active_bytes)
                    )),
            );

        let mut panel = div()
            .w_full()
            .p(t.scale.space_md())
            .rounded(t.radius.lg)
            .bg(t.colors.bg_surface)
            .border_1()
            .border_color(t.colors.border_subtle)
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            .child(header);

        if prefixes.is_empty() {
            return panel
                .child(
                    div()
                        .py(t.scale.space_md())
                        .text_size(t.typography.xs())
                        .text_color(t.colors.text_muted)
                        .child(cx.tr("settings.prefixes_no_dirs")),
                )
                .into_any_element();
        }

        let total_prefixes = active_prefixes.len() + legacy_prefixes.len();
        let mut prefix_els: Vec<AnyElement> = Vec::new();
        let append_prefix_rows = |out: &mut Vec<AnyElement>,
                                  rows: &[&PrefixEntryInfo],
                                  base_index: usize,
                                  is_legacy_group: bool,
                                  cx: &mut Context<Self>| {
            for (local_idx, pfx) in rows.iter().enumerate() {
                let open_upward = should_open_menu_upward(base_index + local_idx, total_prefixes);
                let matched_install = pfx
                    .used_by_install_ids
                    .first()
                    .and_then(|iid| installs.iter().find(|c| c.id == *iid));
                let display_title = matched_install
                    .map(|c| c.display_name.clone())
                    .unwrap_or_else(|| pfx.name.clone());
                let icon_path = matched_install.and_then(|c| c.icon_path.clone());
                let menu_items = self.storage_prefix_menu_items(pfx, cx);
                let row_id = if is_legacy_group {
                    SettingsRow::StorageLegacyPrefixRow(pfx.name.clone())
                } else {
                    SettingsRow::StoragePrefixRow(pfx.name.clone())
                };
                let row_focused = self.is_row_focused(&row_id, cx);
                let row_bounds_map = Rc::clone(&self.focus_bounds);

                let leading_icon: AnyElement = if is_legacy_group {
                    div()
                        .size(t.scale.pixels(36.0))
                        .rounded(t.radius.sm)
                        .bg(t.colors.warning.opacity(0.14))
                        .border_1()
                        .border_color(t.colors.warning.opacity(0.35))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            svg()
                                .path("icons/folder.svg")
                                .size(t.scale.pixels(18.0))
                                .text_color(t.colors.warning),
                        )
                        .into_any_element()
                } else {
                    crate::render_game_icon_badge(
                        icon_path.as_deref(),
                        t.scale.pixels(36.0),
                        t.radius.sm,
                        t.scale.pixels(18.0),
                        t.colors.bg_surface_elevated,
                        t,
                    )
                    .into_any_element()
                };

                let row_key = format!("pfx_{}", pfx.name);
                let mut row_el = div()
                    .id(SharedString::from(format!("gp_st_pfx_row_{}", pfx.name)))
                    .w_full()
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface_elevated)
                    .border_2()
                    .border_color(if row_focused {
                        t.colors.border_focus
                    } else {
                        t.colors.border_subtle
                    })
                    .on_prepaint(move |info, _, _| {
                        record_focus_bounds(&row_bounds_map, row_id.clone(), info.bounds);
                    })
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(t.scale.space_sm());
                if row_focused {
                    row_el = row_el.shadow(focus_glow_shadow(t));
                }
                out.push(
                    row_el
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(t.scale.space_sm())
                                .child(leading_icon)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(t.scale.pixels(2.0))
                                        .child(
                                            div()
                                                .text_size(t.typography.sm())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.colors.text_primary)
                                                .truncate()
                                                .child(display_title),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.typography.xs())
                                                .text_color(t.colors.text_muted)
                                                .truncate()
                                                .child(pfx.path.clone()),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(t.scale.space_sm())
                                .child(
                                    div()
                                        .text_size(t.typography.sm())
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(t.colors.text_primary)
                                        .child(format_bytes_compact(pfx.size_bytes)),
                                )
                                .child(self.render_row_menu_button(
                                    row_key,
                                    format!("gp_st_pfx_menu_{}", pfx.name),
                                    open_upward,
                                    menu_items,
                                    t,
                                    cx,
                                )),
                        )
                        .into_any_element(),
                );

                if let Some(ref target) = confirm_prefix_target
                    && target.name == pfx.name
                {
                    let size_str = format_bytes_compact(target.size_bytes);
                    let warning_msg = cx.tf(
                        "settings.storage_confirm_delete_prefix_desc",
                        &[("name", &target.name), ("size", &size_str)],
                    );
                    out.push(self.render_confirm_banner(
                        "gp_set_confirm_delete_prefix_banner",
                        warning_msg,
                        cx.tr("settings.prefixes_confirm_delete_prefix"),
                        t.colors.danger,
                        t,
                        cx,
                    ));
                }
            }
        };

        append_prefix_rows(&mut prefix_els, &active_prefixes, 0, false, cx);

        if !legacy_prefixes.is_empty() {
            prefix_els.push(
                div()
                    .pt(t.scale.space_xs())
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(t.scale.space_xs())
                    .child(
                        div()
                            .text_size(t.typography.sm())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.colors.text_primary)
                            .child(cx.tr("settings.storage_legacy_prefixes_header")),
                    )
                    .child(
                        div()
                            .px(t.scale.pixels(8.0))
                            .py(t.scale.pixels(2.0))
                            .rounded_full()
                            .bg(t.colors.warning.opacity(0.16))
                            .text_size(t.scale.pixels(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.warning)
                            .child(legacy_prefixes.len().to_string()),
                    )
                    .into_any_element(),
            );
            append_prefix_rows(
                &mut prefix_els,
                &legacy_prefixes,
                active_prefixes.len(),
                true,
                cx,
            );
        }

        for el in prefix_els {
            panel = panel.child(el);
        }

        panel.into_any_element()
    }

    pub(super) fn render_storage_category(
        &self,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let settings = &self.session.read(cx).global_settings;
        let not_configured = cx.tr("common.not_configured");
        let install_dir = if settings.default_install_dir.trim().is_empty() {
            not_configured.to_string()
        } else {
            settings.default_install_dir.clone()
        };
        let prefix_dir = if settings.default_prefix_dir.trim().is_empty() {
            not_configured.to_string()
        } else {
            settings.default_prefix_dir.clone()
        };

        let summaries = self.effective_game_summaries(cx);
        let prefixes = self.session.read(cx).prefixes.clone();
        let installs = self.library.read(cx).installs.clone();

        let local_label = cx.tr("settings.storage_local_game");
        let legacy_label = cx.tr("settings.storage_legacy");

        let (games_total, game_segments) = build_game_breakdown(&summaries, local_label);
        let (prefixes_total, prefix_segments) = build_prefix_breakdown(
            &prefixes,
            |pfx| {
                pfx.used_by_install_ids
                    .first()
                    .and_then(|iid| installs.iter().find(|c| c.id == *iid))
                    .map(|c| c.display_name.clone())
                    .unwrap_or_else(|| pfx.name.clone())
            },
            legacy_label,
        );

        let game_icons: Vec<Option<String>> = summaries
            .iter()
            .take(4)
            .map(|s| {
                installs
                    .iter()
                    .find(|c| c.id == s.install_id)
                    .and_then(|c| c.icon_path.clone())
            })
            .collect();

        let active_prefix_count = prefixes.iter().filter(|p| !p.is_legacy).count();
        let legacy_prefix_count = prefixes.iter().filter(|p| p.is_legacy).count();
        let prefix_icons: Vec<Option<String>> = prefixes
            .iter()
            .filter(|p| !p.is_legacy)
            .take(4)
            .map(|p| {
                p.used_by_install_ids
                    .first()
                    .and_then(|iid| installs.iter().find(|c| c.id == *iid))
                    .and_then(|c| c.icon_path.clone())
            })
            .collect();

        let games_subtitle = cx.tf(
            "settings.storage_games_installed_count",
            &[("count", &summaries.len().to_string())],
        );
        let prefixes_subtitle = if legacy_prefix_count > 0 {
            cx.tf(
                "settings.storage_prefixes_count_legacy",
                &[
                    ("count", &active_prefix_count.to_string()),
                    ("legacy", &legacy_prefix_count.to_string()),
                ],
            )
        } else {
            cx.tf(
                "settings.storage_prefixes_count",
                &[("count", &active_prefix_count.to_string())],
            )
        };

        let games_card = self.render_storage_hero_card(
            "gp_st_card_games",
            "gp_st_change_install_dir",
            StorageActiveTab::Games,
            "icons/gamepad.svg",
            StoragePalette::GAME_BLUE,
            cx.tr("settings.storage_games_card_title"),
            games_subtitle,
            games_total,
            game_icons,
            summaries.len(),
            &game_segments,
            cx.tr("settings.storage_default_game_loc"),
            install_dir,
            true,
            t,
            cx,
        );

        let prefixes_card = self.render_storage_hero_card(
            "gp_st_card_prefixes",
            "gp_st_change_prefix_dir",
            StorageActiveTab::Prefixes,
            "icons/layers.svg",
            StoragePalette::PREFIX_MAGENTA,
            cx.tr("settings.storage_prefixes_card_title"),
            prefixes_subtitle,
            prefixes_total,
            prefix_icons,
            active_prefix_count,
            &prefix_segments,
            cx.tr("settings.storage_default_prefix_loc"),
            prefix_dir,
            false,
            t,
            cx,
        );

        let hero_row = div()
            .w_full()
            .flex()
            .flex_row()
            .items_stretch()
            .gap(t.scale.space_md())
            .child(games_card)
            .child(prefixes_card)
            .into_any_element();

        let list_panel = match self.storage_active_tab {
            StorageActiveTab::Games => {
                self.render_games_list_panel(&summaries, games_total, t, cx)
            }
            StorageActiveTab::Prefixes => self.render_prefixes_list_panel(&prefixes, t, cx),
        };

        vec![hero_row, list_panel]
    }
}
