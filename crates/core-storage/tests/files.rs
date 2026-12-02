use std::fs;
use std::io::Write;
use std::path::Path;

use core_domain::{
    ArchiveEntry, FileKind, FileListQuery, FileOp, FilePreview, SearchKind, SearchQuery,
};
use core_storage::{Index, StorageError};

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, bytes).expect("write");
}

fn open(root: &Path) -> Index {
    let index = Index::open(root).expect("index");
    index.full_scan(&mut |_, _| {}).expect("scan");
    index
}

fn list(index: &Index, folder: Option<&str>) -> Vec<(String, FileKind)> {
    index
        .list_files(&FileListQuery {
            folder: folder.map(str::to_owned),
            ..FileListQuery::default()
        })
        .expect("list")
        .into_iter()
        .map(|e| (e.name, e.kind))
        .collect()
}

fn zip(path: &Path, parts: &[(&str, &str)]) {
    let mut writer = zip::ZipWriter::new(fs::File::create(path).expect("create"));
    for (name, xml) in parts {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .expect("start");
        writer.write_all(xml.as_bytes()).expect("write");
    }
    writer.finish().expect("finish");
}

/// A directory link (junction on Windows, symlink elsewhere); `false` when not supported here.
fn make_dir_link(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    {
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link.components().collect::<std::path::PathBuf>())
            .arg(target)
            .output()
            .is_ok_and(|out| out.status.success())
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
}

fn op_move(paths: &[&str], target: &str) -> FileOp {
    FileOp::Move {
        paths: paths.iter().map(|p| (*p).to_owned()).collect(),
        target: target.to_owned(),
    }
}

#[test]
fn lists_folders_first_in_natural_order_with_kinds_children_and_tag_filter() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    for name in ["file10.txt", "file2.txt", "File1.txt"] {
        write(root, name, b"x");
    }
    write(root, "Zeta/inner.md", b"# Inner\n");
    write(root, "alpha/a.pdf", b"%PDF-1.4");
    write(root, "paper.pdf", b"%PDF-1.4");
    write(root, "code.rs", b"fn main() {}");
    write(root, "pic.PNG", b"x");
    write(root, "sheet.csv", b"a,b\n");
    write(root, "refs.bib", b"");
    write(root, "bundle.zip", b"PK");
    write(root, "memo.docx", b"PK");
    write(root, "song.mp3", b"x");
    write(root, "clip.mp4", b"x");
    write(root, "mystery.xyz", b"x");
    write(root, "n.md", b"# n\n");
    let index = open(root);
    let top = list(&index, None);
    assert_eq!(
        top.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        [
            "alpha",
            "Zeta",
            "bundle.zip",
            "clip.mp4",
            "code.rs",
            "File1.txt",
            "file2.txt",
            "file10.txt",
            "memo.docx",
            "mystery.xyz",
            "n.md",
            "paper.pdf",
            "pic.PNG",
            "refs.bib",
            "sheet.csv",
            "song.mp3"
        ]
    );
    let kinds: Vec<FileKind> = top.iter().map(|(_, k)| *k).collect();
    assert_eq!(&kinds[..2], [FileKind::Folder, FileKind::Folder]);
    let kind_of = |name: &str| top.iter().find(|(n, _)| n == name).expect("entry").1;
    assert_eq!(kind_of("bundle.zip"), FileKind::Archive);
    assert_eq!(kind_of("clip.mp4"), FileKind::Video);
    assert_eq!(kind_of("code.rs"), FileKind::Code);
    assert_eq!(kind_of("memo.docx"), FileKind::Office);
    assert_eq!(kind_of("mystery.xyz"), FileKind::Other);
    assert_eq!(kind_of("n.md"), FileKind::Note);
    assert_eq!(kind_of("pic.PNG"), FileKind::Image);
    assert_eq!(kind_of("refs.bib"), FileKind::Bib);
    assert_eq!(kind_of("sheet.csv"), FileKind::Csv);
    assert_eq!(kind_of("song.mp3"), FileKind::Audio);

    let entries = index.list_files(&FileListQuery::default()).expect("list");
    let zeta = entries.iter().find(|e| e.name == "Zeta").expect("Zeta");
    assert_eq!((zeta.children, zeta.size), (Some(1), 0));
    let paper = entries.iter().find(|e| e.name == "paper.pdf").expect("pdf");
    assert_eq!((paper.size, paper.children), (8, None));
    assert!(paper.modified > 1_577_836_800_000);
    assert_eq!(
        list(&index, Some("alpha")),
        [("a.pdf".to_owned(), FileKind::Pdf)]
    );

    // Kind and tag filters.
    index
        .set_file_tags("paper.pdf", &["Reading".into(), "ml".into()])
        .expect("tag");
    index
        .set_file_tags("alpha", &["ml".into()])
        .expect("tag folder");
    let tagged = index
        .list_files(&FileListQuery {
            tags: vec!["#ML".into()],
            ..FileListQuery::default()
        })
        .expect("tag filter");
    assert_eq!(
        tagged.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        ["alpha", "paper.pdf"]
    );
    assert_eq!(tagged[1].tags, ["ml", "reading"]);
    let pdfs = index
        .list_files(&FileListQuery {
            kinds: vec![FileKind::Pdf],
            ..FileListQuery::default()
        })
        .expect("kind filter");
    assert_eq!(pdfs.len(), 1);
    assert!(matches!(
        index.list_files(&FileListQuery {
            folder: Some("paper.pdf".into()),
            ..FileListQuery::default()
        }),
        Err(StorageError::Invalid(_))
    ));
}

