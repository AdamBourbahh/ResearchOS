//! Cross-workspace, read-only planner views (Today, task lists, week grid, focus stats, `.ics`,
//! reminders). Each workspace is read independently (in parallel): tasks from the SQLite cache
//! when it is current, else from the files; schedule and focus from their small files. A
//! workspace whose folder is missing, or a file that cannot be read, is reported in `skipped`
//! instead of failing the whole view.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use core_domain::planner::{
    BlockOccurrence, FocusSession, FocusStats, NotifySettings, PlannerTask, ScheduleBlock,
    TaskBucket, TaskGroup, TaskQuery, TaskStatus, TodayView,
};
use core_domain::{UnixMillis, WorkspaceId};
use core_planner::reminders::{Reminder, due_reminders};
use core_planner::{date, focus, ics, quick, schedule, tasks as plan_tasks};
use rayon::prelude::*;

use super::files::{get_schedule, get_subjects, read_focus};
use super::index::cached_tasks;
use super::taskops::list_tasks;

/// Registered workspaces as `(id, folder)`.
pub type Workspaces<'a> = &'a [(WorkspaceId, PathBuf)];

#[derive(Clone, Copy)]
struct Want {
    tasks: bool,
    blocks: bool,
    focus: bool,
}

#[derive(Default)]
struct WsData {
    tasks: Vec<PlannerTask>,
    blocks: Vec<ScheduleBlock>,
    sessions: Vec<FocusSession>,
    /// Lowercase subject name -> `#rrggbb`.
    colors: HashMap<String, String>,
}

impl WsData {
    fn color_of(&self, subject: Option<&str>) -> Option<String> {
        subject.and_then(|s| self.colors.get(&s.to_lowercase()).cloned())
    }
}

/// Tasks of one workspace: cache when current, else a file scan.
pub(crate) fn read_tasks(root: &Path, workspace: &WorkspaceId) -> crate::Result<Vec<PlannerTask>> {
    match cached_tasks(root, workspace) {
        Some(t) => Ok(t),
        None => list_tasks(root, workspace),
    }
}

fn gather(workspaces: Workspaces<'_>, want: Want) -> (Vec<(WorkspaceId, WsData)>, Vec<String>) {
    let parts: Vec<(WorkspaceId, WsData, Vec<String>)> = workspaces
        .par_iter()
        .map(|(id, root)| {
            let mut data = WsData::default();
            let mut problems = Vec::new();
            if !root.is_dir() {
                problems.push(format!("{id}: workspace folder not found"));
                return (id.clone(), data, problems);
            }
            let mut note =
                |what: &str, e: crate::StorageError| problems.push(format!("{id}: {what}: {e}"));
            if want.tasks || want.blocks {
                match get_subjects(root) {
                    Ok(s) => {
                        data.colors = s
                            .into_iter()
                            .map(|s| (s.name.to_lowercase(), s.color))
                            .collect();
                    }
                    Err(e) => note("subjects", e),
                }
            }
            if want.tasks {
                match read_tasks(root, id) {
                    Ok(mut t) => {
                        for task in &mut t {
                            task.subject_color = data.color_of(task.subject.as_deref());
                        }
                        data.tasks = t;
                    }
                    Err(e) => note("tasks", e),
                }
            }
            if want.blocks {
                match get_schedule(root) {
                    Ok(b) => data.blocks = b,
                    Err(e) => note("schedule", e),
                }
            }
            if want.focus {
                match read_focus(root, id) {
                    Ok(s) => data.sessions = s,
                    Err(e) => note("focus", e),
                }
            }
            (id.clone(), data, problems)
        })
        .collect();
    let mut skipped = Vec::new();
    let mut data: Vec<(WorkspaceId, WsData)> = parts
        .into_iter()
        .map(|(id, d, p)| {
            skipped.extend(p);
            (id, d)
        })
        .collect();
    // Subjects are usually defined once (the shared planner) and used by tasks and blocks of
    // every workspace: fill missing colours from the union of all subject lists.
    let mut all_colors: HashMap<String, String> = HashMap::new();
    for (_, d) in &data {
        for (name, color) in &d.colors {
            all_colors
                .entry(name.clone())
                .or_insert_with(|| color.clone());
        }
    }
    for (_, d) in &mut data {
        for (name, color) in &all_colors {
            d.colors
                .entry(name.clone())
                .or_insert_with(|| color.clone());
        }
        for task in &mut d.tasks {
            if task.subject_color.is_none() {
                task.subject_color = task
                    .subject
                    .as_deref()
                    .and_then(|s| all_colors.get(&s.to_lowercase()).cloned());
            }
        }
    }
    (data, skipped)
}

