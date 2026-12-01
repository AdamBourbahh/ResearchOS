use std::fs;

use core_domain::NoteFileOperation::{Copy, Move, Trash};
use core_storage::Index;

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
    let result = index
        .note_file_operation(Move {
            path: "courses/c1".into(),
            folder: Some("research".into()),
            name: Some("Inglés C1".into()),
        })
        .expect("move");
    assert_eq!(result.destination.as_deref(), Some("research/Inglés-C1"));
    assert_eq!(result.links_updated, 2);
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
