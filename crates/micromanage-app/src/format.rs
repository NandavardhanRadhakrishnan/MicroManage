//! Turns core's numbers into text. Formatting only: nothing here computes a
//! metric.

use chrono::{Local, TimeZone};
use micromanage_core::time::Ts;

/// `MM:SS`, or `HH:MM:SS` from one hour (tokens.md). Negative is shown as 0.
pub fn duration(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// `1,584,670`.
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Dollars with two decimals, without the sign: the column says "est. $".
pub fn dollars(d: f64) -> String {
    format!("{d:.2}")
}

/// `20 Dec, 13:51` in local time.
pub fn day_time(ts: Ts) -> String {
    local(ts).map_or_else(String::new, |t| t.format("%-d %b, %H:%M").to_string())
}

/// `13:51` in local time.
pub fn clock(ts: Ts) -> String {
    local(ts).map_or_else(String::new, |t| t.format("%H:%M").to_string())
}

/// `13:51:07` in local time.
pub fn clock_secs(ts: Ts) -> String {
    local(ts).map_or_else(String::new, |t| t.format("%H:%M:%S").to_string())
}

fn local(ts: Ts) -> Option<chrono::DateTime<Local>> {
    Local.timestamp_millis_opt(ts).single()
}

/// The first line of a prompt, for a one-line cell.
pub fn one_line(text: &str) -> &str {
    text.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
}

/// `~/.claude/...` when the path is under the home directory.
pub fn short_path(path: &str, home: Option<&str>) -> String {
    let norm = |p: &str| p.replace('\\', "/");
    let p = norm(path);
    if let Some(h) = home.map(norm).filter(|h| !h.is_empty())
        && let Some(rest) = p.strip_prefix(h.trim_end_matches('/'))
    {
        return format!("~{rest}");
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(duration(0), "00:00");
        assert_eq!(duration(2_594_999), "43:14");
        assert_eq!(duration(5_410_000), "01:30:10");
        assert_eq!(duration(-5), "00:00");
    }

    #[test]
    fn counts() {
        assert_eq!(count(0), "0");
        assert_eq!(count(999), "999");
        assert_eq!(count(1_000), "1,000");
        assert_eq!(count(1_584_670), "1,584,670");
    }

    #[test]
    fn one_line_skips_blank_lines() {
        assert_eq!(one_line("\n  Fix it\nmore"), "Fix it");
        assert_eq!(one_line(""), "");
    }

    #[test]
    fn short_paths() {
        assert_eq!(
            short_path("C:\\Users\\u\\.claude\\x.jsonl", Some("C:\\Users\\u")),
            "~/.claude/x.jsonl"
        );
        assert_eq!(short_path("/tmp/x", Some("/home/u")), "/tmp/x");
        assert_eq!(short_path("/tmp/x", None), "/tmp/x");
    }
}
