use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GamepadConfig {
    pub stick_trigger_threshold: f32,
    pub stick_release_threshold: f32,
    pub scroll_trigger_threshold: f32,
    pub scroll_release_threshold: f32,
    pub repeat_initial_delay: Duration,
    pub repeat_interval: Duration,
    pub scroll_repeat_interval: Duration,
    pub idle_wait_timeout: Duration,
}

impl Default for GamepadConfig {
    fn default() -> Self {
        Self {
            stick_trigger_threshold: 0.40,
            stick_release_threshold: 0.20,
            scroll_trigger_threshold: 0.35,
            scroll_release_threshold: 0.15,
            repeat_initial_delay: Duration::from_millis(400),
            repeat_interval: Duration::from_millis(120),
            scroll_repeat_interval: Duration::from_millis(60),
            idle_wait_timeout: Duration::from_millis(250),
        }
    }
}
