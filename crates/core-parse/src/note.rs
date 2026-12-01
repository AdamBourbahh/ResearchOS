//! Markdown note parsing: frontmatter, headings, links, citations, tags, plain text.

use std::ops::Range;

use core_domain::LinkKind;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde_yaml_ng::Value;

/// One `[[wikilink]]`, `![[transclusion]]` or one key of a `[@citation]` group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLink {
    pub kind: LinkKind,
    /// Wikilink / transclusion target without `#heading` and `|alias`
    /// (typed transclusions such as `chart:exp|metric=loss` are kept verbatim);
    /// cite key without the `@`.
    pub target: String,
    pub heading: Option<String>,
    pub alias: Option<String>,
    /// 1-based line of the token start (line numbers count the frontmatter).
    pub line: u32,
    /// 1-based column in chars.
    pub col: u32,
    /// Length of the whole token in chars (`![[a|b]]`, `[@a; @b]`).
    pub len: u32,
    /// Byte positions in the Markdown source after an optional UTF-8 BOM.
    pub range: Range<usize>,
}

/// A Markdown heading (ATX or setext).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub line: u32,
}

/// Everything the indexer needs from one note.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedNote {
    /// Frontmatter `title`, else the first H1.
    pub title: Option<String>,
    pub aliases: Vec<String>,
    /// Frontmatter tags followed by inline `#tags` (case-insensitively de-duplicated).
    pub tags: Vec<String>,
    pub links: Vec<ParsedLink>,
    pub headings: Vec<Heading>,
    pub properties: Vec<(String, String, Option<String>)>,
    /// Body for full-text search: no frontmatter, no leading H1 line, Markdown syntax
    /// stripped, wikilinks reduced to their visible text.
    pub plain_text: String,
}

// ---------------------------------------------------------------------------------------
// Frontmatter
// ---------------------------------------------------------------------------------------

/// `(frontmatter text, byte offset where the body starts)`; `(None, 0)` when absent/unclosed.
pub(crate) fn split_frontmatter(text: &str) -> (Option<&str>, usize) {
    let mut lines = text.split_inclusive('\n');
    let mut offset = match lines.next() {
        Some(first) if first.trim_end() == "---" => first.len(),
        _ => return (None, 0),
    };
    let start = offset;
    for line in lines {
        let t = line.trim_end();
        if t == "---" || t == "..." {
            return (Some(&text[start..offset]), offset + line.len());
        }
        offset += line.len();
    }
    (None, 0)
}

/// Number of leading lines taken by a YAML frontmatter block (0 when there is none).
pub fn frontmatter_lines(text: &str) -> usize {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (fm, body_start) = split_frontmatter(text);
    if fm.is_some() {
        text[..body_start].matches('\n').count()
    } else {
        0
    }
}

#[derive(Debug, Default)]
struct Meta {
    title: Option<String>,
    aliases: Vec<String>,
    tags: Vec<String>,
    properties: Vec<(String, String, Option<String>)>,
}

fn clean_tag(t: &str) -> Option<String> {
    let t = t.trim().trim_start_matches('#').trim();
    (!t.is_empty()).then(|| t.to_owned())
}

fn scalar(v: &Value) -> Option<String> {
    let s = match v {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => return None,
    };
    (!s.is_empty()).then_some(s)
}

fn split_tag_string(s: &str) -> Vec<String> {
    s.split(|c: char| c == ',' || c.is_whitespace())
        .filter_map(clean_tag)
        .collect()
}

