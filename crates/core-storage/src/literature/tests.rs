//! Unit tests for literature internals (extractor seam, cache documents, sidecar saves).
use std::{
    sync::{
        atomic::AtomicUsize,
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};

use core_domain::{HighlightEdit, PdfStatus, Rect, SearchKind, SearchQuery};
use lopdf::{
    Document, Object, Stream,
    content::{Content, Operation},
    dictionary,
};

use super::*;

fn page_stream(text: &str) -> Vec<u8> {
    Content {
        operations: vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 16.into()]),
            Operation::new("Td", vec![50.into(), 650.into()]),
            Operation::new("Tj", vec![Object::string_literal(text)]),
            Operation::new("ET", vec![]),
        ],
    }
    .encode()
    .expect("content")
}

/// One-page PDF whose page content stream is `content`.
fn pdf_with_content(path: &Path, content: Vec<u8>) {
    let mut doc = Document::with_version("1.4");
    let pages = doc.new_object_id();
    let font = doc.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    let resources = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
    let contents = doc.add_object(Stream::new(dictionary! {}, content));
    let page =
        doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages, "Contents" => contents });
    doc.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => vec![Object::Reference(page)], "Count" => 1,
            "Resources" => resources, "MediaBox" => vec![0.into(), 0.into(), 600.into(), 700.into()],
        }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", catalog);
    fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    doc.save(path).expect("save PDF");
}

fn pdf_file(path: &Path, text: &str) {
    pdf_with_content(path, page_stream(text));
}

fn launch_with(
    root: &Path,
    extract: pdf::Extractor,
) -> (Arc<Index>, Arc<Literature>, Receiver<IndexEvent>) {
    let index = Arc::new(Index::open(root).expect("index"));
    index.full_scan(&mut |_, _| {}).expect("initial scan");
    let (send, events) = channel();
    let lit = Literature::launch(
        Arc::clone(&index),
        move |event| {
            let _ = send.send(event);
        },
        extract,
    )
    .expect("literature");
    lit.finish_initial_scan();
    (index, lit, events)
}

fn wait(events: &Receiver<IndexEvent>, predicate: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !predicate() {
        let event = events
            .recv_timeout(until.saturating_duration_since(Instant::now()))
            .expect("literature event before timeout");
        if let IndexEvent::Error { message } = event {
            panic!("{message}");
        }
    }
}

fn key(raw: &str) -> CiteKey {
    raw.parse().expect("cite key")
}

fn status(lit: &Literature, raw: &str) -> PdfStatus {
    lit.paper_detail(&key(raw)).expect("detail").pdf_status
}

static PANICS: AtomicUsize = AtomicUsize::new(0);

fn panicking_extractor(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
) -> std::result::Result<core_parse::pdf::ExtractedPdf, String> {
    if path.to_string_lossy().contains("boom") {
        PANICS.fetch_add(1, Ordering::SeqCst);
        panic!("injected extractor panic");
    }
    pdf::extract_text(path, cancelled)
}

#[test]
fn extraction_panic_is_recorded_as_failed_and_never_retried() {
    let root = tempfile::tempdir().expect("workspace");
    fs::write(
        root.path().join("refs.bib"),
        "@misc{boom, title={Boom}, file={papers/boom.pdf}}\n@misc{fine, title={Fine}, file={papers/fine.pdf}}\n",
    )
    .expect("bib");
    pdf_file(&root.path().join("papers/boom.pdf"), "Exploding words");
    pdf_file(&root.path().join("papers/fine.pdf"), "Ordinary words");
    let (_, lit, events) = launch_with(root.path(), panicking_extractor);
    wait(&events, || {
        status(&lit, "boom") != PdfStatus::Pending && status(&lit, "fine") == PdfStatus::Indexed
    });
    let detail = lit.paper_detail(&key("boom")).expect("detail");
    assert_eq!(detail.pdf_status, PdfStatus::Failed);
    assert!(
        detail
            .pdf_message
            .as_deref()
            .is_some_and(|m| m.contains("injected extractor panic")),
        "{:?}",
        detail.pdf_message
    );
    // The worker survived: a later change to another PDF is still indexed, and the
    // crashing file (same stamp) is not extracted again.
    pdf_file(
        &root.path().join("papers/fine.pdf"),
        "Replacement vocabulary",
    );
    lit.request_scan();
    wait(&events, || {
        lit.pdf_find(&key("fine"), "vocabulary")
            .is_ok_and(|m| !m.is_empty())
    });
    assert_eq!(PANICS.load(Ordering::SeqCst), 1);
    lit.close();
}