#[test]
fn note_tags_come_from_frontmatter_and_cannot_be_set_here() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    write(root, "n.md", b"---\ntags: [Alpha, beta]\n---\n# N\n");
    write(root, "f.txt", b"x");
    let index = open(root);
    let entries = index.list_files(&FileListQuery::default()).expect("list");
    let note = entries.iter().find(|e| e.name == "n.md").expect("note");
    assert_eq!(note.tags, ["alpha", "beta"]);
    assert!(index.set_file_tags("n.md", &["x".into()]).is_err());
    index
        .set_file_tags("f.txt", &["beta".into(), "gamma".into()])
        .expect("file tags");
    let tags = index.tags().expect("tags");
    let pairs: Vec<(&str, u32)> = tags.iter().map(|t| (t.tag.as_str(), t.count)).collect();
    assert_eq!(pairs, [("beta", 2), ("alpha", 1), ("gamma", 1)]);
    assert!(index.set_file_tags("missing.txt", &[]).is_err());
}

#[test]
fn hidden_entries_follow_the_visibility_rules() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    write(root, ".researchos/cache/x", b"x");
    write(root, ".git/config", b"x");
    write(root, ".ros-copy-abc/entry", b"x");
    write(root, ".gitignore", b"x");
    write(root, "visible.txt", b"x");
    let index = open(root);
    let names = |show_hidden| -> Vec<String> {
        index
            .list_files(&FileListQuery {
                show_hidden,
                ..FileListQuery::default()
            })
            .expect("list")
            .into_iter()
            .map(|e| e.name)
            .collect()
    };
    assert_eq!(names(false), [".gitignore", "visible.txt"]);
    assert_eq!(names(true), [".git", ".gitignore", "visible.txt"]);
    for path in [".researchos", ".researchos/cache", ".ros-copy-abc"] {
        assert!(
            index
                .list_files(&FileListQuery {
                    folder: Some(path.into()),
                    show_hidden: true,
                    ..FileListQuery::default()
                })
                .is_err(),
            "{path}"
        );
    }
    assert_eq!(
        index
            .list_files(&FileListQuery {
                folder: Some(".git".into()),
                show_hidden: true,
                ..FileListQuery::default()
            })
            .expect("dot folder")
            .len(),
        1
    );
}

#[test]
fn links_are_neither_listed_nor_followed() {
    let temp = tempfile::tempdir().expect("tmp");
    let outside = tempfile::tempdir().expect("outside");
    let root = temp.path();
    write(outside.path(), "secret.txt", b"secret");
    write(root, "real/ok.txt", b"ok");
    if !make_dir_link(outside.path(), &root.join("link")) {
        eprintln!("skipped: directory links are not supported here");
        return;
    }
    let index = open(root);
    assert_eq!(list(&index, None), [("real".to_owned(), FileKind::Folder)]);
    assert!(index.preview_file("link/secret.txt").is_err());
    assert!(
        index
            .list_files(&FileListQuery {
                folder: Some("link".into()),
                ..FileListQuery::default()
            })
            .is_err()
    );
    for op in [
        op_move(&["link"], "real"),
        op_move(&["link/secret.txt"], "real"),
        op_move(&["real/ok.txt"], "link"),
        FileOp::Trash {
            paths: vec!["link/secret.txt".into()],
        },
        FileOp::Copy {
            paths: vec!["real/ok.txt".into()],
            target: "link".into(),
        },
        FileOp::NewFolder {
            parent: Some("link".into()),
            name: "x".into(),
        },
    ] {
        assert!(index.file_operation(op).is_err());
    }
    assert!(outside.path().join("secret.txt").is_file());
    assert!(!outside.path().join("ok.txt").exists());
    assert!(root.join("real/ok.txt").is_file());
    // A link inside a folder blocks copying that folder (it would pull in the outside tree).
    write(root, "tree/a.txt", b"a");
    assert!(make_dir_link(outside.path(), &root.join("tree/escape")));
    assert!(
        index
            .file_operation(FileOp::Copy {
                paths: vec!["tree".into()],
                target: "real".into(),
            })
            .is_err()
    );
    assert!(!root.join("real/tree").exists());
    assert!(!root.join("real/tree-copy").exists());
}

