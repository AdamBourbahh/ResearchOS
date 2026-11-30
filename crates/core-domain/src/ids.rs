//! Strongly typed identifiers. Plain strings on the wire and in TS, validated on every
//! construction path (`FromStr`, serde deserialisation).

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use ts_rs::TS;

use crate::DomainError;

macro_rules! string_id {
    ($(#[$doc:meta])* $name:ident, $kind:literal, $validate:path) => {
        $(#[$doc])*
        // Newtype structs serialise as their inner string in every serde format we use.
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, TS)]
        #[ts(export)]
        pub struct $name(String);

        // Manual impl so deserialisation goes through validation.
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = String::deserialize(d)?;
                Self::try_from(s).map_err(serde::de::Error::custom)
            }
        }

        impl $name {
            /// Borrow the raw identifier.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = DomainError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                if $validate(s) {
                    Ok(Self(s.to_owned()))
                } else {
                    Err(DomainError::InvalidId { kind: $kind, value: s.to_owned() })
                }
            }
        }

        impl TryFrom<String> for $name {
            type Error = DomainError;
            fn try_from(s: String) -> Result<Self, Self::Error> {
                if $validate(&s) {
                    Ok(Self(s))
                } else {
                    Err(DomainError::InvalidId { kind: $kind, value: s })
                }
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

/// Slug-like id: non-empty, <= 128 bytes, no whitespace/control chars, no empty or `..`
/// path segments (ids may contain `/` for nested notes).
fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
        && !s
            .split('/')
            .any(|seg| seg == ".." || seg == "." || seg.is_empty())
}

/// BibTeX key: ASCII alphanumerics plus `_ - : . +`, non-empty, <= 128 bytes.
fn is_citekey(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.' | '+'))
}

/// `H-` followed by 2..=6 ASCII digits.
fn is_hypothesis_id(s: &str) -> bool {
    s.strip_prefix("H-")
        .is_some_and(|d| (2..=6).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit()))
}

string_id!(
    /// Workspace identifier (slug of the folder name, unique per install).
    WorkspaceId,
    "workspace",
    is_slug
);
string_id!(
    /// Experiment run identifier (folder or file stem under `experiments/`).
    RunId,
    "run",
    is_slug
);
string_id!(
    /// Agent session identifier.
    SessionId,
    "session",
    is_slug
);
string_id!(
    /// Note identifier: workspace-relative path without extension, `/`-separated.
    NoteId,
    "note",
    is_slug
);
string_id!(
    /// BibTeX citation key, e.g. `vaswani2017attention`.
    CiteKey,
    "citekey",
    is_citekey
);
string_id!(
    /// Hypothesis identifier `H-<n>`, at least two digits (`H-01`, `H-127`).
    HypothesisId,
    "hypothesis",
    is_hypothesis_id
);

impl HypothesisId {
    /// Canonical id for sequence number `n` (zero-padded to 2 digits). `n` must be < 10^6.
    pub fn from_number(n: u32) -> Result<Self, DomainError> {
        format!("H-{n:02}").parse()
    }

    /// Numeric part of the id.
    pub fn number(&self) -> u32 {
        // Validated: 2..=6 digits always fit in u32.
        self.0[2..].parse().unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hypothesis_id_accepts_canonical_forms() {
        for ok in ["H-01", "H-99", "H-127", "H-000001"] {
            assert!(ok.parse::<HypothesisId>().is_ok(), "{ok}");
        }
        let id = HypothesisId::from_number(3).expect("valid");
        assert_eq!(id.as_str(), "H-03");
        assert_eq!(HypothesisId::from_number(127).expect("valid").number(), 127);
        assert!(HypothesisId::from_number(10_000_000).is_err());
    }

    #[test]
    fn hypothesis_id_rejects_malformed() {
        for bad in ["", "H-1", "h-01", "H01", "H-0a", "H-1234567", "X-01"] {
            assert!(bad.parse::<HypothesisId>().is_err(), "{bad}");
        }
    }

    #[test]
    fn deserialisation_validates() {
        let id: HypothesisId = serde_json::from_str("\"H-07\"").expect("valid");
        assert_eq!(id.number(), 7);
        assert!(serde_json::from_str::<HypothesisId>("\"H-7\"").is_err());
        assert!(serde_json::from_str::<NoteId>("\"../secret\"").is_err());
        assert!(serde_json::from_str::<CiteKey>("\"a b\"").is_err());
        assert_eq!(serde_json::to_string(&id).expect("ser"), "\"H-07\"");
    }

    #[test]
    fn citekey_rules() {
        assert!("vaswani2017attention".parse::<CiteKey>().is_ok());
        assert!("he_2016-resnet:v2".parse::<CiteKey>().is_ok());
        assert!("doi:10.1000/x".parse::<CiteKey>().is_err());
        assert!("".parse::<CiteKey>().is_err());
    }

    #[test]
    fn slug_ids_reject_traversal_and_whitespace() {
        assert!("notes/topic/attention".parse::<NoteId>().is_ok());
        for bad in ["../etc", "a//b", "./x", "a\\b", "/abs", "trailing/"] {
            assert!(bad.parse::<NoteId>().is_err(), "{bad}");
        }
        assert!("run 1".parse::<RunId>().is_err());
        assert!("".parse::<WorkspaceId>().is_err());
    }
}