fn occurrences_of(
    data: &[(WorkspaceId, WsData)],
    from: &str,
    to: &str,
    tz_offset_min: i32,
) -> Vec<BlockOccurrence> {
    let mut out: Vec<BlockOccurrence> = data
        .iter()
        .flat_map(|(id, d)| {
            let mut occs = schedule::occurrences(id, &d.blocks, from, to, tz_offset_min);
            for o in &mut occs {
                o.subject_color = d.color_of(o.block.subject.as_deref());
            }
            occs
        })
        .collect();
    out.sort_by(|a, b| {
        (a.starts_at, &a.workspace, &a.block.id).cmp(&(b.starts_at, &b.workspace, &b.block.id))
    });
    out
}

/// The Today view over all workspaces at `now`: today's blocks with the current/next one (the
/// next may fall in the following 7 days), open tasks that are overdue / today / tomorrow /
/// within the week, and focus stats merged across workspaces. `tz_offset_min` is the local
/// UTC offset in minutes (east positive).
pub fn today(workspaces: Workspaces<'_>, now: UnixMillis, tz_offset_min: i32) -> TodayView {
    let day = date::local_date_of(now, tz_offset_min);
    let (data, skipped) = gather(
        workspaces,
        Want {
            tasks: true,
            blocks: true,
            focus: true,
        },
    );
    let week_end = date::add_days(&day, 7).unwrap_or_else(|| day.clone());
    let occs = occurrences_of(&data, &day, &week_end, tz_offset_min);
    let (current, next) = schedule::current_and_next(&occs, now);
    let blocks = occs.into_iter().filter(|o| o.date == day).collect();
    let open: Vec<PlannerTask> = data
        .iter()
        .flat_map(|(_, d)| d.tasks.iter())
        .filter(|t| t.status == TaskStatus::Open)
        .cloned()
        .collect();
    let mut buckets = plan_tasks::group_tasks(open, &day);
    buckets.retain(|b| !matches!(b.group, TaskGroup::Later | TaskGroup::NoDate));
    let sessions: Vec<FocusSession> = data
        .iter()
        .flat_map(|(_, d)| d.sessions.iter().cloned())
        .collect();
    TodayView {
        date: day,
        now,
        current,
        next,
        blocks,
        tasks: buckets,
        focus: focus::stats(&sessions, now, tz_offset_min),
        skipped,
    }
}

fn matches_query(t: &PlannerTask, q: &TaskQuery, needle: &str) -> bool {
    match t.status {
        TaskStatus::Open => {}
        TaskStatus::Done if q.include_done => {}
        TaskStatus::Discarded if q.include_discarded => {}
        _ => return false,
    }
    if let Some(s) = &q.subject
        && t.subject.as_deref().map(quick::normalize) != Some(quick::normalize(s))
    {
        return false;
    }
    needle.is_empty()
        || quick::normalize(&t.title).contains(needle)
        || t.subject
            .as_deref()
            .is_some_and(|s| quick::normalize(s).contains(needle))
        || quick::normalize(&t.excerpt).contains(needle)
}

/// Tasks of the queried workspaces (all of `workspaces` when `query.workspaces` is empty),
/// grouped for local day `today` and ordered by due date/time and priority. Second value: the
/// workspaces that could not be read.
pub fn tasks(
    query: &TaskQuery,
    workspaces: Workspaces<'_>,
    today: &str,
) -> (Vec<TaskBucket>, Vec<String>) {
    let chosen: Vec<(WorkspaceId, PathBuf)> = workspaces
        .iter()
        .filter(|(id, _)| query.workspaces.is_empty() || query.workspaces.contains(id))
        .cloned()
        .collect();
    let (data, skipped) = gather(
        &chosen,
        Want {
            tasks: true,
            blocks: false,
            focus: false,
        },
    );
    let needle = query
        .search
        .as_deref()
        .map(|s| quick::normalize(s.trim()))
        .unwrap_or_default();
    let list = data
        .into_iter()
        .flat_map(|(_, d)| d.tasks)
        .filter(|t| matches_query(t, query, &needle))
        .collect();
    (plan_tasks::group_tasks(list, today), skipped)
}