fn from_mapping(map: &serde_yaml_ng::Mapping) -> Meta {
    let mut meta = Meta {
        title: map.get("title").and_then(scalar),
        ..Meta::default()
    };
    let mut budget = 1536;
    for (key, value) in map {
        let Some(key) = key.as_str() else { continue };
        let key = key.trim();
        if key.is_empty() || key.len() > 80 || key.chars().any(char::is_control) {
            continue;
        }
        let Some(text) = scalar(value) else { continue };
        let cost = key.len() + text.len();
        if text.len() <= 320 && budget >= cost && meta.properties.len() < 24 {
            budget -= cost;
            let numeric = value.is_number().then(|| text.clone());
            meta.properties.push((key.to_owned(), text, numeric));
        }
    }
    for key in ["aliases", "alias"] {
        match map.get(key) {
            Some(Value::Sequence(items)) => meta.aliases.extend(items.iter().filter_map(scalar)),
            Some(v) => meta.aliases.extend(scalar(v)),
            None => {}
        }
    }
    for key in ["tags", "tag"] {
        match map.get(key) {
            Some(Value::Sequence(items)) => meta.tags.extend(
                items
                    .iter()
                    .filter_map(scalar)
                    .filter_map(|t| clean_tag(&t)),
            ),
            Some(Value::String(s)) => meta.tags.extend(split_tag_string(s)),
            _ => {}
        }
    }
    meta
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

/// Line-based fallback for frontmatter that is not valid YAML (e.g. `title: A: B`).
fn lenient(fm: &str) -> Meta {
    #[derive(Clone, Copy, PartialEq)]
    enum Target {
        None,
        Aliases,
        Tags,
    }
    let mut meta = Meta::default();
    let mut block = Target::None;
    for line in fm.lines() {
        let trimmed = line.trim();
        if let Some(item) = trimmed.strip_prefix("- ")
            && block != Target::None
        {
            let item = unquote(item);
            match block {
                Target::Aliases if !item.is_empty() => meta.aliases.push(item.to_owned()),
                Target::Tags => meta.tags.extend(clean_tag(item)),
                _ => {}
            }
            continue;
        }
        block = Target::None;
        if line.starts_with(char::is_whitespace) {
            continue;
        }
        let Some((key, val)) = line.split_once(':') else {
            continue;
        };
        let (key, val) = (key.trim().to_lowercase(), val.trim());
        let items = || -> Vec<String> {
            match val.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                Some(list) => list
                    .split(',')
                    .map(|s| unquote(s).to_owned())
                    .filter(|s| !s.is_empty())
                    .collect(),
                None => {
                    let v = unquote(val);
                    if v.is_empty() {
                        Vec::new()
                    } else {
                        vec![v.to_owned()]
                    }
                }
            }
        };
        match key.as_str() {
            "title" => {
                let v = unquote(val);
                if !v.is_empty() {
                    meta.title = Some(v.to_owned());
                }
            }
            "aliases" | "alias" => {
                if val.is_empty() {
                    block = Target::Aliases;
                } else {
                    meta.aliases.extend(items());
                }
            }
            "tags" | "tag" => {
                if val.is_empty() {
                    block = Target::Tags;
                } else if val.starts_with('[') {
                    meta.tags
                        .extend(items().iter().filter_map(|t| clean_tag(t)));
                } else {
                    meta.tags.extend(split_tag_string(unquote(val)));
                }
            }
            _ => {}
        }
    }
    meta
}

fn parse_frontmatter(fm: &str) -> Meta {
    match serde_yaml_ng::from_str::<Value>(fm) {
        Ok(Value::Mapping(map)) => from_mapping(&map),
        Ok(_) => Meta::default(),
        Err(_) => lenient(fm),
    }
}

// ---------------------------------------------------------------------------------------
// Positions
// ---------------------------------------------------------------------------------------

struct Lines<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        Self { text, starts }
    }

    /// 1-based `(line, char column)` of a byte offset on a char boundary.
    fn locate(&self, off: usize) -> (u32, u32) {
        let idx = self.starts.partition_point(|&s| s <= off).saturating_sub(1);
        let col = self.text[self.starts[idx]..off].chars().count();
        (to_u32(idx + 1), to_u32(col + 1))
    }
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

// ---------------------------------------------------------------------------------------
// Wikilink / citation token helpers (shared by the scanner and the plain-text pass)
// ---------------------------------------------------------------------------------------

struct WikiInner {
    target: String,
    heading: Option<String>,
    alias: Option<String>,
}

