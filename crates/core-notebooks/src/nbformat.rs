//! Lossless nbformat v4 editing: the notebook stays a JSON value; only the cells' type,
//! source, outputs and execution count are rewritten, so metadata, attachments and unknown
//! fields written by Jupyter or VS Code survive. Saved like nbformat: sorted keys, one-space
//! indent, trailing newline.

use std::collections::HashSet;
use std::path::Path;

use core_domain::{NbCell, NbCellType};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::{NotebookError, Result};

/// Notebooks larger than this are not opened for editing.
pub const MAX_NOTEBOOK_BYTES: u64 = 64 * 1024 * 1024;

fn joined(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(lines)) => lines.iter().filter_map(Value::as_str).collect(),
        _ => String::new(),
    }
}

/// nbformat multiline string: a list of lines, each but the last keeping its `\n`.
pub fn split_lines(text: &str) -> Value {
    Value::Array(
        text.split_inclusive('\n')
            .map(|l| Value::String(l.to_owned()))
            .collect(),
    )
}

fn cell_type(v: &Value) -> NbCellType {
    match v.get("cell_type").and_then(Value::as_str) {
        Some("markdown") => NbCellType::Markdown,
        Some("raw") => NbCellType::Raw,
        _ => NbCellType::Code,
    }
}

fn type_name(t: NbCellType) -> &'static str {
    match t {
        NbCellType::Markdown => "markdown",
        NbCellType::Code => "code",
        NbCellType::Raw => "raw",
    }
}

fn new_id(taken: &HashSet<String>) -> String {
    loop {
        let id: String = uuid::Uuid::new_v4().simple().to_string()[..8].to_owned();
        if !taken.contains(&id) {
            return id;
        }
    }
}

/// An open notebook: the full JSON plus the ids its cells are known by.
#[derive(Debug, Clone, PartialEq)]
pub struct Notebook {
    value: Value,
}

impl Notebook {
    pub fn parse(text: &str) -> Result<Self> {
        let value: Value =
            serde_json::from_str(text).map_err(|e| NotebookError::Parse(e.to_string()))?;
        if !value.is_object() || value.get("nbformat").and_then(Value::as_u64) != Some(4) {
            return Err(NotebookError::Parse(
                "only nbformat 4 notebooks can be edited".into(),
            ));
        }
        let mut nb = Self { value };
        nb.ensure_ids();
        Ok(nb)
    }

    /// An empty Python notebook.
    pub fn empty() -> Self {
        let mut nb = Self {
            value: json!({
                "cells": [],
                "metadata": {
                    "kernelspec": {"display_name": "Python 3", "language": "python", "name": "python3"},
                    "language_info": {"name": "python"}
                },
                "nbformat": 4,
                "nbformat_minor": 5
            }),
        };
        nb.ensure_ids();
        nb
    }

    pub fn read(path: &Path) -> Result<Self> {
        if std::fs::metadata(path)?.len() > MAX_NOTEBOOK_BYTES {
            return Err(NotebookError::Invalid(
                "notebook is larger than 64 MiB".into(),
            ));
        }
        Self::parse(&std::fs::read_to_string(path)?)
    }

    fn cells_mut(&mut self) -> &mut Vec<Value> {
        let obj = self
            .value
            .as_object_mut()
            .unwrap_or_else(|| unreachable!("checked in parse"));
        let cells = obj
            .entry("cells")
            .or_insert_with(|| Value::Array(Vec::new()));
        if !cells.is_array() {
            *cells = Value::Array(Vec::new());
        }
        cells
            .as_array_mut()
            .unwrap_or_else(|| unreachable!("just made an array"))
    }

    fn cells(&self) -> &[Value] {
        self.value
            .get("cells")
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    }

