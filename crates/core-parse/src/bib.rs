//! BibTeX parsing into [`core_domain::Paper`].

use std::collections::{HashMap, HashSet};

use core_domain::{Author, CiteKey, Paper};

use crate::latex::decode;

/// Braces and quote characters preceded by a TeX escape are field content.
fn structural_bytes(bytes: &[u8]) -> impl Iterator<Item = (usize, u8)> + '_ {
    let mut escaped = false;
    bytes.iter().copied().enumerate().filter(move |&(_, byte)| {
        if std::mem::take(&mut escaped) {
            return false;
        }
        escaped = byte == b'\\';
        !escaped
    })
}

/// A malformed entry or field; parsing continues after it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("line {line}: {message}")]
pub struct BibError {
    /// 1-based line in the `.bib` file.
    pub line: u32,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BibParse {
    /// Entries in file order; `added` is always 0 (the indexer stamps it).
    pub entries: Vec<Paper>,
    pub errors: Vec<BibError>,
}

/// Parse a `.bib` file. Text outside entries is ignored (as BibTeX does); `@comment` and
/// `@preamble` are skipped; `@string` macros and `#` concatenation are expanded.
pub fn parse_bibtex(text: &str) -> BibParse {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    let mut p = Parser {
        s: text,
        starts,
        macros: HashMap::new(),
        seen: HashSet::new(),
        out: BibParse::default(),
    };
    p.run();
    p.out
}

struct Parser<'a> {
    s: &'a str,
    starts: Vec<usize>,
    macros: HashMap<String, String>,
    seen: HashSet<String>,
    out: BibParse,
}

/// Cursor over one entry body `s[pos..end]`.
struct Cur<'a> {
    s: &'a str,
    pos: usize,
    end: usize,
}

impl Cur<'_> {
    fn peek(&self) -> Option<u8> {
        (self.pos < self.end).then(|| self.s.as_bytes()[self.pos])
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(|c| c.is_ascii_whitespace()) {
            self.pos += 1;
        }
    }

    fn skip_ws_and_commas(&mut self) {
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_whitespace() || c == b',')
        {
            self.pos += 1;
        }
    }

    /// Index of the `}` matching the `{` at `pos`.
    fn brace_end(&self) -> Option<usize> {
        let mut depth = 0_usize;
        for (k, c) in structural_bytes(&self.s.as_bytes()[self.pos..self.end]) {
            match c {
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(self.pos + k);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Index of the closing `"` of the quoted string starting at `pos`.
    fn quote_end(&self) -> Option<usize> {
        let mut depth = 0_usize;
        for (k, c) in structural_bytes(&self.s.as_bytes()[self.pos + 1..self.end]) {
            match c {
                b'{' => depth += 1,
                b'}' => depth = depth.saturating_sub(1),
                b'"' if depth == 0 => return Some(self.pos + 1 + k),
                _ => {}
            }
        }
        None
    }
    /// A field value: `{..}`, `".."`, number or macro name, joined with `#`.
    fn value(&mut self, macros: &HashMap<String, String>) -> Result<String, &'static str> {
        let mut out = String::new();
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'{') => {
                    let close = self.brace_end().ok_or("unbalanced braces in value")?;
                    out.push_str(&self.s[self.pos + 1..close]);
                    self.pos = close + 1;
                }
                Some(b'"') => {
                    let close = self.quote_end().ok_or("unterminated quoted value")?;
                    out.push_str(&self.s[self.pos + 1..close]);
                    self.pos = close + 1;
                }
                Some(_) => {
                    let start = self.pos;
                    while self
                        .peek()
                        .is_some_and(|c| !c.is_ascii_whitespace() && !b",#{}\"=".contains(&c))
                    {
                        self.pos += 1;
                    }
                    let token = &self.s[start..self.pos];
                    if token.is_empty() {
                        return Err("expected a value");
                    }
                    match macros.get(&token.to_ascii_lowercase()) {
                        Some(v) if !token.bytes().all(|c| c.is_ascii_digit()) => out.push_str(v),
                        _ => out.push_str(token),
                    }
                }
                None => return Err("missing value"),
            }
            self.skip_ws();
            if self.peek() == Some(b'#') {
                self.pos += 1;
            } else {
                return Ok(out);
            }
        }
    }
}

