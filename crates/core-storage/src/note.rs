//! Minimal Markdown note parsing for Phase 1 (title + searchable body).

use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Files larger than this are indexed by title only.
pub(crate) const MAX_BODY_BYTES: u64 = 4 * 1024 * 1024;
/// How much of an oversized file is read to find its title.
const HEAD_BYTES: u64 = 64 * 1024;

pub(crate) struct ParsedNote {
    /// Workspace-relative path, `/`-separated.
    pub rel: String,
    pub id: String,
    pub title: String,
    pub body: String,
    pub mtime_ms: i64,
    pub size: i64,
}

/// Note id for a workspace-relative path: strips the `.md` extension (any case).
pub(crate) fn id_for_rel(rel: &str) -> Option<String> {
    let (stem, ext) = rel.rsplit_once('.')?;
    ext.eq_ignore_ascii_case("md").then(|| stem.to_owned())
}

/// Split off YAML frontmatter. Returns `(frontmatter, body)`.
fn split_frontmatter(text: &str) -> (Option<&str>, &str) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    match lines.next() {
        Some(first) if first.trim_end() == "---" => {}
        _ => return (None, text),
    }
    let mut offset = text.split_inclusive('\n').next().map_or(0, str::len);
    let fm_start = offset;
    for line in lines {
        if line.trim_end() == "---" {
            return (Some(&text[fm_start..offset]), &text[offset + line.len()..]);
        }
        offset += line.len();
    }
    (None, text)
}

fn unquote(s: &str) -> &str {
    let s = s.trim();
    for q in ['"', '\''] {
        if let Some(inner) = s.strip_prefix(q).and_then(|r| r.strip_suffix(q)) {
            return inner.trim();
        }
    }
    s
}

fn first_heading(body: &str) -> Option<String> {
    let mut in_fence = false;
    for line in body.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
        } else if !in_fence && let Some(h) = line.strip_prefix("# ") {
            let h = h.trim().trim_end_matches('#').trim();
            if !h.is_empty() {
                return Some(h.to_owned());
            }
        }
    }
    None
}

/// Title and FTS body of a note. Title: frontmatter `title:`, first `# ` heading, else
/// the file stem.
pub(crate) fn title_and_body<'a>(stem: &str, text: &'a str) -> (String, &'a str) {
    let (fm, body) = split_frontmatter(text);
    let from_fm = fm.and_then(|fm| {
        fm.lines().find_map(|l| {
            let v = unquote(l.strip_prefix("title:")?);
            (!v.is_empty()).then(|| v.to_owned())
        })
    });
    let title = from_fm
        .or_else(|| first_heading(body))
        .unwrap_or_else(|| stem.to_owned());
    (title, strip_leading_title_heading(body))
}

/// Drops a leading `# Heading` line (it is already the title), so snippets don't repeat it.
fn strip_leading_title_heading(body: &str) -> &str {
    let trimmed = body.trim_start_matches(['\n', '\r']);
    if !trimmed.starts_with("# ") {
        return body;
    }
    match trimmed.find('\n') {
        Some(i) => trimmed[i + 1..].trim_start_matches(['\n', '\r']),
        None => "",
    }
}

fn stem_of(id: &str) -> &str {
    id.rsplit('/').next().unwrap_or(id)
}

/// Read and parse one note. `None` when the id is invalid or the file cannot be read.
pub(crate) fn load(abs: &Path, rel: &str, mtime_ms: i64, size: u64) -> Option<ParsedNote> {
    let id = id_for_rel(rel)?;
    if id.parse::<core_domain::NoteId>().is_err() {
        return None;
    }
    let (title, body) = if size > MAX_BODY_BYTES {
        let mut buf = Vec::new();
        File::open(abs)
            .ok()?
            .take(HEAD_BYTES)
            .read_to_end(&mut buf)
            .ok()?;
        let text = String::from_utf8_lossy(&buf);
        (title_and_body(stem_of(&id), &text).0, String::new())
    } else {
        let bytes = std::fs::read(abs).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let (title, body) = title_and_body(stem_of(&id), &text);
        (title, body.to_owned())
    };
    Some(ParsedNote {
        rel: rel.to_owned(),
        id,
        title,
        body,
        mtime_ms,
        size: i64::try_from(size).unwrap_or(i64::MAX),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(text: &str) -> String {
        title_and_body("stem", text).0
    }

    #[test]
    fn frontmatter_title_wins() {
        assert_eq!(
            title("---\ntitle: Hello World\n---\n# Other\n"),
            "Hello World"
        );
        assert_eq!(title("---\ntitle: \"Quoted: yes\"\n---\n"), "Quoted: yes");
        assert_eq!(title("---\ntitle: 'Single'\n---\n"), "Single");
        assert_eq!(title("---\r\ntitle: Crlf\r\n---\r\nbody"), "Crlf");
    }

    #[test]
    fn heading_then_stem_fallbacks() {
        assert_eq!(title("intro\n# The Heading\n## sub"), "The Heading");
        assert_eq!(title("# Closed ##\n"), "Closed");
        assert_eq!(title("no heading here"), "stem");
        assert_eq!(title("---\ntags: [a]\n---\n# From Body"), "From Body");
        assert_eq!(title("---\ntitle:\n---\njust text"), "stem");
        assert_eq!(title("```\n# not a heading\n```\n"), "stem");
        assert_eq!(title("#nospace\n"), "stem");
    }

    #[test]
    fn unclosed_frontmatter_is_plain_text() {
        let (t, body) = title_and_body("stem", "---\ntitle: X\nno closing");
        assert_eq!(t, "stem");
        assert!(body.starts_with("---"));
    }

    #[test]
    fn body_excludes_leading_title_heading() {
        let (t, body) = title_and_body("s", "\n# Attention\n\nscaled dot product\n");
        assert_eq!((t.as_str(), body), ("Attention", "scaled dot product\n"));
        let (_, body) = title_and_body("s", "intro\n# Later heading\n");
        assert_eq!(body, "intro\n# Later heading\n");
        let (_, body) = title_and_body("s", "# Only");
        assert_eq!(body, "");
    }

    #[test]
    fn body_excludes_frontmatter() {
        let (_, body) = title_and_body("s", "---\ntitle: T\n---\nreal body\n");
        assert_eq!(body, "real body\n");
        let (_, body) = title_and_body("s", "\u{feff}---\ntitle: T\n---\nx");
        assert_eq!(body, "x");
    }

    #[test]
    fn ids_strip_extension() {
        assert_eq!(id_for_rel("a/b.md").as_deref(), Some("a/b"));
        assert_eq!(id_for_rel("A.MD").as_deref(), Some("A"));
        assert_eq!(id_for_rel("a.txt"), None);
        assert_eq!(id_for_rel("md"), None);
    }

    #[test]
    fn load_skips_invalid_ids_and_truncates_big_files() {
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::write(dir.path().join("my note.md"), "# x").expect("write");
        assert!(load(&dir.path().join("my note.md"), "my note.md", 0, 3).is_none());
        std::fs::write(dir.path().join("ok.md"), "# Big\nbody").expect("write");
        let n = load(&dir.path().join("ok.md"), "ok.md", 5, MAX_BODY_BYTES + 1).expect("note");
        assert_eq!(n.title, "Big");
        assert!(n.body.is_empty());
        let n = load(&dir.path().join("ok.md"), "ok.md", 5, 10).expect("note");
        assert_eq!(n.body, "body");
        assert_eq!(n.mtime_ms, 5);
    }
}
