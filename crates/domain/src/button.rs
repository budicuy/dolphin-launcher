/// Semantic action tones for `Button` styling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonTone {
    #[default]
    Primary,
    Secondary,
    Blue,
    Green,
    Amber,
    Yellow,
    Muted,
    Danger,
    Ghost,
}
