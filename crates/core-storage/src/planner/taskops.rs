//! Task files: list, read, create, update (mtime-checked, byte-preserving), quick add.

use std::fs;
use std::path::Path;

use core_domain::planner::{ChecklistItem, PlannerTask, QuickTask, TaskStatus, TaskUpsert};
use core_domain::{NoteId, UnixMillis, WorkspaceId};
use core_planner::{date, quick, tasks};
use rayon::prelude::*;
use walkdir::WalkDir;

use super::files::get_subjects;
use super::taskfile::{
    self, FmEdit, RawItem, TASKS_DIR, TaskRow, component_str, kind_str, priority_str, quote,
    status_str,
};
use crate::index::mtime_ms;
use crate::knowledge::{atomic_write, slugify};
use crate::{Result, StorageError};

/// Task files bigger than this are ignored (they are notes, not tasks).
const MAX_TASK_BYTES: u64 = 1024 * 1024;

fn invalid<T>(msg: impl Into<String>) -> Result<T> {
    Err(StorageError::Invalid(msg.into()))
}

/// Workspace-relative path of a task id; ids must live under `planner/tasks/`.
fn rel_of(id: &NoteId) -> Result<String> {
    let s = id.as_str();
    if !s.starts_with("planner/tasks/") {
        return invalid(format!("{s} is not a planner task id"));
    }
    Ok(format!("{s}.md"))
}

fn stem(id: &str) -> &str {
    id.rsplit('/').next().unwrap_or(id)
}

/// `[[target|alias]]` / `[[target#h]]` -> the note id when that note file exists.
fn link_of(root: &Path, text: &str) -> Option<NoteId> {
    let id: NoteId = taskfile::wikilink_target(text)?.parse().ok()?;
    root.join(format!("{id}.md")).is_file().then_some(id)
}

pub(crate) fn planner_task(
    root: &Path,
    workspace: &WorkspaceId,
    id: NoteId,
    row: TaskRow,
    mtime: UnixMillis,
) -> PlannerTask {
    PlannerTask {
        subject_color: None,
        workspace: workspace.clone(),
        title: row.title,
        status: row.status,
        kind: row.kind,
        priority: row.priority,
        due: row.due,
        due_time: row.due_time,
        estimate_min: row.estimate_min,
        subject: row.subject,
        component: row.component,
        checklist: row
            .checklist
            .into_iter()
            .map(|i: RawItem| ChecklistItem {
                link: link_of(root, &i.text),
                text: i.text,
                done: i.done,
            })
            .collect(),
        excerpt: row.excerpt,
        mtime,
        id,
    }
}

fn read_task_file(
    root: &Path,
    workspace: &WorkspaceId,
    id: &NoteId,
) -> Result<(PlannerTask, String)> {
    let abs = root.join(rel_of(id)?);
    let meta = fs::metadata(&abs).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => StorageError::NotFound(format!("task {id}")),
        _ => e.into(),
    })?;
    let text = fs::read_to_string(&abs)?;
    let row = taskfile::parse_task(&text, stem(id.as_str())).ok_or_else(|| {
        StorageError::Invalid(format!("{id} is not a task (frontmatter type: task)"))
    })?;
    Ok((
        planner_task(root, workspace, id.clone(), row, mtime_ms(&meta)),
        text,
    ))
}

/// One task by id.
pub fn get_task(root: &Path, workspace: &WorkspaceId, id: &NoteId) -> Result<PlannerTask> {
    read_task_file(root, workspace, id).map(|(t, _)| t)
}