#[test]
fn paths_outside_the_workspace_are_rejected_everywhere() {
    let temp = tempfile::tempdir().expect("tmp");
    let outside = tempfile::tempdir().expect("outside");
    let root = temp.path();
    write(root, "a.txt", b"a");
    write(root, "dir/b.txt", b"b");
    write(outside.path(), "o.txt", b"o");
    let index = open(root);
    let absolute = outside.path().join("o.txt").to_string_lossy().into_owned();
    let bad = [
        "../o.txt",
        "dir/../../o.txt",
        "dir/..",
        ".",
        "",
        "/a.txt",
        "a.txt/",
        "dir//b.txt",
        "dir\\b.txt",
        "C:\\Windows",
        "C:/Windows",
        ".researchos/workspace.toml",
        "a.txt:stream",
        "con",
        "bad?.txt",
        &absolute,
    ];
    for path in bad {
        assert!(index.preview_file(path).is_err(), "preview {path:?}");
        assert!(
            index
                .file_operation(FileOp::Trash {
                    paths: vec![path.into()]
                })
                .is_err(),
            "trash {path:?}"
        );
        assert!(
            index.file_operation(op_move(&[path], "dir")).is_err(),
            "move {path:?}"
        );
        if !path.is_empty() {
            assert!(
                index.file_operation(op_move(&["a.txt"], path)).is_err(),
                "move into {path:?}"
            );
        }
        assert!(
            index
                .file_operation(FileOp::Rename {
                    path: "a.txt".into(),
                    name: path.into()
                })
                .is_err(),
            "rename to {path:?}"
        );
        assert!(
            index
                .file_operation(FileOp::NewFolder {
                    parent: None,
                    name: path.into()
                })
                .is_err(),
            "new folder {path:?}"
        );
    }
    assert!(outside.path().join("o.txt").is_file());
    assert!(root.join("a.txt").is_file());
    assert!(root.join("dir/b.txt").is_file());
}

#[test]
fn previews_text_images_pdf_csv_office_and_binary() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    write(root, "code.rs", b"fn main() {}\n");
    let long = "é".repeat(200 * 1024); // 400 KiB
    write(root, "long.txt", long.as_bytes());
    write(root, "bin.txt", b"abc\0def");
    write(root, "note.md", b"# Title\n");
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&64_u32.to_be_bytes());
    png.extend_from_slice(&32_u32.to_be_bytes());
    write(root, "img/pic.png", &png);
    write(
        root,
        "img/vector.svg",
        b"<svg xmlns='http://www.w3.org/2000/svg'/>",
    );
    let mut huge = png.clone();
    huge.resize(8 * 1024 * 1024 + 1, 0);
    write(root, "img/huge.png", &huge);
    write(root, "img/scan.tiff", b"II*\0");
    write(root, "data.csv", b"a,b\n1,2\n");
    write(root, "papers/p.pdf", b"%PDF-1.4");
    write(root, "old.doc", b"\xD0\xCF\x11\xE0");
    write(root, "bundle.zip", b"PK");
    write(root, "folder/x.txt", b"x");
    zip(
        &root.join("memo.docx"),
        &[(
            "word/document.xml",
            r#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>Quarterly report</w:t></w:r></w:p></w:body></w:document>"#,
        )],
    );
    write(root, "broken.pptx", b"not a zip");
    let index = open(root);

    assert_eq!(
        index.preview_file("code.rs").expect("code"),
        FilePreview::Text {
            text: "fn main() {}\n".into(),
            truncated: false,
            language: Some("rust".into())
        }
    );
    let FilePreview::Text {
        text,
        truncated,
        language,
    } = index.preview_file("long.txt").expect("long")
    else {
        panic!("text expected");
    };
    assert!(truncated && language.is_none());
    assert!(text.len() <= 256 * 1024 && text.len() > 256 * 1024 - 4);
    assert!(text.chars().all(|c| c == 'é'));
    assert!(matches!(
        index.preview_file("bin.txt").expect("binary"),
        FilePreview::Hex { text, truncated: false } if text.starts_with("00000000  61 62 63 00")
    ));
    assert!(matches!(
        index.preview_file("note.md").expect("note"),
        FilePreview::Text { language: Some(l), .. } if l == "markdown"
    ));

    let image = |path: &str, width: Option<u32>, height: Option<u32>| FilePreview::Image {
        path: path.into(),
        width,
        height,
    };
    assert_eq!(
        index.preview_file("img/pic.png").expect("png"),
        image("img/pic.png", Some(64), Some(32))
    );
    assert_eq!(
        index.preview_file("img/vector.svg").expect("svg"),
        image("img/vector.svg", None, None)
    );
    // Served by the file protocol: no data-URL size cap any more.
    assert_eq!(
        index.preview_file("img/huge.png").expect("huge"),
        image("img/huge.png", Some(64), Some(32))
    );
    assert_eq!(
        index.preview_file("img/scan.tiff").expect("tiff"),
        image("img/scan.tiff", None, None)
    );

    assert_eq!(
        index.preview_file("data.csv").expect("csv"),
        FilePreview::Csv {
            path: "data.csv".into()
        }
    );
    assert_eq!(
        index.preview_file("papers/p.pdf").expect("pdf"),
        FilePreview::Pdf {
            path: "papers/p.pdf".into(),
            pages: None
        }
    );
    assert_eq!(
        index.preview_file("memo.docx").expect("docx"),
        FilePreview::Text {
            text: "Quarterly report\n".into(),
            truncated: false,
            language: None
        }
    );
    assert!(matches!(
        index.preview_file("bundle.zip").expect("broken zip"),
        FilePreview::Hex { .. }
    ));
    for (path, kind) in [
        ("old.doc", FileKind::Office),
        ("broken.pptx", FileKind::Office),
        ("folder", FileKind::Folder),
    ] {
        assert_eq!(
            index.preview_file(path).expect(path),
            FilePreview::Unsupported { kind },
            "{path}"
        );
    }
    assert!(matches!(
        index.preview_file("missing.txt"),
        Err(StorageError::NotFound(_))
    ));
}

