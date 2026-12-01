//! Task files: `planner/tasks/<slug>.md` with YAML frontmatter (`type: task`).
//!
//! Reading extracts the planner fields and the `- [ ]` checklist; writing edits the text in
//! place so unknown frontmatter keys, comments, line endings and the body survive byte for byte.

use std::ops::Range;

use core_domain::planner::{ChecklistItem, Component, TaskKind, TaskPriority, TaskStatus};
use serde_yaml_ng::{Mapping, Value};

pub(crate) const TASKS_DIR: &str = "planner/tasks";
const EXCERPT_CHARS: usize = 200;

/// A checklist line as written in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawItem {
    pub text: String,
    pub done: bool,
}

/// Planner view of one task file.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TaskRow {
    pub title: String,
    pub status: TaskStatus,
    pub kind: TaskKind,
    pub priority: TaskPriority,
    pub due: Option<String>,
    pub due_time: Option<String>,
    pub estimate_min: Option<u32>,
    pub subject: Option<String>,
    pub component: Option<Component>,
    pub checklist: Vec<RawItem>,
    pub excerpt: String,
    /// Frontmatter `importedFrom` (`lockedin:<cuid>`), used for idempotent imports.
    pub imported_from: Option<String>,
    /// Frontmatter has its own `title` key (otherwise the title is the H1 or the file stem).
    pub has_title_key: bool,
}

// ---------------------------------------------------------------------------------------
// Frontmatter and body scanning
// ---------------------------------------------------------------------------------------

pub(crate) struct Span {
    /// Byte range of the YAML between the fences.
    pub yaml: Range<usize>,
    /// Byte offset where the body starts (after the closing fence line).
    pub body: usize,
}

