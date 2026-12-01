use crate::{NoteId, UnixMillis};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CardKind {
    Recall,
    Derivation,
}

impl CardKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Recall => "recall",
            Self::Derivation => "derivation",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ReviewRating {
    Again,
    Hard,
    Good,
    Easy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StudyCard {
    pub id: String,
    pub note_id: NoteId,
    pub note_title: String,
    pub anchor: String,
    pub line: u32,
    pub kind: CardKind,
    pub front: String,
    pub back: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DueCard {
    pub card: StudyCard,
    pub revision: String,
    #[ts(type = "number")]
    pub due_ms: UnixMillis,
    #[ts(type = "number | null")]
    pub last_review_ms: Option<UnixMillis>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReviewQueue {
    pub next: Option<DueCard>,
    pub due: u32,
    pub total: u32,
    #[ts(type = "number | null")]
    pub next_due_ms: Option<UnixMillis>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReviewRequest {
    pub id: String,
    pub revision: String,
    pub rating: ReviewRating,
    #[ts(type = "number | null")]
    pub last_review_ms: Option<UnixMillis>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Mastery {
    Unseen,
    Learning,
    Derived,
    Mastered,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ConceptStatus {
    pub id: String,
    pub title: String,
    pub prerequisites: Vec<String>,
    pub blocked_by: Vec<String>,
    pub note: Option<NoteId>,
    pub card_count: u32,
    pub mastery: Mastery,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ConceptCourse {
    pub id: String,
    pub title: String,
    pub concepts: Vec<ConceptStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ConceptCatalog {
    pub courses: Vec<ConceptCourse>,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum StudyExport {
    Capsule,
    Latex,
    Bibtex,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExportReceipt {
    pub path: String,
    pub files: u32,
    pub git_sha: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExportProgress {
    pub files: u32,
    pub current: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_request_serialization() {
        let request = ReviewRequest {
            id: "card".into(),
            revision: "sample".into(),
            rating: ReviewRating::Good,
            last_review_ms: Some(1_750_000_000_000),
        };
        let value = serde_json::to_value(&request).expect("serialize request");
        assert_eq!(value["rating"], "good");
        assert_eq!(value["lastReviewMs"], 1_750_000_000_000_i64);
        assert_eq!(
            serde_json::from_value::<ReviewRequest>(value).expect("review request"),
            request
        );
    }
}
