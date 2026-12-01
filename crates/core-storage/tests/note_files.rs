use std::fs;

use core_domain::FileOp;
use core_domain::NoteFileOperation::{Copy, Move, Trash};
use core_storage::Index;

#[test]
fn note_tree_refuses_structural_folders_and_folders_with_non_note_data() {
    let temp = tempfile::tempdir().expect("workspace");
    let root = temp.path();
    for folder in [
        "library",
        "experiments",
        "sota",
        "hypotheses",
        "courses",
        "planner",
    ] {
        fs::create_dir_all(root.join(folder)).expect("structural folder");
        fs::write(root.join(folder).join("n.md"), "# N\n").expect("note inside");
    }
    fs::create_dir_all(root.join("research/mixed")).expect("mixed");
    fs::write(root.join("research/mixed/a.md"), "# A\n").expect("note");
    fs::write(root.join("research/mixed/data.bin"), [1, 2, 3]).expect("data");
    fs::create_dir_all(root.join("research/pure")).expect("pure");
    fs::write(root.join("research/pure/b.md"), "# B\n").expect("note");
    let index = Index::open(root).expect("index");
    index.full_scan(&mut |_, _| {}).expect("scan");
    for folder in [
        "library",
        "experiments",
        "sota",
        "hypotheses",
        "courses",
        "planner",
    ] {
        let moved = index.note_file_operation(Move {
            path: folder.into(),
            folder: Some("research".into()),
            name: None,
        });
        assert!(moved.is_err(), "{folder} must not move");
        assert!(
            index
                .note_file_operation(Trash {
                    path: folder.into()
                })
                .is_err(),
            "{folder} must not be trashed"
        );
        assert!(root.join(folder).join("n.md").is_file());
        // The file manager refuses them as well (they are structural, not merely mixed).
        for op in [
            FileOp::Move {
                paths: vec![folder.into()],
                target: "research".into(),
            },
            FileOp::Trash {
                paths: vec![folder.into()],
            },
            FileOp::Rename {
                path: folder.into(),
                name: "renamed".into(),
            },
        ] {
            assert!(index.file_operation(op).is_err(), "{folder}");
        }
    }
    for op in [
        Move {
            path: "research/mixed".into(),
            folder: Some("research/pure".into()),
            name: None,
        },
        Trash {
            path: "research/mixed".into(),
        },
    ] {
        assert!(index.note_file_operation(op).is_err());
    }
    assert!(root.join("research/mixed/data.bin").is_file());
    // A folder holding only notes still moves.
    index
        .note_file_operation(Move {
            path: "research/pure".into(),
            folder: Some("research/mixed".into()),
            name: None,
        })
        .expect("notes-only folder moves");
    assert!(root.join("research/mixed/pure/b.md").is_file());
}

#[test]
fn moves_folder_and_rewrites_wiki_references_without_changing_labels_or_anchors() {
    let temp = tempfile::tempdir().expect("workspace");
    let root = temp.path();
    fs::create_dir_all(root.join("courses/c1")).expect("course");
    fs::create_dir(root.join("research")).expect("research");
    fs::write(
        root.join("courses/c1/viagens.md"),
        "# Viagens\n\nExemplo. ^voo\n\n[[#^voo|mesma nota]]",
    )
    .expect("note");
    fs::write(root.join("courses/c1/material.csv"), "a,b\n1,2").expect("attachment");
    let start = "\u{feff}# Nota\r\n\r\ná [[courses/c1/viagens.md#^voo|vuelos]]\r\n![[Viagens#Exemplo]]\r\n`[[Viagens]]`\r\n";
    fs::write(root.join("notes.md"), start).expect("references");
    let index = Index::open(root).expect("index");
    index.full_scan(&mut |_, _| {}).expect("scan");
    // The note explorer refuses folders that carry non-note data (the CSV attachment) ...
    assert!(
        index
            .note_file_operation(Move {
                path: "courses/c1".into(),
                folder: Some("research".into()),
                name: None,
            })
            .is_err()
    );
    assert!(root.join("courses/c1/material.csv").is_file());
    // ... the file manager moves them whole, rewriting links.
    let moved = index
        .file_operation(FileOp::Move {
            paths: vec!["courses/c1".into()],
            target: "research".into(),
        })
        .expect("move");
    assert_eq!(moved.paths, ["research/c1"]);
    assert_eq!(moved.relinked, ["notes.md"]);
    let renamed = index
        .file_operation(FileOp::Rename {
            path: "research/c1".into(),
            name: "Inglés C1".into(),
        })
        .expect("rename");
    assert_eq!(renamed.paths, ["research/Inglés-C1"]);
    assert!(!root.join("courses/c1").exists());
    assert!(root.join("research/Inglés-C1/material.csv").is_file());
    assert_eq!(
        fs::read_to_string(root.join("notes.md")).expect("text"),
        start
            .replace("courses/c1/viagens.md", "research/Inglés-C1/viagens.md")
            .replace("![[Viagens#", "![[research/Inglés-C1/viagens#")
    );
    assert!(index.resolve("courses/c1/viagens").expect("old").is_none());
    assert!(
        index
            .resolve("research/Inglés-C1/viagens")
            .expect("new")
            .is_some()
    );
}

