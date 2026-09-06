//! Разбор времени контракта: RFC 3339 с любым смещением (`Z`, `+03:00`), доли секунды допустимы.

use chrono::{DateTime, FixedOffset, Utc};

pub fn parse_ts(s: &str) -> Option<DateTime<FixedOffset>> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    DateTime::parse_from_rfc3339(t)
        .ok()
        .or_else(|| DateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S%.f%:z").ok())
        .or_else(|| DateTime::parse_from_str(t, "%Y-%m-%d %H:%M:%S%:z").ok())
}

/// Unix-миллисекунды по часам ПК.
pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

/// Текущее время как RFC 3339 в локальном смещении.
pub fn now_rfc3339() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub fn to_ms(dt: &DateTime<FixedOffset>) -> i64 {
    dt.timestamp_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_and_z() {
        let a = parse_ts("2026-09-05T12:41:00+03:00").unwrap();
        let b = parse_ts("2026-09-05T09:41:00Z").unwrap();
        assert_eq!(to_ms(&a), to_ms(&b));
        assert!(parse_ts("2026-09-05T09:41:00.123Z").is_some());
        assert!(parse_ts("вчера").is_none());
        assert!(parse_ts("").is_none());
    }
}
