//! The date arithmetic the service loaders do, with the box's offset passed in.
use chrono::{DateTime, NaiveDate, NaiveDateTime};

/// Milliseconds since the epoch, as a browser's `Date.parse` reads the forms
/// these services send: a zoned timestamp as given, a bare timestamp in the
/// box's zone, a bare date at UTC midnight.
pub(super) fn parse_ms(s: &str, offset_seconds: i32) -> Option<i64> {
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.timestamp_millis());
    }
    for form in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M"] {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, form) {
            return Some(t.and_utc().timestamp_millis() - i64::from(offset_seconds) * 1000);
        }
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|t| t.and_utc().timestamp_millis())
}

/// `YYYY-MM-DD` of an instant in the box's zone.
pub(super) fn local_day(ms: i64, offset_seconds: i32) -> String {
    DateTime::from_timestamp_millis(ms + i64::from(offset_seconds) * 1000)
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// Whole days since a stamp, never negative; null for a missing or unreadable one.
pub(super) fn days_since(stamp: Option<&str>, now: i64, offset_seconds: i32) -> Option<i64> {
    let t = parse_ms(stamp.filter(|s| !s.is_empty())?, offset_seconds)?;
    Some(((now - t) as f64 / 86_400_000.).floor().max(0.) as i64)
}

/// The loaders' relative time in words.
pub(super) fn since(seconds: f64) -> String {
    if !seconds.is_finite() {
        return "—".into();
    }
    let r = |unit: f64| (seconds / unit).round() as i64;
    match seconds {
        s if s < 45. => "just now".into(),
        s if s < 5400. => format!("{} min ago", r(60.)),
        s if s < 172_800. => format!("{}h ago", r(3600.)),
        s if s < 63_072_000. => format!("{}d ago", r(86_400.)),
        _ => format!("{}y ago", r(31_536_000.)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browser_forms() {
        assert_eq!(parse_ms("1970-01-01", -10800), Some(0));
        assert_eq!(parse_ms("1970-01-01T00:00:00", -10800), Some(10_800_000));
        assert_eq!(parse_ms("1970-01-01T00:00:00.5Z", 0), Some(500));
        assert_eq!(local_day(0, -10800), "1969-12-31");
        assert_eq!(since(89.), "1 min ago");
        assert_eq!(since(90.), "2 min ago");
    }
}
