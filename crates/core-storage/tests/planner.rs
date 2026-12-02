//! Planner behaviour over real workspace folders: indexing of task files, cross-workspace
//! views, Locked-In import and the exports.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use core_domain::planner::{
    BlockKind, ChecklistItem, FocusSession, Grade, NotifySettings, ScheduleBlock, Subject,
    TaskGroup, TaskPriority, TaskQuery, TaskStatus, TaskUpsert,
};
use core_domain::{NoteId, WorkspaceId};
use core_planner::date;
use core_storage::{Index, planner};
use rusqlite::Connection;

fn ws(id: &str) -> WorkspaceId {
    id.parse().expect("workspace id")
}

fn folder() -> tempfile::TempDir {
    tempfile::tempdir().expect("tmp")
}

fn task(
    root: &Path,
    w: &WorkspaceId,
    title: &str,
    due: Option<&str>,
) -> core_domain::planner::PlannerTask {
    planner::upsert_task(
        root,
        w,
        &TaskUpsert {
            title: Some(title.into()),
            due: due.map(str::to_owned),
            ..TaskUpsert::default()
        },
    )
    .expect("task")
}

fn block(day: u8, start: &str, end: &str) -> ScheduleBlock {
    ScheduleBlock {
        id: String::new(),
        subject: Some("Algebra".into()),
        kind: BlockKind::Class,
        title: None,
        room: Some("A1".into()),
        day,
        start: start.into(),
        end: end.into(),
        from: None,
        until: None,
        component: None,
        task: None,
    }
}

fn count(root: &Path, sql: &str) -> i64 {
    let conn = Connection::open(root.join(".researchos/cache/index.db")).expect("db");
    conn.query_row(sql, [], |r| r.get(0)).expect("count")
}

// Monday 2026-11-23 10:30 UTC.
fn now() -> i64 {
    date::local_ms("2026-11-23", 630, 0).expect("now")
}

#[test]
fn indexer_fills_task_tables_and_cache_reads_match_file_reads() {
    let dir = folder();
    let w = ws("a");
    let other = task(dir.path(), &w, "Other task", Some("2026-11-24"));
    planner::upsert_task(
        dir.path(),
        &w,
        &TaskUpsert {
            title: Some("Parent".into()),
            due: Some("2026-11-23".into()),
            priority: Some(TaskPriority::High),
            checklist: Some(vec![
                ChecklistItem {
                    text: "step one".into(),
                    done: true,
                    link: None,
                },
                // Resolved through the title key, not the path.
                ChecklistItem {
                    text: "[[Other task]]".into(),
                    done: false,
                    link: None,
                },
            ]),
            ..TaskUpsert::default()
        },
    )
    .expect("parent");
    fs::write(
        dir.path().join("notes.md"),
        "---\ntype: task\n---\nnot under planner/tasks",
    )
    .expect("note");

    let roots = vec![(w.clone(), dir.path().to_path_buf())];
    let query = TaskQuery::default();
    let (from_files, _) = planner::tasks(&query, &roots, "2026-11-23");

    let idx = Index::open(dir.path()).expect("open");
    idx.full_scan(&mut |_, _| {}).expect("scan");
    assert_eq!(count(dir.path(), "SELECT COUNT(*) FROM tasks"), 2);
    assert_eq!(count(dir.path(), "SELECT COUNT(*) FROM task_checklist"), 2);
    assert_eq!(
        count(
            dir.path(),
            "SELECT COUNT(*) FROM task_checklist WHERE link = 'planner/tasks/other-task'"
        ),
        1
    );

    let (from_cache, skipped) = planner::tasks(&query, &roots, "2026-11-23");
    assert!(skipped.is_empty());
    // The cache resolves title links; files only resolve path links. Everything else is equal.
    let strip = |mut b: Vec<core_domain::planner::TaskBucket>| {
        for bucket in &mut b {
            for t in &mut bucket.tasks {
                for i in &mut t.checklist {
                    i.link = None;
                }
            }
        }
        b
    };
    assert_eq!(strip(from_cache.clone()), strip(from_files));
    let parent = from_cache
        .iter()
        .flat_map(|b| &b.tasks)
        .find(|t| t.title == "Parent")
        .expect("parent");
    assert_eq!(parent.checklist[1].link.as_ref(), Some(&other.id));
    assert_eq!(parent.priority, TaskPriority::High);

    // A task turned into a plain note disappears from the cache tables.
    let path = dir.path().join("planner/tasks/other-task.md");
    fs::write(&path, "# Just a note\n").expect("rewrite");
    idx.apply_changes(&[path]).expect("apply");
    assert_eq!(count(dir.path(), "SELECT COUNT(*) FROM tasks"), 1);
}

