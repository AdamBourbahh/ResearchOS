//! Locked-In backup JSON (`/api/export/json`, versions 1 and 2) -> planner model.
//!
//! Validation mirrors Locked-In's `parseBackup`: strict types, `HH:MM` times, unique ids and
//! referential integrity (everything pointing at a subject or task must exist in the file).
//! Prisma rows use cuid ids; they are kept as `source_id` so re-imports are idempotent.
//! Dates: `dueDate`/`startsOn`/`endsOn`/`gradedAt` are ISO timestamps at 12:00Z; their calendar
//! date (first ten characters) is used.

use std::collections::{HashMap, HashSet};

use core_domain::UnixMillis;
use core_domain::planner::{
    BlockKind, Component, FocusSession, Grade, ScheduleBlock, Subject, TaskKind, TaskPriority,
    TaskStatus,
};
use serde_json::{Map, Value};

use crate::{PlannerError, date};

/// Parsed backup, with ids resolved to names but task links still as Locked-In ids.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportPlan {
    pub subjects: Vec<Subject>,
    pub tasks: Vec<ImportTask>,
    pub blocks: Vec<ImportBlock>,
    pub grades: Vec<Grade>,
    pub sessions: Vec<ImportSession>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportTask {
    /// Locked-In cuid.
    pub source_id: String,
    pub title: String,
    pub status: TaskStatus,
    pub kind: TaskKind,
    pub priority: TaskPriority,
    pub due: String,
    pub due_time: Option<String>,
    pub estimate_min: Option<u32>,
    pub subject: String,
    pub component: Option<Component>,
    pub notes: Option<String>,
    pub created_ms: UnixMillis,
    /// Ordered by `position`.
    pub checklist: Vec<ImportChecklist>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportChecklist {
    pub title: String,
    pub done: bool,
    /// Locked-In id of the linked task.
    pub linked_source_id: Option<String>,
}

/// A schedule block (`block.id` is the Locked-In id; `block.task` is unresolved).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportBlock {
    pub block: ScheduleBlock,
    pub task_source_id: Option<String>,
}

/// A pomodoro session; `workspace` of the session is filled in by the importer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSession {
    pub task_source_id: Option<String>,
    pub start: UnixMillis,
    pub end: UnixMillis,
    pub minutes: u32,
    pub completed: bool,
}

impl ImportSession {
    /// The session as stored in a workspace log.
    pub fn into_focus(
        self,
        workspace: core_domain::WorkspaceId,
        task: Option<core_domain::NoteId>,
    ) -> FocusSession {
        FocusSession {
            workspace,
            start: self.start,
            end: self.end,
            minutes: self.minutes,
            completed: self.completed,
            task,
        }
    }
}

type Row<'a> = &'a Map<String, Value>;

fn fail<T>(path: &str, expected: &str) -> Result<T, PlannerError> {
    Err(PlannerError::Backup(format!("{path} should be {expected}")))
}

fn object<'a>(v: &'a Value, path: &str) -> Result<Row<'a>, PlannerError> {
    v.as_object().map_or_else(|| fail(path, "an object"), Ok)
}

fn array<'a>(
    v: Option<&'a Value>,
    path: &str,
    optional: bool,
) -> Result<&'a [Value], PlannerError> {
    match v {
        None | Some(Value::Null) if optional => Ok(&[]),
        Some(Value::Array(a)) => Ok(a),
        _ => fail(path, "a list"),
    }
}

fn text<'a>(row: Row<'a>, key: &str, path: &str, max: usize) -> Result<&'a str, PlannerError> {
    match row.get(key) {
        Some(Value::String(s)) if s.chars().count() <= max => Ok(s),
        _ => fail(&format!("{path}.{key}"), "a text"),
    }
}

fn non_empty<'a>(row: Row<'a>, key: &str, path: &str, max: usize) -> Result<&'a str, PlannerError> {
    let s = text(row, key, path, max)?;
    if s.trim().is_empty() {
        return fail(&format!("{path}.{key}"), "a non-empty text");
    }
    Ok(s)
}