static UNEXPECTED: AtomicUsize = AtomicUsize::new(0);

fn counting_extractor(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
) -> std::result::Result<core_parse::pdf::ExtractedPdf, String> {
    UNEXPECTED.fetch_add(1, Ordering::SeqCst);
    pdf::extract_text(path, cancelled)
}

#[test]
fn attempt_left_by_a_crashed_process_is_marked_failed_without_retrying() {
    let root = tempfile::tempdir().expect("workspace");
    fs::write(
        root.path().join("refs.bib"),
        "@misc{crash, title={Crash}, file={papers/crash.pdf}}\n",
    )
    .expect("bib");
    let file = root.path().join("papers/crash.pdf");
    pdf_file(&file, "Never extracted");
    {
        // A previous process wrote the marker for this exact file, then died.
        let index = Index::open(root.path()).expect("index");
        index.full_scan(&mut |_, _| {}).expect("scan");
        let stamp = pdf::Stamp::read(fs::metadata(&file).expect("meta")).expect("stamp");
        index
            .writer
            .lock()
            .execute(
                "INSERT INTO pdf_index(cite_key, path, size, mtime_ns, fingerprint, status)
                 VALUES('crash', 'papers/crash.pdf', ?1, ?2, 'digest', 'attempting')",
                rusqlite::params![stamp.size as i64, stamp.modified],
            )
            .expect("marker");
    }
    let (_, lit, events) = launch_with(root.path(), counting_extractor);
    assert_eq!(status(&lit, "crash"), PdfStatus::Pending);
    wait(&events, || status(&lit, "crash") == PdfStatus::Failed);
    let message = lit
        .paper_detail(&key("crash"))
        .expect("detail")
        .pdf_message
        .expect("message");
    assert!(message.contains("did not finish"), "{message}");
    assert_eq!(UNEXPECTED.load(Ordering::SeqCst), 0);
    lit.close();
}

#[test]
fn deeply_nested_pdf_content_does_not_crash_the_process() {
    let root = tempfile::tempdir().expect("workspace");
    fs::write(
        root.path().join("refs.bib"),
        "@misc{deep, title={Deep}, file={papers/deep.pdf}}\n",
    )
    .expect("bib");
    let depth = 200_000;
    let mut content = Vec::with_capacity(depth * 4 + 16);
    for _ in 0..depth {
        content.extend_from_slice(b"[<<");
    }
    for _ in 0..depth {
        content.extend_from_slice(b">>]");
    }
    content.extend_from_slice(b" pop");
    pdf_with_content(&root.path().join("papers/deep.pdf"), content);
    let (_, lit, events) = launch_with(root.path(), pdf::extract_text);
    wait(&events, || status(&lit, "deep") != PdfStatus::Pending);
    assert!(matches!(
        status(&lit, "deep"),
        PdfStatus::Failed | PdfStatus::NoText
    ));
    lit.close();
}

