use std::fs;
use std::path::Path;

use core_domain::{FileKind, InboxCapture, InboxSource, WorkspaceKind};
use core_storage::{Inbox, Index, StorageError};

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, bytes).expect("write");
}

fn files(paths: &[&Path]) -> InboxCapture {
    InboxCapture::Files {
        paths: paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
    }
}

/// Remove Inbox originals that `file_to` sent to the OS trash so test runs leave it clean.
fn purge_from_trash(names: &[&str]) {
    #[cfg(any(windows, all(unix, not(target_os = "macos"))))]
    {
        let items: Vec<_> = trash::os_limited::list()
            .expect("list trash")
            .into_iter()
            .filter(|item| names.contains(&item.name.to_string_lossy().as_ref()))
            .collect();
        assert_eq!(items.len(), names.len(), "originals must be in the trash");
        trash::os_limited::purge_all(items).expect("purge");
    }
    #[cfg(not(any(windows, all(unix, not(target_os = "macos")))))]
    let _ = names;
}

fn target_workspace(path: &Path) {
    core_storage::create_workspace(path, "Thesis", WorkspaceKind::Research).expect("workspace");
}

#[test]
fn open_or_create_makes_a_general_workspace_named_inbox_and_reopens_it() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path().join("app-inbox");
    let inbox = Inbox::open_or_create(&root).expect("create");
    assert_eq!(inbox.workspace().config.name, "Inbox");
    assert_eq!(inbox.workspace().config.kind, WorkspaceKind::General);
    assert!(root.join(".researchos/workspace.toml").is_file());
    assert!(inbox.list().expect("empty").is_empty());
    inbox
        .capture(InboxCapture::Text {
            text: "hello".into(),
        })
        .expect("capture");
    let again = Inbox::open_or_create(&root).expect("reopen");
    assert_eq!(again.workspace().id, inbox.workspace().id);
    assert_eq!(again.list().expect("list").len(), 1);
}

#[test]
fn captured_files_are_copied_with_unique_names_and_originals_stay() {
    let temp = tempfile::tempdir().expect("tmp");
    let inbox = Inbox::open_or_create(&temp.path().join("inbox")).expect("inbox");
    let src = temp.path().join("drop");
    write(&src, "paper.pdf", b"%PDF-1.4 one");
    write(&src, "other/paper.pdf", b"%PDF-1.4 two");
    write(&src, "folder/a.txt", b"a");
    write(&src, "folder/sub/b.txt", b"b");
    let first = inbox
        .capture(files(&[&src.join("paper.pdf"), &src.join("folder")]))
        .expect("capture");
    assert_eq!(
        first
            .iter()
            .map(|i| (i.name.as_str(), i.kind, i.source))
            .collect::<Vec<_>>(),
        [
            ("paper.pdf", FileKind::Pdf, InboxSource::File),
            ("folder", FileKind::Folder, InboxSource::File)
        ]
    );
    let second = inbox
        .capture(files(&[&src.join("other/paper.pdf")]))
        .expect("capture");
    assert_eq!(second[0].name, "paper-2.pdf");
    let again = inbox
        .capture(files(&[&src.join("paper.pdf")]))
        .expect("capture");
    assert_eq!(again[0].name, "paper-3.pdf");
    let root = inbox.root();
    assert_eq!(
        fs::read(root.join("paper.pdf")).expect("one"),
        b"%PDF-1.4 one"
    );
    assert_eq!(
        fs::read(root.join("paper-2.pdf")).expect("two"),
        b"%PDF-1.4 two"
    );
    assert_eq!(fs::read(root.join("folder/sub/b.txt")).expect("tree"), b"b");
    assert!(
        src.join("paper.pdf").is_file(),
        "originals are never touched"
    );
    assert!(src.join("folder/sub/b.txt").is_file());
    // No staging leftovers.
    assert!(fs::read_dir(root).expect("ls").all(|e| {
        !e.expect("e")
            .file_name()
            .to_string_lossy()
            .starts_with(".ros-")
    }));
    assert_eq!(inbox.list().expect("list").len(), 4);
}

