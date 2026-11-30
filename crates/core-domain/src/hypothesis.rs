//! Hypothesis registry entities (stored as Markdown + YAML frontmatter in `hypotheses/`).

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use ts_rs::TS;

use crate::{CiteKey, DomainError, HypothesisId, RunId, UnixMillis};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum HypothesisStatus {
    #[default]
    Proposed,
    Testing,
    Supported,
    Refuted,
    Inconclusive,
}

impl HypothesisStatus {
    pub const ALL: [Self; 5] = [
        Self::Proposed,
        Self::Testing,
        Self::Supported,
        Self::Refuted,
        Self::Inconclusive,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Testing => "testing",
            Self::Supported => "supported",
            Self::Refuted => "refuted",
            Self::Inconclusive => "inconclusive",
        }
    }

    /// A verdict has been reached (the hypothesis is no longer under test).
    pub fn is_resolved(self) -> bool {
        matches!(self, Self::Supported | Self::Refuted | Self::Inconclusive)
    }
}

impl fmt::Display for HypothesisStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for HypothesisStatus {
    type Err = DomainError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|k| k.as_str().eq_ignore_ascii_case(s.trim()))
            .ok_or_else(|| DomainError::UnknownVariant {
                kind: "hypothesis status",
                value: s.to_owned(),
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum VariableRole {
    Independent,
    Dependent,
    Control,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Variable {
    pub name: String,
    pub role: VariableRole,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Hypothesis {
    pub id: HypothesisId,
    pub statement: String,
    #[serde(default)]
    pub theoretical_basis: String,
    /// Independent, dependent and control variables.
    #[serde(default)]
    pub variables: Vec<Variable>,
    #[serde(default)]
    pub success_criteria: Vec<String>,
    #[serde(default)]
    pub status: HypothesisStatus,
    #[serde(default)]
    pub papers: Vec<CiteKey>,
    #[serde(default)]
    pub runs: Vec<RunId>,
    #[ts(type = "number")]
    pub created: UnixMillis,
    #[ts(type = "number")]
    pub updated: UnixMillis,
}

impl Hypothesis {
    pub fn controls(&self) -> impl Iterator<Item = &Variable> {
        self.variables
            .iter()
            .filter(|v| v.role == VariableRole::Control)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_parsing_and_resolution() {
        for s in HypothesisStatus::ALL {
            assert_eq!(s.to_string().parse::<HypothesisStatus>(), Ok(s));
        }
        assert_eq!("Supported".parse(), Ok(HypothesisStatus::Supported));
        assert!("maybe".parse::<HypothesisStatus>().is_err());
        assert!(!HypothesisStatus::Testing.is_resolved());
        assert!(HypothesisStatus::Refuted.is_resolved());
    }

    #[test]
    fn minimal_json_fills_defaults_and_round_trips() {
        let h: Hypothesis = serde_json::from_str(
            r#"{"id":"H-01","statement":"Warmup reduces loss spikes","created":1,"updated":2}"#,
        )
        .expect("de");
        assert_eq!(h.status, HypothesisStatus::Proposed);
        assert!(h.variables.is_empty());
        let back: Hypothesis =
            serde_json::from_str(&serde_json::to_string(&h).expect("ser")).expect("de");
        assert_eq!(back, h);
    }

    #[test]
    fn controls_filter() {
        let h = Hypothesis {
            id: "H-02".parse().expect("id"),
            statement: "s".into(),
            theoretical_basis: String::new(),
            variables: vec![
                Variable {
                    name: "lr".into(),
                    role: VariableRole::Independent,
                    description: None,
                },
                Variable {
                    name: "seed".into(),
                    role: VariableRole::Control,
                    description: None,
                },
                Variable {
                    name: "val_loss".into(),
                    role: VariableRole::Dependent,
                    description: None,
                },
            ],
            success_criteria: vec!["val_loss < 2.1".into()],
            status: HypothesisStatus::Testing,
            papers: vec![],
            runs: vec![],
            created: 0,
            updated: 0,
        };
        let names: Vec<_> = h.controls().map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["seed"]);
    }
}