#[test]
fn checklist_links_resolve_regardless_of_scan_order() {
    let dir = folder();
    let w = ws("a");
    let linking = |title: &str, target: &str| TaskUpsert {
        title: Some(title.into()),
        checklist: Some(vec![ChecklistItem {
            text: format!("[[{target}]]"),
            done: false,
            link: None,
        }]),
        ..TaskUpsert::default()
    };
    planner::upsert_task(dir.path(), &w, &linking("Alpha", "Zulu")).expect("alpha");
    let zulu = task(dir.path(), &w, "Zulu", None);
    let idx = Index::open(dir.path()).expect("open");
    idx.full_scan(&mut |_, _| {}).expect("scan");
    let linked = |id: &str| {
        count(
            dir.path(),
            &format!("SELECT COUNT(*) FROM task_checklist WHERE link = '{id}'"),
        )
    };
    assert_eq!(linked(zulu.id.as_str()), 1);

    // A target created after the linking task is picked up by the incremental path.
    planner::upsert_task(dir.path(), &w, &linking("Bravo", "Yankee")).expect("bravo");
    idx.apply_changes(&[dir.path().join("planner/tasks/bravo.md")])
        .expect("apply bravo");
    let yankee = task(dir.path(), &w, "Yankee", None);
    idx.apply_changes(&[dir.path().join("planner/tasks/yankee.md")])
        .expect("apply yankee");
    assert_eq!(linked(yankee.id.as_str()), 1);
}

#[test]
fn stale_cache_falls_back_to_files() {
    let dir = folder();
    let w = ws("a");
    let t = task(dir.path(), &w, "First", Some("2026-11-23"));
    let idx = Index::open(dir.path()).expect("open");
    idx.full_scan(&mut |_, _| {}).expect("scan");
    // Edited behind the index's back (no apply): the view must still show the new status.
    std::thread::sleep(std::time::Duration::from_millis(20));
    planner::set_task_status(dir.path(), &w, &t.id, TaskStatus::Done, None).expect("done");
    let roots = vec![(w, dir.path().to_path_buf())];
    let query = TaskQuery {
        include_done: true,
        ..TaskQuery::default()
    };
    let (buckets, _) = planner::tasks(&query, &roots, "2026-11-23");
    assert_eq!(buckets[0].tasks[0].status, TaskStatus::Done);
    let (open_only, _) = planner::tasks(&TaskQuery::default(), &roots, "2026-11-23");
    assert!(open_only.is_empty());
}

#[test]
fn task_query_filters_by_workspace_search_subject_and_status() {
    let (a, b) = (folder(), folder());
    let (wa, wb) = (ws("a"), ws("b"));
    task(a.path(), &wa, "Read Árbol paper", None);
    let t = task(b.path(), &wb, "Write report", None);
    planner::upsert_task(
        b.path(),
        &wb,
        &TaskUpsert {
            id: Some(t.id.clone()),
            subject: Some("Física".into()),
            ..TaskUpsert::default()
        },
    )
    .expect("subject");
    let discarded = task(b.path(), &wb, "Old idea", None);
    planner::set_task_status(b.path(), &wb, &discarded.id, TaskStatus::Discarded, None)
        .expect("discard");
    let roots = vec![
        (wa.clone(), a.path().to_path_buf()),
        (wb.clone(), b.path().to_path_buf()),
    ];
    let titles = |q: TaskQuery| -> Vec<String> {
        planner::tasks(&q, &roots, "2026-11-23")
            .0
            .into_iter()
            .flat_map(|b| b.tasks)
            .map(|t| t.title)
            .collect()
    };
    assert_eq!(titles(TaskQuery::default()).len(), 2);
    assert_eq!(
        titles(TaskQuery {
            workspaces: vec![wa],
            ..TaskQuery::default()
        }),
        ["Read Árbol paper"]
    );
    assert_eq!(
        titles(TaskQuery {
            search: Some("arbol".into()),
            ..TaskQuery::default()
        }),
        ["Read Árbol paper"]
    );
    assert_eq!(
        titles(TaskQuery {
            subject: Some("fisica".into()),
            ..TaskQuery::default()
        }),
        ["Write report"]
    );
    assert_eq!(
        titles(TaskQuery {
            include_discarded: true,
            ..TaskQuery::default()
        })
        .len(),
        3
    );
}