fn opt_text<'a>(
    row: Row<'a>,
    key: &str,
    path: &str,
    max: usize,
) -> Result<Option<&'a str>, PlannerError> {
    match row.get(key) {
        None | Some(Value::Null) => Ok(None),
        _ => text(row, key, path, max).map(Some),
    }
}

fn is_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn id(row: Row<'_>, key: &str, path: &str) -> Result<String, PlannerError> {
    let s = text(row, key, path, 64)?;
    if is_id(s) {
        Ok(s.to_owned())
    } else {
        fail(&format!("{path}.{key}"), "an identifier")
    }
}

fn opt_id(row: Row<'_>, key: &str, path: &str) -> Result<Option<String>, PlannerError> {
    match row.get(key) {
        None | Some(Value::Null) => Ok(None),
        _ => id(row, key, path).map(Some),
    }
}

fn number(row: Row<'_>, key: &str, path: &str) -> Result<f64, PlannerError> {
    match row.get(key).and_then(Value::as_f64) {
        Some(n) if n.is_finite() => Ok(n),
        _ => fail(&format!("{path}.{key}"), "a number"),
    }
}

fn int(row: Row<'_>, key: &str, path: &str, min: i64, max: i64) -> Result<i64, PlannerError> {
    match row.get(key).and_then(Value::as_i64) {
        Some(n) if (min..=max).contains(&n) => Ok(n),
        _ => fail(
            &format!("{path}.{key}"),
            &format!("an integer between {min} and {max}"),
        ),
    }
}

fn boolean(row: Row<'_>, key: &str, path: &str) -> Result<bool, PlannerError> {
    row.get(key)
        .and_then(Value::as_bool)
        .map_or_else(|| fail(&format!("{path}.{key}"), "true or false"), Ok)
}

fn time(row: Row<'_>, key: &str, path: &str) -> Result<String, PlannerError> {
    let s = text(row, key, path, 5)?;
    if date::is_valid_time(s) {
        Ok(s.to_owned())
    } else {
        fail(&format!("{path}.{key}"), "a time HH:MM")
    }
}

fn opt_time(row: Row<'_>, key: &str, path: &str) -> Result<Option<String>, PlannerError> {
    match row.get(key) {
        None | Some(Value::Null) => Ok(None),
        _ => time(row, key, path).map(Some),
    }
}

/// `2026-11-22T12:00:00.000Z` -> `2026-11-22` (validated).
fn iso_day(row: Row<'_>, key: &str, path: &str) -> Result<String, PlannerError> {
    let s = text(row, key, path, 64)?;
    match s.get(..10) {
        Some(d) if date::is_valid_date(d) => Ok(d.to_owned()),
        _ => fail(&format!("{path}.{key}"), "an ISO date"),
    }
}

fn opt_iso_day(row: Row<'_>, key: &str, path: &str) -> Result<Option<String>, PlannerError> {
    match row.get(key) {
        None | Some(Value::Null) => Ok(None),
        _ => iso_day(row, key, path).map(Some),
    }
}

/// `YYYY-MM-DDTHH:MM:SS[.fff](Z|+HH:MM|-HH:MM)` -> UTC milliseconds.
pub fn parse_iso_ms(s: &str) -> Option<UnixMillis> {
    let (d, rest) = s.split_once(['T', ' '])?;
    let days = date::days_of(d)?;
    let (clock, offset_min) = if let Some(c) = rest.strip_suffix('Z') {
        (c, 0_i64)
    } else {
        let at = rest.rfind(['+', '-'])?;
        let (c, off) = rest.split_at(at);
        let sign = if off.starts_with('-') { -1 } else { 1 };
        let (oh, om) = off[1..].split_once(':')?;
        (
            c,
            sign * (i64::from(oh.parse::<u8>().ok()?) * 60 + i64::from(om.parse::<u8>().ok()?)),
        )
    };
    let (hms, frac) = clock.split_once('.').unwrap_or((clock, ""));
    let mut parts = hms.split(':');
    let h: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let sec: i64 = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    if parts.next().is_some()
        || h > 23
        || m > 59
        || sec > 60
        || !frac.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let millis: i64 = format!("{frac:0<3}")[..3].parse().ok()?;
    Some(days * 86_400_000 + ((h * 60 + m - offset_min) * 60 + sec) * 1000 + millis)
}

