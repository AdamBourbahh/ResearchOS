use crate::note::split_frontmatter;
use core_domain::CardKind;
use pulldown_cmark::{Event, Options, Parser, Tag};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudyDirective {
    pub anchor: Option<String>,
    pub kind: CardKind,
    pub line: u32,
    pub front: String,
    pub back: String,
}

// ::recall [anchor] Question and #derivation [anchor] Prompt end at :::,
// the next directive, or a Markdown heading. Code blocks may be part of an answer.
pub fn parse_study(text: &str) -> Vec<StudyDirective> {
    if !text.contains("::recall") && !text.contains("#derivation") {
        return Vec::new();
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (_, body) = split_frontmatter(text);
    let mut hidden = Parser::new_ext(&text[body..], Options::empty())
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(event, Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock))
                .then_some((range.start + body)..(range.end + body))
        })
        .peekable();
    let mut cards = Vec::new();
    let mut current: Option<(StudyDirective, usize)> = None;
    let mut offset = body;
    let line_offset = text[..body].bytes().filter(|b| *b == b'\n').count();
    for (i, line) in text[body..].split_inclusive('\n').enumerate() {
        while hidden.peek().is_some_and(|range| range.end <= offset) {
            hidden.next();
        }
        if !hidden
            .peek()
            .is_some_and(|range| range.start < offset + line.len())
        {
            let trimmed = line.trim_end();
            let next = header(trimmed);
            if next.is_some() || trimmed == ":::" || is_heading(trimmed) {
                finish(text, offset, &mut current, &mut cards);
            }
            if let Some((kind, anchor, front)) = next {
                current = Some((
                    StudyDirective {
                        anchor,
                        kind,
                        line: u32::try_from(line_offset + i + 1).unwrap_or(u32::MAX),
                        front: front.to_owned(),
                        back: String::new(),
                    },
                    offset + line.len(),
                ));
            }
        }
        offset += line.len();
    }
    finish(text, text.len(), &mut current, &mut cards);
    cards
}

fn is_heading(line: &str) -> bool {
    line.starts_with('#') && line.trim_start_matches('#').starts_with(' ')
}

fn header(line: &str) -> Option<(CardKind, Option<String>, &str)> {
    let (kind, prompt) = if let Some(tail) = line.strip_prefix("::recall ") {
        (CardKind::Recall, tail.trim())
    } else {
        (
            CardKind::Derivation,
            line.strip_prefix("#derivation ")?.trim(),
        )
    };
    let (anchor, front) = if let Some((key, rest)) =
        prompt.strip_prefix('[').and_then(|s| s.split_once(']'))
        && rest.starts_with(' ')
        && !key.is_empty()
        && key.len() <= 80
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        (Some(key.to_owned()), rest.trim())
    } else {
        (None, prompt)
    };
    (!front.is_empty() && front.len() <= 4_096).then_some((kind, anchor, front))
}

fn finish(
    text: &str,
    end: usize,
    current: &mut Option<(StudyDirective, usize)>,
    cards: &mut Vec<StudyDirective>,
) {
    if let Some((mut card, start)) = current.take() {
        let answer = text[start..end].trim();
        if !answer.is_empty() && answer.len() <= 24 * 1024 {
            card.back = answer.to_owned();
            cards.push(card);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_labeled_cards_without_reading_code_or_frontmatter_as_directives() {
        let text = "---\ntitle: Example\n---\n\x60\x60\x60\n::recall fake\nno\n\x60\x60\x60\n\
            ::recall [a] Question?\nAnswer\n\x60\x60\x60\n#derivation ignored\n\x60\x60\x60\n:::\n\
            #derivation Derive this\nSymbolic proof\n## Next\nUnrelated.";
        let cards = parse_study(text);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].line, 8);
        assert_eq!(cards[0].anchor.as_deref(), Some("a"));
        assert!(cards[0].back.contains("#derivation ignored"));
        assert_eq!(cards[1].back, "Symbolic proof");
    }
}