#[test]
fn today_merges_workspaces_and_reports_missing_ones() {
    let (a, b) = (folder(), folder());
    let (wa, wb) = (ws("a"), ws("b"));
    // Mondays: 09:00-10:00 in A (running at 10:30? no: finished), 11:00-12:00 in B (next).
    planner::upsert_block(a.path(), block(1, "09:00", "10:00"), false).expect("block");
    planner::upsert_block(b.path(), block(1, "10:00", "11:00"), false).expect("block");
    planner::upsert_block(b.path(), block(2, "10:00", "11:00"), false).expect("block");
    task(a.path(), &wa, "Overdue", Some("2026-11-20"));
    task(a.path(), &wa, "Due today", Some("2026-11-23"));
    task(b.path(), &wb, "Next week", Some("2026-11-30"));
    task(b.path(), &wb, "Far away", Some("2027-03-01"));
    task(b.path(), &wb, "No date", None);
    let done = task(b.path(), &wb, "Finished", Some("2026-11-23"));
    planner::set_task_status(b.path(), &wb, &done.id, TaskStatus::Done, None).expect("done");
    let start = date::local_ms("2026-11-23", 9 * 60, 0).expect("start");
    planner::log_focus(
        a.path(),
        &FocusSession {
            workspace: wa.clone(),
            start,
            end: start + 1_500_000,
            minutes: 25,
            completed: true,
            task: None,
        },
    )
    .expect("log");

    let roots = vec![
        (wa, a.path().to_path_buf()),
        (wb, b.path().to_path_buf()),
        (ws("gone"), PathBuf::from("C:/definitely/not/here")),
    ];
    let view = planner::today(&roots, now(), 0);
    assert_eq!(view.date, "2026-11-23");
    assert_eq!(view.skipped.len(), 1);
    assert!(view.skipped[0].starts_with("gone:"));
    let ids: Vec<_> = view
        .blocks
        .iter()
        .map(|o| (o.workspace.to_string(), o.block.start.clone()))
        .collect();
    assert_eq!(
        ids,
        [("a".into(), "09:00".into()), ("b".into(), "10:00".into())]
    );
    // 10:30 is inside B's 10:00-11:00 block; the next one is Tuesday's.
    assert_eq!(
        view.current.as_ref().map(|o| o.workspace.to_string()),
        Some("b".into())
    );
    assert_eq!(
        view.next.as_ref().map(|o| o.date.as_str()),
        Some("2026-11-24")
    );
    let groups: Vec<_> = view
        .tasks
        .iter()
        .map(|b| (b.group, b.tasks.len()))
        .collect();
    assert_eq!(
        groups,
        [
            (TaskGroup::Overdue, 1),
            (TaskGroup::Today, 1),
            (TaskGroup::Next7Days, 1)
        ]
    );
    assert_eq!(view.focus.today_min, 25);
    assert_eq!(view.focus.streak_days, 1);
}

#[test]
fn week_occurrences_cover_monday_to_sunday() {
    let a = folder();
    planner::upsert_block(a.path(), block(1, "09:00", "10:00"), false).expect("block");
    planner::upsert_block(a.path(), block(7, "09:00", "10:00"), false).expect("block");
    let roots = vec![(ws("a"), a.path().to_path_buf())];
    let (occs, skipped) = planner::week(&roots, "2026-11-25", 0);
    assert!(skipped.is_empty());
    let dates: Vec<_> = occs.iter().map(|o| o.date.as_str()).collect();
    assert_eq!(dates, ["2026-11-23", "2026-11-29"]);
    assert_eq!(planner::week(&roots, "nope", 0).0.len(), 0);
}

