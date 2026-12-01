//! iCalendar (RFC 5545) export of open tasks and the weekly schedule.
//!
//! Written by hand like Locked-In's: CRLF line ends, TEXT escaping, folding at 75 octets.
//! No time-zone database is needed: local wall-clock times are emitted with a `TZID=` parameter
//! (and `X-WR-TIMEZONE`) and no `VTIMEZONE` component; clients resolve the IANA name themselves.
//! An empty timezone yields floating times.

use core_domain::planner::{BlockKind, PlannerTask, ScheduleBlock, TaskStatus};
use core_domain::{UnixMillis, WorkspaceId};

use crate::{date, schedule};

const CRLF: &str = "\r\n";

/// Everything the export reads. `today` (local `YYYY-MM-DD`) bounds recurring blocks: the first
/// event is the first matching weekday on or after `max(today, block.from)`.
#[derive(Debug, Clone)]
pub struct IcsInput<'a> {
    pub tasks: &'a [PlannerTask],
    pub blocks: &'a [(WorkspaceId, ScheduleBlock)],
    /// IANA name (`Europe/Madrid`); empty for floating times.
    pub timezone: &'a str,
    pub today: &'a str,
    /// Used for `DTSTAMP`.
    pub now: UnixMillis,
}

/// Escape a TEXT value (RFC 5545 section 3.3.11).
pub fn escape_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push_str("\\n");
            }
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out
}

/// Fold a content line at 75 octets without splitting a UTF-8 character; continuation lines
/// start with a space that counts towards their 75 octets.
pub fn fold_line(line: &str) -> String {
    if line.len() <= 75 {
        return line.to_owned();
    }
    let mut out = String::with_capacity(line.len() + line.len() / 70 * 3);
    let mut size = 0;
    for c in line.chars() {
        let n = c.len_utf8();
        if size + n > 75 {
            out.push_str(CRLF);
            out.push(' ');
            size = 1;
        }
        out.push(c);
        size += n;
    }
    out
}

fn compact(date: &str) -> String {
    date.replace('-', "")
}

/// `20261122T103000` from a date and minutes since midnight.
fn local_stamp(date: &str, minutes: u32) -> String {
    format!("{}T{:02}{:02}00", compact(date), minutes / 60, minutes % 60)
}

fn tz_ok(tz: &str) -> bool {
    !tz.is_empty()
        && tz.len() <= 64
        && tz
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'))
}

fn block_events(
    lines: &mut Vec<String>,
    ws: &WorkspaceId,
    b: &ScheduleBlock,
    input: &IcsInput<'_>,
    tzp: &str,
    stamp: &str,
) -> Option<()> {
    schedule::validate_block(b).ok()?;
    let (start, end) = (date::parse_time(&b.start)?, date::parse_time(&b.end)?);
    let from = b
        .from
        .as_deref()
        .filter(|f| *f > input.today)
        .unwrap_or(input.today);
    if b.until.as_deref().is_some_and(|u| u < input.today) {
        return None;
    }
    let offset = (i64::from(b.day) - i64::from(date::weekday(from)?)).rem_euclid(7);
    let first = date::add_days(from, offset)?;
    if b.until.as_deref().is_some_and(|u| first.as_str() > u) {
        return None;
    }
    let byday = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"][usize::from(b.day - 1)];
    // UNTIL is UTC when DTSTART has a TZID. The day after `until` keeps the last occurrence in
    // every zone; the next weekly one is seven days later, so nothing extra is produced.
    let until = match &b.until {
        Some(u) => format!(";UNTIL={}T235959Z", compact(&date::add_days(u, 1)?)),
        None => String::new(),
    };
    let name = match (&b.subject, &b.title) {
        (Some(s), Some(t)) => format!("{s} · {t}"),
        (Some(s), None) => s.clone(),
        (None, Some(t)) => t.clone(),
        (None, None) => "Block".to_owned(),
    };
    lines.push("BEGIN:VEVENT".into());
    lines.push(format!("UID:{ws}.{}@researchos", b.id));
    lines.push(format!("DTSTAMP:{stamp}"));
    lines.push(format!("DTSTART{tzp}:{}", local_stamp(&first, start)));
    lines.push(format!("DTEND{tzp}:{}", local_stamp(&first, end)));
    lines.push(format!("RRULE:FREQ=WEEKLY;BYDAY={byday}{until}"));
    lines.push(format!("SUMMARY:{}", escape_text(&name)));
    lines.push(format!(
        "CATEGORIES:{}",
        match b.kind {
            BlockKind::Class => "Class",
            BlockKind::Activity => "Activity",
        }
    ));
    if let Some(room) = b.room.as_deref().filter(|r| !r.is_empty()) {
        lines.push(format!("LOCATION:{}", escape_text(room)));
    }
    lines.push("END:VEVENT".into());
    Some(())
}

