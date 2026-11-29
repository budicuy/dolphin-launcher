//! Pure positioning and move-up/move-down helpers for the install context menu.

use dolphin_domain::InstallId;

use crate::sidebar::compute_reordered_ids;

/// Clamps the vertical anchor position of a floating context menu so it remains fully inside
/// the window bounds without clipping past the bottom edge.
pub fn clamp_context_menu_y(
    anchor_y: f32,
    menu_height: f32,
    viewport_height: f32,
    margin: f32,
) -> f32 {
    if viewport_height <= 0.0 || menu_height <= 0.0 {
        return margin.max(0.0);
    }
    let min_y = margin.max(0.0);
    let max_y = (viewport_height - menu_height - margin).max(min_y);
    anchor_y.clamp(min_y, max_y)
}

/// Computes updated install IDs after moving `target` one slot up, or `None` if already first/missing.
pub fn move_install_up_ids(ids: &[InstallId], target: &InstallId) -> Option<Vec<InstallId>> {
    let pos = ids.iter().position(|id| id == target)?;
    if pos == 0 {
        return None;
    }
    Some(compute_reordered_ids(ids, pos, pos - 1))
}

/// Computes updated install IDs after moving `target` one slot down, or `None` if already last/missing.
pub fn move_install_down_ids(ids: &[InstallId], target: &InstallId) -> Option<Vec<InstallId>> {
    let pos = ids.iter().position(|id| id == target)?;
    if pos + 1 >= ids.len() {
        return None;
    }
    Some(compute_reordered_ids(ids, pos, pos + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_context_menu_y_keeps_menu_within_viewport_bounds() {
        let menu_height = 260.0;
        let viewport_height = 800.0;
        let margin = 12.0;
        let max_y = viewport_height - menu_height - margin; // 528.0

        // Mid-screen anchor stays exact
        assert_eq!(
            clamp_context_menu_y(200.0, menu_height, viewport_height, margin),
            200.0
        );

        // Bottom overflow clamps to max_y
        assert_eq!(
            clamp_context_menu_y(700.0, menu_height, viewport_height, margin),
            max_y
        );
        assert_eq!(
            clamp_context_menu_y(528.0, menu_height, viewport_height, margin),
            528.0
        );
        assert_eq!(
            clamp_context_menu_y(529.0, menu_height, viewport_height, margin),
            max_y
        );

        // Top underflow or negative anchor clamps to margin
        assert_eq!(
            clamp_context_menu_y(0.0, menu_height, viewport_height, margin),
            margin
        );
        assert_eq!(
            clamp_context_menu_y(-50.0, menu_height, viewport_height, margin),
            margin
        );

        // Degenerate viewport smaller than menu + margin
        assert_eq!(
            clamp_context_menu_y(100.0, menu_height, 200.0, margin),
            margin
        );

        // Zero or negative viewport height
        assert_eq!(
            clamp_context_menu_y(100.0, menu_height, 0.0, margin),
            margin
        );
        assert_eq!(
            clamp_context_menu_y(100.0, 0.0, viewport_height, margin),
            margin
        );
    }

    #[test]
    fn move_install_up_and_down_ids_handle_edges_and_missing_target() {
        let ids: Vec<InstallId> = vec!["a".into(), "b".into(), "c".into()];

        assert_eq!(move_install_up_ids(&ids, &"a".into()), None);
        assert_eq!(
            move_install_up_ids(&ids, &"b".into()),
            Some(vec!["b".into(), "a".into(), "c".into()])
        );
        assert_eq!(move_install_down_ids(&ids, &"c".into()), None);
        assert_eq!(
            move_install_down_ids(&ids, &"b".into()),
            Some(vec!["a".into(), "c".into(), "b".into()])
        );
        assert_eq!(move_install_up_ids(&ids, &"missing".into()), None);
        assert_eq!(move_install_down_ids(&ids, &"missing".into()), None);
    }
}
