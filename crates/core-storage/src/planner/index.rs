//! Cache side of tasks: filled while notes are indexed, read by the cross-workspace
//! aggregation (`aggregate.rs`).

use std::fs;
use std::path::Path;

use core_domain::planner::{
    ChecklistItem, Component, PlannerTask, TaskKind, TaskPriority, TaskStatus,
};
use core_domain::{NoteId, SCHEMA_VERSION, WorkspaceId};
use rusqlite::{Connection, OpenFlags, params};

use super::taskfile::{
    TASKS_DIR, component_str, kind_str, priority_str, status_str, wikilink_target,
};
use crate::Result;
use crate::index::mtime_ms;
use crate::note::{self, NoteRow};

/// Replace the `tasks` / `task_checklist` rows of a note: removed when the note is not (or
/// no longer) a planner task. Called from the note writer inside its transaction.
pub(crate) fn write_task(tx: &Connection, n: &NoteRow) -> Result<()> {
    tx.prepare_cached("DELETE FROM tasks WHERE note_id = ?1")?
        .execute(params![n.id])?;
    let Some(t) = &n.task else { return Ok(()) };
    tx.prepare_cached(
        "INSERT INTO tasks(note_id, title, status, kind, priority, due, due_time, estimate_min,
                           subject, component, excerpt, mtime_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?
    .execute(params![
        n.id,
        t.title,
        status_str(t.status),
        kind_str(t.kind),
        priority_str(t.priority),
        t.due,
        t.due_time,
        t.estimate_min,
        t.subject,
        t.component.map(component_str),
        t.excerpt,
        n.mtime_ms
    ])?;
    if t.checklist.is_empty() {
        return Ok(());
    }
    let mut resolve = tx.prepare_cached(
        "SELECT note_id FROM note_keys WHERE key = ?1 ORDER BY rank, note_id LIMIT 1",
    )?;
    let mut insert = tx.prepare_cached(
        "INSERT INTO task_checklist(note_id, pos, text, done, link) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (pos, item) in t.checklist.iter().enumerate() {
        let link: Option<String> = wikilink_target(&item.text).and_then(|target| {
            resolve
                .query_row(params![note::target_key(target)], |r| r.get(0))
                .ok()
        });
        insert.execute(params![
            n.id,
            i64::try_from(pos).unwrap_or(i64::MAX),
            item.text,
            item.done,
            link
        ])?;
    }
    Ok(())
}

/// Resolve checklist links whose target note was not indexed yet when the task was written.
/// The walk order of a scan is filesystem-dependent (alphabetical on NTFS, hashed on ext4),
/// so the indexer calls this once every note of a batch is in `note_keys`.
pub(crate) fn resolve_pending_links(tx: &Connection) -> Result<()> {
    let pending: Vec<(String, i64, String)> = tx
        .prepare_cached(
            "SELECT note_id, pos, text FROM task_checklist
             WHERE link IS NULL AND instr(text, '[[') > 0",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if pending.is_empty() {
        return Ok(());
    }
    let mut resolve = tx.prepare_cached(
        "SELECT note_id FROM note_keys WHERE key = ?1 ORDER BY rank, note_id LIMIT 1",
    )?;
    let mut update =
        tx.prepare_cached("UPDATE task_checklist SET link = ?3 WHERE note_id = ?1 AND pos = ?2")?;
    for (note_id, pos, text) in pending {
        let Some(target) = wikilink_target(&text) else {
            continue;
        };
        let link: Option<String> = resolve
            .query_row(params![note::target_key(target)], |r| r.get(0))
            .ok();
        if let Some(link) = link {
            update.execute(params![note_id, pos, link])?;
        }
    }
    Ok(())
}

fn parse_status(s: &str) -> TaskStatus {
    match s {
        "done" => TaskStatus::Done,
        "discarded" => TaskStatus::Discarded,
        _ => TaskStatus::Open,
    }
}

fn parse_kind(s: &str) -> TaskKind {
    match s {
        "exam" => TaskKind::Exam,
        "practice" => TaskKind::Practice,
        _ => TaskKind::Task,
    }
}

fn parse_priority(s: &str) -> TaskPriority {
    match s {
        "low" => TaskPriority::Low,
        "high" => TaskPriority::High,
        "urgent" => TaskPriority::Urgent,
        _ => TaskPriority::Normal,
    }
}

fn parse_component(s: Option<String>) -> Option<Component> {
    match s.as_deref() {
        Some("theory") => Some(Component::Theory),
        Some("practice") => Some(Component::Practice),
        _ => None,
    }
}

/// Tasks of a workspace straight from its cache, or `None` when the cache is missing, from
/// another schema version, or visibly stale (the `planner/tasks` folder does not match the
/// cached count and total mtime). Read-only; never creates or modifies the database.
pub(crate) fn cached_tasks(root: &Path, workspace: &WorkspaceId) -> Option<Vec<PlannerTask>> {
    let db = root.join(".researchos").join("cache").join("index.db");
    if !db.is_file() {
        return None;
    }
    let (files, files_mtime_sum) = disk_fingerprint(&root.join(TASKS_DIR))?;
    let conn = Connection::open_with_flags(
        &db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    let version: u32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .ok()?;
    if version != SCHEMA_VERSION {
        return None;
    }
    let (count, sum): (i64, Option<i64>) = conn
        .query_row("SELECT COUNT(*), SUM(mtime_ms) FROM tasks", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .ok()?;
    if usize::try_from(count).ok()? != files || sum.unwrap_or(0) != files_mtime_sum {
        return None;
    }
    let mut checklists: std::collections::HashMap<String, Vec<ChecklistItem>> =
        std::collections::HashMap::new();
    {
        let mut stmt = conn
            .prepare_cached(
                "SELECT note_id, text, done, link FROM task_checklist ORDER BY note_id, pos",
            )
            .ok()?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    ChecklistItem {
                        text: r.get(1)?,
                        done: r.get(2)?,
                        link: r.get::<_, Option<String>>(3)?.and_then(|l| l.parse().ok()),
                    },
                ))
            })
            .ok()?;
        for row in rows {
            let (id, item) = row.ok()?;
            checklists.entry(id).or_default().push(item);
        }
    }
    let mut stmt = conn
        .prepare_cached(
            "SELECT note_id, title, status, kind, priority, due, due_time, estimate_min, subject,
                    component, excerpt, mtime_ms FROM tasks",
        )
        .ok()?;
    let rows = stmt
        .query_map([], |r| {
            let id: String = r.get(0)?;
            Ok((
                id,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<u32>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, String>(10)?,
                r.get::<_, i64>(11)?,
            ))
        })
        .ok()?;
    let mut out = Vec::with_capacity(files);
    for row in rows {
        let (
            id,
            title,
            status,
            kind,
            priority,
            due,
            due_time,
            estimate,
            subject,
            component,
            excerpt,
            mtime,
        ) = row.ok()?;
        let checklist = checklists.remove(&id).unwrap_or_default();
        out.push(PlannerTask {
            subject_color: None,
            id: id.parse::<NoteId>().ok()?,
            workspace: workspace.clone(),
            title,
            status: parse_status(&status),
            kind: parse_kind(&kind),
            priority: parse_priority(&priority),
            due,
            due_time,
            estimate_min: estimate,
            subject,
            component: parse_component(component),
            checklist,
            excerpt,
            mtime,
        });
    }
    Some(out)
}

/// `(markdown files, sum of their mtimes)` directly inside `dir`; `None` when the folder holds
/// sub-folders (the flat cache comparison would not be reliable) or cannot be read.
fn disk_fingerprint(dir: &Path) -> Option<(usize, i64)> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some((0, 0)),
        Err(_) => return None,
    };
    let (mut count, mut sum) = (0_usize, 0_i64);
    for entry in entries {
        let entry = entry.ok()?;
        let meta = entry.metadata().ok()?;
        if meta.is_dir() {
            return None;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if meta.is_file()
            && name.len() > 3
            && name[name.len() - 3..].eq_ignore_ascii_case(".md")
            && !name.starts_with('.')
        {
            count += 1;
            sum = sum.saturating_add(mtime_ms(&meta));
        }
    }
    Some((count, sum))
}
