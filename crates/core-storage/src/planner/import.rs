//! Locked-In backup (JSON v1/v2) -> planner files of one workspace, idempotently.
//!
//! Tasks become `planner/tasks/<slug>.md` with frontmatter `importedFrom: "lockedin:<cuid>"`;
//! a task whose marker already exists is skipped, as are blocks/grades with a known id and
//! sessions with a known `(start, end)`. Subjects merge by name (case-insensitive).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::Path;

use core_domain::planner::{ChecklistItem, ImportReport, TaskUpsert};
use core_domain::{NoteId, WorkspaceId};
use core_planner::backup::{self, ImportTask};
use core_planner::schedule;

use super::files::{
    get_grades, get_schedule, get_subjects, log_focus, read_focus, save_grades, save_schedule,
    save_subjects,
};
use super::taskfile::{self, TASKS_DIR, quote};
use super::taskops::new_text;
use crate::knowledge::slugify;
use crate::{Result, StorageError};

/// Largest accepted backup file, like Locked-In.
pub const MAX_BACKUP_BYTES: usize = 5 * 1024 * 1024;

fn marker(source_id: &str) -> String {
    format!("lockedin:{source_id}")
}

/// `importedFrom` marker -> note id for the task files already in the workspace, plus the
/// lowercase file stems in use.
fn existing_tasks(root: &Path) -> (HashMap<String, NoteId>, HashSet<String>) {
    let mut imported = HashMap::new();
    let mut stems = HashSet::new();
    let Ok(entries) = fs::read_dir(root.join(TASKS_DIR)) else {
        return (imported, stems);
    };
    for entry in entries.filter_map(std::result::Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(stem) = name.strip_suffix(".md") else {
            continue;
        };
        stems.insert(stem.to_lowercase());
        let Ok(text) = fs::read_to_string(entry.path()) else {
            continue;
        };
        if let Some(from) = taskfile::parse_task(&text, stem).and_then(|t| t.imported_from)
            && let Ok(id) = format!("{TASKS_DIR}/{stem}").parse::<NoteId>()
        {
            imported.insert(from, id);
        }
    }
    (imported, stems)
}

fn unique_stem(title: &str, used: &mut HashSet<String>) -> String {
    let slug = slugify(title, 60, 100);
    let mut name = slug.clone();
    let mut n = 1;
    while used.contains(&name.to_lowercase()) {
        n += 1;
        name = format!("{slug}-{n}");
    }
    used.insert(name.to_lowercase());
    name
}

fn task_file(t: &ImportTask, ids: &HashMap<String, NoteId>) -> String {
    let items: Vec<ChecklistItem> = t
        .checklist
        .iter()
        .map(|c| {
            let link = c
                .linked_source_id
                .as_ref()
                .and_then(|l| ids.get(l))
                .cloned();
            ChecklistItem {
                text: match &link {
                    Some(l) => format!("[[{l}|{}]]", c.title),
                    None => c.title.clone(),
                },
                done: c.done,
                link,
            }
        })
        .collect();
    let up = TaskUpsert {
        title: Some(t.title.clone()),
        status: Some(t.status),
        kind: Some(t.kind),
        priority: Some(t.priority),
        due: Some(t.due.clone()),
        due_time: t.due_time.clone(),
        estimate_min: t.estimate_min,
        subject: Some(t.subject.clone()),
        component: t.component,
        checklist: Some(items),
        body: t.notes.clone(),
        ..TaskUpsert::default()
    };
    new_text(
        &up,
        &t.title,
        vec![("importedFrom", Some(quote(&marker(&t.source_id))))],
    )
}