#[test]
fn previews_archives_and_files_of_unknown_type() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    write(root, "media/talk.mp4", b"\0\0\0\x18ftypmp42");
    write(root, "media/song.flac", b"fLaC");
    write(root, "Makefile", b"all:\n\tcargo build\n");
    write(root, "data/run.weird", b"step,loss\n1,0.5\n");
    write(root, "data/blob.bin", &[0xde, 0xad, 0xbe, 0xef, 0x00]);
    zip(
        &root.join("bundle.zip"),
        &[("README.md", "hello"), ("src/main.rs", "fn main() {}")],
    );
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    let mut header = tar::Header::new_gnu();
    header.set_size(5);
    header.set_cksum();
    tar.append_data(&mut header, "dataset/a.csv", &b"1,2,3"[..])
        .expect("append");
    write(
        root,
        "dataset.tar.gz",
        &tar.into_inner().expect("tar").finish().expect("gz"),
    );
    let index = open(root);

    for (path, kind) in [
        ("media/talk.mp4", FileKind::Video),
        ("media/song.flac", FileKind::Audio),
    ] {
        assert_eq!(
            index.preview_file(path).expect(path),
            FilePreview::Unsupported { kind },
            "{path}"
        );
    }
    assert_eq!(
        index.preview_file("bundle.zip").expect("zip"),
        FilePreview::Archive {
            entries: vec![
                ArchiveEntry {
                    name: "README.md".into(),
                    size: 5,
                    directory: false
                },
                ArchiveEntry {
                    name: "src/main.rs".into(),
                    size: 12,
                    directory: false
                },
            ],
            total: 2
        }
    );
    assert_eq!(
        index.preview_file("dataset.tar.gz").expect("tgz"),
        FilePreview::Archive {
            entries: vec![ArchiveEntry {
                name: "dataset/a.csv".into(),
                size: 5,
                directory: false
            }],
            total: 1
        }
    );
    for (path, text) in [
        ("Makefile", "all:\n\tcargo build\n"),
        ("data/run.weird", "step,loss\n1,0.5\n"),
    ] {
        assert_eq!(
            index.preview_file(path).expect(path),
            FilePreview::Text {
                text: text.into(),
                truncated: false,
                language: None
            }
        );
    }
    assert_eq!(
        index.preview_file("data/blob.bin").expect("bin"),
        FilePreview::Hex {
            text: format!("00000000  de ad be ef 00{}|.....|\n", " ".repeat(36)),
            truncated: false
        }
    );
}

#[test]
fn raw_files_resolve_like_every_file_manager_path() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    write(root, "img/scan.TIF", b"II*\0");
    write(root, "img/photo.jpg", b"0123456789");
    let index = open(root);
    let raw = index.raw_file("img/photo.jpg").expect("raw");
    assert_eq!(
        (raw.mime, raw.size, raw.transcode_tiff),
        ("image/jpeg", 10, false)
    );
    assert_eq!(
        core_storage::raw::read_bytes(&raw.abs, 2, 3).expect("bytes"),
        b"234"
    );
    let tiff = index.raw_file("img/scan.TIF").expect("tiff");
    assert_eq!((tiff.mime, tiff.transcode_tiff), ("image/png", true));
    for bad in [
        "img",
        "../x",
        "/etc/passwd",
        ".researchos/cache/index.db",
        "missing.png",
    ] {
        assert!(index.raw_file(bad).is_err(), "{bad}");
    }
}

