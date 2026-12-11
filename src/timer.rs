//! Reminder state machine shared by the terminal and the tray mode.
//! Pure: callers pass in the current time and act on the returned events.

use jiff::{SignedDuration, ZonedDateTime, civil::Time};

use crate::schedule::{next_reminder, resolve_end};

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// A regular reminder is due.
    Reminder,
    /// The end time was reached: post the final reminder and stop.
    Finished,
}

#[derive(Debug, Clone)]
pub struct Timer {
    anchor: ZonedDateTime,
    interval: SignedDuration,
    end_at: ZonedDateTime,
    next: ZonedDateTime,
}

impl Timer {
    pub fn start(now: ZonedDateTime, interval: SignedDuration, end: Time) -> Self {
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
    pub fn restart(&mut self, now: ZonedDateTime) {
        self.next = next_reminder(&now, self.interval, &now);
        self.anchor = now;
    }

    /// Applies changed settings while running, keeping the current anchor.
    pub fn reconfigure(&mut self, now: &ZonedDateTime, interval: SignedDuration, end: Time) {
        self.interval = interval;
        self.end_at = resolve_end(now, end);
        self.next = next_reminder(&self.anchor, interval, now);
    }

    pub fn end_at(&self) -> &ZonedDateTime {
        &self.end_at
    }

    /// Next instant something happens (reminder or end).
    pub fn next_event(&self) -> &ZonedDateTime {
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
    pub fn remaining(&self, now: &ZonedDateTime) -> SignedDuration {
        self.next_event()
            .duration_since(now)
            .max(SignedDuration::ZERO)
    }

    /// Advances the timer. Call whenever `now >= next_event()` (calling more
    /// often is harmless). Missed reminders (suspend) collapse into one.
    pub fn tick(&mut self, now: &ZonedDateTime) -> Option<Event> {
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
pub fn format_countdown(d: SignedDuration) -> String {
    let s = d.as_secs().max(0);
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
    use jiff::civil::{date, time};
    use jiff::tz::TimeZone;

    fn at(h: i8, m: i8, s: i8) -> ZonedDateTime {
        date(2026, 12, 11)
            .at(h, m, s, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
    }
    fn t(h: i8, m: i8) -> Time {
        time(h, m, 0, 0)
    }

    #[test]
    fn runs_reminders_then_finishes() {
        let mut timer = Timer::start(at(16, 0, 0), SignedDuration::from_mins(20), t(17, 0));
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
        let mut timer = Timer::start(at(9, 0, 0), SignedDuration::from_mins(15), t(17, 0));
        timer.restart(at(9, 10, 0));
        assert_eq!(timer.next_event(), &at(9, 25, 0));
        assert_eq!(timer.remaining(&at(9, 20, 0)), SignedDuration::from_mins(5));
    }

    #[test]
    fn reconfigure_keeps_anchor() {
        let mut timer = Timer::start(at(9, 0, 0), SignedDuration::from_mins(15), t(17, 0));
        timer.reconfigure(&at(9, 7, 0), SignedDuration::from_mins(10), t(12, 0));
        assert_eq!(timer.next_event(), &at(9, 10, 0));
        assert_eq!(timer.end_at(), &at(12, 0, 0));
    }

    #[test]
    fn suspend_collapses_missed_reminders() {
        let mut timer = Timer::start(at(9, 0, 0), SignedDuration::from_mins(15), t(17, 0));
        assert_eq!(timer.tick(&at(11, 3, 0)), Some(Event::Reminder));
        assert_eq!(timer.next_event(), &at(11, 15, 0));
        // Woke up after the end time: straight to the final reminder.
        assert_eq!(timer.tick(&at(18, 0, 0)), Some(Event::Finished));
    }

    #[test]
    fn formats_countdown() {
        assert_eq!(format_countdown(SignedDuration::from_secs(754)), "12:34");
        assert_eq!(format_countdown(SignedDuration::from_secs(5)), "00:05");
        assert_eq!(format_countdown(SignedDuration::from_secs(3723)), "1:02:03");
        assert_eq!(format_countdown(SignedDuration::from_secs(-3)), "00:00");
    }
}