pub(crate) fn frontmatter_span(text: &str) -> Option<Span> {
    let bom = if text.starts_with('\u{feff}') { 3 } else { 0 };
    let mut offset = bom;
    let mut lines = text[bom..].split_inclusive('\n');
    let first = lines.next()?;
    if first.trim_end() != "---" {
        return None;
    }
    offset += first.len();
    let start = offset;
    for line in lines {
        if matches!(line.trim_end(), "---" | "...") {
            return Some(Span {
                yaml: start..offset,
                body: offset + line.len(),
            });
        }
        offset += line.len();
    }
    None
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

/// `- [ ] text`, `* [x] text` (indentation allowed).
pub(crate) fn checklist_line(line: &str) -> Option<RawItem> {
    let t = line.trim_start();
    let t = t
        .strip_prefix("- ")
        .or_else(|| t.strip_prefix("* "))
        .or_else(|| t.strip_prefix("+ "))?
        .trim_start();
    let (done, rest) = match t.get(..3)? {
        "[ ]" => (false, &t[3..]),
        "[x]" | "[X]" => (true, &t[3..]),
        _ => return None,
    };
    if !(rest.is_empty() || rest.starts_with(char::is_whitespace)) {
        return None;
    }
    Some(RawItem {
        text: rest.trim().to_owned(),
        done,
    })
}

/// Target of the first `[[target|alias]]` / `[[target#heading]]` in `text`, without `.md`.
pub(crate) fn wikilink_target(text: &str) -> Option<&str> {
    let inner = text.split_once("[[")?.1.split_once("]]")?.0;
    let target = inner.split(['|', '#']).next()?.trim();
    let target = target.strip_suffix(".md").unwrap_or(target);
    (!target.is_empty()).then_some(target)
}

fn fence_toggle(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("```") || t.starts_with("~~~")
}

/// Which body lines are checklist items (outside code fences).
fn item_flags(lines: &[&str]) -> Vec<bool> {
    let mut fenced = false;
    lines
        .iter()
        .map(|l| {
            if fence_toggle(l) {
                fenced = !fenced;
                false
            } else {
                !fenced && checklist_line(l).is_some()
            }
        })
        .collect()
}

fn first_h1(body: &str) -> Option<String> {
    body.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .and_then(|l| l.strip_prefix("# "))
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
}

fn excerpt(lines: &[&str], flags: &[bool], h1_title: bool) -> String {
    let mut out = String::new();
    let mut skipped_h1 = !h1_title;
    for (l, is_item) in lines.iter().zip(flags) {
        let t = l.trim();
        if *is_item || t.is_empty() {
            continue;
        }
        if !skipped_h1 {
            skipped_h1 = true;
            if t.starts_with("# ") {
                continue;
            }
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(t);
        if out.chars().count() >= EXCERPT_CHARS {
            break;
        }
    }
    out.chars().take(EXCERPT_CHARS).collect()
}

/// Parse a task file. `None` when it has no frontmatter or its `type` is not `task`.
pub(crate) fn parse_task(text: &str, fallback_title: &str) -> Option<TaskRow> {
    let span = frontmatter_span(text)?;
    let map: Mapping = serde_yaml_ng::from_str(&text[span.yaml.clone()]).ok()?;
    let get = |k: &str| map.get(k).and_then(scalar);
    if !get("type")?.eq_ignore_ascii_case("task") {
        return None;
    }
    let body = &text[span.body..];
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let flags = item_flags(&lines);
    let h1 = first_h1(body);
    let title_key = get("title");
    let checklist = lines
        .iter()
        .zip(&flags)
        .filter(|(_, f)| **f)
        .filter_map(|(l, _)| checklist_line(l))
        .collect();
    let date = |k: &str| get(k).filter(|d| core_planner::date::is_valid_date(d));
    Some(TaskRow {
        has_title_key: title_key.is_some(),
        title: title_key
            .or_else(|| h1.clone())
            .unwrap_or_else(|| fallback_title.to_owned()),
        status: match get("status").map(|s| s.to_lowercase()).as_deref() {
            Some("done" | "completed") => TaskStatus::Done,
            Some("discarded") => TaskStatus::Discarded,
            _ => TaskStatus::Open,
        },
        kind: match get("kind").map(|s| s.to_lowercase()).as_deref() {
            Some("exam") => TaskKind::Exam,
            Some("practice") => TaskKind::Practice,
            _ => TaskKind::Task,
        },
        priority: match get("priority").map(|s| s.to_lowercase()).as_deref() {
            Some("low") => TaskPriority::Low,
            Some("high") => TaskPriority::High,
            Some("urgent") => TaskPriority::Urgent,
            _ => TaskPriority::Normal,
        },
        due: date("due"),
        due_time: get("dueTime").filter(|t| core_planner::date::is_valid_time(t)),
        estimate_min: get("estimate").and_then(|e| e.parse().ok()),
        subject: get("subject"),
        component: match get("component").map(|s| s.to_lowercase()).as_deref() {
            Some("theory") => Some(Component::Theory),
            Some("practice") => Some(Component::Practice),
            _ => None,
        },
        checklist,
        excerpt: excerpt(&lines, &flags, h1.is_some() && get("title").is_none()),
        imported_from: get("importedFrom"),
    })
}

// ---------------------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------------------

/// Double-quoted YAML scalar (JSON strings are valid YAML).
pub(crate) fn quote(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_owned())
}

pub(crate) fn status_str(s: TaskStatus) -> &'static str {
    match s {
        TaskStatus::Open => "open",
        TaskStatus::Done => "done",
        TaskStatus::Discarded => "discarded",
    }
}

pub(crate) fn kind_str(k: TaskKind) -> &'static str {
    match k {
        TaskKind::Task => "task",
        TaskKind::Exam => "exam",
        TaskKind::Practice => "practice",
    }
}

pub(crate) fn priority_str(p: TaskPriority) -> &'static str {
    match p {
        TaskPriority::Low => "low",
        TaskPriority::Normal => "normal",
        TaskPriority::High => "high",
        TaskPriority::Urgent => "urgent",
    }
}

pub(crate) fn component_str(c: Component) -> &'static str {
    match c {
        Component::Theory => "theory",
        Component::Practice => "practice",
    }
}

/// Checklist lines for `items`, each ending with `eol`.
pub(crate) fn render_items(items: &[ChecklistItem], eol: &str) -> String {
    items
        .iter()
        .map(|i| format!("- [{}] {}{eol}", if i.done { 'x' } else { ' ' }, i.text))
        .collect()
}

