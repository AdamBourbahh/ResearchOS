//! Jupyter notebook (nbformat 4) previews: cells and their saved outputs, reduced to text,
//! Markdown, images and errors. HTML and JavaScript outputs are never passed on; their
//! `text/plain` form is shown instead.

use std::path::Path;

use base64::Engine as _;
use core_domain::{
    FilePreview, NOTEBOOK_MAX_CELLS, NotebookCell, NotebookCellKind, NotebookOutput,
};
use serde_json::Value;

use crate::{Result, StorageError};

/// Notebooks larger than this are not parsed (they are mostly embedded images).
pub(crate) const MAX_NOTEBOOK_BYTES: u64 = 64 * 1024 * 1024;
/// Longest text kept per output (long training logs).
const MAX_OUTPUT_TEXT: usize = 64 * 1024;

/// `source` / `text` fields are a string or a list of lines.
fn joined(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(lines)) => lines.iter().filter_map(Value::as_str).collect(),
        _ => String::new(),
    }
}

fn capped(mut text: String) -> String {
    if text.len() > MAX_OUTPUT_TEXT {
        let mut cut = MAX_OUTPUT_TEXT;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n… output truncated");
    }
    text
}

/// Remove ANSI escape sequences (`ESC [ ... letter`), which IPython tracebacks are full of.
fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn rich_output(data: &Value) -> Option<NotebookOutput> {
    for (mime, kind) in [
        ("image/png", "png"),
        ("image/jpeg", "jpeg"),
        ("image/gif", "gif"),
    ] {
        let b64: String = joined(data.get(mime)).split_whitespace().collect();
        if !b64.is_empty() {
            return Some(NotebookOutput::Image {
                url: format!("data:image/{kind};base64,{b64}"),
            });
        }
    }
    let svg = joined(data.get("image/svg+xml"));
    if !svg.is_empty() {
        return Some(NotebookOutput::Image {
            url: format!(
                "data:image/svg+xml;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(svg)
            ),
        });
    }
    let markdown = joined(data.get("text/markdown"));
    if !markdown.is_empty() {
        return Some(NotebookOutput::Markdown {
            text: capped(markdown),
        });
    }
    let latex = joined(data.get("text/latex"));
    if !latex.is_empty() {
        return Some(NotebookOutput::Markdown {
            text: capped(latex),
        });
    }
    let plain = joined(data.get("text/plain"));
    (!plain.is_empty()).then(|| NotebookOutput::Text {
        text: capped(plain),
        stream: None,
    })
}