impl Parser<'_> {
    fn line_of(&self, off: usize) -> u32 {
        let idx = self.starts.partition_point(|&s| s <= off);
        u32::try_from(idx).unwrap_or(u32::MAX)
    }

    fn error(&mut self, off: usize, message: impl Into<String>) {
        let line = self.line_of(off);
        self.out.errors.push(BibError {
            line,
            message: message.into(),
        });
    }

    fn run(&mut self) {
        let mut pos = 0;
        while let Some(rel) = self.s[pos..].find('@') {
            pos = self.item(pos + rel);
        }
    }

    /// Index just past the entry opened at `open` (a `{` or `(`).
    fn find_end(&self, open: usize) -> Option<usize> {
        let b = self.s.as_bytes();
        let paren = b[open] == b'(';
        let mut depth = 0_usize;
        for (relative, c) in structural_bytes(&b[open + 1..]) {
            let i = open + 1 + relative;
            match c {
                b'{' => depth += 1,
                b'}' if depth == 0 && !paren => return Some(i + 1),
                b'}' => depth = depth.saturating_sub(1),
                b')' if depth == 0 && paren => return Some(i + 1),
                _ => {}
            }
        }
        None
    }

    /// Handle the `@` at `at`; returns where scanning resumes.
    fn item(&mut self, at: usize) -> usize {
        let b = self.s.as_bytes();
        let mut i = at + 1;
        while b.get(i).is_some_and(u8::is_ascii_alphabetic) {
            i += 1;
        }
        if i == at + 1 {
            return at + 1;
        }
        let kind = self.s[at + 1..i].to_ascii_lowercase();
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if !matches!(b.get(i), Some(b'{' | b'(')) {
            return at + 1;
        }
        let Some(end) = self.find_end(i) else {
            self.error(at, "unterminated entry");
            return self.s.len();
        };
        let (inner_start, inner_end) = (i + 1, end - 1);
        match kind.as_str() {
            "comment" | "preamble" => {}
            "string" => self.string_macro(inner_start, inner_end),
            _ => self.entry(inner_start, inner_end),
        }
        end
    }

    fn string_macro(&mut self, start: usize, end: usize) {
        let mut cur = Cur {
            s: self.s,
            pos: start,
            end,
        };
        cur.skip_ws();
        let name_start = cur.pos;
        while cur
            .peek()
            .is_some_and(|c| !c.is_ascii_whitespace() && c != b'=')
        {
            cur.pos += 1;
        }
        let name = self.s[name_start..cur.pos].to_ascii_lowercase();
        cur.skip_ws();
        if name.is_empty() || cur.peek() != Some(b'=') {
            self.error(start, "malformed @string");
            return;
        }
        cur.pos += 1;
        match cur.value(&self.macros) {
            Ok(v) => {
                self.macros.insert(name, v);
            }
            Err(m) => self.error(start, format!("@string {name}: {m}")),
        }
    }

    fn entry(&mut self, start: usize, end: usize) {
        let mut cur = Cur {
            s: self.s,
            pos: start,
            end,
        };
        cur.skip_ws();
        let key_start = cur.pos;
        while cur.peek().is_some_and(|c| c != b',') {
            cur.pos += 1;
        }
        let key = self.s[key_start..cur.pos].trim();
        if key.parse::<CiteKey>().is_err() {
            self.error(key_start, format!("invalid cite key {key:?}"));
            return;
        }
        if !self.seen.insert(key.to_owned()) {
            self.error(key_start, format!("duplicate cite key {key:?}"));
            return;
        }

        let mut fields: Vec<(String, String)> = Vec::new();
        loop {
            cur.skip_ws_and_commas();
            if cur.peek().is_none() {
                break;
            }
            let name_start = cur.pos;
            while cur
                .peek()
                .is_some_and(|c| !c.is_ascii_whitespace() && c != b'=' && c != b',')
            {
                cur.pos += 1;
            }
            let name = self.s[name_start..cur.pos].to_ascii_lowercase();
            cur.skip_ws();
            if name.is_empty() || cur.peek() != Some(b'=') {
                self.error(
                    name_start,
                    format!("expected '=' after field {name:?} in {key:?}"),
                );
                break;
            }
            cur.pos += 1;
            match cur.value(&self.macros) {
                Ok(v) => fields.push((name, v)),
                Err(m) => {
                    self.error(name_start, format!("field {name:?} in {key:?}: {m}"));
                    break;
                }
            }
        }
        if let Ok(cite_key) = key.parse::<CiteKey>() {
            self.out.entries.push(paper(cite_key, &fields));
        }
    }
}