#[test]
fn pdf_preview_reports_the_page_count_of_the_pdf_index() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    write(root, "library/p.pdf", b"%PDF-1.4");
    write(
        root,
        "refs.bib",
        b"@article{smith2020, title={T}, author={Smith, A}, year={2020}, file={library/p.pdf}}\n",
    );
    let index = open(root);
    {
        let db = rusqlite::Connection::open(root.join(".researchos/cache/index.db")).expect("db");
        db.execute(
            "INSERT INTO pdf_index(cite_key, path, size, mtime_ns, fingerprint, status, pages)
             VALUES ('smith2020', 'library/p.pdf', 8, '1', 'fp', 'indexed', 12)",
            [],
        )
        .expect("pdf row");
    }
    assert_eq!(
        index.preview_file("library/p.pdf").expect("pdf"),
        FilePreview::Pdf {
            path: "library/p.pdf".into(),
            pages: Some(12)
        }
    );
}

#[test]
fn move_copy_rename_and_new_folder_keep_tags_and_never_overwrite() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    write(root, "inbox/a.pdf", b"pdf-a");
    write(root, "inbox/b.txt", b"text-b");
    write(root, "docs/b.txt", b"existing-b");
    write(root, "tree/sub/deep.txt", b"deep");
    let index = open(root);
    index
        .set_file_tags("inbox/a.pdf", &["ml".into()])
        .expect("tag");
    index
        .set_file_tags("tree", &["folder".into()])
        .expect("tag");
    index
        .set_file_tags("tree/sub/deep.txt", &["deep".into()])
        .expect("tag");

    // Move keeps tags and returns new paths in input order.
    let moved = index
        .file_operation(op_move(&["inbox/a.pdf"], "docs"))
        .expect("move");
    assert_eq!(moved.paths, ["docs/a.pdf"]);
    assert!(moved.relinked.is_empty());
    assert!(!root.join("inbox/a.pdf").exists());
    assert_eq!(fs::read(root.join("docs/a.pdf")).expect("moved"), b"pdf-a");
    let docs = index
        .list_files(&FileListQuery {
            folder: Some("docs".into()),
            ..FileListQuery::default()
        })
        .expect("docs");
    assert_eq!(docs[0].tags, ["ml"]);

    // Conflict: nothing is replaced, nothing is lost, the batch is rolled back.
    let before = index
        .list_files(&FileListQuery::default())
        .expect("before")
        .len();
    let conflict = index.file_operation(op_move(&["docs/a.pdf", "inbox/b.txt"], "docs"));
    assert!(matches!(conflict, Err(StorageError::Conflict(_))));
    assert_eq!(
        fs::read(root.join("docs/b.txt")).expect("kept"),
        b"existing-b"
    );
    assert_eq!(
        fs::read(root.join("inbox/b.txt")).expect("source"),
        b"text-b"
    );
    assert!(
        root.join("docs/a.pdf").is_file(),
        "same-folder no-op stays put"
    );
    assert_eq!(
        index
            .list_files(&FileListQuery::default())
            .expect("after")
            .len(),
        before
    );

    // A batch whose later path fails puts earlier moves back.
    let failed = index.file_operation(op_move(&["docs/a.pdf", "missing.txt"], "inbox"));
    assert!(matches!(failed, Err(StorageError::NotFound(_))));
    assert!(root.join("docs/a.pdf").is_file());
    assert!(!root.join("inbox/a.pdf").exists());

    // Folder move re-keys tags of the folder and everything below.
    index
        .file_operation(op_move(&["tree"], "docs"))
        .expect("move folder");
    assert_eq!(
        fs::read(root.join("docs/tree/sub/deep.txt")).expect("deep"),
        b"deep"
    );
    let tagged = |folder: &str| -> Vec<(String, Vec<String>)> {
        index
            .list_files(&FileListQuery {
                folder: Some(folder.into()),
                ..FileListQuery::default()
            })
            .expect("list")
            .into_iter()
            .map(|e| (e.name, e.tags))
            .collect()
    };
    assert!(tagged("docs").contains(&("tree".into(), vec!["folder".into()])));
    assert_eq!(
        tagged("docs/tree/sub"),
        [("deep.txt".into(), vec!["deep".into()])]
    );
    // Moving a folder into itself or its descendants is refused.
    assert!(
        index
            .file_operation(op_move(&["docs/tree"], "docs/tree/sub"))
            .is_err()
    );
    assert!(
        index
            .file_operation(op_move(&["docs/tree"], "docs/tree"))
            .is_err()
    );

    // Rename: keeps tags, refuses existing names.
    let renamed = index
        .file_operation(FileOp::Rename {
            path: "docs/a.pdf".into(),
            name: "Paper A.pdf".into(),
        })
        .expect("rename");
    assert_eq!(renamed.paths, ["docs/Paper A.pdf"]);
    assert_eq!(
        tagged("docs")
            .iter()
            .find(|(n, _)| n == "Paper A.pdf")
            .expect("renamed")
            .1,
        ["ml"]
    );
    assert!(matches!(
        index.file_operation(FileOp::Rename {
            path: "docs/Paper A.pdf".into(),
            name: "b.txt".into()
        }),
        Err(StorageError::Conflict(_))
    ));
    assert_eq!(
        fs::read(root.join("docs/b.txt")).expect("kept"),
        b"existing-b"
    );
    index
        .file_operation(FileOp::Rename {
            path: "docs/Paper A.pdf".into(),
            name: "paper a.pdf".into(),
        })
        .expect("case-only rename");
    assert!(
        tagged("docs").iter().any(|(n, _)| n == "paper a.pdf"),
        "case-only rename must work"
    );

    // Copy: free names, tags duplicated, original untouched.
    let copied = index
        .file_operation(FileOp::Copy {
            paths: vec!["docs/paper a.pdf".into(), "docs/b.txt".into()],
            target: "docs".into(),
        })
        .expect("copy");
    assert_eq!(copied.paths, ["docs/paper a-copy.pdf", "docs/b-copy.txt"]);
    let again = index
        .file_operation(FileOp::Copy {
            paths: vec!["docs/b.txt".into()],
            target: "docs".into(),
        })
        .expect("second copy");
    assert_eq!(again.paths, ["docs/b-copy-2.txt"]);
    assert_eq!(
        fs::read(root.join("docs/b-copy.txt")).expect("copy"),
        b"existing-b"
    );
    assert_eq!(
        tagged("docs")
            .iter()
            .find(|(n, _)| n == "paper a-copy.pdf")
            .expect("copy tags")
            .1,
        ["ml"]
    );
    let folder_copy = index
        .file_operation(FileOp::Copy {
            paths: vec!["docs/tree".into()],
            target: "".into(),
        })
        .expect("folder copy");
    assert_eq!(folder_copy.paths, ["tree"]);
    assert_eq!(
        fs::read(root.join("tree/sub/deep.txt")).expect("tree copy"),
        b"deep"
    );
    assert!(
        index
            .file_operation(FileOp::Copy {
                paths: vec!["docs/tree".into()],
                target: "docs/tree/sub".into()
            })
            .is_err()
    );

    // New folder: exclusive, validated.
    let created = index
        .file_operation(FileOp::NewFolder {
            parent: Some("docs".into()),
            name: "New Folder".into(),
        })
        .expect("new folder");
    assert_eq!(created.paths, ["docs/New Folder"]);
    assert!(root.join("docs/New Folder").is_dir());
    assert!(matches!(
        index.file_operation(FileOp::NewFolder {
            parent: Some("docs".into()),
            name: "New Folder".into()
        }),
        Err(StorageError::Conflict(_))
    ));
    let top = index
        .file_operation(FileOp::NewFolder {
            parent: None,
            name: "Top".into(),
        })
        .expect("top-level folder");
    assert_eq!(top.paths, ["Top"]);
}

