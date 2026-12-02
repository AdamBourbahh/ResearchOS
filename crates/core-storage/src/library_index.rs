//! Library-wide knowledge: the notes of every workspace in the library searched, linked and
//! graphed together. The open workspace keeps its live index; the other workspaces get an
//! index opened on first use (from their per-device cache) and rescanned on a background
//! thread when it is older than [`RESCAN_AFTER_MS`].
//!
//! Links between workspaces need no new syntax in the index: `[[Physics:Waves]]` is stored
//! with its raw target and resolved at query time. A plain `[[Waves]]` that resolves nowhere
//! in its own workspace points to the one other workspace that has such a note.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use core_domain::{
    Backlink, CompletionItem, CompletionKind, CompletionQuery, GraphData, NoteId, NoteRef,
    SearchHit, SearchKind, SearchQuery, WorkspaceId,
};
use parking_lot::Mutex;
use rayon::prelude::*;

use crate::graph::{GraphPart, library_graph};
use crate::note::target_key;
use crate::{Index, Result, now_ms};

/// A background rescan of another workspace starts when its last scan is older than this.
pub const RESCAN_AFTER_MS: i64 = 30_000;
/// Completion items from other workspaces rank slightly below the open workspace's.
const PEER_COMPLETION_WEIGHT: f32 = 0.9;

/// A workspace of the library other than the open one.
#[derive(Debug, Clone)]
pub struct PeerSpec {
    pub id: WorkspaceId,
    pub root: PathBuf,
    pub name: String,
    pub subject: Option<String>,
}

/// Names a link can use to point into a workspace: its subject and its name, lowercased.
pub fn labels(name: &str, subject: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(2);
    for label in subject.into_iter().chain(std::iter::once(name)) {
        let label = label.trim().to_lowercase();
        if !label.is_empty() && !out.contains(&label) {
            out.push(label);
        }
    }
    out
}

/// An open index of another workspace.
#[derive(Debug, Clone)]
pub struct Peer {
    pub id: WorkspaceId,
    /// Subject if linked, else the workspace name (prefix of `[[label:note]]` completions).
    pub label: String,
    pub labels: Vec<String>,
    pub index: Arc<Index>,
}

/// The open workspace as seen by library queries.
#[derive(Debug)]
pub struct Local<'a> {
    pub index: &'a Index,
    pub labels: Vec<String>,
}

struct Slot {
    root: PathBuf,
    index: Arc<Index>,
    scanned_at: Arc<AtomicI64>,
    scanning: Arc<AtomicBool>,
}

/// Indexes of the workspaces that are not open, kept between queries.
#[derive(Default)]
pub struct LibraryIndexes {
    slots: Mutex<HashMap<WorkspaceId, Slot>>,
}

impl std::fmt::Debug for LibraryIndexes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryIndexes")
            .field("open", &self.slots.lock().len())
            .finish()
    }
}

impl LibraryIndexes {
    pub fn new() -> Self {
        Self::default()
    }

    /// Indexes of `specs`, opened on first use (in parallel) and rescanned in the background
    /// when stale. Indexes of workspaces no longer in `specs` are closed. A workspace whose
    /// index cannot be opened is left out. Blocking.
    pub fn peers(&self, specs: &[PeerSpec]) -> Vec<Peer> {
        let missing: Vec<&PeerSpec> = {
            let mut slots = self.slots.lock();
            slots.retain(|id, slot| specs.iter().any(|s| &s.id == id && s.root == slot.root));
            specs
                .iter()
                .filter(|s| !slots.contains_key(&s.id))
                .collect()
        };
        let opened: Vec<(WorkspaceId, Slot)> = missing
            .par_iter()
            .filter_map(|spec| match Index::open(&spec.root) {
                Ok(index) => Some((
                    spec.id.clone(),
                    Slot {
                        root: spec.root.clone(),
                        index: Arc::new(index),
                        scanned_at: Arc::new(AtomicI64::new(0)),
                        scanning: Arc::new(AtomicBool::new(false)),
                    },
                )),
                Err(error) => {
                    eprintln!("[library] cannot open {}: {error}", spec.root.display());
                    None
                }
            })
            .collect();
        let mut slots = self.slots.lock();
        for (id, slot) in opened {
            slots.entry(id).or_insert(slot);
        }
        let now = now_ms();
        specs
            .iter()
            .filter_map(|spec| {
                let slot = slots.get(&spec.id)?;
                if now - slot.scanned_at.load(Ordering::Acquire) > RESCAN_AFTER_MS {
                    rescan(slot);
                }
                Some(Peer {
                    id: spec.id.clone(),
                    label: spec.subject.clone().unwrap_or_else(|| spec.name.clone()),
                    labels: labels(&spec.name, spec.subject.as_deref()),
                    index: Arc::clone(&slot.index),
                })
            })
            .collect()
    }

