//! Library-wide knowledge: search, link resolution, backlinks, completion and the graph
//! across the workspaces of a library.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use core_domain::{
    CompletionKind, CompletionQuery, GraphNodeKind, NoteId, SearchKind, SearchQuery, WorkspaceId,
};
use core_storage::Index;
use core_storage::library_index::{
    self, LibraryIndexes, Local, Peer, PeerSpec, backlinks, complete, labels, locate, search,
};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
    fs::write(p, text).expect("write");
}

fn index(root: &Path, files: &[(&str, &str)]) -> Index {
    for (rel, text) in files {
        write(root, rel, text);
    }
    let idx = Index::open(root).expect("open");
    idx.full_scan(&mut |_, _| {}).expect("scan");
    idx
}

fn wid(s: &str) -> WorkspaceId {
    s.parse().expect("workspace id")
}

fn nid(s: &str) -> NoteId {
    s.parse().expect("note id")
}

struct Library {
    dir: tempfile::TempDir,
    algebra: Index,
    peers: Vec<Peer>,
}

impl Library {
    fn local(&self) -> Local<'_> {
        Local {
            index: &self.algebra,
            labels: labels("Algebra", Some("Algebra")),
        }
    }
}

/// Open workspace "Algebra"; peers "Physics" (subject) and "Thesis" (no subject).
fn library() -> Library {
    let dir = tempfile::tempdir().expect("tmp");
    let algebra = index(
        &dir.path().join("Algebra"),
        &[
            (
                "notes/vectors.md",
                "# Vectors\nLinear maps and [[Physics:Waves]]. See [[Momentum]].\n",
            ),
            ("notes/eigen.md", "# Eigenvalues\nSpectral theorem.\n"),
            ("notes/shared.md", "# Shared\nalgebra copy\n"),
        ],
    );
    let physics = index(
        &dir.path().join("Physics"),
        &[
            (
                "notes/waves.md",
                "# Waves\nUse [[Algebra:Eigenvalues]] and [[Vectors]].\n",
            ),
            ("notes/momentum.md", "# Momentum\nConserved quantity.\n"),
            ("notes/shared.md", "# Shared\nphysics copy\n"),
        ],
    );
    let thesis = index(
        &dir.path().join("Thesis"),
        &[(
            "notes/plan.md",
            "# Plan\nSpectral eigenvalues chapter, [[Shared]].\n",
        )],
    );
    let peer = |id: &str, name: &str, subject: Option<&str>, index: Index| Peer {
        id: wid(id),
        label: subject.unwrap_or(name).to_owned(),
        labels: labels(name, subject),
        index: Arc::new(index),
    };
    Library {
        algebra,
        peers: vec![
            peer("physics-1", "Physics", Some("Physics"), physics),
            peer("thesis-2", "Thesis", None, thesis),
        ],
        dir,
    }
}

#[test]
fn search_finds_notes_of_every_workspace_with_their_workspace() {
    let lib = library();
    let hits = search(&lib.algebra, &lib.peers, &SearchQuery::new("eigenvalues")).expect("search");
    let found: Vec<(Option<&str>, &str)> = hits
        .iter()
        .map(|h| {
            (
                h.workspace.as_ref().map(WorkspaceId::as_str),
                h.ref_id.as_str(),
            )
        })
        .collect();
    assert!(found.contains(&(None, "notes/eigen")), "{found:?}");
    assert!(
        found.contains(&(Some("thesis-2"), "notes/plan")),
        "{found:?}"
    );
    assert!(
        hits.iter()
            .all(|h| h.workspace.is_none() || h.kind == SearchKind::Note)
    );

    let empty = search(&lib.algebra, &lib.peers, &SearchQuery::new("")).expect("search");
    assert!(
        empty.iter().all(|h| h.workspace.is_none()),
        "empty query lists only the open workspace"
    );
}

#[test]
fn links_resolve_locally_then_by_label_then_uniquely() {
    let lib = library();
    let at = |t: &str| {
        locate(&lib.local(), &lib.peers, t)
            .expect("locate")
            .map(|r| (r.workspace.map(|w| w.to_string()), r.id.to_string()))
    };
    assert_eq!(
        at("Shared"),
        Some((None, "notes/shared".into())),
        "own workspace first"
    );
    assert_eq!(
        at("Physics:Waves#Intro|w"),
        Some((Some("physics-1".into()), "notes/waves".into()))
    );
    assert_eq!(
        at("physics: shared"),
        Some((Some("physics-1".into()), "notes/shared".into()))
    );
    assert_eq!(
        at("Algebra:Eigenvalues"),
        Some((None, "notes/eigen".into()))
    );
    assert_eq!(
        at("Momentum"),
        Some((Some("physics-1".into()), "notes/momentum".into()))
    );
    assert_eq!(
        at("Thesis:Plan"),
        Some((Some("thesis-2".into()), "notes/plan".into()))
    );
    assert_eq!(at("Nowhere"), None);
    assert_eq!(at("Chemistry:Waves"), None);
}

