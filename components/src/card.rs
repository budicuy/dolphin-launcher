use gpui::{
    AnyElement, App, Hsla, IntoElement, ParentElement, Pixels, RenderOnce, Styled, Window, div,
};

use crate::tokens::{DesignTokens, ThemeExt};

/// Semantic background surface tone for [`SurfaceCard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfaceTone {
    /// Standard translucent card surface (`bg_surface`).
    #[default]
    Base,
    /// Elevated surface for prominent cards and active tiles (`bg_surface_elevated`).
    Elevated,
    /// Modal-grade surface (`bg_modal`).
    Modal,
    /// Recessed input-like container surface (`bg_input`).
    Input,
    /// Soft brand accent tint (`accent_soft`).
    AccentSoft,
    /// Soft destructive/warning tint (`danger_soft`).
    DangerSoft,
    /// Transparent surface allowing an enclosing container's background/tint to show edge-to-edge.
    Transparent,
}

/// Semantic border style for [`SurfaceCard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfaceBorder {
    /// Default subtle hairline border (`border_subtle`).
    #[default]
    Subtle,
    /// High-contrast hairline border (`border_strong`).
    Strong,
    /// Focus hairline border (`border_focus`).
    Focus,
    /// Brand accent hairline border (`accent_primary`).
    Accent,
    /// Faint divider hairline border (`border_divider`).
    Divider,
    /// Borderless surface container.
    None,
}

/// Corner radius scale for [`SurfaceCard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfaceRadius {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
    Full,
}

/// Inner padding scale for [`SurfaceCard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurfacePadding {
    #[default]
    None,
    Xs,
    Sm,
    Md,
    Lg,
    Xl,
}

/// Resolved token values for a [`SurfaceCard`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceCardStyle {
    pub bg: Hsla,
    pub border_color: Option<Hsla>,
    pub border_width: Pixels,
    pub radius: Pixels,
    pub padding: Option<Pixels>,
}

/// Reusable surface card container factoring repeated `bg + border + radius` token styling.
#[derive(IntoElement)]
pub struct SurfaceCard {
    tone: SurfaceTone,
    border: SurfaceBorder,
    radius: SurfaceRadius,
    padding: SurfacePadding,
    full_width: bool,
    children: Vec<AnyElement>,
}

impl Default for SurfaceCard {
    fn default() -> Self {
        Self::new()
    }
}

impl SurfaceCard {
    /// Creates a standard surface card with `SurfaceTone::Base`, `SurfaceBorder::Subtle`, and `SurfaceRadius::Md`.
    pub fn new() -> Self {
        Self {
            tone: SurfaceTone::Base,
            border: SurfaceBorder::Subtle,
            radius: SurfaceRadius::Md,
            padding: SurfacePadding::None,
            full_width: false,
            children: Vec::new(),
        }
    }

    /// Convenience constructor for an elevated surface card.
    pub fn elevated() -> Self {
        Self::new().tone(SurfaceTone::Elevated)
    }

    /// Convenience constructor for a modal-grade surface card.
    pub fn modal() -> Self {
        Self::new()
            .tone(SurfaceTone::Modal)
            .border(SurfaceBorder::Strong)
            .radius(SurfaceRadius::Lg)
    }

    /// Sets the semantic background tone.
    pub fn tone(mut self, tone: SurfaceTone) -> Self {
        self.tone = tone;
        self
    }

    /// Sets the semantic border style.
    pub fn border(mut self, border: SurfaceBorder) -> Self {
        self.border = border;
        self
    }

    /// Sets the corner radius token.
    pub fn radius(mut self, radius: SurfaceRadius) -> Self {
        self.radius = radius;
        self
    }

    /// Sets inner padding from the design spacing scale.
    pub fn padding(mut self, padding: SurfacePadding) -> Self {
        self.padding = padding;
        self
    }

    /// Expands the card to fill its parent width.
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Appends a single child element inside the card.
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    /// Appends multiple child elements inside the card.
    pub fn children(mut self, children: impl IntoIterator<Item = impl IntoElement>) -> Self {
        for child in children {
            self.children.push(child.into_any_element());
        }
        self
    }

