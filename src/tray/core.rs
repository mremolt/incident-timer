//! Pure tray state: what the timer does and what the user should see.
//! No I/O: callers pass in the current time and act on the returned values,
//! like `timer.rs`.

use jiff::{SignedDuration, ZonedDateTime};

use crate::config::{Notice, Settings};
use crate::timer::{Event, Timer};

/// Why there are no usable settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigProblem {
    /// Interval or end time not set yet.
    Incomplete,
    /// The file doesn't parse or has invalid values.
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stopped {
    Idle,
    Finished,
}

/// Platform-neutral view of the state; `present` turns it into what a
/// given OS shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewModel {
    /// Time until the next reminder (or the end), while running.
    pub remaining: Option<SignedDuration>,
    /// One-line status for the menu and the tooltip.
    pub status: String,
}

pub struct TrayState {
    settings: Result<Settings, ConfigProblem>,
    timer: Option<Timer>,
    stopped: Stopped,
}

impl TrayState {
    pub fn new() -> Self {
        TrayState {
            settings: Err(ConfigProblem::Incomplete),
            timer: None,
            stopped: Stopped::Idle,
        }
    }

    pub fn is_running(&self) -> bool {
        self.timer.is_some()
    }

    /// Starts the timer. Returns `false` if there are no usable settings
    /// (the caller should open the settings window then).
    pub fn start(&mut self, now: ZonedDateTime) -> bool {
        match &self.settings {
            Ok(s) => {
                self.timer = Some(Timer::start(now, s.interval, s.end));
                true
            }
            Err(_) => false,
        }
    }

    pub fn stop(&mut self) {
        self.timer = None;
        self.stopped = Stopped::Idle;
    }

    /// "I checked": restarts the countdown from `now`.
    pub fn checked(&mut self, now: ZonedDateTime) {
        if let Some(t) = self.timer.as_mut() {
            t.restart(now);
        }
    }

    /// Applies freshly loaded settings. A running timer keeps going with the
    /// last good settings if the new ones are unusable.
    pub fn apply_config(&mut self, loaded: Result<Settings, ConfigProblem>, now: &ZonedDateTime) {
        match loaded {
            Ok(s) => {
                if let Some(t) = self.timer.as_mut() {
                    t.reconfigure(now, s.interval, s.end);
                }
                self.settings = Ok(s);
            }
            Err(problem) => {
                if self.timer.is_none() {
                    self.settings = Err(problem);
                }
            }
        }
    }

    /// Advances the timer; returns the notification to show, if one is due.
    pub fn tick(&mut self, now: &ZonedDateTime) -> Option<Notice> {
        let timer = self.timer.as_mut()?;
        let event = timer.tick(now)?;
        let end = timer.end_at().strftime("%H:%M").to_string();
        if event == Event::Finished {
            self.timer = None;
            self.stopped = Stopped::Finished;
        }
        // While running, the settings are always usable (see `apply_config`).
        let notice = &self.settings.as_ref().ok()?.notice;
        Some(match event {
            Event::Reminder => notice.clone(),
            Event::Finished => notice.final_reminder(&end),
        })
    }

