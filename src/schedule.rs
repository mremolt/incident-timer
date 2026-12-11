//! Pure time logic: parsing durations / clock times and computing reminder times.

use anyhow::{Result, bail};
use chrono::{DateTime, Days, NaiveTime, TimeDelta, TimeZone};

/// Parses `90s`, `15m`, `1h30m`, `1h30m15s`, or a bare number (= minutes).
pub fn parse_duration(input: &str) -> Result<TimeDelta> {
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
    TimeDelta::try_seconds(secs).ok_or_else(invalid)
}

/// Formats a duration compactly, e.g. `1h 30m`, `15m`, `45s`.
pub fn format_duration(d: TimeDelta) -> String {
    let total = d.num_seconds();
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
pub fn parse_time_of_day(input: &str) -> Result<NaiveTime> {
    NaiveTime::parse_from_str(input.trim(), "%H:%M")
        .map_err(|_| anyhow::anyhow!("invalid end time \"{input}\" (use 24h HH:MM, e.g. 17:30)"))
}

/// The next occurrence of `end` strictly after `now`: today if still ahead,
/// otherwise tomorrow (so night shifts like 22:00 -> 06:00 work).
/// If `end` falls into a DST gap, the first valid instant after it is used.
pub fn resolve_end<Tz: TimeZone>(now: &DateTime<Tz>, end: NaiveTime) -> DateTime<Tz> {
    let tz = now.timezone();
    for day_offset in 0..=2 {
        let date = now.date_naive() + Days::new(day_offset);
        let mut local = date.and_time(end);
        // Step forward out of a DST gap (at most a couple of hours).
        for _ in 0..8 {
            if let Some(candidate) = tz.from_local_datetime(&local).earliest() {
                if candidate > *now {
                    return candidate;
                }
                break;
            }
            local += TimeDelta::minutes(30);
        }
    }
    unreachable!("an end time within the next two days always exists")
}

/// First reminder time strictly after `now`, on the grid `start + n * interval`.
/// Anchoring on `start` avoids drift and skips reminders missed during suspend.
pub fn next_reminder<Tz: TimeZone>(
    start: &DateTime<Tz>,
    interval: TimeDelta,
    now: &DateTime<Tz>,
) -> DateTime<Tz> {
    let elapsed = now.clone().signed_duration_since(start.clone());
    let n = if elapsed < TimeDelta::zero() {
        1
    } else {
        elapsed.num_milliseconds() / interval.num_milliseconds() + 1
    };
    let n = i32::try_from(n).unwrap_or(i32::MAX);
    start.clone() + interval * n
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn t(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    fn at(h: u32, m: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 11, h, m, s).unwrap()
    }

    #[test]
    fn parses_durations() {
        assert_eq!(parse_duration("15m").unwrap(), TimeDelta::minutes(15));
        assert_eq!(parse_duration("15").unwrap(), TimeDelta::minutes(15));
        assert_eq!(parse_duration("90s").unwrap(), TimeDelta::seconds(90));
        assert_eq!(parse_duration("1h30m").unwrap(), TimeDelta::minutes(90));
        assert_eq!(
            parse_duration(" 1H5M10S ").unwrap(),
            TimeDelta::seconds(3910)
        );
    }

    #[test]
    fn rejects_bad_durations() {
        for bad in [
            "", "0", "0m", "m", "15x", "1m1h", "1h1h", "15m3", "-5m", "1.5h",
        ] {
            assert!(parse_duration(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(TimeDelta::minutes(90)), "1h 30m");
        assert_eq!(format_duration(TimeDelta::minutes(15)), "15m");
        assert_eq!(format_duration(TimeDelta::seconds(45)), "45s");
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
        assert_eq!(end, Utc.with_ymd_and_hms(2026, 12, 12, 6, 0, 0).unwrap());
        // Exactly now also rolls over to tomorrow.
        let end = resolve_end(&at(17, 0, 0), t(17, 0));
        assert_eq!(end, Utc.with_ymd_and_hms(2026, 12, 12, 17, 0, 0).unwrap());
    }

    #[test]
    fn reminders_follow_grid() {
        let start = at(8, 0, 0);
        let i = TimeDelta::minutes(15);
        assert_eq!(next_reminder(&start, i, &start), at(8, 15, 0));
        assert_eq!(next_reminder(&start, i, &at(8, 14, 59)), at(8, 15, 0));
        assert_eq!(next_reminder(&start, i, &at(8, 15, 0)), at(8, 30, 0));
        // After a long suspend, missed slots are skipped.
        assert_eq!(next_reminder(&start, i, &at(10, 7, 0)), at(10, 15, 0));
        // Clock jumped backwards: still schedule the first slot.
        assert_eq!(next_reminder(&start, i, &at(7, 0, 0)), at(8, 15, 0));
    }
}