#[test]
fn ambiguous_plain_links_do_not_cross_workspaces() {
    let lib = library();
    // "Shared" exists in Algebra and Physics: from Thesis it is ambiguous.
    let thesis = &lib.peers[1];
    let others = vec![lib.peers[0].clone()];
    let local = Local {
        index: &thesis.index,
        labels: thesis.labels.clone(),
    };
    let mut with_algebra = others.clone();
    with_algebra.push(Peer {
        id: wid("algebra-0"),
        label: "Algebra".into(),
        labels: labels("Algebra", Some("Algebra")),
        index: Arc::new(Index::open(&lib.dir.path().join("Algebra")).expect("open")),
    });
    assert_eq!(
        locate(&local, &with_algebra, "Shared").expect("locate"),
        None
    );
    assert!(locate(&local, &others, "Shared").expect("locate").is_some());
}

#[test]
fn backlinks_come_from_every_workspace() {
    let lib = library();
    let eigen = backlinks(&lib.local(), &lib.peers, &nid("notes/eigen")).expect("backlinks");
    let from: Vec<(Option<&str>, &str)> = eigen
        .iter()
        .map(|b| {
            (
                b.workspace.as_ref().map(WorkspaceId::as_str),
                b.source.as_str(),
            )
        })
        .collect();
    assert_eq!(from, [(Some("physics-1"), "notes/waves")]);

    let vectors = backlinks(&lib.local(), &lib.peers, &nid("notes/vectors")).expect("backlinks");
    assert_eq!(
        vectors.len(),
        1,
        "a plain [[Vectors]] in Physics means Algebra's note"
    );
    assert_eq!(
        vectors[0].workspace.as_ref().map(WorkspaceId::as_str),
        Some("physics-1")
    );

    let shared = backlinks(&lib.local(), &lib.peers, &nid("notes/shared")).expect("backlinks");
    assert!(
        shared.is_empty(),
        "Thesis's [[Shared]] is ambiguous: {shared:?}"
    );
}

#[test]
fn completion_offers_other_workspaces_as_label_links() {
    let lib = library();
    let items = complete(
        &lib.algebra,
        &lib.peers,
        &CompletionQuery {
            kind: CompletionKind::Note,
            prefix: "mom".into(),
            limit: 10,
        },
    )
    .expect("complete");
    let item = items
        .iter()
        .find(|i| i.label == "Momentum")
        .expect("momentum");
    assert_eq!(item.insert, "Physics:Momentum");
    assert_eq!(item.detail.as_deref(), Some("Physics · notes/momentum.md"));
}

#[test]
fn library_graph_joins_workspaces() {
    let lib = library();
    let g = library_index::graph(&lib.local(), &lib.peers).expect("graph");
    let node = |ws: Option<&str>, id: &str| {
        g.nodes
            .iter()
            .position(|n| n.id == id && n.workspace.as_ref().map(WorkspaceId::as_str) == ws)
            .unwrap_or_else(|| panic!("node {ws:?} {id}"))
    };
    let edge = |a: usize, b: usize| {
        g.edges
            .iter()
            .any(|e| e.source as usize == a && e.target as usize == b)
    };
    let vectors = node(None, "notes/vectors");
    let waves = node(Some("physics-1"), "notes/waves");
    assert!(edge(vectors, waves), "qualified link");
    assert!(
        edge(vectors, node(Some("physics-1"), "notes/momentum")),
        "unique plain link"
    );
    assert!(edge(waves, node(None, "notes/eigen")));
    assert!(edge(waves, vectors));
    assert!(
        g.nodes
            .iter()
            .all(|n| n.kind != GraphNodeKind::Missing || n.id == "Shared"),
        "only the ambiguous link stays missing: {:?}",
        g.nodes
            .iter()
            .filter(|n| n.kind == GraphNodeKind::Missing)
            .collect::<Vec<_>>()
    );
}

#[test]
fn library_indexes_open_on_demand_and_rescan_in_the_background() {
    let dir = tempfile::tempdir().expect("tmp");
    let root = dir.path().join("Physics");
    write(&root, "notes/waves.md", "# Waves\n");
    let indexes = LibraryIndexes::new();
    let spec = PeerSpec {
        id: wid("physics-1"),
        root: root.clone(),
        name: "Physics".into(),
        subject: Some("Physics".into()),
    };
    let peers = indexes.peers(std::slice::from_ref(&spec));
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].label, "Physics");
    indexes.wait_idle();
    assert!(peers[0].index.resolve("waves").expect("resolve").is_some());

    let again = indexes.peers(std::slice::from_ref(&spec));
    assert!(
        Arc::ptr_eq(&peers[0].index, &again[0].index),
        "kept open between queries"
    );
    assert!(indexes.peers(&[]).is_empty());
    let reopened = indexes.peers(std::slice::from_ref(&spec));
    assert!(
        !Arc::ptr_eq(&peers[0].index, &reopened[0].index),
        "closed when left out"
    );

    let not_a_folder = dir.path().join("file.txt");
    fs::write(&not_a_folder, "x").expect("write");
    let missing = PeerSpec {
        root: not_a_folder,
        ..spec
    };
    assert!(indexes.peers(&[missing]).is_empty());
}
