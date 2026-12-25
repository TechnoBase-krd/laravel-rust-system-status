//! Times are stored in UTC. The page, the reports and the alerts show them in `timezone`.

use laravel::time::civil::Date;
use laravel::time::{Dates, SignedDuration, Timestamp, ToSpan, ZonedDateTime};

use crate::config::settings;
use crate::texts;

pub fn now() -> Timestamp {
    laravel::now().timestamp()
}

pub fn minutes(count: i64) -> SignedDuration {
    SignedDuration::from_mins(count)
}

pub fn days(count: i64) -> SignedDuration {
    SignedDuration::from_hours(count * 24)
}

pub fn from_unix(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).unwrap_or(Timestamp::UNIX_EPOCH)
}

pub fn local(at: Timestamp) -> ZonedDateTime {
    at.to_zoned_datetime(settings().timezone.clone())
}

pub fn today() -> Date {
    local(now()).date()
}

/// When a local day starts.
pub fn start_of(day: Date) -> Timestamp {
    day.to_zoned_datetime(settings().timezone.clone())
        .map_or(Timestamp::UNIX_EPOCH, |start| start.timestamp())
}

pub fn plus_days(day: Date, count: i64) -> Date {
    day.saturating_add(count.days())
}

pub fn minute(at: Timestamp) -> String {
    local(at).format("%Y-%m-%d %H:%M")
}

pub fn second(at: Timestamp) -> String {
    local(at).format("%Y-%m-%d %H:%M:%S")
}

pub fn clock(at: Timestamp) -> String {
    local(at).format("%H:%M")
}

/// With the offset, such as `2026-12-25T09:30:00+03:00`.
pub fn iso(at: Timestamp) -> String {
    local(at).format("%Y-%m-%dT%H:%M:%S%:z")
}

pub fn minutes_between(from: Timestamp, to: Timestamp) -> i64 {
    (to.as_second() - from.as_second()) / 60
}

/// "5 minutes ago", in the language of the visitor.
pub fn ago(at: Timestamp) -> String {
    let seconds = (now().as_second() - at.as_second()).max(0);
    let (count, one, many) = unit(seconds);
    if seconds < 1 {
        return texts::translate("just now");
    }

    let text = if count == 1 {
        format!("{one} ago")
    } else {
        format!("{many} ago")
    };

    texts::translate(&text).replace(":count", &count.to_string())
}

/// "5 minutes", in the language of the visitor.
pub fn length(seconds: i64) -> String {
    let (count, one, many) = unit(seconds.max(1));

    texts::translate(if count == 1 { one } else { many }).replace(":count", &count.to_string())
}

fn unit(seconds: i64) -> (i64, &'static str, &'static str) {
    match seconds {
        ..60 => (seconds, "1 second", ":count seconds"),
        60..3_600 => (seconds / 60, "1 minute", ":count minutes"),
        3_600..86_400 => (seconds / 3_600, "1 hour", ":count hours"),
        _ => (seconds / 86_400, "1 day", ":count days"),
    }
}

/// The length of an outage in an alert: "45 min", "1 h 5 min", "2 d 3 h".
pub fn duration(minutes: i64) -> String {
    let minutes = minutes.max(1);
    let two = |first: i64, unit: &str, second: i64, rest: &str| {
        if second == 0 {
            format!("{first} {unit}")
        } else {
            format!("{first} {unit} {second} {rest}")
        }
    };

    match minutes {
        ..60 => format!("{minutes} min"),
        60..1_440 => two(minutes / 60, "h", minutes % 60, "min"),
        _ => two(minutes / 1_440, "d", minutes % 1_440 / 60, "h"),
    }
}

#[cfg(test)]
mod tests {
    use super::duration;

    #[test]
    fn an_outage_has_a_short_length() {
        for (minutes, text) in [
            (0, "1 min"),
            (45, "45 min"),
            (60, "1 h"),
            (65, "1 h 5 min"),
            (3_060, "2 d 3 h"),
        ] {
            assert_eq!(duration(minutes), text);
        }
    }
}
