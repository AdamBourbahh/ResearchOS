//! Gemini Notebook (NotebookLM) bridge DTOs: the `nlm` CLI's notebooks, sources, grounded
//! answers and Studio artifacts, plus the per-workspace binding kept in
//! `.researchos/notebooklm.json`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::UnixMillis;

/// Workspace-relative path of the binding file (synced with the library).
pub const NOTEBOOKLM_BINDING_PATH: &str = ".researchos/notebooklm.json";

/// Workspace folder that receives downloaded Studio artifacts.
pub const ARTIFACTS_DIR: &str = "artifacts";

/// Which local CLI agent a workspace prefers for the Verifier and Editor modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AgentKind {
    /// Antigravity CLI (`agy`).
    Antigravity,
    /// Claude Code (`claude`).
    #[default]
    ClaudeCode,
}

/// One rolling or weekly usage window of the NotebookLM plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NlmUsageWindow {
    pub window: String,
    pub percent_used: f64,
    pub percent_remaining: f64,
    /// ISO 8601 UTC.
    pub resets_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NlmUsage {
    pub windows: Vec<NlmUsageWindow>,
    pub tier: Option<String>,
}

/// State of the `nlm` CLI on this device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum NlmHealth {
    /// `nlm` was not found on PATH nor in the user's binary folders.
    NotInstalled,
    /// Saved login is missing or expired; `nlm login` renews it.
    AuthExpired { message: String },
    Authenticated {
        profile: Option<String>,
        account: Option<String>,
        usage: Option<NlmUsage>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NlmNotebook {
    pub id: String,
    pub title: String,
    pub source_count: u32,
    pub updated_at: Option<String>,
}

/// A source inside a notebook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NlmSource {
    pub id: String,
    pub title: String,
    /// `pasted_text`, `generated_text`, `web_page`, `pdf`... as reported by NotebookLM.
    pub kind: String,
    /// Workspace file this source was uploaded from, when the binding knows it.
    pub path: Option<String>,
}

/// Record of one local file uploaded as a source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncedSource {
    pub remote_source_id: String,
    /// Hex SHA-256 of the file when it was uploaded.
    pub sha256: String,
    #[ts(type = "number")]
    pub last_synced_at: UnixMillis,
}

/// Contents of `.researchos/notebooklm.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct NotebookBinding {
    pub notebook_id: Option<String>,
    pub notebook_title: Option<String>,
    /// Keyed by workspace-relative `/`-separated path.
    pub synced_sources: BTreeMap<String, SyncedSource>,
    pub preferred_agent: AgentKind,
    pub preferred_python_env: Option<String>,
}

/// How a workspace file relates to the linked notebook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SourceSyncState {
    Synced,
    ModifiedLocally,
    NotSynced,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SourceSyncStatus {
    /// Workspace-relative path.
    pub path: String,
    pub state: SourceSyncState,
    pub remote_source_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncFailure {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncReport {
    pub synced: Vec<String>,
    pub failed: Vec<SyncFailure>,
}

/// A grounded question to the linked notebook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NlmQuery {
    pub prompt: String,
    /// Restrict the answer to these sources; empty = every source.
    #[serde(default)]
    pub source_ids: Vec<String>,
    /// Continue an earlier conversation (also kept in the NotebookLM web history).
    #[serde(default)]
    pub conversation_id: Option<String>,
}

/// `[n]` marker of an answer and the source passage it points to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NlmCitation {
    pub number: u32,
    pub source_id: String,
    pub cited_text: Option<String>,
    /// Workspace file of the source, when it was uploaded from this workspace.
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NlmAnswer {
    /// Markdown with `[n]` citation markers.
    pub answer: String,
    pub conversation_id: Option<String>,
    pub citations: Vec<NlmCitation>,
}

/// Studio artifacts the app can create and download.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum StudioKind {
    Audio,
    Report,
    Flashcards,
    Quiz,
    MindMap,
}

impl StudioKind {
    pub const ALL: [Self; 5] = [
        Self::Audio,
        Self::Report,
        Self::Flashcards,
        Self::Quiz,
        Self::MindMap,
    ];

    /// `type` value `nlm studio status` reports for this kind.
    pub fn remote_type(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Report => "report",
            Self::Flashcards => "flashcards",
            Self::Quiz => "quiz",
            Self::MindMap => "mind_map",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StudioArtifact {
    pub id: String,
    /// Remote type, e.g. `report`, `audio`, `flashcards`.
    pub kind: String,
    /// `unknown` while generating, then `completed` (or `failed`).
    pub status: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_round_trips_and_tolerates_missing_fields() {
        let empty: NotebookBinding = serde_json::from_str("{}").expect("empty");
        assert_eq!(empty, NotebookBinding::default());
        let mut b = NotebookBinding {
            notebook_id: Some("nb".into()),
            notebook_title: Some("Physics".into()),
            ..NotebookBinding::default()
        };
        b.synced_sources.insert(
            "notes/waves.md".into(),
            SyncedSource {
                remote_source_id: "s1".into(),
                sha256: "ab".into(),
                last_synced_at: 7,
            },
        );
        let json = serde_json::to_string(&b).expect("ser");
        assert!(json.contains("\"syncedSources\""));
        assert_eq!(
            serde_json::from_str::<NotebookBinding>(&json).expect("de"),
            b
        );
    }

    #[test]
    fn health_is_tagged() {
        let json = serde_json::to_string(&NlmHealth::NotInstalled).expect("ser");
        assert_eq!(json, r#"{"type":"notInstalled"}"#);
    }
}