const BACKUP: &str = r##"{
  "version": 2, "exportedAt": "2026-11-22T10:00:00.000Z",
  "subjects": [{"id": "cs1", "name": "Programación", "color": "#112233", "createdAt": "2026-09-01T08:00:00.000Z"}],
  "tasks": [
    {"id": "ct1", "subjectId": "cs1", "title": "Entrega 1", "dueDate": "2026-11-25T12:00:00.000Z", "dueTime": "18:00",
     "status": "pending", "taskType": "practice", "priority": "high", "estimatedMinutes": 90, "component": "practice",
     "notes": "Leer enunciado", "createdAt": "2026-11-01T09:00:00.000Z"},
    {"id": "ct2", "subjectId": "cs1", "title": "Entrega 1", "dueDate": "2026-11-26T12:00:00.000Z", "dueTime": null,
     "status": "done", "createdAt": "2026-11-01T09:00:00.000Z"}
  ],
  "blocks": [{"id": "cb1", "taskId": "ct1", "subjectId": "cs1", "type": "class", "title": null, "room": "A-12",
     "component": "theory", "startTime": "10:00", "endTime": "12:00", "dayOfWeek": 2,
     "startsOn": "2026-09-14T12:00:00.000Z", "endsOn": null, "createdAt": "2026-09-01T08:00:00.000Z"}],
  "grades": [{"id": "cg1", "subjectId": "cs1", "title": "Parcial", "component": "theory", "score": 6.5, "maxScore": 10,
     "weight": 40, "gradedAt": "2026-10-20T12:00:00.000Z", "notes": null, "createdAt": "2026-10-20T12:00:00.000Z"}],
  "sessions": [{"id": "cp1", "taskId": "ct1", "startTime": "2026-11-20T10:00:00.000Z",
     "endTime": "2026-11-20T10:25:00.000Z", "durationMinutes": 25, "completed": true}],
  "checklist": [
    {"id": "ci1", "taskId": "ct1", "linkedTaskId": null, "title": "Leer", "completed": true, "position": 0, "createdAt": "2026-11-01T09:00:00.000Z"},
    {"id": "ci2", "taskId": "ct1", "linkedTaskId": "ct2", "title": "Repaso", "completed": false, "position": 1, "createdAt": "2026-11-01T09:00:00.000Z"}
  ]
}"##;

