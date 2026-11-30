//! Typed references between entities (highlight links, context chips, transclusions).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::ids::{CiteKey, HypothesisId, NoteId, RunId};

/// A pointer to any addressable entity in a workspace.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum EntityRef {
    Note {
        id: NoteId,
    },
    Paper {
        key: CiteKey,
    },
    Hypothesis {
        id: HypothesisId,
    },
    Run {
        id: RunId,
    },
    Sota {
        matrix: String,
    },
    SotaCell {
        matrix: String,
        row: CiteKey,
        column: String,
    },
    /// `page` is 1-based; `highlight` is the highlight id inside the paper's sidecar file.
    Highlight {
        key: CiteKey,
        page: u32,
        highlight: String,
    },
}

impl EntityRef {
    /// Transclusion/link target string as written in Markdown (`![[...]]` / `[[...]]`).
    pub fn to_link_target(&self) -> String {
        match self {
            Self::Note { id } => id.to_string(),
            Self::Paper { key } => format!("@{key}"),
            Self::Hypothesis { id } => format!("hypothesis:{id}"),
            Self::Run { id } => format!("run:{id}"),
            Self::Sota { matrix } => format!("sota:{matrix}"),
            Self::SotaCell {
                matrix,
                row,
                column,
            } => format!("sota:{matrix}#{row}.{column}"),
            Self::Highlight {
                key,
                page,
                highlight,
            } => format!("@{key}#p{page}.{highlight}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tagged_json_shape() {
        let r = EntityRef::Hypothesis {
            id: "H-01".parse().expect("id"),
        };
        assert_eq!(
            serde_json::to_string(&r).expect("ser"),
            r#"{"type":"hypothesis","id":"H-01"}"#
        );
        let back: EntityRef = serde_json::from_str(
            r#"{"type":"sotaCell","matrix":"vit","row":"dosovitskiy2020","column":"top1"}"#,
        )
        .expect("de");
        assert_eq!(back.to_link_target(), "sota:vit#dosovitskiy2020.top1");
    }

    #[test]
    fn link_targets() {
        let p = EntityRef::Paper {
            key: "vaswani2017".parse().expect("key"),
        };
        assert_eq!(p.to_link_target(), "@vaswani2017");
        let h = EntityRef::Highlight {
            key: "vaswani2017".parse().expect("key"),
            page: 3,
            highlight: "a1".into(),
        };
        assert_eq!(h.to_link_target(), "@vaswani2017#p3.a1");
    }
}
