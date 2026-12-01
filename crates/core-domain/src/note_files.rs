use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum NoteFileOperation {
    Move {
        path: String,
        folder: Option<String>,
        name: Option<String>,
    },
    Copy {
        path: String,
        folder: Option<String>,
    },
    Trash {
        path: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoteFileResult {
    pub destination: Option<String>,
    pub links_updated: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_round_trip() {
        let value = NoteFileOperation::Move {
            path: "courses/a.md".into(),
            folder: Some("research".into()),
            name: None,
        };
        let json = serde_json::to_value(&value).expect("serialise");
        assert_eq!(json["type"], "move");
        assert_eq!(
            serde_json::from_value::<NoteFileOperation>(json).expect("deserialise"),
            value
        );
    }
}
