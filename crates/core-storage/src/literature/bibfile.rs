//! Rebase the relative `file` links of an imported `.bib` to its new location.
//!
//! An imported bibliography is copied into `library/`, so a relative `file = {pdfs/a.pdf}`
//! would silently resolve next to the copy instead of next to the original. Links that
//! point inside the workspace are rewritten relative to the copy; links that point outside
//! become the absolute original path, which the reader never resolves (it only opens files
//! inside the workspace). Everything else in the file keeps its exact bytes.
use std::{
    collections::HashMap,
    ops::Range,
    path::{Component, Path, PathBuf},
};

use super::invalid;
use crate::Result;

/// Rewritten text, or `None` when no `file` field needs rebasing.
///
/// * `original_dir`: directory of the picked `.bib`.
/// * `root`: canonical workspace root.
/// * `copy_rel`: workspace-relative path of the copy, `/`-separated.
pub(super) fn rebase_file_links(
    text: &str,
    original_dir: &Path,
    root: &Path,
    copy_rel: &str,
) -> Result<Option<String>> {
    let entries = core_parse::parse_bibtex(text).entries;
    let mut wanted: HashMap<&str, (String, Option<String>)> = HashMap::new();
    for paper in &entries {
        let Some(link) = paper.pdf_path.as_deref() else {
            continue;
        };
        let target = normalise(&original_dir.join(link));
        let inside = target
            .canonicalize()
            .ok()
            .and_then(|canonical| {
                canonical
                    .strip_prefix(root)
                    .ok()
                    .map(|rel| rel.to_string_lossy().replace('\\', "/"))
            })
            .filter(|rel| !rel.is_empty());
        let value = match &inside {
            Some(rel) => {
                let depth = copy_rel.matches('/').count();
                format!("{}{rel}", "../".repeat(depth))
            }
            None => target.to_string_lossy().replace('\\', "/"),
        };
        wanted.insert(paper.cite_key.as_str(), (value, inside));
    }
    if wanted.is_empty() {
        return Ok(None);
    }
    let fields = file_fields(text).ok_or_else(|| invalid("Unable to rebase BibTeX file links"))?;
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (key, range) in fields {
        let Some((value, _)) = wanted.get(key.as_str()) else {
            continue;
        };
        if value.contains(['{', '}', '"', '\\']) {
            return Err(invalid(format!("Unable to rebase the file link of @{key}")));
        }
        out.push_str(&text[copied..range.start]);
        out.push_str(value);
        copied = range.end;
    }
    out.push_str(&text[copied..]);
    // The rewrite must resolve exactly as intended, or the import is refused.
    let rebased = crate::bib::parse_row(copy_rel, &out, 0, 0).papers;
    let resolved_ok = rebased.len() == entries.len()
        && rebased
            .iter()
            .all(|paper| match wanted.get(paper.cite_key.as_str()) {
                Some((_, inside)) => paper.pdf_path == *inside,
                None => true,
            });
    if !resolved_ok {
        return Err(invalid("Unable to rebase BibTeX file links"));
    }
    Ok(Some(out))
}

