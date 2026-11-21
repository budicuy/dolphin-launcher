//! Local 12-hour clock and short date formatting plus tick change detection.

use chrono::{DateTime, Datelike, Local, Timelike};

/// Formats a local datetime in 12-hour `AM/PM` format.
///
/// Uses compact `%-I:%M %p` (e.g. `9:05 AM`) when `include_seconds` is `false`,
/// and `%-I:%M:%S %p` (e.g. `9:05:03 AM`) when `include_seconds` is `true`.
pub fn format_local_clock_12h(now: DateTime<Local>, include_seconds: bool) -> String {
    let fmt = if include_seconds {
        "%-I:%M:%S %p"
    } else {
        "%-I:%M %p"
    };
    now.format(fmt).to_string()
}

/// Formats a concise local date without weekday (e.g. `16 Nov 2026`).
pub fn format_local_date_short(now: DateTime<Local>) -> String {
    now.format("%-d %b %Y").to_string()
}

/// Result of comparing a clock tick against the previously displayed timestamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClockTickUpdate {
    pub clock_label: String,
    pub inline_date_label: String,
    pub minute_or_day_changed: bool,
    pub tooltip_clock_label: Option<String>,
}

/// Headless clock and date display state for the Dynamic Island pill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClockDisplayState {
    last_hms: (u32, u32, u32),
    last_date_key: (i32, u32, u32),
    clock_label: String,
    inline_date_label: String,
}

impl ClockDisplayState {
    /// Initializes clock state from `now` in collapsed (`IdlePill`) formatting.
    pub fn new(now: DateTime<Local>) -> Self {
        Self {
            last_hms: (now.hour(), now.minute(), now.second()),
            last_date_key: (now.year(), now.month(), now.day()),
            clock_label: format_local_clock_12h(now, false),
            inline_date_label: format_local_date_short(now),
        }
    }

    /// Current formatted clock string.
    pub fn clock_label(&self) -> &str {
        &self.clock_label
    }

    /// Current formatted short date string.
    pub fn inline_date_label(&self) -> &str {
        &self.inline_date_label
    }

    /// Forces immediate formatting for `now` (e.g. upon mode expansion or collapse).
    pub fn apply_now(&mut self, now: DateTime<Local>, is_expanded: bool) -> ClockTickUpdate {
        self.apply_now_inner(now, is_expanded, true)
    }

    fn apply_now_inner(
        &mut self,
        now: DateTime<Local>,
        is_expanded: bool,
        minute_or_day_changed: bool,
    ) -> ClockTickUpdate {
        self.last_hms = (now.hour(), now.minute(), now.second());
        self.last_date_key = (now.year(), now.month(), now.day());

        let clock_label = format_local_clock_12h(now, is_expanded);
        let inline_date_label = format_local_date_short(now);
        self.clock_label = clock_label.clone();
        self.inline_date_label = inline_date_label.clone();

        let tooltip_clock_label = minute_or_day_changed.then(|| format_local_clock_12h(now, false));
        ClockTickUpdate {
            clock_label,
            inline_date_label,
            minute_or_day_changed,
            tooltip_clock_label,
        }
    }

    /// Evaluates a 1-second tick; returns `Some` only when visible text needs updating.
    pub fn sync_tick(&mut self, now: DateTime<Local>, is_expanded: bool) -> Option<ClockTickUpdate> {
        let hms = (now.hour(), now.minute(), now.second());
        let date_key = (now.year(), now.month(), now.day());
        let minute_or_day_changed =
            (hms.0, hms.1) != (self.last_hms.0, self.last_hms.1) || date_key != self.last_date_key;

        let time_changed = if is_expanded {
            hms != self.last_hms
        } else {
            minute_or_day_changed
        };

        if !time_changed {
            return None;
        }

        Some(self.apply_now_inner(now, is_expanded, minute_or_day_changed))
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn clock_and_date_formatting_covers_morning_afternoon_and_midnight() {
        let morning = chrono::Local
            .with_ymd_and_hms(2026, 11, 16, 9, 5, 3)
            .single()
            .expect("valid local datetime");
        assert_eq!(format_local_clock_12h(morning, false), "9:05 AM");
        assert_eq!(format_local_clock_12h(morning, true), "9:05:03 AM");

        let afternoon = chrono::Local
            .with_ymd_and_hms(2026, 11, 16, 14, 7, 9)
            .single()
            .expect("valid local datetime");
        assert_eq!(format_local_clock_12h(afternoon, false), "2:07 PM");
        assert_eq!(format_local_clock_12h(afternoon, true), "2:07:09 PM");

        let midnight = chrono::Local
            .with_ymd_and_hms(2026, 11, 16, 0, 5, 0)
            .single()
            .expect("valid local datetime");
        assert_eq!(format_local_clock_12h(midnight, false), "12:05 AM");
        assert_eq!(format_local_date_short(morning), "16 Nov 2026");
    }

    #[test]
    fn clock_display_state_skips_second_ticks_when_idle_and_tracks_expanded_seconds() {
        let t0 = chrono::Local
            .with_ymd_and_hms(2026, 11, 16, 9, 5, 3)
            .single()
            .unwrap();
        let mut state = ClockDisplayState::new(t0);
        assert_eq!(state.clock_label(), "9:05 AM");
        assert_eq!(state.inline_date_label(), "16 Nov 2026");

        // Same minute, 1 second later while idle -> no update needed
        let t1 = chrono::Local
            .with_ymd_and_hms(2026, 11, 16, 9, 5, 4)
            .single()
            .unwrap();
        assert_eq!(state.sync_tick(t1, false), None);

        // Same timestamp while expanded -> needs seconds update
        let expanded_update = state
            .sync_tick(t1, true)
            .expect("expanded state includes seconds");
        assert_eq!(expanded_update.clock_label, "9:05:04 AM");
        assert!(!expanded_update.minute_or_day_changed);
        assert_eq!(expanded_update.tooltip_clock_label, None);

        // Next minute -> minute_or_day_changed is true and tooltip clock updates
        let t2 = chrono::Local
            .with_ymd_and_hms(2026, 11, 16, 9, 6, 0)
            .single()
            .unwrap();
        let min_update = state
            .sync_tick(t2, false)
            .expect("minute change must update idle clock");
        assert_eq!(min_update.clock_label, "9:06 AM");
        assert!(min_update.minute_or_day_changed);
        assert_eq!(min_update.tooltip_clock_label.as_deref(), Some("9:06 AM"));
    }
}