    /// Close the index of `id` (it is becoming the open workspace, which has its own).
    pub fn forget(&self, id: &WorkspaceId) {
        self.slots.lock().remove(id);
    }

    /// Wait until no background rescan runs (tests and shutdown).
    pub fn wait_idle(&self) {
        loop {
            let busy = self
                .slots
                .lock()
                .values()
                .any(|s| s.scanning.load(Ordering::Acquire));
            if !busy {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

fn rescan(slot: &Slot) {
    if slot.scanning.swap(true, Ordering::AcqRel) {
        return;
    }
    let (index, scanned_at, scanning) = (
        Arc::clone(&slot.index),
        Arc::clone(&slot.scanned_at),
        Arc::clone(&slot.scanning),
    );
    let spawned = std::thread::Builder::new()
        .name("ros-library-scan".into())
        .spawn(move || {
            if let Err(error) = index.full_scan(&mut |_, _| {}) {
                eprintln!("[library] rescan failed: {error}");
            }
            scanned_at.store(now_ms(), Ordering::Release);
            scanning.store(false, Ordering::Release);
        });
    if spawned.is_err() {
        slot.scanning.store(false, Ordering::Release);
    }
}

/// `rest` of a `label:rest` key when `label` is one of `labels`.
fn strip_label<'k>(key: &'k str, labels: &[String]) -> Option<&'k str> {
    labels.iter().find_map(|label| {
        key.strip_prefix(label.as_str())
            .and_then(|r| r.strip_prefix(':'))
            .map(str::trim)
            .filter(|r| !r.is_empty())
    })
}

/// Palette search over the open workspace plus the notes of `peers` (file documents of other
/// workspaces are left out). An empty query only lists the open workspace.
pub fn search(local: &Index, peers: &[Peer], q: &SearchQuery) -> Result<Vec<SearchHit>> {
    let mut hits = local.search(q)?;
    if q.text.trim().is_empty() || !q.wants(SearchKind::Note) || peers.is_empty() {
        return Ok(hits);
    }
    let notes = SearchQuery {
        kinds: vec![SearchKind::Note],
        ..q.clone()
    };
    let found: Vec<Vec<SearchHit>> = peers
        .par_iter()
        .map(|peer| match peer.index.search(&notes) {
            Ok(found) => found
                .into_iter()
                .filter(|h| !h.ref_id.starts_with("file:"))
                .map(|mut h| {
                    h.workspace = Some(peer.id.clone());
                    h
                })
                .collect(),
            Err(error) => {
                eprintln!("[library] search in {} failed: {error}", peer.id);
                Vec::new()
            }
        })
        .collect();
    hits.extend(found.into_iter().flatten());
    hits.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.workspace.is_some().cmp(&b.workspace.is_some()))
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.ref_id.cmp(&b.ref_id))
    });
    hits.truncate(q.effective_limit());
    Ok(hits)
}

/// The note a link target points to: the open workspace first, then `label:note` naming a
/// workspace, then the one other workspace that has such a note.
pub fn locate(local: &Local<'_>, peers: &[Peer], target: &str) -> Result<Option<NoteRef>> {
    if let Some(id) = local.index.resolve(target)? {
        return Ok(Some(NoteRef {
            workspace: None,
            id,
        }));
    }
    let key = target_key(target);
    if key.is_empty() {
        return Ok(None);
    }
    if let Some(rest) = strip_label(&key, &local.labels)
        && let Some(id) = local.index.resolve(rest)?
    {
        return Ok(Some(NoteRef {
            workspace: None,
            id,
        }));
    }
    for peer in peers {
        if let Some(rest) = strip_label(&key, &peer.labels)
            && let Some(id) = peer.index.resolve(rest)?
        {
            return Ok(Some(NoteRef {
                workspace: Some(peer.id.clone()),
                id,
            }));
        }
    }
    let owners: Vec<NoteRef> = peers
        .par_iter()
        .filter_map(|peer| {
            let id = peer.index.resolve(&key).ok().flatten()?;
            Some(NoteRef {
                workspace: Some(peer.id.clone()),
                id,
            })
        })
        .collect();
    Ok((owners.len() == 1)
        .then(|| owners.into_iter().next())
        .flatten())
}

