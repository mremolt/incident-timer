//! Pure time logic: parsing durations / clock times and computing reminder times.

use anyhow::{Result, bail};
use jiff::{SignedDuration, ZonedDateTime, civil::Date, civil::Time};

/// Longest accepted interval. The end time is always less than a day away, so
/// longer intervals are meaningless, and huge ones would overflow date math.
const MAX_INTERVAL_SECS: i64 = 24 * 3600;

/// Parses `90s`, `15m`, `1h30m`, `1h30m15s`, or a bare number (= minutes),
/// up to 24 hours.
pub fn parse_duration(input: &str) -> Result<SignedDuration> {
    let s = input.trim().to_ascii_lowercase();
    let invalid = || {
        anyhow::anyhow!(
            "invalid duration \"{input}\" (use e.g. 15m, 1h30m, 90s or a plain number of minutes)"
        )
    };

    if s.is_empty() {
        return Err(invalid());
    }

    let secs: i64 = if s.bytes().all(|b| b.is_ascii_digit()) {
        s.parse::<i64>().map_err(|_| invalid())? * 60
    } else {
        let mut total = 0i64;
        let mut number = String::new();
        let mut last_unit_rank = 0; // enforce h -> m -> s order, each at most once
        for c in s.chars() {
            if c.is_ascii_digit() {
                number.push(c);
                continue;
            }
            let (factor, rank) = match c {
                'h' => (3600, 1),
                'm' => (60, 2),
                's' => (1, 3),
                _ => return Err(invalid()),
            };
            if number.is_empty() || rank <= last_unit_rank {
                return Err(invalid());
            }
            let n: i64 = number.parse().map_err(|_| invalid())?;
            total = n
                .checked_mul(factor)
                .and_then(|v| total.checked_add(v))
                .ok_or_else(invalid)?;
            number.clear();
            last_unit_rank = rank;
        }
        if !number.is_empty() {
            return Err(invalid());
        }
        total
    };

    if secs <= 0 {
        bail!("duration \"{input}\" must be greater than zero");
    }
    if secs > MAX_INTERVAL_SECS {
        bail!("duration \"{input}\" must be at most 24h");
    }
    Ok(SignedDuration::from_secs(secs))
}

/// Formats a duration compactly, e.g. `1h 30m`, `15m`, `45s`.
pub fn format_duration(d: SignedDuration) -> String {
    let total = d.as_secs();
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    let parts: Vec<String> = [(h, "h"), (m, "m"), (s, "s")]
        .into_iter()
        .filter(|(v, _)| *v > 0)
        .map(|(v, u)| format!("{v}{u}"))
        .collect();
    if parts.is_empty() {
        "0s".into()
    } else {
        parts.join(" ")
    }
}

/// Parses a 24h clock time like `17:00` or `7:30`.
pub fn parse_time_of_day(input: &str) -> Result<Time> {
    Time::strptime("%H:%M", input.trim())
        .map_err(|_| anyhow::anyhow!("invalid end time \"{input}\" (use 24h HH:MM, e.g. 17:30)"))
}

/// The next occurrence of `end` strictly after `now`: today if still ahead,
/// otherwise tomorrow (so night shifts like 22:00 -> 06:00 work).
/// DST: an `end` inside a gap is shifted forward by the gap length
/// (02:30 -> 03:30); inside a fold the earlier instant is used.
pub fn resolve_end(now: &ZonedDateTime, end: Time) -> ZonedDateTime {
    let at_end = |date: Date| {
        date.to_datetime(end)
            .to_zoned_datetime(now.time_zone().clone())
            .expect("dates next to today are within jiff's supported range")
    };
    let today = at_end(now.date());
    if today > *now {
        return today;
    }
    at_end(
        now.date()
            .tomorrow()
            .expect("dates next to today are within jiff's supported range"),
    )
}

