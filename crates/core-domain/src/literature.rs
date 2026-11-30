//! Literature contracts used by the index and desktop commands.
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{
    CellValue, CiteKey, EntityRef, GraphNode, Highlight, Paper, Rect, SotaColumn, SotaRow,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PdfStatus {
    Missing,
    Pending,
    Indexed,
    NoText,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PaperDetail {
    pub paper: Paper,
    pub pdf_status: PdfStatus,
    pub pdf_message: Option<String>,
    pub pdf_revision: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PaperPage {
    pub items: Vec<Paper>,
    pub total: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum PaperImport {
    Arxiv { value: String },
    Doi { value: String },
    Bibtex,
    Pdf { key: Option<CiteKey> },
    RetryPdf { key: CiteKey },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PaperImportResult {
    pub papers: Vec<CiteKey>,
    pub reused: bool,
    pub pdf_warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PdfAsset {
    pub handle: String,
    pub fingerprint: String,
    #[ts(type = "number")]
    pub length: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PdfMatch {
    pub page: u32,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AnchoredHighlight {
    pub highlight: Highlight,
    // Missing for pre-fingerprint sidecars. Such anchors are shown as unverified.
    #[serde(default)]
    pub fingerprint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HighlightPage {
    pub revision: String,
    pub items: Vec<AnchoredHighlight>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum HighlightEdit {
    Add {
        fingerprint: String,
        page: u32,
        rects: Vec<Rect>,
        text: String,
    },
    Update {
        id: String,
        note: Option<String>,
        links: Vec<EntityRef>,
    },
    Delete {
        id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SotaSummary {
    pub id: String,
    pub name: String,
    pub row_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SotaPage {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub revision: String,
    pub columns: Vec<SotaColumn>,
    pub rows: Vec<SotaRow>,
    pub total: u32,
    pub best: std::collections::BTreeMap<String, CiteKey>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum SotaEdit {
    Column {
        previous: Option<String>,
        column: SotaColumn,
    },
    RemoveColumn {
        column: String,
    },
    AddRow {
        paper: CiteKey,
    },
    RemoveRow {
        paper: CiteKey,
    },
    Cell {
        paper: CiteKey,
        column: String,
        value: CellValue,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CitationKind {
    Cites,
    Extends,
    Benchmarks,
    Contradicts,
}

impl CitationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cites => "cites",
            Self::Extends => "extends",
            Self::Benchmarks => "benchmarks",
            Self::Contradicts => "contradicts",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PaperRelation {
    pub target: CiteKey,
    pub kind: CitationKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PaperRelations {
    pub revision: String,
    pub items: Vec<PaperRelation>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CitationQuery {
    pub paper: Option<CiteKey>,
    pub depth: u32,
    pub kinds: Vec<CitationKind>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CitationEdge {
    pub source: u32,
    pub target: u32,
    pub kind: CitationKind,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CitationGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<CitationEdge>,
    pub truncated: bool,
}
