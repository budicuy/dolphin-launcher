//! Shared pure UI state helpers for icon fallback.

/// Selects the first non-empty trimmed icon path from priority candidates.
pub fn pick_game_icon_path<'a>(
    candidates: impl IntoIterator<Item = Option<&'a str>>,
) -> Option<&'a str> {
    candidates
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|path| !path.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_game_icon_path_returns_first_non_empty_trimmed_candidate() {
        assert_eq!(pick_game_icon_path([None, Some("   "), Some("")]), None);
        assert_eq!(
            pick_game_icon_path([
                None,
                Some("  "),
                Some("  icons/wuwa.png  "),
                Some("fallback.png")
            ]),
            Some("icons/wuwa.png")
        );
    }
}