fn task_event(lines: &mut Vec<String>, t: &PlannerTask, tzp: &str, stamp: &str) -> Option<()> {
    let due = t.due.as_deref()?;
    date::days_of(due)?;
    let summary = match &t.subject {
        Some(s) => format!("{s} · {}", t.title),
        None => t.title.clone(),
    };
    lines.push("BEGIN:VEVENT".into());
    lines.push(format!("UID:{}.{}@researchos", t.workspace, t.id));
    lines.push(format!("DTSTAMP:{stamp}"));
    match t.due_time.as_deref().and_then(date::parse_time) {
        Some(end) => {
            let start = end.saturating_sub(30);
            lines.push(format!("DTSTART{tzp}:{}", local_stamp(due, start)));
            lines.push(format!("DTEND{tzp}:{}", local_stamp(due, end)));
        }
        None => {
            lines.push(format!("DTSTART;VALUE=DATE:{}", compact(due)));
            lines.push(format!(
                "DTEND;VALUE=DATE:{}",
                compact(&date::add_days(due, 1)?)
            ));
            lines.push("TRANSP:TRANSPARENT".into());
        }
    }
    lines.push(format!("SUMMARY:{}", escape_text(&summary)));
    lines.push("CATEGORIES:Due".into());
    if !t.excerpt.is_empty() {
        lines.push(format!("DESCRIPTION:{}", escape_text(&t.excerpt)));
    }
    lines.push("BEGIN:VALARM".into());
    lines.push("ACTION:DISPLAY".into());
    lines.push(format!(
        "DESCRIPTION:{}",
        escape_text(&format!("Tomorrow: {summary}"))
    ));
    lines.push("TRIGGER:-P1D".into());
    lines.push("END:VALARM".into());
    lines.push("END:VEVENT".into());
    Some(())
}

