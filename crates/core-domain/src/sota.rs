//! Typed State-of-the-Art comparison matrices (stored as JSON in `sota/<name>.json`).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use ts_rs::TS;

use crate::{CiteKey, DomainError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SotaColumnType {
    Text,
    Number,
    /// Numeric metric; ranking uses the column's `higherIsBetter`.
    Metric,
    Bool,
    Url,
    /// Big-O style complexity, free text (`O(n^2)`).
    Complexity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SotaColumn {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub ty: SotaColumnType,
    #[serde(default)]
    pub unit: Option<String>,
    /// Only meaningful for `metric` columns (default true).
    #[serde(default)]
    pub higher_is_better: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
#[ts(export)]
pub enum CellValue {
    Empty,
    Text(String),
    Number(f64),
    Bool(bool),
    Url(String),
}

impl CellValue {
    fn fits(&self, ty: SotaColumnType) -> bool {
        use SotaColumnType as T;
        match self {
            Self::Empty => true,
            Self::Text(_) => matches!(ty, T::Text | T::Complexity),
            Self::Number(n) => matches!(ty, T::Number | T::Metric) && n.is_finite(),
            Self::Bool(_) => ty == T::Bool,
            Self::Url(_) => ty == T::Url,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SotaRow {
    pub paper: CiteKey,
    #[serde(default)]
    pub cells: BTreeMap<String, CellValue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SotaMatrix {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub columns: Vec<SotaColumn>,
    #[serde(default)]
    pub rows: Vec<SotaRow>,
}

impl SotaMatrix {
    fn err(&self, reason: String) -> DomainError {
        DomainError::InvalidSota {
            matrix: self.name.clone(),
            reason,
        }
    }

    pub fn column(&self, key: &str) -> Option<&SotaColumn> {
        self.columns.iter().find(|c| c.key == key)
    }

    /// Checks: unique column keys, unique row papers, every cell refers to a known column and
    /// its value matches the column type.
    pub fn validate(&self) -> Result<(), DomainError> {
        let mut keys = HashSet::new();
        for c in &self.columns {
            if c.key.is_empty() || !keys.insert(c.key.as_str()) {
                return Err(self.err(format!("duplicate or empty column key {:?}", c.key)));
            }
        }
        let mut papers = HashSet::new();
        for r in &self.rows {
            if !papers.insert(&r.paper) {
                return Err(self.err(format!("duplicate row {}", r.paper)));
            }
            for (k, v) in &r.cells {
                let col = self
                    .column(k)
                    .ok_or_else(|| self.err(format!("row {}: unknown column {k:?}", r.paper)))?;
                if !v.fits(col.ty) {
                    return Err(self.err(format!(
                        "row {}: value {v:?} does not fit column {k:?} ({:?})",
                        r.paper, col.ty
                    )));
                }
            }
        }
        Ok(())
    }

    /// Paper with the best numeric value in a `metric`/`number` column (ties: first row wins).
    pub fn best_in_column(&self, key: &str) -> Option<&CiteKey> {
        let col = self.column(key)?;
        let higher = col.higher_is_better.unwrap_or(true);
        let mut best: Option<(&CiteKey, f64)> = None;
        for r in &self.rows {
            if let Some(CellValue::Number(v)) = r.cells.get(key) {
                let better = match best {
                    None => true,
                    Some((_, b)) => {
                        if higher {
                            *v > b
                        } else {
                            *v < b
                        }
                    }
                };
                if better {
                    best = Some((&r.paper, *v));
                }
            }
        }
        best.map(|(p, _)| p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matrix() -> SotaMatrix {
        serde_json::from_str(
            r#"{
              "name":"imagenet-vit",
              "columns":[
                {"key":"method","label":"Method","type":"text"},
                {"key":"top1","label":"Top-1","type":"metric","unit":"%"},
                {"key":"gflops","label":"GFLOPs","type":"metric","higherIsBetter":false},
                {"key":"code","label":"Code","type":"url"}
              ],
              "rows":[
                {"paper":"dosovitskiy2020","cells":{"method":{"type":"text","value":"ViT-B/16"},"top1":{"type":"number","value":77.9},"gflops":{"type":"number","value":17.6}}},
                {"paper":"touvron2021","cells":{"method":{"type":"text","value":"DeiT-B"},"top1":{"type":"number","value":81.8},"gflops":{"type":"number","value":17.6}}},
                {"paper":"liu2021swin","cells":{"top1":{"type":"number","value":83.5},"gflops":{"type":"number","value":15.4},"code":{"type":"empty"}}}
              ]
            }"#,
        )
        .expect("de")
    }

    #[test]
    fn valid_matrix_and_ranking() {
        let m = matrix();
        assert_eq!(m.validate(), Ok(()));
        assert_eq!(
            m.best_in_column("top1").map(|k| k.as_str()),
            Some("liu2021swin")
        );
        assert_eq!(
            m.best_in_column("gflops").map(|k| k.as_str()),
            Some("liu2021swin")
        );
        assert_eq!(m.best_in_column("method"), None);
        assert_eq!(m.best_in_column("missing"), None);
        let back: SotaMatrix =
            serde_json::from_str(&serde_json::to_string(&m).expect("ser")).expect("de");
        assert_eq!(back, m);
    }

    #[test]
    fn validation_errors() {
        let mut m = matrix();
        m.rows[0]
            .cells
            .insert("top1".into(), CellValue::Text("high".into()));
        assert!(m.validate().is_err());

        let mut m = matrix();
        m.rows[0].cells.insert("nope".into(), CellValue::Empty);
        assert!(m.validate().is_err());

        let mut m = matrix();
        let dup = m.rows[0].clone();
        m.rows.push(dup);
        assert!(m.validate().is_err());

        let mut m = matrix();
        let col = m.columns[0].clone();
        m.columns.push(col);
        assert!(m.validate().is_err());

        let mut m = matrix();
        m.rows[0]
            .cells
            .insert("top1".into(), CellValue::Number(f64::NAN));
        assert!(m.validate().is_err());
    }
}