fn iso_ms(row: Row<'_>, key: &str, path: &str) -> Result<UnixMillis, PlannerError> {
    parse_iso_ms(text(row, key, path, 64)?)
        .map_or_else(|| fail(&format!("{path}.{key}"), "an ISO date"), Ok)
}

fn one_of<T: Copy>(
    row: Row<'_>,
    key: &str,
    path: &str,
    options: &[(&str, T)],
) -> Result<Option<T>, PlannerError> {
    match row.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => options
            .iter()
            .find(|(name, _)| name == s)
            .map(|(_, v)| Some(*v))
            .map_or_else(
                || {
                    fail(
                        &format!("{path}.{key}"),
                        &format!(
                            "one of: {}",
                            options.iter().map(|o| o.0).collect::<Vec<_>>().join(", ")
                        ),
                    )
                },
                Ok,
            ),
        _ => fail(&format!("{path}.{key}"), "a text"),
    }
}

const COMPONENTS: [(&str, Component); 2] = [
    ("theory", Component::Theory),
    ("practice", Component::Practice),
];

fn unique<'a>(
    ids: impl Iterator<Item = &'a str>,
    label: &str,
) -> Result<HashSet<&'a str>, PlannerError> {
    let mut seen = HashSet::new();
    for i in ids {
        if !seen.insert(i) {
            return Err(PlannerError::Backup(format!(
                "duplicate id in {label} ({i})"
            )));
        }
    }
    Ok(seen)
}