#[test]
fn invalid_captures_are_rejected_without_copying_anything() {
    let temp = tempfile::tempdir().expect("tmp");
    let inbox = Inbox::open_or_create(&temp.path().join("inbox")).expect("inbox");
    let src = temp.path().join("drop");
    write(&src, "ok.txt", b"ok");
    let missing = src.join("missing.txt");
    assert!(
        inbox
            .capture(files(&[&src.join("ok.txt"), &missing]))
            .is_err()
    );
    assert!(
        inbox
            .capture(InboxCapture::Files {
                paths: vec!["relative/path.txt".into()]
            })
            .is_err()
    );
    assert!(inbox.list().expect("list").is_empty(), "all-or-nothing");
    // Links are refused (also inside dropped folders).
    write(&src, "tree/a.txt", b"a");
    #[cfg(windows)]
    let linked = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(
            src.join("tree")
                .join("link")
                .components()
                .collect::<std::path::PathBuf>(),
        )
        .arg(temp.path())
        .output()
        .is_ok_and(|o| o.status.success());
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(temp.path(), src.join("tree/link")).is_ok();
    if linked {
        assert!(inbox.capture(files(&[&src.join("tree")])).is_err());
        assert!(inbox.capture(files(&[&src.join("tree/link")])).is_err());
        assert!(inbox.list().expect("list").is_empty());
    }
}

#[test]
fn links_become_markdown_notes_with_frontmatter() {
    let temp = tempfile::tempdir().expect("tmp");
    let inbox = Inbox::open_or_create(&temp.path().join("inbox")).expect("inbox");
    let items = inbox
        .capture(InboxCapture::Link {
            url: " https://arxiv.org/abs/1706.03762 ".into(),
            title: Some("Attention: \"Is All\" You Need".into()),
        })
        .expect("link");
    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(item.name, "attention-is-all-you-need.md");
    assert_eq!(item.source, InboxSource::Link);
    assert_eq!(item.kind, FileKind::Note);
    assert_eq!(
        item.summary.as_deref(),
        Some("https://arxiv.org/abs/1706.03762")
    );
    assert!(item.added > 1_577_836_800_000);
    let text = fs::read_to_string(inbox.root().join(&item.name)).expect("note");
    assert!(text.starts_with("---\ntype: link\nurl: \"https://arxiv.org/abs/1706.03762\"\n"));
    assert!(text.contains("title: \"Attention: \\\"Is All\\\" You Need\"\n"));
    assert!(text.contains(&format!("added: {}\n", item.added)));
    assert!(text.contains("# Attention: \"Is All\" You Need"));
    // Same title again gets a free name; no title falls back to the host.
    let second = inbox
        .capture(InboxCapture::Link {
            url: "https://arxiv.org/abs/1706.03762".into(),
            title: Some("Attention: Is All You Need".into()),
        })
        .expect("again");
    assert_eq!(second[0].name, "attention-is-all-you-need-2.md");
    let untitled = inbox
        .capture(InboxCapture::Link {
            url: "https://example.org/some/page".into(),
            title: None,
        })
        .expect("untitled");
    assert_eq!(untitled[0].name, "example-org-some-page.md");
    for bad in [
        "not a url",
        "ftp://example.org/x",
        "javascript:alert(1)",
        "file:///etc/passwd",
        "",
    ] {
        assert!(
            inbox
                .capture(InboxCapture::Link {
                    url: bad.into(),
                    title: None
                })
                .is_err(),
            "{bad:?}"
        );
    }
}

#[test]
fn text_becomes_a_timestamped_note_and_the_list_is_newest_first() {
    let temp = tempfile::tempdir().expect("tmp");
    let inbox = Inbox::open_or_create(&temp.path().join("inbox")).expect("inbox");
    let first = inbox
        .capture(InboxCapture::Text {
            text: "\n  Idea: try warm restarts\nmore detail\n".into(),
        })
        .expect("text");
    let item = &first[0];
    assert_eq!(item.source, InboxSource::Text);
    assert_eq!(item.kind, FileKind::Note);
    assert_eq!(item.summary.as_deref(), Some("Idea: try warm restarts"));
    let digits = item.name.trim_end_matches(".md");
    assert_eq!(digits.len(), "2026-12-01-101530".len(), "{digits}");
    assert!(digits.chars().all(|c| c.is_ascii_digit() || c == '-'));
    let text = fs::read_to_string(inbox.root().join(&item.name)).expect("note");
    assert!(text.starts_with("---\ntype: text\nadded: "));
    assert!(text.ends_with("---\n\nIdea: try warm restarts\nmore detail\n"));
    assert!(
        inbox
            .capture(InboxCapture::Text {
                text: "  \n ".into()
            })
            .is_err()
    );

    // A dropped Markdown file is just a file; ordering follows `added`.
    let src = temp.path().join("drop");
    write(&src, "dropped.md", b"# Dropped\n");
    inbox
        .capture(files(&[&src.join("dropped.md")]))
        .expect("drop");
    // Pin deterministic `added` values through frontmatter edits.
    fs::write(
        inbox.root().join(&item.name),
        "---\ntype: text\nadded: 1000\n---\n\nold\n",
    )
    .expect("edit");
    let list = inbox.list().expect("list");
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].name, "dropped.md");
    assert_eq!(list[0].source, InboxSource::File);
    assert_eq!(list[1].added, 1000);
    assert_eq!(list[1].summary.as_deref(), Some("old"));
}

