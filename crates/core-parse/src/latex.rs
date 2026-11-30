//! Minimal LaTeX-to-Unicode decoding for BibTeX field values.

use unicode_normalization::UnicodeNormalization;

/// Combining mark for a symbol accent command (`\"`, `\'`, ...).
fn symbol_accent(c: char) -> Option<char> {
    Some(match c {
        '`' => '\u{300}',
        '\'' => '\u{301}',
        '^' => '\u{302}',
        '~' => '\u{303}',
        '=' => '\u{304}',
        '.' => '\u{307}',
        '"' => '\u{308}',
        _ => return None,
    })
}

/// Combining mark for a letter accent command (`\v`, `\c`, ...).
fn letter_accent(name: &str) -> Option<char> {
    Some(match name {
        "u" => '\u{306}',
        "v" => '\u{30C}',
        "H" => '\u{30B}',
        "r" => '\u{30A}',
        "c" => '\u{327}',
        "k" => '\u{328}',
        "d" => '\u{323}',
        "b" => '\u{331}',
        _ => return None,
    })
}

fn special(name: &str) -> Option<&'static str> {
    Some(match name {
        "ss" => "ß",
        "o" => "ø",
        "O" => "Ø",
        "ae" => "æ",
        "AE" => "Æ",
        "oe" => "œ",
        "OE" => "Œ",
        "aa" => "å",
        "AA" => "Å",
        "l" => "ł",
        "L" => "Ł",
        "i" => "i",
        "j" => "j",
        "textendash" => "–",
        "textemdash" => "—",
        "textbackslash" => "\\",
        "textasciitilde" => "~",
        "LaTeX" => "LaTeX",
        "TeX" => "TeX",
        "textquoteleft" => "‘",
        "textquoteright" => "’",
        "textquotedblleft" => "“",
        "textquotedblright" => "”",
        _ => return None,
    })
}

fn compose(base: char, mark: char) -> String {
    [base, mark].into_iter().nfc().collect()
}

fn skip_spaces(chars: &[char], mut i: usize) -> usize {
    while chars.get(i).is_some_and(|c| *c == ' ' || *c == '\t') {
        i += 1;
    }
    i
}

