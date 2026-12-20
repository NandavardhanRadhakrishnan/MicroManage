//! Timestamps as milliseconds since the Unix epoch, UTC.

/// Milliseconds since 1970-01-01T00:00:00Z.
pub type Ts = i64;

/// Parses an RFC 3339 timestamp such as `2026-11-02T09:00:03.000Z`.
pub fn parse_ts(s: &str) -> Option<Ts> {
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rfc3339_with_millis() {
        assert_eq!(parse_ts("1970-01-01T00:00:01.500Z"), Some(1500));
        assert_eq!(
            parse_ts("2026-11-02T10:00:00+01:00"),
            parse_ts("2026-11-02T09:00:00Z")
        );
        assert_eq!(parse_ts("yesterday"), None);
    }
}
