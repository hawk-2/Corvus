use chrono::{DateTime, Datelike, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use prost_types::Timestamp;

/// Returns an instant only when the upstream value identifies one unambiguously.
pub fn timestamp(value: Option<&str>, timezone: Tz) -> Option<Timestamp> {
    let value = value?.trim();
    let instant = if let Ok(absolute) = DateTime::parse_from_rfc3339(value) {
        absolute.with_timezone(&Utc)
    } else {
        let local = NaiveDateTime::parse_from_str(value, "%m/%d/%Y %I:%M %p").ok()?;
        timezone
            .from_local_datetime(&local)
            .single()?
            .with_timezone(&Utc)
    };
    let nanos = instant.timestamp_subsec_nanos();
    ((1..=9999).contains(&instant.year()) && nanos < 1_000_000_000).then(|| Timestamp {
        seconds: instant.timestamp(),
        nanos: nanos as i32,
    })
}