#[test]
fn file_to_moves_an_item_into_another_workspace_with_tags() {
    let temp = tempfile::tempdir().expect("tmp");
    let inbox = Inbox::open_or_create(&temp.path().join("inbox")).expect("inbox");
    let thesis = temp.path().join("thesis");
    target_workspace(&thesis);
    let unique_pdf = format!("ros-inbox-test-{}.pdf", std::process::id());
    let src = temp.path().join("drop");
    write(&src, &unique_pdf, b"%PDF-1.4 content");
    inbox
        .capture(files(&[&src.join(&unique_pdf)]))
        .expect("capture");

    let entry = inbox
        .file_to(
            &unique_pdf,
            &thesis,
            "papers/2026",
            &["Reading".into(), "ml".into()],
            Some("Vaswani 2017"),
        )
        .expect("file");
    assert_eq!(entry.path, "papers/2026/Vaswani 2017.pdf");
    assert_eq!(entry.name, "Vaswani 2017.pdf");
    assert_eq!(entry.kind, FileKind::Pdf);
    assert_eq!(entry.size, 16);
    assert_eq!(entry.tags, ["ml", "reading"]);
    assert_eq!(
        fs::read(thesis.join("papers/2026/Vaswani 2017.pdf")).expect("filed"),
        b"%PDF-1.4 content"
    );
    assert!(
        !inbox.root().join(&unique_pdf).exists(),
        "moved out of the Inbox"
    );
    assert!(inbox.list().expect("list").is_empty());
    let json = fs::read_to_string(thesis.join(".researchos/file-tags.json")).expect("tags file");
    assert!(json.contains("papers/2026/Vaswani 2017.pdf") && json.contains("reading"));
    // The target workspace sees it like any other file.
    let index = Index::open(&thesis).expect("index");
    index.full_scan(&mut |_, _| {}).expect("scan");
    let listed = index
        .list_files(&core_domain::FileListQuery {
            folder: Some("papers/2026".into()),
            ..core_domain::FileListQuery::default()
        })
        .expect("list");
    assert_eq!(listed[0].tags, ["ml", "reading"]);
    purge_from_trash(&[&unique_pdf]);
}

#[test]
fn file_to_writes_frontmatter_tags_for_notes_and_handles_folders() {
    let temp = tempfile::tempdir().expect("tmp");
    let inbox = Inbox::open_or_create(&temp.path().join("inbox")).expect("inbox");
    let thesis = temp.path().join("thesis");
    target_workspace(&thesis);
    let tag = std::process::id();
    let link = inbox
        .capture(InboxCapture::Link {
            url: "https://example.org/x".into(),
            title: Some(format!("Ros inbox note {tag}")),
        })
        .expect("link");
    let note_name = link[0].name.clone();
    let entry = inbox
        .file_to(&note_name, &thesis, "", &["Web".into()], None)
        .expect("file note");
    assert_eq!(entry.path, note_name);
    assert_eq!(entry.kind, FileKind::Note);
    assert_eq!(
        entry.tags,
        [] as [String; 0],
        "note tags live in frontmatter, not in file-tags.json"
    );
    let text = fs::read_to_string(thesis.join(&note_name)).expect("filed note");
    assert!(
        text.contains("type: link\n") && text.contains("tags: [web]\n"),
        "{text}"
    );
    assert!(!thesis.join(".researchos/file-tags.json").exists());
    let index = Index::open(&thesis).expect("index");
    index.full_scan(&mut |_, _| {}).expect("scan");
    let tags = index.tags().expect("tags");
    assert_eq!((tags[0].tag.as_str(), tags[0].count), ("web", 1));

    // A dropped folder is filed whole, with file-tags.json tags.
    let src = temp.path().join("drop");
    let folder = format!("ros-inbox-dir-{tag}");
    write(&src, &format!("{folder}/a.txt"), b"a");
    write(&src, &format!("{folder}/sub/b.txt"), b"b");
    inbox.capture(files(&[&src.join(&folder)])).expect("folder");
    let filed = inbox
        .file_to(&folder, &thesis, "data", &["raw".into()], None)
        .expect("file folder");
    assert_eq!(filed.kind, FileKind::Folder);
    assert_eq!(filed.children, Some(2));
    assert_eq!(filed.tags, ["raw"]);
    assert_eq!(
        fs::read(thesis.join(format!("data/{folder}/sub/b.txt"))).expect("nested"),
        b"b"
    );
    assert!(!inbox.root().join(&folder).exists());
    purge_from_trash(&[&note_name, &folder]);
}