/// Every task file of the workspace (frontmatter `type: task` under `planner/tasks/`), in
/// planner order. Unreadable or non-task files are skipped.
pub fn list_tasks(root: &Path, workspace: &WorkspaceId) -> Result<Vec<PlannerTask>> {
    let dir = root.join(TASKS_DIR);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for entry in WalkDir::new(&dir)
        .max_depth(4)
        .into_iter()
        .filter_map(std::result::Result::ok)
    {
        let path = entry.path();
        if !entry.file_type().is_file()
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if meta.len() > MAX_TASK_BYTES {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let Some(id) = rel
            .strip_suffix(".md")
            .and_then(|s| s.parse::<NoteId>().ok())
        else {
            continue;
        };
        files.push((path.to_path_buf(), id, mtime_ms(&meta)));
    }
    // Reading and parsing dominate a cold scan: spread them over the rayon pool.
    let mut out: Vec<PlannerTask> = files
        .into_par_iter()
        .filter_map(|(path, id, mtime)| {
            let text = fs::read_to_string(&path).ok()?;
            let row = taskfile::parse_task(&text, stem(id.as_str()))?;
            Some(planner_task(root, workspace, id, row, mtime))
        })
        .collect();
    out.sort_by(tasks::compare);
    Ok(out)
}

fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn checked_upsert(up: &TaskUpsert) -> Result<()> {
    if let Some(d) = up.due.as_deref().filter(|d| !d.is_empty())
        && !date::is_valid_date(d)
    {
        return invalid("due must be YYYY-MM-DD");
    }
    if let Some(t) = up.due_time.as_deref().filter(|t| !t.is_empty())
        && !date::is_valid_time(t)
    {
        return invalid("dueTime must be HH:MM");
    }
    if let Some(e) = up.estimate_min
        && e != 0
        && !(5..=1440).contains(&e)
    {
        return invalid("estimate must be 5-1440 minutes (0 clears it)");
    }
    if up.title.as_deref().is_some_and(|t| tidy(t).is_empty()) {
        return invalid("task title is empty");
    }
    Ok(())
}

/// Items as written in the file: a resolved `link` without `[[` becomes `[[link|text]]`.
fn file_items(items: &[ChecklistItem]) -> Vec<ChecklistItem> {
    items
        .iter()
        .map(|i| ChecklistItem {
            text: match &i.link {
                Some(l) if !i.text.contains("[[") => format!("[[{l}|{}]]", i.text),
                _ => i.text.clone(),
            },
            done: i.done,
            link: i.link.clone(),
        })
        .collect()
}

/// Frontmatter edits for the optional fields of an upsert (title handled by the caller).
fn field_edits(up: &TaskUpsert) -> Vec<FmEdit<'static>> {
    let mut e: Vec<FmEdit<'static>> = Vec::new();
    if let Some(s) = up.status {
        e.push(("status", Some(status_str(s).to_owned())));
    }
    if let Some(k) = up.kind {
        e.push(("kind", Some(kind_str(k).to_owned())));
    }
    if let Some(p) = up.priority {
        e.push(("priority", Some(priority_str(p).to_owned())));
    }
    let text = |v: &Option<String>, quoted: bool| -> Option<Option<String>> {
        v.as_ref().map(|s| {
            let s = tidy(s);
            (!s.is_empty()).then(|| if quoted { quote(&s) } else { s })
        })
    };
    if let Some(v) = text(&up.due, false) {
        e.push(("due", v));
    }
    if let Some(v) = text(&up.due_time, true) {
        e.push(("dueTime", v));
    }
    if let Some(m) = up.estimate_min {
        e.push(("estimate", (m != 0).then(|| m.to_string())));
    }
    if let Some(v) = text(&up.subject, true) {
        e.push(("subject", v));
    }
    if let Some(c) = up.component {
        e.push(("component", Some(component_str(c).to_owned())));
    }
    e
}

