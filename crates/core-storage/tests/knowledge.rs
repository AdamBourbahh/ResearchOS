//! Knowledge-graph behaviour of `Index`: resolution, backlinks, unlinked mentions,
//! completion, graph, note writes/creation, `.bib` indexing and schema upgrades.

use std::fs;
use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use core_domain::{
    CompletionKind, CompletionQuery, GraphData, GraphNodeKind, GraphScope, LinkKind, NoteCreate,
    NoteId, NoteWrite, SearchKind, SearchQuery,
};
use core_storage::{Index, StorageError};
use rusqlite::Connection;

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
    fs::write(p, text).expect("write");
}

fn workspace(files: &[(&str, &str)]) -> (tempfile::TempDir, Index) {
    let dir = tempfile::tempdir().expect("tmp");
    for (rel, text) in files {
        write(dir.path(), rel, text);
    }
    let idx = Index::open(dir.path()).expect("open");
    idx.full_scan(&mut |_, _| {}).expect("scan");
    (dir, idx)
}

fn nid(s: &str) -> NoteId {
    s.parse().expect("note id")
}

fn resolved(idx: &Index, t: &str) -> Option<String> {
    idx.resolve(t).expect("resolve").map(|id| id.to_string())
}

// ---------------------------------------------------------------------------------------
// resolve
// ---------------------------------------------------------------------------------------

#[test]
fn resolve_by_id_stem_title_alias_case_insensitively() {
    let (_d, idx) = workspace(&[
        ("notes/alpha.md", "# Alpha Title\n"),
        (
            "notes/gamma.md",
            "---\naliases: [Gam, \"The Gamma\"]\n---\n# Gamma\n",
        ),
        ("deep/er/Ünï.md", "# Ünï Note\n"),
    ]);
    assert_eq!(
        resolved(&idx, "notes/alpha").as_deref(),
        Some("notes/alpha")
    );
    assert_eq!(
        resolved(&idx, "NOTES/Alpha").as_deref(),
        Some("notes/alpha")
    );
    assert_eq!(
        resolved(&idx, "alpha").as_deref(),
        Some("notes/alpha"),
        "stem"
    );
    assert_eq!(
        resolved(&idx, "alpha title").as_deref(),
        Some("notes/alpha"),
        "title"
    );
    assert_eq!(
        resolved(&idx, "ALPHA TITLE").as_deref(),
        Some("notes/alpha")
    );
    assert_eq!(
        resolved(&idx, "gam").as_deref(),
        Some("notes/gamma"),
        "alias"
    );
    assert_eq!(resolved(&idx, "the gamma").as_deref(), Some("notes/gamma"));
    assert_eq!(
        resolved(&idx, "ÜNÏ").as_deref(),
        Some("deep/er/Ünï"),
        "unicode folding of case"
    );
}

#[test]
fn resolve_strips_heading_alias_and_extension() {
    let (_d, idx) = workspace(&[("notes/alpha.md", "# Alpha\n")]);
    for t in [
        "alpha#Section",
        "alpha|shown",
        "alpha#S|shown",
        "notes/alpha.md",
        " alpha ",
        "notes\\alpha",
    ] {
        assert_eq!(resolved(&idx, t).as_deref(), Some("notes/alpha"), "{t}");
    }
    for t in ["", "  ", "#only", "missing", "chart:exp|metric=x"] {
        assert_eq!(resolved(&idx, t), None, "{t:?}");
    }
}

#[test]
fn resolve_priority_and_ties() {
    let (_d, idx) = workspace(&[
        // id/stem beats title beats alias
        ("foo.md", "# Something Else\n"),
        ("notes/bar.md", "# Foo\n"),
        ("notes/baz.md", "---\naliases: [Foo]\n---\n# Baz\n"),
        // same stem twice: the shortest path wins
        ("x/same.md", "# S1\n"),
        ("y/deeper/same.md", "# S2\n"),
        // title beats alias
        ("t/one.md", "---\naliases: [Dual]\n---\n# One\n"),
        ("t/two.md", "# Dual\n"),
    ]);
    assert_eq!(resolved(&idx, "foo").as_deref(), Some("foo"));
    assert_eq!(resolved(&idx, "same").as_deref(), Some("x/same"));
    assert_eq!(
        resolved(&idx, "y/deeper/same").as_deref(),
        Some("y/deeper/same")
    );
    assert_eq!(resolved(&idx, "dual").as_deref(), Some("t/two"));
}

// ---------------------------------------------------------------------------------------
// backlinks
// ---------------------------------------------------------------------------------------

