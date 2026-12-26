use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use gilrs::{Axis, Button, Event, EventType, Gilrs, GilrsBuilder, MappingSource};

use crate::GamepadFocusGate;
use crate::config::GamepadConfig;
use crate::state_machine::GamepadStateMachine;
use crate::types::{GamepadAxis, GamepadButton, GamepadServiceEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DrainedEventKind {
    Connected,
    Disconnected,
    Ignored,
}

fn classify_drained_event(event: &EventType) -> DrainedEventKind {
    match event {
        EventType::Connected => DrainedEventKind::Connected,
        EventType::Disconnected => DrainedEventKind::Disconnected,
        _ => DrainedEventKind::Ignored,
    }
}

/// Forwards controller connection-count updates while discarding all stale button/axis
/// events buffered while the gamepad worker was parked behind a running game or unfocused window.
fn process_drained_event(
    kind: DrainedEventKind,
    connected_count: usize,
    sender: &async_channel::Sender<GamepadServiceEvent>,
) {
    match kind {
        DrainedEventKind::Connected => {
            let _ = sender.try_send(GamepadServiceEvent::Connected {
                count: connected_count,
            });
        }
        DrainedEventKind::Disconnected => {
            let _ = sender.try_send(GamepadServiceEvent::Disconnected {
                count: connected_count,
            });
        }
        DrainedEventKind::Ignored => {}
    }
}

pub fn run_worker(
    config: GamepadConfig,
    sender: async_channel::Sender<GamepadServiceEvent>,
    gate: Arc<GamepadFocusGate>,
    stop_flag: Arc<AtomicBool>,
) {
    // Disable gilrs's 20 Hz force-feedback server thread because the launcher never uses rumble.
    let mut gilrs = match GilrsBuilder::new().with_force_feedback(false).build() {
        Ok(g) => g,
        Err(err) => {
            tracing::warn!("gilrs init failed (degrading to no-op): {err}");
            return;
        }
    };

    let mut sm = GamepadStateMachine::new(config);
    let mut was_allowed = gate.is_input_allowed();

    while !stop_flag.load(Ordering::Acquire) {
        if !gate.is_input_allowed() {
            sm.reset_held_inputs();
            if !gate.wait_until_allowed_or_stopped(&stop_flag) {
                break;
            }
            while let Some(ev) = gilrs.next_event() {
                let kind = classify_drained_event(&ev.event);
                if kind != DrainedEventKind::Ignored {
                    let count = gilrs.gamepads().filter(|(_, g)| g.is_connected()).count();
                    process_drained_event(kind, count, &sender);
                }
            }
            sm.reset_held_inputs();
            was_allowed = true;
            continue;
        }

        let now = Instant::now();
        let wait_timeout = sm
            .next_repeat_deadline()
            .map(|deadline| {
                deadline
                    .saturating_duration_since(now)
                    .min(config.idle_wait_timeout)
            })
            .unwrap_or(config.idle_wait_timeout);

        let first_event = gilrs.next_event_blocking(Some(wait_timeout));
        if stop_flag.load(Ordering::Acquire) {
            break;
        }

        let allowed = gate.is_input_allowed();
        if was_allowed && !allowed {
            sm.reset_held_inputs();
        }
        was_allowed = allowed;

        if let Some(ev) = first_event {
            process_event(&gilrs, ev, allowed, &mut sm, &sender);
        }
        while let Some(ev) = gilrs.next_event() {
            process_event(&gilrs, ev, allowed, &mut sm, &sender);
        }

        if allowed {
            let repeats = sm.tick_repeats(Instant::now());
            for cmd in repeats.into_iter().flatten() {
                let _ = sender.try_send(GamepadServiceEvent::Command(cmd));
            }
        }
    }
}

fn process_event(
    gilrs: &Gilrs,
    event: Event,
    allowed: bool,
    sm: &mut GamepadStateMachine,
    sender: &async_channel::Sender<GamepadServiceEvent>,
) {
    let now = Instant::now();
    match event.event {
        EventType::Connected => {
            let count = gilrs.gamepads().filter(|(_, g)| g.is_connected()).count();
            let _ = sender.try_send(GamepadServiceEvent::Connected { count });
        }
        EventType::Disconnected => {
            sm.reset_held_inputs();
            let count = gilrs.gamepads().filter(|(_, g)| g.is_connected()).count();
            let _ = sender.try_send(GamepadServiceEvent::Disconnected { count });
        }
        EventType::ButtonPressed(btn, _) if allowed => {
            let source = gilrs.gamepad(event.id).mapping_source();
            if let Some(mapped) = map_button(btn, source)
                && let Some(cmd) = sm.handle_button_pressed(mapped, now)
            {
                let _ = sender.try_send(GamepadServiceEvent::Command(cmd));
            }
        }
        EventType::ButtonReleased(btn, _) if allowed => {
            let source = gilrs.gamepad(event.id).mapping_source();
            if let Some(mapped) = map_button(btn, source) {
                sm.handle_button_released(mapped, now);
            }
        }
        EventType::AxisChanged(axis, value, _) if allowed => {
            if let Some(mapped) = map_axis(axis)
                && let Some(cmd) = sm.handle_axis_changed(mapped, value, now)
            {
                let _ = sender.try_send(GamepadServiceEvent::Command(cmd));
            }
        }
        _ => {}
    }
}

/// Maps a `gilrs::Button` to our canonical ABXY XPad `GamepadButton`.
///
/// On Linux, when a gamepad is not listed in `SDL_GameControllerDB`, `gilrs` falls back to
/// `MappingSource::Driver` where raw kernel `evdev` codes map `BTN_X == BTN_NORTH (0x133)` to
/// `Button::North` and `BTN_Y == BTN_WEST (0x134)` to `Button::West`—swapped relative to Xbox
/// compass positions (`West` = X, `North` = Y). Compensating here keeps X = Settings and
/// Y = Check Update consistent across both SDL-mapped and driver-fallback XPad controllers.
fn map_button(button: Button, source: MappingSource) -> Option<GamepadButton> {
    let swap_linux_evdev_xy = cfg!(target_os = "linux") && source == MappingSource::Driver;
    match button {
        Button::South => Some(GamepadButton::South),
        Button::East => Some(GamepadButton::East),
        Button::West => Some(if swap_linux_evdev_xy {
            GamepadButton::North
        } else {
            GamepadButton::West
        }),
        Button::North => Some(if swap_linux_evdev_xy {
            GamepadButton::West
        } else {
            GamepadButton::North
        }),
        Button::LeftTrigger => Some(GamepadButton::LeftBumper),
        Button::RightTrigger => Some(GamepadButton::RightBumper),
        Button::Select => Some(GamepadButton::Select),
        Button::Start => Some(GamepadButton::Start),
        Button::DPadUp => Some(GamepadButton::DPadUp),
        Button::DPadDown => Some(GamepadButton::DPadDown),
        Button::DPadLeft => Some(GamepadButton::DPadLeft),
        Button::DPadRight => Some(GamepadButton::DPadRight),
        _ => None,
    }
}

fn map_axis(axis: Axis) -> Option<GamepadAxis> {
    match axis {
        Axis::LeftStickX => Some(GamepadAxis::LeftStickX),
        Axis::LeftStickY => Some(GamepadAxis::LeftStickY),
        Axis::RightStickY => Some(GamepadAxis::RightStickY),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdl_mapping_preserves_standard_west_x_and_north_y() {
        assert_eq!(
            map_button(Button::West, MappingSource::SdlMappings),
            Some(GamepadButton::West)
        );
        assert_eq!(
            map_button(Button::North, MappingSource::SdlMappings),
            Some(GamepadButton::North)
        );
        assert_eq!(
            map_button(Button::South, MappingSource::SdlMappings),
            Some(GamepadButton::South)
        );
        assert_eq!(
            map_button(Button::East, MappingSource::SdlMappings),
            Some(GamepadButton::East)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn driver_mapping_compensates_linux_evdev_btn_x_and_btn_y_swap() {
        // Linux evdev reports physical X as BTN_NORTH (0x133) and physical Y as BTN_WEST (0x134).
        assert_eq!(
            map_button(Button::North, MappingSource::Driver),
            Some(GamepadButton::West)
        );
        assert_eq!(
            map_button(Button::West, MappingSource::Driver),
            Some(GamepadButton::North)
        );
        assert_eq!(
            map_button(Button::South, MappingSource::Driver),
            Some(GamepadButton::South)
        );
        assert_eq!(
            map_button(Button::East, MappingSource::Driver),
            Some(GamepadButton::East)
        );
    }

    #[test]
    fn drain_stale_events_drops_buttons_and_axes_but_forwards_connection_changes() {
        let (tx, rx) = async_channel::bounded(8);
        process_drained_event(DrainedEventKind::Ignored, 1, &tx);
        assert!(
            rx.try_recv().is_err(),
            "stale buttons and axes queued while parked must be dropped"
        );

        let conn_kind = classify_drained_event(&EventType::Connected);
        let disc_kind = classify_drained_event(&EventType::Disconnected);
        assert_eq!(conn_kind, DrainedEventKind::Connected);
        assert_eq!(disc_kind, DrainedEventKind::Disconnected);
        assert_eq!(
            classify_drained_event(&EventType::Dropped),
            DrainedEventKind::Ignored
        );

        process_drained_event(conn_kind, 2, &tx);
        process_drained_event(disc_kind, 1, &tx);
        assert_eq!(
            rx.try_recv().unwrap(),
            GamepadServiceEvent::Connected { count: 2 }
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            GamepadServiceEvent::Disconnected { count: 1 }
        );
    }
}
