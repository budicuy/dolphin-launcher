#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamepadButton {
    South,
    East,
    West,
    North,
    LeftBumper,
    RightBumper,
    Select,
    Start,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamepadAxis {
    LeftStickX,
    LeftStickY,
    RightStickY,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamepadCommand {
    Navigate(Direction),
    Confirm,
    Back,
    OpenSettings,
    CheckUpdate,
    PrevTab,
    NextTab,
    OpenContextMenu,
    Submit,
    ScrollY(i8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamepadServiceEvent {
    Command(GamepadCommand),
    Connected { count: usize },
    Disconnected { count: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputMode {
    #[default]
    Pointer,
    Gamepad,
}
