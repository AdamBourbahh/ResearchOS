use core_domain::{IpcErrorCode, Mastery, ReviewRating, ReviewRequest};
use core_learning::Learning;
use core_storage::Index;
use std::fs;
use std::path::Path;
use std::sync::Arc;

const DAY: i64 = 86_400_000;
const NOW: i64 = 1_750_000_000_000;
const NOTE: &str = "# Mechanics\n\n::recall [mass] What is mass?\nInertia.\n:::\n\n#derivation [law] Derive F & a\nUse $F=ma$.\n:::\n";

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().expect("parent")).expect("directory");
    fs::write(path, text).expect("fixture file");
}

fn open(root: &Path) -> (Arc<Index>, Learning) {
    let index = Arc::new(Index::open(root).expect("index"));
    index.full_scan(&mut |_, _| {}).expect("scan");
    let learning = Learning::new(root.to_path_buf(), Arc::clone(&index));
    (index, learning)
}

fn request(learning: &Learning, now: i64, rating: ReviewRating) -> ReviewRequest {
    let due = learning.queue(now).expect("queue").next.expect("due card");
    ReviewRequest {
        id: due.card.id,
        revision: due.revision,
        rating,
        last_review_ms: due.last_review_ms,
    }
}

#[test]
fn history_survives_note_edit_and_cache_rebuild_and_rejects_duplicate_review() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let note = root.join("notes/mechanics.md");
    write(&note, NOTE);
    let (index, learning) = open(root);
    assert_eq!(learning.queue(NOW).expect("initial").due, 2);
    let first = request(&learning, NOW, ReviewRating::Easy);
    learning.review(first.clone(), NOW).expect("first review");
    assert_eq!(
        learning
            .review(first.clone(), NOW)
            .expect_err("duplicate")
            .code,
        IpcErrorCode::Conflict
    );
    let second = request(&learning, NOW, ReviewRating::Again);
    learning.review(second.clone(), NOW).expect("second review");
    let done = learning.queue(NOW).expect("queue after reviews");
    assert_eq!(done.due, 0);
    assert_eq!(done.next_due_ms, Some(NOW + 600_000));
    assert_eq!(
        request(&learning, NOW + 600_000, ReviewRating::Good).id,
        second.id
    );
    let log = root.join(".researchos/srs/reviews.jsonl");
    let original = fs::read_to_string(&log).expect("review log");
    assert_eq!(original.lines().count(), 2);
    drop((index, learning));

    let cache = root.join(".researchos/cache/index.db");
    fs::remove_file(cache).expect("remove test fixture cache");
    write(
        &note,
        &NOTE.replace("What is mass?", "What does mass quantify?"),
    );
    let (_, learning) = open(root);
    let rebuilt = learning.queue(NOW).expect("rebuilt queue");
    assert_eq!(rebuilt.total, 2);
    assert_eq!(rebuilt.due, 0);
    assert_eq!(
        request(&learning, NOW + 600_000, ReviewRating::Good).id,
        second.id
    );
    assert_eq!(fs::read_to_string(&log).expect("unchanged log"), original);
}

#[test]
fn tracks_derivation_and_prerequisite_mastery_and_reports_cycles() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    write(&root.join("notes/mechanics.md"), NOTE);
    write(
        &root.join("courses/mechanics/concepts.yaml"),
        r"
title: Mechanics
concepts:
  - id: motion
    title: Law of motion
    note: notes/mechanics
    cards: [law]
    prerequisites: [mass]
  - id: mass
    title: Mass
    note: notes/mechanics
    cards: [mass]
",
    );
    write(
        &root.join("courses/invalid/concepts.yaml"),
        r"
title: Invalid
concepts:
  - {id: a, title: A, prerequisites: [b]}
  - {id: b, title: B, prerequisites: [a]}
",
    );
    let (_, learning) = open(root);
    let initial = learning.concepts().expect("concept catalog");
    assert_eq!(initial.issues.len(), 1);
    assert!(initial.issues[0].contains("cycle"));
    assert_eq!(initial.courses[0].concepts[0].id, "mass");
    assert_eq!(initial.courses[0].concepts[1].blocked_by, ["mass"]);
    for now in [NOW, NOW + DAY * 365, NOW + DAY * 365 * 2] {
        while let Some(due) = learning.queue(now).expect("due").next {
            let rating = if due.card.anchor == "mass" {
                ReviewRating::Easy
            } else {
                ReviewRating::Good
            };
            learning
                .review(
                    ReviewRequest {
                        id: due.card.id,
                        revision: due.revision,
                        last_review_ms: due.last_review_ms,
                        rating,
                    },
                    now,
                )
                .expect("review");
        }
        if now == NOW {
            let concepts = learning
                .concepts()
                .expect("reviewed")
                .courses
                .remove(0)
                .concepts;
            assert_eq!(concepts[1].mastery, Mastery::Derived);
            assert_eq!(concepts[1].blocked_by, ["mass"]);
        }
    }
    let concepts = learning
        .concepts()
        .expect("mastery")
        .courses
        .remove(0)
        .concepts;
    assert_eq!(concepts[0].mastery, Mastery::Mastered);
    assert_eq!(concepts[1].mastery, Mastery::Mastered);
    assert!(concepts[1].blocked_by.is_empty());
}

