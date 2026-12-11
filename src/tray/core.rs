//! Pure tray state: what the timer does and what the user should see.
//! No I/O: callers pass in the current time and act on the returned values,
//! like `timer.rs`.

use jiff::{SignedDuration, ZonedDateTime};

use crate::config::{Notice, Preset, Settings};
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
    /// Preset names to pick from; empty unless there are two or more.
    pub presets: Vec<String>,
    /// Index of the selected one in `presets`.
    pub selected: Option<usize>,
}

pub struct TrayState {
    settings: Result<Settings, ConfigProblem>,
    /// Name of the selected preset; the first one if unset or unknown.
    selected: Option<String>,
    timer: Option<Timer>,
    stopped: Stopped,
}

impl TrayState {
    pub fn new() -> Self {
        TrayState {
            settings: Err(ConfigProblem::Incomplete),
            selected: None,
            timer: None,
            stopped: Stopped::Idle,
        }
    }

    pub fn is_running(&self) -> bool {
        self.timer.is_some()
    }

    /// The preset that runs (or would run on Start).
    pub fn preset(&self) -> Option<&Preset> {
        let settings = self.settings.as_ref().ok()?;
        Some(settings.preset(self.selected.as_deref()))
    }

    /// Sets the selected preset by name without restarting anything, e.g.
    /// from the state file; takes effect with the next `apply_config`.
    pub fn remember(&mut self, name: Option<String>) {
        self.selected = name;
    }

    /// Selects a preset; a running timer switches to it and restarts the
    /// countdown from `now`.
    pub fn select(&mut self, name: &str, now: &ZonedDateTime) {
        self.selected = Some(name.to_owned());
        if self.timer.is_some()
            && let Some(p) = self.preset()
        {
            self.timer = Some(Timer::start(now.clone(), p.interval, p.end));
        }
    }

    /// Starts the timer. Returns `false` if there are no usable settings
    /// (the caller should open the settings window then).
    pub fn start(&mut self, now: ZonedDateTime) -> bool {
        let Some(p) = self.preset() else {
            return false;
        };
        self.timer = Some(Timer::start(now, p.interval, p.end));
        true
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
                    let p = s.preset(self.selected.as_deref());
                    t.reconfigure(now, p.interval, p.end);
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
        let notice = &self.preset()?.notice;
        Some(match event {
            Event::Reminder => notice.clone(),
            Event::Finished => notice.final_reminder(&end),
        })
    }

    pub fn view(&self, now: &ZonedDateTime) -> ViewModel {
        let presets: Vec<String> = match &self.settings {
            Ok(s) if s.presets().len() > 1 => s.presets().iter().map(|p| p.name.clone()).collect(),
            _ => Vec::new(),
        };
        let selected = self
            .preset()
            .and_then(|p| presets.iter().position(|n| *n == p.name));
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
        // With a choice of presets, say which one runs.
        let status = match (&self.timer, selected.and_then(|i| presets.get(i))) {
            (Some(_), Some(name)) => format!("{name} · {status}"),
            _ => status,
        };
        ViewModel {
            remaining: self.timer.as_ref().map(|t| t.remaining(now)),
            status,
            presets,
            selected,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::config::{FileConfig, FilePreset, resolve};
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

    /// Presets `(name, interval, end)`.
    pub fn presets(list: &[(&str, &str, &str)]) -> Settings {
        let file = FileConfig {
            presets: list
                .iter()
                .map(|(name, interval, end)| FilePreset {
                    name: Some((*name).into()),
                    interval: Some((*interval).into()),
                    end: Some((*end).into()),
                    ..FilePreset::default()
                })
                .collect(),
            ..FileConfig::default()
        };
        resolve(&file, "x").unwrap()
    }

    #[test]
    fn one_preset_offers_no_choice() {
        let mut s = TrayState::new();
        s.apply_config(Ok(settings("15m", "17:00")), &at(9, 0, 0));
        let v = s.view(&at(9, 0, 0));
        assert!(v.presets.is_empty() && v.selected.is_none());
        s.start(at(9, 0, 0));
        assert!(s.view(&at(9, 0, 0)).status.starts_with("Next check"));
    }

    #[test]
    fn starts_the_selected_preset() {
        let mut s = TrayState::new();
        s.remember(Some("Late".into()));
        s.apply_config(
            Ok(presets(&[
                ("Early", "10m", "14:00"),
                ("Late", "20m", "22:00"),
            ])),
            &at(9, 0, 0),
        );
        let v = s.view(&at(9, 0, 0));
        assert_eq!(v.presets, ["Early", "Late"]);
        assert_eq!(v.selected, Some(1));
        s.start(at(9, 0, 0));
        let v = s.view(&at(9, 0, 0));
        assert_eq!(v.remaining, Some(SignedDuration::from_mins(20)));
        assert_eq!(v.status, "Late · Next check at 09:20 · ends 22:00");
    }

    #[test]
    fn unknown_selection_falls_back_to_the_first() {
        let mut s = TrayState::new();
        s.remember(Some("Gone".into()));
        s.apply_config(
            Ok(presets(&[
                ("Early", "10m", "14:00"),
                ("Late", "20m", "22:00"),
            ])),
            &at(9, 0, 0),
        );
        assert_eq!(s.view(&at(9, 0, 0)).selected, Some(0));
    }

    #[test]
    fn selecting_while_running_switches_and_restarts() {
        let mut s = TrayState::new();
        s.apply_config(
            Ok(presets(&[
                ("Early", "10m", "14:00"),
                ("Late", "20m", "22:00"),
            ])),
            &at(9, 0, 0),
        );
        s.start(at(9, 0, 0));
        s.select("Late", &at(9, 7, 0));
        let v = s.view(&at(9, 7, 0));
        assert_eq!(v.remaining, Some(SignedDuration::from_mins(20)));
        assert_eq!(v.status, "Late · Next check at 09:27 · ends 22:00");
        // Stopped: selecting only changes what Start will run.
        s.stop();
        s.select("Early", &at(9, 8, 0));
        assert!(!s.is_running());
        assert_eq!(s.view(&at(9, 8, 0)).selected, Some(0));
    }

    #[test]
    fn notices_come_from_the_running_preset() {
        let mut s = TrayState::new();
        let file = FileConfig {
            presets: vec![
                FilePreset {
                    name: Some("A".into()),
                    interval: Some("10m".into()),
                    end: Some("14:00".into()),
                    ..FilePreset::default()
                },
                FilePreset {
                    name: Some("B".into()),
                    interval: Some("10m".into()),
                    end: Some("14:00".into()),
                    title: Some("Own".into()),
                    ..FilePreset::default()
                },
            ],
            ..FileConfig::default()
        };
        s.remember(Some("B".into()));
        s.apply_config(Ok(resolve(&file, "x").unwrap()), &at(9, 0, 0));
        s.start(at(9, 0, 0));
        assert_eq!(s.tick(&at(9, 10, 0)).unwrap().title, "Own");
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