/// Render the calendar: one weekly-recurring VEVENT per block and one VEVENT per open task
/// with a due date. Invalid blocks and undated/closed tasks are skipped.
pub fn export_ics(input: &IcsInput<'_>) -> String {
    let stamp = date::utc_stamp(input.now);
    let tz = input.timezone.trim();
    let tz = tz_ok(tz).then_some(tz);
    let tzp = tz.map_or(String::new(), |t| format!(";TZID={t}"));
    let mut lines: Vec<String> = vec![
        "BEGIN:VCALENDAR".into(),
        "VERSION:2.0".into(),
        "PRODID:-//ResearchOS//Planner//EN".into(),
        "CALSCALE:GREGORIAN".into(),
        "METHOD:PUBLISH".into(),
        "X-WR-CALNAME:ResearchOS".into(),
    ];
    if let Some(t) = tz {
        lines.push(format!("X-WR-TIMEZONE:{t}"));
    }
    for (ws, b) in input.blocks {
        block_events(&mut lines, ws, b, input, &tzp, &stamp);
    }
    for t in input.tasks.iter().filter(|t| t.status == TaskStatus::Open) {
        task_event(&mut lines, t, &tzp, &stamp);
    }
    lines.push("END:VCALENDAR".into());
    let mut out = String::new();
    for l in &lines {
        out.push_str(&fold_line(l));
        out.push_str(CRLF);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::tests::block;
    use crate::testutil::task;
    use core_domain::planner::TaskPriority;

    fn ws() -> WorkspaceId {
        "ws".parse().unwrap()
    }

    fn render(tasks: &[PlannerTask], blocks: &[(WorkspaceId, ScheduleBlock)], tz: &str) -> String {
        export_ics(&IcsInput {
            tasks,
            blocks,
            timezone: tz,
            today: "2026-11-22", // Sunday
            now: date::local_ms("2026-11-22", 600, 0).unwrap(),
        })
    }

    #[test]
    fn escapes_text_per_rfc() {
        assert_eq!(escape_text("a,b;c\\d\r\ne\nf"), "a\\,b\\;c\\\\d\\ne\\nf");
    }

    #[test]
    fn folds_at_75_octets_without_splitting_characters() {
        let line = format!("SUMMARY:{}", "é".repeat(60));
        let folded = fold_line(&line);
        for part in folded.split("\r\n") {
            assert!(part.len() <= 75, "{} octets", part.len());
        }
        assert!(folded.contains("\r\n "));
        assert_eq!(folded.replace("\r\n ", ""), line);
        assert_eq!(fold_line("short"), "short");
    }

    #[test]
    fn weekly_block_has_rrule_until_tzid_and_first_matching_weekday() {
        let mut b = block("abc", 1, "10:00", "11:30"); // Monday
        b.room = Some("Aula 3, ed. B".into());
        b.until = Some("2026-12-18".into());
        let ics = render(&[], &[(ws(), b)], "Europe/Madrid");
        assert!(ics.starts_with("BEGIN:VCALENDAR\r\n"));
        assert!(ics.ends_with("END:VCALENDAR\r\n"));
        assert!(ics.contains("X-WR-TIMEZONE:Europe/Madrid\r\n"));
        assert!(ics.contains("UID:ws.abc@researchos\r\n"));
        // Monday after Sunday 2026-11-22.
        assert!(ics.contains("DTSTART;TZID=Europe/Madrid:20261123T100000\r\n"));
        assert!(ics.contains("DTEND;TZID=Europe/Madrid:20261123T113000\r\n"));
        assert!(ics.contains("RRULE:FREQ=WEEKLY;BYDAY=MO;UNTIL=20261219T235959Z\r\n"));
        assert!(ics.contains("SUMMARY:Algebra\r\n"));
        assert!(ics.contains("CATEGORIES:Class\r\n"));
        assert!(ics.contains("LOCATION:Aula 3\\, ed. B\r\n"));
    }

    #[test]
    fn blocks_respect_term_bounds() {
        let mut ended = block("old", 1, "10:00", "11:00");
        ended.until = Some("2026-11-01".into());
        let mut future = block("fut", 3, "10:00", "11:00"); // Wednesday
        future.from = Some("2027-01-06".into());
        let ics = render(&[], &[(ws(), ended), (ws(), future)], "UTC");
        assert!(!ics.contains("UID:ws.old@"));
        assert!(ics.contains("DTSTART;TZID=UTC:20270106T100000"));
        assert!(!ics.contains("UNTIL"));
    }

    #[test]
    fn tasks_become_all_day_or_timed_events_with_alarm() {
        let mut all_day = task("t/one", Some("2026-11-30"), None, TaskPriority::Normal);
        all_day.title = "Hand in, report".into();
        all_day.subject = Some("Math".into());
        all_day.excerpt = "Line1\nLine2".into();
        let timed = task(
            "t/two",
            Some("2026-11-30"),
            Some("18:00"),
            TaskPriority::Normal,
        );
        let mut done = task("t/done", Some("2026-11-30"), None, TaskPriority::Normal);
        done.status = TaskStatus::Done;
        let undated = task("t/none", None, None, TaskPriority::Normal);
        let ics = render(&[all_day, timed, done, undated], &[], "Europe/Madrid");
        assert!(ics.contains("DTSTART;VALUE=DATE:20261130\r\n"));
        assert!(ics.contains("DTEND;VALUE=DATE:20261201\r\n"));
        assert!(ics.contains("TRANSP:TRANSPARENT\r\n"));
        assert!(ics.contains("SUMMARY:Math · Hand in\\, report\r\n"));
        assert!(ics.contains("DESCRIPTION:Line1\\nLine2\r\n"));
        assert!(ics.contains("DTSTART;TZID=Europe/Madrid:20261130T173000\r\n"));
        assert!(ics.contains("DTEND;TZID=Europe/Madrid:20261130T180000\r\n"));
        assert!(ics.contains("DTSTAMP:20261122T100000Z\r\n"));
        assert!(ics.contains("TRIGGER:-P1D\r\n"));
        assert_eq!(ics.matches("BEGIN:VEVENT").count(), 2);
    }

    #[test]
    fn empty_or_invalid_timezone_is_floating() {
        let t = task("t", Some("2026-11-30"), Some("09:00"), TaskPriority::Normal);
        for tz in ["", "bad tz;x"] {
            let ics = render(std::slice::from_ref(&t), &[], tz);
            assert!(ics.contains("DTSTART:20261130T083000\r\n"));
            assert!(!ics.contains("TZID") && !ics.contains("X-WR-TIMEZONE"));
        }
    }

    #[test]
    fn every_output_line_is_crlf_terminated_and_short() {
        let mut t = task("t", Some("2026-11-30"), None, TaskPriority::Normal);
        t.title = "x".repeat(300);
        let ics = render(&[t], &[], "UTC");
        assert!(!ics.replace("\r\n", "").contains('\n'));
        assert!(ics.split("\r\n").all(|l| l.len() <= 75));
    }
}
