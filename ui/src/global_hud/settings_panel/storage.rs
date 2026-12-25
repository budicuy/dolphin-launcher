//! Unified Storage & Prefix Management settings category (v14).
//!
//! Keeps the simple two-folder model (`default_install_dir` and `default_prefix_dir`)
//! while displaying live game/prefix size breakdowns, real game icons, and `⋯`
//! dropdown management for both installed games and Wine prefixes.

use super::*;
use dolphin_domain::{InstallStorageSummary, PrefixEntryInfo, UninstallOptions};
use gpui::{ColorExt, Hsla, deferred, hsla};

const GAME_SEGMENT_COLORS: [u32; 5] = [0x3B82F6, 0x06B6D4, 0xA855F7, 0xF59E0B, 0x10B981];
const LOCAL_GAME_COLOR: u32 = 0x64748B;

const PREFIX_SEGMENT_COLORS: [u32; 5] = [0xD946EF, 0xA855F7, 0xEC4899, 0x6366F1, 0x06B6D4];
const LEGACY_PREFIX_COLOR: u32 = 0xF59E0B;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum StorageActiveTab {
    #[default]
    Games,
    Prefixes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BreakdownSegment {
    pub label: String,
    pub size_bytes: u64,
    pub color: u32,
}

fn hex_color(rgb: u32) -> Hsla {
    hex_color_alpha(rgb, 1.0)
}

fn hex_color_alpha(rgb: u32, alpha: f32) -> Hsla {
    let r = ((rgb >> 16) & 0xff) as f32 / 255.0;
    let g = ((rgb >> 8) & 0xff) as f32 / 255.0;
    let b = (rgb & 0xff) as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    let (h, s) = if d.abs() < f32::EPSILON {
        (0.0, 0.0)
    } else {
        let s = if l > 0.5 {
            d / (2.0 - max - min)
        } else {
            d / (max + min)
        };
        let h = if (max - r).abs() < f32::EPSILON {
            ((g - b) / d + if g < b { 6.0 } else { 0.0 }) / 6.0
        } else if (max - g).abs() < f32::EPSILON {
            ((b - r) / d + 2.0) / 6.0
        } else {
            ((r - g) / d + 4.0) / 6.0
        };
        (h, s)
    };
    hsla(h, s, l, alpha)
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
            color: GAME_SEGMENT_COLORS[idx % GAME_SEGMENT_COLORS.len()],
        });
    }

    if local_exists && (local_sum > 0 || total == 0) {
        segments.push(BreakdownSegment {
            label: local_label.to_string(),
            size_bytes: local_sum,
            color: LOCAL_GAME_COLOR,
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
            color: PREFIX_SEGMENT_COLORS[idx % PREFIX_SEGMENT_COLORS.len()],
        });
    }

    if legacy_exists && (legacy_sum > 0 || total == 0) {
        segments.push(BreakdownSegment {
            label: legacy_label.to_string(),
            size_bytes: legacy_sum,
            color: LEGACY_PREFIX_COLOR,
        });
    }

    (total, segments)
}

fn short_legend_label(label: &str) -> String {
    let mut chars = label.chars();
    let preview: String = chars.by_ref().take(18).collect();
    if chars.next().is_some() {
        format!("{preview}…")
    } else {
        preview
    }
}