    /// Resolves all token-derived colors and dimensions for this card.
    pub fn resolve_style(&self, t: &DesignTokens) -> SurfaceCardStyle {
        let bg = match self.tone {
            SurfaceTone::Base => t.colors.bg_surface,
            SurfaceTone::Elevated => t.colors.bg_surface_elevated,
            SurfaceTone::Modal => t.colors.bg_modal,
            SurfaceTone::Input => t.colors.bg_input,
            SurfaceTone::AccentSoft => t.colors.accent_soft,
            SurfaceTone::DangerSoft => t.colors.danger_soft,
            SurfaceTone::Transparent => t.colors.transparent,
        };

        let border_color = match self.border {
            SurfaceBorder::Subtle => Some(t.colors.border_subtle),
            SurfaceBorder::Strong => Some(t.colors.border_strong),
            SurfaceBorder::Focus => Some(t.colors.border_focus),
            SurfaceBorder::Accent => Some(t.colors.accent_primary),
            SurfaceBorder::Divider => Some(t.colors.border_divider),
            SurfaceBorder::None => None,
        };

        let radius = match self.radius {
            SurfaceRadius::Xs => t.radius.xs,
            SurfaceRadius::Sm => t.radius.sm,
            SurfaceRadius::Md => t.radius.md,
            SurfaceRadius::Lg => t.radius.lg,
            SurfaceRadius::Xl => t.radius.xl,
            SurfaceRadius::Full => t.radius.full,
        };

        let padding = match self.padding {
            SurfacePadding::None => None,
            SurfacePadding::Xs => Some(t.scale.space_xs()),
            SurfacePadding::Sm => Some(t.scale.space_sm()),
            SurfacePadding::Md => Some(t.scale.space_md()),
            SurfacePadding::Lg => Some(t.scale.space_lg()),
            SurfacePadding::Xl => Some(t.scale.space_xl()),
        };

        SurfaceCardStyle {
            bg,
            border_color,
            border_width: t.scale.border_thin(),
            radius,
            padding,
        }
    }
}

impl ParentElement for SurfaceCard {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SurfaceCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = self.resolve_style(cx.tokens());

        let mut card = div().flex().flex_col().bg(style.bg).rounded(style.radius);

        if self.full_width {
            card = card.w_full();
        }

        if let Some(border_color) = style.border_color {
            card = card.border(style.border_width).border_color(border_color);
        }

        if let Some(padding) = style.padding {
            card = card.p(padding);
        }

        card.children(self.children)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::DesignTokens;
    use gpui::div;

    #[test]
    fn surface_card_resolves_token_styles_and_constructs_cleanly() {
        let tokens = DesignTokens::default();

        let base = SurfaceCard::new();
        let base_style = base.resolve_style(&tokens);
        assert_eq!(base_style.bg, tokens.colors.bg_surface);
        assert_eq!(base_style.border_color, Some(tokens.colors.border_subtle));
        assert_eq!(base_style.border_width, tokens.scale.border_thin());
        assert_eq!(base_style.radius, tokens.radius.md);
        assert_eq!(base_style.padding, None);

        let elevated = SurfaceCard::elevated()
            .border(SurfaceBorder::Accent)
            .radius(SurfaceRadius::Xl)
            .padding(SurfacePadding::Lg)
            .full_width(true)
            .child(div());
        let elevated_style = elevated.resolve_style(&tokens);
        assert_eq!(elevated_style.bg, tokens.colors.bg_surface_elevated);
        assert_eq!(elevated_style.border_color, Some(tokens.colors.accent_primary));
        assert_eq!(elevated_style.radius, tokens.radius.xl);
        assert_eq!(elevated_style.padding, Some(tokens.scale.space_lg()));

        let modal = SurfaceCard::modal()
            .border(SurfaceBorder::None)
            .radius(SurfaceRadius::Lg)
            .padding(SurfacePadding::Md);
        let modal_style = modal.resolve_style(&tokens);
        assert_eq!(modal_style.bg, tokens.colors.bg_modal);
        assert_eq!(modal_style.border_color, None);
        assert_eq!(modal_style.radius, tokens.radius.lg);
        assert_eq!(modal_style.padding, Some(tokens.scale.space_md()));

        let transparent = SurfaceCard::new().tone(SurfaceTone::Transparent);
        let transparent_style = transparent.resolve_style(&tokens);
        assert_eq!(transparent_style.bg, tokens.colors.transparent);
    }
}