/// Parse and validate a Locked-In backup (`version` 1 or 2).
pub fn parse_backup(json: &str) -> Result<ImportPlan, PlannerError> {
    let root: Value =
        serde_json::from_str(json).map_err(|_| PlannerError::Backup("not valid JSON".into()))?;
    let root = object(&root, "the backup")?;
    if !matches!(root.get("version").and_then(Value::as_i64), Some(1 | 2)) {
        return Err(PlannerError::Backup(
            "unsupported version (expected 1 or 2)".into(),
        ));
    }

    // (source id, subject)
    let mut subject_rows = Vec::new();
    for (i, v) in array(root.get("subjects"), "subjects", false)?
        .iter()
        .enumerate()
    {
        let path = format!("subjects[{i}]");
        let row = object(v, &path)?;
        subject_rows.push((
            id(row, "id", &path)?,
            Subject {
                name: non_empty(row, "name", &path, 200)?.to_owned(),
                color: non_empty(row, "color", &path, 32)?.to_owned(),
            },
        ));
    }
    unique(subject_rows.iter().map(|(i, _)| i.as_str()), "subjects")?;
    let subject_name: HashMap<&str, &str> = subject_rows
        .iter()
        .map(|(i, s)| (i.as_str(), s.name.as_str()))
        .collect();
    let subject_of = |row: Row<'_>, path: &str| -> Result<String, PlannerError> {
        let sid = id(row, "subjectId", path)?;
        subject_name
            .get(sid.as_str())
            .map(|n| (*n).to_owned())
            .ok_or_else(|| {
                PlannerError::Backup(format!(
                    "{path} refers to subject {sid}, which is not in the backup"
                ))
            })
    };

    let statuses = [
        ("pending", TaskStatus::Open),
        ("done", TaskStatus::Done),
        ("discarded", TaskStatus::Discarded),
    ];
    let kinds = [
        ("task", TaskKind::Task),
        ("exam", TaskKind::Exam),
        ("practice", TaskKind::Practice),
    ];
    let priorities = [
        ("low", TaskPriority::Low),
        ("normal", TaskPriority::Normal),
        ("high", TaskPriority::High),
        ("urgent", TaskPriority::Urgent),
    ];
    let mut tasks = Vec::new();
    for (i, v) in array(root.get("tasks"), "tasks", false)?.iter().enumerate() {
        let path = format!("tasks[{i}]");
        let row = object(v, &path)?;
        tasks.push(ImportTask {
            source_id: id(row, "id", &path)?,
            subject: subject_of(row, &path)?,
            title: non_empty(row, "title", &path, 500)?.to_owned(),
            due: iso_day(row, "dueDate", &path)?,
            due_time: opt_time(row, "dueTime", &path)?,
            status: one_of(row, "status", &path, &statuses)?
                .map_or_else(|| fail(&format!("{path}.status"), "a text"), Ok)?,
            kind: one_of(row, "taskType", &path, &kinds)?.unwrap_or_default(),
            priority: one_of(row, "priority", &path, &priorities)?.unwrap_or_default(),
            estimate_min: match row.get("estimatedMinutes") {
                None | Some(Value::Null) => None,
                _ => Some(
                    u32::try_from(int(row, "estimatedMinutes", &path, 1, 1440)?).unwrap_or(1440),
                ),
            },
            component: one_of(row, "component", &path, &COMPONENTS)?,
            notes: opt_text(row, "notes", &path, 10_000)?
                .filter(|n| !n.trim().is_empty())
                .map(str::to_owned),
            created_ms: iso_ms(row, "createdAt", &path)?,
            checklist: Vec::new(),
        });
    }
    let task_ids = unique(tasks.iter().map(|t| t.source_id.as_str()), "tasks")?;
    let task_ids: HashSet<String> = task_ids.into_iter().map(str::to_owned).collect();
    let known_task = |tid: &str, path: &str| -> Result<(), PlannerError> {
        if task_ids.contains(tid) {
            Ok(())
        } else {
            Err(PlannerError::Backup(format!(
                "{path} refers to task {tid}, which is not in the backup"
            )))
        }
    };

    let block_kinds = [
        ("class", BlockKind::Class),
        ("activity", BlockKind::Activity),
    ];
    let mut blocks = Vec::new();
    for (i, v) in array(root.get("blocks"), "blocks", false)?
        .iter()
        .enumerate()
    {
        let path = format!("blocks[{i}]");
        let row = object(v, &path)?;
        let task_source_id = opt_id(row, "taskId", &path)?;
        if let Some(t) = &task_source_id {
            known_task(t, &path)?;
        }
        let kind = one_of(row, "type", &path, &block_kinds)?
            .map_or_else(|| fail(&format!("{path}.type"), "a text"), Ok)?;
        let subject = subject_of(row, &path)?;
        let block = ScheduleBlock {
            id: id(row, "id", &path)?,
            subject: Some(subject),
            kind,
            title: opt_text(row, "title", &path, 500)?
                .filter(|t| !t.trim().is_empty())
                .map(str::to_owned),
            room: opt_text(row, "room", &path, 200)?
                .filter(|t| !t.trim().is_empty())
                .map(str::to_owned),
            day: u8::try_from(int(row, "dayOfWeek", &path, 1, 7)?).unwrap_or(1),
            start: time(row, "startTime", &path)?,
            end: time(row, "endTime", &path)?,
            from: opt_iso_day(row, "startsOn", &path)?,
            until: opt_iso_day(row, "endsOn", &path)?,
            component: one_of(row, "component", &path, &COMPONENTS)?,
            task: None,
        };
        iso_ms(row, "createdAt", &path)?;
        blocks.push(ImportBlock {
            block,
            task_source_id,
        });
    }
    unique(blocks.iter().map(|b| b.block.id.as_str()), "blocks")?;

    let mut grades = Vec::new();
    for (i, v) in array(root.get("grades"), "grades", false)?
        .iter()
        .enumerate()
    {
        let path = format!("grades[{i}]");
        let row = object(v, &path)?;
        grades.push(Grade {
            id: id(row, "id", &path)?,
            subject: subject_of(row, &path)?,
            title: non_empty(row, "title", &path, 500)?.to_owned(),
            component: one_of(row, "component", &path, &COMPONENTS)?.map_or_else(
                || fail(&format!("{path}.component"), "a text"),
                |c| Ok(Some(c)),
            )?,
            score: number(row, "score", &path)?,
            max: number(row, "maxScore", &path)?,
            weight: number(row, "weight", &path)?,
            date: opt_iso_day(row, "gradedAt", &path)?,
            notes: opt_text(row, "notes", &path, 10_000)?
                .filter(|n| !n.trim().is_empty())
                .map(str::to_owned),
        });
        iso_ms(row, "createdAt", &path)?;
    }
    unique(grades.iter().map(|g| g.id.as_str()), "grades")?;

    let mut sessions = Vec::new();
    let mut session_ids = Vec::new();
    for (i, v) in array(root.get("sessions"), "sessions", false)?
        .iter()
        .enumerate()
    {
        let path = format!("sessions[{i}]");
        let row = object(v, &path)?;
        session_ids.push(id(row, "id", &path)?);
        let task_source_id = opt_id(row, "taskId", &path)?;
        if let Some(t) = &task_source_id {
            known_task(t, &path)?;
        }
        sessions.push(ImportSession {
            task_source_id,
            start: iso_ms(row, "startTime", &path)?,
            end: iso_ms(row, "endTime", &path)?,
            minutes: u32::try_from(int(row, "durationMinutes", &path, 0, 100_000)?).unwrap_or(0),
            completed: boolean(row, "completed", &path)?,
        });
    }
    unique(session_ids.iter().map(String::as_str), "sessions")?;

    // checklist (v2): attach to tasks ordered by position
    let mut items: Vec<(String, i64, ImportChecklist)> = Vec::new();
    let mut item_ids = Vec::new();
    for (i, v) in array(root.get("checklist"), "checklist", true)?
        .iter()
        .enumerate()
    {
        let path = format!("checklist[{i}]");
        let row = object(v, &path)?;
        item_ids.push(id(row, "id", &path)?);
        let task = id(row, "taskId", &path)?;
        known_task(&task, &path)?;
        let linked = opt_id(row, "linkedTaskId", &path)?;
        if let Some(l) = &linked {
            known_task(l, &path)?;
        }
        iso_ms(row, "createdAt", &path)?;
        items.push((
            task,
            int(row, "position", &path, 0, 100_000)?,
            ImportChecklist {
                title: non_empty(row, "title", &path, 500)?.to_owned(),
                done: boolean(row, "completed", &path)?,
                linked_source_id: linked,
            },
        ));
    }
    unique(item_ids.iter().map(String::as_str), "checklist")?;
    items.sort_by_key(|(_, pos, _)| *pos);
    for (task, _, item) in items {
        if let Some(t) = tasks.iter_mut().find(|t| t.source_id == task) {
            t.checklist.push(item);
        }
    }

    Ok(ImportPlan {
        subjects: subject_rows.into_iter().map(|(_, s)| s).collect(),
        tasks,
        blocks,
        grades,
        sessions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn backup() -> Value {
        json!({
            "version": 2,
            "exportedAt": "2026-11-22T10:00:00.000Z",
            "subjects": [
                {"id": "cs1", "name": "Programación", "color": "#112233", "createdAt": "2026-09-01T08:00:00.000Z"}
            ],
            "tasks": [
                {"id": "ct1", "subjectId": "cs1", "title": "Entrega 1", "dueDate": "2026-11-25T12:00:00.000Z",
                 "dueTime": "18:00", "status": "pending", "taskType": "practice", "priority": "high",
                 "estimatedMinutes": 90, "component": "practice", "notes": "Leer enunciado",
                 "createdAt": "2026-11-01T09:00:00.000Z"},
                {"id": "ct2", "subjectId": "cs1", "title": "Repaso", "dueDate": "2026-11-26T12:00:00.000Z",
                 "dueTime": null, "status": "done", "createdAt": "2026-11-01T09:00:00.000Z"}
            ],
            "blocks": [
                {"id": "cb1", "taskId": "ct1", "subjectId": "cs1", "type": "class", "title": null, "room": "A-12",
                 "component": "theory", "startTime": "10:00", "endTime": "12:00", "dayOfWeek": 2,
                 "startsOn": "2026-09-14T12:00:00.000Z", "endsOn": null, "createdAt": "2026-09-01T08:00:00.000Z"}
            ],
            "grades": [
                {"id": "cg1", "subjectId": "cs1", "title": "Parcial", "component": "theory", "score": 6.5,
                 "maxScore": 10, "weight": 40, "gradedAt": "2026-10-20T12:00:00.000Z", "notes": null,
                 "createdAt": "2026-10-20T12:00:00.000Z"}
            ],
            "sessions": [
                {"id": "cp1", "taskId": "ct1", "startTime": "2026-11-20T10:00:00.000Z",
                 "endTime": "2026-11-20T10:25:00.000Z", "durationMinutes": 25, "completed": true}
            ],
            "checklist": [
                {"id": "ci2", "taskId": "ct1", "linkedTaskId": "ct2", "title": "Repaso", "completed": false,
                 "position": 1, "createdAt": "2026-11-01T09:00:00.000Z"},
                {"id": "ci1", "taskId": "ct1", "linkedTaskId": null, "title": "Leer", "completed": true,
                 "position": 0, "createdAt": "2026-11-01T09:00:00.000Z"}
            ]
        })
    }

    fn parse(v: &Value) -> Result<ImportPlan, PlannerError> {
        parse_backup(&v.to_string())
    }

    fn err(v: &Value) -> String {
        parse(v).unwrap_err().to_string()
    }

    #[test]
    fn parses_a_full_v2_backup() {
        let p = parse(&backup()).unwrap();
        assert_eq!(
            p.subjects,
            [Subject {
                name: "Programación".into(),
                color: "#112233".into()
            }]
        );
        let t = &p.tasks[0];
        assert_eq!(t.source_id, "ct1");
        assert_eq!(t.due, "2026-11-25");
        assert_eq!(t.due_time.as_deref(), Some("18:00"));
        assert_eq!(
            (t.status, t.kind, t.priority),
            (TaskStatus::Open, TaskKind::Practice, TaskPriority::High)
        );
        assert_eq!(
            (t.estimate_min, t.component),
            (Some(90), Some(Component::Practice))
        );
        assert_eq!(t.subject, "Programación");
        assert_eq!(t.notes.as_deref(), Some("Leer enunciado"));
        let titles: Vec<_> = t
            .checklist
            .iter()
            .map(|c| (c.title.as_str(), c.done, c.linked_source_id.as_deref()))
            .collect();
        assert_eq!(
            titles,
            [("Leer", true, None), ("Repaso", false, Some("ct2"))]
        );
        assert_eq!(p.tasks[1].status, TaskStatus::Done);
        assert_eq!(p.tasks[1].kind, TaskKind::Task);
        let b = &p.blocks[0];
        assert_eq!(b.task_source_id.as_deref(), Some("ct1"));
        assert_eq!(
            (b.block.day, b.block.start.as_str(), b.block.from.as_deref()),
            (2, "10:00", Some("2026-09-14"))
        );
        assert_eq!(b.block.subject.as_deref(), Some("Programación"));
        assert_eq!(p.grades[0].max, 10.0);
        assert_eq!(p.grades[0].date.as_deref(), Some("2026-10-20"));
        let s = &p.sessions[0];
        assert_eq!(
            (s.end - s.start, s.minutes, s.completed),
            (25 * 60_000, 25, true)
        );
    }

    #[test]
    fn v1_backup_without_checklist_uses_defaults() {
        let mut b = backup();
        b["version"] = json!(1);
        b.as_object_mut().unwrap().remove("checklist");
        b["tasks"][0].as_object_mut().unwrap().remove("taskType");
        b["tasks"][0].as_object_mut().unwrap().remove("priority");
        let p = parse(&b).unwrap();
        assert!(p.tasks[0].checklist.is_empty());
        assert_eq!(
            (p.tasks[0].kind, p.tasks[0].priority),
            (TaskKind::Task, TaskPriority::Normal)
        );
    }

    #[test]
    fn rejects_bad_version_json_and_shapes() {
        assert!(
            parse_backup("{")
                .unwrap_err()
                .to_string()
                .contains("not valid JSON")
        );
        let mut b = backup();
        b["version"] = json!(3);
        assert!(err(&b).contains("unsupported version"));
        let mut b = backup();
        b["tasks"] = json!({});
        assert!(err(&b).contains("tasks should be a list"));
        assert!(parse_backup("[]").is_err());
    }

    #[test]
    fn validates_fields() {
        let mut b = backup();
        b["blocks"][0]["startTime"] = json!("9:00");
        assert!(err(&b).contains("blocks[0].startTime should be a time HH:MM"));
        let mut b = backup();
        b["blocks"][0]["dayOfWeek"] = json!(8);
        assert!(err(&b).contains("blocks[0].dayOfWeek"));
        let mut b = backup();
        b["tasks"][0]["status"] = json!("weird");
        assert!(err(&b).contains("tasks[0].status should be one of"));
        let mut b = backup();
        b["tasks"][0]["dueDate"] = json!("2026-13-45");
        assert!(err(&b).contains("tasks[0].dueDate"));
        let mut b = backup();
        b["subjects"][0]["id"] = json!("bad id!");
        assert!(err(&b).contains("subjects[0].id should be an identifier"));
        let mut b = backup();
        b["grades"][0]["score"] = json!("six");
        assert!(err(&b).contains("grades[0].score should be a number"));
    }

    #[test]
    fn checks_unique_ids_and_references() {
        let mut b = backup();
        b["tasks"][1]["id"] = json!("ct1");
        assert!(err(&b).contains("duplicate id in tasks"));
        let mut b = backup();
        b["tasks"][0]["subjectId"] = json!("nope");
        assert!(err(&b).contains("subject nope"));
        let mut b = backup();
        b["blocks"][0]["taskId"] = json!("ghost");
        assert!(err(&b).contains("task ghost"));
        let mut b = backup();
        b["checklist"][0]["linkedTaskId"] = json!("ghost");
        assert!(err(&b).contains("task ghost"));
        let mut b = backup();
        b["sessions"][0]["taskId"] = json!("ghost");
        assert!(err(&b).contains("sessions[0]"));
    }

    #[test]
    fn iso_timestamps_with_offsets_and_fractions() {
        assert_eq!(parse_iso_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_iso_ms("1970-01-01T00:00:01.5Z"), Some(1500));
        assert_eq!(parse_iso_ms("1970-01-01T01:00:00+01:00"), Some(0));
        assert_eq!(parse_iso_ms("1970-01-01T00:00:00-02:30"), Some(9_000_000));
        assert_eq!(parse_iso_ms("2026-11-22"), None);
        assert_eq!(parse_iso_ms("2026-11-22T25:00:00Z"), None);
    }

    #[test]
    fn focus_conversion_keeps_fields() {
        let s = ImportSession {
            task_source_id: None,
            start: 1,
            end: 2,
            minutes: 3,
            completed: true,
        };
        let f = s.into_focus("ws".parse().unwrap(), None);
        assert_eq!((f.start, f.end, f.minutes, f.completed), (1, 2, 3, true));
    }
}