#[cfg(any(windows, all(unix, not(target_os = "macos"))))]
#[test]
fn trash_sends_to_the_recycle_bin_and_drops_index_rows_and_tags() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    let unique = format!(
        "ros-trash-test-{}-{}.txt",
        std::process::id(),
        temp.path().display().to_string().len()
    );
    write(root, &format!("docs/{unique}"), b"findable-zebra-text");
    write(root, "docs/keep.txt", b"keep");
    let index = open(root);
    index
        .set_file_tags(&format!("docs/{unique}"), &["bye".into()])
        .expect("tag");
    assert_eq!(
        index
            .search(&SearchQuery::new("zebra"))
            .expect("search")
            .len(),
        1
    );
    let result = index
        .file_operation(FileOp::Trash {
            paths: vec![format!("docs/{unique}")],
        })
        .expect("trash");
    assert_eq!(result.paths, [format!("docs/{unique}")]);
    assert!(!root.join("docs").join(&unique).exists());
    assert!(root.join("docs/keep.txt").is_file());
    assert!(
        index
            .search(&SearchQuery::new("zebra"))
            .expect("search")
            .is_empty(),
        "index rows are dropped"
    );
    assert!(index.tags().expect("tags").is_empty(), "tags are dropped");
    // The file really is in the OS trash (and is purged again to keep the bin clean).
    let items: Vec<_> = trash::os_limited::list()
        .expect("list trash")
        .into_iter()
        .filter(|item| item.name.to_string_lossy() == unique)
        .collect();
    assert_eq!(items.len(), 1, "trashed file must be in the recycle bin");
    trash::os_limited::purge_all(items).expect("purge");
}