pub(crate) fn new_text(up: &TaskUpsert, title: &str, extra: Vec<FmEdit<'static>>) -> String {
    let mut edits: Vec<FmEdit<'static>> = vec![
        ("type", Some("task".to_owned())),
        ("title", Some(quote(title))),
        ("status", Some("open".to_owned())),
        ("kind", Some("task".to_owned())),
        ("priority", Some("normal".to_owned())),
    ];
    for (k, v) in field_edits(up).into_iter().chain(extra) {
        match edits.iter_mut().find(|(ek, _)| *ek == k) {
            Some(slot) => slot.1 = v,
            None => edits.push((k, v)),
        }
    }
    let mut fm = String::from("---\n");
    for (k, v) in edits {
        if let Some(v) = v {
            fm.push_str(&format!("{k}: {v}\n"));
        }
    }
    fm.push_str("---\n");
    let body = up.body.as_deref().unwrap_or("").trim_matches(['\r', '\n']);
    let items = up.checklist.as_deref().map(file_items).unwrap_or_default();
    if body.is_empty() && items.is_empty() {
        return fm;
    }
    fm.push('\n');
    if !body.is_empty() {
        fm.push_str(body);
        fm.push('\n');
    }
    if !items.is_empty() {
        if !body.is_empty() {
            fm.push('\n');
        }
        fm.push_str(&taskfile::render_items(&items, "\n"));
    }
    fm
}