#[test]
fn backlinks_resolve_titles_aliases_and_transclusions() {
    let (_d, idx) = workspace(&[
        (
            "notes/target.md",
            "---\naliases: [Tgt]\n---\n# Target Note\nself [[Target Note]]\n",
        ),
        (
            "notes/zeta.md",
            "# Zeta\n\nintro\nsee [[target]] and [[TGT|alias]]\n",
        ),
        (
            "notes/alpha.md",
            "# Alpha\n![[notes/target#Part]]\n[@paperkey] [[nothing]]\n",
        ),
        ("notes/other.md", "# Other\n[[unrelated]]\n"),
    ]);
    let b = idx.backlinks(&nid("notes/target")).expect("backlinks");
    let view: Vec<_> = b
        .iter()
        .map(|b| (b.source.as_str(), b.source_title.as_str(), b.kind, b.line))
        .collect();
    assert_eq!(
        view,
        [
            ("notes/alpha", "Alpha", LinkKind::Transclude, 2),
            ("notes/zeta", "Zeta", LinkKind::Wikilink, 4),
            ("notes/zeta", "Zeta", LinkKind::Wikilink, 4),
        ],
        "self links and citations are not backlinks; sorted by title, then line"
    );
    assert_eq!(b[0].context, "![[notes/target#Part]]");
    assert_eq!(b[1].context, "see [[target]] and [[TGT|alias]]");
    assert!(idx.backlinks(&nid("notes/other")).expect("none").is_empty());
    assert!(idx.backlinks(&nid("unknown")).expect("unknown").is_empty());
}

#[test]
fn backlinks_follow_ambiguous_resolution() {
    let (_d, idx) = workspace(&[
        ("x/same.md", "# S1\n"),
        ("y/deeper/same.md", "# S2\n"),
        ("src.md", "# Src\n[[same]] [[y/deeper/same]]\n"),
    ]);
    let short = idx.backlinks(&nid("x/same")).expect("short");
    let deep = idx.backlinks(&nid("y/deeper/same")).expect("deep");
    assert_eq!(
        (short.len(), deep.len()),
        (1, 1),
        "[[same]] goes to the shortest path only"
    );
}

#[test]
fn backlinks_update_when_sources_change_or_vanish() {
    let (dir, idx) = workspace(&[("t.md", "# T\n"), ("s.md", "# S\n[[t]]\n")]);
    assert_eq!(idx.backlinks(&nid("t")).expect("b").len(), 1);
    write(dir.path(), "s.md", "# S\nno more links here\n");
    idx.apply_changes(&[abs(&dir, "s.md")]).expect("apply");
    assert!(idx.backlinks(&nid("t")).expect("b").is_empty());
    write(dir.path(), "s.md", "# S\n[[t]]\n");
    idx.apply_changes(&[abs(&dir, "s.md")]).expect("apply");
    assert_eq!(idx.backlinks(&nid("t")).expect("b").len(), 1);
    fs::remove_file(dir.path().join("s.md")).expect("rm");
    idx.apply_changes(&[abs(&dir, "s.md")]).expect("apply");
    assert!(idx.backlinks(&nid("t")).expect("b").is_empty());
}

