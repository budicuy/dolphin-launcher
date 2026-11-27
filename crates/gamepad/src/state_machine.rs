use std::time::Instant;

use crate::config::GamepadConfig;
use crate::types::{Direction, GamepadAxis, GamepadButton, GamepadCommand};

pub struct GamepadStateMachine {
    config: GamepadConfig,
    held_dpad: Option<Direction>,
    dpad_repeat_at: Option<Instant>,
    left_stick_x: f32,
    left_stick_y: f32,
    held_stick_dir: Option<Direction>,
    stick_repeat_at: Option<Instant>,
    held_scroll_dir: Option<i8>,
    scroll_repeat_at: Option<Instant>,
}

impl GamepadStateMachine {
    pub fn new(config: GamepadConfig) -> Self {
        Self {
            config,
            held_dpad: None,
            dpad_repeat_at: None,
            left_stick_x: 0.0,
            left_stick_y: 0.0,
            held_stick_dir: None,
            stick_repeat_at: None,
            held_scroll_dir: None,
            scroll_repeat_at: None,
        }
    }

    pub fn handle_button_pressed(
        &mut self,
        button: GamepadButton,
        now: Instant,
    ) -> Option<GamepadCommand> {
        let cmd = match button {
            GamepadButton::South => GamepadCommand::Confirm,
            GamepadButton::East => GamepadCommand::Back,
            GamepadButton::West => GamepadCommand::OpenSettings,
            GamepadButton::North => GamepadCommand::CheckUpdate,
            GamepadButton::LeftBumper => GamepadCommand::PrevTab,
            GamepadButton::RightBumper => GamepadCommand::NextTab,
            GamepadButton::Select => GamepadCommand::OpenContextMenu,
            GamepadButton::Start => GamepadCommand::Submit,
            GamepadButton::DPadUp => {
                self.set_held_dpad(Direction::Up, now);
                GamepadCommand::Navigate(Direction::Up)
            }
            GamepadButton::DPadDown => {
                self.set_held_dpad(Direction::Down, now);
                GamepadCommand::Navigate(Direction::Down)
            }
            GamepadButton::DPadLeft => {
                self.set_held_dpad(Direction::Left, now);
                GamepadCommand::Navigate(Direction::Left)
            }
            GamepadButton::DPadRight => {
                self.set_held_dpad(Direction::Right, now);
                GamepadCommand::Navigate(Direction::Right)
            }
        };
        Some(cmd)
    }

    pub fn handle_button_released(&mut self, button: GamepadButton, _now: Instant) {
        let dir = match button {
            GamepadButton::DPadUp => Some(Direction::Up),
            GamepadButton::DPadDown => Some(Direction::Down),
            GamepadButton::DPadLeft => Some(Direction::Left),
            GamepadButton::DPadRight => Some(Direction::Right),
            _ => None,
        };
        if dir.is_some() && dir == self.held_dpad {
            self.held_dpad = None;
            self.dpad_repeat_at = None;
        }
    }

    pub fn handle_axis_changed(
        &mut self,
        axis: GamepadAxis,
        value: f32,
        now: Instant,
    ) -> Option<GamepadCommand> {
        match axis {
            GamepadAxis::LeftStickX => {
                self.left_stick_x = value;
                self.update_left_stick(now)
            }
            GamepadAxis::LeftStickY => {
                self.left_stick_y = value;
                self.update_left_stick(now)
            }
            GamepadAxis::RightStickY => self.update_right_stick(value, now),
        }
    }

    pub fn tick_repeats(&mut self, now: Instant) -> [Option<GamepadCommand>; 2] {
        let mut out = [None, None];
        let mut idx = 0;

        if self.held_dpad.is_some() {
            if let (Some(dir), Some(deadline)) = (self.held_dpad, self.dpad_repeat_at)
                && now >= deadline
            {
                out[idx] = Some(GamepadCommand::Navigate(dir));
                idx += 1;
                self.dpad_repeat_at = Some(now + self.config.repeat_interval);
            }
        } else if let (Some(dir), Some(deadline)) = (self.held_stick_dir, self.stick_repeat_at)
            && now >= deadline
        {
            out[idx] = Some(GamepadCommand::Navigate(dir));
            idx += 1;
            self.stick_repeat_at = Some(now + self.config.repeat_interval);
        }

        if let (Some(scroll_dir), Some(deadline)) = (self.held_scroll_dir, self.scroll_repeat_at)
            && now >= deadline
            && idx < out.len()
        {
            out[idx] = Some(GamepadCommand::ScrollY(scroll_dir));
            self.scroll_repeat_at = Some(now + self.config.scroll_repeat_interval);
        }

        out
    }