impl SettingsPanel {
    pub(super) fn refresh_storage_summary_async(&mut self, cx: &mut Context<Self>) {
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
            let _ = backend.remove_install(&install_id, opts).await;
            let _ = weak_self.update(cx, |this, cx| {
                this.storage_summaries.retain(|s| s.install_id != install_id);
                this.refresh_storage_summary_async(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn effective_game_summaries(&self, cx: &App) -> Vec<InstallStorageSummary> {
        if !self.storage_summaries.is_empty() {
            return self.storage_summaries.clone();
        }
        let installs = &self.library.read(cx).installs;
        let active_details_owned = self.library.read(cx).active_details().clone();
        let active_details = active_details_owned.as_ref();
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
                gpui::px(28.0),
                t.radius.sm,
                gpui::px(14.0),
                t.colors.bg_surface_elevated,
                t,
            )
            .border_2()
            .border_color(t.colors.bg_surface);
            if i > 0 {
                badge = badge.ml(gpui::px(-8.0));
            }
            row = row.child(badge);
        }
        if overflow > 0 {
            row = row.child(
                div()
                    .ml(gpui::px(-8.0))
                    .size(gpui::px(28.0))
                    .rounded(t.radius.sm)
                    .bg(t.colors.bg_surface_elevated)
                    .border_2()
                    .border_color(t.colors.bg_surface)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(gpui::px(10.0))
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
            .h(gpui::px(8.0))
            .rounded_full()
            .bg(t.colors.bg_surface_elevated)
            .overflow_hidden()
            .flex()
            .flex_row()
            .gap(gpui::px(2.0));

        if sum > 0 {
            for seg in segments {
                if seg.size_bytes == 0 {
                    continue;
                }
                let weight = (seg.size_bytes as f32 / sum as f32).max(0.03);
                bar = bar.child(
                    div()
                        .h_full()
                        .flex_basis(gpui::relative(weight))
                        .flex_grow(1.0)
                        .rounded_full()
                        .bg(hex_color(seg.color)),
                );
            }
        }

        let mut legend = div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_x(t.scale.space_sm())
            .gap_y(gpui::px(4.0));

        for seg in segments {
            legend = legend.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(gpui::px(5.0))
                    .child(
                        div()
                            .size(gpui::px(7.0))
                            .rounded_full()
                            .bg(hex_color(seg.color)),
                    )
                    .child(
                        div()
                            .text_size(gpui::px(11.0))
                            .text_color(t.colors.text_muted)
                            .child(short_legend_label(&seg.label)),
                    ),
            );
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(gpui::px(8.0))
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
        accent_hex: u32,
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
        let (size_num, size_unit) = split_size_value_unit(total_bytes);
        let border_col = if active {
            hex_color_alpha(accent_hex, 0.78)
        } else {
            t.colors.border_subtle
        };
        let bg_col = if active {
            hex_color_alpha(accent_hex, 0.08)
        } else {
            t.colors.bg_surface
        };

        div()
            .id(card_id)
            .relative()
            .overflow_hidden()
            .flex_1()
            .min_w_0()
            .p(t.scale.space_md())
            .rounded(t.radius.lg)
            .bg(bg_col)
            .border_1()
            .border_color(border_col)
            .cursor_pointer()
            .hover(|s| {
                s.border_color(if active {
                    hex_color_alpha(accent_hex, 0.9)
                } else {
                    t.colors.border_divider
                })
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.storage_active_tab = target_tab;
                this.storage_open_row_menu = None;
                this.storage_confirm_uninstall_id = None;
                this.state.clear_all_delete_prompts();
                cx.notify();
            }))
            .flex()
            .flex_col()
            .gap(t.scale.space_sm())
            // Faint corner watermark
            .child(
                div()
                    .absolute()
                    .right(gpui::px(-10.0))
                    .bottom(gpui::px(-10.0))
                    .opacity(0.06)
                    .child(
                        svg()
                            .path(icon_path)
                            .size(gpui::px(88.0))
                            .text_color(hex_color(accent_hex)),
                    ),
            )
            // Card header (icon + title + count — NO ⋯ menu)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(t.scale.space_sm())
                    .child(
                        div()
                            .size(gpui::px(36.0))
                            .rounded(t.radius.md)
                            .bg(hex_color_alpha(accent_hex, 0.16))
                            .border_1()
                            .border_color(hex_color_alpha(accent_hex, 0.35))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(icon_path)
                                    .size(gpui::px(18.0))
                                    .text_color(hex_color(accent_hex)),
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
                            .gap(gpui::px(6.0))
                            .child(
                                div()
                                    .text_size(gpui::px(30.0))
                                    .line_height(gpui::px(34.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_primary)
                                    .child(size_num),
                            )
                            .child(
                                div()
                                    .text_size(gpui::px(13.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(hex_color(accent_hex))
                                    .child(size_unit),
                            ),
                    )
                    .child(self.render_icon_stack(icon_paths, icon_total_count, t)),
            )
            // Multi-color breakdown bar + dot legend (no Lainnya)
            .child(self.render_breakdown_bar(segments, t))
            // Default location footer
            .child(
                div()
                    .w_full()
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
                            .gap(gpui::px(2.0))
                            .child(
                                div()
                                    .text_size(gpui::px(10.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.colors.text_muted)
                                    .child(footer_label.to_uppercase()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(gpui::px(5.0))
                                    .child(
                                        svg()
                                            .path("icons/folder.svg")
                                            .size(gpui::px(12.0))
                                            .text_color(t.colors.text_muted),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(t.typography.xs())
                                            .text_color(t.colors.text_secondary)
                                            .truncate()
                                            .child(footer_path),
                                    ),
                            ),
                    )
                    .child(
                        div()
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
        items: Vec<(&'static str, &'static str, bool, Rc<dyn Fn(&mut Self, &mut Context<Self>)>)>,
        t: &DesignTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_open = self.storage_open_row_menu.as_deref() == Some(menu_key.as_str());
        let menu_key_toggle = menu_key.clone();

        let mut btn_wrap = div().relative().child(
            div()
                .id(SharedString::from(button_id))
                .size(gpui::px(28.0))
                .rounded(t.radius.sm)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .bg(if is_open {
                    t.colors.bg_surface_elevated
                } else {
                    hsla(0.0, 0.0, 0.0, 0.0)
                })
                .hover(|s| s.bg(t.colors.bg_surface_elevated))
                .text_size(gpui::px(16.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(t.colors.text_secondary)
                .child("⋯")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if this.storage_open_row_menu.as_deref() == Some(menu_key_toggle.as_str()) {
                        this.storage_open_row_menu = None;
                    } else {
                        this.storage_open_row_menu = Some(menu_key_toggle.clone());
                    }
                    cx.notify();
                })),
        );

        if is_open {
            let mut popup = div()
                .absolute()
                .right_0()
                .top(gpui::px(32.0))
                .w(gpui::px(196.0))
                .p(gpui::px(4.0))
                .rounded(t.radius.md)
                .bg(t.colors.bg_surface_elevated)
                .border_1()
                .border_color(t.colors.border_divider)
                .shadow_lg()
                .flex()
                .flex_col()
                .gap(gpui::px(2.0));

            for (idx, (icon_path, label, is_danger, action)) in items.into_iter().enumerate() {
                let text_col = if is_danger {
                    t.colors.danger
                } else {
                    t.colors.text_primary
                };
                popup = popup.child(
                    div()
                        .id(SharedString::from(format!("gp_st_mi_{menu_key}_{idx}")))
                        .w_full()
                        .px(t.scale.space_sm())
                        .py(gpui::px(7.0))
                        .rounded(t.radius.sm)
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(t.scale.space_xs())
                        .cursor_pointer()
                        .hover(|s| {
                            s.bg(if is_danger {
                                t.colors.danger.opacity(0.14)
                            } else {
                                t.colors.bg_surface
                            })
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.storage_open_row_menu = None;
                            action(this, cx);
                            cx.notify();
                        }))
                        .child(
                            svg()
                                .path(icon_path)
                                .size(gpui::px(14.0))
                                .text_color(text_col),
                        )
                        .child(
                            div()
                                .text_size(t.typography.xs())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(text_col)
                                .child(label),
                        ),
                );
            }

            btn_wrap = btn_wrap.child(deferred(popup).priority(20));
        }

        btn_wrap.into_any_element()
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
                    .px(gpui::px(8.0))
                    .py(gpui::px(2.0))
                    .rounded_full()
                    .bg(t.colors.bg_surface_elevated)
                    .text_size(gpui::px(11.0))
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

        for summary in summaries {
            let icon_path = installs
                .iter()
                .find(|c| c.id == summary.install_id)
                .and_then(|c| c.icon_path.clone());
            let open_path = summary.install_path.clone();
            let settings_id = summary.install_id.clone();
            let uninstall_id = summary.install_id.clone();
            let is_local = summary.is_local_game;

            let open_label = cx.tr("settings.storage_open_game_folder");
            let settings_label = cx.tr("settings.storage_game_settings");
            let uninstall_label = if is_local {
                cx.tr("settings.storage_remove_local_game")
            } else {
                cx.tr("settings.storage_uninstall_game")
            };

            let mut menu_items: Vec<(
                &'static str,
                &'static str,
                bool,
                Rc<dyn Fn(&mut Self, &mut Context<Self>)>,
            )> = vec![(
                "icons/folder.svg",
                open_label,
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
                    settings_label,
                    false,
                    Rc::new(move |this, cx| {
                        if let Some(cb) = this.on_open_game_settings.clone() {
                            cb(settings_id.clone(), cx);
                        }
                    }),
                ));
            }

            menu_items.push((
                "icons/trash.svg",
                uninstall_label,
                true,
                Rc::new(move |this, _cx| {
                    this.state.clear_all_delete_prompts();
                    this.storage_confirm_uninstall_id = Some(uninstall_id.clone());
                }),
            ));

            let row_key = format!("game_{}", summary.install_id);
            panel = panel.child(
                div()
                    .w_full()
                    .p(t.scale.space_sm())
                    .rounded(t.radius.md)
                    .bg(t.colors.bg_surface_elevated.opacity(0.45))
                    .border_1()
                    .border_color(t.colors.border_subtle)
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
                            .flex_row()
                            .items_center()
                            .gap(t.scale.space_sm())
                            .child(crate::render_game_icon_badge(
                                icon_path.as_deref(),
                                gpui::px(36.0),
                                t.radius.sm,
                                gpui::px(18.0),
                                t.colors.bg_surface_elevated,
                                t,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(gpui::px(2.0))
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
                                    Button::new(cx.tr("common.cancel"))
                                        .id(format!(
                                            "gp_st_cancel_uninstall_{}",
                                            summary.install_id
                                        ))
                                        .tone(ButtonTone::Secondary)
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.storage_confirm_uninstall_id = None;
                                            cx.notify();
                                        })),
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
                    .px(gpui::px(8.0))
                    .py(gpui::px(2.0))
                    .rounded_full()
                    .bg(t.colors.bg_surface_elevated)
                    .text_size(gpui::px(11.0))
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

        let mut prefix_els: Vec<AnyElement> = Vec::new();
        let append_prefix_rows = |out: &mut Vec<AnyElement>,
                                  rows: &[&PrefixEntryInfo],
                                  is_legacy_group: bool,
                                  cx: &mut Context<Self>| {
            for pfx in rows {
                let pfx_clone = (*pfx).clone();
                let open_path = pfx.path.clone();
                let matched_install = pfx
                    .used_by_install_ids
                    .first()
                    .and_then(|iid| installs.iter().find(|c| c.id == *iid));
                let display_title = matched_install
                    .map(|c| c.display_name.clone())
                    .unwrap_or_else(|| pfx.name.clone());
                let icon_path = matched_install.and_then(|c| c.icon_path.clone());

                let open_label = cx.tr("settings.storage_open_prefix_folder");
                let delete_label = cx.tr("settings.storage_delete_prefix");
                let menu_items: Vec<(
                    &'static str,
                    &'static str,
                    bool,
                    Rc<dyn Fn(&mut Self, &mut Context<Self>)>,
                )> = vec![
                    (
                        "icons/folder.svg",
                        open_label,
                        false,
                        Rc::new(move |this, cx| {
                            this.open_external_dir(open_path.clone(), cx);
                        }),
                    ),
                    (
                        "icons/trash.svg",
                        delete_label,
                        true,
                        Rc::new(move |this, _cx| {
                            this.storage_confirm_uninstall_id = None;
                            this.state.request_delete_prefix(pfx_clone.clone());
                        }),
                    ),
                ];

                let leading_icon: AnyElement = if is_legacy_group {
                    div()
                        .size(gpui::px(36.0))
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
                                .size(gpui::px(18.0))
                                .text_color(t.colors.warning),
                        )
                        .into_any_element()
                } else {
                    crate::render_game_icon_badge(
                        icon_path.as_deref(),
                        gpui::px(36.0),
                        t.radius.sm,
                        gpui::px(18.0),
                        t.colors.bg_surface_elevated,
                        t,
                    )
                    .into_any_element()
                };

                let row_key = format!("pfx_{}", pfx.name);
                out.push(
                    div()
                        .w_full()
                        .p(t.scale.space_sm())
                        .rounded(t.radius.md)
                        .bg(t.colors.bg_surface_elevated.opacity(0.45))
                        .border_1()
                        .border_color(t.colors.border_subtle)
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
                                        .gap(gpui::px(2.0))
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
                                                .child(pfx.name.clone()),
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

        append_prefix_rows(&mut prefix_els, &active_prefixes, false, cx);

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
                            .px(gpui::px(8.0))
                            .py(gpui::px(2.0))
                            .rounded_full()
                            .bg(t.colors.warning.opacity(0.16))
                            .text_size(gpui::px(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.colors.warning)
                            .child(legacy_prefixes.len().to_string()),
                    )
                    .into_any_element(),
            );
            append_prefix_rows(&mut prefix_els, &legacy_prefixes, true, cx);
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
            0x3B82F6,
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
            0xD946EF,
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
