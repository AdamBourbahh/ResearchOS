//! Reading and parsing one Markdown note for the index (via `core-parse`).

use std::fs::File;
use std::io::Read;
use std::path::Path;

use core_domain::LinkKind;

/// Files larger than this are indexed by title/aliases only (no body, no links).
pub(crate) const MAX_BODY_BYTES: u64 = 4 * 1024 * 1024;
/// How much of an oversized file is read to find its title.
const HEAD_BYTES: u64 = 64 * 1024;
/// Longest `links.context` stored.
pub(crate) const CONTEXT_CHARS: usize = 200;

/// One indexed outgoing reference.
#[derive(Debug, Clone)]
pub(crate) struct LinkRow {
    pub kind: LinkKind,
    /// Raw target (`@key` for citations).
    pub dst: String,
    pub heading: Option<String>,
    pub line: u32,
    pub col: u32,
    pub context: String,
}

/// A parsed note ready to be written to the index.
#[derive(Debug)]
pub(crate) struct NoteRow {
    /// Workspace-relative path, `/`-separated.
    pub rel: String,
    pub id: String,
    pub title: String,
    pub aliases: Vec<String>,
    pub tags: Vec<String>,
    pub properties: Vec<(String, String, Option<String>)>,
    pub links: Vec<LinkRow>,
    pub cards: Vec<core_parse::StudyDirective>,
    /// Planner view when the file is a task (`planner/tasks/*.md`, frontmatter `type: task`).
    pub task: Option<Box<crate::planner::TaskRow>>,
    /// Plain text for full-text search.
    pub body: String,
    pub mtime_ms: i64,
    pub size: i64,
}

/// Note id for a workspace-relative path: strips the `.md` extension (any case).
pub(crate) fn id_for_rel(rel: &str) -> Option<String> {
    let (stem, ext) = rel.rsplit_once('.')?;
    ext.eq_ignore_ascii_case("md").then(|| stem.to_owned())
}

pub(crate) fn stem_of(id: &str) -> &str {
    id.rsplit('/').next().unwrap_or(id)
}

/// Lowercased resolution key of a link target: no `|alias`, no `#heading`, no `.md`,
/// `/`-separated.
pub(crate) fn target_key(raw: &str) -> String {
    let t = raw.split('|').next().unwrap_or("");
    let t = t.split('#').next().unwrap_or("");
    let t = t.trim().replace('\\', "/");
    let t = t.trim_start_matches("./");
    let t = match t.len().checked_sub(3) {
        Some(cut) if t.is_char_boundary(cut) && t[cut..].eq_ignore_ascii_case(".md") => &t[..cut],
        _ => t,
    };
    t.to_lowercase()
}

/// `(key, rank)` pairs a note can be resolved by; one entry per distinct key (lowest rank).
/// rank: 0 id, 1 stem, 2 title, 3 alias.
pub(crate) fn note_keys(id: &str, title: &str, aliases: &[String]) -> Vec<(String, u8)> {
    let mut out: Vec<(String, u8)> = Vec::with_capacity(3 + aliases.len());
    let candidates = [(id, 0_u8), (stem_of(id), 1), (title, 2)]
        .into_iter()
        .chain(aliases.iter().map(|a| (a.as_str(), 3)));
    for (raw, rank) in candidates {
        let key = raw.trim().to_lowercase();
        if !key.is_empty() && !out.iter().any(|(k, _)| *k == key) {
            out.push((key, rank));
        }
    }
    out
}

