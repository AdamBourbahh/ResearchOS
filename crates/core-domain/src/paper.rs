//! Literature entities: papers (from `.bib` + metadata sidecars) and PDF highlights.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{CiteKey, EntityRef, UnixMillis};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Author {
    pub family: String,
    #[serde(default)]
    pub given: Option<String>,
}

impl Author {
    /// "Vaswani, A." style short form.
    pub fn short(&self) -> String {
        match self.given.as_deref().and_then(|g| g.chars().next()) {
            Some(initial) => format!("{}, {initial}.", self.family),
            None => self.family.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Paper {
    pub cite_key: CiteKey,
    pub title: String,
    #[serde(default)]
    pub authors: Vec<Author>,
    #[serde(default)]
    pub year: Option<u16>,
    #[serde(default)]
    pub venue: Option<String>,
    #[serde(default)]
    pub doi: Option<String>,
    #[serde(default)]
    pub arxiv_id: Option<String>,
    /// Workspace-relative path of the local PDF, if any.
    #[serde(default)]
    pub pdf_path: Option<String>,
    #[serde(default, rename = "abstract")]
    pub abstract_text: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[ts(type = "number")]
    pub added: UnixMillis,
}

impl Paper {
    /// "Vaswani et al. (2017)" style label for chips and graph nodes.
    pub fn label(&self) -> String {
        let who = match self.authors.as_slice() {
            [] => self.cite_key.to_string(),
            [a] => a.family.clone(),
            [a, b] => format!("{} & {}", a.family, b.family),
            [a, ..] => format!("{} et al.", a.family),
        };
        match self.year {
            Some(y) => format!("{who} ({y})"),
            None => who,
        }
    }
}

/// Rectangle in page-normalised coordinates (0..1, origin top-left), zoom independent.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn is_normalised(&self) -> bool {
        let in01 = |v: f32| (0.0..=1.0).contains(&v);
        in01(self.x)
            && in01(self.y)
            && self.w > 0.0
            && self.h > 0.0
            && in01(self.x + self.w)
            && in01(self.y + self.h)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Highlight {
    pub id: String,
    pub paper: CiteKey,
    /// 1-based page number.
    pub page: u32,
    pub rects: Vec<Rect>,
    pub text: String,
    #[serde(default)]
    pub note: Option<String>,
    /// Entities this passage is linked to (notes, hypotheses, SOTA cells).
    #[serde(default)]
    pub links: Vec<EntityRef>,
    #[ts(type = "number")]
    pub created: UnixMillis,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn author(f: &str, g: Option<&str>) -> Author {
        Author {
            family: f.into(),
            given: g.map(Into::into),
        }
    }

    #[test]
    fn labels() {
        let mut p = Paper {
            cite_key: "vaswani2017".parse().expect("key"),
            title: "Attention Is All You Need".into(),
            authors: vec![],
            year: Some(2017),
            venue: None,
            doi: None,
            arxiv_id: Some("1706.03762".into()),
            pdf_path: None,
            abstract_text: None,
            tags: vec![],
            added: 0,
        };
        assert_eq!(p.label(), "vaswani2017 (2017)");
        p.authors = vec![author("Vaswani", Some("Ashish"))];
        assert_eq!(p.label(), "Vaswani (2017)");
        p.authors.push(author("Shazeer", None));
        assert_eq!(p.label(), "Vaswani & Shazeer (2017)");
        p.authors.push(author("Parmar", None));
        assert_eq!(p.label(), "Vaswani et al. (2017)");
        assert_eq!(p.authors[0].short(), "Vaswani, A.");
        let json = serde_json::to_string(&p).expect("ser");
        assert!(json.contains("\"abstract\":null"));
        assert_eq!(serde_json::from_str::<Paper>(&json).expect("de"), p);
    }

    #[test]
    fn rect_normalisation() {
        assert!(
            Rect {
                x: 0.1,
                y: 0.2,
                w: 0.5,
                h: 0.02
            }
            .is_normalised()
        );
        assert!(
            !Rect {
                x: 0.9,
                y: 0.2,
                w: 0.5,
                h: 0.02
            }
            .is_normalised()
        );
        assert!(
            !Rect {
                x: 0.1,
                y: 0.2,
                w: 0.0,
                h: 0.02
            }
            .is_normalised()
        );
    }
}