    /// Give every cell a unique nbformat 4.5 id (and bump `nbformat_minor` to 5 when needed).
    fn ensure_ids(&mut self) {
        let mut taken = HashSet::new();
        for cell in self.cells_mut() {
            let id = cell.get("id").and_then(Value::as_str).map(str::to_owned);
            let id = match id {
                Some(id) if !id.is_empty() && !taken.contains(&id) => id,
                _ => {
                    let id = new_id(&taken);
                    if let Some(obj) = cell.as_object_mut() {
                        obj.insert("id".into(), Value::String(id.clone()));
                    }
                    id
                }
            };
            taken.insert(id);
        }
        // Cell ids exist since nbformat 4.5.
        let minor = self
            .value
            .get("nbformat_minor")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if minor < 5
            && let Some(obj) = self.value.as_object_mut()
        {
            obj.insert("nbformat_minor".into(), json!(5));
        }
    }

    pub fn language(&self) -> Option<String> {
        let meta = self.value.get("metadata")?;
        meta.get("kernelspec")
            .and_then(|k| k.get("language"))
            .or_else(|| meta.get("language_info").and_then(|l| l.get("name")))
            .and_then(Value::as_str)
            .map(str::to_owned)
    }

    /// The cells as the editor sees them.
    pub fn cells_view(&self) -> Vec<NbCell> {
        self.cells()
            .iter()
            .map(|c| NbCell {
                id: c
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                cell_type: cell_type(c),
                source: joined(c.get("source")),
                execution_count: c
                    .get("execution_count")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
                outputs: c
                    .get("outputs")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            })
            .collect()
    }

    /// Replace the cells with `cells` (in this order). Cells keep everything they had in the
    /// file except type, source, outputs and execution count; new ids become new cells.
    pub fn set_cells(&mut self, cells: &[NbCell]) -> Result<()> {
        let mut seen = HashSet::new();
        for c in cells {
            if c.id.trim().is_empty() || !seen.insert(c.id.as_str()) {
                return Err(NotebookError::Invalid(format!(
                    "duplicate or empty cell id {:?}",
                    c.id
                )));
            }
            if let Some(bad) = c
                .outputs
                .iter()
                .find(|o| o.get("output_type").and_then(Value::as_str).is_none())
            {
                return Err(NotebookError::Invalid(format!(
                    "output without output_type: {bad}"
                )));
            }
        }
        let old: Vec<Value> = std::mem::take(self.cells_mut());
        let mut next = Vec::with_capacity(cells.len());
        for c in cells {
            let mut obj: Map<String, Value> = old
                .iter()
                .find(|o| o.get("id").and_then(Value::as_str) == Some(c.id.as_str()))
                .and_then(|o| o.as_object().cloned())
                .unwrap_or_else(|| {
                    let mut m = Map::new();
                    m.insert("metadata".into(), json!({}));
                    m
                });
            obj.insert("id".into(), Value::String(c.id.clone()));
            obj.insert(
                "cell_type".into(),
                Value::String(type_name(c.cell_type).into()),
            );
            obj.insert("source".into(), split_lines(&c.source));
            obj.entry("metadata").or_insert_with(|| json!({}));
            if c.cell_type == NbCellType::Code {
                obj.insert("outputs".into(), Value::Array(c.outputs.clone()));
                obj.insert(
                    "execution_count".into(),
                    c.execution_count.map_or(Value::Null, |n| json!(n)),
                );
            } else {
                obj.remove("outputs");
                obj.remove("execution_count");
            }
            next.push(Value::Object(obj));
        }
        *self.cells_mut() = next;
        Ok(())
    }