// ---------------------------------------------------------------------------------------
// Entry -> Paper
// ---------------------------------------------------------------------------------------

fn field<'a>(fields: &'a [(String, String)], name: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.trim())
        .filter(|v| !v.is_empty())
}

fn clean(fields: &[(String, String)], name: &str) -> Option<String> {
    field(fields, name).map(decode).filter(|v| !v.is_empty())
}

fn paper(cite_key: CiteKey, fields: &[(String, String)]) -> Paper {
    let title = clean(fields, "title").unwrap_or_else(|| cite_key.to_string());
    let authors = field(fields, "author")
        .map(parse_authors)
        .unwrap_or_default();
    let venue = clean(fields, "journal").or_else(|| clean(fields, "booktitle"));
    let tags = clean(fields, "keywords")
        .or_else(|| clean(fields, "keyword"))
        .map(|k| {
            k.split([',', ';'])
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Paper {
        title,
        authors,
        year: year(fields),
        venue,
        doi: doi(fields),
        arxiv_id: arxiv_id(fields),
        pdf_path: field(fields, "file").and_then(pdf_path),
        abstract_text: clean(fields, "abstract"),
        tags,
        added: 0,
        cite_key,
    }
}

fn year(fields: &[(String, String)]) -> Option<u16> {
    for name in ["year", "date"] {
        if let Some(v) = clean(fields, name) {
            let digits = v.as_bytes();
            for w in digits.windows(4) {
                if w.iter().all(u8::is_ascii_digit)
                    && let Ok(y) = std::str::from_utf8(w).unwrap_or("").parse::<u16>()
                {
                    return Some(y);
                }
            }
        }
    }
    None
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> &'a str {
    if s.len() >= prefix.len()
        && s.is_char_boundary(prefix.len())
        && s[..prefix.len()].eq_ignore_ascii_case(prefix)
    {
        &s[prefix.len()..]
    } else {
        s
    }
}

fn doi(fields: &[(String, String)]) -> Option<String> {
    let v = clean(fields, "doi")?;
    let mut d = v.trim();
    for p in [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi:",
    ] {
        d = strip_prefix_ci(d, p);
    }
    let d = d.trim();
    (!d.is_empty()).then(|| d.to_owned())
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

/// `1706.03762`, `1706.03762v5`, `hep-th/9901001`.
fn is_arxiv_id(s: &str) -> bool {
    let base = match s.rfind('v') {
        Some(p) if p > 0 && all_digits(&s[p + 1..]) => &s[..p],
        _ => s,
    };
    if let Some((a, b)) = base.split_once('.')
        && a.len() == 4
        && all_digits(a)
        && (b.len() == 4 || b.len() == 5)
        && all_digits(b)
    {
        return true;
    }
    if let Some((a, b)) = base.split_once('/') {
        return b.len() == 7
            && all_digits(b)
            && !a.is_empty()
            && a.chars()
                .all(|c| c.is_ascii_alphabetic() || c == '-' || c == '.');
    }
    false
}

/// Id characters following `marker` (case-insensitive) in `text`.
fn id_after(text: &str, marker: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let at = lower.find(marker)? + marker.len();
    let rest = &text[at..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '/' | '-')))
        .unwrap_or(rest.len());
    let id = rest[..end].trim_end_matches('.');
    is_arxiv_id(id).then(|| id.to_owned())
}

fn arxiv_id(fields: &[(String, String)]) -> Option<String> {
    if let Some(v) = clean(fields, "arxiv") {
        let id = strip_prefix_ci(v.trim(), "arxiv:").trim();
        if is_arxiv_id(id) {
            return Some(id.to_owned());
        }
    }
    if let Some(v) = clean(fields, "eprint") {
        let id = strip_prefix_ci(v.trim(), "arxiv:").trim();
        let prefix = clean(fields, "archiveprefix")
            .or_else(|| clean(fields, "eprinttype"))
            .map(|p| p.to_ascii_lowercase());
        let is_arxiv = match prefix.as_deref() {
            Some(p) => p == "arxiv",
            None => is_arxiv_id(id),
        };
        if is_arxiv && !id.is_empty() {
            return Some(id.to_owned());
        }
    }
    if let Some(j) = clean(fields, "journal")
        && let Some(id) = id_after(&j, "arxiv:")
    {
        return Some(id);
    }
    if let Some(u) = clean(fields, "url")
        && let Some(id) = id_after(&u, "arxiv.org/abs/")
    {
        return Some(id);
    }
    None
}

/// First relative `.pdf` path of a `file` field (`path`, `desc:path:type`, `a;b`).
fn pdf_path(raw: &str) -> Option<String> {
    for entry in raw.split(';') {
        let parts: Vec<&str> = entry.trim().split(':').collect();
        let path = match parts.as_slice() {
            [p] => *p,
            [a, _] if a.len() == 1 && a.chars().all(|c| c.is_ascii_alphabetic()) => continue,
            [p, t]
                if t.eq_ignore_ascii_case("pdf") || t.eq_ignore_ascii_case("application/pdf") =>
            {
                *p
            }
            [_, p] => *p,
            [_, p, ..] => *p,
            [] => continue,
        };
        let path = path.trim().replace('\\', "/");
        let path = path.trim_start_matches("./");
        let absolute =
            path.starts_with('/') || path.contains("://") || path.as_bytes().get(1) == Some(&b':');
        if !path.is_empty() && !absolute && path.to_ascii_lowercase().ends_with(".pdf") {
            return Some(path.to_owned());
        }
    }
    None
}

// ---------------------------------------------------------------------------------------
// Authors
// ---------------------------------------------------------------------------------------

/// Whitespace-separated words, with `{...}` groups kept whole.
fn top_words(s: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut depth = 0_usize;
    let mut start: Option<usize> = None;
    for (i, c) in s.char_indices() {
        match c {
            '{' => {
                depth += 1;
                start.get_or_insert(i);
            }
            '}' => depth = depth.saturating_sub(1),
            c if c.is_whitespace() && depth == 0 => {
                if let Some(st) = start.take() {
                    words.push(&s[st..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if let Some(st) = start {
        words.push(&s[st..]);
    }
    words
}

fn top_level_commas(s: &str) -> Vec<usize> {
    let mut depth = 0_usize;
    let mut out = Vec::new();
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => out.push(i),
            _ => {}
        }
    }
    out
}

/// True when the whole string is one `{...}` group.
fn fully_braced(s: &str) -> bool {
    if !s.starts_with('{') || !s.ends_with('}') {
        return false;
    }
    let mut depth = 0_usize;
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i == s.len() - 1;
                }
            }
            _ => {}
        }
    }
    false
}

fn parse_authors(raw: &str) -> Vec<Author> {
    let mut names: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in top_words(raw) {
        if word.eq_ignore_ascii_case("and") {
            if !cur.is_empty() {
                names.push(std::mem::take(&mut cur));
            }
        } else {
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
        }
    }
    if !cur.is_empty() {
        names.push(cur);
    }
    names.iter().filter_map(|n| parse_author(n)).collect()
}

fn author(family: &str, given: Option<&str>) -> Option<Author> {
    let family = decode(family);
    let given = given.map(decode).filter(|g| !g.is_empty());
    (!family.is_empty()).then_some(Author { family, given })
}

fn parse_author(raw: &str) -> Option<Author> {
    let raw = raw.trim();
    if raw.is_empty() || raw == "others" {
        return None;
    }
    if fully_braced(raw) {
        return author(&raw[1..raw.len() - 1], None);
    }
    let commas = top_level_commas(raw);
    if commas.is_empty() {
        let words = top_words(raw);
        let n = words.len();
        return match n {
            0 => None,
            1 => author(words[0], None),
            _ => {
                let split = words[..n - 1]
                    .iter()
                    .position(|w| w.starts_with(char::is_lowercase))
                    .unwrap_or(n - 1);
                author(&words[split..].join(" "), Some(&words[..split].join(" ")))
            }
        };
    }
    let mut parts: Vec<&str> = Vec::new();
    let mut prev = 0;
    for c in &commas {
        parts.push(&raw[prev..*c]);
        prev = c + 1;
    }
    parts.push(&raw[prev..]);
    let family = if parts.len() >= 3 {
        format!("{} {}", parts[0].trim(), parts[1].trim())
    } else {
        parts[0].trim().to_owned()
    };
    author(&family, parts.last().map(|g| g.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> Paper {
        let r = parse_bibtex(text);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(r.entries.len(), 1, "{:?}", r.entries);
        r.entries.into_iter().next().expect("one entry")
    }

    #[test]
    fn full_article() {
        let p = one(r#"
@article{vaswani2017attention,
  title     = {Attention Is All You Need},
  author    = {Vaswani, Ashish and Shazeer, Noam and Parmar, Niki},
  journal   = {Advances in Neural Information Processing Systems},
  year      = {2017},
  doi       = {https://doi.org/10.5555/3295222.3295349},
  eprint    = {1706.03762},
  archivePrefix = {arXiv},
  abstract  = {The dominant sequence transduction models...},
  keywords  = {transformers, attention; nlp},
  file      = {Full Text:papers/vaswani2017.pdf:application/pdf},
}
"#);
        assert_eq!(p.cite_key.as_str(), "vaswani2017attention");
        assert_eq!(p.title, "Attention Is All You Need");
        assert_eq!(p.authors.len(), 3);
        assert_eq!(
            p.authors[0],
            Author {
                family: "Vaswani".into(),
                given: Some("Ashish".into())
            }
        );
        assert_eq!(p.year, Some(2017));
        assert_eq!(
            p.venue.as_deref(),
            Some("Advances in Neural Information Processing Systems")
        );
        assert_eq!(p.doi.as_deref(), Some("10.5555/3295222.3295349"));
        assert_eq!(p.arxiv_id.as_deref(), Some("1706.03762"));
        assert_eq!(
            p.abstract_text.as_deref(),
            Some("The dominant sequence transduction models...")
        );
        assert_eq!(p.tags, ["transformers", "attention", "nlp"]);
        assert_eq!(p.pdf_path.as_deref(), Some("papers/vaswani2017.pdf"));
        assert_eq!(p.added, 0);
        assert_eq!(p.label(), "Vaswani et al. (2017)");
    }

    #[test]
    fn entry_types_and_delimiters() {
        let r = parse_bibtex(
            "@Book{b1, title={B}, year=1999}\n@InProceedings(p1, title=\"P\", booktitle={Conf})\n@online{o1, title={O}}\n@misc{m1,title={M}}\n",
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        let keys: Vec<_> = r.entries.iter().map(|p| p.cite_key.as_str()).collect();
        assert_eq!(keys, ["b1", "p1", "o1", "m1"]);
        assert_eq!(r.entries[0].year, Some(1999));
        assert_eq!(r.entries[1].venue.as_deref(), Some("Conf"));
        assert_eq!(r.entries[1].title, "P");
    }

    #[test]
    fn quotes_nested_braces_and_concatenation() {
        let p = one(
            r#"@misc{k, title = "A " # {B} # " " # {C {D} E}, author = "X {\"o} Y", year = 2020 }"#,
        );
        assert_eq!(p.title, "A B C D E");
        let p = one(r#"@misc{k, title = "He said {"quoted"} here"}"#);
        assert_eq!(p.title, r#"He said "quoted" here"#);
    }

    #[test]
    fn string_macros_expand() {
        let p = one(
            "@string{nips = \"Neural Information Processing Systems\"}\n@STRING{ jan = {January} }\n@inproceedings{k, title={T}, booktitle = {Proc. } # nips, month=jan, year=2020}",
        );
        assert_eq!(
            p.venue.as_deref(),
            Some("Proc. Neural Information Processing Systems")
        );
        let p = one("@string{venue = {V}}\n@article{k, title={T}, journal = venue}");
        assert_eq!(p.venue.as_deref(), Some("V"));
    }

    #[test]
    fn comments_preamble_and_junk_are_skipped() {
        let r = parse_bibtex(
            "junk text with an @ sign and me@example.com\n@comment{ignored @article{x, title={no}} }\n@preamble{\"\\newcommand{\\x}{y}\"}\n@article{real, title={Real}}\n% trailing\n",
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(r.entries.len(), 1);
        assert_eq!(r.entries[0].title, "Real");
    }

    #[test]
    fn author_forms() {
        let p = one(
            "@misc{k, author = {Last, First and First Middle Last and {Org Name} and Ludwig van Beethoven and de la Fuente, Ana and Smith, Jr., John and Single and others}}",
        );
        let a: Vec<(String, Option<String>)> = p
            .authors
            .iter()
            .map(|a| (a.family.clone(), a.given.clone()))
            .collect();
        assert_eq!(
            a,
            [
                ("Last".to_owned(), Some("First".to_owned())),
                ("Last".to_owned(), Some("First Middle".to_owned())),
                ("Org Name".to_owned(), None),
                ("van Beethoven".to_owned(), Some("Ludwig".to_owned())),
                ("de la Fuente".to_owned(), Some("Ana".to_owned())),
                ("Smith Jr.".to_owned(), Some("John".to_owned())),
                ("Single".to_owned(), None),
            ]
        );
    }

    #[test]
    fn latex_accents_decoded() {
        let p = one(
            r#"@article{k, title={{\"U}ber {\ss}tra{\ss}e}, author={M{\"u}ller, J{\"o}rg and Jos\'{e} Garc\'ia and {\'E}lie Cartan}, journal={Ann. de l'{\'E}cole}}"#,
        );
        assert_eq!(p.title, "Über ßtraße");
        let fam: Vec<_> = p.authors.iter().map(|a| a.family.as_str()).collect();
        assert_eq!(fam, ["Müller", "García", "Cartan"]);
        assert_eq!(p.authors[0].given.as_deref(), Some("Jörg"));
        assert_eq!(p.authors[1].given.as_deref(), Some("José"));
        assert_eq!(p.authors[2].given.as_deref(), Some("Élie"));
        assert_eq!(p.venue.as_deref(), Some("Ann. de l'École"));
    }

    #[test]
    fn arxiv_detection() {
        let eprint_only = one("@misc{k, title={T}, eprint={2101.00001v2}}");
        assert_eq!(eprint_only.arxiv_id.as_deref(), Some("2101.00001v2"));
        let prefixed = one("@misc{k, title={T}, eprint={2101.00001}, archiveprefix={arXiv}}");
        assert_eq!(prefixed.arxiv_id.as_deref(), Some("2101.00001"));
        let other_archive = one("@misc{k, title={T}, eprint={12345}, eprinttype={pubmed}}");
        assert_eq!(other_archive.arxiv_id, None);
        let direct = one("@misc{k, title={T}, arxiv={arXiv:1706.03762}}");
        assert_eq!(direct.arxiv_id.as_deref(), Some("1706.03762"));
        let journal = one("@article{k, title={T}, journal={arXiv preprint arXiv:1810.04805}}");
        assert_eq!(journal.arxiv_id.as_deref(), Some("1810.04805"));
        let url = one("@misc{k, title={T}, url={https://arxiv.org/abs/2005.14165v4}}");
        assert_eq!(url.arxiv_id.as_deref(), Some("2005.14165v4"));
        let old = one("@misc{k, title={T}, eprint={hep-th/9901001}}");
        assert_eq!(old.arxiv_id.as_deref(), Some("hep-th/9901001"));
        let none = one("@misc{k, title={T}, eprint={not an id}}");
        assert_eq!(none.arxiv_id, None);
    }

    #[test]
    fn doi_forms() {
        assert_eq!(
            one("@misc{k, title={T}, doi={10.1/x}}").doi.as_deref(),
            Some("10.1/x")
        );
        assert_eq!(
            one("@misc{k, title={T}, doi={DOI:10.1/x}}").doi.as_deref(),
            Some("10.1/x")
        );
        assert_eq!(
            one("@misc{k, title={T}, doi={http://dx.doi.org/10.1/x_y}}")
                .doi
                .as_deref(),
            Some("10.1/x_y")
        );
        assert_eq!(one("@misc{k, title={T}, doi={}}").doi, None);
    }

    #[test]
    fn year_forms() {
        assert_eq!(one("@misc{k, title={T}, year={2017}}").year, Some(2017));
        assert_eq!(one("@misc{k, title={T}, year=2017}").year, Some(2017));
        assert_eq!(
            one("@misc{k, title={T}, date={2019-05-02}}").year,
            Some(2019)
        );
        assert_eq!(one("@misc{k, title={T}, year={in press}}").year, None);
        assert_eq!(one("@misc{k, title={T}, year={{2021}}}").year, Some(2021));
    }

    #[test]
    fn pdf_paths() {
        let f = |v: &str| one(&format!("@misc{{k, title={{T}}, file={{{v}}}}}")).pdf_path;
        assert_eq!(f("papers/a.pdf").as_deref(), Some("papers/a.pdf"));
        assert_eq!(f(":papers/a.PDF:PDF").as_deref(), Some("papers/a.PDF"));
        assert_eq!(
            f("Snapshot:s.html:text/html;Full:./pdfs/b.pdf:application/pdf").as_deref(),
            Some("pdfs/b.pdf")
        );
        assert_eq!(f(r"files\c.pdf").as_deref(), Some("files/c.pdf"));
        assert_eq!(f("/abs/a.pdf"), None);
        assert_eq!(f(r"C:\abs\a.pdf"), None);
        assert_eq!(f(":C:\\abs\\a.pdf:PDF"), None);
        assert_eq!(f("notes.txt"), None);
    }

    #[test]
    fn missing_title_falls_back_to_key() {
        let p = one("@misc{only-key}");
        assert_eq!(p.title, "only-key");
        assert!(p.authors.is_empty());
        assert_eq!(p.year, None);
    }

    #[test]
    fn invalid_keys_are_errors_and_skipped() {
        let r = parse_bibtex(
            "\n@article{bad key, title={A}}\n@article{ok1, title={B}}\n@article{ñandú, title={C}}\n@article{, title={D}}\n",
        );
        assert_eq!(r.entries.len(), 1);
        assert_eq!(r.entries[0].cite_key.as_str(), "ok1");
        let lines: Vec<u32> = r.errors.iter().map(|e| e.line).collect();
        assert_eq!(lines, [2, 4, 5]);
        assert!(r.errors[0].message.contains("invalid cite key"));
        assert!(r.errors[0].to_string().starts_with("line 2:"));
    }

    #[test]
    fn duplicate_keys_keep_first() {
        let r = parse_bibtex("@misc{k, title={First}}\n@misc{k, title={Second}}");
        assert_eq!(r.entries.len(), 1);
        assert_eq!(r.entries[0].title, "First");
        assert_eq!(r.errors.len(), 1);
        assert_eq!(r.errors[0].line, 2);
    }

    #[test]
    fn malformed_entries_do_not_poison_the_rest() {
        let r = parse_bibtex("@article{a, title = {Unbalanced}\n@article{b, title={B}}\n");
        // The first entry swallows to EOF (BibTeX does the same): reported, nothing panics.
        assert!(!r.errors.is_empty());
        let r = parse_bibtex("@article{a, title {no equals}, year=2000}\n@article{b, title={B}}");
        assert_eq!(r.errors.len(), 1);
        assert_eq!(r.errors[0].line, 1);
        assert_eq!(r.entries.len(), 2);
        assert_eq!(r.entries[1].title, "B");
        let r =
            parse_bibtex("@article{a, title = \"never closed, year=2000}\n@article{b, title={B}}");
        assert!(!r.errors.is_empty());
    }

    #[test]
    fn crlf_bom_and_unicode() {
        let r = parse_bibtex(
            "\u{feff}@article{k,\r\n  title = {日本語の論文},\r\n  author = {山田, 太郎}\r\n}\r\n@misc{k2, title={x}}\r\n",
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(r.entries[0].title, "日本語の論文");
        assert_eq!(r.entries[0].authors[0].family, "山田");
        let bad = parse_bibtex("\r\n\r\n@misc{bad key}");
        assert_eq!(bad.errors[0].line, 3);
    }

    #[test]
    fn empty_and_entryless_input() {
        assert_eq!(parse_bibtex(""), BibParse::default());
        assert_eq!(parse_bibtex("just text @ and @@@ {}"), BibParse::default());
        assert!(parse_bibtex("@article{").errors.len() == 1);
    }

    #[test]
    fn math_in_title_is_preserved() {
        let p = one(r"@misc{k, title={Bounds for $O(n^{2})$ algorithms}}");
        assert_eq!(p.title, "Bounds for $O(n^{2})$ algorithms");
    }
}
