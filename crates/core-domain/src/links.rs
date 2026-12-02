//! Knowledge-graph DTOs: links, backlinks, unlinked mentions, completion, graph, note writes.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use ts_rs::TS;

use crate::{DomainError, NoteId, UnixMillis, WorkspaceId};

/// A note in the open workspace (`workspace: None`) or in another workspace of the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoteRef {
    pub workspace: Option<WorkspaceId>,
    pub id: NoteId,
}

/// Kind of an outgoing reference. Mirrors the `links.kind` CHECK in `schema/schema.sql`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LinkKind {
    /// `[[target]]`, `[[target|alias]]`, `[[target#heading]]`
    Wikilink,
    /// `[@citekey]`, `[@a; @b]`, bare `@citekey` inside brackets
    Cite,
    /// `![[target]]` (note embed, or `chart:`/`sota:`/`hypothesis:` live embeds)
    Transclude,
}

impl LinkKind {
    pub const ALL: [Self; 3] = [Self::Wikilink, Self::Cite, Self::Transclude];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wikilink => "wikilink",
            Self::Cite => "cite",
            Self::Transclude => "transclude",
        }
    }
}

impl fmt::Display for LinkKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LinkKind {
    type Err = DomainError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|k| k.as_str() == s)
            .ok_or_else(|| DomainError::UnknownVariant {
                kind: "link kind",
                value: s.to_owned(),
            })
    }
}

/// A note that links to the note being viewed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Backlink {
    pub source: NoteId,
    pub source_title: String,
    pub kind: LinkKind,
    /// 1-based line of the link in the source note.
    pub line: u32,
    /// The source line, trimmed to <= 200 chars around the link.
    pub context: String,
    /// Workspace of a source in another workspace of the library; `None` = the open one.
    #[serde(default)]
    pub workspace: Option<WorkspaceId>,
}

/// A note that mentions this note's title or an alias in plain text without linking it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UnlinkedMention {
    pub source: NoteId,
    pub source_title: String,
    pub line: u32,
    /// The mentioned text exactly as it appears (title or alias).
    pub matched: String,
    pub context: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CompletionKind {
    /// Inside `[[` / `![[`: notes (by title, alias, path).
    Note,
    /// Inside `[@`: papers from `.bib` files.
    Paper,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CompletionQuery {
    pub kind: CompletionKind,
    pub prefix: String,
    #[serde(default = "CompletionQuery::default_limit")]
    pub limit: u32,
}

impl CompletionQuery {
    fn default_limit() -> u32 {
        20
    }

    /// Limit clamped to `1..=100`.
    pub fn effective_limit(&self) -> usize {
        self.limit.clamp(1, 100) as usize
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CompletionItem {
    pub kind: CompletionKind,
    /// Shown in the list (note title / "Vaswani et al. (2017)").
    pub label: String,
    /// Secondary text (note path / paper title).
    pub detail: Option<String>,
    /// Text inserted after the trigger (`[[` or `[@`), without the closing brackets.
    pub insert: String,
    pub score: f32,
}

/// Which part of the knowledge graph to lay out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum GraphScope {
    /// Every note of the open workspace.
    Global,
    /// Every note of every workspace in the library, with links between them.
    Library,
    /// Neighbourhood of `note` up to `depth` hops (1..=3), both link directions.
    Local { note: NoteId, depth: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GraphNodeKind {
    Note,
    Paper,
    /// Link target that resolves to nothing (a note to be written).
    Missing,
}

/// Node with a Rust-computed layout position (unitless world coordinates around 0,0).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GraphNode {
    /// Note id, `@citekey`, or the raw missing target.
    pub id: String,
    pub title: String,
    pub kind: GraphNodeKind,
    pub x: f32,
    pub y: f32,
    pub degree: u32,
    /// Workspace of a node from another workspace (library graph); `None` = the open one.
    #[serde(default)]
    pub workspace: Option<WorkspaceId>,
}

/// Edge between node indices into `GraphData.nodes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GraphEdge {
    pub source: u32,
    pub target: u32,
    pub kind: LinkKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GraphData {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    /// True when the graph was capped (`GraphData::MAX_NODES`, highest degree kept).
    pub truncated: bool,
}

impl GraphData {
    /// JSON payload cap for Phase 2 (~0.5 MB). Larger graphs move to the binary protocol.
    pub const MAX_NODES: usize = 5_000;
}

/// Save request for a note (autosave from the editor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoteWrite {
    pub id: NoteId,
    pub text: String,
    /// mtime the editor's text is based on; if the file changed since, the write fails with
    /// `IpcErrorCode::Conflict`. `None` = overwrite unconditionally.
    #[ts(type = "number | null")]
    pub base_mtime: Option<UnixMillis>,
}

/// Result of a successful write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoteSaved {
    pub id: NoteId,
    pub title: String,
    #[ts(type = "number")]
    pub mtime: UnixMillis,
}

/// Create a new note from a title; file name is derived from the title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoteCreate {
    pub title: String,
    /// Workspace-relative folder, default `notes`.
    #[serde(default)]
    pub folder: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_kind_matches_schema_names() {
        for k in LinkKind::ALL {
            assert_eq!(k.as_str().parse::<LinkKind>(), Ok(k));
            assert_eq!(
                serde_json::to_string(&k).expect("ser"),
                format!("\"{}\"", k.as_str())
            );
        }
    }

    #[test]
    fn scope_and_query_shapes() {
        let s: GraphScope =
            serde_json::from_str(r#"{"type":"local","note":"notes/a","depth":2}"#).expect("de");
        assert_eq!(
            s,
            GraphScope::Local {
                note: "notes/a".parse().expect("id"),
                depth: 2
            }
        );
        let q: CompletionQuery =
            serde_json::from_str(r#"{"kind":"paper","prefix":"vas"}"#).expect("de");
        assert_eq!(q.effective_limit(), 20);
        let w: NoteWrite =
            serde_json::from_str(r#"{"id":"notes/a","text":"x","baseMtime":null}"#).expect("de");
        assert_eq!(w.base_mtime, None);
    }
}
