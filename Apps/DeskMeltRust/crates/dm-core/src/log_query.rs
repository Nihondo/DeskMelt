//! Picks lines out of a server log for the `requestLogs` message (protocol 23): the newest lines that match, with
//! hard limits so that one answer stays small. The Windows server's log has one line per event, starting with the
//! local time `YYYY-MM-DD HH:MM:SS.mmm`; a line without that prefix belongs to the line before it.

pub const DEFAULT_LINES: usize = 200;
pub const MAX_LINES: usize = 1000;
/// Longer lines are cut (on a character boundary) and end with `…`.
pub const MAX_LINE_CHARS: usize = 2000;
/// The whole answer; the oldest lines are dropped first.
pub const MAX_BYTES: usize = 256 * 1024;
/// How much of the end of a log file is looked at.
pub const MAX_TAIL_BYTES: u64 = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub lines: Vec<String>,
    /// Matching lines were left out (older ones, over a limit).
    pub truncated: bool,
}

/// Seconds since 1970-01-01 of a calendar time read as if it were UTC, so that only differences mean anything: the log
/// holds local time without an offset, and `now` comes from the same clock.
pub fn local_seconds(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> i64 {
    // Howard Hinnant's days_from_civil.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let year_of_era = y - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    days * 86_400 + hour * 3600 + minute * 60 + second
}

/// The time at the start of a log line, in `local_seconds` terms.
pub fn line_seconds(line: &str) -> Option<i64> {
    let bytes = line.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let number = |from: usize, to: usize| -> Option<i64> {
        let part = line.get(from..to)?;
        if part.bytes().all(|b| b.is_ascii_digit()) { part.parse().ok() } else { None }
    };
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b' ' || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    Some(local_seconds(number(0, 4)?, number(5, 7)?, number(8, 10)?, number(11, 13)?, number(14, 16)?, number(17, 19)?))
}

fn shorten(line: &str) -> String {
    if line.chars().count() <= MAX_LINE_CHARS {
        return line.to_string();
    }
    let mut cut: String = line.chars().take(MAX_LINE_CHARS).collect();
    cut.push('…');
    cut
}

/// The newest `max_lines` lines of `text` (at most `MAX_LINES`, `DEFAULT_LINES` when none) that are not older than
/// `since_seconds` before `now` and contain `contains` (case-insensitive). Oldest first, like the file.
// parity: P-log-query
pub fn select(text: &str, now: i64, since_seconds: Option<f64>, contains: Option<&str>, max_lines: Option<usize>) -> Selection {
    let limit = max_lines.unwrap_or(DEFAULT_LINES).clamp(1, MAX_LINES);
    // `as` saturates a huge window to i64::MAX, and the subtraction must not overflow either (review P3).
    let cutoff = since_seconds.filter(|s| s.is_finite() && *s >= 0.0).map(|s| now.saturating_sub(s.ceil() as i64));
    let needle = contains.map(str::to_lowercase).filter(|n| !n.is_empty());
    let mut matching: Vec<&str> = Vec::new();
    let mut current_time: Option<i64> = None;
    for line in text.lines() {
        if let Some(time) = line_seconds(line) {
            current_time = Some(time);
        }
        // Before the first timestamped line nothing is known; with a time window such lines are left out.
        if cutoff.is_some_and(|cutoff| current_time.is_none_or(|time| time < cutoff)) {
            continue;
        }
        if needle.as_ref().is_some_and(|needle| !line.to_lowercase().contains(needle)) {
            continue;
        }
        matching.push(line);
    }
    let mut truncated = matching.len() > limit;
    let mut lines: Vec<String> = matching[matching.len().saturating_sub(limit)..].iter().map(|l| shorten(l)).collect();
    let mut bytes: usize = lines.iter().map(|l| l.len() + 1).sum();
    let mut drop = 0;
    while bytes > MAX_BYTES && drop < lines.len() {
        bytes -= lines[drop].len() + 1;
        drop += 1;
        truncated = true;
    }
    lines.drain(..drop);
    Selection { lines, truncated }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "2026-11-14 10:00:00.100 starting\n\
2026-11-14 10:00:30.000 client connected\n\
  detail of the connection\n\
2026-11-14 10:05:00.000 window opened\n\
2026-11-14 10:05:10.500 ERROR capture failed";

    fn now() -> i64 {
        local_seconds(2026, 11, 14, 10, 6, 0)
    }

    #[test]
    fn reads_the_timestamp_of_a_line_only_when_it_is_complete() {
        assert_eq!(line_seconds("2026-11-14 10:05:10.500 x"), Some(local_seconds(2026, 11, 14, 10, 5, 10)));
        assert_eq!(line_seconds("  detail"), None);
        assert_eq!(line_seconds("2026-11-14T10:05:10 x"), None);
        assert_eq!(line_seconds("2026-11-14 10:05"), None);
    }

    #[test]
    fn local_seconds_counts_across_midnight_and_leap_days() {
        assert_eq!(local_seconds(2026, 3, 1, 0, 0, 0) - local_seconds(2026, 2, 28, 0, 0, 0), 86_400);
        assert_eq!(local_seconds(2026, 1, 1, 0, 0, 0) - local_seconds(2025, 12, 31, 23, 59, 59), 1);
        assert_eq!(local_seconds(2028, 3, 1, 0, 0, 0) - local_seconds(2028, 2, 28, 0, 0, 0), 2 * 86_400);
        assert_eq!(local_seconds(1970, 1, 1, 0, 0, 0), 0);
    }

    /// The cases of `Tests/Fixtures/server/log-query.json`, run by the Mac server's `ServerLogReaderTests` too.
    #[test]
    fn shared_cases() {
        let text = include_str!("../../../../../Packages/DeskMeltKit/Tests/Fixtures/server/log-query.json");
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        let now = line_seconds(fixture["now"].as_str().unwrap()).unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let log = if let Some(lines) = case["lines"].as_array() {
                lines.iter().map(|l| l.as_str().unwrap()).collect::<Vec<_>>().join("\n")
            } else {
                let g = &case["generate"];
                let fill = g["fill"].as_str().unwrap_or("").repeat(g["fillCount"].as_u64().unwrap_or(0) as usize);
                (0..g["count"].as_u64().unwrap())
                    .map(|i| {
                        let index = if g["withIndex"].as_bool().unwrap_or(false) { i.to_string() } else { String::new() };
                        format!("{} {}{index}{fill}\n", g["at"].as_str().unwrap(), g["prefix"].as_str().unwrap())
                    })
                    .collect()
            };
            let query = &case["query"];
            let picked = select(&log, now, query["sinceSeconds"].as_f64(), query["contains"].as_str(),
                                query["maxLines"].as_u64().map(|n| n as usize));
            let want = &case["expected"];
            assert_eq!(picked.truncated, want["truncated"].as_bool().unwrap(), "{name}");
            if let Some(lines) = want["lines"].as_array() {
                assert_eq!(picked.lines, lines.iter().map(|l| l.as_str().unwrap()).collect::<Vec<_>>(), "{name}");
            }
            if let Some(count) = want["count"].as_u64() {
                assert_eq!(picked.lines.len() as u64, count, "{name}");
            }
            if let Some(last) = want["last"].as_str() {
                assert_eq!(picked.lines.last().map(String::as_str), Some(last), "{name}");
            }
            if let Some(chars) = want["firstScalars"].as_u64() {
                assert_eq!(picked.lines[0].chars().count() as u64, chars, "{name}");
                assert!(picked.lines[0].ends_with(want["firstSuffix"].as_str().unwrap()), "{name}");
            }
        }
    }

    #[test]
    fn a_time_window_counts_a_line_without_a_timestamp_with_the_line_before_it() {
        // 60 s before 10:06:00 is 10:05:00: only the last two timestamped lines are in.
        let recent = select(LOG, now(), Some(60.0), None, None);
        assert_eq!(recent.lines.len(), 2);
        // 5.5 minutes reach 10:00:30 and with it the continuation line.
        let wider = select(LOG, now(), Some(330.0), None, None);
        assert_eq!(wider.lines.len(), 4);
        assert!(wider.lines.contains(&"detail of the connection".to_string()));
    }
}