#[test]
fn trashing_a_folder_removes_its_notes_and_files_from_the_index() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    write(root, "gone/n.md", b"# Unique heading quokka\n");
    write(root, "gone/t.txt", b"wombat words");
    write(root, "stay/s.txt", b"wombat words too");
    let index = open(root);
    assert_eq!(index.list_notes().expect("notes").len(), 1);
    index
        .file_operation(FileOp::Trash {
            paths: vec!["gone".into()],
        })
        .expect("trash folder");
    assert!(!root.join("gone").exists());
    assert!(index.list_notes().expect("notes").is_empty());
    let hits = index.search(&SearchQuery::new("wombat")).expect("search");
    assert_eq!(
        hits.iter().map(|h| h.ref_id.as_str()).collect::<Vec<_>>(),
        ["file:stay/s.txt"]
    );
    assert_eq!(index.stats().expect("stats").files, 1);
}

#[test]
fn moving_notes_through_the_file_manager_rewrites_links_and_reindexes() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    write(root, "notes/target.md", b"# Target\n");
    write(root, "notes/linker.md", b"See [[notes/target]] here.\n");
    write(root, "archive/keep.txt", b"x");
    let index = open(root);
    let result = index
        .file_operation(op_move(&["notes/target.md"], "archive"))
        .expect("move note");
    assert_eq!(result.paths, ["archive/target.md"]);
    assert_eq!(result.relinked, ["notes/linker.md"]);
    assert_eq!(
        fs::read_to_string(root.join("notes/linker.md")).expect("linker"),
        "See [[archive/target]] here.\n"
    );
    assert!(index.resolve("archive/target").expect("new").is_some());
    assert!(index.resolve("notes/target").expect("old").is_none());
    // Renaming a note keeps the extension and rewrites links again.
    let renamed = index
        .file_operation(FileOp::Rename {
            path: "archive/target.md".into(),
            name: "renamed".into(),
        })
        .expect("rename note");
    assert_eq!(renamed.paths, ["archive/renamed.md"]);
    assert_eq!(renamed.relinked, ["notes/linker.md"]);
    // Copying a note leaves links alone.
    let copied = index
        .file_operation(FileOp::Copy {
            paths: vec!["archive/renamed.md".into()],
            target: "notes".into(),
        })
        .expect("copy note");
    assert_eq!(copied.paths, ["notes/renamed.md"]);
    assert_eq!(index.list_notes().expect("notes").len(), 3);
}

#[test]
fn finds_duplicates_by_size_then_hash() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    let a = vec![7_u8; 4096];
    let mut b = a.clone();
    b[100] = 8; // same size, different content
    write(root, "x/one.bin", &a);
    write(root, "y/two.bin", &a);
    write(root, "y/three.bin", &b);
    write(root, "z/big-a.bin", &vec![1_u8; 10_000]);
    write(root, "z/big-b.bin", &vec![1_u8; 10_000]);
    write(root, "z/big-c.bin", &vec![1_u8; 10_000]);
    write(root, "tiny1.txt", b"same");
    write(root, "tiny2.txt", b"same");
    write(root, ".hidden/dup.bin", &a);
    write(root, "unique.bin", &vec![9_u8; 5000]);
    let index = open(root);
    let groups = index.find_duplicates().expect("duplicates");
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].size, 10_000);
    assert_eq!(
        groups[0].paths,
        ["z/big-a.bin", "z/big-b.bin", "z/big-c.bin"]
    );
    assert_eq!(groups[1].size, 4096);
    assert_eq!(groups[1].paths, ["x/one.bin", "y/two.bin"]);
    assert_eq!(groups[1].hash, blake3::hash(&a).to_hex().to_string());
}