/// Import a Locked-In backup (`json`) into the workspace at `root`. With `dry_run` nothing is
/// written and the report shows what would be imported. Invalid backups fail with `Invalid`
/// before anything is touched.
pub fn import_lockedin(
    root: &Path,
    workspace: &WorkspaceId,
    json: &str,
    dry_run: bool,
) -> Result<ImportReport> {
    if json.len() > MAX_BACKUP_BYTES {
        return Err(StorageError::Invalid("the backup exceeds 5 MB".into()));
    }
    let plan = backup::parse_backup(json).map_err(|e| StorageError::Invalid(e.to_string()))?;
    let shared = super::subjects_root(root);
    let mut report = ImportReport {
        dry_run,
        ..ImportReport::default()
    };

    // Subjects
    let mut subjects = get_subjects(&shared)?;
    let known: HashSet<String> = subjects.iter().map(|s| s.name.to_lowercase()).collect();
    let before = subjects.len();
    for s in &plan.subjects {
        if known.contains(&s.name.to_lowercase()) {
            report
                .skipped
                .push(format!("subject {}: already exists", s.name));
        } else {
            subjects.push(s.clone());
        }
    }
    report.subjects = u32::try_from(subjects.len() - before).unwrap_or(u32::MAX);
    if !dry_run && subjects.len() > before {
        save_subjects(&shared, subjects)?;
    }

    // Tasks
    let (mut ids, mut stems) = existing_tasks(root);
    let mut fresh: Vec<(&ImportTask, NoteId)> = Vec::new();
    for t in &plan.tasks {
        if ids.contains_key(&marker(&t.source_id)) {
            report
                .skipped
                .push(format!("task {}: already imported", t.title));
            continue;
        }
        let stem = unique_stem(&t.title, &mut stems);
        let id: NoteId = format!("{TASKS_DIR}/{stem}").parse()?;
        ids.insert(marker(&t.source_id), id.clone());
        fresh.push((t, id));
    }
    // Links are keyed by Locked-In id, markers by "lockedin:<id>".
    let by_source: HashMap<String, NoteId> = ids
        .iter()
        .filter_map(|(m, id)| {
            m.strip_prefix("lockedin:")
                .map(|s| (s.to_owned(), id.clone()))
        })
        .collect();
    for (t, id) in &fresh {
        report.tasks += 1;
        report.checklist_items += u32::try_from(t.checklist.len()).unwrap_or(u32::MAX);
        if dry_run {
            continue;
        }
        let abs = root.join(format!("{id}.md"));
        if let Some(dir) = abs.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&abs)?;
        f.write_all(task_file(t, &by_source).as_bytes())?;
        f.sync_all()?;
    }

    // Blocks
    let mut blocks = get_schedule(&shared)?;
    let known: HashSet<String> = blocks.iter().map(|b| b.id.clone()).collect();
    let mut added = 0_u32;
    for b in plan.blocks {
        if known.contains(&b.block.id) {
            report
                .skipped
                .push(format!("block {}: already exists", b.block.id));
            continue;
        }
        if let Err(e) = schedule::validate_block(&b.block) {
            report.skipped.push(format!("block {}: {e}", b.block.id));
            continue;
        }
        let mut block = b.block;
        block.task = b.task_source_id.and_then(|s| by_source.get(&s).cloned());
        blocks.push(block);
        added += 1;
    }
    report.blocks = added;
    if !dry_run && added > 0 {
        save_schedule(&shared, blocks)?;
    }

    // Grades
    let mut grades = get_grades(&shared)?;
    let known: HashSet<String> = grades.iter().map(|g| g.id.clone()).collect();
    let mut added = 0_u32;
    for g in plan.grades {
        if known.contains(&g.id) {
            report
                .skipped
                .push(format!("grade {}: already exists", g.title));
        } else {
            grades.push(g);
            added += 1;
        }
    }
    report.grades = added;
    if !dry_run && added > 0 {
        save_grades(&shared, grades)?;
    }

    // Focus sessions
    let seen: HashSet<(i64, i64)> = read_focus(root, workspace)?
        .iter()
        .map(|s| (s.start, s.end))
        .collect();
    for s in plan.sessions {
        if seen.contains(&(s.start, s.end)) {
            report
                .skipped
                .push("focus session: already imported".into());
            continue;
        }
        report.sessions += 1;
        if !dry_run {
            let task = s
                .task_source_id
                .as_ref()
                .and_then(|t| by_source.get(t))
                .cloned();
            log_focus(root, &s.into_focus(workspace.clone(), task))?;
        }
    }
    Ok(report)
}