/// First reminder time strictly after `now`, on the grid `start + n * interval`.
/// Anchoring on `start` avoids drift and skips reminders missed during suspend.
pub fn next_reminder(
    start: &ZonedDateTime,
    interval: SignedDuration,
    now: &ZonedDateTime,
) -> ZonedDateTime {
    let elapsed = now.duration_since(start);
    let n = if elapsed.is_negative() {
        1
    } else {
        elapsed.as_millis() / interval.as_millis() + 1
    };
    let n = i32::try_from(n).unwrap_or(i32::MAX);
    start + interval * n
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, time};
    use jiff::tz::TimeZone;

    fn t(h: i8, m: i8) -> Time {
        time(h, m, 0, 0)
    }

    fn on(day: i8, h: i8, m: i8, s: i8) -> ZonedDateTime {
        date(2026, 12, day)
            .at(h, m, s, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
    }

    fn at(h: i8, m: i8, s: i8) -> ZonedDateTime {
        on(11, h, m, s)
    }

    fn berlin(month: i8, day: i8, h: i8, m: i8) -> ZonedDateTime {
        date(2026, month, day)
            .at(h, m, 0, 0)
            .in_tz("Europe/Berlin")
            .unwrap()
    }

    #[test]
    fn parses_durations() {
        assert_eq!(
            parse_duration("24h").unwrap(),
            SignedDuration::from_hours(24)
        );
        assert_eq!(
            parse_duration("15m").unwrap(),
            SignedDuration::from_mins(15)
        );
        assert_eq!(parse_duration("15").unwrap(), SignedDuration::from_mins(15));
        assert_eq!(
            parse_duration("90s").unwrap(),
            SignedDuration::from_secs(90)
        );
        assert_eq!(
            parse_duration("1h30m").unwrap(),
            SignedDuration::from_mins(90)
        );
        assert_eq!(
            parse_duration(" 1H5M10S ").unwrap(),
            SignedDuration::from_secs(3910)
        );
    }

    #[test]
    fn rejects_bad_durations() {
        for bad in [
            "",
            "0",
            "0m",
            "m",
            "15x",
            "1m1h",
            "1h1h",
            "15m3",
            "-5m",
            "1.5h",
            "24h1s",
            "1441",
            "99999999h",
        ] {
            assert!(parse_duration(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(SignedDuration::from_mins(90)), "1h 30m");
        assert_eq!(format_duration(SignedDuration::from_mins(15)), "15m");
        assert_eq!(format_duration(SignedDuration::from_secs(45)), "45s");
    }

    #[test]
    fn parses_time_of_day() {
        assert_eq!(parse_time_of_day("17:30").unwrap(), t(17, 30));
        assert_eq!(parse_time_of_day("7:05").unwrap(), t(7, 5));
        for bad in ["24:00", "17", "17:60", "5pm", ""] {
            assert!(parse_time_of_day(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn end_later_today() {
        assert_eq!(resolve_end(&at(8, 0, 0), t(17, 0)), at(17, 0, 0));
    }

    #[test]
    fn end_earlier_means_tomorrow() {
        let end = resolve_end(&at(22, 0, 0), t(6, 0));
        assert_eq!(end, on(12, 6, 0, 0));
        // Exactly now also rolls over to tomorrow.
        let end = resolve_end(&at(17, 0, 0), t(17, 0));
        assert_eq!(end, on(12, 17, 0, 0));
    }

    #[test]
    fn reminders_follow_grid() {
        let start = at(8, 0, 0);
        let i = SignedDuration::from_mins(15);
        assert_eq!(next_reminder(&start, i, &start), at(8, 15, 0));
        assert_eq!(next_reminder(&start, i, &at(8, 14, 59)), at(8, 15, 0));
        assert_eq!(next_reminder(&start, i, &at(8, 15, 0)), at(8, 30, 0));
        // After a long suspend, missed slots are skipped.
        assert_eq!(next_reminder(&start, i, &at(10, 7, 0)), at(10, 15, 0));
        // Clock jumped backwards: still schedule the first slot.
        assert_eq!(next_reminder(&start, i, &at(7, 0, 0)), at(8, 15, 0));
    }

    #[test]
    fn end_in_dst_gap_shifts_forward() {
        // 2026-03-29: Berlin clocks jump 02:00 -> 03:00.
        let end = resolve_end(&berlin(3, 29, 0, 30), t(2, 30));
        assert_eq!(end, berlin(3, 29, 3, 30));
    }

    #[test]
    fn reminders_keep_real_interval_across_dst() {
        // 2026-10-25: Berlin clocks fall back 03:00 -> 02:00. The grid is in
        // elapsed time, so 01:45 + 30 min is the first 02:15 (CEST, +02:00).
        let start = berlin(10, 25, 1, 45);
        let i = SignedDuration::from_mins(30);
        let next = next_reminder(&start, i, &start);
        assert_eq!(next.duration_since(&start), i);
        assert_eq!(next.strftime("%H:%M %z").to_string(), "02:15 +0200");
        let after = next_reminder(&start, i, &next);
        assert_eq!(after.strftime("%H:%M %z").to_string(), "02:45 +0200");
        let after = next_reminder(&start, i, &after);
        assert_eq!(after.strftime("%H:%M %z").to_string(), "02:15 +0100");
    }
}
