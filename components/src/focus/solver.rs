//! Pure, window-independent 2D spatial focus solver.
//!
//! Resolves directional navigation using explicit neighbor overrides first, then
//! same-group geometry with strict same-row exclusion on vertical moves, and finally
//! declared cross-group spillover rules with last-focused memory.

use std::collections::HashMap;

use super::{
    FocusDirection, FocusGroupId, FocusNeighbors, FocusNodeId, FocusRect, SpilloverPolicy,
    SpilloverRule,
};

/// Projection of a registered node consumed by [`resolve_spatial_move`].
#[derive(Debug, Clone, PartialEq)]
pub struct SolverNode {
    pub id: FocusNodeId,
    pub group_id: Option<FocusGroupId>,
    pub rect: FocusRect,
    pub neighbors: FocusNeighbors,
}

/// Outcome of a single directional spatial navigation query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SolverResult {
    /// Focus moved to `target`; `crossed_group` is true when leaving the origin group.
    Moved {
        target: FocusNodeId,
        crossed_group: bool,
    },
    /// No valid neighbor or spillover target exists in `dir`.
    Boundary(FocusDirection),
}

const SAME_ROW_OVERLAP_RATIO: f32 = 0.50;
const AXIS_EPSILON_PX: f32 = 2.0;
const ORTHO_WEIGHT: f32 = 3.0;
const CENTER_DIST_WEIGHT: f32 = 0.01;
const CENTER_TIE_WEIGHT: f32 = 0.05;

fn interval_distance(a_start: f32, a_end: f32, b_start: f32, b_end: f32) -> f32 {
    if a_end < b_start {
        b_start - a_end
    } else if b_end < a_start {
        a_start - b_end
    } else {
        0.0
    }
}

fn vertical_overlap(a: FocusRect, b: FocusRect) -> f32 {
    (a.bottom().min(b.bottom()) - a.y.max(b.y)).max(0.0)
}

/// Returns the primary vertical edge gap for an eligible candidate in `dir`.
///
/// Enforces strict same-row overlap exclusion so horizontal siblings are never treated as
/// vertical targets.
fn vertical_primary_gap(cur: FocusRect, cand: FocusRect, dir: FocusDirection) -> Option<f32> {
    let min_h = cur.h.min(cand.h);
    if min_h > 0.0 && vertical_overlap(cur, cand) > min_h * SAME_ROW_OVERLAP_RATIO {
        return None;
    }
    match dir {
        FocusDirection::Up if cand.center_y() < cur.center_y() - AXIS_EPSILON_PX => {
            Some((cur.y - cand.bottom()).max(0.0))
        }
        FocusDirection::Down if cand.center_y() > cur.center_y() + AXIS_EPSILON_PX => {
            Some((cand.y - cur.bottom()).max(0.0))
        }
        _ => None,
    }
}

fn score_vertical(
    cur: FocusRect,
    cand: FocusRect,
    dir: FocusDirection,
    sticky_x: Option<f32>,
) -> Option<f32> {
    let primary_gap = vertical_primary_gap(cur, cand, dir)?;
    let center_dist = (cand.center_y() - cur.center_y()).abs();

    let (anchor_start, anchor_end, anchor_center) = match sticky_x {
        Some(x) => (x, x, x),
        None => (cur.x, cur.right(), cur.center_x()),
    };
    let ortho = interval_distance(anchor_start, anchor_end, cand.x, cand.right());
    let center_tie = (cand.center_x() - anchor_center).abs();
    Some(
        primary_gap
            + center_dist * CENTER_DIST_WEIGHT
            + ortho * ORTHO_WEIGHT
            + center_tie * CENTER_TIE_WEIGHT,
    )
}

fn score_horizontal(
    cur: FocusRect,
    cand: FocusRect,
    dir: FocusDirection,
    cone_fallback: bool,
) -> Option<f32> {
    let dx = cand.center_x() - cur.center_x();
    let dy = cand.center_y() - cur.center_y();
    let (primary_gap, center_dist) = match dir {
        FocusDirection::Left => {
            if dx >= -AXIS_EPSILON_PX {
                return None;
            }
            ((cur.x - cand.right()).max(0.0), -dx)
        }
        FocusDirection::Right => {
            if dx <= AXIS_EPSILON_PX {
                return None;
            }
            ((cand.x - cur.right()).max(0.0), dx)
        }
        FocusDirection::Up | FocusDirection::Down => return None,
    };

    if cone_fallback {
        if dy.abs() > dx.abs() {
            return None;
        }
    } else {
        let overlaps_vertically =
            cand.y < cur.bottom() - AXIS_EPSILON_PX && cand.bottom() > cur.y + AXIS_EPSILON_PX;
        if !overlaps_vertically {
            return None;
        }
    }

    let ortho = interval_distance(cur.y, cur.bottom(), cand.y, cand.bottom());
    let center_tie = dy.abs();
    Some(
        primary_gap
            + center_dist * CENTER_DIST_WEIGHT
            + ortho * ORTHO_WEIGHT
            + center_tie * CENTER_TIE_WEIGHT,
    )
}