/// Lexically resolve `.` and `..` (the target may not exist).
fn normalise(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// `(entry key, byte range of the value inside its delimiters)` for every `file` field
/// whose value is one braced or quoted literal. `None` when the text cannot be scanned.
fn file_fields(text: &str) -> Option<Vec<(String, Range<usize>)>> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(at) = text[pos..].find('@').map(|i| pos + i) {
        let mut i = at + 1;
        let kind_start = i;
        while i < b.len() && b[i].is_ascii_alphabetic() {
            i += 1;
        }
        let kind = text[kind_start..i].to_ascii_lowercase();
        i = skip_ws(b, i);
        let Some(&open) = b.get(i) else { break };
        let close = match open {
            b'{' => b'}',
            b'(' => b')',
            _ => {
                pos = at + 1;
                continue;
            }
        };
        if matches!(kind.as_str(), "comment" | "preamble" | "string") || kind.is_empty() {
            pos = balanced_end(b, i, open, close)?;
            continue;
        }
        i += 1;
        let key_start = skip_ws(b, i);
        i = key_start;
        while i < b.len() && !matches!(b[i], b',' | b'}' | b')') && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        let key = text[key_start..i].to_owned();
        loop {
            while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b',') {
                i += 1;
            }
            match b.get(i) {
                None => return None,
                Some(&c) if c == close => {
                    i += 1;
                    break;
                }
                Some(_) => {}
            }
            let name_start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b"-_:.+".contains(&b[i])) {
                i += 1;
            }
            let name = &text[name_start..i];
            i = skip_ws(b, i);
            if name.is_empty() || b.get(i) != Some(&b'=') {
                return None;
            }
            i = skip_ws(b, i + 1);
            let mut parts = Vec::new();
            loop {
                let part_start = i;
                i = match b.get(i)? {
                    b'{' => balanced_end(b, i, b'{', b'}')?,
                    b'"' => quoted_end(b, i)?,
                    _ => {
                        while i < b.len()
                            && !matches!(b[i], b',' | b'#' | b'}' | b')')
                            && !b[i].is_ascii_whitespace()
                        {
                            i += 1;
                        }
                        i
                    }
                };
                parts.push(part_start..i);
                i = skip_ws(b, i);
                if b.get(i) == Some(&b'#') {
                    i = skip_ws(b, i + 1);
                } else {
                    break;
                }
            }
            if name.eq_ignore_ascii_case("file")
                && let [part] = parts.as_slice()
                && matches!(b[part.start], b'{' | b'"')
            {
                out.push((key.clone(), part.start + 1..part.end - 1));
            }
        }
        pos = i;
    }
    Some(out)
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// Index just past the delimiter closing the one at `start` (TeX escapes skipped).
fn balanced_end(b: &[u8], start: usize, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0_usize;
    let mut i = start;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            c if c == open => depth += 1,
            c if c == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Index just past the `"` closing the one at `start` (braces protect quotes).
fn quoted_end(b: &[u8], start: usize) -> Option<usize> {
    let mut depth = 0_usize;
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'{' => depth += 1,
            b'}' => depth = depth.checked_sub(1)?,
            b'"' if depth == 0 => return Some(i + 1),
            _ => {}
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_inside_the_workspace_are_rebased_and_outside_ones_neutralised() {
        let root = tempfile::tempdir().expect("workspace");
        let root_path = root.path().canonicalize().expect("canonical root");
        let shelf = root_path.join("shelf");
        std::fs::create_dir_all(shelf.join("pdfs")).expect("pdfs");
        std::fs::write(shelf.join("pdfs/a.pdf"), b"%PDF-").expect("pdf");
        let text = "% keep me\n@string{s = {x}}\n@article{inside,\n  title = {A},\n  FILE = {pdfs/a.pdf},\n  note = {kept}\n}\n@misc(outside, title = \"B\", file = \"../elsewhere/b.pdf\")\n@misc{plain, title={C}}\n";
        let out = rebase_file_links(text, &shelf, &root_path, "library/import-x.bib")
            .expect("rebased")
            .expect("changed");
        assert!(out.starts_with("% keep me\n@string{s = {x}}\n@article{inside,\n  title = {A},\n  FILE = {../shelf/pdfs/a.pdf},\n  note = {kept}\n}\n"));
        let rows = crate::bib::parse_row("library/import-x.bib", &out, 0, 0).papers;
        assert_eq!(rows[0].pdf_path.as_deref(), Some("shelf/pdfs/a.pdf"));
        assert_eq!(rows[1].pdf_path, None);
        assert!(out.contains("elsewhere/b.pdf\")"));
        assert!(out.ends_with("@misc{plain, title={C}}\n"));
    }

    #[test]
    fn bibliographies_without_relative_links_are_untouched() {
        let root = tempfile::tempdir().expect("workspace");
        let text = "@misc{k, title={T}, file={C:/abs/a.pdf}}\n";
        assert_eq!(
            rebase_file_links(text, root.path(), root.path(), "library/i.bib").expect("scan"),
            None
        );
    }

    #[test]
    fn scanner_handles_escapes_concatenation_and_quotes() {
        let text = r#"@misc{a, title = "x {"} y" # s, file = {p\}q.pdf}, x = 12}"#;
        let fields = file_fields(text).expect("scan");
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].0, "a");
        assert_eq!(&text[fields[0].1.clone()], r"p\}q.pdf");
        assert!(file_fields("@misc{a, title = {unclosed").is_none());
    }
}