/// Index of the `}` matching the `{` at `open`, if any.
fn matching_brace(chars: &[char], open: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (k, c) in chars.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// Apply `mark` to the argument starting at `j` (`{x}`, `x`, `\i`); returns text and next index.
fn accent_argument(chars: &[char], j: usize, mark: char) -> (String, usize) {
    let Some(&first) = chars.get(j) else {
        return (String::new(), j);
    };
    if first == '{' {
        let close = matching_brace(chars, j).unwrap_or(chars.len());
        let inner: String = chars[j + 1..close.min(chars.len())].iter().collect();
        let inner = inner.trim();
        let (base, rest) = if let Some(r) = inner.strip_prefix("\\i") {
            ('i', r)
        } else if let Some(r) = inner.strip_prefix("\\j") {
            ('j', r)
        } else {
            let mut it = inner.chars();
            match it.next() {
                Some(c) => (c, it.as_str()),
                None => return (String::new(), close + 1),
            }
        };
        let text = format!("{}{}", compose(base, mark), decode(rest));
        return (text, close + 1);
    }
    if first == '\\' {
        if let Some(&n) = chars.get(j + 1)
            && (n == 'i' || n == 'j')
            && !chars.get(j + 2).is_some_and(|c| c.is_alphabetic())
        {
            return (compose(n, mark), j + 2);
        }
        return (String::new(), j);
    }
    (compose(first, mark), j + 1)
}

/// Handle the command starting at the backslash `chars[i]`; returns the next index.
fn command(chars: &[char], i: usize, out: &mut String) -> usize {
    let Some(&next) = chars.get(i + 1) else {
        return i + 1;
    };
    if let Some(mark) = symbol_accent(next) {
        let (text, end) = accent_argument(chars, skip_spaces(chars, i + 2), mark);
        out.push_str(&text);
        return end;
    }
    if next.is_ascii_alphabetic() {
        let mut end = i + 1;
        while chars.get(end).is_some_and(char::is_ascii_alphabetic) {
            end += 1;
        }
        let name: String = chars[i + 1..end].iter().collect();
        if let Some(mark) = letter_accent(&name) {
            let (text, e) = accent_argument(chars, skip_spaces(chars, end), mark);
            out.push_str(&text);
            return e;
        }
        if let Some(s) = special(&name) {
            out.push_str(s);
        }
        // TeX swallows the spaces after a control word; an empty `{}` terminator too.
        let mut e = skip_spaces(chars, end);
        if chars.get(e) == Some(&'{') && chars.get(e + 1) == Some(&'}') {
            e += 2;
        }
        return e;
    }
    match next {
        '&' | '%' | '$' | '#' | '_' | '{' | '}' => out.push(next),
        ' ' | ',' | ';' | '!' | '\\' => out.push(' '),
        _ => {}
    }
    i + 2
}

/// Decode LaTeX accents/escapes, drop protective braces, turn `~` into a space and
/// collapse whitespace. `$...$` math is copied verbatim.
pub(crate) fn decode(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '$' => match chars[i + 1..].iter().position(|&c| c == '$') {
                Some(rel) => {
                    let end = i + 1 + rel;
                    out.extend(&chars[i..=end]);
                    i = end + 1;
                }
                None => {
                    out.push('$');
                    i += 1;
                }
            },
            '{' | '}' => i += 1,
            '~' => {
                out.push(' ');
                i += 1;
            }
            '\\' => i = command(&chars, i, &mut out),
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn accents_in_every_common_form() {
        assert_eq!(decode(r#"J{\"o}rg"#), "Jörg");
        assert_eq!(decode(r#"J\"{o}rg"#), "Jörg");
        assert_eq!(decode(r#"J\"orgen"#), "Jörgen");
        assert_eq!(decode(r"Jos{\'e}"), "José");
        assert_eq!(decode(r"Jos\'{e}"), "José");
        assert_eq!(decode(r"Fran\c{c}ois"), "François");
        assert_eq!(decode(r"Fran\c cois"), "François");
        assert_eq!(decode(r"Dvo\v{r}\'ak"), "Dvořák");
        assert_eq!(decode(r"{\'\i}"), "í");
        assert_eq!(decode(r"\'{\i}"), "í");
        assert_eq!(
            decode(r"Se\~nor \`a \^o \=a \.z \u{g} \H{o} \k{a} \r{a}"),
            "Señor à ô ā ż ğ ő ą å"
        );
    }

    #[test]
    fn special_letters_and_escapes() {
        assert_eq!(decode(r"Stra{\ss}e"), "Straße");
        assert_eq!(decode(r"Stra\ss e"), "Straße");
        assert_eq!(decode(r"Stra\ss{}e"), "Straße");
        assert_eq!(
            decode(r"\O resund"),
            "Øresund",
            "space after a control word is swallowed"
        );
        assert_eq!(decode(r"{\AA}ngstr{\o}m"), "Ångstrøm");
        assert_eq!(decode(r"{\ae}{\l}"), "æł");
        assert_eq!(
            decode(r"Tom \& Jerry 100\% \#1 a\_b \$5"),
            "Tom & Jerry 100% #1 a_b $5"
        );
    }

    #[test]
    fn commands_braces_and_whitespace() {
        assert_eq!(
            decode("{BERT}: Pre-training of {Deep}   Models"),
            "BERT: Pre-training of Deep Models"
        );
        assert_eq!(
            decode(r"\textit{Attention} is \emph{all} you need"),
            "Attention is all you need"
        );
        assert_eq!(decode("a~b\n  c"), "a b c");
        assert_eq!(decode(r"{{Nested {Braces}}}"), "Nested Braces");
        assert_eq!(decode("pages 1\\-2"), "pages 12");
    }

    #[test]
    fn math_is_preserved() {
        assert_eq!(
            decode(r"The $\alpha_{t}$-divergence"),
            r"The $\alpha_{t}$-divergence"
        );
        assert_eq!(decode("costs $5"), "costs $5");
    }

    #[test]
    fn malformed_input_does_not_panic() {
        for s in [
            "\\", "{", "}", "\\'", "\\\"{", "\\c", "$", r"\v{", "{\\\"o", "\\\\",
        ] {
            let _ = decode(s);
        }
        assert_eq!(decode("\\"), "");
    }
}