#[test]
fn full_text_index_covers_text_code_and_office_files_and_follows_changes() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    write(root, "docs/readme.txt", b"The axolotl regenerates limbs");
    write(root, "src/main.rs", b"fn marmoset_count() {}");
    write(root, "docs/binary.txt", b"junk\0narwhal");
    write(root, "n.md", b"# Note about the quokka\n");
    zip(
        &root.join("docs/report.docx"),
        &[(
            "word/document.xml",
            r#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>Pangolin quarterly findings</w:t></w:r></w:p></w:body></w:document>"#,
        )],
    );
    zip(
        &root.join("docs/deck.pptx"),
        &[(
            "ppt/slides/slide1.xml",
            r#"<p:sld xmlns:a="a"><a:p><a:r><a:t>Capybara roadmap</a:t></a:r></a:p></p:sld>"#,
        )],
    );
    zip(
        &root.join("docs/sheet.xlsx"),
        &[(
            "xl/sharedStrings.xml",
            "<sst><si><t>Platypus budget</t></si></sst>",
        )],
    );
    write(
        root,
        "experiments/run1/meta.json",
        b"{\"word\": \"ocelot\"}",
    );
    let index = open(root);
    let find = |text: &str| -> Vec<(SearchKind, String)> {
        index
            .search(&SearchQuery::new(text))
            .expect("search")
            .into_iter()
            .map(|h| (h.kind, h.ref_id))
            .collect()
    };
    let file_ref = |path: &str| (SearchKind::Note, format!("file:{path}"));
    assert_eq!(find("axolotl"), [file_ref("docs/readme.txt")]);
    assert_eq!(find("marmoset_count"), [file_ref("src/main.rs")]);
    assert_eq!(find("pangolin"), [file_ref("docs/report.docx")]);
    assert_eq!(find("capybara"), [file_ref("docs/deck.pptx")]);
    assert_eq!(find("platypus"), [file_ref("docs/sheet.xlsx")]);
    assert!(find("narwhal").is_empty(), "binary content is not indexed");
    assert!(find("ocelot").is_empty(), "other indexers own experiments/");
    assert_eq!(find("quokka"), [(SearchKind::Note, "n".into())]);
    // The file name is the title.
    let hit = &index.search(&SearchQuery::new("readme")).expect("title")[0];
    assert_eq!(
        (hit.title.as_str(), hit.ref_id.as_str()),
        ("readme.txt", "file:docs/readme.txt")
    );
    // Kind filter: file hits count as notes.
    let mut notes_only = SearchQuery::new("axolotl");
    notes_only.kinds = vec![SearchKind::Note];
    assert_eq!(index.search(&notes_only).expect("notes").len(), 1);
    notes_only.kinds = vec![SearchKind::Paper];
    assert!(index.search(&notes_only).expect("papers").is_empty());

    // Edits, renames and deletes are followed incrementally.
    write(root, "docs/readme.txt", b"The gharial basks");
    index
        .apply_changes(&[root.join("docs/readme.txt")])
        .expect("apply");
    assert!(find("axolotl").is_empty());
    assert_eq!(find("gharial"), [file_ref("docs/readme.txt")]);
    index
        .file_operation(FileOp::Rename {
            path: "docs/readme.txt".into(),
            name: "about.txt".into(),
        })
        .expect("rename");
    assert_eq!(find("gharial"), [file_ref("docs/about.txt")]);
    index
        .file_operation(op_move(&["docs"], "src"))
        .expect("move folder");
    assert_eq!(find("gharial"), [file_ref("src/docs/about.txt")]);
    assert_eq!(find("pangolin"), [file_ref("src/docs/report.docx")]);
    fs::remove_file(root.join("src/docs/about.txt")).expect("delete");
    index
        .apply_changes(&[root.join("src/docs/about.txt")])
        .expect("apply delete");
    assert!(find("gharial").is_empty());
    // A rescan agrees (nothing stale, nothing missing).
    let stats = index.full_scan(&mut |_, _| {}).expect("rescan");
    assert_eq!(stats.indexed, 0);
    assert_eq!(find("capybara"), [file_ref("src/docs/deck.pptx")]);
}

#[test]
fn scan_prunes_tags_of_files_that_disappeared() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    write(root, "a.txt", b"a");
    write(root, "b.txt", b"b");
    let index = open(root);
    index.set_file_tags("a.txt", &["one".into()]).expect("tag");
    index.set_file_tags("b.txt", &["two".into()]).expect("tag");
    fs::remove_file(root.join("a.txt")).expect("delete outside the app");
    index.full_scan(&mut |_, _| {}).expect("scan");
    let tags = index.tags().expect("tags");
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].tag, "two");
    let json = fs::read_to_string(root.join(".researchos/file-tags.json")).expect("file");
    assert!(!json.contains("a.txt") && json.contains("b.txt"));
}

#[test]
fn tree_files_list_every_non_note_file() {
    let temp = tempfile::tempdir().expect("tmp");
    let root = temp.path();
    write(root, "notes/a.md", b"# A");
    write(root, "P2/DFD/diagram.png", b"png");
    write(root, "P2/DFD/flow 10.png", b"png");
    write(root, "P2/DFD/flow 9.png", b"png");
    write(root, "lab.ipynb", b"{}");
    write(root, ".hidden.txt", b"x");
    write(root, ".git/config", b"x");
    write(root, "node_modules/x/index.js", b"x");
    let index = open(root);
    let files: Vec<(String, FileKind)> = index
        .tree_files()
        .expect("tree")
        .into_iter()
        .map(|e| (e.path, e.kind))
        .collect();
    assert_eq!(
        files,
        [
            ("lab.ipynb".to_owned(), FileKind::Code),
            ("P2/DFD/diagram.png".to_owned(), FileKind::Image),
            ("P2/DFD/flow 9.png".to_owned(), FileKind::Image),
            ("P2/DFD/flow 10.png".to_owned(), FileKind::Image),
        ]
    );
}