/// One frontmatter edit: `(key, Some(rendered value))` sets, `(key, None)` removes the key.
pub(crate) type FmEdit<'a> = (&'a str, Option<String>);

/// Set/remove top-level frontmatter keys, touching only the lines of those keys. Keys that are
/// missing are appended before the closing fence. Without frontmatter one is created.
pub(crate) fn edit_frontmatter(text: &str, edits: &[FmEdit<'_>]) -> String {
    let Some(span) = frontmatter_span(text) else {
        let adds: String = edits
            .iter()
            .filter_map(|(k, v)| v.as_ref().map(|v| format!("{k}: {v}\n")))
            .collect();
        return format!("---\n{adds}---\n{text}");
    };
    let yaml = &text[span.yaml.clone()];
    let eol = if yaml.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = yaml.split_inclusive('\n').map(str::to_owned).collect();
    for (key, value) in edits {
        let at = lines.iter().position(|l| {
            l.strip_prefix(key)
                .is_some_and(|rest| rest.trim_start_matches([' ', '\t']).starts_with(':'))
        });
        match (at, value) {
            (Some(i), v) => {
                let mut end = i + 1;
                while lines.get(end).is_some_and(|l| {
                    l.starts_with([' ', '\t']) || l.starts_with("- ") || l.trim().is_empty()
                }) {
                    end += 1;
                }
                // Keep trailing blank lines that belong to the next key's spacing.
                while end > i + 1 && lines[end - 1].trim().is_empty() {
                    end -= 1;
                }
                let new = v.as_ref().map(|v| format!("{key}: {v}{eol}"));
                lines.splice(i..end, new);
            }
            (None, Some(v)) => {
                if let Some(last) = lines.last_mut()
                    && !last.ends_with('\n')
                {
                    last.push_str(eol);
                }
                lines.push(format!("{key}: {v}{eol}"));
            }
            (None, None) => {}
        }
    }
    format!(
        "{}{}{}",
        &text[..span.yaml.start],
        lines.concat(),
        &text[span.yaml.end..]
    )
}

/// Replace the free text and/or the checklist of the body (everything after the frontmatter).
/// With only `items` the free text is untouched; with `free` the body is regenerated as free
/// text followed by the checklist (the new one, else the existing lines).
pub(crate) fn edit_body(
    text: &str,
    body_start: usize,
    free: Option<&str>,
    items: Option<&[ChecklistItem]>,
) -> String {
    if free.is_none() && items.is_none() {
        return text.to_owned();
    }
    let (head, body) = text.split_at(body_start);
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let flags = item_flags(&lines);
    let kept = |want: bool| -> String {
        lines
            .iter()
            .zip(&flags)
            .filter(|(_, f)| **f == want)
            .map(|(l, _)| *l)
            .collect()
    };
    let with_eol = |mut s: String| {
        if !s.is_empty() && !s.ends_with('\n') {
            s.push_str(eol);
        }
        s
    };
    match (free, items) {
        (None, Some(new)) => {
            let rendered = render_items(new, eol);
            if let Some(first) = flags.iter().position(|f| *f) {
                let before: String = lines[..first].concat();
                let after: String = lines[first..]
                    .iter()
                    .zip(&flags[first..])
                    .filter(|(_, f)| !**f)
                    .map(|(l, _)| *l)
                    .collect();
                format!("{head}{before}{rendered}{after}")
            } else if rendered.is_empty() {
                text.to_owned()
            } else {
                let mut b = with_eol(body.to_owned());
                if !b.trim().is_empty() {
                    b.push_str(eol);
                }
                format!("{head}{b}{rendered}")
            }
        }
        (Some(free), new) => {
            let checklist = with_eol(match new {
                Some(new) => render_items(new, eol),
                None => kept(true),
            });
            let free = free.trim_matches(['\r', '\n']);
            let mut b = String::from(eol);
            if !free.is_empty() {
                b.push_str(free);
                b.push_str(eol);
            }
            if !checklist.is_empty() {
                if !free.is_empty() {
                    b.push_str(eol);
                }
                b.push_str(&checklist);
            }
            format!("{head}{b}")
        }
        (None, None) => text.to_owned(),
    }
}

/// Replace the text of the leading H1 (keeps its line ending); `None` when there is no H1.
pub(crate) fn replace_h1(text: &str, body_start: usize, title: &str) -> Option<String> {
    let body = &text[body_start..];
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let t = line.trim();
        if t.is_empty() {
            offset += line.len();
            continue;
        }
        if t.starts_with("# ") {
            let eol = &line[line.trim_end_matches(['\r', '\n']).len()..];
            let at = body_start + offset;
            return Some(format!(
                "{}# {title}{eol}{}",
                &text[..at],
                &text[at + line.len()..]
            ));
        }
        return None;
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const FILE: &str = "---\ntype: task\ntitle: \"Lab report\"\nstatus: open\n# my comment\ncustom: [a, b]\nmeta:\n  nested: 1\ndue: 2026-12-05\n---\n\n# Heading\n\nSome *free* text.\n\n- [ ] first\n- [x] [[planner/tasks/other|Other]]\n";

    #[test]
    fn parses_fields_checklist_and_excerpt() {
        let t = parse_task(FILE, "stem").unwrap();
        assert_eq!(t.title, "Lab report");
        assert_eq!(
            (t.status, t.kind, t.priority),
            (TaskStatus::Open, TaskKind::Task, TaskPriority::Normal)
        );
        assert_eq!(t.due.as_deref(), Some("2026-12-05"));
        assert_eq!(t.excerpt, "# Heading Some *free* text.");
        assert_eq!(
            t.checklist,
            [
                RawItem {
                    text: "first".into(),
                    done: false
                },
                RawItem {
                    text: "[[planner/tasks/other|Other]]".into(),
                    done: true
                }
            ]
        );
        assert!(t.has_title_key);
    }

    #[test]
    fn requires_type_task_and_falls_back_to_h1_then_stem() {
        assert!(parse_task("---\ntype: note\n---\nx", "s").is_none());
        assert!(parse_task("no frontmatter", "s").is_none());
        let t = parse_task("---\ntype: task\n---\n# From H1\ntext\n", "stem").unwrap();
        assert_eq!(t.title, "From H1");
        assert_eq!(t.excerpt, "text");
        assert!(!t.has_title_key);
        assert_eq!(
            parse_task("---\ntype: Task\n---\n", "stem").unwrap().title,
            "stem"
        );
    }

    #[test]
    fn reads_every_enum_and_rejects_bad_values() {
        let t = parse_task(
            "---\ntype: task\nstatus: done\nkind: exam\npriority: urgent\ndue: 2026-02-30\ndueTime: \"9:00\"\nestimate: 90\nsubject: Math\ncomponent: practice\nimportedFrom: lockedin:abc\n---\n",
            "s",
        )
        .unwrap();
        assert_eq!(
            (t.status, t.kind, t.priority),
            (TaskStatus::Done, TaskKind::Exam, TaskPriority::Urgent)
        );
        assert_eq!((t.due, t.due_time), (None, None));
        assert_eq!(
            (t.estimate_min, t.subject.as_deref(), t.component),
            (Some(90), Some("Math"), Some(Component::Practice))
        );
        assert_eq!(t.imported_from.as_deref(), Some("lockedin:abc"));
        // unquoted times that YAML reads as numbers or sexagesimals still degrade gracefully
        let t = parse_task("---\ntype: task\ndueTime: 18:00\n---\n", "s").unwrap();
        assert!(t.due_time.as_deref().is_none_or(|v| v == "18:00"));
    }

    #[test]
    fn checklist_ignores_code_fences_and_non_items() {
        let text = "---\ntype: task\n---\n```\n- [ ] in fence\n```\n- [ ] real\n- [] not\n-[ ] not\n* [X] star\n  - [ ] nested\n- [ ]x\n";
        let t = parse_task(text, "s").unwrap();
        let items: Vec<_> = t
            .checklist
            .iter()
            .map(|i| (i.text.as_str(), i.done))
            .collect();
        assert_eq!(items, [("real", false), ("star", true), ("nested", false)]);
    }

    #[test]
    fn edit_frontmatter_changes_only_the_named_lines() {
        let out = edit_frontmatter(
            FILE,
            &[
                ("status", Some("done".into())),
                ("due", None),
                ("priority", Some("high".into())),
            ],
        );
        let expected = FILE
            .replace("status: open", "status: done")
            .replace("due: 2026-12-05\n", "priority: high\n");
        assert_eq!(out, expected);
        // Replacing a key with a nested block removes the whole block.
        let out = edit_frontmatter(FILE, &[("meta", Some("1".into()))]);
        assert!(out.contains("meta: 1\ndue: 2026-12-05\n"));
        assert!(!out.contains("nested"));
        // Unknown keys and comments stay put.
        assert!(out.contains("# my comment\ncustom: [a, b]\n"));
    }

    #[test]
    fn edit_frontmatter_keeps_crlf_and_creates_missing_frontmatter() {
        let crlf = "---\r\ntype: task\r\nstatus: open\r\n---\r\nbody\r\n";
        let out = edit_frontmatter(
            crlf,
            &[
                ("status", Some("done".into())),
                ("due", Some("2026-12-05".into())),
            ],
        );
        assert_eq!(
            out,
            "---\r\ntype: task\r\nstatus: done\r\ndue: 2026-12-05\r\n---\r\nbody\r\n"
        );
        let out = edit_frontmatter("hello\n", &[("type", Some("task".into()))]);
        assert_eq!(out, "---\ntype: task\n---\nhello\n");
    }

    #[test]
    fn edit_body_checklist_only_keeps_free_text() {
        let span = frontmatter_span(FILE).unwrap();
        let items = [
            ChecklistItem {
                text: "a".into(),
                done: true,
                link: None,
            },
            ChecklistItem {
                text: "b".into(),
                done: false,
                link: None,
            },
            ChecklistItem {
                text: "c".into(),
                done: false,
                link: None,
            },
        ];
        let out = edit_body(FILE, span.body, None, Some(&items));
        assert!(out.starts_with(&FILE[..FILE.find("- [ ] first").unwrap()]));
        assert!(out.ends_with("- [x] a\n- [ ] b\n- [ ] c\n"));
        let cleared = edit_body(FILE, span.body, None, Some(&[]));
        assert!(cleared.ends_with("Some *free* text.\n\n"));
        assert!(!cleared.contains("- ["));
        // No checklist yet: appended after a blank line.
        let plain = "---\ntype: task\n---\ntext";
        let s = frontmatter_span(plain).unwrap();
        assert_eq!(
            edit_body(plain, s.body, None, Some(&items[..1])),
            "---\ntype: task\n---\ntext\n\n- [x] a\n"
        );
    }

    #[test]
    fn edit_body_free_text_keeps_the_checklist() {
        let span = frontmatter_span(FILE).unwrap();
        let out = edit_body(FILE, span.body, Some("New text\n\n\n"), None);
        assert!(
            out.ends_with("---\n\nNew text\n\n- [ ] first\n- [x] [[planner/tasks/other|Other]]\n")
        );
        assert_eq!(edit_body(FILE, span.body, None, None), FILE);
    }

    #[test]
    fn h1_replacement() {
        let span = frontmatter_span(FILE).unwrap();
        let out = replace_h1(FILE, span.body, "Renamed").unwrap();
        assert!(out.contains("\n# Renamed\n\nSome"));
        assert_eq!(
            replace_h1("---\ntype: task\n---\ntext\n# late\n", 17, "x"),
            None
        );
        assert_eq!(replace_h1("---\ntype: task\n---\n", 17, "x"), None);
    }

    #[test]
    fn quote_escapes_for_yaml() {
        assert_eq!(quote("a \"b\" \\ c: d"), r#""a \"b\" \\ c: d""#);
        let m: Mapping =
            serde_yaml_ng::from_str(&format!("t: {}", quote("x: y # z\nnew"))).unwrap();
        assert_eq!(m.get("t").and_then(Value::as_str), Some("x: y # z\nnew"));
    }
}