#[test]
fn bib_edit_leaves_pdf_text_documents_untouched_and_pdf_text_finds_the_paper() {
    let root = tempfile::tempdir().expect("workspace");
    let bib = root.path().join("refs.bib");
    let entries = |first: &str| {
        (0..3)
            .map(|n| {
                let title = if n == 0 {
                    first.to_owned()
                } else {
                    format!("Paper {n}")
                };
                format!("@misc{{p{n}, title={{{title}}}, file={{papers/p{n}.pdf}}}}\n")
            })
            .collect::<String>()
    };
    fs::write(&bib, entries("Paper 0")).expect("bib");
    for n in 0..3 {
        pdf_file(
            &root.path().join(format!("papers/p{n}.pdf")),
            &format!("Body text zygomorphic{n} chromatography"),
        );
    }
    let (index, lit, events) = launch_with(root.path(), pdf::extract_text);
    wait(&events, || {
        (0..3).all(|n| status(&lit, &format!("p{n}")) == PdfStatus::Indexed)
    });
    let pdf_rows = || -> Vec<(String, i64)> {
        let reader = index.reader.lock();
        let mut statement = reader
            .prepare("SELECT ref_id, id FROM search_docs WHERE ref_id GLOB '*#pdf' ORDER BY ref_id")
            .expect("query");
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("rows")
            .collect::<rusqlite::Result<_>>()
            .expect("collect")
    };
    let before = pdf_rows();
    assert_eq!(before.len(), 3);
    index
        .writer
        .lock()
        .execute_batch(
            "CREATE TEMP TABLE doc_writes(ref_id TEXT);
             CREATE TEMP TRIGGER log_ins AFTER INSERT ON main.search_docs
               BEGIN INSERT INTO doc_writes VALUES(new.ref_id); END;
             CREATE TEMP TRIGGER log_upd AFTER UPDATE ON main.search_docs
               BEGIN INSERT INTO doc_writes VALUES(new.ref_id); END;
             CREATE TEMP TRIGGER log_del AFTER DELETE ON main.search_docs
               BEGIN INSERT INTO doc_writes VALUES(old.ref_id); END;",
        )
        .expect("write log");
    fs::write(&bib, entries("Renamed first paper")).expect("edit one entry");
    index
        .apply_changes(std::slice::from_ref(&bib))
        .expect("re-index bib");
    let writes: Vec<String> = {
        let writer = index.writer.lock();
        let mut statement = writer
            .prepare("SELECT ref_id FROM temp.doc_writes")
            .expect("log");
        statement
            .query_map([], |row| row.get(0))
            .expect("rows")
            .collect::<rusqlite::Result<_>>()
            .expect("collect")
    };
    assert_eq!(writes, ["p0"]);
    assert_eq!(pdf_rows(), before);

    let page = lit.list("zygomorphic1", 0, 10).expect("library search");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].cite_key.as_str(), "p1");
    let both = lit.list("chromatography", 0, 10).expect("library search");
    assert_eq!(both.total, 3);
    let hits = index
        .search(&SearchQuery {
            text: "zygomorphic2".into(),
            limit: 10,
            kinds: vec![SearchKind::Paper],
        })
        .expect("palette");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].ref_id, "p2");
    assert_eq!(hits[0].title, "Paper 2");
    assert!(
        hits[0]
            .snippet
            .as_deref()
            .is_some_and(|s| s.contains("zygomorphic2"))
    );
    // Deleted papers drop their PDF text document with them (FK cascade + trigger); a
    // removed PDF link drops it at the next reconciliation.
    fs::write(&bib, "@misc{p0, title={Renamed first paper}}\n").expect("unlink");
    index
        .apply_changes(std::slice::from_ref(&bib))
        .expect("re-index");
    let left: Vec<String> = pdf_rows().into_iter().map(|(id, _)| id).collect();
    assert_eq!(left, ["p0#pdf"]);
    lit.request_scan();
    wait(&events, || pdf_rows().is_empty());
    lit.close();
}

#[test]
fn highlight_validation_uses_the_indexed_fingerprint_and_page_count() {
    let root = tempfile::tempdir().expect("workspace");
    fs::write(
        root.path().join("refs.bib"),
        "@misc{hl, title={HL}, file={papers/hl.pdf}}\n",
    )
    .expect("bib");
    let file = root.path().join("papers/hl.pdf");
    pdf_file(&file, "Highlightable sentence");
    let (index, lit, events) = launch_with(root.path(), pdf::extract_text);
    let paper = key("hl");
    wait(&events, || status(&lit, "hl") == PdfStatus::Indexed);
    let pages: Option<u32> = index
        .reader
        .lock()
        .query_row("SELECT pages FROM pdf_index WHERE cite_key='hl'", [], |r| {
            r.get(0)
        })
        .expect("page count");
    assert_eq!(pages, Some(1));
    let real = lit.pdf_open(&paper).expect("open").fingerprint;
    // Prove the stored value is used: no re-hash while the stamp is unchanged.
    index
        .writer
        .lock()
        .execute(
            "UPDATE pdf_index SET fingerprint='stored-digest' WHERE cite_key='hl'",
            [],
        )
        .expect("tamper");
    let add = |fingerprint: &str, page: u32| HighlightEdit::Add {
        fingerprint: fingerprint.into(),
        page,
        rects: vec![Rect {
            x: 0.1,
            y: 0.1,
            w: 0.2,
            h: 0.1,
        }],
        text: "Highlightable".into(),
    };
    let revision = || lit.highlights(&paper).expect("highlights").revision;
    assert!(matches!(
        lit.edit_highlight(&paper, &revision(), add(&real, 1)),
        Err(StorageError::Conflict(_))
    ));
    assert!(matches!(
        lit.edit_highlight(&paper, &revision(), add("stored-digest", 2)),
        Err(StorageError::Invalid(_))
    ));
    lit.edit_highlight(&paper, &revision(), add("stored-digest", 1))
        .expect("validated against the index");
    // A changed file is not covered by the index entry: it is hashed again.
    pdf_file(&file, "Rewritten highlightable sentence, longer");
    let fresh = lit.pdf_open(&paper).expect("reopen").fingerprint;
    assert_ne!(fresh, real);
    lit.edit_highlight(&paper, &revision(), add(&fresh, 1))
        .expect("re-hashed after the stamp changed");
    lit.close();
}