    pub fn view(&self, now: &ZonedDateTime) -> ViewModel {
        let status = match (&self.timer, &self.settings) {
            (Some(t), _) if t.ends_next() => {
                format!("Last reminder at {}", t.end_at().strftime("%H:%M"))
            }
            (Some(t), _) => format!(
                "Next check at {} · ends {}",
                t.next_event().strftime("%H:%M"),
                t.end_at().strftime("%H:%M")
            ),
            (None, Err(ConfigProblem::Incomplete)) => "Not configured – open Settings".to_owned(),
            (None, Err(ConfigProblem::Invalid)) => "Config error – open Settings".to_owned(),
            (None, Ok(_)) => match self.stopped {
                Stopped::Idle => "Stopped".to_owned(),
                Stopped::Finished => "Stopped – end time reached".to_owned(),
            },
        };
        ViewModel {
            remaining: self.timer.as_ref().map(|t| t.remaining(now)),
            status,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::config::{FileConfig, resolve};
    use jiff::civil::date;
    use jiff::tz::TimeZone;

    pub fn at(h: i8, m: i8, s: i8) -> ZonedDateTime {
        date(2026, 12, 11)
            .at(h, m, s, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
    }

    pub fn settings(interval: &str, end: &str) -> Settings {
        let file = FileConfig {
            interval: Some(interval.into()),
            end: Some(end.into()),
            ..FileConfig::default()
        };
        resolve(&file, "x").unwrap()
    }

    #[test]
    fn unconfigured_state_cannot_start() {
        let mut s = TrayState::new();
        assert_eq!(
            s.view(&at(9, 0, 0)).status,
            "Not configured – open Settings"
        );
        assert!(!s.start(at(9, 0, 0)));
        assert!(!s.is_running());
        s.apply_config(Err(ConfigProblem::Invalid), &at(9, 0, 0));
        assert_eq!(s.view(&at(9, 0, 0)).status, "Config error – open Settings");
    }

    #[test]
    fn runs_reminders_until_the_end() {
        let mut s = TrayState::new();
        s.apply_config(Ok(settings("30m", "10:00")), &at(9, 0, 0));
        assert_eq!(s.view(&at(9, 0, 0)).status, "Stopped");
        assert!(s.start(at(9, 0, 0)));
        let v = s.view(&at(9, 10, 0));
        assert_eq!(v.remaining, Some(SignedDuration::from_mins(20)));
        assert_eq!(v.status, "Next check at 09:30 · ends 10:00");

        assert_eq!(s.tick(&at(9, 29, 59)), None);
        let n = s.tick(&at(9, 30, 0)).unwrap();
        assert_eq!(n.title, "Incident check");
        assert_eq!(s.view(&at(9, 30, 0)).status, "Last reminder at 10:00");

        let last = s.tick(&at(10, 0, 0)).unwrap();
        assert_eq!(last.title, "Incident check (last reminder)");
        assert!(!s.is_running());
        let v = s.view(&at(10, 0, 0));
        assert_eq!(
            (v.remaining, v.status.as_str()),
            (None, "Stopped – end time reached")
        );
    }

    #[test]
    fn checked_restarts_and_stop_resets() {
        let mut s = TrayState::new();
        s.apply_config(Ok(settings("15m", "17:00")), &at(9, 0, 0));
        s.start(at(9, 0, 0));
        s.checked(at(9, 10, 0));
        assert_eq!(
            s.view(&at(9, 10, 0)).remaining,
            Some(SignedDuration::from_mins(15))
        );
        s.stop();
        assert_eq!(s.view(&at(9, 10, 0)).status, "Stopped");
    }

    #[test]
    fn broken_config_keeps_a_running_timer() {
        let mut s = TrayState::new();
        s.apply_config(Ok(settings("15m", "17:00")), &at(9, 0, 0));
        s.start(at(9, 0, 0));
        s.apply_config(Err(ConfigProblem::Invalid), &at(9, 5, 0));
        assert!(s.is_running());
        assert!(s.tick(&at(9, 15, 0)).is_some());
        // Once stopped, the problem shows up.
        s.stop();
        s.apply_config(Err(ConfigProblem::Invalid), &at(9, 20, 0));
        assert_eq!(s.view(&at(9, 20, 0)).status, "Config error – open Settings");
    }

    #[test]
    fn new_settings_reconfigure_a_running_timer() {
        let mut s = TrayState::new();
        s.apply_config(Ok(settings("15m", "17:00")), &at(9, 0, 0));
        s.start(at(9, 0, 0));
        s.apply_config(Ok(settings("5m", "17:00")), &at(9, 2, 0));
        assert_eq!(
            s.view(&at(9, 2, 0)).remaining,
            Some(SignedDuration::from_mins(3))
        );
    }
}
