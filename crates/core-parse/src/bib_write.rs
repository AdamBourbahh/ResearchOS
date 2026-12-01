//! Canonical BibTeX serialization for imported metadata and bibliography exports.

use core_domain::Paper;

pub fn format_bibtex(paper: &Paper) -> String {
    let mut out = format!("@misc{{{},\n", paper.cite_key);
    let mut field = |name: &str, value: &str| {
        let escaped = bib_value(value);
        out.push_str(&format!("  {name} = {{{escaped}}},\n"));
    };
    field("title", &paper.title);
    if !paper.authors.is_empty() {
        let authors = paper
            .authors
            .iter()
            .map(|a| match &a.given {
                Some(given) => format!("{}, {given}", a.family),
                None => a.family.clone(),
            })
            .collect::<Vec<_>>()
            .join(" and ");
        field("author", &authors);
    }
    if let Some(value) = paper.year {
        field("year", &value.to_string());
    }
    for (name, value) in [
        ("journal", &paper.venue),
        ("doi", &paper.doi),
        ("eprint", &paper.arxiv_id),
        ("abstract", &paper.abstract_text),
    ] {
        if let Some(value) = value {
            field(name, value);
        }
    }
    if paper.arxiv_id.is_some() {
        field("archivePrefix", "arXiv");
    }
    if !paper.tags.is_empty() {
        field("keywords", &paper.tags.join(", "));
    }
    out.push_str("}\n");
    out
}

/// TeX control words passed through unchanged (accents, specials and common markup).
const TEX_WORDS: &[&str] = &[
    "u",
    "v",
    "H",
    "r",
    "c",
    "k",
    "d",
    "b",
    "t",
    "ss",
    "o",
    "O",
    "ae",
    "AE",
    "oe",
    "OE",
    "aa",
    "AA",
    "l",
    "L",
    "i",
    "j",
    "textendash",
    "textemdash",
    "textbackslash",
    "textasciitilde",
    "LaTeX",
    "TeX",
    "textquoteleft",
    "textquoteright",
    "textquotedblleft",
    "textquotedblright",
    "emph",
    "textit",
    "textbf",
    "textsc",
    "texttt",
    "textrm",
    "textsf",
    "textsuperscript",
    "textsubscript",
    "mathrm",
    "mathbf",
    "mathit",
    "mathcal",
    "mathbb",
    "ensuremath",
    "url",
    "it",
    "bf",
    "sc",
    "rm",
    "em",
    "tt",
];

/// Length in bytes of the TeX escape or command starting with the backslash at `text[0]`,
/// or `None` when that backslash is a literal character (`C:\path`).
fn tex_token(text: &str) -> Option<usize> {
    let rest = text.strip_prefix('\\')?;
    let next = rest.chars().next()?;
    if "{}$&%#_\"'^`~=.".contains(next) {
        return Some(1 + next.len_utf8());
    }
    let word = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .map_or(rest, |end| &rest[..end]);
    TEX_WORDS.contains(&word).then_some(1 + word.len())
}

/// Brace depth never negative and back to zero, ignoring braces inside TeX escapes.
fn tex_balanced(text: &str) -> bool {
    let mut depth = 0_i32;
    let mut i = 0;
    while let Some(c) = text[i..].chars().next() {
        if c == '\\'
            && let Some(len) = tex_token(&text[i..])
        {
            i += len;
            continue;
        }
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
        i += c.len_utf8();
    }
    depth == 0
}

/// Text outside `$...$`: TeX escapes and known commands pass through; a literal backslash
/// or `~` is spelled out; braces pass only when `braces` (the value balances).
fn bib_text(out: &mut String, text: &str, braces: bool) {
    let mut i = 0;
    while let Some(c) = text[i..].chars().next() {
        if c == '\\'
            && let Some(len) = tex_token(&text[i..])
        {
            out.push_str(&text[i..i + len]);
            i += len;
            continue;
        }
        match c {
            '{' | '}' if braces => out.push(c),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\\' => out.push_str("\\textbackslash{}"),
            '~' => out.push_str("\\textasciitilde{}"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
        i += c.len_utf8();
    }
}

/// `$...$` spans of `value` as byte ranges (inclusive of the dollars).
fn math_spans(value: &str) -> Vec<std::ops::Range<usize>> {
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(begin) = value[from..].find('$').map(|i| from + i)
        && let Some(end) = value[begin + 1..].find('$').map(|i| begin + 1 + i)
    {
        spans.push(begin..end + 1);
        from = end + 1;
    }
    spans
}

/// BibTeX field content for a provider value. Provider text is often TeX already (arXiv:
/// `Schr\"odinger`, `{BERT}`, `$\alpha$`), so it passes through when its braces balance;
/// only what would break the entry (unbalanced braces, stray backslashes) is escaped.
fn bib_value(value: &str) -> String {
    let spans = math_spans(value);
    let braces = tex_balanced(value) && spans.iter().all(|s| tex_balanced(&value[s.clone()]));
    let mut out = String::with_capacity(value.len());
    let mut from = 0;
    for span in spans {
        bib_text(&mut out, &value[from..span.start], braces);
        let math = &value[span.clone()];
        if tex_balanced(math) {
            out.push_str(math);
        } else {
            bib_text(&mut out, math, false);
        }
        from = span.end;
    }
    bib_text(&mut out, &value[from..], braces);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn recognizes_balanced_tex_with_escaped_braces() {
        assert!(super::tex_balanced(r"a \{ {b} \}"));
        assert!(!super::tex_balanced("} {"));
    }
}
