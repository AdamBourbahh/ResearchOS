#![cfg(feature = "pdf")]

use std::{
    fs,
    path::Path,
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};

use core_domain::{
    CellValue, CitationKind, CitationQuery, CiteKey, HighlightEdit, IndexEvent, Paper,
    PaperRelation, PdfStatus, Rect, SearchKind, SearchQuery, SotaColumn, SotaColumnType, SotaEdit,
};
use core_storage::{Index, literature::Literature};
use lopdf::{
    Document, Object, Stream,
    content::{Content, Operation},
    dictionary,
};

fn pdf(path: &Path, text: &str) {
    let mut doc = Document::with_version("1.4");
    let pages = doc.new_object_id();
    let font = doc.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    let resources = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
    let stream = Content {
        operations: vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 16.into()]),
            Operation::new("Td", vec![50.into(), 650.into()]),
            Operation::new("Tj", vec![Object::string_literal(text)]),
            Operation::new("ET", vec![]),
        ],
    };
    let contents = doc.add_object(Stream::new(
        dictionary! {},
        stream.encode().expect("stream"),
    ));
    let page =
        doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages, "Contents" => contents });
    doc.objects.insert(pages, Object::Dictionary(dictionary! {
        "Type" => "Pages", "Kids" => vec![Object::Reference(page)], "Count" => 1,
        "Resources" => resources, "MediaBox" => vec![0.into(), 0.into(), 600.into(), 700.into()],
    }));
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    let info = doc.add_object(dictionary! { "Title" => Object::string_literal("Fixture title") });
    doc.trailer.set("Root", catalog);
    doc.trailer.set("Info", info);
    doc.save(path).expect("save PDF");
}

fn start(root: &Path) -> (Arc<Index>, Arc<Literature>, Receiver<IndexEvent>) {
    let index = Arc::new(Index::open(root).expect("index"));
    index.full_scan(&mut |_, _| {}).expect("initial scan");
    let (send, events) = channel();
    let lit = Literature::start(Arc::clone(&index), move |event| {
        let _ = send.send(event);
    })
    .expect("literature");
    lit.finish_initial_scan();
    (index, lit, events)
}

fn wait(events: &Receiver<IndexEvent>, predicate: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(8);
    while !predicate() {
        let event = events
            .recv_timeout(until.saturating_duration_since(Instant::now()))
            .expect("literature watcher");
        if let IndexEvent::Error { message } = event {
            panic!("{message}");
        }
    }
}

fn imported_paper(key: &str, doi: &str) -> Paper {
    Paper {
        cite_key: key.parse().expect("key"),
        title: key.to_owned(),
        authors: Vec::new(),
        year: Some(2024),
        venue: None,
        doi: Some(doi.into()),
        arxiv_id: None,
        pdf_path: None,
        abstract_text: None,
        tags: Vec::new(),
        added: 0,
    }
}

#[test]
fn any_workspace_pdf_opens_by_path_in_the_reader() {
    let root = tempfile::tempdir().expect("workspace");
    fs::create_dir_all(root.path().join("courses/week 1")).expect("mkdir");
    pdf(
        &root.path().join("courses/week 1/slides.pdf"),
        "Lecture one",
    );
    fs::write(root.path().join("notes.txt"), "plain").expect("txt");
    let (_index, lit, _events) = start(root.path());
    let asset = lit
        .pdf_open_file("courses/week 1/slides.pdf")
        .expect("open by path");
    assert_eq!(lit.pdf_range(&asset.handle, 0, 5).expect("range"), b"%PDF-");
    lit.pdf_close(&asset.handle);
    assert!(lit.pdf_range(&asset.handle, 0, 5).is_err());
    for bad in ["notes.txt", "courses", "../outside.pdf", "missing.pdf"] {
        assert!(lit.pdf_open_file(bad).is_err(), "{bad}");
    }
}

