//! `<name>.notes.md` next to a workspace PDF: highlights and comments made in the PDF viewer
//! land there as Markdown with page references, so they are ordinary searchable notes.

use std::path::Path;

use crate::knowledge::atomic_write;
use crate::{Result, StorageError};

/// Workspace-relative notes file of `pdf_rel` (`lectures/w3.pdf` -> `lectures/w3.notes.md`).
pub fn notes_rel(pdf_rel: &str) -> Result<String> {
    let lower = pdf_rel.to_ascii_lowercase();
    let stem = pdf_rel
        .get(..pdf_rel.len().saturating_sub(4))
        .filter(|_| lower.ends_with(".pdf"))
        .ok_or_else(|| StorageError::Invalid(format!("{pdf_rel} is not a PDF")))?;
    Ok(format!("{stem}.notes.md"))
}

fn header(pdf_rel: &str) -> String {
    let name = pdf_rel.rsplit('/').next().unwrap_or(pdf_rel);
    format!("---\nsource: \"{pdf_rel}\"\n---\n# Notes: {name}\n")
}

/// The notes file of `pdf_rel`, created with a header when missing. Returns its path.
pub fn ensure(root: &Path, pdf_rel: &str) -> Result<String> {
    let rel = notes_rel(pdf_rel)?;
    let abs = root.join(&rel);
    if !abs.exists() {
        if !root.join(pdf_rel).is_file() {
            return Err(StorageError::NotFound(pdf_rel.to_owned()));
        }
        atomic_write(&abs, header(pdf_rel).as_bytes())?;
    }
    Ok(rel)
}

/// Append a highlight (`quote`, optional `comment`) from `page` of `pdf_rel`.
pub fn append(root: &Path, pdf_rel: &str, page: u32, quote: &str, comment: &str) -> Result<String> {
    let rel = ensure(root, pdf_rel)?;
    let abs = root.join(&rel);
    let mut text = std::fs::read_to_string(&abs)?;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("\n## p. {page}\n"));
    for line in quote.trim().lines() {
        text.push_str("> ");
        text.push_str(line.trim_end());
        text.push('\n');
    }
    let comment = comment.trim();
    if !comment.is_empty() {
        text.push('\n');
        text.push_str(comment);
        text.push('\n');
    }
    atomic_write(&abs, text.as_bytes())?;
    Ok(rel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_append_with_page_references() {
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::create_dir_all(dir.path().join("lectures")).expect("mkdir");
        std::fs::write(dir.path().join("lectures/w3.PDF"), "%PDF").expect("pdf");
        assert_eq!(
            notes_rel("lectures/w3.PDF").expect("rel"),
            "lectures/w3.notes.md"
        );
        assert!(notes_rel("a.md").is_err());
        let rel = append(
            dir.path(),
            "lectures/w3.PDF",
            3,
            "Wave equation\nu_tt = c^2 u_xx",
            "Derive this",
        )
        .expect("append");
        append(dir.path(), "lectures/w3.PDF", 5, "Boundary terms", "").expect("append");
        let text = std::fs::read_to_string(dir.path().join(rel)).expect("read");
        assert_eq!(
            text,
            "---\nsource: \"lectures/w3.PDF\"\n---\n# Notes: w3.PDF\n\n## p. 3\n> Wave equation\n> u_tt = c^2 u_xx\n\nDerive this\n\n## p. 5\n> Boundary terms\n"
        );
        assert!(ensure(dir.path(), "missing.pdf").is_err());
    }
}