#[test]
fn safely_recovers_an_interrupted_final_append() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    write(&root.join("notes/mechanics.md"), NOTE);
    let (_, learning) = open(root);
    learning
        .review(request(&learning, NOW, ReviewRating::Good), NOW)
        .expect("initial review");
    let log = root.join(".researchos/srs/reviews.jsonl");
    let first = fs::read_to_string(&log).expect("initial review log");
    write(&log, &format!("{first}{{\"cardId\":\"part"));
    learning
        .review(request(&learning, NOW, ReviewRating::Good), NOW)
        .expect("recover and append");
    let contents = fs::read_to_string(log).expect("repaired log");
    assert!(contents.starts_with(&first));
    assert_eq!(contents.lines().count(), 2);
    assert!(!contents.contains("part"));
}

#[cfg(feature = "capsule")]
#[test]
fn capsule_records_git_and_source_hashes_without_private_files() {
    use core_domain::StudyExport;
    use std::io::Read;

    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    write(&root.join("notes/mechanics.md"), NOTE);
    write(
        &root.join("experiments/demo/metrics.csv"),
        "step,loss\n1,0.2\n",
    );
    write(
        &root.join("library/refs.bib"),
        "@article{smith2026,title={Example},year={2026}}\n",
    );
    write(&root.join(".researchos/workspace.toml"), "private");
    write(
        &root.join("experiments/demo/metrics.meta.json"),
        r#"{"seed":7}"#,
    );
    write(
        &root.join("experiments/demo/other.pq"),
        "Parquet alias fixture",
    );
    write(&root.join(".researchos/agents/key"), "private");
    write(&root.join("experiments/demo/.env"), "private");
    write(&root.join("library/pdf/example.pdf"), "excluded");
    write(&root.join(".gitignore"), "/.researchos/\n.env\n*.pdf\n");
    let repo = git2::Repository::init(root).expect("repo");
    let mut repo_index = repo.index().expect("Git index");
    repo_index
        .add_all(["*"], git2::IndexAddOption::DEFAULT, None)
        .expect("track all reproducibility sources");
    repo_index
        .add_path(Path::new(".gitignore"))
        .expect("track ignores");
    repo_index.write().expect("Git index contents");
    let tree = repo
        .find_tree(repo_index.write_tree().expect("tree id"))
        .expect("tree");
    let sig = git2::Signature::now("Fixture", "test@example.com").expect("signature");
    let sha = repo
        .commit(Some("HEAD"), &sig, &sig, "Study fixture", &tree, &[])
        .expect("commit");
    let (_, learning) = open(root);
    let mut status_options = git2::StatusOptions::new();
    status_options
        .include_untracked(true)
        .include_ignored(false);
    let status = repo
        .statuses(Some(&mut status_options))
        .expect("clean worktree");
    assert!(
        status.is_empty(),
        "unexpected Git changes: {:?}",
        status
            .iter()
            .map(|entry| (entry.path().map(str::to_owned), entry.status()))
            .collect::<Vec<_>>()
    );
    let output = root.join("bundle.zip");
    let receipt = learning
        .export(StudyExport::Capsule, &output, |_| {})
        .expect("capsule");
    assert_eq!(receipt.git_sha.as_deref(), Some(sha.to_string().as_str()));
    assert_eq!(receipt.files, 8);
    assert_eq!(
        learning
            .export(StudyExport::Capsule, &output, |_| {})
            .expect_err("existing")
            .code,
        IpcErrorCode::Conflict
    );
    let mut zip = zip::ZipArchive::new(fs::File::open(output).expect("archive")).expect("zip");
    let manifest: serde_json::Value =
        serde_json::from_reader(zip.by_name("manifest.json").expect("manifest"))
            .expect("parse manifest");
    assert_eq!(manifest["git"]["sha"], sha.to_string());
    assert_eq!(
        manifest["git"]["dirty"], false,
        "an in-worktree export keeps the pre-export Git status"
    );
    let rows = manifest["sources"].as_array().expect("manifest sources");
    assert!(
        rows.iter()
            .any(|entry| entry["path"] == "workspace/experiments/demo/metrics.meta.json")
    );
    assert!(
        rows.iter()
            .any(|entry| entry["path"] == "workspace/experiments/demo/other.pq")
    );
    let note = rows
        .iter()
        .find(|entry| entry["path"] == "workspace/notes/mechanics.md")
        .expect("note entry");
    assert_eq!(
        note["blake3"],
        blake3::hash(NOTE.as_bytes()).to_hex().as_str()
    );
    let mut latex = String::new();
    zip.by_name("study.tex")
        .expect("LaTeX")
        .read_to_string(&mut latex)
        .expect("read text");
    assert!(latex.contains(r"Derive F \& a"));
    let mut bib = String::new();
    zip.by_name("references.bib")
        .expect("BibTeX")
        .read_to_string(&mut bib)
        .expect("read text");
    assert!(bib.contains("smith2026"));
    assert!(zip.file_names().all(|name| !name.contains(".researchos")
        && !name.contains(".env")
        && !name.ends_with(".pdf")));
    learning.close();
    let cancelled = root.join("cancelled.zip");
    assert_eq!(
        learning
            .export(StudyExport::Capsule, &cancelled, |_| {})
            .expect_err("closed")
            .code,
        IpcErrorCode::Cancelled
    );
    assert!(!cancelled.exists());
}