/// The line text trimmed to `CONTEXT_CHARS` chars around the token at 1-based char column
/// `col` spanning `len` chars.
pub(crate) fn context_around(line: &str, col: u32, len: u32) -> String {
    let line = line.trim_end_matches('\r');
    let total = line.chars().count();
    if total <= CONTEXT_CHARS {
        return line.trim().to_owned();
    }
    let centre = (col as usize).saturating_sub(1) + (len as usize) / 2;
    let start = centre
        .saturating_sub(CONTEXT_CHARS / 2)
        .min(total - CONTEXT_CHARS);
    line.chars()
        .skip(start)
        .take(CONTEXT_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Build a `NoteRow` from note text. `None` when `rel` does not map to a valid note id.
pub(crate) fn parse_row(
    rel: &str,
    text: &str,
    mtime_ms: i64,
    size: u64,
    head_only: bool,
) -> Option<NoteRow> {
    let id = id_for_rel(rel)?;
    if id.parse::<core_domain::NoteId>().is_err() {
        return None;
    }
    let parsed = core_parse::parse_note(text);
    let title = parsed
        .title
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| stem_of(&id).to_owned());
    let (links, body, tags) = if head_only {
        (Vec::new(), String::new(), parsed.tags)
    } else {
        let lines: Vec<&str> = text
            .strip_prefix('\u{feff}')
            .unwrap_or(text)
            .split('\n')
            .collect();
        let links = parsed
            .links
            .iter()
            .map(|l| LinkRow {
                kind: l.kind,
                dst: match l.kind {
                    LinkKind::Cite => format!("@{}", l.target),
                    LinkKind::Wikilink | LinkKind::Transclude if l.target.is_empty() => id.clone(),
                    _ => l.target.clone(),
                },
                heading: l.heading.clone(),
                line: l.line,
                col: l.col,
                context: lines
                    .get((l.line as usize).saturating_sub(1))
                    .map(|line| context_around(line, l.col, l.len))
                    .unwrap_or_default(),
            })
            .collect();
        (links, parsed.plain_text, parsed.tags)
    };
    let task = (!head_only && rel.starts_with(crate::planner::TASKS_PREFIX))
        .then(|| crate::planner::parse_task(text, stem_of(&id)).map(Box::new))
        .flatten();
    Some(NoteRow {
        task,
        cards: if head_only {
            Vec::new()
        } else {
            core_parse::parse_study(text)
        },
        rel: rel.to_owned(),
        id,
        title,
        aliases: parsed.aliases,
        tags,
        properties: parsed.properties,
        links,
        body,
        mtime_ms,
        size: i64::try_from(size).unwrap_or(i64::MAX),
    })
}

/// Read and parse one note. `None` when the id is invalid or the file cannot be read.
pub(crate) fn load(abs: &Path, rel: &str, mtime_ms: i64, size: u64) -> Option<NoteRow> {
    id_for_rel(rel)?;
    if size > MAX_BODY_BYTES {
        let mut buf = Vec::new();
        File::open(abs)
            .ok()?
            .take(HEAD_BYTES)
            .read_to_end(&mut buf)
            .ok()?;
        return parse_row(rel, &String::from_utf8_lossy(&buf), mtime_ms, size, true);
    }
    let bytes = std::fs::read(abs).ok()?;
    parse_row(rel, &String::from_utf8_lossy(&bytes), mtime_ms, size, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(rel: &str, text: &str) -> NoteRow {
        parse_row(rel, text, 7, text.len() as u64, false).expect("row")
    }

    #[test]
    fn title_comes_from_frontmatter_then_h1_then_stem() {
        assert_eq!(
            row("a/b.md", "---\ntitle: Hello World\n---\n# Other\n").title,
            "Hello World"
        );
        assert_eq!(row("a/b.md", "# From H1\nx").title, "From H1");
        assert_eq!(row("a/b.md", "no heading").title, "b");
        assert_eq!(row("a/b.md", "---\ntitle:\n---\ntext").title, "b");
    }

    #[test]
    fn body_is_plain_text_without_frontmatter_and_leading_h1() {
        let r = row(
            "s.md",
            "---\ntitle: T\n---\n\n# Attention\n\nscaled **dot** product [[x|link]]\n",
        );
        assert_eq!(r.body, "scaled dot product link");
        assert_eq!(row("s.md", "# Only").body, "");
    }

    #[test]
    fn links_carry_context_heading_and_cite_prefix() {
        let r = row("n.md", "intro\nSee [[Other#Part|o]] and [@key2020].\n");
        assert_eq!(r.links.len(), 2);
        let l = &r.links[0];
        assert_eq!(
            (l.kind, l.dst.as_str(), l.heading.as_deref()),
            (LinkKind::Wikilink, "Other", Some("Part"))
        );
        assert_eq!((l.line, l.col), (2, 5));
        assert_eq!(l.context, "See [[Other#Part|o]] and [@key2020].");
        assert_eq!(r.links[1].dst, "@key2020");
    }

    #[test]
    fn long_lines_are_trimmed_around_the_link() {
        let line = format!("{}[[target]]{}", "a".repeat(300), "b".repeat(300));
        let r = row("n.md", &line);
        let ctx = &r.links[0].context;
        assert!(ctx.chars().count() <= CONTEXT_CHARS);
        assert!(ctx.contains("[[target]]"));
        assert_eq!(context_around("short line  \r", 1, 1), "short line");
        let early = context_around(&format!("[[x]]{}", "z".repeat(400)), 1, 5);
        assert!(early.starts_with("[[x]]") && early.chars().count() == CONTEXT_CHARS);
    }

    #[test]
    fn keys_dedupe_keeping_lowest_rank() {
        let keys = note_keys(
            "notes/Attention",
            "Attention",
            &["Attn".to_owned(), "attention".to_owned()],
        );
        assert_eq!(
            keys,
            [
                ("notes/attention".to_owned(), 0),
                ("attention".to_owned(), 1),
                ("attn".to_owned(), 3),
            ]
        );
    }

    #[test]
    fn target_keys_normalise() {
        assert_eq!(target_key(" Notes\\Foo.MD#Head|alias "), "notes/foo");
        assert_eq!(target_key("./a"), "a");
        assert_eq!(target_key("Ünï"), "ünï");
        assert_eq!(target_key("é"), "é");
        assert_eq!(target_key(""), "");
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
        std::fs::write(dir.path().join("ok.md"), "# Big\nbody [[l]]").expect("write");
        let n = load(&dir.path().join("ok.md"), "ok.md", 5, MAX_BODY_BYTES + 1).expect("note");
        assert_eq!(n.title, "Big");
        assert!(n.body.is_empty() && n.links.is_empty());
        let n = load(&dir.path().join("ok.md"), "ok.md", 5, 16).expect("note");
        assert_eq!(n.body, "body l");
        assert_eq!(n.links.len(), 1);
        assert_eq!(n.mtime_ms, 5);
    }
}