#[test]
fn import_writes_files_and_is_idempotent() {
    let dir = folder();
    let w = ws("a");
    let dry = planner::import_lockedin(dir.path(), &w, BACKUP, true).expect("dry run");
    assert!(dry.dry_run);
    assert_eq!(
        (
            dry.subjects,
            dry.tasks,
            dry.checklist_items,
            dry.blocks,
            dry.grades,
            dry.sessions
        ),
        (1, 2, 2, 1, 1, 1)
    );
    assert!(
        !dir.path().join("planner").exists(),
        "dry run must not write"
    );

    let r = planner::import_lockedin(dir.path(), &w, BACKUP, false).expect("import");
    assert_eq!(
        (
            r.subjects,
            r.tasks,
            r.checklist_items,
            r.blocks,
            r.grades,
            r.sessions
        ),
        (1, 2, 2, 1, 1, 1)
    );
    assert!(r.skipped.is_empty());

    let tasks = planner::list_tasks(dir.path(), &w).expect("tasks");
    assert_eq!(tasks.len(), 2);
    let first = tasks
        .iter()
        .find(|t| t.due.as_deref() == Some("2026-11-25"))
        .expect("first");
    assert_eq!(first.id.as_str(), "planner/tasks/entrega-1");
    assert_eq!(
        (
            first.status,
            first.priority,
            first.due_time.as_deref(),
            first.estimate_min
        ),
        (
            TaskStatus::Open,
            TaskPriority::High,
            Some("18:00"),
            Some(90)
        )
    );
    assert_eq!(first.subject.as_deref(), Some("Programación"));
    assert_eq!(first.excerpt, "Leer enunciado");
    // The second "Entrega 1" got its own file, and the checklist links to it.
    let second = tasks
        .iter()
        .find(|t| t.due.as_deref() == Some("2026-11-26"))
        .expect("second");
    assert_eq!(second.id.as_str(), "planner/tasks/entrega-1-2");
    assert_eq!(second.status, TaskStatus::Done);
    assert_eq!(first.checklist.len(), 2);
    assert!(first.checklist[0].done);
    assert_eq!(first.checklist[1].link.as_ref(), Some(&second.id));
    let text = fs::read_to_string(dir.path().join("planner/tasks/entrega-1.md")).expect("file");
    assert!(text.contains("importedFrom: \"lockedin:ct1\""));

    let blocks = planner::get_schedule(dir.path()).expect("blocks");
    assert_eq!(
        (
            blocks[0].id.as_str(),
            blocks[0].day,
            blocks[0].subject.as_deref()
        ),
        ("cb1", 2, Some("Programación"))
    );
    assert_eq!(blocks[0].task.as_ref(), Some(&first.id));
    assert_eq!(
        planner::get_grades(dir.path()).expect("grades")[0].id,
        "cg1"
    );
    let focus = planner::read_focus(dir.path(), &w).expect("focus");
    assert_eq!(
        (focus.len(), focus[0].minutes, focus[0].task.as_ref()),
        (1, 25, Some(&first.id))
    );
    assert_eq!(
        planner::get_subjects(dir.path()).expect("subjects")[0].name,
        "Programación"
    );

    // Re-import: nothing new, everything reported as skipped, files untouched.
    let again = planner::import_lockedin(dir.path(), &w, BACKUP, false).expect("again");
    assert_eq!(
        (
            again.subjects,
            again.tasks,
            again.blocks,
            again.grades,
            again.sessions
        ),
        (0, 0, 0, 0, 0)
    );
    assert_eq!(again.skipped.len(), 1 + 2 + 1 + 1 + 1);
    assert_eq!(planner::list_tasks(dir.path(), &w).expect("tasks").len(), 2);
    assert_eq!(planner::read_focus(dir.path(), &w).expect("focus").len(), 1);
}

#[test]
fn import_rejects_bad_backups_without_writing() {
    let dir = folder();
    let w = ws("a");
    for bad in [
        "not json",
        "{\"version\": 9}",
        &BACKUP.replace("\"cs1\", \"name\"", "\"cs9\", \"name\""),
    ] {
        let err = planner::import_lockedin(dir.path(), &w, bad, false).expect_err("must fail");
        assert!(
            matches!(err, core_storage::StorageError::Invalid(_)),
            "{err}"
        );
    }
    let huge = " ".repeat(planner::MAX_BACKUP_BYTES + 1);
    assert!(planner::import_lockedin(dir.path(), &w, &huge, false).is_err());
    assert!(!dir.path().join("planner").exists());
}

#[test]
fn imported_tasks_are_indexed_and_ics_contains_them() {
    let dir = folder();
    let w = ws("a");
    planner::import_lockedin(dir.path(), &w, BACKUP, false).expect("import");
    let idx = Index::open(dir.path()).expect("open");
    idx.full_scan(&mut |_, _| {}).expect("scan");
    assert_eq!(count(dir.path(), "SELECT COUNT(*) FROM tasks"), 2);
    let roots = vec![(w, dir.path().to_path_buf())];
    let ics = planner::export_ics(&roots, now(), 0, "Europe/Madrid");
    assert!(ics.contains("SUMMARY:Programación · Entrega 1\r\n"));
    assert!(ics.contains("DTSTART;TZID=Europe/Madrid:20261125T173000\r\n"));
    assert!(ics.contains("RRULE:FREQ=WEEKLY;BYDAY=TU\r\n"));
    assert_eq!(
        ics.matches("BEGIN:VEVENT").count(),
        2,
        "one block + one open task"
    );
    assert!(ics.split("\r\n").all(|l| l.len() <= 75));
}