#[test]
fn copies_without_overwriting_and_rejects_moving_into_a_descendant_or_outside_root() {
    let temp = tempfile::tempdir().expect("workspace");
    let root = temp.path();
    fs::create_dir_all(root.join("courses/c1")).expect("course");
    fs::write(root.join("courses/a.md"), "# Note\n").expect("note");
    let index = Index::open(root).expect("index");
    index.full_scan(&mut |_, _| {}).expect("scan");
    let copied = index
        .note_file_operation(Copy {
            path: "courses/a.md".into(),
            folder: Some("courses".into()),
        })
        .expect("copy");
    let dest = copied.destination.expect("destination");
    assert_ne!(dest, "courses/a.md");
    assert_eq!(
        fs::read(root.join(dest)).expect("copy contents"),
        b"# Note\n"
    );
    for folder in ["courses/c1", "../escape", ".researchos"] {
        assert!(
            index
                .note_file_operation(Move {
                    path: "courses".into(),
                    folder: Some(folder.into()),
                    name: None
                })
                .is_err()
        );
    }
    assert!(
        index
            .note_file_operation(Trash {
                path: ".researchos".into()
            })
            .is_err()
    );
    assert!(root.join("courses/a.md").exists());
}

#[test]
fn move_collision_keeps_both_files_and_case_only_rename_keeps_one_index_entry() {
    let temp = tempfile::tempdir().expect("workspace");
    let root = temp.path();
    fs::create_dir(root.join("notes")).expect("notes");
    fs::write(root.join("notes/flight.md"), "# Flight\n").expect("note");
    fs::write(root.join("notes/taken.md"), "# Other\n").expect("other note");
    let index = Index::open(root).expect("index");
    index.full_scan(&mut |_, _| {}).expect("scan");
    let rename = |name| {
        index.note_file_operation(Move {
            path: "notes/flight.md".into(),
            folder: Some("notes".into()),
            name: Some(name),
        })
    };
    assert!(rename("taken".into()).is_err());
    assert_eq!(
        fs::read(root.join("notes/flight.md")).expect("original"),
        b"# Flight\n"
    );
    assert_eq!(
        fs::read(root.join("notes/taken.md")).expect("collision preserved"),
        b"# Other\n"
    );
    let dest = rename("Flight".into())
        .expect("case-only rename")
        .destination;
    assert_eq!(dest.as_deref(), Some("notes/Flight.md"));
    index
        .apply_changes(&[root.join("notes/flight.md"), root.join("notes/Flight.md")])
        .expect("watcher echo");
    let paths = index
        .list_notes()
        .expect("notes")
        .into_iter()
        .map(|note| note.path)
        .collect::<Vec<_>>();
    assert_eq!(paths, ["notes/Flight.md", "notes/taken.md"]);
}