#[test]
fn managed_bib_passes_provider_tex_through_and_escapes_only_hazards() {
    let mut paper = Paper {
        cite_key: key("tex"),
        title: r#"Schr\"odinger bridges for {BERT}"#.into(),
        authors: Vec::new(),
        year: None,
        venue: None,
        doi: None,
        arxiv_id: Some("2401.00001".into()),
        pdf_path: None,
        abstract_text: Some(r"Uses \emph{fast} $\mathcal{O}(n)$ on C:\data".into()),
        tags: Vec::new(),
        added: 0,
    };
    let bib = managed_bib(&paper);
    assert!(
        bib.contains(r#"title = {Schr\"odinger bridges for {BERT}},"#),
        "{bib}"
    );
    assert!(
        bib.contains(r"\emph{fast} $\mathcal{O}(n)$ on C:\textbackslash{}data"),
        "{bib}"
    );
    let parsed = core_parse::parse_bibtex(&bib).entries.remove(0);
    assert_eq!(parsed.title, "Schrödinger bridges for BERT");
    assert_eq!(
        parsed.abstract_text.as_deref(),
        Some(r"Uses fast $\mathcal{O}(n)$ on C:\data")
    );
    paper.title = r"Unbalanced {set and trailing \".into();
    let bib = managed_bib(&paper);
    assert!(
        bib.contains(r"title = {Unbalanced \{set and trailing \textbackslash{}},"),
        "{bib}"
    );
    assert_eq!(
        core_parse::parse_bibtex(&bib).entries[0].title,
        r"Unbalanced {set and trailing \"
    );
    assert!(tex_balanced(r"a \{ {b} \}"));
    assert!(!tex_balanced("} {"));
}

#[test]
fn bibtex_import_rebases_file_links_and_rejects_case_variant_keys() {
    let parent = tempfile::tempdir().expect("parent");
    let root = parent.path().join("ws");
    let external = parent.path().join("downloads");
    fs::create_dir_all(&root).expect("workspace");
    pdf_file(&root.join("papers/inside.pdf"), "Inside");
    // Decoy where the naive copy would resolve `pdfs/outside.pdf`.
    pdf_file(&root.join("library/pdfs/outside.pdf"), "Wrong file");
    fs::create_dir_all(&external).expect("external");
    let picked = external.join("refs.bib");
    fs::write(
        &picked,
        "@misc{Inside2024, title={In}, file={../ws/papers/inside.pdf}}\n@misc{Outside2024, title={Out}, file={pdfs/outside.pdf}}\n",
    )
    .expect("bib");
    let (_, lit, _) = launch_with(&root, pdf::extract_text);
    lit.import_metadata(
        Paper {
            cite_key: key("Smith2020"),
            title: "Existing".into(),
            authors: Vec::new(),
            year: None,
            venue: None,
            doi: None,
            arxiv_id: None,
            pdf_path: None,
            abstract_text: None,
            tags: Vec::new(),
            added: 0,
        },
        Vec::new(),
    )
    .expect("existing paper");
    let imported = lit.import_bibtex(&picked).expect("import");
    assert_eq!(imported.papers.len(), 2);
    let inside = lit.paper_detail(&key("Inside2024")).expect("inside");
    assert_eq!(inside.paper.pdf_path.as_deref(), Some("papers/inside.pdf"));
    let outside = lit.paper_detail(&key("Outside2024")).expect("outside");
    assert_eq!(outside.paper.pdf_path, None);
    assert_eq!(outside.pdf_status, PdfStatus::Missing);

    let variant = external.join("variant.bib");
    fs::write(&variant, "@misc{smith2020, title={Other}}\n").expect("variant");
    assert!(matches!(
        lit.import_bibtex(&variant),
        Err(StorageError::Conflict(_))
    ));
    lit.close();
}

#[test]
fn sidecar_save_detects_a_write_racing_the_final_check() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("sidecar.json");
    let first = save_json(&path, &vec![1], MISSING_REVISION).expect("create");
    let raced = save_json_checked(&path, &vec![2], &first, || {
        fs::write(&path, b"[\n  9,\n  9,\n  9\n]\n").expect("external write");
    });
    assert!(matches!(raced, Err(StorageError::Conflict(_))));
    assert_eq!(fs::read(&path).expect("kept"), b"[\n  9,\n  9,\n  9\n]\n");
    let (current, value): (String, Vec<u32>) = read_json(&path).expect("read");
    assert_eq!(value, [9, 9, 9]);
    save_json(&path, &vec![3], &current).expect("save after reload");
    assert!(save_json(&path, &vec![4], &current).is_err());
}