fn output(v: &Value) -> Option<NotebookOutput> {
    match v.get("output_type")?.as_str()? {
        "stream" => Some(NotebookOutput::Text {
            text: capped(joined(v.get("text"))),
            stream: v.get("name").and_then(Value::as_str).map(str::to_owned),
        }),
        "execute_result" | "display_data" => rich_output(v.get("data")?),
        "error" => Some(NotebookOutput::Error {
            name: v
                .get("ename")
                .and_then(Value::as_str)
                .unwrap_or("Error")
                .to_owned(),
            value: v
                .get("evalue")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            traceback: capped(strip_ansi(
                &v.get("traceback")
                    .and_then(Value::as_array)
                    .map(|lines| {
                        lines
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default(),
            )),
        }),
        _ => None,
    }
}

/// Parse notebook JSON text into a preview.
pub(crate) fn parse(text: &str) -> Result<FilePreview> {
    let doc: Value = serde_json::from_str(text)?;
    let cells = doc
        .get("cells")
        .and_then(Value::as_array)
        .ok_or_else(|| StorageError::Invalid("not a Jupyter notebook (no cells)".into()))?;
    let language = doc
        .pointer("/metadata/kernelspec/language")
        .or_else(|| doc.pointer("/metadata/language_info/name"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let out = cells
        .iter()
        .take(NOTEBOOK_MAX_CELLS)
        .map(|cell| {
            let kind = match cell.get("cell_type").and_then(Value::as_str) {
                Some("markdown") => NotebookCellKind::Markdown,
                Some("code") => NotebookCellKind::Code,
                _ => NotebookCellKind::Raw,
            };
            NotebookCell {
                kind,
                source: joined(cell.get("source")),
                execution_count: cell
                    .get("execution_count")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
                outputs: cell
                    .get("outputs")
                    .and_then(Value::as_array)
                    .map(|o| o.iter().filter_map(output).collect())
                    .unwrap_or_default(),
            }
        })
        .collect();
    Ok(FilePreview::Notebook {
        language,
        cells: out,
        truncated: cells.len() > NOTEBOOK_MAX_CELLS,
    })
}

/// Cells and saved outputs of the notebook at `path` (images as `data:` URLs, no HTML).
pub fn preview(path: &Path) -> Result<FilePreview> {
    parse(&std::fs::read_to_string(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NB: &str = r##"{
      "nbformat": 4, "nbformat_minor": 5,
      "metadata": {"kernelspec": {"language": "python", "name": "python3"}},
      "cells": [
        {"cell_type": "markdown", "source": ["# Results\n", "Loss **drops**."]},
        {"cell_type": "code", "execution_count": 3, "source": "print('hi')\nx = 1",
         "outputs": [
           {"output_type": "stream", "name": "stdout", "text": ["hi\n"]},
           {"output_type": "execute_result", "data": {"text/plain": ["<DataFrame>"], "text/html": ["<script>alert(1)</script>"]}},
           {"output_type": "display_data", "data": {"image/png": "iVBORw0KGgo\nAAAA\n", "text/plain": "<Figure>"}},
           {"output_type": "display_data", "data": {"image/svg+xml": ["<svg/>"]}},
           {"output_type": "error", "ename": "ValueError", "evalue": "bad", "traceback": ["\u001b[0;31mValueError\u001b[0m: bad"]}
         ]},
        {"cell_type": "raw", "source": "raw text"}
      ]
    }"##;

    #[test]
    fn parses_cells_and_safe_outputs() {
        let FilePreview::Notebook {
            language,
            cells,
            truncated,
        } = parse(NB).expect("nb")
        else {
            panic!("notebook expected");
        };
        assert_eq!(language.as_deref(), Some("python"));
        assert!(!truncated);
        assert_eq!(cells.len(), 3);
        assert_eq!(cells[0].kind, NotebookCellKind::Markdown);
        assert_eq!(cells[0].source, "# Results\nLoss **drops**.");
        let code = &cells[1];
        assert_eq!(
            (code.kind, code.execution_count),
            (NotebookCellKind::Code, Some(3))
        );
        assert_eq!(
            code.outputs,
            [
                NotebookOutput::Text {
                    text: "hi\n".into(),
                    stream: Some("stdout".into())
                },
                NotebookOutput::Text {
                    text: "<DataFrame>".into(),
                    stream: None
                },
                NotebookOutput::Image {
                    url: "data:image/png;base64,iVBORw0KGgoAAAA".into()
                },
                NotebookOutput::Image {
                    url: "data:image/svg+xml;base64,PHN2Zy8+".into()
                },
                NotebookOutput::Error {
                    name: "ValueError".into(),
                    value: "bad".into(),
                    traceback: "ValueError: bad".into()
                },
            ]
        );
        assert_eq!(cells[2].kind, NotebookCellKind::Raw);
    }

    #[test]
    fn rejects_other_json_and_caps_long_output() {
        assert!(parse(r#"{"a": 1}"#).is_err());
        assert!(parse("not json").is_err());
        let long = "x".repeat(MAX_OUTPUT_TEXT + 10);
        let text = capped(long);
        assert!(text.ends_with("… output truncated"));
        assert!(text.len() < MAX_OUTPUT_TEXT + 40);
    }
}
