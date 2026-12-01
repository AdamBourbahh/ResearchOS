//! Focus (pomodoro) statistics and the `.researchos/focus.jsonl` line format.

use core_domain::planner::{DayMinutes, FocusSession, FocusStats};
use core_domain::{UnixMillis, WorkspaceId};

use crate::date;

/// Statistics from `sessions` at instant `now`. Only completed sessions count; a session
/// belongs to the local day it started on. `week_min` is Monday through today.
pub fn stats(sessions: &[FocusSession], now: UnixMillis, tz_offset_min: i32) -> FocusStats {
    use std::collections::HashMap;
    let today = date::local_date_of(now, tz_offset_min);
    let today_n = date::days_of(&today).unwrap_or(0);
    let mut by_day: HashMap<i64, u32> = HashMap::new();
    let mut total_min = 0_u32;
    let mut count = 0_u32;
    for s in sessions.iter().filter(|s| s.completed) {
        let day = date::days_of(&date::local_date_of(s.start, tz_offset_min)).unwrap_or(0);
        *by_day.entry(day).or_default() += s.minutes;
        total_min = total_min.saturating_add(s.minutes);
        count += 1;
    }
    let minutes_on = |d: i64| by_day.get(&d).copied().unwrap_or(0);
    let last7 = (0..7)
        .map(|i| {
            let d = today_n - 6 + i;
            DayMinutes {
                date: date::date_of_days(d),
                minutes: minutes_on(d),
            }
        })
        .collect();
    let dow = (today_n + 3).rem_euclid(7); // 0 = Monday
    let week_min = (0..=dow).map(|i| minutes_on(today_n - i)).sum();
    let mut cursor = if by_day.contains_key(&today_n) {
        today_n
    } else {
        today_n - 1
    };
    let mut streak_days = 0;
    while by_day.contains_key(&cursor) {
        streak_days += 1;
        cursor -= 1;
    }
    FocusStats {
        today_min: minutes_on(today_n),
        week_min,
        streak_days,
        total_min,
        sessions: count,
        last7,
    }
}

/// One JSONL record (with trailing newline) for appending to the log.
pub fn log_line(session: &FocusSession) -> Result<String, serde_json::Error> {
    let mut line = serde_json::to_string(session)?;
    line.push('\n');
    Ok(line)
}

/// Parse a whole log. Blank, malformed and half-written lines are skipped (the last line of
/// an append-only file may be partial); every session is attributed to `workspace`.
pub fn parse_log(text: &str, workspace: &WorkspaceId) -> Vec<FocusSession> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.is_empty() {
                return None;
            }
            let mut v: serde_json::Value = serde_json::from_str(l).ok()?;
            v.as_object_mut()?
                .insert("workspace".into(), workspace.as_str().into());
            serde_json::from_value(v).ok()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws() -> WorkspaceId {
        "ws".parse().unwrap()
    }

    fn session(date: &str, minute: u32, minutes: u32, completed: bool) -> FocusSession {
        let start = date::local_ms(date, minute, 0).unwrap();
        FocusSession {
            workspace: ws(),
            start,
            end: start + i64::from(minutes) * 60_000,
            minutes,
            completed,
            task: None,
        }
    }

    // Wednesday 2026-11-25 12:00 UTC.
    fn now() -> UnixMillis {
        date::local_ms("2026-11-25", 720, 0).unwrap()
    }

    #[test]
    fn stats_count_today_week_total_and_last7() {
        let sessions = vec![
            session("2026-11-25", 600, 25, true),
            session("2026-11-25", 700, 25, true),
            session("2026-11-25", 800, 10, false), // not completed
            session("2026-11-24", 600, 30, true),
            session("2026-11-23", 600, 20, true),
            session("2026-11-22", 600, 40, true), // Sunday: previous week
        ];
        let s = stats(&sessions, now(), 0);
        assert_eq!(s.today_min, 50);
        assert_eq!(s.week_min, 100);
        assert_eq!(s.total_min, 140);
        assert_eq!(s.sessions, 5);
        assert_eq!(s.streak_days, 4);
        assert_eq!(s.last7.len(), 7);
        assert_eq!(s.last7[0].date, "2026-11-19");
        assert_eq!(s.last7[6].date, "2026-11-25");
        assert_eq!(s.last7[6].minutes, 50);
        assert_eq!(s.last7[3].minutes, 40);
    }

    #[test]
    fn streak_counts_from_yesterday_when_today_is_empty_and_breaks_on_gaps() {
        let sessions = vec![
            session("2026-11-24", 600, 25, true),
            session("2026-11-23", 600, 25, true),
            session("2026-11-21", 600, 25, true),
        ];
        assert_eq!(stats(&sessions, now(), 0).streak_days, 2);
        let old = vec![session("2026-11-20", 600, 25, true)];
        assert_eq!(stats(&old, now(), 0).streak_days, 0);
        let empty = stats(&[], now(), 0);
        assert_eq!(
            (empty.total_min, empty.streak_days, empty.last7.len()),
            (0, 0, 7)
        );
    }

    #[test]
    fn days_follow_the_local_timezone() {
        // 23:30 UTC on the 24th is the 25th in UTC+1.
        let s = vec![session("2026-11-24", 23 * 60 + 30, 25, true)];
        assert_eq!(stats(&s, now(), 0).today_min, 0);
        assert_eq!(stats(&s, now(), 60).today_min, 25);
    }

    #[test]
    fn log_lines_round_trip_and_tolerate_partial_tail() {
        let a = session("2026-11-25", 600, 25, true);
        let b = session("2026-11-24", 600, 30, false);
        let mut text = log_line(&a).unwrap() + &log_line(&b).unwrap();
        assert!(text.ends_with('\n'));
        text.push_str("\n{\"start\":1,\"en"); // crashed mid-append
        text.insert_str(0, "garbage\n");
        let parsed = parse_log(&text, &ws());
        assert_eq!(parsed, vec![a, b]);
    }

    #[test]
    fn parse_log_reassigns_the_workspace() {
        let mut a = session("2026-11-25", 600, 25, true);
        a.workspace = "old-id".parse().unwrap();
        let parsed = parse_log(&log_line(&a).unwrap(), &ws());
        assert_eq!(parsed[0].workspace, ws());
    }
}