/// Block occurrences on `from..=to` (local dates) across workspaces, sorted by start.
pub fn occurrences(
    workspaces: Workspaces<'_>,
    from: &str,
    to: &str,
    tz_offset_min: i32,
) -> (Vec<BlockOccurrence>, Vec<String>) {
    let (data, skipped) = gather(
        workspaces,
        Want {
            tasks: false,
            blocks: true,
            focus: false,
        },
    );
    (occurrences_of(&data, from, to, tz_offset_min), skipped)
}

/// Occurrences of the ISO week (Monday to Sunday) containing local date `day`.
pub fn week(
    workspaces: Workspaces<'_>,
    day: &str,
    tz_offset_min: i32,
) -> (Vec<BlockOccurrence>, Vec<String>) {
    match date::week_start(day).zip(date::week_start(day).and_then(|m| date::add_days(&m, 6))) {
        Some((monday, sunday)) => occurrences(workspaces, &monday, &sunday, tz_offset_min),
        None => (Vec::new(), vec![format!("invalid date {day}")]),
    }
}

/// Focus statistics merged across workspaces.
pub fn focus_stats(
    workspaces: Workspaces<'_>,
    now: UnixMillis,
    tz_offset_min: i32,
) -> (FocusStats, Vec<String>) {
    let (data, skipped) = gather(
        workspaces,
        Want {
            tasks: false,
            blocks: false,
            focus: true,
        },
    );
    let sessions: Vec<FocusSession> = data.into_iter().flat_map(|(_, d)| d.sessions).collect();
    (focus::stats(&sessions, now, tz_offset_min), skipped)
}

/// The `.ics` calendar (open tasks with a due date + weekly blocks) of all workspaces.
/// `tz_name` is the IANA zone written as `TZID` (empty = floating); `tz_offset_min` only
/// decides what "today" is.
pub fn export_ics(
    workspaces: Workspaces<'_>,
    now: UnixMillis,
    tz_offset_min: i32,
    tz_name: &str,
) -> String {
    let (data, _) = gather(
        workspaces,
        Want {
            tasks: true,
            blocks: true,
            focus: false,
        },
    );
    let mut task_list = Vec::new();
    let mut blocks = Vec::new();
    for (id, d) in data {
        task_list.extend(d.tasks);
        blocks.extend(d.blocks.into_iter().map(|b| (id.clone(), b)));
    }
    ics::export_ics(&ics::IcsInput {
        tasks: &task_list,
        blocks: &blocks,
        timezone: tz_name,
        today: &date::local_date_of(now, tz_offset_min),
        now,
    })
}

/// Notifications due at `now` (digest, before a block, before a task is due) that are not in
/// `already_sent`. The caller stores each returned `key` once delivered.
pub fn reminders(
    workspaces: Workspaces<'_>,
    now: UnixMillis,
    tz_offset_min: i32,
    settings: &NotifySettings,
    already_sent: &HashSet<String>,
) -> Vec<Reminder> {
    if !settings.enabled {
        return Vec::new();
    }
    let (data, _) = gather(
        workspaces,
        Want {
            tasks: true,
            blocks: true,
            focus: false,
        },
    );
    let day = date::local_date_of(now, tz_offset_min);
    let tomorrow = date::add_days(&day, 1).unwrap_or_else(|| day.clone());
    let occs = occurrences_of(&data, &day, &tomorrow, tz_offset_min);
    let task_list: Vec<PlannerTask> = data.into_iter().flat_map(|(_, d)| d.tasks).collect();
    due_reminders(
        now,
        tz_offset_min,
        settings,
        &occs,
        &task_list,
        already_sent,
    )
}