#[test]
fn file_to_refuses_conflicts_and_bad_targets_and_keeps_the_item() {
    let temp = tempfile::tempdir().expect("tmp");
    let inbox = Inbox::open_or_create(&temp.path().join("inbox")).expect("inbox");
    let thesis = temp.path().join("thesis");
    target_workspace(&thesis);
    write(&thesis, "papers/a.txt", b"existing");
    let src = temp.path().join("drop");
    write(&src, "a.txt", b"incoming");
    inbox
        .capture(files(&[&src.join("a.txt")]))
        .expect("capture");
    assert!(matches!(
        inbox.file_to("a.txt", &thesis, "papers", &[], None),
        Err(StorageError::Conflict(_))
    ));
    assert_eq!(
        fs::read(thesis.join("papers/a.txt")).expect("kept"),
        b"existing"
    );
    assert_eq!(
        fs::read(inbox.root().join("a.txt")).expect("item stays"),
        b"incoming"
    );
    assert!(
        fs::read_dir(thesis.join("papers")).expect("ls").all(|e| !e
            .expect("e")
            .file_name()
            .to_string_lossy()
            .starts_with(".ros-")),
        "no staging leftovers"
    );
    let plain = temp.path().join("plain");
    fs::create_dir(&plain).expect("plain");
    for (item, target, folder, name) in [
        ("a.txt", plain.as_path(), "", None),
        ("a.txt", inbox.root(), "", None),
        ("a.txt", thesis.as_path(), "../escape", None),
        ("a.txt", thesis.as_path(), "a/./b", None),
        ("a.txt", thesis.as_path(), ".researchos", None),
        ("a.txt", thesis.as_path(), "papers", Some("sub/x.txt")),
        ("a.txt", thesis.as_path(), "papers", Some("..")),
        ("../a.txt", thesis.as_path(), "papers", None),
        ("missing.txt", thesis.as_path(), "papers", None),
        (".researchos", thesis.as_path(), "papers", None),
    ] {
        assert!(
            inbox.file_to(item, target, folder, &[], name).is_err(),
            "{item:?} -> {target:?}/{folder:?} {name:?}"
        );
    }
    assert!(!temp.path().join("escape").exists());
    assert!(inbox.root().join("a.txt").is_file());
    assert!(!thesis.join("papers/sub").exists());
}

#[test]
fn file_to_inherits_the_extension_when_the_new_name_has_none() {
    let temp = tempfile::tempdir().expect("tmp");
    let inbox = Inbox::open_or_create(&temp.path().join("inbox")).expect("inbox");
    let thesis = temp.path().join("thesis");
    target_workspace(&thesis);
    let name = format!("ros-ext-test-{}.csv", std::process::id());
    let src = temp.path().join("drop");
    write(&src, &name, b"a,b\n");
    inbox.capture(files(&[&src.join(&name)])).expect("capture");
    let entry = inbox
        .file_to(&name, &thesis, "", &[], Some("results"))
        .expect("file");
    assert_eq!(entry.path, "results.csv");
    assert_eq!(entry.kind, FileKind::Csv);
    purge_from_trash(&[&name]);
}
