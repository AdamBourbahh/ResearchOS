//! Planner data files of one workspace: `planner/{subjects,schedule,grades}.yaml` (atomic,
//! stable order) and the append-only `.researchos/focus.jsonl`.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use core_domain::WorkspaceId;
use core_domain::planner::{
    FocusSession, Grade, GradeSummary, SUBJECT_GROUP_DEPTH, ScheduleBlock, Subject, SubjectCatalog,
    SubjectGroup,
};
use core_planner::schedule::{self, Conflict};
use core_planner::{focus, grades};
use serde::{Deserialize, Serialize};

use crate::knowledge::atomic_write;
use crate::{Result, StorageError};

pub(crate) fn planner_dir(root: &Path) -> PathBuf {
    root.join("planner")
}

fn focus_path(root: &Path) -> PathBuf {
    root.join(".researchos").join("focus.jsonl")
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct SubjectsFile {
    subjects: Vec<Subject>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    groups: Vec<GroupEntry>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct GroupEntry {
    name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    subjects: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct ScheduleFile {
    blocks: Vec<ScheduleBlock>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct GradesFile {
    grades: Vec<Grade>,
}

fn read_yaml<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    match fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(T::default()),
        Ok(text) => serde_yaml_ng::from_str(&text)
            .map_err(|e| StorageError::Invalid(format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.into()),
    }
}

/// Write only when the content changed (keeps mtimes and the watcher quiet).
fn write_yaml<T: Serialize>(path: &Path, header: &str, value: &T) -> Result<()> {
    let body = serde_yaml_ng::to_string(value)
        .map_err(|e| StorageError::Invalid(format!("cannot serialise {}: {e}", path.display())))?;
    let text = format!("# {header}\n{body}");
    if fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    atomic_write(path, text.as_bytes())?;
    Ok(())
}

/// Short random id (8 hex chars) not present in `taken`.
pub(crate) fn new_id(taken: &HashSet<&str>) -> String {
    loop {
        let id = uuid::Uuid::new_v4().simple().to_string()[..8].to_owned();
        if !taken.contains(id.as_str()) {
            return id;
        }
    }
}

fn invalid<T>(msg: impl Into<String>) -> Result<T> {
    Err(StorageError::Invalid(msg.into()))
}

// ---------------------------------------------------------------------------------------
// Subjects
// ---------------------------------------------------------------------------------------

/// Subjects of the workspace (empty when the file does not exist yet), sorted by name.
pub fn get_subjects(root: &Path) -> Result<Vec<Subject>> {
    let mut s = read_yaml::<SubjectsFile>(&planner_dir(root).join("subjects.yaml"))?.subjects;
    sort_subjects(&mut s);
    Ok(s)
}

fn sort_subjects(s: &mut [Subject]) {
    s.sort_by_cached_key(|s| (s.name.to_lowercase(), s.name.clone()));
}

fn valid_color(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// Names are trimmed, non-empty and unique (case-insensitively); colors are `#rrggbb`.
fn clean_subjects(subjects: Vec<Subject>) -> Result<Vec<Subject>> {
    let mut seen = HashSet::new();
    let mut clean = Vec::with_capacity(subjects.len());
    for s in subjects {
        let name = s.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() || name.chars().count() > 120 {
            return invalid("subject name must be 1-120 characters");
        }
        if !valid_color(&s.color) {
            return invalid(format!("subject color must be #rrggbb (got {})", s.color));
        }
        if !seen.insert(name.to_lowercase()) {
            return invalid(format!("duplicate subject {name}"));
        }
        clean.push(Subject {
            name,
            color: s.color.to_lowercase(),
        });
    }
    sort_subjects(&mut clean);
    Ok(clean)
}

/// `University / 2nd  year` -> `University/2nd year`; `None` when a level is empty, longer
/// than 60 characters or the path is deeper than [`SUBJECT_GROUP_DEPTH`].
fn clean_group_path(path: &str) -> Option<String> {
    let levels: Vec<String> = path
        .split('/')
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    let ok = !levels.is_empty()
        && levels.len() <= SUBJECT_GROUP_DEPTH
        && levels
            .iter()
            .all(|l| !l.is_empty() && l.chars().count() <= 60 && !l.chars().any(char::is_control));
    ok.then(|| levels.join("/"))
}

/// Groups with every parent listed, member names matched to existing subjects (each subject
/// in its first group only), sorted by path. Invalid paths fail when `strict`, else are
/// dropped (a hand-edited file never makes the subjects unreadable).
fn normalize_groups(
    entries: Vec<(String, Vec<String>)>,
    subjects: &[Subject],
    strict: bool,
) -> Result<Vec<SubjectGroup>> {
    let mut groups: BTreeMap<String, SubjectGroup> = BTreeMap::new();
    let mut placed = HashSet::new();
    for (raw, members) in entries {
        let Some(path) = clean_group_path(&raw) else {
            if strict {
                return invalid(format!(
                    "group {raw:?}: levels must be 1-60 characters, at most {SUBJECT_GROUP_DEPTH} deep"
                ));
            }
            continue;
        };
        let mut prefix = String::new();
        for level in path.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(level);
            groups
                .entry(prefix.to_lowercase())
                .or_insert_with(|| SubjectGroup {
                    path: prefix.clone(),
                    subjects: Vec::new(),
                });
        }
        let group = groups
            .get_mut(&path.to_lowercase())
            .expect("inserted above");
        for name in members {
            let Some(subject) = subjects
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(name.trim()))
            else {
                continue;
            };
            if placed.insert(subject.name.to_lowercase()) {
                group.subjects.push(subject.name.clone());
            }
        }
    }
    let mut out: Vec<SubjectGroup> = groups.into_values().collect();
    for g in &mut out {
        g.subjects.sort_by_cached_key(|n| n.to_lowercase());
    }
    out.sort_by(|a, b| {
        crate::files::natural_cmp(&a.path, &b.path).then_with(|| a.path.cmp(&b.path))
    });
    Ok(out)
}

fn write_catalog(root: &Path, subjects: &[Subject], groups: &[SubjectGroup]) -> Result<()> {
    write_yaml(
        &planner_dir(root).join("subjects.yaml"),
        "ALL-IN-ONE planner subjects",
        &SubjectsFile {
            subjects: subjects.to_vec(),
            groups: groups
                .iter()
                .map(|g| GroupEntry {
                    name: g.path.clone(),
                    subjects: g.subjects.clone(),
                })
                .collect(),
        },
    )
}

/// Subjects and their groups (empty when the file does not exist yet).
pub fn get_catalog(root: &Path) -> Result<SubjectCatalog> {
    let file = read_yaml::<SubjectsFile>(&planner_dir(root).join("subjects.yaml"))?;
    let mut subjects = file.subjects;
    sort_subjects(&mut subjects);
    let entries = file
        .groups
        .into_iter()
        .map(|g| (g.name, g.subjects))
        .collect();
    let groups = normalize_groups(entries, &subjects, false)?;
    Ok(SubjectCatalog { groups, subjects })
}

/// Replace subjects and groups together (see [`clean_subjects`]; group paths are validated,
/// parents added, unknown member names dropped).
pub fn save_catalog(root: &Path, catalog: SubjectCatalog) -> Result<SubjectCatalog> {
    let subjects = clean_subjects(catalog.subjects)?;
    let entries = catalog
        .groups
        .into_iter()
        .map(|g| (g.path, g.subjects))
        .collect();
    let groups = normalize_groups(entries, &subjects, true)?;
    write_catalog(root, &subjects, &groups)?;
    Ok(SubjectCatalog { groups, subjects })
}

/// Replace the subject list, keeping the groups (members that no longer exist are dropped).
/// Renaming does not rewrite tasks that reference the old name.
pub fn save_subjects(root: &Path, subjects: Vec<Subject>) -> Result<Vec<Subject>> {
    let clean = clean_subjects(subjects)?;
    let groups = get_catalog(root)?.groups;
    let entries = groups.into_iter().map(|g| (g.path, g.subjects)).collect();
    let groups = normalize_groups(entries, &clean, false)?;
    write_catalog(root, &clean, &groups)?;
    Ok(clean)
}

const PLANNER_FILES: [&str; 3] = ["subjects.yaml", "schedule.yaml", "grades.yaml"];

/// One-time move of per-workspace subjects, schedule and grades into the shared planner at
/// `shared` (library-wide, so every workspace sees the same subjects). Does nothing and
/// returns `false` once the shared planner has any data file. Subjects merge by name (first
/// colour wins), groups by path; blocks and grades are all kept (clashing ids renewed). The
/// workspace files are renamed `*.migrated.yaml`, never deleted.
pub fn migrate_to_shared(shared: &Path, roots: &[PathBuf]) -> Result<bool> {
    let dir = planner_dir(shared);
    if PLANNER_FILES.iter().any(|f| dir.join(f).exists()) {
        return Ok(false);
    }
    let mut subjects: Vec<Subject> = Vec::new();
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    let mut blocks: Vec<ScheduleBlock> = Vec::new();
    let mut grades: Vec<Grade> = Vec::new();
    let mut sources = Vec::new();
    for root in roots {
        let catalog = get_catalog(root)?;
        for s in catalog.subjects {
            if !subjects
                .iter()
                .any(|k| k.name.eq_ignore_ascii_case(&s.name))
            {
                subjects.push(s);
            }
        }
        groups.extend(catalog.groups.into_iter().map(|g| (g.path, g.subjects)));
        for mut b in get_schedule(root)? {
            if blocks.iter().any(|k| k.id == b.id) {
                let taken: HashSet<&str> = blocks.iter().map(|k| k.id.as_str()).collect();
                b.id = new_id(&taken);
            }
            blocks.push(b);
        }
        for mut g in get_grades(root)? {
            if grades.iter().any(|k| k.id == g.id) {
                let taken: HashSet<&str> = grades.iter().map(|k| k.id.as_str()).collect();
                g.id = new_id(&taken);
            }
            grades.push(g);
        }
        sources.extend(
            PLANNER_FILES
                .iter()
                .map(|f| planner_dir(root).join(f))
                .filter(|p| p.is_file()),
        );
    }
    sort_subjects(&mut subjects);
    let groups = normalize_groups(groups, &subjects, false)?;
    fs::create_dir_all(&dir)?;
    write_catalog(shared, &subjects, &groups)?;
    save_schedule(shared, blocks)?;
    save_grades(shared, grades)?;
    for source in sources {
        let target = source.with_extension("migrated.yaml");
        if !target.exists() {
            fs::rename(&source, &target)?;
        }
    }
    Ok(true)
}

// ---------------------------------------------------------------------------------------
// Schedule
// ---------------------------------------------------------------------------------------

fn sort_blocks(b: &mut [ScheduleBlock]) {
    b.sort_by(|a, b| (a.day, &a.start, &a.id).cmp(&(b.day, &b.start, &b.id)));
}

/// Weekly blocks, ordered by day, start and id.
pub fn get_schedule(root: &Path) -> Result<Vec<ScheduleBlock>> {
    let mut b = read_yaml::<ScheduleFile>(&planner_dir(root).join("schedule.yaml"))?.blocks;
    sort_blocks(&mut b);
    Ok(b)
}

pub(crate) fn save_schedule(root: &Path, mut blocks: Vec<ScheduleBlock>) -> Result<()> {
    sort_blocks(&mut blocks);
    write_yaml(
        &planner_dir(root).join("schedule.yaml"),
        "ALL-IN-ONE weekly schedule",
        &ScheduleFile { blocks },
    )
}

/// Blocks that would overlap `block` (same weekday, times and term), for a UI warning.
pub fn block_conflicts(root: &Path, block: &ScheduleBlock) -> Result<Vec<Conflict>> {
    Ok(schedule::find_conflicts(&get_schedule(root)?, block))
}

/// Create (empty `id`) or replace a block. Fails with `Conflict` when it overlaps another
/// block of the workspace on the same day, unless `force` is set; `Invalid` for bad data.
pub fn upsert_block(root: &Path, mut block: ScheduleBlock, force: bool) -> Result<ScheduleBlock> {
    schedule::validate_block(&block).map_err(|e| StorageError::Invalid(e.to_string()))?;
    block.subject = block.subject.filter(|s| !s.trim().is_empty());
    block.title = block.title.filter(|s| !s.trim().is_empty());
    block.room = block.room.filter(|s| !s.trim().is_empty());
    let mut blocks = get_schedule(root)?;
    if !force && let Some(c) = schedule::find_conflicts(&blocks, &block).first() {
        return Err(StorageError::Conflict(format!("block {}", c.describe())));
    }
    if block.id.trim().is_empty() {
        let taken: HashSet<&str> = blocks.iter().map(|b| b.id.as_str()).collect();
        block.id = new_id(&taken);
        blocks.push(block.clone());
    } else if let Some(slot) = blocks.iter_mut().find(|b| b.id == block.id) {
        *slot = block.clone();
    } else {
        return Err(StorageError::NotFound(format!("block {}", block.id)));
    }
    save_schedule(root, blocks)?;
    Ok(block)
}

/// Remove a block by id (`NotFound` when absent).
pub fn delete_block(root: &Path, id: &str) -> Result<()> {
    let mut blocks = get_schedule(root)?;
    let before = blocks.len();
    blocks.retain(|b| b.id != id);
    if blocks.len() == before {
        return Err(StorageError::NotFound(format!("block {id}")));
    }
    save_schedule(root, blocks)
}

// ---------------------------------------------------------------------------------------
// Grades
// ---------------------------------------------------------------------------------------

fn sort_grades(g: &mut [Grade]) {
    g.sort_by(|a, b| {
        (a.subject.to_lowercase(), &a.date, &a.id).cmp(&(b.subject.to_lowercase(), &b.date, &b.id))
    });
}

/// Grades ordered by subject, date and id.
pub fn get_grades(root: &Path) -> Result<Vec<Grade>> {
    let mut g = read_yaml::<GradesFile>(&planner_dir(root).join("grades.yaml"))?.grades;
    sort_grades(&mut g);
    Ok(g)
}

pub(crate) fn save_grades(root: &Path, mut grades: Vec<Grade>) -> Result<()> {
    sort_grades(&mut grades);
    write_yaml(
        &planner_dir(root).join("grades.yaml"),
        "ALL-IN-ONE grades",
        &GradesFile { grades },
    )
}

/// Create (empty `id`) or replace a grade.
pub fn upsert_grade(root: &Path, mut grade: Grade) -> Result<Grade> {
    grade.subject = grade.subject.trim().to_owned();
    grade.title = grade.title.trim().to_owned();
    if grade.subject.is_empty() || grade.title.is_empty() {
        return invalid("a grade needs a subject and a title");
    }
    if !(grade.score.is_finite() && grade.score >= 0.0)
        || !(grade.max.is_finite() && grade.max > 0.0)
        || !(grade.weight.is_finite() && (0.0..=100.0).contains(&grade.weight))
    {
        return invalid("score >= 0, max > 0 and weight 0-100 are required");
    }
    if grade
        .date
        .as_deref()
        .is_some_and(|d| !core_planner::date::is_valid_date(d))
    {
        return invalid("grade date must be YYYY-MM-DD");
    }
    grade.notes = grade.notes.filter(|n| !n.trim().is_empty());
    let mut all = get_grades(root)?;
    if grade.id.trim().is_empty() {
        let taken: HashSet<&str> = all.iter().map(|g| g.id.as_str()).collect();
        grade.id = new_id(&taken);
        all.push(grade.clone());
    } else if let Some(slot) = all.iter_mut().find(|g| g.id == grade.id) {
        *slot = grade.clone();
    } else {
        return Err(StorageError::NotFound(format!("grade {}", grade.id)));
    }
    save_grades(root, all)?;
    Ok(grade)
}

/// Remove a grade by id (`NotFound` when absent).
pub fn delete_grade(root: &Path, id: &str) -> Result<()> {
    let mut all = get_grades(root)?;
    let before = all.len();
    all.retain(|g| g.id != id);
    if all.len() == before {
        return Err(StorageError::NotFound(format!("grade {id}")));
    }
    save_grades(root, all)
}

/// Per-subject summaries (subjects first, then orphans) with needed grades for 5/7/9 and
/// `extra_targets`.
pub fn grade_summaries(root: &Path, extra_targets: &[f64]) -> Result<Vec<GradeSummary>> {
    Ok(grades::summarize_all(
        &get_subjects(root)?,
        &get_grades(root)?,
        extra_targets,
    ))
}

// ---------------------------------------------------------------------------------------
// Focus log
// ---------------------------------------------------------------------------------------

/// Append one session to `.researchos/focus.jsonl`. A previous crash may have left a partial
/// last line; a newline is inserted first so the new record starts on its own line.
pub fn log_focus(root: &Path, session: &FocusSession) -> Result<()> {
    let path = focus_path(root);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let line = focus::log_line(session)?;
    let needs_break = fs::read(&path)
        .map(|b| b.last().is_some_and(|c| *c != b'\n'))
        .unwrap_or(false);
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    let mut record = String::with_capacity(line.len() + 1);
    if needs_break {
        record.push('\n');
    }
    record.push_str(&line);
    f.write_all(record.as_bytes())?;
    f.sync_data()?;
    Ok(())
}

/// All sessions of the workspace (partial or malformed lines are skipped).
pub fn read_focus(root: &Path, workspace: &WorkspaceId) -> Result<Vec<FocusSession>> {
    match fs::read(focus_path(root)) {
        Ok(bytes) => Ok(focus::parse_log(
            &String::from_utf8_lossy(&bytes),
            workspace,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use core_domain::planner::{BlockKind, Component};

    fn ws() -> WorkspaceId {
        "ws".parse().unwrap()
    }

    fn blk(id: &str, day: u8, start: &str, end: &str) -> ScheduleBlock {
        ScheduleBlock {
            id: id.into(),
            subject: Some("Algebra".into()),
            kind: BlockKind::Class,
            title: None,
            room: None,
            day,
            start: start.into(),
            end: end.into(),
            from: None,
            until: None,
            component: Some(Component::Theory),
            task: None,
        }
    }

    fn grade(subject: &str, score: f64, weight: f64) -> Grade {
        Grade {
            id: String::new(),
            subject: subject.into(),
            title: "Exam".into(),
            component: Some(Component::Theory),
            score,
            max: 10.0,
            weight,
            date: Some("2026-11-01".into()),
            notes: None,
        }
    }

    #[test]
    fn subjects_round_trip_sorted_and_validated() {
        let dir = tempfile::tempdir().unwrap();
        assert!(get_subjects(dir.path()).unwrap().is_empty());
        let saved = save_subjects(
            dir.path(),
            vec![
                Subject {
                    name: " Zoology ".into(),
                    color: "#AABBCC".into(),
                },
                Subject {
                    name: "Algebra".into(),
                    color: "#112233".into(),
                },
            ],
        )
        .unwrap();
        assert_eq!(saved[0].name, "Algebra");
        assert_eq!(
            saved[1],
            Subject {
                name: "Zoology".into(),
                color: "#aabbcc".into()
            }
        );
        assert_eq!(get_subjects(dir.path()).unwrap(), saved);
        let text = fs::read_to_string(dir.path().join("planner/subjects.yaml")).unwrap();
        assert!(text.starts_with("# ALL-IN-ONE planner subjects\nsubjects:\n"));
        let mtime = fs::metadata(dir.path().join("planner/subjects.yaml"))
            .unwrap()
            .modified()
            .unwrap();
        save_subjects(dir.path(), saved.clone()).unwrap();
        assert_eq!(
            fs::metadata(dir.path().join("planner/subjects.yaml"))
                .unwrap()
                .modified()
                .unwrap(),
            mtime
        );

        let dup = vec![
            Subject {
                name: "A".into(),
                color: "#000000".into(),
            },
            Subject {
                name: "a".into(),
                color: "#000000".into(),
            },
        ];
        assert!(matches!(
            save_subjects(dir.path(), dup),
            Err(StorageError::Invalid(_))
        ));
        let bad = vec![Subject {
            name: "A".into(),
            color: "red".into(),
        }];
        assert!(save_subjects(dir.path(), bad).is_err());
        assert!(
            save_subjects(
                dir.path(),
                vec![Subject {
                    name: " ".into(),
                    color: "#000000".into()
                }]
            )
            .is_err()
        );
    }

    #[test]
    fn blocks_get_ids_conflicts_and_stable_order() {
        let dir = tempfile::tempdir().unwrap();
        let a = upsert_block(dir.path(), blk("", 2, "10:00", "11:00"), false).unwrap();
        assert_eq!(a.id.len(), 8);
        let b = upsert_block(dir.path(), blk("", 1, "09:00", "10:00"), false).unwrap();
        let ids: Vec<_> = get_schedule(dir.path())
            .unwrap()
            .into_iter()
            .map(|b| b.id)
            .collect();
        assert_eq!(ids, [b.id.clone(), a.id.clone()]);

        // Overlap on the same day is a Conflict, force overrides, touching is fine.
        let clash = blk("", 2, "10:30", "11:30");
        let err = upsert_block(dir.path(), clash.clone(), false).unwrap_err();
        assert!(
            matches!(&err, StorageError::Conflict(m) if m.contains("overlaps with Algebra (10:00-11:00)"))
        );
        assert_eq!(block_conflicts(dir.path(), &clash).unwrap().len(), 1);
        assert!(upsert_block(dir.path(), blk("", 2, "11:00", "12:00"), false).is_ok());
        assert!(upsert_block(dir.path(), clash, true).is_ok());

        // Editing keeps the id and does not clash with itself.
        let mut edited = a.clone();
        edited.room = Some("B2".into());
        edited.end = "10:15".into();
        let saved = upsert_block(dir.path(), edited, false).unwrap();
        assert_eq!(saved.id, a.id);
        assert!(upsert_block(dir.path(), blk("zzz", 3, "10:00", "11:00"), false).is_err());
        assert!(upsert_block(dir.path(), blk("", 9, "10:00", "11:00"), false).is_err());

        delete_block(dir.path(), &a.id).unwrap();
        assert!(matches!(
            delete_block(dir.path(), &a.id),
            Err(StorageError::NotFound(_))
        ));
        assert!(
            !get_schedule(dir.path())
                .unwrap()
                .iter()
                .any(|b| b.id == a.id)
        );
    }

    #[test]
    fn grades_crud_validation_and_summaries() {
        let dir = tempfile::tempdir().unwrap();
        save_subjects(
            dir.path(),
            vec![Subject {
                name: "Algebra".into(),
                color: "#112233".into(),
            }],
        )
        .unwrap();
        let g1 = upsert_grade(dir.path(), grade("Algebra", 6.0, 40.0)).unwrap();
        assert_eq!(g1.id.len(), 8);
        let mut g2 = upsert_grade(dir.path(), grade("Algebra", 8.0, 20.0)).unwrap();
        g2.score = 9.0;
        upsert_grade(dir.path(), g2.clone()).unwrap();
        assert_eq!(get_grades(dir.path()).unwrap().len(), 2);

        let s = &grade_summaries(dir.path(), &[6.0]).unwrap()[0];
        assert_eq!(s.subject, "Algebra");
        assert!((s.graded_weight - 60.0).abs() < 1e-9);
        assert_eq!(s.needed.len(), 4);

        assert!(upsert_grade(dir.path(), grade("", 1.0, 1.0)).is_err());
        assert!(upsert_grade(dir.path(), grade("A", -1.0, 1.0)).is_err());
        assert!(upsert_grade(dir.path(), grade("A", 1.0, 101.0)).is_err());
        let mut bad = grade("A", 1.0, 1.0);
        bad.max = 0.0;
        assert!(upsert_grade(dir.path(), bad).is_err());
        let mut ghost = grade("A", 1.0, 1.0);
        ghost.id = "nope".into();
        assert!(matches!(
            upsert_grade(dir.path(), ghost),
            Err(StorageError::NotFound(_))
        ));

        delete_grade(dir.path(), &g1.id).unwrap();
        assert!(matches!(
            delete_grade(dir.path(), &g1.id),
            Err(StorageError::NotFound(_))
        ));
        assert_eq!(get_grades(dir.path()).unwrap().len(), 1);
    }

    #[test]
    fn malformed_yaml_is_an_invalid_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("planner")).unwrap();
        fs::write(dir.path().join("planner/schedule.yaml"), "blocks: [oops").unwrap();
        assert!(matches!(
            get_schedule(dir.path()),
            Err(StorageError::Invalid(_))
        ));
        fs::write(dir.path().join("planner/schedule.yaml"), "  \n").unwrap();
        assert!(get_schedule(dir.path()).unwrap().is_empty());
    }

    fn session(start: i64, completed: bool) -> FocusSession {
        FocusSession {
            workspace: ws(),
            start,
            end: start + 1_500_000,
            minutes: 25,
            completed,
            task: None,
        }
    }

    #[test]
    fn focus_log_appends_and_recovers_from_a_partial_line() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_focus(dir.path(), &ws()).unwrap().is_empty());
        log_focus(dir.path(), &session(1_000, true)).unwrap();
        let path = dir.path().join(".researchos/focus.jsonl");
        let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"{\"start\":5,\"en").unwrap();
        drop(f);
        assert_eq!(read_focus(dir.path(), &ws()).unwrap().len(), 1);
        log_focus(dir.path(), &session(2_000, false)).unwrap();
        let all = read_focus(dir.path(), &ws()).unwrap();
        assert_eq!(
            all.iter().map(|s| s.start).collect::<Vec<_>>(),
            [1_000, 2_000]
        );
    }
}
