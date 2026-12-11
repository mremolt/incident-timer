//! Reminder state machine shared by the terminal and the tray mode.
//! Pure: callers pass in the current time and act on the returned events.

use chrono::{DateTime, NaiveTime, TimeDelta, TimeZone};

use crate::schedule::{next_reminder, resolve_end};

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// A regular reminder is due.
    Reminder,
    /// The end time was reached: post the final reminder and stop.
    Finished,
}

#[derive(Debug, Clone)]
pub struct Timer<Tz: TimeZone> {
    anchor: DateTime<Tz>,
    interval: TimeDelta,
    end_at: DateTime<Tz>,
    next: DateTime<Tz>,
}

impl<Tz: TimeZone> Timer<Tz> {
    pub fn start(now: DateTime<Tz>, interval: TimeDelta, end: NaiveTime) -> Self {
        let end_at = resolve_end(&now, end);
        let next = next_reminder(&now, interval, &now);
        Timer {
            anchor: now,
            interval,
            end_at,
            next,
        }
    }

    /// "I checked": the countdown restarts from `now`.
    pub fn restart(&mut self, now: DateTime<Tz>) {
        self.next = next_reminder(&now, self.interval, &now);
        self.anchor = now;
    }

    /// Applies changed settings while running, keeping the current anchor.
    pub fn reconfigure(&mut self, now: &DateTime<Tz>, interval: TimeDelta, end: NaiveTime) {
        self.interval = interval;
        self.end_at = resolve_end(now, end);
        self.next = next_reminder(&self.anchor, interval, now);
    }

    pub fn end_at(&self) -> &DateTime<Tz> {
        &self.end_at
    }

    /// Next instant something happens (reminder or end).
    pub fn next_event(&self) -> &DateTime<Tz> {
        if self.next < self.end_at {
            &self.next
        } else {
            &self.end_at
        }
    }

    /// True if the next thing to happen is the end, not a regular reminder.
    pub fn ends_next(&self) -> bool {
        self.next >= self.end_at
    }

    /// Time until `next_event`, never negative.
    pub fn remaining(&self, now: &DateTime<Tz>) -> TimeDelta {
        self.next_event()
            .clone()
            .signed_duration_since(now.clone())
            .max(TimeDelta::zero())
    }

    /// Advances the timer. Call whenever `now >= next_event()` (calling more
    /// often is harmless). Missed reminders (suspend) collapse into one.
    pub fn tick(&mut self, now: &DateTime<Tz>) -> Option<Event> {
        if *now >= self.end_at {
            return Some(Event::Finished);
        }
        if *now >= self.next {
            self.next = next_reminder(&self.anchor, self.interval, now);
            return Some(Event::Reminder);
        }
        None
    }
}

/// `12:34`, or `1:02:03` for an hour or more.
pub fn format_countdown(d: TimeDelta) -> String {
    let s = d.num_seconds().max(0);
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn at(h: u32, m: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 11, h, m, s).unwrap()
    }
    fn t(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn runs_reminders_then_finishes() {
        let mut timer = Timer::start(at(16, 0, 0), TimeDelta::minutes(20), t(17, 0));
        assert_eq!(timer.next_event(), &at(16, 20, 0));
        assert_eq!(timer.tick(&at(16, 19, 59)), None);
        assert_eq!(timer.tick(&at(16, 20, 0)), Some(Event::Reminder));
        assert_eq!(timer.tick(&at(16, 20, 0)), None);
        assert_eq!(timer.tick(&at(16, 40, 0)), Some(Event::Reminder));
        // The 17:00 slot coincides with the end: only the final reminder fires.
        assert!(timer.ends_next());
        assert_eq!(timer.next_event(), &at(17, 0, 0));
        assert_eq!(timer.tick(&at(17, 0, 0)), Some(Event::Finished));
    }

    #[test]
    fn restart_resets_countdown() {
        let mut timer = Timer::start(at(9, 0, 0), TimeDelta::minutes(15), t(17, 0));
        timer.restart(at(9, 10, 0));
        assert_eq!(timer.next_event(), &at(9, 25, 0));
        assert_eq!(timer.remaining(&at(9, 20, 0)), TimeDelta::minutes(5));
    }

    #[test]
    fn reconfigure_keeps_anchor() {
        let mut timer = Timer::start(at(9, 0, 0), TimeDelta::minutes(15), t(17, 0));
        timer.reconfigure(&at(9, 7, 0), TimeDelta::minutes(10), t(12, 0));
        assert_eq!(timer.next_event(), &at(9, 10, 0));
        assert_eq!(timer.end_at(), &at(12, 0, 0));
    }

    #[test]
    fn suspend_collapses_missed_reminders() {
        let mut timer = Timer::start(at(9, 0, 0), TimeDelta::minutes(15), t(17, 0));
        assert_eq!(timer.tick(&at(11, 3, 0)), Some(Event::Reminder));
        assert_eq!(timer.next_event(), &at(11, 15, 0));
        // Woke up after the end time: straight to the final reminder.
        assert_eq!(timer.tick(&at(18, 0, 0)), Some(Event::Finished));
    }

    #[test]
    fn formats_countdown() {
        assert_eq!(format_countdown(TimeDelta::seconds(754)), "12:34");
        assert_eq!(format_countdown(TimeDelta::seconds(5)), "00:05");
        assert_eq!(format_countdown(TimeDelta::seconds(3723)), "1:02:03");
        assert_eq!(format_countdown(TimeDelta::seconds(-3)), "00:00");
    }
}
