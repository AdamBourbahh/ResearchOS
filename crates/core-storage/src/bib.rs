//! Reading one `.bib` file for the index (via `core-parse`).

use std::path::Path;

use core_domain::Paper;

/// `.bib` files larger than this are ignored.
const MAX_BIB_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug)]
pub(crate) struct BibRow {
    /// Workspace-relative path, `/`-separated.
    pub rel: String,
    pub papers: Vec<Paper>,
    pub mtime_ms: i64,
    pub size: i64,
}

/// True for `*.bib` paths (any case).
pub(crate) fn is_bib(rel: &str) -> bool {
    rel.rsplit_once('.')
        .is_some_and(|(stem, ext)| !stem.is_empty() && ext.eq_ignore_ascii_case("bib"))
}

/// Resolve a path written relative to the `.bib` file into a workspace-relative path.
/// `None` when it climbs out of the workspace.
fn workspace_relative(bib_rel: &str, path: &str) -> Option<String> {
    if path.starts_with('/') || path.starts_with('\\') || path.contains(':') || path.contains('\\')
    {
        return None;
    }
    let mut parts: Vec<&str> = bib_rel.split('/').collect();
    parts.pop(); // the file name
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

pub(crate) fn parse_row(rel: &str, text: &str, mtime_ms: i64, size: u64) -> BibRow {
    let mut papers = core_parse::parse_bibtex(text).entries;
    for p in &mut papers {
        p.pdf_path = p
            .pdf_path
            .as_deref()
            .and_then(|path| workspace_relative(rel, path));
    }
    BibRow {
        rel: rel.to_owned(),
        papers,
        mtime_ms,
        size: i64::try_from(size).unwrap_or(i64::MAX),
    }
}

/// Read and parse one `.bib` file. `None` when it cannot be read or is too large.
pub(crate) fn load(abs: &Path, rel: &str, mtime_ms: i64, size: u64) -> Option<BibRow> {
    if size > MAX_BIB_BYTES {
        return None;
    }
    let bytes = std::fs::read(abs).ok()?;
    Some(parse_row(
        rel,
        &String::from_utf8_lossy(&bytes),
        mtime_ms,
        size,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_bib_paths() {
        assert!(is_bib("refs.bib"));
        assert!(is_bib("a/b/REFS.BIB"));
        assert!(!is_bib(".bib"));
        assert!(!is_bib("refs.bibx"));
        assert!(!is_bib("notes.md"));
    }

    #[test]
    fn pdf_paths_become_workspace_relative() {
        assert_eq!(
            workspace_relative("refs.bib", "pdf/a.pdf").as_deref(),
            Some("pdf/a.pdf")
        );
        assert_eq!(
            workspace_relative("lit/refs.bib", "pdf/a.pdf").as_deref(),
            Some("lit/pdf/a.pdf")
        );
        assert_eq!(
            workspace_relative("lit/refs.bib", "../pdf/a.pdf").as_deref(),
            Some("pdf/a.pdf")
        );
        assert_eq!(workspace_relative("refs.bib", "../a.pdf"), None);
        assert_eq!(workspace_relative("lit/refs.bib", "../../a.pdf"), None);
    }

    #[test]
    fn rows_rewrite_pdf_paths() {
        let text = "@misc{a, title={A}, file={x.pdf}}\n@misc{b, title={B}, file={../../up.pdf}}";
        let row = parse_row("lit/refs.bib", text, 1, 10);
        assert_eq!(row.papers[0].pdf_path.as_deref(), Some("lit/x.pdf"));
        assert_eq!(row.papers[1].pdf_path, None);
        assert_eq!(row.size, 10);
    }

    #[test]
    fn load_reads_and_limits() {
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::write(dir.path().join("r.bib"), "@misc{k, title={T}}").expect("write");
        let row = load(&dir.path().join("r.bib"), "r.bib", 3, 19).expect("row");
        assert_eq!(row.papers.len(), 1);
        assert!(load(&dir.path().join("r.bib"), "r.bib", 3, MAX_BIB_BYTES + 1).is_none());
        assert!(load(&dir.path().join("missing.bib"), "missing.bib", 3, 1).is_none());
    }
}