/// `chart:exp`, `sota:name`, `hypothesis:H-01`: a short type prefix and a non-blank rest.
fn is_typed(s: &str) -> bool {
    let Some((prefix, rest)) = s.split_once(':') else {
        return false;
    };
    prefix.len() <= 16
        && prefix.starts_with(|c: char| c.is_ascii_alphabetic())
        && prefix
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !rest.is_empty()
        && !rest.starts_with(char::is_whitespace)
}

/// Split the inside of `[[...]]`. A section by itself points to the current note.
fn parse_wiki_inner(inner: &str, transclude: bool) -> Option<WikiInner> {
    let inner = inner.trim();
    if inner.is_empty() {
        return None;
    }
    if transclude && is_typed(inner) {
        return Some(WikiInner {
            target: inner.to_owned(),
            heading: None,
            alias: None,
        });
    }
    let (left, alias) = match inner.split_once('|') {
        // `\|` is how a pipe is escaped inside Markdown tables.
        Some((l, a)) => (l.trim_end_matches('\\').trim_end(), Some(a.trim())),
        None => (inner, None),
    };
    let (target, heading) = match left.split_once('#') {
        Some((t, h)) => (t.trim(), Some(h.trim())),
        None => (left.trim(), None),
    };
    let heading = heading.filter(|h| !h.is_empty());
    if target.is_empty() && heading.is_none() {
        return None;
    }
    Some(WikiInner {
        target: target.to_owned(),
        heading: heading.map(str::to_owned),
        alias: alias.filter(|a| !a.is_empty()).map(str::to_owned),
    })
}

fn is_key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.' | '+')
}

/// Cite keys (`@key`) found in the inside of a `[...]` group, in order, de-duplicated.
fn extract_cite_keys(inner: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (idx, ch) in inner.char_indices() {
        if ch != '@' {
            continue;
        }
        let ok_prev = inner[..idx]
            .chars()
            .next_back()
            .is_none_or(|p| p.is_whitespace() || matches!(p, ';' | '-' | ',' | '('));
        if !ok_prev {
            continue;
        }
        let rest = &inner[idx + 1..];
        let end = rest.find(|c: char| !is_key_char(c)).unwrap_or(rest.len());
        let key = rest[..end].trim_end_matches(['.', ':', '-', '+']);
        let starts_ok = key.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
        if starts_ok && key.len() <= 128 && !out.iter().any(|k| k == key) {
            out.push(key.to_owned());
        }
    }
    out
}