fn pick_best<'a>(
    candidates: impl Iterator<Item = &'a SolverNode>,
    mut score_fn: impl FnMut(&SolverNode) -> Option<f32>,
) -> Option<&'a SolverNode> {
    let mut best: Option<(f32, &'a SolverNode)> = None;
    for cand in candidates {
        if let Some(score) = score_fn(cand)
            && best.is_none_or(|(best_score, _)| score < best_score)
        {
            best = Some((score, cand));
        }
    }
    best.map(|(_, node)| node)
}

const SPILLOVER_BAND_PX: f32 = 16.0;

/// Returns `(primary_gap, ortho_edge_distance, center_tie)` oriented along `dir`.
fn spillover_metrics(cur: FocusRect, cand: FocusRect, dir: FocusDirection) -> (f32, f32, f32) {
    match dir {
        FocusDirection::Down => (
            (cand.y - cur.bottom()).max(0.0),
            interval_distance(cur.x, cur.right(), cand.x, cand.right()),
            (cand.center_x() - cur.center_x()).abs(),
        ),
        FocusDirection::Up => (
            (cur.y - cand.bottom()).max(0.0),
            interval_distance(cur.x, cur.right(), cand.x, cand.right()),
            (cand.center_x() - cur.center_x()).abs(),
        ),
        FocusDirection::Left => (
            (cur.x - cand.right()).max(0.0),
            interval_distance(cur.y, cur.bottom(), cand.y, cand.bottom()),
            (cand.center_y() - cur.center_y()).abs(),
        ),
        FocusDirection::Right => (
            (cand.x - cur.right()).max(0.0),
            interval_distance(cur.y, cur.bottom(), cand.y, cand.bottom()),
            (cand.center_y() - cur.center_y()).abs(),
        ),
    }
}

/// Resolves the next focus target in `dir` from `current` across `nodes` using the default
/// unscaled row-band threshold (`SPILLOVER_BAND_PX`).
///
/// Order of resolution:
/// 1. Explicit neighbor override on `current` if still registered.
/// 2. Best geometric match within `current`'s group (nearest row band first on vertical moves;
///    vertical-band match with 45° cone fallback on horizontal moves).
/// 3. Declared cross-group spillover rule for `dir` using `group_last_focus` or nearest target.
pub fn resolve_spatial_move(
    current: &FocusNodeId,
    nodes: &[SolverNode],
    spillovers: &HashMap<FocusGroupId, Vec<SpilloverRule>>,
    group_last_focus: &HashMap<FocusGroupId, FocusNodeId>,
    sticky_x: Option<f32>,
    dir: FocusDirection,
) -> SolverResult {
    resolve_spatial_move_with_band(
        current,
        nodes,
        spillovers,
        group_last_focus,
        sticky_x,
        dir,
        SPILLOVER_BAND_PX,
    )
}

