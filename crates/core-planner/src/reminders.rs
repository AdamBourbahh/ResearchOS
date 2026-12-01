//! Due notifications (daily digest, before a block, before a task is due).
//!
//! Pure and deterministic: the caller polls with the current time and remembers the `key`s it
//! already delivered. Keys embed the local date, so a repeating block or a new day yields a
//! fresh key while a re-poll yields the same one.

use std::collections::HashSet;

use core_domain::UnixMillis;
use core_domain::planner::{BlockOccurrence, NotifySettings, PlannerTask, TaskStatus};

use crate::date;

const MIN_MS: i64 = 60_000;

/// A notification that should be shown now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    /// Deterministic dedupe key (`digest:<date>`, `block:<ws>:<id>:<date>`, `due:<ws>:<task>:<date>T<time>`).
    pub key: String,
    pub title: String,
    pub body: String,
    /// When the reminder became due.
    pub at: UnixMillis,
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Reminders that are due at `now` and not in `already_sent`, ordered by `at`.
///
/// * digest: from `digest_at` until the end of the local day; body counts overdue/today tasks
///   and today's blocks (skipped when there is nothing to report);
/// * before a block: from `starts_at - before_block_min` until the block starts;
/// * before a due time: from `due - before_due_min` until the due time.
///
/// `blocks` should cover today and tomorrow (a block just after midnight is announced the
/// evening before); `tasks` may include closed ones, they are ignored.
pub fn due_reminders(
    now: UnixMillis,
    tz_offset_min: i32,
    settings: &NotifySettings,
    blocks: &[BlockOccurrence],
    tasks: &[PlannerTask],
    already_sent: &HashSet<String>,
) -> Vec<Reminder> {
    if !settings.enabled {
        return Vec::new();
    }
    let today = date::local_date_of(now, tz_offset_min);
    let open = || tasks.iter().filter(|t| t.status == TaskStatus::Open);
    let mut out = Vec::new();

    if let Some(at) = settings
        .digest_at
        .as_deref()
        .and_then(date::parse_time)
        .and_then(|m| date::local_ms(&today, m, tz_offset_min))
        .filter(|at| *at <= now)
    {
        let key = format!("digest:{today}");
        let overdue = open()
            .filter(|t| t.due.as_deref().is_some_and(|d| d < today.as_str()))
            .count();
        let due_today = open()
            .filter(|t| t.due.as_deref() == Some(today.as_str()))
            .count();
        let blocks_today = blocks.iter().filter(|b| b.date == today).count();
        if !already_sent.contains(&key) && overdue + due_today + blocks_today > 0 {
            let mut parts = vec![plural(due_today, "task due today", "tasks due today")];
            if overdue > 0 {
                parts.push(format!("{overdue} overdue"));
            }
            parts.push(plural(blocks_today, "block", "blocks"));
            out.push(Reminder {
                key,
                title: "Today".into(),
                body: parts.join(", "),
                at,
            });
        }
    }

    if let Some(min) = settings.before_block_min {
        for o in blocks {
            let at = o.starts_at - i64::from(min) * MIN_MS;
            let key = format!("block:{}:{}:{}", o.workspace, o.block.id, o.date);
            if at <= now && now < o.starts_at && !already_sent.contains(&key) {
                let name = o
                    .block
                    .title
                    .as_deref()
                    .or(o.block.subject.as_deref())
                    .unwrap_or("Block");
                let mut body = format!("{}-{}", o.block.start, o.block.end);
                if let Some(room) = o.block.room.as_deref().filter(|r| !r.is_empty()) {
                    body.push_str(&format!(" · {room}"));
                }
                let left = (o.starts_at - now + MIN_MS - 1) / MIN_MS;
                out.push(Reminder {
                    key,
                    title: format!("{name} in {left} min"),
                    body,
                    at,
                });
            }
        }
    }

    if let Some(min) = settings.before_due_min {
        for t in open() {
            let (Some(due), Some(time)) = (t.due.as_deref(), t.due_time.as_deref()) else {
                continue;
            };
            let Some(due_at) =
                date::parse_time(time).and_then(|m| date::local_ms(due, m, tz_offset_min))
            else {
                continue;
            };
            let at = due_at - i64::from(min) * MIN_MS;
            let key = format!("due:{}:{}:{due}T{time}", t.workspace, t.id);
            if at <= now && now < due_at && !already_sent.contains(&key) {
                let left = (due_at - now + MIN_MS - 1) / MIN_MS;
                out.push(Reminder {
                    key,
                    title: format!("Due in {left} min"),
                    body: t.title.clone(),
                    at,
                });
            }
        }
    }

    out.sort_by(|a, b| (a.at, &a.key).cmp(&(b.at, &b.key)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::{occurrences, tests::block};
    use crate::testutil::task;
    use core_domain::planner::TaskPriority;

    const TODAY: &str = "2026-11-22"; // Sunday

    fn at(h: u32, m: u32) -> UnixMillis {
        date::local_ms(TODAY, h * 60 + m, 0).unwrap()
    }

    fn settings() -> NotifySettings {
        NotifySettings::default() // digest 08:00, block 10 min, due 60 min
    }

    fn blocks() -> Vec<BlockOccurrence> {
        let mut b = block("b1", 7, "10:00", "11:00");
        b.room = Some("A1".into());
        occurrences(&"ws".parse().unwrap(), &[b], TODAY, "2026-11-23", 0)
    }

    #[test]
    fn disabled_settings_produce_nothing() {
        let mut s = settings();
        s.enabled = false;
        assert!(due_reminders(at(9, 55), 0, &s, &blocks(), &[], &HashSet::new()).is_empty());
    }

    #[test]
    fn digest_fires_after_its_time_once_per_day() {
        let tasks = vec![
            task("t/a", Some(TODAY), None, TaskPriority::Normal),
            task("t/b", Some("2026-11-20"), None, TaskPriority::Normal),
        ];
        assert!(due_reminders(at(7, 59), 0, &settings(), &[], &tasks, &HashSet::new()).is_empty());
        let r = due_reminders(
            at(8, 30),
            0,
            &settings(),
            &blocks(),
            &tasks,
            &HashSet::new(),
        );
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].key, "digest:2026-11-22");
        assert_eq!(r[0].body, "1 task due today, 1 overdue, 1 block");
        assert_eq!(r[0].at, at(8, 0));
        let sent: HashSet<String> = [r[0].key.clone()].into();
        assert!(due_reminders(at(8, 31), 0, &settings(), &blocks(), &tasks, &sent).is_empty());
        // Still due later the same day (app opened at noon), nothing to say on an empty day.
        assert_eq!(
            due_reminders(at(12, 0), 0, &settings(), &[], &tasks, &HashSet::new()).len(),
            1
        );
        assert!(due_reminders(at(12, 0), 0, &settings(), &[], &[], &HashSet::new()).is_empty());
    }

    #[test]
    fn block_reminder_window_is_before_start_only() {
        let s = settings();
        let none = HashSet::new();
        assert!(
            due_reminders(at(9, 49), 0, &s, &blocks(), &[], &none)
                .iter()
                .all(|r| !r.key.starts_with("block:"))
        );
        let r = due_reminders(at(9, 51), 0, &s, &blocks(), &[], &none);
        let b = r.iter().find(|r| r.key.starts_with("block:")).unwrap();
        assert_eq!(b.key, "block:ws:b1:2026-11-22");
        assert_eq!(b.title, "Algebra in 9 min");
        assert_eq!(b.body, "10:00-11:00 · A1");
        assert_eq!(b.at, at(9, 50));
        assert!(
            due_reminders(at(10, 0), 0, &s, &blocks(), &[], &none)
                .iter()
                .all(|r| !r.key.starts_with("block:"))
        );
        let sent: HashSet<String> = [b.key.clone()].into();
        assert!(
            due_reminders(at(9, 55), 0, &s, &blocks(), &[], &sent)
                .iter()
                .all(|r| !r.key.starts_with("block:"))
        );
    }

    #[test]
    fn due_reminder_needs_a_due_time_and_an_open_task() {
        let s = NotifySettings {
            digest_at: None,
            before_block_min: None,
            ..settings()
        };
        let timed = task("t/timed", Some(TODAY), Some("18:00"), TaskPriority::Normal);
        let mut closed = task("t/closed", Some(TODAY), Some("18:00"), TaskPriority::Normal);
        closed.status = TaskStatus::Done;
        let all_day = task("t/allday", Some(TODAY), None, TaskPriority::Normal);
        let tasks = vec![timed, closed, all_day];
        assert!(due_reminders(at(16, 59), 0, &s, &[], &tasks, &HashSet::new()).is_empty());
        let r = due_reminders(at(17, 30), 0, &s, &[], &tasks, &HashSet::new());
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].key, "due:ws:t/timed:2026-11-22T18:00");
        assert_eq!(r[0].title, "Due in 30 min");
        assert_eq!(r[0].body, "t/timed");
        assert!(due_reminders(at(18, 0), 0, &s, &[], &tasks, &HashSet::new()).is_empty());
    }

    #[test]
    fn timezone_shifts_local_times() {
        let s = NotifySettings {
            before_block_min: None,
            before_due_min: None,
            ..settings()
        };
        let t = vec![task("t/a", Some(TODAY), None, TaskPriority::Normal)];
        // 07:30Z is 08:30 at UTC+1 (digest due) but 07:30 at UTC (not yet).
        assert!(due_reminders(at(7, 30), 0, &s, &[], &t, &HashSet::new()).is_empty());
        assert_eq!(
            due_reminders(at(7, 30), 60, &s, &[], &t, &HashSet::new()).len(),
            1
        );
    }

    #[test]
    fn results_are_ordered_by_trigger_time() {
        let timed = task("t/timed", Some(TODAY), Some("10:30"), TaskPriority::Normal);
        let r = due_reminders(
            at(9, 55),
            0,
            &settings(),
            &blocks(),
            &[timed],
            &HashSet::new(),
        );
        let keys: Vec<_> = r.iter().map(|r| r.key.split(':').next().unwrap()).collect();
        assert_eq!(keys, ["digest", "due", "block"]);
    }
}
