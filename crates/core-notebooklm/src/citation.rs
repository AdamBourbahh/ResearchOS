//! Where a NotebookLM citation points: the PDF page, notebook cell or text line of the
//! workspace file whose text contains the cited passage.

use std::fs;
use std::path::Path;

use core_domain::CitationTarget;

use crate::agent_context::{AgentContext, ExtractKind};

/// Lowercase words, punctuation dropped: tolerant of the reflowing NotebookLM applies.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Index of the first word of `needle` inside `hay` (both word lists).
fn find_words(hay: &[String], needle: &[String]) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Word offset of the cited passage, trying its first 8, then 4 words.
fn locate_words(hay: &[String], cited: &str) -> Option<usize> {
    let needle = words(cited);
    [8, 4]
        .into_iter()
        .filter_map(|n| {
            let n = n.min(needle.len());
            (n > 0).then(|| find_words(hay, &needle[..n])).flatten()
        })
        .next()
}

/// 1-based number of the last `--- {marker} N` line at or before `word` in `text`.
fn marker_before(text: &str, marker: &str, cited: &str) -> Option<u32> {
    let mut seen = 0_usize;
    let mut current = None;
    let mut lines = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(&format!("--- {marker} ")) {
            current = rest
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|n| n.parse::<u32>().ok());
        }
        let w = words(line);
        lines.push((seen, current));
        seen += w.len();
    }
    let all = words(text);
    let at = locate_words(&all, cited)?;
    lines
        .iter()
        .rev()
        .find(|(start, _)| *start <= at)
        .and_then(|(_, page)| *page)
}

/// Locate `cited` in workspace file `rel` (falls back to the bare path when not found).
pub fn locate(root: &Path, rel: &str, cited: &str) -> CitationTarget {
    let mut target = CitationTarget {
        path: rel.to_owned(),
        line: None,
        page: None,
        cell: None,
    };
    match ExtractKind::of(rel) {
        Some(kind @ (ExtractKind::Pdf | ExtractKind::Notebook)) => {
            let ctx = AgentContext::new(root);
            let extract = fs::read_to_string(ctx.extract_path(rel))
                .ok()
                .or_else(|| crate::agent_context::extract(&root.join(rel), kind).ok());
            if let Some(text) = extract {
                if kind == ExtractKind::Pdf {
                    target.page = marker_before(&text, "PAGE", cited);
                } else {
                    target.cell = marker_before(&text, "CELL", cited);
                }
            }
        }
        _ => {
            if let Ok(text) = fs::read_to_string(root.join(rel)) {
                let mut offsets = Vec::new();
                let mut all = Vec::new();
                for line in text.lines() {
                    offsets.push(all.len());
                    all.extend(words(line));
                }
                if let Some(at) = locate_words(&all, cited) {
                    let line = offsets.iter().rposition(|start| *start <= at).unwrap_or(0);
                    target.line = u32::try_from(line + 1).ok();
                }
            }
        }
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_files_resolve_to_a_line() {
        let dir = tempfile::tempdir().expect("tmp");
        fs::write(
            dir.path().join("waves.md"),
            "# Waves\n\nIntro.\nThe speed of sound in air is about\n343 m/s at 20 °C.\n",
        )
        .expect("w");
        let t = locate(
            dir.path(),
            "waves.md",
            "speed of sound in air is about 343 m/s",
        );
        assert_eq!(t.line, Some(4));
        assert_eq!(locate(dir.path(), "waves.md", "nowhere at all").line, None);
    }

    #[test]
    fn extracts_resolve_pages_and_cells() {
        let dir = tempfile::tempdir().expect("tmp");
        let ctx = AgentContext::new(dir.path());
        let page = ctx.extract_path("paper.pdf");
        fs::create_dir_all(page.parent().expect("parent")).expect("mkdir");
        fs::write(
            &page,
            "--- PAGE 1 ---\nAbstract text.\n\n--- PAGE 2 ---\nWe show that attention is all you need for translation.\n",
        )
        .expect("w");
        fs::write(dir.path().join("paper.pdf"), "x").expect("pdf");
        let t = locate(dir.path(), "paper.pdf", "attention is all you need");
        assert_eq!(t.page, Some(2));
        let cells = ctx.extract_path("fit.ipynb");
        fs::write(
            &cells,
            "--- CELL 1 (markdown) ---\n# Fit\n\n--- CELL 2 (code) ---\n```python\nmodel.fit(x, y)\n```\n",
        )
        .expect("w");
        fs::write(dir.path().join("fit.ipynb"), "{}").expect("nb");
        assert_eq!(
            locate(dir.path(), "fit.ipynb", "model fit x y").cell,
            Some(2)
        );
    }
}