/// Resolves the next focus target in `dir` using a caller-supplied `band_px` scaled by `ui_scale`.
///
/// Scaling `band_px` keeps mixed-height rows (for example a `ToggleSwitch` beside a `ButtonSize::Md`)
/// grouped into the same band at `200%` UI scale while avoiding over-merging rows at `50%`.
pub fn resolve_spatial_move_with_band(
    current: &FocusNodeId,
    nodes: &[SolverNode],
    spillovers: &HashMap<FocusGroupId, Vec<SpilloverRule>>,
    group_last_focus: &HashMap<FocusGroupId, FocusNodeId>,
    sticky_x: Option<f32>,
    dir: FocusDirection,
    band_px: f32,
) -> SolverResult {
    let band_px = band_px.max(1.0);
    let Some(cur_node) = nodes.iter().find(|n| &n.id == current) else {
        return SolverResult::Boundary(dir);
    };

    if let Some(override_id) = cur_node.neighbors.get(dir)
        && let Some(target_node) = nodes.iter().find(|n| &n.id == override_id)
    {
        return SolverResult::Moved {
            target: target_node.id.clone(),
            crossed_group: target_node.group_id != cur_node.group_id,
        };
    }

    let same_group = |n: &&SolverNode| n.id != cur_node.id && n.group_id == cur_node.group_id;
    let found_same = match dir {
        FocusDirection::Up | FocusDirection::Down => {
            // Collect eligible candidates once and exclude sideways staggered siblings (partial
            // vertical overlap with no horizontal overlap) from defining `min_primary` when true
            // rows exist below/above, so they cannot lock out a directly aligned row at `gap = band_px`.
            let eligible: Vec<(&SolverNode, f32, bool)> = nodes
                .iter()
                .filter(same_group)
                .filter_map(|cand| {
                    let gap = vertical_primary_gap(cur_node.rect, cand.rect, dir)?;
                    let v_ov = vertical_overlap(cur_node.rect, cand.rect);
                    let h_dist = interval_distance(
                        cur_node.rect.x,
                        cur_node.rect.right(),
                        cand.rect.x,
                        cand.rect.right(),
                    );
                    let is_staggered_side = v_ov > AXIS_EPSILON_PX && h_dist > AXIS_EPSILON_PX;
                    Some((cand, gap, is_staggered_side))
                })
                .collect();
            let has_non_staggered = eligible.iter().any(|(_, _, staggered)| !staggered);
            let pool: Vec<(&SolverNode, f32)> = eligible
                .into_iter()
                .filter(|(_, _, staggered)| !has_non_staggered || !staggered)
                .map(|(cand, gap, _)| (cand, gap))
                .collect();
            let min_primary = pool.iter().map(|(_, gap)| *gap).fold(f32::INFINITY, f32::min);
            if min_primary.is_finite() {
                let mut best: Option<(f32, &SolverNode)> = None;
                for (cand, gap) in pool {
                    if (gap - min_primary) <= band_px
                        && let Some(score) = score_vertical(cur_node.rect, cand.rect, dir, sticky_x)
                        && best.is_none_or(|(best_score, _)| score < best_score)
                    {
                        best = Some((score, cand));
                    }
                }
                best.map(|(_, node)| node)
            } else {
                None
            }
        }
        FocusDirection::Left | FocusDirection::Right => {
            pick_best(nodes.iter().filter(same_group), |cand| {
                score_horizontal(cur_node.rect, cand.rect, dir, false)
            })
            .or_else(|| {
                pick_best(nodes.iter().filter(same_group), |cand| {
                    score_horizontal(cur_node.rect, cand.rect, dir, true)
                })
            })
        }
    };

    if let Some(target_node) = found_same {
        return SolverResult::Moved {
            target: target_node.id.clone(),
            crossed_group: false,
        };
    }

    if let Some(group_id) = cur_node.group_id.as_ref()
        && let Some(rules) = spillovers.get(group_id)
        && let Some(rule) = rules.iter().find(|r| r.dir == dir)
    {
        let target_nodes: Vec<&SolverNode> = nodes
            .iter()
            .filter(|n| n.group_id.as_ref() == Some(&rule.target_group))
            .collect();
        if !target_nodes.is_empty() {
            if rule.policy == SpilloverPolicy::LastFocusedOrNearest
                && let Some(last_id) = group_last_focus.get(&rule.target_group)
                && target_nodes.iter().any(|n| &n.id == last_id)
            {
                return SolverResult::Moved {
                    target: last_id.clone(),
                    crossed_group: true,
                };
            }
            // Quantize spillover candidates into bands relative to the closest edge along `dir`
            // so downward jumps into a form always land on Row 1 (even if right-aligned) instead
            // of skipping to a wider centered Row 2 control.
            let min_primary = target_nodes
                .iter()
                .map(|cand| spillover_metrics(cur_node.rect, cand.rect, dir).0)
                .fold(f32::INFINITY, f32::min);
            if let Some(nearest) = target_nodes.into_iter().min_by(|a, b| {
                let (pa, oa, ca) = spillover_metrics(cur_node.rect, a.rect, dir);
                let (pb, ob, cb) = spillover_metrics(cur_node.rect, b.rect, dir);
                let ba = ((pa - min_primary) / band_px).floor() as i32;
                let bb = ((pb - min_primary) / band_px).floor() as i32;
                ba.cmp(&bb)
                    .then_with(|| oa.total_cmp(&ob))
                    .then_with(|| ca.total_cmp(&cb))
            }) {
                return SolverResult::Moved {
                    target: nearest.id.clone(),
                    crossed_group: true,
                };
            }
        }
    }

    SolverResult::Boundary(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &'static str, group: Option<&'static str>, rect: FocusRect) -> SolverNode {
        SolverNode {
            id: FocusNodeId::from(id),
            group_id: group.map(FocusGroupId::from),
            rect,
            neighbors: FocusNeighbors::default(),
        }
    }

    #[test]
    fn down_skips_same_row_sibling_and_lands_on_row_below() {
        let nodes = vec![
            node("left_btn", Some("g"), FocusRect::new(0.0, 0.0, 100.0, 40.0)),
            node(
                "right_btn",
                Some("g"),
                FocusRect::new(110.0, 8.0, 100.0, 40.0),
            ),
            node("below_btn", Some("g"), FocusRect::new(0.0, 80.0, 100.0, 40.0)),
        ];
        let result = resolve_spatial_move(
            &FocusNodeId::from("left_btn"),
            &nodes,
            &HashMap::new(),
            &HashMap::new(),
            None,
            FocusDirection::Down,
        );
        assert_eq!(
            result,
            SolverResult::Moved {
                target: FocusNodeId::from("below_btn"),
                crossed_group: false,
            }
        );
    }

    #[test]
    fn storage_non_overlapping_hero_cards_and_change_buttons_2d_map() {
        let nodes = vec![
            node(
                "hero_games",
                Some("content"),
                FocusRect::new(0.0, 0.0, 400.0, 140.0),
            ),
            node(
                "hero_prefixes",
                Some("content"),
                FocusRect::new(420.0, 0.0, 400.0, 140.0),
            ),
            node(
                "change_games",
                Some("content"),
                FocusRect::new(300.0, 150.0, 90.0, 36.0),
            ),
            node(
                "change_prefixes",
                Some("content"),
                FocusRect::new(720.0, 150.0, 90.0, 36.0),
            ),
            node(
                "game_row_0",
                Some("content"),
                FocusRect::new(0.0, 210.0, 820.0, 56.0),
            ),
        ];
        let empty_spill = HashMap::new();
        let empty_last = HashMap::new();

        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("hero_games"),
                &nodes,
                &empty_spill,
                &empty_last,
                None,
                FocusDirection::Right,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("hero_prefixes"),
                crossed_group: false,
            }
        );
        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("hero_games"),
                &nodes,
                &empty_spill,
                &empty_last,
                None,
                FocusDirection::Down,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("change_games"),
                crossed_group: false,
            }
        );
        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("change_games"),
                &nodes,
                &empty_spill,
                &empty_last,
                None,
                FocusDirection::Right,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("change_prefixes"),
                crossed_group: false,
            }
        );
        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("change_games"),
                &nodes,
                &empty_spill,
                &empty_last,
                None,
                FocusDirection::Down,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("game_row_0"),
                crossed_group: false,
            }
        );
        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("change_games"),
                &nodes,
                &empty_spill,
                &empty_last,
                None,
                FocusDirection::Up,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("hero_games"),
                crossed_group: false,
            }
        );
    }

    #[test]
    fn sticky_x_preserves_column_across_full_width_middle_row() {
        let nodes = vec![
            node("top_left", Some("g"), FocusRect::new(0.0, 0.0, 180.0, 40.0)),
            node(
                "top_right",
                Some("g"),
                FocusRect::new(220.0, 0.0, 180.0, 40.0),
            ),
            node("middle", Some("g"), FocusRect::new(0.0, 70.0, 400.0, 40.0)),
            node(
                "bottom_left",
                Some("g"),
                FocusRect::new(0.0, 140.0, 180.0, 40.0),
            ),
            node(
                "bottom_right",
                Some("g"),
                FocusRect::new(220.0, 140.0, 180.0, 40.0),
            ),
        ];
        let sticky_x = Some(nodes[1].rect.center_x());

        let step1 = resolve_spatial_move(
            &FocusNodeId::from("top_right"),
            &nodes,
            &HashMap::new(),
            &HashMap::new(),
            sticky_x,
            FocusDirection::Down,
        );
        assert_eq!(
            step1,
            SolverResult::Moved {
                target: FocusNodeId::from("middle"),
                crossed_group: false,
            }
        );

        let step2 = resolve_spatial_move(
            &FocusNodeId::from("middle"),
            &nodes,
            &HashMap::new(),
            &HashMap::new(),
            sticky_x,
            FocusDirection::Down,
        );
        assert_eq!(
            step2,
            SolverResult::Moved {
                target: FocusNodeId::from("bottom_right"),
                crossed_group: false,
            }
        );
    }

    #[test]
    fn explicit_neighbor_override_beats_geometry() {
        let mut first = node("card_0", Some("carousel"), FocusRect::new(0.0, 0.0, 100.0, 100.0));
        first.neighbors = first.neighbors.set(FocusDirection::Right, "card_2");
        let nodes = vec![
            first,
            node(
                "card_1",
                Some("carousel"),
                FocusRect::new(110.0, 0.0, 100.0, 100.0),
            ),
            node(
                "card_2",
                Some("carousel"),
                FocusRect::new(500.0, 400.0, 100.0, 100.0),
            ),
        ];

        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("card_0"),
                &nodes,
                &HashMap::new(),
                &HashMap::new(),
                None,
                FocusDirection::Right,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("card_2"),
                crossed_group: false,
            }
        );
    }

    #[test]
    fn cross_group_spillover_uses_last_focused_or_falls_back_to_nearest() {
        let nodes = vec![
            node("rail_top", Some("rail"), FocusRect::new(0.0, 0.0, 200.0, 40.0)),
            node(
                "rail_mid",
                Some("rail"),
                FocusRect::new(0.0, 120.0, 200.0, 40.0),
            ),
            node(
                "rail_bot",
                Some("rail"),
                FocusRect::new(0.0, 240.0, 200.0, 40.0),
            ),
            node(
                "content_mid",
                Some("content"),
                FocusRect::new(260.0, 118.0, 300.0, 44.0),
            ),
        ];
        let mut spillovers = HashMap::new();
        spillovers.insert(
            FocusGroupId::from("content"),
            vec![SpilloverRule {
                dir: FocusDirection::Left,
                target_group: FocusGroupId::from("rail"),
                policy: SpilloverPolicy::LastFocusedOrNearest,
            }],
        );

        let mut last_focus = HashMap::new();
        last_focus.insert(FocusGroupId::from("rail"), FocusNodeId::from("rail_bot"));
        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("content_mid"),
                &nodes,
                &spillovers,
                &last_focus,
                None,
                FocusDirection::Left,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("rail_bot"),
                crossed_group: true,
            }
        );

        // Missing/stale last-focused node falls back to spatially nearest node in target group.
        let mut stale_last = HashMap::new();
        stale_last.insert(FocusGroupId::from("rail"), FocusNodeId::from("rail_gone"));
        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("content_mid"),
                &nodes,
                &spillovers,
                &stale_last,
                None,
                FocusDirection::Left,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("rail_mid"),
                crossed_group: true,
            }
        );

        // No spillover rule on Right returns Boundary.
        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("content_mid"),
                &nodes,
                &spillovers,
                &stale_last,
                None,
                FocusDirection::Right,
            ),
            SolverResult::Boundary(FocusDirection::Right)
        );
    }

    #[test]
    fn horizontal_cone_fallback_reaches_staggered_same_group_card() {
        let nodes = vec![
            node("a", Some("g"), FocusRect::new(0.0, 0.0, 100.0, 40.0)),
            node("b", Some("g"), FocusRect::new(140.0, 60.0, 100.0, 40.0)),
        ];
        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("a"),
                &nodes,
                &HashMap::new(),
                &HashMap::new(),
                None,
                FocusDirection::Right,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("b"),
                crossed_group: false,
            }
        );
    }

    #[test]
    fn down_spillover_prefers_top_row_even_when_right_aligned() {
        let nodes = vec![
            node(
                "tab_center",
                Some("tabs"),
                FocusRect::new(460.0, 460.0, 80.0, 30.0),
            ),
            node(
                "row1_right_toggle",
                Some("body"),
                FocusRect::new(1120.0, 530.0, 48.0, 26.0),
            ),
            node(
                "row2_full_input",
                Some("body"),
                FocusRect::new(80.0, 610.0, 1088.0, 40.0),
            ),
        ];
        let mut spillovers = HashMap::new();
        spillovers.insert(
            FocusGroupId::from("tabs"),
            vec![SpilloverRule {
                dir: FocusDirection::Down,
                target_group: FocusGroupId::from("body"),
                policy: SpilloverPolicy::LastFocusedOrNearest,
            }],
        );
        let empty_last = HashMap::new();

        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("tab_center"),
                &nodes,
                &spillovers,
                &empty_last,
                None,
                FocusDirection::Down,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("row1_right_toggle"),
                crossed_group: true,
            }
        );
    }

    #[test]
    fn vertical_moves_pick_nearest_row_band_before_sticky_x() {
        let nodes = vec![
            node("classic", Some("content"), FocusRect::new(290.0, 120.0, 290.0, 48.0)),
            node("gamepad", Some("content"), FocusRect::new(590.0, 120.0, 290.0, 48.0)),
            node("language", Some("content"), FocusRect::new(660.0, 195.0, 220.0, 36.0)),
            node("font_slider", Some("content"), FocusRect::new(620.0, 300.0, 180.0, 32.0)),
            node("nav_toggle", Some("content"), FocusRect::new(540.0, 410.0, 40.0, 24.0)),
            node("logo_toggle", Some("content"), FocusRect::new(830.0, 410.0, 40.0, 24.0)),
            node("system_tray", Some("content"), FocusRect::new(650.0, 480.0, 90.0, 32.0)),
            node("sgdb_input", Some("content"), FocusRect::new(290.0, 560.0, 590.0, 36.0)),
        ];
        let empty_spill = HashMap::new();
        let empty_last = HashMap::new();

        // Classic Mode -> Down must land on Language (next row band), never skip to SteamGridDB.
        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("classic"),
                &nodes,
                &empty_spill,
                &empty_last,
                Some(nodes[0].rect.center_x()),
                FocusDirection::Down,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("language"),
                crossed_group: false,
            }
        );

        // System Tray -> Up must land on the bottom toggle row (nav_toggle closer to 695 than logo_toggle),
        // never skip straight to Font Size.
        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("system_tray"),
                &nodes,
                &empty_spill,
                &empty_last,
                Some(nodes[6].rect.center_x()),
                FocusDirection::Up,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("nav_toggle"),
                crossed_group: false,
            }
        );
    }

    #[test]
    fn staggered_half_overlap_sibling_does_not_lock_out_row_below() {
        let nodes = vec![
            node("a", Some("g"), FocusRect::new(0.0, 100.0, 200.0, 40.0)),
            // Exact 50% vertical overlap (y=120..160 vs bottom=140), no horizontal overlap.
            node("staggered_b", Some("g"), FocusRect::new(220.0, 120.0, 200.0, 40.0)),
            // Directly below at gap=16.0.
            node("below_c", Some("g"), FocusRect::new(0.0, 156.0, 200.0, 40.0)),
        ];
        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("a"),
                &nodes,
                &HashMap::new(),
                &HashMap::new(),
                Some(nodes[0].rect.center_x()),
                FocusDirection::Down,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("below_c"),
                crossed_group: false,
            }
        );

        // Flush neighbor (y=140, gap=0) must still let directly-aligned below_c (gap=16) compete in band 0.
        let flush_nodes = vec![
            node("a", Some("g"), FocusRect::new(0.0, 100.0, 200.0, 40.0)),
            node("flush_b", Some("g"), FocusRect::new(220.0, 140.0, 200.0, 40.0)),
            node("below_c", Some("g"), FocusRect::new(0.0, 156.0, 200.0, 40.0)),
        ];
        assert_eq!(
            resolve_spatial_move(
                &FocusNodeId::from("a"),
                &flush_nodes,
                &HashMap::new(),
                &HashMap::new(),
                Some(flush_nodes[0].rect.center_x()),
                FocusDirection::Down,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("below_c"),
                crossed_group: false,
            }
        );
    }

    #[test]
    fn vertical_band_scales_with_ui_scale_for_mixed_height_rows() {
        // At 200% UI scale (band_px = 32.0): a ToggleSwitch (h=44) centered next to a
        // ButtonSize::Md (h=76) has a 16px edge delta; sticky_x on the right column must still
        // select the toggle inside the same row band instead of the left button.
        let nodes = vec![
            node("top_right", Some("g"), FocusRect::new(400.0, 0.0, 120.0, 64.0)),
            node("row_btn_md", Some("g"), FocusRect::new(0.0, 100.0, 220.0, 76.0)),
            node("row_toggle", Some("g"), FocusRect::new(420.0, 116.0, 88.0, 44.0)),
        ];
        assert_eq!(
            resolve_spatial_move_with_band(
                &FocusNodeId::from("top_right"),
                &nodes,
                &HashMap::new(),
                &HashMap::new(),
                Some(nodes[0].rect.center_x()),
                FocusDirection::Down,
                32.0,
            ),
            SolverResult::Moved {
                target: FocusNodeId::from("row_toggle"),
                crossed_group: false,
            }
        );
    }
}