#[test]
fn pdf_index_handle_anchor_and_external_replacement_survive_rebuild() {
    let root = tempfile::tempdir().expect("workspace");
    let external = tempfile::tempdir().expect("imports");
    let source = external.path().join("input.pdf");
    pdf(&source, "Unique searchable crystallography");
    let (index, lit, events) = start(root.path());
    let imported = lit.import_pdf(&source, None).expect("import");
    assert!(!imported.reused);
    let key = &imported.papers[0];
    assert_eq!(lit.paper(key).expect("paper").title, "Fixture title");
    assert!(lit.import_pdf(&source, None).expect("duplicate").reused);
    wait(&events, || {
        lit.paper_detail(key)
            .is_ok_and(|p| p.pdf_status == PdfStatus::Indexed)
    });
    assert_eq!(
        lit.pdf_find(key, "crystallography").expect("find")[0].page,
        1
    );
    let q = SearchQuery {
        text: "crystallography".into(),
        limit: 10,
        kinds: vec![SearchKind::Paper],
    };
    assert_eq!(&index.search(&q).expect("palette")[0].ref_id, key.as_str());

    let asset = lit.pdf_open(key).expect("pdf");
    assert_eq!(lit.pdf_range(&asset.handle, 0, 5).expect("range"), b"%PDF-");
    assert!(lit.pdf_range(&asset.handle, asset.length, 1).is_err());
    assert!(lit.pdf_range(&asset.handle, 0, 0).is_err());
    let current = lit.highlights(key).expect("anchors");
    let add = HighlightEdit::Add {
        fingerprint: asset.fingerprint.clone(),
        page: 1,
        rects: vec![Rect {
            x: 0.15,
            y: 0.1,
            w: 0.1,
            h: 0.2,
        }],
        text: "crystallography".into(),
    };
    let saved = lit
        .edit_highlight(key, &current.revision, add.clone())
        .expect("save");
    let anchor = saved.items[0].highlight.id.clone();
    assert!(
        lit.edit_highlight(key, &current.revision, add.clone())
            .is_err()
    );
    let invalid = HighlightEdit::Add {
        fingerprint: asset.fingerprint,
        page: 1,
        rects: vec![Rect {
            x: 0.9,
            y: 0.1,
            w: 0.2,
            h: 0.2,
        }],
        text: "invalid".into(),
    };
    assert!(lit.edit_highlight(key, &saved.revision, invalid).is_err());
    let local = root.path().join(
        lit.paper_detail(key)
            .expect("detail")
            .paper
            .pdf_path
            .expect("asset"),
    );
    // A different length: ext4 mtimes are coarse, so equal size could hide the change.
    pdf(&local, "Replacement PDF with spectroscopy data");
    assert!(lit.pdf_range(&asset.handle, 0, 5).is_err());
    assert!(lit.edit_highlight(key, &saved.revision, add).is_err());
    lit.pdf_close(&asset.handle);
    lit.request_scan();
    wait(&events, || {
        lit.pdf_find(key, "spectroscopy")
            .is_ok_and(|m| !m.is_empty())
    });
    assert!(index.search(&q).expect("palette").is_empty());

    // Open a second cache from the same plain files after the first worker and index exit.
    lit.close();
    drop(lit);
    drop(index);
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let attempt = fs::remove_file(root.path().join(".researchos/cache/index.db"));
        if attempt.is_ok() {
            break;
        }
        assert!(
            Instant::now() < until,
            "release SQLite connections before rebuilding"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let (_, reloaded, events) = start(root.path());
    wait(&events, || {
        reloaded
            .pdf_find(key, "spectroscopy")
            .is_ok_and(|m| !m.is_empty())
    });
    assert_eq!(
        reloaded.highlights(key).expect("reopen").items[0]
            .highlight
            .id,
        anchor
    );
    reloaded.close();
}

#[test]
fn bibtex_import_and_citation_resolution_use_durable_sources() {
    let root = tempfile::tempdir().expect("workspace");
    let external = tempfile::tempdir().expect("imports");
    let path = external.path().join("references.bib");
    let bytes =
        b"@string{abbr = {Example}}\r\n@misc{p2,title=abbr,doi={10.1234/target},custom={keep}}\r\n";
    fs::write(&path, bytes).expect("write");
    let (_, lit, events) = start(root.path());
    let source = imported_paper("p1", "10.1234/source");
    lit.import_metadata(source.clone(), vec!["10.1234/TARGET".into()])
        .expect("import DOI");
    assert!(
        lit.import_metadata(source, Vec::new())
            .expect("duplicate DOI")
            .reused
    );
    let key: CiteKey = "p1".parse().expect("source");
    let query = CitationQuery {
        paper: Some(key.clone()),
        depth: 1,
        kinds: Vec::new(),
    };
    assert!(
        lit.citation_graph(&query)
            .expect("pending references")
            .edges
            .is_empty()
    );
    let target = lit
        .import_bibtex(&path)
        .expect("import bibliography")
        .papers
        .remove(0);
    assert_eq!(lit.paper(&target).expect("target").title, "Example");
    assert!(lit.import_bibtex(&path).is_err());
    let copied = fs::read_dir(root.path().join("library"))
        .expect("library")
        .filter_map(std::result::Result::ok)
        .find(|item| item.file_name().to_string_lossy().starts_with("import-"))
        .expect("imported .bib");
    assert_eq!(fs::read(copied.path()).expect("copied bytes"), bytes);
    wait(&events, || {
        lit.citation_graph(&query).is_ok_and(|g| g.edges.len() == 1)
    });
    let current = lit.relations(&key).expect("relations");
    let manual = PaperRelation {
        target: target.clone(),
        kind: CitationKind::Extends,
    };
    let saved = lit
        .edit_relation(&key, &current.revision, manual.clone(), false)
        .expect("manual");
    assert!(
        lit.edit_relation(&key, &current.revision, manual.clone(), true)
            .is_err()
    );
    wait(&events, || {
        lit.citation_graph(&query).is_ok_and(|g| g.edges.len() == 2)
    });
    let graph = lit
        .citation_graph(&CitationQuery {
            kinds: vec![CitationKind::Extends],
            ..query.clone()
        })
        .expect("filtered");
    let edge = &graph.edges[0];
    assert_eq!(graph.nodes[edge.source as usize].id, key.as_str());
    assert_eq!(graph.nodes[edge.target as usize].id, target.as_str());
    lit.edit_relation(&key, &saved.revision, manual, true)
        .expect("remove");
    wait(&events, || {
        lit.citation_graph(&query).is_ok_and(|g| g.edges.len() == 1)
    });
    lit.close();
}

#[test]
fn matrix_edit_sort_export_conflict_and_external_events() {
    let root = tempfile::tempdir().expect("workspace");
    let (index, lit, events) = start(root.path());
    for (key, doi) in [
        ("one", "10.1234/one"),
        ("two", "10.1234/two"),
        ("three", "10.1234/three"),
    ] {
        lit.import_metadata(imported_paper(key, doi), Vec::new())
            .expect("paper");
    }
    lit.sota_create("scores", "Score & speed", Some("Comparison".into()))
        .expect("create");
    let page = || {
        lit.sota_page("scores", 0, 100, None, None, None)
            .expect("matrix")
    };
    let col = SotaColumn {
        key: "time".into(),
        label: "Time & cost".into(),
        ty: SotaColumnType::Metric,
        unit: Some("s".into()),
        higher_is_better: Some(false),
    };
    let initial = page();
    lit.sota_edit(
        "scores",
        &initial.revision,
        SotaEdit::Column {
            previous: None,
            column: col,
        },
    )
    .expect("column");
    for id in ["one", "two", "three"] {
        lit.sota_edit(
            "scores",
            &page().revision,
            SotaEdit::AddRow {
                paper: id.parse().expect("id"),
            },
        )
        .expect("row");
    }
    for (id, value) in [("one", 20.0), ("two", 10.0)] {
        let paper = id.parse().expect("id");
        lit.sota_edit(
            "scores",
            &page().revision,
            SotaEdit::Cell {
                paper,
                column: "time".into(),
                value: CellValue::Number(value),
            },
        )
        .expect("cell");
    }
    let current = page();
    let ordered = lit
        .sota_page("scores", 0, 100, Some("time"), None, None)
        .expect("sorted");
    assert_eq!(
        ordered
            .rows
            .iter()
            .map(|r| r.paper.as_str())
            .collect::<Vec<_>>(),
        ["two", "one", "three"]
    );
    assert_eq!(ordered.best["time"].as_str(), "two");
    assert!(
        lit.sota_edit(
            "scores",
            &initial.revision,
            SotaEdit::RemoveColumn {
                column: "time".into()
            }
        )
        .is_err()
    );
    assert!(
        lit.sota_edit(
            "scores",
            &current.revision,
            SotaEdit::Cell {
                paper: "one".parse().expect("id"),
                column: "time".into(),
                value: CellValue::Text("fast".into())
            }
        )
        .is_err()
    );
    assert!(
        lit.sota_latex("scores")
            .expect("latex")
            .contains("Time \\& cost (s)")
    );
    let path = root.path().join("sota/scores.json");
    let raw = fs::read_to_string(&path)
        .expect("matrix file")
        .replace("Score & speed", "Revised comparison");
    fs::write(path, raw).expect("external edit");
    lit.request_scan();
    wait(&events, || {
        lit.sota_list()
            .is_ok_and(|rows| rows.first().is_some_and(|r| r.name == "Revised comparison"))
    });
    assert_eq!(
        index
            .search(&SearchQuery {
                text: "Revised comparison".into(),
                limit: 5,
                kinds: vec![SearchKind::Sota]
            })
            .expect("search")[0]
            .ref_id,
        "scores"
    );
    assert!(page().revision != current.revision);
    assert!(lit.sota_page("../scores", 0, 1, None, None, None).is_err());
    lit.close();
}

#[test]
fn library_search_pages_beyond_the_palette_limit() {
    let root = tempfile::tempdir().expect("workspace");
    let file = root.path().join("bulk.bib");
    let entries = (0..130)
        .map(|n| format!("@misc{{p{n:03},title={{Shared Theme {n:03}}}}}\n"))
        .collect::<String>();
    fs::write(file, entries).expect("bibliography");
    let (_, lit, _) = start(root.path());
    let last = lit.list("shared theme", 120, 25).expect("paged search");
    assert_eq!(last.total, 130);
    assert_eq!(last.items.len(), 10);
    assert_eq!(last.items[0].cite_key.as_str(), "p120");
    lit.close();
}

#[test]
fn managed_bibliographies_preserve_scientific_math_and_literal_braces() {
    let root = tempfile::tempdir().expect("workspace");
    let (_, lit, _) = start(root.path());
    let mut paper = imported_paper("math", "10.1234/math");
    paper.title = r"Bounds for $\alpha_{n}$ in set {N".into();
    paper.abstract_text = Some(r"Given $\left\{x\mid x>0\right\}$, use C:\example.".into());
    lit.import_metadata(paper.clone(), Vec::new())
        .expect("import");
    let saved = lit.paper(&paper.cite_key).expect("re-indexed paper");
    assert_eq!(saved.title, paper.title);
    assert_eq!(saved.abstract_text, paper.abstract_text);
    lit.close();
}