/// Replace wikilinks by their visible text, drop transclusions, unwrap `[@key]` citations.
fn strip_inline_wiki(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('[') {
        let (before, tail) = rest.split_at(i);
        let single_line_end = |from: usize, pat: &str| -> Option<usize> {
            let seg = &tail[from..];
            let end = seg.find(pat)?;
            (!seg[..end].contains(['\n', '['])).then_some(end)
        };
        if tail.starts_with("[[")
            && let Some(end) = single_line_end(2, "]]")
        {
            let inner = &tail[2..2 + end];
            let transclude = before.ends_with('!');
            out.push_str(if transclude {
                &before[..before.len() - 1]
            } else {
                before
            });
            if !transclude && let Some(w) = parse_wiki_inner(inner, false) {
                out.push_str(w.alias.as_deref().unwrap_or(&w.target));
            }
            rest = &tail[2 + end + 2..];
        } else if tail.starts_with("[@")
            && let Some(end) = single_line_end(1, "]")
        {
            out.push_str(before);
            out.push_str(&tail[1..1 + end].replace('@', ""));
            rest = &tail[1 + end + 1..];
        } else {
            out.push_str(before);
            out.push('[');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------------------
// Scanner: links and inline tags outside code / math / HTML
// ---------------------------------------------------------------------------------------

struct Scanner<'a> {
    text: &'a str,
    lines: &'a Lines<'a>,
    excluded: &'a [Range<usize>],
    links: Vec<ParsedLink>,
    tags: Vec<String>,
}

impl Scanner<'_> {
    fn run(&mut self, from: usize) {
        let b = self.text.as_bytes();
        let mut i = from;
        let mut ex = 0;
        while i < b.len() {
            while ex < self.excluded.len() && self.excluded[ex].end <= i {
                ex += 1;
            }
            if ex < self.excluded.len() && self.excluded[ex].start <= i {
                i = self.excluded[ex].end;
                continue;
            }
            i = match b[i] {
                b'!' if b[i..].starts_with(b"![[") => self.wikilink(i, 3, true),
                b'[' if b[i..].starts_with(b"[[") => self.wikilink(i, 2, false),
                b'[' => self.cite(i),
                b'#' => self.tag(i),
                _ => i + 1,
            };
        }
    }

    fn push(
        &mut self,
        start: usize,
        end: usize,
        link: (LinkKind, String, Option<String>, Option<String>),
    ) {
        let (line, col) = self.lines.locate(start);
        let len = to_u32(self.text[start..end].chars().count());
        let (kind, target, heading, alias) = link;
        self.links.push(ParsedLink {
            kind,
            target,
            heading,
            alias,
            line,
            col,
            len,
            range: start..end,
        });
    }

    /// Returns the index to continue scanning from.
    fn wikilink(&mut self, start: usize, open: usize, transclude: bool) -> usize {
        let b = self.text.as_bytes();
        let inner_start = start + open;
        let mut j = inner_start;
        while j < b.len() {
            match b[j] {
                b']' if b.get(j + 1) == Some(&b']') => {
                    let end = j + 2;
                    let kind = if transclude {
                        LinkKind::Transclude
                    } else {
                        LinkKind::Wikilink
                    };
                    if let Some(w) = parse_wiki_inner(&self.text[inner_start..j], transclude) {
                        self.push(start, end, (kind, w.target, w.heading, w.alias));
                    }
                    return end;
                }
                b']' | b'[' | b'\n' => return start + 1,
                _ => j += 1,
            }
        }
        start + 1
    }

    fn cite(&mut self, start: usize) -> usize {
        let b = self.text.as_bytes();
        let mut j = start + 1;
        while j < b.len() {
            match b[j] {
                b']' => break,
                b'[' | b'\n' => return start + 1,
                _ => j += 1,
            }
        }
        if j >= b.len() || b.get(j + 1) == Some(&b'(') {
            return start + 1;
        }
        let keys = extract_cite_keys(&self.text[start + 1..j]);
        if keys.is_empty() {
            return start + 1;
        }
        let end = j + 1;
        for key in keys {
            self.push(start, end, (LinkKind::Cite, key, None, None));
        }
        end
    }

    fn tag(&mut self, start: usize) -> usize {
        let b = self.text.as_bytes();
        let prev_ok = match start.checked_sub(1).map(|p| b[p]) {
            None => true,
            Some(c) if c.is_ascii_whitespace() => true,
            Some(b',' | b';') => true,
            // `(#tag)`, but not the `(#anchor)` of a Markdown link.
            Some(b'(') => start < 2 || b[start - 2] != b']',
            Some(_) => false,
        };
        if !prev_ok {
            return start + 1;
        }
        let rest = &self.text[start + 1..];
        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '/')))
            .unwrap_or(rest.len());
        let tag = rest[..end].trim_end_matches(['-', '/']);
        // Pure numbers (`#1`, `#2024`) are issue/page references, not tags.
        if tag.chars().any(|c| !c.is_ascii_digit()) {
            self.tags.push(tag.to_owned());
        }
        start + 1 + end.max(1)
    }
}

// ---------------------------------------------------------------------------------------
// Public entry point
// ---------------------------------------------------------------------------------------

/// Byte offset (within `body`) just past a leading `# Title` line, or 0 when the first
/// non-blank line is not an H1.
fn leading_h1_end(body: &str) -> usize {
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let content = line.trim_end();
        if content.trim().is_empty() {
            offset += line.len();
            continue;
        }
        let t = content.trim_start_matches(' ');
        let indent = content.len() - t.len();
        return if indent <= 3 && (t == "#" || t.starts_with("# ")) {
            offset + line.len()
        } else {
            0
        };
    }
    0
}