/// Absolute path of `rel` the way the index sees the workspace (canonical, no `\\?\` prefix).
fn abs(dir: &tempfile::TempDir, rel: &str) -> std::path::PathBuf {
    let canon = fs::canonicalize(dir.path()).expect("canonical");
    let s = canon.to_string_lossy();
    Path::new(s.strip_prefix(r"\\?\").unwrap_or(&s)).join(rel)
}
// ---------------------------------------------------------------------------------------
// unlinked mentions
// ---------------------------------------------------------------------------------------

#[test]
fn unlinked_mentions_skip_linked_self_code_frontmatter_and_partial_words() {
    let (_d, idx) = workspace(&[
        (
            "ml/attention.md",
            "---\naliases: [Attn Mechanism]\n---\n# Attention Mechanism\nAttention mechanism is defined here.\n",
        ),
        (
            "a/mentions.md",
            "# Mentions\nWe study the attention mechanism today.\nTotally unrelated line.\nAnd Attn Mechanism again, plus `attention mechanism` in a code span.\n```\nattention mechanism in code\n```\nattention mechanisms (plural) are not exact\n",
        ),
        (
            "b/linked.md",
            "# Linked\nThis note links [[attention]] and also says attention mechanism in prose.\n",
        ),
        (
            "c/frontmatter.md",
            "---\ntitle: attention mechanism\n---\nnothing here\n",
        ),
        ("d/none.md", "# None\nsomething else entirely\n"),
    ]);
    let m = idx
        .unlinked_mentions(&nid("ml/attention"), 50)
        .expect("mentions");
    let view: Vec<_> = m
        .iter()
        .map(|m| (m.source.as_str(), m.line, m.matched.as_str()))
        .collect();
    assert_eq!(
        view,
        [
            ("a/mentions", 2, "attention mechanism"),
            ("a/mentions", 4, "Attn Mechanism")
        ]
    );
    assert_eq!(m[0].source_title, "Mentions");
    assert_eq!(m[0].context, "We study the attention mechanism today.");
    assert!(
        m.iter()
            .all(|m| m.source.as_str() != "ml/attention" && m.source.as_str() != "b/linked"),
        "no self, no already-linking notes"
    );
}

#[test]
fn unlinked_mentions_limit_and_unknown_note() {
    let mut files: Vec<(String, String)> = vec![("target.md".into(), "# Quantum Widget\n".into())];
    for i in 0..10 {
        files.push((
            format!("n{i}.md"),
            format!("# N{i}\nthe quantum widget number {i}\n"),
        ));
    }
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let (_d, idx) = workspace(&refs);
    assert_eq!(
        idx.unlinked_mentions(&nid("target"), 4).expect("m").len(),
        4
    );
    assert_eq!(
        idx.unlinked_mentions(&nid("target"), 100).expect("m").len(),
        10
    );
    assert!(
        idx.unlinked_mentions(&nid("target"), 0)
            .expect("m")
            .is_empty()
    );
    assert!(matches!(
        idx.unlinked_mentions(&nid("nope"), 5),
        Err(StorageError::NotFound(_))
    ));
}

#[test]
fn unlinked_mentions_ignore_too_short_names() {
    let (_d, idx) = workspace(&[("ab.md", "# Ab\n"), ("other.md", "# Other\nab ab ab\n")]);
    assert!(idx.unlinked_mentions(&nid("ab"), 10).expect("m").is_empty());
}

// ---------------------------------------------------------------------------------------
// completion
// ---------------------------------------------------------------------------------------

fn complete(
    idx: &Index,
    kind: CompletionKind,
    prefix: &str,
    limit: u32,
) -> Vec<core_domain::CompletionItem> {
    idx.complete(&CompletionQuery {
        kind,
        prefix: prefix.into(),
        limit,
    })
    .expect("complete")
}

#[test]
fn note_completion_fuzzy_aliases_and_insert_targets() {
    let (_d, idx) = workspace(&[
        (
            "ml/attention.md",
            "---\naliases: [Self-Attn]\n---\n# Attention Is All You Need\n",
        ),
        ("ml/resnet.md", "# Residual Networks\n"),
        ("a/dup.md", "# Duplicate Title\n"),
        ("b/dup2.md", "# Duplicate Title\n"),
        ("c/odd.md", "# Odd | Title [x]\n"),
    ]);
    let items = complete(&idx, CompletionKind::Note, "attn", 10);
    assert_eq!(items[0].label, "Attention Is All You Need");
    assert_eq!(items[0].detail.as_deref(), Some("ml/attention.md"));
    assert_eq!(
        items[0].insert, "Attention Is All You Need",
        "unique title is the target"
    );
    assert!((items[0].score - 1.0).abs() < f32::EPSILON);
    assert!(items.iter().all(|i| i.kind == CompletionKind::Note));

    let by_alias = complete(&idx, CompletionKind::Note, "self-at", 10);
    assert_eq!(by_alias[0].label, "Attention Is All You Need");

    let by_id = complete(&idx, CompletionKind::Note, "ml/res", 10);
    assert_eq!(by_id[0].label, "Residual Networks");

    let dup = complete(&idx, CompletionKind::Note, "duplicate", 10);
    let inserts: Vec<_> = dup.iter().map(|i| i.insert.as_str()).collect();
    assert_eq!(
        inserts,
        ["a/dup", "b/dup2"],
        "ambiguous titles insert the id"
    );

    let odd = complete(&idx, CompletionKind::Note, "odd", 10);
    assert_eq!(
        odd[0].insert, "c/odd",
        "titles with link syntax insert the id"
    );

    assert!(complete(&idx, CompletionKind::Note, "zzzzqq", 10).is_empty());
    assert_eq!(complete(&idx, CompletionKind::Note, "e", 2).len(), 2);
}

#[test]
fn note_completion_empty_prefix_lists_recent_first() {
    let dir = tempfile::tempdir().expect("tmp");
    for name in ["first", "second", "third"] {
        write(dir.path(), &format!("{name}.md"), &format!("# {name}\n"));
        sleep(Duration::from_millis(30));
    }
    let idx = Index::open(dir.path()).expect("open");
    idx.full_scan(&mut |_, _| {}).expect("scan");
    let items = complete(&idx, CompletionKind::Note, "  ", 2);
    let labels: Vec<_> = items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, ["third", "second"]);
    assert!(items[0].score > items[1].score);
}

const BIB: &str = r#"
@article{vaswani2017attention,
  title = {Attention Is All You Need},
  author = {Vaswani, Ashish and Shazeer, Noam and Parmar, Niki},
  journal = {NeurIPS}, year = {2017},
  abstract = {The dominant sequence transduction models are based on recurrent networks.}
}
@inproceedings{he2016deep,
  title = {Deep Residual Learning for Image Recognition},
  author = {He, Kaiming and Zhang, Xiangyu},
  booktitle = {CVPR}, year = 2016
}
@misc{lone, title = {Solo Work}, author = {Wu, Ye}}
"#;

#[test]
fn paper_completion_by_key_title_and_author() {
    let (_d, idx) = workspace(&[("refs.bib", BIB)]);
    let by_key = complete(&idx, CompletionKind::Paper, "vasw", 10);
    assert_eq!(by_key[0].insert, "vaswani2017attention");
    assert_eq!(by_key[0].label, "Vaswani et al. (2017)");
    assert_eq!(
        by_key[0].detail.as_deref(),
        Some("Attention Is All You Need")
    );
    assert_eq!(by_key[0].kind, CompletionKind::Paper);
    let by_title = complete(&idx, CompletionKind::Paper, "residual", 10);
    assert_eq!(by_title[0].insert, "he2016deep");
    let by_author = complete(&idx, CompletionKind::Paper, "wu", 10);
    assert_eq!(by_author[0].insert, "lone");
    let all = complete(&idx, CompletionKind::Paper, "", 10);
    assert_eq!(all.len(), 3);
    assert_eq!(complete(&idx, CompletionKind::Paper, "", 2).len(), 2);
    assert!(complete(&idx, CompletionKind::Paper, "qqqqzz", 10).is_empty());
}

// ---------------------------------------------------------------------------------------
// graph
// ---------------------------------------------------------------------------------------

fn graph_ws() -> (tempfile::TempDir, Index) {
    workspace(&[
        (
            "a.md",
            "# A\n[[b]] [[B]] ![[b]] [[ghost]] [@vaswani2017attention] [@unknownkey] ![[chart:exp|metric=loss]]\n",
        ),
        ("b.md", "# B\n[[c]] [[a]]\n"),
        ("c.md", "# C\n[[d]]\n"),
        ("d.md", "# D\n[[e]]\n"),
        ("e.md", "# E\n[[Ghost]]\n"),
        ("lonely.md", "# Lonely\n"),
        ("refs.bib", BIB),
    ])
}

#[test]
fn global_graph_has_notes_papers_missing_and_deduped_edges() {
    let (_d, idx) = graph_ws();
    let g = idx.graph(&GraphScope::Global).expect("graph");
    assert!(!g.truncated);
    let kind_of = |id: &str| g.nodes.iter().find(|n| n.id == id).map(|n| n.kind);
    for note in ["a", "b", "c", "d", "e", "lonely"] {
        assert_eq!(kind_of(note), Some(GraphNodeKind::Note), "{note}");
    }
    assert_eq!(kind_of("@vaswani2017attention"), Some(GraphNodeKind::Paper));
    assert_eq!(
        kind_of("@unknownkey"),
        None,
        "unknown cite keys make no node"
    );
    assert_eq!(kind_of("@he2016deep"), None, "uncited papers make no node");
    assert_eq!(
        kind_of("ghost"),
        Some(GraphNodeKind::Missing),
        "ghost / Ghost are one node"
    );
    assert!(
        g.nodes.iter().all(|n| !n.id.contains("chart:")),
        "typed embeds are not missing notes"
    );
    let paper = g
        .nodes
        .iter()
        .find(|n| n.id == "@vaswani2017attention")
        .expect("paper");
    assert_eq!(paper.title, "Vaswani et al. (2017)");
    assert_eq!(g.nodes.len(), 8);

    let idx_of = |id: &str| g.nodes.iter().position(|n| n.id == id).expect("node") as u32;
    let edge = |s: &str, t: &str, k: LinkKind| {
        g.edges
            .iter()
            .filter(|e| (e.source, e.target, e.kind) == (idx_of(s), idx_of(t), k))
            .count()
    };
    assert_eq!(
        edge("a", "b", LinkKind::Wikilink),
        1,
        "[[b]] and [[B]] dedupe"
    );
    assert_eq!(
        edge("a", "b", LinkKind::Transclude),
        1,
        "kinds stay separate"
    );
    assert_eq!(edge("a", "@vaswani2017attention", LinkKind::Cite), 1);
    assert_eq!(edge("a", "ghost", LinkKind::Wikilink), 1);
    assert_eq!(edge("e", "ghost", LinkKind::Wikilink), 1);
    assert_eq!(edge("b", "a", LinkKind::Wikilink), 1);
    assert_eq!(g.edges.len(), 9);

    let deg = |id: &str| g.nodes.iter().find(|n| n.id == id).expect("n").degree;
    assert_eq!(deg("lonely"), 0);
    assert_eq!(deg("a"), 5);
}

#[test]
fn local_graph_depth_both_directions_and_clamp() {
    let (_d, idx) = graph_ws();
    let local = |note: &str, depth: u32| -> Vec<String> {
        let g = idx
            .graph(&GraphScope::Local {
                note: nid(note),
                depth,
            })
            .expect("local");
        let mut ids: Vec<_> = g.nodes.iter().map(|n| n.id.clone()).collect();
        ids.sort();
        for e in &g.edges {
            assert!((e.source as usize) < g.nodes.len() && (e.target as usize) < g.nodes.len());
        }
        ids
    };
    // c has b (incoming) and d (outgoing) as neighbours.
    assert_eq!(local("c", 1), ["b", "c", "d"]);
    assert_eq!(local("c", 2), ["a", "b", "c", "d", "e"]);
    assert_eq!(
        local("c", 0),
        local("c", 1),
        "depth is clamped to at least 1"
    );
    assert_eq!(local("lonely", 3), ["lonely"]);
    // depth 10 behaves like 3.
    assert_eq!(local("e", 10), local("e", 3));
    assert!(local("e", 3).contains(&"ghost".to_owned()));
    assert!(matches!(
        idx.graph(&GraphScope::Local {
            note: nid("nope"),
            depth: 1
        }),
        Err(StorageError::NotFound(_))
    ));
}

#[test]
fn graph_layout_is_deterministic_centred_and_spaced() {
    let (_d, idx) = graph_ws();
    let a = idx.graph(&GraphScope::Global).expect("graph");
    let b = idx.graph(&GraphScope::Global).expect("graph");
    assert_eq!(a, b, "same input, same positions");
    assert!(a.nodes.iter().all(|n| n.x.is_finite() && n.y.is_finite()));
    let n = a.nodes.len() as f32;
    let (mx, my) = a
        .nodes
        .iter()
        .fold((0.0, 0.0), |(x, y), n| (x + n.x, y + n.y));
    assert!(mx.abs() / n < 1.0 && my.abs() / n < 1.0, "centred on 0,0");
    let mut lens: Vec<f32> = a
        .edges
        .iter()
        .map(|e| {
            let (s, t) = (&a.nodes[e.source as usize], &a.nodes[e.target as usize]);
            ((s.x - t.x).powi(2) + (s.y - t.y).powi(2)).sqrt()
        })
        .collect();
    lens.sort_by(f32::total_cmp);
    let median = lens[lens.len() / 2];
    assert!(
        (median - 30.0).abs() < 2.0,
        "linked nodes ~30 apart, got {median}"
    );
}

#[test]
fn graph_is_capped_at_max_nodes_keeping_highest_degree() {
    let total = GraphData::MAX_NODES + 40;
    let dir = tempfile::tempdir().expect("tmp");
    let mut hub = String::from("# Hub\n");
    for i in 0..total - 1 {
        hub.push_str(&format!("[[leaf{i}]] "));
        write(dir.path(), &format!("l/leaf{i}.md"), "# leaf\n");
    }
    // A second, smaller hub so that selection by degree is observable.
    write(dir.path(), "hub.md", &hub);
    let idx = Index::open(dir.path()).expect("open");
    idx.full_scan(&mut |_, _| {}).expect("scan");
    let g = idx.graph(&GraphScope::Global).expect("graph");
    assert!(g.truncated);
    assert_eq!(g.nodes.len(), GraphData::MAX_NODES);
    assert!(
        g.nodes.iter().any(|n| n.id == "hub"),
        "highest degree survives"
    );
    assert_eq!(
        g.edges.len(),
        GraphData::MAX_NODES - 1,
        "only edges between kept nodes"
    );
    let hub_node = g.nodes.iter().find(|n| n.id == "hub").expect("hub");
    assert_eq!(hub_node.degree as usize, GraphData::MAX_NODES - 1);
    let small = idx
        .graph(&GraphScope::Local {
            note: nid("hub"),
            depth: 1,
        })
        .expect("local");
    assert!(small.truncated && small.nodes.iter().any(|n| n.id == "hub"));
}

// ---------------------------------------------------------------------------------------
// write_note / create_note
// ---------------------------------------------------------------------------------------

fn mtime_of(path: &Path) -> i64 {
    let m = fs::metadata(path).expect("meta").modified().expect("mtime");
    i64::try_from(
        m.duration_since(std::time::UNIX_EPOCH)
            .expect("epoch")
            .as_millis(),
    )
    .expect("fits")
}

fn write_req(id: &str, text: &str, base: Option<i64>) -> NoteWrite {
    NoteWrite {
        id: nid(id),
        text: text.into(),
        base_mtime: base,
    }
}

#[test]
fn write_note_saves_atomically_and_indexes_immediately() {
    let (dir, idx) = workspace(&[("n/a.md", "# Old\n"), ("n/b.md", "# B\n")]);
    let file = dir.path().join("n/a.md");
    let base = mtime_of(&file);
    let saved = idx
        .write_note(&write_req(
            "n/a",
            "---\ntitle: New Title\n---\nlinks to [[b]] and quantumfoo\n",
            Some(base),
        ))
        .expect("save");
    assert_eq!(saved.title, "New Title");
    assert_eq!(saved.mtime, mtime_of(&file));
    assert!(
        fs::read_to_string(&file)
            .expect("read")
            .contains("quantumfoo")
    );
    // Indexed right away: title, links, full text.
    assert_eq!(idx.list_notes().expect("list")[0].title, "New Title");
    assert_eq!(idx.backlinks(&nid("n/b")).expect("bl").len(), 1);
    let hits = idx.search(&SearchQuery::new("quantumfoo")).expect("search");
    assert_eq!(hits[0].ref_id, "n/a");

    // The watcher's later event for the same file is a no-op.
    let stats = idx.apply_changes(&[abs(&dir, "n/a.md")]).expect("apply");
    assert_eq!(stats.indexed, 0);

    // No temp files left behind.
    let names: Vec<_> = fs::read_dir(dir.path().join("n"))
        .expect("ls")
        .map(|e| e.expect("e").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
}

#[test]
fn write_note_detects_conflicts_and_unknown_ids() {
    let (dir, idx) = workspace(&[("a.md", "# A\n")]);
    let file = dir.path().join("a.md");
    let base = mtime_of(&file);

    // External edit after the editor loaded the note.
    sleep(Duration::from_millis(20));
    fs::write(&file, "# A edited elsewhere\n").expect("external");
    let err = idx
        .write_note(&write_req("a", "mine", Some(base)))
        .expect_err("conflict");
    assert!(matches!(err, StorageError::Conflict(_)), "{err}");
    assert_eq!(
        fs::read_to_string(&file).expect("read"),
        "# A edited elsewhere\n",
        "file untouched"
    );

    // Right base works, `None` overwrites unconditionally.
    let now = mtime_of(&file);
    idx.write_note(&write_req("a", "# Mine\n", Some(now)))
        .expect("ok");
    idx.write_note(&write_req("a", "# Forced\n", None))
        .expect("unconditional");
    assert_eq!(idx.list_notes().expect("list")[0].title, "Forced");

    assert!(matches!(
        idx.write_note(&write_req("missing", "x", None)),
        Err(StorageError::NotFound(_))
    ));

    // File deleted behind our back: a based save conflicts, an unconditional one recreates it.
    fs::remove_file(&file).expect("rm");
    assert!(matches!(
        idx.write_note(&write_req("a", "x", Some(now))),
        Err(StorageError::Conflict(_))
    ));
    idx.write_note(&write_req("a", "# Back\n", None))
        .expect("recreate");
    assert_eq!(fs::read_to_string(&file).expect("read"), "# Back\n");
}

#[test]
fn write_note_reindexes_even_when_size_and_mtime_collide() {
    let (_d, idx) = workspace(&[("a.md", "# Aaaa\n")]);
    for title in ["Bbbb", "Cccc", "Dddd"] {
        idx.write_note(&write_req("a", &format!("# {title}\n"), None))
            .expect("save");
        assert_eq!(idx.list_notes().expect("list")[0].title, title);
    }
}

#[test]
fn create_note_names_collisions_and_content() {
    let (dir, idx) = workspace(&[]);
    let c = idx
        .create_note(&NoteCreate {
            title: "  Héllo   Wörld: Ñandú!  ".into(),
            folder: None,
        })
        .expect("create");
    assert_eq!(c.id.as_str(), "notes/hello-world-nandu");
    assert_eq!(c.path, "notes/hello-world-nandu.md");
    assert_eq!(c.title, "Héllo Wörld: Ñandú!");
    assert_eq!(c.text, "# Héllo Wörld: Ñandú!\n\n");
    assert!(dir.path().join("notes/hello-world-nandu.md").exists());

    let again = idx
        .create_note(&NoteCreate {
            title: "hello world nandu".into(),
            folder: None,
        })
        .expect("2");
    assert_eq!(again.id.as_str(), "notes/hello-world-nandu-2");
    let third = idx
        .create_note(&NoteCreate {
            title: "Hello World Nandu".into(),
            folder: None,
        })
        .expect("3");
    assert_eq!(third.id.as_str(), "notes/hello-world-nandu-3");

    // Indexed immediately.
    assert_eq!(idx.stats().expect("stats").notes, 3);
    assert_eq!(
        resolved(&idx, "Héllo Wörld: Ñandú!").as_deref(),
        Some("notes/hello-world-nandu")
    );

    let nested = idx
        .create_note(&NoteCreate {
            title: "日本語 ノート".into(),
            folder: Some("ideas/ml".into()),
        })
        .expect("nested");
    assert_eq!(nested.id.as_str(), "ideas/ml/日本語-ノート");
    assert!(dir.path().join("ideas/ml").is_dir());

    let long = idx
        .create_note(&NoteCreate {
            title: "x".repeat(300),
            folder: None,
        })
        .expect("long");
    assert_eq!(long.id.as_str().len(), "notes/".len() + 80);
}

#[test]
fn create_note_rejects_bad_input() {
    let (dir, idx) = workspace(&[]);
    let bad = |title: &str, folder: Option<&str>| {
        idx.create_note(&NoteCreate {
            title: title.into(),
            folder: folder.map(str::to_owned),
        })
    };
    assert!(matches!(bad("   ", None), Err(StorageError::Invalid(_))));
    for folder in ["../escape", "a/../../b", "C:/abs", ".hidden", "with space"] {
        assert!(
            matches!(bad("T", Some(folder)), Err(StorageError::Invalid(_))),
            "{folder}"
        );
    }
    assert!(!dir.path().join("escape").exists());
    assert!(!dir.path().parent().expect("p").join("escape").exists());
    // Blank folder falls back to the default.
    assert_eq!(bad("T", Some("  ")).expect("ok").id.as_str(), "notes/t");
    assert_eq!(bad("???", None).expect("ok").id.as_str(), "notes/untitled");
}

#[test]
fn nested_note_folders_persist_even_when_empty_and_links_use_full_paths() {
    let (dir, idx) = workspace(&[]);
    let courses = idx.create_note_folder(None, " courses ").expect("courses");
    let english = idx
        .create_note_folder(Some(&courses), "english-c1")
        .expect("course");
    let vocab = idx
        .create_note_folder(Some(&english), "Vocabulario por temas")
        .expect("vocab");
    let exercises = idx
        .create_note_folder(Some(&english), "ejercicios")
        .expect("exercises");
    assert_eq!(vocab, "courses/english-c1/Vocabulario-por-temas");
    let note = idx
        .create_note(&NoteCreate {
            title: "Viajes".into(),
            folder: Some(vocab.clone()),
        })
        .expect("note");
    assert!(dir.path().join(&exercises).is_dir());
    assert!(
        idx.create_note_folder(Some(&english), "ejercicios")
            .is_err()
    );
    for name in ["..", ".git", "a/b", "a\\b", "LPT1", "target", "a."] {
        assert!(idx.create_note_folder(None, name).is_err(), "{name}");
    }
    let exercises_note = idx
        .create_note(&NoteCreate {
            title: "Viajes".into(),
            folder: Some(exercises.clone()),
        })
        .expect("second note with the same title");
    assert_ne!(note.id, exercises_note.id);
    assert_eq!(
        idx.resolve(&format!("{}#^vuelos|vuelos", note.id))
            .expect("resolve"),
        Some(note.id)
    );
    drop(idx);
    let reopened = Index::open(dir.path()).expect("reopen");
    let empty = reopened
        .create_note_folder(Some(&english), "gramática")
        .expect("empty folder");
    drop(reopened);
    let reopened = Index::open(dir.path()).expect("reopen");
    assert_eq!(
        reopened.note_folders().expect("folders"),
        vec![courses, english, vocab, exercises, empty]
    );
}

// ---------------------------------------------------------------------------------------
// .bib indexing
// ---------------------------------------------------------------------------------------

fn paper_hits(idx: &Index, text: &str) -> Vec<String> {
    idx.search(&SearchQuery {
        kinds: vec![SearchKind::Paper],
        ..SearchQuery::new(text)
    })
    .expect("search")
    .into_iter()
    .map(|h| h.ref_id)
    .collect()
}

fn paper_count(root: &Path) -> i64 {
    let c = Connection::open(root.join(".researchos/cache/index.db")).expect("db");
    c.query_row("SELECT count(*) FROM papers", [], |r| r.get(0))
        .expect("count")
}

#[test]
fn bib_files_are_indexed_searchable_and_tracked() {
    let (dir, idx) = workspace(&[("lit/refs.bib", BIB), ("n.md", "# N\n")]);
    assert_eq!(paper_count(dir.path()), 3);
    assert_eq!(idx.stats().expect("stats").files, 2, "bib counts as a file");
    assert_eq!(idx.stats().expect("stats").notes, 1);
    assert_eq!(paper_hits(&idx, "attention"), ["vaswani2017attention"]);
    assert_eq!(
        paper_hits(&idx, "Kaiming"),
        ["he2016deep"],
        "authors are searchable"
    );
    assert_eq!(
        paper_hits(&idx, "recurrent"),
        ["vaswani2017attention"],
        "abstract is searchable"
    );
    let hit = &idx.search(&SearchQuery::new("residual")).expect("s")[0];
    assert_eq!(
        (hit.kind, hit.title.as_str()),
        (
            SearchKind::Paper,
            "Deep Residual Learning for Image Recognition"
        )
    );

    // Rescan of an unchanged workspace does nothing.
    assert_eq!(idx.full_scan(&mut |_, _| {}).expect("scan").indexed, 0);

    // Modify: one entry removed, one added, one retitled.
    let bib = abs(&dir, "lit/refs.bib");
    write(
        dir.path(),
        "lit/refs.bib",
        "@article{vaswani2017attention, title={Attention Retitled}, year={2017}}\n@misc{brandnew, title={Fresh Paper}}\n",
    );
    let stats = idx
        .apply_changes(std::slice::from_ref(&bib))
        .expect("apply");
    assert_eq!(stats.indexed, 1);
    assert_eq!(paper_count(dir.path()), 2);
    assert_eq!(paper_hits(&idx, "retitled"), ["vaswani2017attention"]);
    assert_eq!(paper_hits(&idx, "fresh"), ["brandnew"]);
    assert!(
        paper_hits(&idx, "residual").is_empty(),
        "removed entry leaves the search index"
    );
    assert!(
        paper_hits(&idx, "recurrent").is_empty(),
        "old abstract is gone"
    );
    let keys: Vec<_> = complete(&idx, CompletionKind::Paper, "", 10)
        .into_iter()
        .map(|i| i.insert)
        .collect();
    assert_eq!(keys.len(), 2);
    assert!(keys.contains(&"brandnew".to_owned()));

    // Remove the file: papers and their search rows vanish.
    fs::remove_file(&bib).expect("rm");
    let stats = idx.apply_changes(&[bib]).expect("apply");
    assert_eq!(stats.removed, 1);
    assert_eq!(paper_count(dir.path()), 0);
    assert!(paper_hits(&idx, "retitled").is_empty());
    assert!(complete(&idx, CompletionKind::Paper, "", 10).is_empty());
}

#[test]
fn bib_removal_through_full_scan_and_pdf_paths() {
    let (dir, idx) = workspace(&[(
        "lit/refs.bib",
        "@misc{withpdf, title={With Pdf}, file={:papers/x.pdf:PDF}}\n@misc{upwards, title={Up}, file={../outside.pdf}}\n@misc{escape, title={Esc}, file={../../outside.pdf}}",
    )]);
    let c = Connection::open(dir.path().join(".researchos/cache/index.db")).expect("db");
    let pdf = |key: &str| -> Option<String> {
        c.query_row(
            "SELECT pdf_path FROM papers WHERE cite_key = ?1",
            [key],
            |r| r.get(0),
        )
        .expect("row")
    };
    assert_eq!(
        pdf("withpdf").as_deref(),
        Some("lit/papers/x.pdf"),
        "relative to the bib file"
    );
    assert_eq!(pdf("upwards").as_deref(), Some("outside.pdf"));
    assert_eq!(
        pdf("escape"),
        None,
        "paths leaving the workspace are dropped"
    );
    fs::remove_file(dir.path().join("lit/refs.bib")).expect("rm");
    let stats = idx.full_scan(&mut |_, _| {}).expect("scan");
    assert_eq!(stats.removed, 1);
    assert_eq!(paper_count(dir.path()), 0);
    assert!(paper_hits(&idx, "pdf").is_empty());
}

#[test]
fn two_bib_files_and_ignored_directories() {
    let (dir, idx) = workspace(&[
        ("a.bib", "@misc{one, title={Alpha Paper}}"),
        ("sub/b.BIB", "@misc{two, title={Beta Paper}}"),
        (".hidden/c.bib", "@misc{three, title={Hidden Paper}}"),
        ("node_modules/d.bib", "@misc{four, title={Modules Paper}}"),
    ]);
    assert_eq!(paper_count(dir.path()), 2);
    let mut keys = complete(&idx, CompletionKind::Paper, "", 10)
        .into_iter()
        .map(|i| i.insert)
        .collect::<Vec<_>>();
    keys.sort();
    assert_eq!(keys, ["one", "two"]);
    // A malformed entry does not poison the rest.
    write(
        dir.path(),
        "a.bib",
        "@misc{bad key, title={x}}\n@misc{good, title={Still Fine}}",
    );
    idx.apply_changes(&[abs(&dir, "a.bib")]).expect("apply");
    assert_eq!(paper_hits(&idx, "fine"), ["good"]);
    assert!(paper_hits(&idx, "alpha").is_empty());
}

// ---------------------------------------------------------------------------------------
// schema v2
// ---------------------------------------------------------------------------------------

#[test]
fn v1_cache_is_rebuilt_as_current_schema() {
    let dir = tempfile::tempdir().expect("tmp");
    write(dir.path(), "a.md", "# A\n[[b]] with context\n");
    write(
        dir.path(),
        "b.md",
        "---\ntags: [x]\n---\n# B\ntext #inline\n",
    );
    let cache = dir.path().join(".researchos/cache");
    fs::create_dir_all(&cache).expect("mkdir");
    {
        let c = Connection::open(cache.join("index.db")).expect("v1 db");
        c.execute_batch(
            "PRAGMA user_version = 1;
             CREATE TABLE files(path TEXT PRIMARY KEY, kind TEXT, mtime_ms INTEGER, size INTEGER, hash BLOB);
             CREATE TABLE links(src TEXT, dst TEXT, kind TEXT, line INTEGER);
             INSERT INTO files VALUES ('stale.md','note',1,1,NULL);",
        )
        .expect("v1 schema");
    }
    let idx = Index::open(dir.path()).expect("open rebuilds");
    assert_eq!(idx.stats().expect("stats").files, 0, "old rows are gone");
    let stats = idx.full_scan(&mut |_, _| {}).expect("scan");
    assert_eq!(stats.indexed, 2);

    let c = Connection::open(cache.join("index.db")).expect("db");
    let version: u32 = c
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .expect("v");
    assert_eq!(version, core_domain::SCHEMA_VERSION);
    let (dst, key, col, context): (String, String, i64, String) = c
        .query_row("SELECT dst, dst_key, col, context FROM links", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .expect("link row");
    assert_eq!(
        (dst.as_str(), key.as_str(), col, context.as_str()),
        ("b", "b", 1, "[[b]] with context")
    );
    let tags: Vec<String> = c
        .prepare("SELECT tag FROM tags ORDER BY tag")
        .expect("p")
        .query_map([], |r| r.get(0))
        .expect("q")
        .collect::<Result<_, _>>()
        .expect("rows");
    assert_eq!(tags, ["inline", "x"]);
    let keys: i64 = c
        .query_row("SELECT count(*) FROM note_keys", [], |r| r.get(0))
        .expect("n");
    assert_eq!(keys, 2, "one key per note: id, stem and title coincide");
}