    pub fn next_repeat_deadline(&self) -> Option<Instant> {
        [
            self.dpad_repeat_at,
            self.stick_repeat_at,
            self.scroll_repeat_at,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn reset_held_inputs(&mut self) {
        self.held_dpad = None;
        self.dpad_repeat_at = None;
        self.left_stick_x = 0.0;
        self.left_stick_y = 0.0;
        self.held_stick_dir = None;
        self.stick_repeat_at = None;
        self.held_scroll_dir = None;
        self.scroll_repeat_at = None;
    }

    fn set_held_dpad(&mut self, dir: Direction, now: Instant) {
        self.held_dpad = Some(dir);
        self.dpad_repeat_at = Some(now + self.config.repeat_initial_delay);
    }

    fn update_left_stick(&mut self, now: Instant) -> Option<GamepadCommand> {
        let abs_x = self.left_stick_x.abs();
        let abs_y = self.left_stick_y.abs();

        let (dir, mag) = if abs_x >= abs_y {
            let d = if self.left_stick_x >= 0.0 {
                Direction::Right
            } else {
                Direction::Left
            };
            (d, abs_x)
        } else {
            let d = if self.left_stick_y >= 0.0 {
                Direction::Up
            } else {
                Direction::Down
            };
            (d, abs_y)
        };

        if let Some(held) = self.held_stick_dir {
            if mag < self.config.stick_release_threshold {
                self.held_stick_dir = None;
                self.stick_repeat_at = None;
                return None;
            }
            if mag >= self.config.stick_trigger_threshold && held != dir {
                self.held_stick_dir = Some(dir);
                self.stick_repeat_at = Some(now + self.config.repeat_initial_delay);
                return Some(GamepadCommand::Navigate(dir));
            }
            None
        } else if mag >= self.config.stick_trigger_threshold {
            self.held_stick_dir = Some(dir);
            self.stick_repeat_at = Some(now + self.config.repeat_initial_delay);
            Some(GamepadCommand::Navigate(dir))
        } else {
            None
        }
    }

    fn update_right_stick(&mut self, value: f32, now: Instant) -> Option<GamepadCommand> {
        let mag = value.abs();
        let dir: i8 = if value >= 0.0 { -1 } else { 1 };

        if let Some(held) = self.held_scroll_dir {
            if mag < self.config.scroll_release_threshold {
                self.held_scroll_dir = None;
                self.scroll_repeat_at = None;
                return None;
            }
            if mag >= self.config.scroll_trigger_threshold && held != dir {
                self.held_scroll_dir = Some(dir);
                self.scroll_repeat_at = Some(now + self.config.scroll_repeat_interval);
                return Some(GamepadCommand::ScrollY(dir));
            }
            None
        } else if mag >= self.config.scroll_trigger_threshold {
            self.held_scroll_dir = Some(dir);
            self.scroll_repeat_at = Some(now + self.config.scroll_repeat_interval);
            Some(GamepadCommand::ScrollY(dir))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn abxy_xpad_buttons_map_to_expected_commands() {
        let mut sm = GamepadStateMachine::new(GamepadConfig::default());
        let now = Instant::now();

        assert_eq!(
            sm.handle_button_pressed(GamepadButton::South, now),
            Some(GamepadCommand::Confirm)
        );
        assert_eq!(
            sm.handle_button_pressed(GamepadButton::East, now),
            Some(GamepadCommand::Back)
        );
        assert_eq!(
            sm.handle_button_pressed(GamepadButton::West, now),
            Some(GamepadCommand::OpenSettings)
        );
        assert_eq!(
            sm.handle_button_pressed(GamepadButton::North, now),
            Some(GamepadCommand::CheckUpdate)
        );
        assert_eq!(
            sm.handle_button_pressed(GamepadButton::LeftBumper, now),
            Some(GamepadCommand::PrevTab)
        );
        assert_eq!(
            sm.handle_button_pressed(GamepadButton::RightBumper, now),
            Some(GamepadCommand::NextTab)
        );
        assert_eq!(
            sm.handle_button_pressed(GamepadButton::Select, now),
            Some(GamepadCommand::OpenContextMenu)
        );
        assert_eq!(
            sm.handle_button_pressed(GamepadButton::Start, now),
            Some(GamepadCommand::Submit)
        );
        assert_eq!(
            sm.handle_button_pressed(GamepadButton::DPadUp, now),
            Some(GamepadCommand::Navigate(Direction::Up))
        );
        assert_eq!(
            sm.handle_button_pressed(GamepadButton::DPadDown, now),
            Some(GamepadCommand::Navigate(Direction::Down))
        );
        assert_eq!(
            sm.handle_button_pressed(GamepadButton::DPadLeft, now),
            Some(GamepadCommand::Navigate(Direction::Left))
        );
        assert_eq!(
            sm.handle_button_pressed(GamepadButton::DPadRight, now),
            Some(GamepadCommand::Navigate(Direction::Right))
        );
    }

    #[test]
    fn left_stick_deadzone_and_hysteresis_prevent_chatter() {
        let mut sm = GamepadStateMachine::new(GamepadConfig::default());
        let t0 = Instant::now();

        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickX, 0.39, t0),
            None
        );
        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickX, 0.40, t0),
            Some(GamepadCommand::Navigate(Direction::Right))
        );
        // Inside hysteresis band (0.20..0.40): stays held, no new trigger
        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickX, 0.25, t0),
            None
        );
        // Still held, so re-crossing 0.40 does not re-trigger
        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickX, 0.45, t0),
            None
        );
        // Drop below release threshold (0.20)
        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickX, 0.19, t0),
            None
        );
        // Now crossing 0.40 triggers again
        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickX, 0.45, t0),
            Some(GamepadCommand::Navigate(Direction::Right))
        );
    }

    #[test]
    fn left_stick_axial_dominance_and_y_axis_normalization() {
        let mut sm = GamepadStateMachine::new(GamepadConfig::default());
        let t0 = Instant::now();

        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickY, 0.6, t0),
            Some(GamepadCommand::Navigate(Direction::Up))
        );
        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickY, 0.0, t0),
            None
        );
        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickY, -0.6, t0),
            Some(GamepadCommand::Navigate(Direction::Down))
        );
        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickY, 0.0, t0),
            None
        );

        // Diagonal (0.8, 0.45) -> X dominates -> Right only
        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickY, 0.45, t0),
            Some(GamepadCommand::Navigate(Direction::Up))
        );
        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickX, 0.8, t0),
            Some(GamepadCommand::Navigate(Direction::Right))
        );
    }

    #[test]
    fn dpad_and_stick_key_repeat_timings() {
        let mut sm = GamepadStateMachine::new(GamepadConfig::default());
        let t0 = Instant::now();

        assert_eq!(
            sm.handle_button_pressed(GamepadButton::DPadDown, t0),
            Some(GamepadCommand::Navigate(Direction::Down))
        );
        assert_eq!(
            sm.tick_repeats(t0 + Duration::from_millis(399)),
            [None, None]
        );
        assert_eq!(
            sm.tick_repeats(t0 + Duration::from_millis(400)),
            [Some(GamepadCommand::Navigate(Direction::Down)), None]
        );
        assert_eq!(
            sm.tick_repeats(t0 + Duration::from_millis(520)),
            [Some(GamepadCommand::Navigate(Direction::Down)), None]
        );

        sm.handle_button_released(
            GamepadButton::DPadDown,
            t0 + Duration::from_millis(550),
        );
        assert_eq!(
            sm.tick_repeats(t0 + Duration::from_millis(700)),
            [None, None]
        );
    }

    #[test]
    fn right_stick_scroll_normalization_and_60ms_repeat() {
        let mut sm = GamepadStateMachine::new(GamepadConfig::default());
        let t0 = Instant::now();

        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::RightStickY, 0.5, t0),
            Some(GamepadCommand::ScrollY(-1))
        );
        assert_eq!(
            sm.tick_repeats(t0 + Duration::from_millis(59)),
            [None, None]
        );
        assert_eq!(
            sm.tick_repeats(t0 + Duration::from_millis(60)),
            [Some(GamepadCommand::ScrollY(-1)), None]
        );

        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::RightStickY, 0.14, t0 + Duration::from_millis(70)),
            None
        );
        assert_eq!(
            sm.tick_repeats(t0 + Duration::from_millis(140)),
            [None, None]
        );

        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::RightStickY, -0.5, t0 + Duration::from_millis(150)),
            Some(GamepadCommand::ScrollY(1))
        );
    }

    #[test]
    fn reset_held_inputs_clears_stick_axes_to_prevent_stale_retrigger() {
        let mut sm = GamepadStateMachine::new(GamepadConfig::default());
        let t0 = Instant::now();

        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickX, 0.9, t0),
            Some(GamepadCommand::Navigate(Direction::Right))
        );

        sm.reset_held_inputs();

        assert_eq!(
            sm.handle_axis_changed(GamepadAxis::LeftStickY, 0.05, t0 + Duration::from_millis(10)),
            None
        );
        assert_eq!(
            sm.tick_repeats(t0 + Duration::from_millis(500)),
            [None, None]
        );
    }
}