/// Collapse whitespace runs and drop blank lines (indentation is irrelevant for search).
fn normalise_plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for line in s.lines() {
        let mut words = line.split_whitespace();
        let Some(first) = words.next() else { continue };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(first);
        for w in words {
            out.push(' ');
            out.push_str(w);
        }
    }
    out
}

/// Parse a Markdown note. Never fails: malformed input yields as much as could be read.
pub fn parse_note(text: &str) -> ParsedNote {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (fm, body_start) = split_frontmatter(text);
    let meta = fm.map(parse_frontmatter).unwrap_or_default();
    let lines = Lines::new(text);
    let body = &text[body_start..];
    let lead_end = leading_h1_end(body);

    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_MATH;

    let mut excluded: Vec<Range<usize>> = Vec::new();
    let mut headings: Vec<Heading> = Vec::new();
    let mut plain = String::with_capacity(body.len());
    let mut current: Option<(u8, u32, String)> = None;

    let break_line = |plain: &mut String| {
        if !plain.is_empty() && !plain.ends_with('\n') {
            plain.push('\n');
        }
    };

    for (event, range) in Parser::new_ext(body, options).into_offset_iter() {
        let abs = (range.start + body_start)..(range.end + body_start);
        let in_body = range.start >= lead_end;
        match event {
            Event::Start(Tag::CodeBlock(_)) => excluded.push(abs),
            Event::Start(Tag::Heading { level, .. }) => {
                current = Some((level as u8, lines.locate(abs.start).0, String::new()));
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, line, raw)) = current.take() {
                    let text = strip_inline_wiki(raw.trim()).trim().to_owned();
                    if !text.is_empty() {
                        headings.push(Heading { level, text, line });
                    }
                }
                if in_body {
                    break_line(&mut plain);
                }
            }
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Item
                | TagEnd::BlockQuote(_)
                | TagEnd::CodeBlock
                | TagEnd::TableRow
                | TagEnd::TableHead
                | TagEnd::FootnoteDefinition,
            ) => {
                if in_body {
                    break_line(&mut plain);
                }
            }
            Event::End(TagEnd::TableCell) => {
                if in_body {
                    plain.push(' ');
                }
            }
            Event::Code(s) => {
                excluded.push(abs);
                if let Some((_, _, h)) = current.as_mut() {
                    h.push_str(&s);
                }
                if in_body {
                    plain.push_str(&s);
                }
            }
            Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::Html(_)
            | Event::InlineHtml(_) => {
                excluded.push(abs);
            }
            Event::Text(s) => {
                if let Some((_, _, h)) = current.as_mut() {
                    h.push_str(&s);
                }
                if in_body {
                    plain.push_str(&s);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((_, _, h)) = current.as_mut() {
                    h.push(' ');
                }
                if in_body {
                    plain.push('\n');
                }
            }
            _ => {}
        }
    }
    excluded.sort_by_key(|r| r.start);

    let mut scanner = Scanner {
        text,
        lines: &lines,
        excluded: &excluded,
        links: Vec::new(),
        tags: Vec::new(),
    };
    scanner.run(body_start);
    let (links, inline_tags) = (scanner.links, scanner.tags);

    let mut tags: Vec<String> = Vec::new();
    for t in meta.tags.into_iter().chain(inline_tags) {
        let lower = t.to_lowercase();
        if !tags.iter().any(|x| x.to_lowercase() == lower) {
            tags.push(t);
        }
    }
    let mut aliases: Vec<String> = Vec::new();
    for a in meta.aliases {
        if !aliases.contains(&a) {
            aliases.push(a);
        }
    }

    let title = meta.title.or_else(|| {
        headings
            .iter()
            .find(|h| h.level == 1)
            .map(|h| h.text.clone())
    });
    ParsedNote {
        title,
        aliases,
        tags,
        links,
        headings,
        properties: meta.properties,
        plain_text: normalise_plain(&strip_inline_wiki(&plain)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(text: &str) -> Vec<ParsedLink> {
        parse_note(text).links
    }

    fn targets(text: &str) -> Vec<(LinkKind, String)> {
        links(text)
            .into_iter()
            .map(|l| (l.kind, l.target))
            .collect()
    }

    fn wiki(t: &str) -> (LinkKind, String) {
        (LinkKind::Wikilink, t.to_owned())
    }

    #[test]
    fn wikilink_forms() {
        let l = links("[[a]] [[b|Bee]] [[c#Sec]] [[d#Sec 2|Dee]]");
        assert_eq!(l.len(), 4);
        assert_eq!(
            (l[0].target.as_str(), &l[0].heading, &l[0].alias),
            ("a", &None, &None)
        );
        assert_eq!(l[1].alias.as_deref(), Some("Bee"));
        assert_eq!(l[2].heading.as_deref(), Some("Sec"));
        assert_eq!(
            (
                l[3].target.as_str(),
                l[3].heading.as_deref(),
                l[3].alias.as_deref()
            ),
            ("d", Some("Sec 2"), Some("Dee"))
        );
        assert!(l.iter().all(|l| l.kind == LinkKind::Wikilink));
    }

    #[test]
    fn positions_are_one_based_chars() {
        let l = links("first\n  é [[abc|x]] tail\n![[img]]");
        assert_eq!((l[0].line, l[0].col, l[0].len), (2, 5, 9));
        assert_eq!(l[1].kind, LinkKind::Transclude);
        assert_eq!((l[1].line, l[1].col, l[1].len), (3, 1, 8));
    }

    #[test]
    fn positions_count_frontmatter_lines_and_crlf_and_bom() {
        let text = "\u{feff}---\r\ntitle: T\r\n---\r\n\r\nSee [[x]]\r\n";
        let l = links(text);
        assert_eq!((l[0].line, l[0].col, l[0].len), (5, 5, 5));
        assert_eq!(frontmatter_lines(text), 3);
        assert_eq!(frontmatter_lines("no fm"), 0);
        assert_eq!(frontmatter_lines("---\nunclosed"), 0);
    }

    #[test]
    fn transclusions_keep_typed_targets_verbatim() {
        let t = targets(
            "![[chart:exp|metric=val_loss]] ![[sota:imagenet]] ![[hypothesis:H-01]] ![[note#Heading]]",
        );
        assert_eq!(
            t,
            [
                (LinkKind::Transclude, "chart:exp|metric=val_loss".to_owned()),
                (LinkKind::Transclude, "sota:imagenet".to_owned()),
                (LinkKind::Transclude, "hypothesis:H-01".to_owned()),
                (LinkKind::Transclude, "note".to_owned()),
            ]
        );
        let l = links("![[note#Heading|al]]");
        assert_eq!(l[0].heading.as_deref(), Some("Heading"));
        assert_eq!(l[0].alias.as_deref(), Some("al"));
    }

    #[test]
    fn typed_wikilinks_split_alias() {
        let l = links("[[hypothesis:H-01|the claim]]");
        assert_eq!(l[0].target, "hypothesis:H-01");
        assert_eq!(l[0].alias.as_deref(), Some("the claim"));
    }

    #[test]
    fn citations_one_link_per_key() {
        let l = links("As shown [@vaswani2017], and [@a; @b, p. 3] or [see @key.v2, ch. 2].");
        let keys: Vec<_> = l.iter().map(|l| l.target.as_str()).collect();
        assert_eq!(keys, ["vaswani2017", "a", "b", "key.v2"]);
        assert!(l.iter().all(|l| l.kind == LinkKind::Cite));
        assert_eq!((l[1].col, l[1].len), (l[2].col, l[2].len), "same token");
        assert_eq!(l[1].len, "[@a; @b, p. 3]".len() as u32);
    }

    #[test]
    fn citation_edge_cases() {
        assert!(links("mail [me@example.com] ok").is_empty());
        assert!(links("[@a](http://x)").is_empty(), "markdown link text");
        assert!(links("[@]").is_empty());
        assert_eq!(targets("[-@neg] [@dup; @dup]").len(), 2);
        assert_eq!(
            links("[@key.]")[0].target,
            "key",
            "trailing punctuation trimmed"
        );
        assert!(links("[ ] task [x] done").is_empty());
    }

    #[test]
    fn ignores_code_math_and_html() {
        let text = "```\n[[fenced]] [@k] #tag\n```\n\n    [[indented]]\n\n`[[inline]]` $[[math]]$ and $$\n[[display]]\n$$\n<!-- [[comment]] -->\n[[real]] #real";
        let note = parse_note(text);
        assert_eq!(
            note.links
                .iter()
                .map(|l| l.target.as_str())
                .collect::<Vec<_>>(),
            ["real"]
        );
        assert_eq!(note.tags, ["real"]);
        assert_eq!(note.links[0].line, 11, "positions survive skipped blocks");
    }

    #[test]
    fn tilde_fences_and_nested_fences() {
        let note = parse_note("~~~md\n[[a]]\n~~~\n\n````\n```\n[[b]]\n```\n````\n[[c]]");
        assert_eq!(note.links.len(), 1);
        assert_eq!(note.links[0].target, "c");
    }

    #[test]
    fn malformed_tokens_are_ignored() {
        for text in [
            "[[unclosed",
            "[[a\nb]]",
            "[[]]",
            "[[ ]]",
            "[[#]]",
            "![[",
            "[[a] b]]",
        ] {
            assert!(links(text).is_empty(), "{text:?}");
        }
        assert_eq!(targets("[[[a]]]"), [wiki("a")]);
    }

    #[test]
    fn local_section_keeps_anchor_and_display_text() {
        let parsed = parse_note("[[#^flights|flight connections]]");
        assert_eq!(parsed.links[0].target, "");
        assert_eq!(parsed.links[0].heading.as_deref(), Some("^flights"));
        assert_eq!(parsed.plain_text.trim(), "flight connections");
    }

    #[test]
    fn escaped_pipe_in_tables() {
        let l = links("| x |\n|---|\n| [[a\\|alias]] |");
        assert_eq!(l[0].target, "a");
        assert_eq!(l[0].alias.as_deref(), Some("alias"));
    }

    #[test]
    fn unicode_targets_and_columns() {
        let l = links("日本語 [[注意力 机制]] 🙂 [[Ünïcode|ü]]");
        assert_eq!(l[0].target, "注意力 机制");
        assert_eq!(l[0].col, 5);
        assert_eq!(l[1].col, 18);
    }

    #[test]
    fn frontmatter_title_aliases_tags() {
        let n = parse_note(
            "---\ntitle: Hello World\naliases: [Hi, \"Hey there\"]\ntags:\n  - one\n  - '#two'\n---\n# Other\n",
        );
        assert_eq!(n.title.as_deref(), Some("Hello World"));
        assert_eq!(n.aliases, ["Hi", "Hey there"]);
        assert_eq!(n.tags, ["one", "two"]);
        let n = parse_note("---\nalias: Solo\ntags: a, b\n---\nbody");
        assert_eq!(n.aliases, ["Solo"]);
        assert_eq!(n.tags, ["a", "b"]);
        let n = parse_note("---\ntitle: 2024\n---\n");
        assert_eq!(n.title.as_deref(), Some("2024"));
    }

    #[test]
    fn invalid_yaml_falls_back_to_line_parsing() {
        let n = parse_note(
            "---\ntitle: Attention: A Survey\naliases:\n  - Attn\ntags: [x, y]\n---\nbody [[l]]",
        );
        assert_eq!(n.title.as_deref(), Some("Attention: A Survey"));
        assert_eq!(n.aliases, ["Attn"]);
        assert_eq!(n.tags, ["x", "y"]);
        assert_eq!(n.links.len(), 1);
    }

    #[test]
    fn title_fallbacks() {
        assert_eq!(
            parse_note("intro\n# The Heading\n## sub").title.as_deref(),
            Some("The Heading")
        );
        assert_eq!(parse_note("# Closed ##\n").title.as_deref(), Some("Closed"));
        assert_eq!(parse_note("no heading").title, None);
        assert_eq!(parse_note("---\ntitle:\n---\njust text").title, None);
        assert_eq!(parse_note("```\n# not a heading\n```\n").title, None);
        assert_eq!(parse_note("#nospace\n").title, None);
        assert_eq!(
            parse_note("Setext\n======\n").title.as_deref(),
            Some("Setext")
        );
        assert_eq!(
            parse_note("---\ntags: [a]\n---\n# From Body")
                .title
                .as_deref(),
            Some("From Body")
        );
    }

    #[test]
    fn unclosed_frontmatter_is_body() {
        let n = parse_note("---\ntitle: X\nno closing");
        assert_eq!(n.title, None);
        assert!(n.plain_text.contains("title: X"));
    }

    #[test]
    fn headings_have_levels_and_lines() {
        let n = parse_note("# One\n\ntext\n\n## Two [[x|ex]]\n### Three\n");
        let hs: Vec<_> = n
            .headings
            .iter()
            .map(|h| (h.level, h.text.as_str(), h.line))
            .collect();
        assert_eq!(hs, [(1, "One", 1), (2, "Two ex", 5), (3, "Three", 6)]);
    }

    #[test]
    fn inline_tags() {
        let n = parse_note(
            "# T\n\n#top and mid #ml/vision, (#paren) url.com/#nope a#b #123 #2fast [x](#anchor) `#code` #TOP\n## Heading #ok",
        );
        assert_eq!(n.tags, ["top", "ml/vision", "paren", "2fast", "ok"]);
    }

    #[test]
    fn frontmatter_tags_dedupe_with_inline() {
        let n = parse_note("---\ntags: [Rust]\n---\n#rust #new");
        assert_eq!(n.tags, ["Rust", "new"]);
    }

    #[test]
    fn plain_text_strips_markup_frontmatter_and_leading_h1() {
        let n = parse_note(
            "---\ntitle: T\n---\n\n# Attention\n\nSome **bold** text with [[Link Target|a link]], ![[chart:x]] and [@key].\n\n- item `code`\n\n```\nfn x() {}\n```\n",
        );
        assert_eq!(n.title.as_deref(), Some("T"));
        assert!(!n.plain_text.contains("Attention"), "{}", n.plain_text);
        assert!(!n.plain_text.contains("---"));
        assert!(
            n.plain_text
                .contains("Some bold text with a link, and key."),
            "{}",
            n.plain_text
        );
        assert!(n.plain_text.contains("item code"));
        assert!(n.plain_text.contains("fn x() {}"));
        assert!(!n.plain_text.contains("[["));
    }

    #[test]
    fn later_h1_stays_in_plain_text() {
        let n = parse_note("intro\n# Later\nmore");
        assert_eq!(n.plain_text, "intro\nLater\nmore");
        assert_eq!(parse_note("# Only").plain_text, "");
        assert_eq!(parse_note("\n\n# Lead\nbody").plain_text, "body");
    }

    #[test]
    fn empty_and_whitespace_inputs() {
        assert_eq!(parse_note(""), ParsedNote::default());
        assert_eq!(parse_note("\n\n  \n"), ParsedNote::default());
        assert_eq!(parse_note("\u{feff}"), ParsedNote::default());
    }

    #[test]
    fn links_inside_markdown_structures_are_found() {
        let n = parse_note(
            "> quote [[q]]\n\n- list [[l]]\n\n| a |\n|---|\n| [[t]] |\n\n**[[b]]** *[[i]]*",
        );
        let t: Vec<_> = n.links.iter().map(|l| l.target.as_str()).collect();
        assert_eq!(t, ["q", "l", "t", "b", "i"]);
    }

    #[test]
    fn dollar_amounts_are_not_math() {
        let n = parse_note("costs $5 and $10 see [[a]]");
        assert_eq!(n.links.len(), 1);
    }

    #[test]
    fn strip_helpers() {
        assert_eq!(
            strip_inline_wiki("a [[b#h|c]] d ![[e]] f [@g; @h] [x] [[#h]]"),
            "a c d  f g; h [x] "
        );
        assert_eq!(strip_inline_wiki("[[unclosed"), "[[unclosed");
    }
}