#[test]
fn reminders_use_all_workspaces_and_skip_sent_keys() {
    let dir = folder();
    let w = ws("a");
    planner::upsert_block(dir.path(), block(1, "10:35", "11:30"), false).expect("block");
    planner::upsert_task(
        dir.path(),
        &w,
        &TaskUpsert {
            title: Some("Hand in".into()),
            due: Some("2026-11-23".into()),
            due_time: Some("11:15".into()),
            ..TaskUpsert::default()
        },
    )
    .expect("task");
    let roots = vec![(w, dir.path().to_path_buf())];
    let settings = NotifySettings::default();
    let first = planner::reminders(&roots, now(), 0, &settings, &HashSet::new());
    let kinds: Vec<_> = first
        .iter()
        .map(|r| r.key.split(':').next().unwrap_or("").to_owned())
        .collect();
    assert_eq!(kinds, ["digest", "due", "block"]);
    let sent: HashSet<String> = first.iter().map(|r| r.key.clone()).collect();
    assert!(planner::reminders(&roots, now(), 0, &settings, &sent).is_empty());
    let off = NotifySettings {
        enabled: false,
        ..settings
    };
    assert!(planner::reminders(&roots, now(), 0, &off, &HashSet::new()).is_empty());
}

#[test]
fn focus_stats_and_grade_summaries_over_workspaces() {
    let dir = folder();
    let w = ws("a");
    planner::save_subjects(
        dir.path(),
        vec![Subject {
            name: "Algebra".into(),
            color: "#112233".into(),
        }],
    )
    .expect("subjects");
    planner::upsert_grade(
        dir.path(),
        Grade {
            id: String::new(),
            subject: "Algebra".into(),
            title: "Midterm".into(),
            component: None,
            score: 6.0,
            max: 10.0,
            weight: 50.0,
            date: None,
            notes: None,
        },
    )
    .expect("grade");
    let s = &planner::grade_summaries(dir.path(), &[]).expect("summaries")[0];
    assert!((s.secured - 3.0).abs() < 1e-9);
    let start = date::local_ms("2026-11-22", 600, 0).expect("start");
    planner::log_focus(
        dir.path(),
        &FocusSession {
            workspace: w.clone(),
            start,
            end: start + 60_000,
            minutes: 1,
            completed: true,
            task: Some(NoteId::try_from("planner/tasks/x".to_owned()).expect("id")),
        },
    )
    .expect("log");
    let roots = vec![(w, dir.path().to_path_buf())];
    let (stats, skipped) = planner::focus_stats(&roots, now(), 0);
    assert!(skipped.is_empty());
    assert_eq!(
        (stats.total_min, stats.streak_days, stats.today_min),
        (1, 1, 0)
    );
}

#[test]
fn cross_workspace_views_carry_subject_colors() {
    let dir = folder();
    let w = ws("a");
    planner::save_subjects(
        dir.path(),
        vec![Subject {
            name: "Algebra".into(),
            color: "#112233".into(),
        }],
    )
    .expect("subjects");
    for (title, subject) in [("T", "algebra"), ("U", "Unknown")] {
        planner::upsert_task(
            dir.path(),
            &w,
            &TaskUpsert {
                title: Some(title.into()),
                due: Some("2026-11-23".into()),
                subject: Some(subject.into()),
                ..TaskUpsert::default()
            },
        )
        .expect("task");
    }
    planner::upsert_block(dir.path(), block(1, "09:00", "10:00"), false).expect("block");
    let roots = vec![(w, dir.path().to_path_buf())];
    let (buckets, _) = planner::tasks(&TaskQuery::default(), &roots, "2026-11-23");
    let colors: Vec<_> = buckets[0]
        .tasks
        .iter()
        .map(|t| (t.title.as_str(), t.subject_color.as_deref()))
        .collect();
    assert_eq!(colors, [("T", Some("#112233")), ("U", None)]);
    let view = planner::today(&roots, now(), 0);
    assert_eq!(view.blocks[0].subject_color.as_deref(), Some("#112233"));
    assert_eq!(
        planner::week(&roots, "2026-11-23", 0).0[0]
            .subject_color
            .as_deref(),
        Some("#112233")
    );
}

