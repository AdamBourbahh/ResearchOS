//! Command-palette search and indexer status DTOs.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use ts_rs::TS;

use crate::DomainError;

/// Kind of a searchable entity. Mirrors the `search_docs.kind` CHECK in `schema/schema.sql`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SearchKind {
    Note,
    Paper,
    Hypothesis,
    Run,
    Sota,
    Command,
}

impl SearchKind {
    pub const ALL: [Self; 6] = [
        Self::Note,
        Self::Paper,
        Self::Hypothesis,
        Self::Run,
        Self::Sota,
        Self::Command,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Paper => "paper",
            Self::Hypothesis => "hypothesis",
            Self::Run => "run",
            Self::Sota => "sota",
            Self::Command => "command",
        }
    }
}

impl fmt::Display for SearchKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SearchKind {
    type Err = DomainError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|k| k.as_str() == s)
            .ok_or_else(|| DomainError::UnknownVariant {
                kind: "search kind",
                value: s.to_owned(),
            })
    }
}

/// Palette query. Empty `kinds` = all kinds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SearchQuery {
    pub text: String,
    #[serde(default = "SearchQuery::default_limit")]
    pub limit: u32,
    #[serde(default)]
    pub kinds: Vec<SearchKind>,
}

impl SearchQuery {
    pub const MAX_LIMIT: u32 = 200;

    fn default_limit() -> u32 {
        50
    }

    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            limit: Self::default_limit(),
            kinds: Vec::new(),
        }
    }

    /// Limit clamped to `1..=MAX_LIMIT`.
    pub fn effective_limit(&self) -> usize {
        self.limit.clamp(1, Self::MAX_LIMIT) as usize
    }

    pub fn wants(&self, kind: SearchKind) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&kind)
    }
}

/// One ranked palette result. Higher `score` = better.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SearchHit {
    pub kind: SearchKind,
    /// Note id, cite key, hypothesis id, run id, matrix name or command id.
    pub ref_id: String,
    pub title: String,
    /// Short body excerpt around the match (plain text), if the body matched.
    pub snippet: Option<String>,
    /// Char indices into `title` that matched the query (for highlighting).
    pub title_matches: Vec<u32>,
    pub score: f32,
    /// Workspace of a note found in another workspace of the library; `None` = the open one.
    #[serde(default)]
    pub workspace: Option<crate::WorkspaceId>,
}

/// Which workspaces a palette search covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SearchScope {
    /// Only the open workspace.
    #[default]
    Workspace,
    /// The open workspace plus the notes of every other workspace in the library.
    Library,
}

/// A palette command registered by the UI; ranked in Rust together with entities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CommandEntry {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub shortcut: Option<String>,
}

/// Sidebar entry for a note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoteSummary {
    pub id: crate::NoteId,
    pub title: String,
    /// Workspace-relative path, `/`-separated.
    pub path: String,
    #[ts(type = "number")]
    pub updated: crate::UnixMillis,
}

/// Full note text for a pane (the editor arrives in Phase 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoteContent {
    pub id: crate::NoteId,
    pub title: String,
    pub path: String,
    pub text: String,
    /// File mtime when read; pass back as `NoteWrite.baseMtime` for conflict detection.
    #[ts(type = "number")]
    pub mtime: crate::UnixMillis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct IndexStats {
    pub files: u32,
    pub notes: u32,
    /// Files (re)indexed by the last scan or batch.
    pub indexed: u32,
    /// Files removed from the index by the last scan or batch.
    pub removed: u32,
    pub elapsed_ms: u32,
}

/// Indexer progress pushed to the UI through a `tauri::ipc::Channel`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum IndexEvent {
    EntityChanged {
        entity: crate::EntityRef,
    },
    ScanStarted,
    ScanProgress {
        done: u32,
        total: u32,
    },
    ScanFinished {
        stats: IndexStats,
    },
    /// Incremental update after file-system changes (paths are workspace-relative).
    Changed {
        stats: IndexStats,
        paths: Vec<String>,
    },
    Error {
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_round_trip_matches_schema_names() {
        for k in SearchKind::ALL {
            assert_eq!(k.as_str().parse::<SearchKind>(), Ok(k));
            assert_eq!(
                serde_json::to_string(&k).expect("ser"),
                format!("\"{}\"", k.as_str())
            );
        }
        assert!("Note".parse::<SearchKind>().is_err());
    }

    #[test]
    fn query_defaults_and_limits() {
        let q: SearchQuery = serde_json::from_str(r#"{"text":"attn"}"#).expect("de");
        assert_eq!(q.limit, 50);
        assert!(q.wants(SearchKind::Paper));
        let q = SearchQuery {
            limit: 0,
            kinds: vec![SearchKind::Note],
            ..SearchQuery::new("x")
        };
        assert_eq!(q.effective_limit(), 1);
        assert!(!q.wants(SearchKind::Command));
        let q = SearchQuery {
            limit: 10_000,
            ..SearchQuery::new("x")
        };
        assert_eq!(q.effective_limit(), 200);
    }

    #[test]
    fn index_event_shape() {
        let e = IndexEvent::ScanProgress { done: 3, total: 10 };
        assert_eq!(
            serde_json::to_string(&e).expect("ser"),
            r#"{"type":"scanProgress","done":3,"total":10}"#
        );
    }
}