/// Backlinks of note `id` of the open workspace from every workspace: its own backlinks,
/// `[[label:note]]` links naming it, and plain links elsewhere that can only mean it.
pub fn backlinks(local: &Local<'_>, peers: &[Peer], id: &NoteId) -> Result<Vec<Backlink>> {
    let mut out = local.index.backlinks(id)?;
    let keys = local.index.owned_note_keys(id)?;
    let qualified: Vec<String> = local
        .labels
        .iter()
        .flat_map(|label| keys.iter().map(move |k| format!("{label}:{k}")))
        .collect();
    let mut seen: HashSet<(Option<WorkspaceId>, NoteId, u32)> = out
        .iter()
        .map(|b| (None, b.source.clone(), b.line))
        .collect();
    let mut add = |found: Vec<Backlink>, ws: Option<&WorkspaceId>, out: &mut Vec<Backlink>| {
        for mut b in found {
            if ws.is_none() && &b.source == id {
                continue;
            }
            b.workspace = ws.cloned();
            if seen.insert((b.workspace.clone(), b.source.clone(), b.line)) {
                out.push(b);
            }
        }
    };
    add(local.index.links_to_keys(&qualified)?, None, &mut out);

    // Which workspaces resolve each plain key: a plain link elsewhere means this note only
    // when no workspace but the open one has it.
    let owned_by_peer: Vec<Vec<bool>> = peers
        .par_iter()
        .map(|peer| {
            keys.iter()
                .map(|k| peer.index.resolve(k).ok().flatten().is_some())
                .collect()
        })
        .collect();
    let plain: Vec<String> = keys
        .iter()
        .enumerate()
        .filter(|(k, _)| !owned_by_peer.iter().any(|owned| owned[*k]))
        .map(|(_, key)| key.clone())
        .collect();
    let found: Vec<Result<Vec<Backlink>>> = peers
        .par_iter()
        .map(|peer| {
            let mut links = peer.index.links_to_keys(&qualified)?;
            links.extend(peer.index.links_to_keys(&plain)?);
            Ok(links)
        })
        .collect();
    for (peer, links) in peers.iter().zip(found) {
        add(links?, Some(&peer.id), &mut out);
    }
    Ok(out)
}

/// `[[` completion: the open workspace's notes, then notes of other workspaces inserted as
/// `label:note`. Papers come from the open workspace only.
pub fn complete(local: &Index, peers: &[Peer], q: &CompletionQuery) -> Result<Vec<CompletionItem>> {
    let mut items = local.complete(q)?;
    if q.kind != CompletionKind::Note || q.prefix.trim().is_empty() || peers.is_empty() {
        return Ok(items);
    }
    let found: Vec<Vec<CompletionItem>> = peers
        .par_iter()
        .map(|peer| {
            peer.index
                .complete(q)
                .unwrap_or_default()
                .into_iter()
                .map(|mut item| {
                    let note = if item.label.contains(['[', ']', '|', '#', '^', '\n']) {
                        item.insert.clone()
                    } else {
                        item.label.trim().to_owned()
                    };
                    item.insert = format!("{}:{note}", peer.label);
                    item.detail = Some(match item.detail.take() {
                        Some(detail) => format!("{} · {detail}", peer.label),
                        None => peer.label.clone(),
                    });
                    item.score *= PEER_COMPLETION_WEIGHT;
                    item
                })
                .collect()
        })
        .collect();
    items.extend(found.into_iter().flatten());
    items.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.label.cmp(&b.label))
    });
    items.truncate(q.effective_limit());
    Ok(items)
}

/// The knowledge graph of the open workspace and every peer together.
pub fn graph(local: &Local<'_>, peers: &[Peer]) -> Result<GraphData> {
    let mut parts = Vec::with_capacity(peers.len() + 1);
    parts.push(GraphPart {
        workspace: None,
        labels: local.labels.clone(),
        index: local.index,
    });
    for peer in peers {
        parts.push(GraphPart {
            workspace: Some(peer.id.clone()),
            labels: peer.labels.clone(),
            index: &peer.index,
        });
    }
    library_graph(&parts)
}