#[test]
fn subject_catalog_groups_nest_validate_and_survive_subject_edits() {
    use core_domain::planner::{SubjectCatalog, SubjectGroup};
    let dir = folder();
    let subject = |name: &str| Subject {
        name: name.into(),
        color: "#3b82f6".into(),
    };
    let saved = planner::save_catalog(
        dir.path(),
        SubjectCatalog {
            subjects: vec![subject("DDSI"), subject("Algebra"), subject("English C1")],
            groups: vec![
                SubjectGroup {
                    path: " University / 2nd  year ".into(),
                    subjects: vec!["ddsi".into(), "Algebra".into(), "ghost".into()],
                },
                SubjectGroup {
                    path: "Languages".into(),
                    subjects: vec!["English C1".into(), "DDSI".into()],
                },
                SubjectGroup {
                    path: "University/3rd year".into(),
                    subjects: vec![],
                },
            ],
        },
    )
    .expect("save");
    let paths: Vec<_> = saved.groups.iter().map(|g| g.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "Languages",
            "University",
            "University/2nd year",
            "University/3rd year"
        ]
    );
    assert_eq!(saved.groups[2].subjects, ["Algebra", "DDSI"]);
    assert_eq!(
        saved.groups[0].subjects,
        ["English C1"],
        "a subject is in one group"
    );
    assert_eq!(planner::get_catalog(dir.path()).expect("read"), saved);

    // Editing only the subject list keeps the groups and drops removed members.
    planner::save_subjects(dir.path(), vec![subject("Algebra"), subject("English C1")])
        .expect("subjects");
    let after = planner::get_catalog(dir.path()).expect("read");
    assert_eq!(after.groups[2].subjects, ["Algebra"]);
    assert_eq!(after.groups.len(), 4);

    for bad in ["", "A//B", "A/B/C/D/E", &"x".repeat(61)] {
        let err = planner::save_catalog(
            dir.path(),
            SubjectCatalog {
                subjects: vec![],
                groups: vec![SubjectGroup {
                    path: bad.into(),
                    subjects: vec![],
                }],
            },
        );
        assert!(err.is_err(), "{bad:?}");
    }
}

#[test]
fn per_workspace_planner_data_moves_once_into_the_shared_planner() {
    let (a, b, shared) = (folder(), folder(), folder());
    let subject = |name: &str, color: &str| Subject {
        name: name.into(),
        color: color.into(),
    };
    planner::save_subjects(a.path(), vec![subject("Algebra", "#111111")]).expect("a");
    planner::save_subjects(
        b.path(),
        vec![subject("algebra", "#222222"), subject("Physics", "#333333")],
    )
    .expect("b");
    let block_a = planner::upsert_block(a.path(), block(1, "09:00", "10:00"), false).expect("a");
    let mut clash = block(2, "09:00", "10:00");
    clash.id = String::new();
    let block_b = planner::upsert_block(b.path(), clash, false).expect("b");
    let roots = vec![a.path().to_path_buf(), b.path().to_path_buf()];

    assert!(planner::migrate_to_shared(shared.path(), &roots).expect("migrate"));
    let subjects = planner::get_subjects(shared.path()).expect("subjects");
    assert_eq!(
        subjects
            .iter()
            .map(|s| (s.name.as_str(), s.color.as_str()))
            .collect::<Vec<_>>(),
        [("Algebra", "#111111"), ("Physics", "#333333")]
    );
    let ids: HashSet<String> = planner::get_schedule(shared.path())
        .expect("blocks")
        .into_iter()
        .map(|b| b.id)
        .collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&block_a.id) || ids.contains(&block_b.id));
    assert!(planner::get_subjects(a.path()).expect("moved").is_empty());
    assert!(a.path().join("planner/subjects.migrated.yaml").is_file());
    assert!(a.path().join("planner/schedule.migrated.yaml").is_file());

    // Second run: the shared planner already has data, nothing moves again.
    planner::save_subjects(a.path(), vec![subject("Late", "#444444")]).expect("late");
    assert!(!planner::migrate_to_shared(shared.path(), &roots).expect("again"));
    assert!(a.path().join("planner/subjects.yaml").is_file());
}