fn create(root: &Path, workspace: &WorkspaceId, up: &TaskUpsert) -> Result<PlannerTask> {
    let title = tidy(up.title.as_deref().unwrap_or(""));
    if title.is_empty() {
        return invalid("a new task needs a title");
    }
    let dir = root.join(TASKS_DIR);
    fs::create_dir_all(&dir)?;
    let slug = slugify(&title, 60, 100);
    let text = new_text(up, &title, Vec::new());
    for n in 1_u32.. {
        let name = if n == 1 {
            slug.clone()
        } else {
            format!("{slug}-{n}")
        };
        let abs = dir.join(format!("{name}.md"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&abs)
        {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(text.as_bytes())?;
                f.sync_all()?;
                drop(f);
                let id: NoteId = format!("{TASKS_DIR}/{name}").parse()?;
                return get_task(root, workspace, &id);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    invalid("no free task file name")
}

fn update(
    root: &Path,
    workspace: &WorkspaceId,
    id: &NoteId,
    up: &TaskUpsert,
) -> Result<PlannerTask> {
    let abs = root.join(rel_of(id)?);
    let (current, old) = read_task_file(root, workspace, id)?;
    if let Some(base) = up.base_mtime
        && base != current.mtime
    {
        return Err(StorageError::Conflict(format!(
            "task {id} changed on disk (editor based on mtime {base}, file is {})",
            current.mtime
        )));
    }
    let mut edits = field_edits(up);
    let mut text = old.clone();
    let has_title_key = taskfile::parse_task(&old, "").is_some_and(|r| r.has_title_key);
    let new_title = up.title.as_deref().map(tidy);
    let mut h1_title = None;
    match &new_title {
        Some(t) if has_title_key => edits.push(("title", Some(quote(t)))),
        Some(t) => h1_title = Some(t.clone()),
        // Replacing the body of a title-less task would lose its H1: pin the title first.
        None if up.body.is_some() && !has_title_key => {
            edits.push(("title", Some(quote(&current.title))));
        }
        None => {}
    }
    text = taskfile::edit_frontmatter(&text, &edits);
    if let Some(t) = h1_title {
        let body = taskfile::frontmatter_span(&text).map_or(0, |s| s.body);
        text = match taskfile::replace_h1(&text, body, &t) {
            Some(replaced) => replaced,
            None => taskfile::edit_frontmatter(&text, &[("title", Some(quote(&t)))]),
        };
    }
    if up.body.is_some() || up.checklist.is_some() {
        let body = taskfile::frontmatter_span(&text).map_or(0, |s| s.body);
        let items = up.checklist.as_deref().map(file_items);
        text = taskfile::edit_body(&text, body, up.body.as_deref(), items.as_deref());
    }
    if text != old {
        atomic_write(&abs, text.as_bytes())?;
    }
    get_task(root, workspace, id)
}

/// Create (`id: None`) or update a task file and return it. Updates preserve unknown
/// frontmatter keys, comments, line endings and (unless `body`/`checklist` are given) the
/// whole body byte for byte. `Conflict` when `base_mtime` no longer matches the file.
/// `due`/`dueTime`/`subject` set to `""` and `estimate` set to `0` clear the field.
pub fn upsert_task(root: &Path, workspace: &WorkspaceId, up: &TaskUpsert) -> Result<PlannerTask> {
    checked_upsert(up)?;
    match &up.id {
        None => create(root, workspace, up),
        Some(id) => update(root, workspace, id, up),
    }
}

/// Change only the status of a task (done / reopen / discard).
pub fn set_task_status(
    root: &Path,
    workspace: &WorkspaceId,
    id: &NoteId,
    status: TaskStatus,
    base_mtime: Option<UnixMillis>,
) -> Result<PlannerTask> {
    upsert_task(
        root,
        workspace,
        &TaskUpsert {
            id: Some(id.clone()),
            status: Some(status),
            base_mtime,
            ..TaskUpsert::default()
        },
    )
}

/// Parse quick-add text against this workspace's subjects (preview for the UI).
pub fn quick_parse(root: &Path, input: &str, today: &str) -> Result<QuickTask> {
    if !date::is_valid_date(today) {
        return invalid("today must be YYYY-MM-DD");
    }
    let subjects = get_subjects(&super::subjects_root(root))?;
    let mut task = quick::parse_quick(input, &subjects, today);
    if task.subject.is_none() {
        // Inside a subject's workspace a task belongs to that subject unless it names another.
        task.subject = crate::open_workspace(root)
            .ok()
            .and_then(|ws| ws.config.subject)
            .and_then(|linked| {
                subjects
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(&linked))
                    .map(|s| s.name.clone())
            });
    }
    Ok(task)
}

/// Parse quick-add text and create the task.
pub fn quick_add(
    root: &Path,
    workspace: &WorkspaceId,
    input: &str,
    today: &str,
) -> Result<PlannerTask> {
    let q = quick_parse(root, input, today)?;
    upsert_task(
        root,
        workspace,
        &TaskUpsert {
            title: Some(q.title),
            kind: Some(q.kind),
            due: Some(q.due),
            due_time: q.due_time,
            subject: q.subject,
            ..TaskUpsert::default()
        },
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use core_domain::planner::{Component, Subject, TaskKind, TaskPriority};

    fn ws() -> WorkspaceId {
        "ws".parse().unwrap()
    }

    fn create_task(root: &Path, title: &str) -> PlannerTask {
        upsert_task(
            root,
            &ws(),
            &TaskUpsert {
                title: Some(title.into()),
                ..TaskUpsert::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn create_writes_frontmatter_body_and_checklist() {
        let dir = tempfile::tempdir().unwrap();
        let t = upsert_task(
            dir.path(),
            &ws(),
            &TaskUpsert {
                title: Some("  Lab   report: draft ".into()),
                kind: Some(TaskKind::Practice),
                priority: Some(TaskPriority::High),
                due: Some("2026-12-05".into()),
                due_time: Some("18:00".into()),
                estimate_min: Some(90),
                subject: Some("Math".into()),
                component: Some(Component::Practice),
                body: Some("Write the intro.\n".into()),
                checklist: Some(vec![
                    ChecklistItem {
                        text: "data".into(),
                        done: true,
                        link: None,
                    },
                    ChecklistItem {
                        text: "plots".into(),
                        done: false,
                        link: None,
                    },
                ]),
                ..TaskUpsert::default()
            },
        )
        .unwrap();
        assert_eq!(t.id.as_str(), "planner/tasks/lab-report-draft");
        assert_eq!(t.title, "Lab report: draft");
        assert_eq!(
            (t.kind, t.priority, t.status),
            (TaskKind::Practice, TaskPriority::High, TaskStatus::Open)
        );
        assert_eq!(
            (t.due.as_deref(), t.due_time.as_deref(), t.estimate_min),
            (Some("2026-12-05"), Some("18:00"), Some(90))
        );
        assert_eq!(
            (t.subject.as_deref(), t.component),
            (Some("Math"), Some(Component::Practice))
        );
        assert_eq!(t.excerpt, "Write the intro.");
        assert_eq!(t.checklist.len(), 2);
        assert!(t.checklist[0].done);
        let text =
            fs::read_to_string(dir.path().join("planner/tasks/lab-report-draft.md")).unwrap();
        assert!(text.starts_with("---\ntype: task\ntitle: \"Lab report: draft\"\nstatus: open\nkind: practice\npriority: high\n"));
        assert!(text.ends_with("---\n\nWrite the intro.\n\n- [x] data\n- [ ] plots\n"));
        // Same title again: next free name.
        assert_eq!(
            create_task(dir.path(), "Lab report: draft").id.as_str(),
            "planner/tasks/lab-report-draft-2"
        );
    }

    #[test]
    fn create_validates() {
        let dir = tempfile::tempdir().unwrap();
        let bad = |up: TaskUpsert| upsert_task(dir.path(), &ws(), &up).unwrap_err();
        assert!(matches!(
            bad(TaskUpsert::default()),
            StorageError::Invalid(_)
        ));
        assert!(matches!(
            bad(TaskUpsert {
                title: Some("x".into()),
                due: Some("2026-02-30".into()),
                ..TaskUpsert::default()
            }),
            StorageError::Invalid(_)
        ));
        assert!(matches!(
            bad(TaskUpsert {
                title: Some("x".into()),
                due_time: Some("7:00".into()),
                ..TaskUpsert::default()
            }),
            StorageError::Invalid(_)
        ));
        assert!(matches!(
            bad(TaskUpsert {
                title: Some("x".into()),
                estimate_min: Some(2),
                ..TaskUpsert::default()
            }),
            StorageError::Invalid(_)
        ));
        assert!(matches!(
            bad(TaskUpsert {
                id: Some("notes/x".parse().unwrap()),
                status: Some(TaskStatus::Done),
                ..TaskUpsert::default()
            }),
            StorageError::Invalid(_)
        ));
        assert!(matches!(
            bad(TaskUpsert {
                id: Some("planner/tasks/missing".parse().unwrap()),
                ..TaskUpsert::default()
            }),
            StorageError::NotFound(_)
        ));
    }

    const HAND_WRITTEN: &str = "---\r\ntype: task\r\n# keep me\r\ntitle: Hand written\r\nstatus: open\r\ncustom:\r\n  - a\r\n  - b\r\nlinks: [x]\r\ndue: 2026-12-01\r\n---\r\n\r\nFree *text*  with   odd spacing.\r\n\r\n\r\n- [ ] one\r\n- [ ] two\r\nTrailing line without newline";

    #[test]
    fn status_change_round_trips_everything_else_byte_for_byte() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("planner/tasks")).unwrap();
        let path = dir.path().join("planner/tasks/hand.md");
        fs::write(&path, HAND_WRITTEN).unwrap();
        let id: NoteId = "planner/tasks/hand".parse().unwrap();
        let t = set_task_status(dir.path(), &ws(), &id, TaskStatus::Done, None).unwrap();
        assert_eq!(t.status, TaskStatus::Done);
        let after = fs::read_to_string(&path).unwrap();
        assert_eq!(after, HAND_WRITTEN.replace("status: open", "status: done"));
        // Reopening restores the original exactly.
        set_task_status(dir.path(), &ws(), &id, TaskStatus::Open, None).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), HAND_WRITTEN);
    }

    #[test]
    fn field_updates_touch_only_their_lines_and_can_clear() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("planner/tasks")).unwrap();
        let path = dir.path().join("planner/tasks/hand.md");
        fs::write(&path, HAND_WRITTEN).unwrap();
        let id: NoteId = "planner/tasks/hand".parse().unwrap();
        let up = TaskUpsert {
            id: Some(id.clone()),
            title: Some("Renamed".into()),
            priority: Some(TaskPriority::Urgent),
            due: Some(String::new()),
            due_time: Some("07:30".into()),
            subject: Some("Physics".into()),
            ..TaskUpsert::default()
        };
        let t = upsert_task(dir.path(), &ws(), &up).unwrap();
        assert_eq!(
            (
                t.title.as_str(),
                t.priority,
                t.due.as_deref(),
                t.due_time.as_deref()
            ),
            ("Renamed", TaskPriority::Urgent, None, Some("07:30"))
        );
        let after = fs::read_to_string(&path).unwrap();
        assert!(after.contains("# keep me\r\ntitle: \"Renamed\"\r\n"));
        assert!(after.contains("custom:\r\n  - a\r\n  - b\r\nlinks: [x]\r\n"));
        assert!(!after.contains("due: 2026"));
        assert!(after.ends_with("Free *text*  with   odd spacing.\r\n\r\n\r\n- [ ] one\r\n- [ ] two\r\nTrailing line without newline"));
        // estimate 0 clears
        upsert_task(
            dir.path(),
            &ws(),
            &TaskUpsert {
                id: Some(id.clone()),
                estimate_min: Some(60),
                ..TaskUpsert::default()
            },
        )
        .unwrap();
        let t = upsert_task(
            dir.path(),
            &ws(),
            &TaskUpsert {
                id: Some(id),
                estimate_min: Some(0),
                ..TaskUpsert::default()
            },
        )
        .unwrap();
        assert_eq!(t.estimate_min, None);
    }

    #[test]
    fn checklist_and_body_updates() {
        let dir = tempfile::tempdir().unwrap();
        let t = create_task(dir.path(), "Plan");
        let items = vec![ChecklistItem {
            text: "a".into(),
            done: false,
            link: None,
        }];
        let t = upsert_task(
            dir.path(),
            &ws(),
            &TaskUpsert {
                id: Some(t.id),
                checklist: Some(items),
                ..TaskUpsert::default()
            },
        )
        .unwrap();
        assert_eq!(t.checklist.len(), 1);
        let t = upsert_task(
            dir.path(),
            &ws(),
            &TaskUpsert {
                id: Some(t.id),
                body: Some("Notes here".into()),
                ..TaskUpsert::default()
            },
        )
        .unwrap();
        assert_eq!(t.excerpt, "Notes here");
        assert_eq!(t.checklist.len(), 1, "body edit keeps the checklist");
        let text = fs::read_to_string(dir.path().join("planner/tasks/plan.md")).unwrap();
        assert!(text.ends_with("---\n\nNotes here\n\n- [ ] a\n"));
    }

    #[test]
    fn title_updates_h1_of_title_less_files_and_body_edit_pins_the_title() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("planner/tasks")).unwrap();
        let path = dir.path().join("planner/tasks/h.md");
        fs::write(&path, "---\ntype: task\n---\n# Old\n\ntext\n").unwrap();
        let id: NoteId = "planner/tasks/h".parse().unwrap();
        let t = upsert_task(
            dir.path(),
            &ws(),
            &TaskUpsert {
                id: Some(id.clone()),
                title: Some("New".into()),
                ..TaskUpsert::default()
            },
        )
        .unwrap();
        assert_eq!(t.title, "New");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "---\ntype: task\n---\n# New\n\ntext\n"
        );
        fs::write(&path, "---\ntype: task\n---\n# Keep\n\ntext\n").unwrap();
        let t = upsert_task(
            dir.path(),
            &ws(),
            &TaskUpsert {
                id: Some(id),
                body: Some("replaced".into()),
                ..TaskUpsert::default()
            },
        )
        .unwrap();
        assert_eq!(t.title, "Keep");
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("title: \"Keep\"")
        );
    }

    #[test]
    fn base_mtime_detects_external_edits() {
        let dir = tempfile::tempdir().unwrap();
        let t = create_task(dir.path(), "Conflicting");
        let ok =
            set_task_status(dir.path(), &ws(), &t.id, TaskStatus::Done, Some(t.mtime)).unwrap();
        assert_eq!(ok.status, TaskStatus::Done);
        let stale = set_task_status(
            dir.path(),
            &ws(),
            &t.id,
            TaskStatus::Open,
            Some(t.mtime - 1),
        );
        assert!(matches!(stale, Err(StorageError::Conflict(_))));
        assert_eq!(
            get_task(dir.path(), &ws(), &t.id).unwrap().status,
            TaskStatus::Done
        );
    }

    #[test]
    fn checklist_links_resolve_to_existing_notes() {
        let dir = tempfile::tempdir().unwrap();
        let other = create_task(dir.path(), "Other task");
        let t = upsert_task(
            dir.path(),
            &ws(),
            &TaskUpsert {
                title: Some("Parent".into()),
                checklist: Some(vec![
                    ChecklistItem {
                        text: "Other".into(),
                        done: false,
                        link: Some(other.id.clone()),
                    },
                    ChecklistItem {
                        text: "[[planner/tasks/ghost]]".into(),
                        done: false,
                        link: None,
                    },
                ]),
                ..TaskUpsert::default()
            },
        )
        .unwrap();
        assert_eq!(t.checklist[0].link.as_ref(), Some(&other.id));
        assert_eq!(t.checklist[0].text, "[[planner/tasks/other-task|Other]]");
        assert_eq!(t.checklist[1].link, None);
    }

    #[test]
    fn list_skips_non_tasks_and_sorts() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("planner/tasks");
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("note.md"), "---\ntype: note\n---\nx").unwrap();
        fs::write(base.join("plain.md"), "just text").unwrap();
        fs::write(base.join("data.txt"), "---\ntype: task\n---\n").unwrap();
        create_task(dir.path(), "Later");
        upsert_task(
            dir.path(),
            &ws(),
            &TaskUpsert {
                title: Some("Soon".into()),
                due: Some("2026-12-01".into()),
                ..TaskUpsert::default()
            },
        )
        .unwrap();
        let titles: Vec<_> = list_tasks(dir.path(), &ws())
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect();
        assert_eq!(titles, ["Soon", "Later"]);
        let empty = tempfile::tempdir().unwrap();
        assert!(list_tasks(empty.path(), &ws()).unwrap().is_empty());
    }

    #[test]
    fn quick_add_uses_subjects_dates_and_kind() {
        let dir = tempfile::tempdir().unwrap();
        super::super::files::save_subjects(
            dir.path(),
            vec![Subject {
                name: "Mathematics".into(),
                color: "#112233".into(),
            }],
        )
        .unwrap();
        let preview = quick_parse(dir.path(), "Practice 2 fri 18:00 #math", "2026-11-22").unwrap();
        assert_eq!(
            (preview.kind, preview.due.as_str()),
            (TaskKind::Practice, "2026-11-27")
        );
        let t = quick_add(
            dir.path(),
            &ws(),
            "Practice 2 fri 18:00 #math",
            "2026-11-22",
        )
        .unwrap();
        assert_eq!(t.title, "Practice 2");
        assert_eq!(
            (
                t.kind,
                t.due.as_deref(),
                t.due_time.as_deref(),
                t.subject.as_deref()
            ),
            (
                TaskKind::Practice,
                Some("2026-11-27"),
                Some("18:00"),
                Some("Mathematics")
            )
        );
        assert!(quick_add(dir.path(), &ws(), "   ", "2026-11-22").is_err());
        assert!(quick_parse(dir.path(), "x", "nope").is_err());
    }

    #[test]
    fn quick_add_in_a_subject_workspace_defaults_to_that_subject() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Physics");
        let mut created =
            crate::create_workspace(&root, "Physics", core_domain::WorkspaceKind::Course).unwrap();
        created.config.subject = Some("physics".into());
        crate::save_config(&root, &created.config).unwrap();
        let subjects = ["Physics", "Mathematics"].map(|name| Subject {
            name: name.into(),
            color: "#112233".into(),
        });
        super::super::files::save_subjects(&root, subjects.to_vec()).unwrap();
        let plain = quick_parse(&root, "Lab report fri", "2026-11-22").unwrap();
        assert_eq!(plain.subject.as_deref(), Some("Physics"));
        let other = quick_parse(&root, "Exercises fri #math", "2026-11-22").unwrap();
        assert_eq!(other.subject.as_deref(), Some("Mathematics"));
    }
}