    /// The file text, formatted like nbformat (sorted keys, 1-space indent, final newline).
    pub fn to_text(&self) -> Result<String> {
        let mut buf = Vec::new();
        let fmt = serde_json::ser::PrettyFormatter::with_indent(b" ");
        let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
        self.value
            .serialize(&mut ser)
            .map_err(|e| NotebookError::Parse(e.to_string()))?;
        let mut text = String::from_utf8(buf).map_err(|e| NotebookError::Parse(e.to_string()))?;
        text.push('\n');
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NB: &str = r##"{
 "cells": [
  {"cell_type": "markdown", "metadata": {"tags": ["intro"]}, "source": ["# Fit\n", "Loss."], "attachments": {"a.png": {"image/png": "AAAA"}}},
  {"cell_type": "code", "execution_count": 2, "metadata": {"collapsed": true}, "outputs": [{"output_type": "stream", "name": "stdout", "text": ["1\n"]}], "source": "print(1)"}
 ],
 "metadata": {"kernelspec": {"language": "python", "name": "python3"}, "vscode": {"interpreter": {"hash": "abc"}}},
 "nbformat": 4,
 "nbformat_minor": 2,
 "custom_top_level": {"keep": true}
}"##;

    #[test]
    fn old_notebooks_get_ids_and_keep_everything_else() {
        let nb = Notebook::parse(NB).expect("parse");
        let cells = nb.cells_view();
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0].cell_type, NbCellType::Markdown);
        assert_eq!(cells[0].source, "# Fit\nLoss.");
        assert_eq!(cells[1].execution_count, Some(2));
        assert_eq!(cells[1].outputs.len(), 1);
        assert_ne!(cells[0].id, cells[1].id);
        assert_eq!(nb.language().as_deref(), Some("python"));
        let text = nb.to_text().expect("text");
        assert!(text.contains("\"nbformat_minor\": 5"));
        assert!(text.contains("\"custom_top_level\""));
        assert!(text.contains("\"vscode\""));
        assert!(text.contains("\"attachments\""));
        assert!(text.ends_with("}\n"));
        assert!(
            text.starts_with("{\n \"cells\": [\n  {"),
            "1-space indent: {text}"
        );
    }

    #[test]
    fn set_cells_edits_reorders_inserts_and_drops_outputs_of_markdown() {
        let mut nb = Notebook::parse(NB).expect("parse");
        let mut cells = nb.cells_view();
        let (md, code) = (cells[0].clone(), cells[1].clone());
        cells = vec![
            NbCell {
                source: "print(2)\nx = 1".into(),
                execution_count: Some(5),
                outputs: vec![json!({"output_type": "stream", "name": "stdout", "text": "2\n"})],
                ..code.clone()
            },
            NbCell {
                id: "newcell1".into(),
                cell_type: NbCellType::Markdown,
                source: "## New".into(),
                execution_count: None,
                outputs: vec![],
            },
            NbCell {
                cell_type: NbCellType::Raw,
                ..md
            },
        ];
        nb.set_cells(&cells).expect("set");
        let v: Value = serde_json::from_str(&nb.to_text().expect("text")).expect("json");
        let out = v["cells"].as_array().expect("cells");
        assert_eq!(out[0]["source"], json!(["print(2)\n", "x = 1"]));
        assert_eq!(
            out[0]["metadata"],
            json!({"collapsed": true}),
            "metadata kept"
        );
        assert_eq!(out[0]["execution_count"], json!(5));
        assert_eq!(out[1]["id"], json!("newcell1"));
        assert!(out[1].get("outputs").is_none());
        assert_eq!(out[2]["cell_type"], json!("raw"));
        assert_eq!(out[2]["attachments"]["a.png"]["image/png"], json!("AAAA"));
        assert_eq!(
            Notebook::parse(&nb.to_text().expect("t"))
                .expect("re")
                .cells_view(),
            cells
        );
    }

    #[test]
    fn invalid_input_is_rejected() {
        assert!(Notebook::parse("{\"nbformat\": 3}").is_err());
        assert!(Notebook::parse("not json").is_err());
        let mut nb = Notebook::empty();
        let dup = NbCell {
            id: "a".into(),
            cell_type: NbCellType::Code,
            source: String::new(),
            execution_count: None,
            outputs: vec![],
        };
        assert!(nb.set_cells(&[dup.clone(), dup.clone()]).is_err());
        let bad = NbCell {
            outputs: vec![json!({"text": "x"})],
            ..dup
        };
        assert!(nb.set_cells(&[bad]).is_err());
    }
}
