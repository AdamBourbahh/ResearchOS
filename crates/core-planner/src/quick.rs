//! Natural-language quick add (`Practice 2 fri 18:00 #math`, `Repasar tema 4 mañana 18:00 #prog`).
//!
//! Ported from Locked-In `quick-parse.ts`: Spanish forms keep working, English ones are added.
//! Recognised, in this order: `#subject` (accent-insensitive, matched by whole name, prefix or
//! any word), a time (`18:00`, `9:30`, `9h`, `9am`, `at 9`, `a las 9:30`), then one date form
//! (`today/hoy`, `tomorrow/mañana`, `day after tomorrow/pasado mañana`, `next week`, weekday
//! names and abbreviations, `in 3 days/en 2 semanas`, `dd/mm[/yy[yy]]`, `yyyy-mm-dd`). Without
//! a date the task is due `today`. The recognised tokens are removed from the title.

use core_domain::planner::{QuickTask, Subject, TaskKind};
use unicode_normalization::UnicodeNormalization;

use crate::date;

struct Tok {
    text: String,
    /// Accent-stripped lowercase, trailing punctuation removed.
    norm: String,
}

/// Lowercase and strip combining marks (`Análisis` -> `analisis`).
pub fn normalize(value: &str) -> String {
    value
        .nfd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .flat_map(char::to_lowercase)
        .collect()
}

fn tokenize(input: &str) -> Vec<Tok> {
    input
        .nfc()
        .collect::<String>()
        .split_whitespace()
        .map(|w| Tok {
            norm: normalize(w)
                .trim_end_matches([',', '.', ';', '!', '?'])
                .to_owned(),
            text: w.to_owned(),
        })
        .collect()
}

fn digits(s: &str, min: usize, max: usize) -> Option<u32> {
    ((min..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// Minutes since midnight for `18:00`, `9:30`, `9h`, `9am`, `9:30pm`.
fn time_of(tok: &str) -> Option<u32> {
    let (body, meridiem) = if let Some(b) = tok.strip_suffix("am") {
        (b, Some(false))
    } else if let Some(b) = tok.strip_suffix("pm") {
        (b, Some(true))
    } else {
        (tok, None)
    };
    let (h, m) = if let Some((h, m)) = body.split_once(':') {
        (h, m)
    } else if meridiem.is_some() {
        (body, "00")
    } else {
        (body.strip_suffix('h')?, "00")
    };
    let h = digits(h, 1, 2)?;
    let m = if m.len() == 2 {
        digits(m, 2, 2)?
    } else {
        return None;
    };
    if m > 59 {
        return None;
    }
    let h = match meridiem {
        None if h < 24 => h,
        Some(pm) if (1..=12).contains(&h) => h % 12 + if pm { 12 } else { 0 },
        _ => return None,
    };
    Some(h * 60 + m)
}

fn weekday_of(tok: &str) -> Option<u8> {
    Some(match tok {
        "lunes" | "monday" | "mon" => 1,
        "martes" | "tuesday" | "tue" | "tues" => 2,
        "miercoles" | "wednesday" | "wed" => 3,
        "jueves" | "thursday" | "thu" | "thur" | "thurs" => 4,
        "viernes" | "friday" | "fri" => 5,
        "sabado" | "saturday" | "sat" => 6,
        "domingo" | "sunday" | "sun" => 7,
        _ => return None,
    })
}

fn is_prefix(tok: &Tok) -> bool {
    matches!(tok.norm.as_str(), "el" | "on" | "by")
}

fn find_subject<'a>(needle: &str, subjects: &'a [Subject]) -> Option<&'a Subject> {
    let squashed = |s: &Subject| normalize(&s.name).split_whitespace().collect::<String>();
    subjects
        .iter()
        .find(|s| squashed(s) == needle)
        .or_else(|| subjects.iter().find(|s| squashed(s).starts_with(needle)))
        .or_else(|| {
            subjects.iter().find(|s| {
                normalize(&s.name)
                    .split_whitespace()
                    .any(|w| w.starts_with(needle))
            })
        })
}

/// Remove `start..end` and return a preceding prefix word as well (`el`, `on`, `by`).
fn cut(toks: &mut Vec<Tok>, start: usize, end: usize) {
    let start = if start > 0 && is_prefix(&toks[start - 1]) {
        start - 1
    } else {
        start
    };
    toks.drain(start..end);
}

/// `(tokens used, due date)` for a date phrase starting at `toks[i]`.
fn date_phrase(toks: &[Tok], i: usize, today: &str) -> Option<(usize, String)> {
    let w = |k: usize| toks.get(i + k).map(|t| t.norm.as_str());
    let shift = |n: i64| date::add_days(today, n);
    match (w(0)?, w(1), w(2)) {
        ("hoy" | "today", ..) => Some((1, today.to_owned())),
        ("manana" | "tomorrow" | "tmrw", ..) => Some((1, shift(1)?)),
        ("pasado", Some("manana"), _) => Some((2, shift(2)?)),
        ("day", Some("after"), Some("tomorrow")) => Some((3, shift(2)?)),
        ("next", Some("week"), _) | ("proxima", Some("semana"), _) => Some((2, shift(7)?)),
        ("en" | "in", Some(n), Some(unit)) => {
            let n = i64::from(digits(n, 1, 2)?);
            let mult = match unit {
                "dia" | "dias" | "day" | "days" => 1,
                "semana" | "semanas" | "week" | "weeks" => 7,
                _ => return None,
            };
            Some((3, shift(n * mult)?))
        }
        _ => None,
    }
}

fn weekday_phrase(toks: &[Tok], i: usize, today: &str) -> Option<(usize, usize, String)> {
    // `(start, end, date)`: an optional `next`/`proximo` before the weekday is consumed too.
    let target = i64::from(weekday_of(&toks[i].norm)?);
    let next = i > 0 && matches!(toks[i - 1].norm.as_str(), "next" | "proximo");
    let today_wd = i64::from(date::weekday(today)?);
    let mut diff = (target - today_wd).rem_euclid(7);
    if next && diff == 0 {
        diff = 7;
    }
    let start = if next { i - 1 } else { i };
    Some((start, i + 1, date::add_days(today, diff)?))
}

/// `dd/mm`, `dd/mm/yy[yy]`, `yyyy-mm-dd`; `None` for impossible dates.
fn numeric_date(tok: &str, today: &str) -> Option<String> {
    if date::is_valid_date(tok) {
        return Some(tok.to_owned());
    }
    let mut parts = tok.split('/');
    let day = digits(parts.next()?, 1, 2)?;
    let month = digits(parts.next()?, 1, 2)?;
    let year = parts.next();
    if parts.next().is_some() {
        return None;
    }
    let (ty, _, _) = date::parse_date(today)?;
    let explicit = match year {
        None => None,
        Some(y) if y.len() == 2 => Some(2000 + i64::from(digits(y, 2, 2)?)),
        Some(y) => Some(i64::from(digits(y, 4, 4)?)),
    };
    let year = explicit.unwrap_or(ty);
    if !date::valid_ymd(year, month, day) {
        return None;
    }
    let iso = date::format_ymd(year, month, day);
    // Without a year and already past: next year (when that date exists).
    if explicit.is_none() && iso.as_str() < today {
        return date::valid_ymd(year + 1, month, day)
            .then(|| date::format_ymd(year + 1, month, day));
    }
    Some(iso)
}

fn kind_of(title_words: &[Tok]) -> TaskKind {
    match title_words.first().map(|t| t.norm.as_str()) {
        Some("exam" | "test" | "examen") => TaskKind::Exam,
        Some("practice" | "lab" | "practica" | "laboratorio") => TaskKind::Practice,
        _ => TaskKind::Task,
    }
}

/// Parse quick-add `input` against the workspace `subjects`; `today` is `YYYY-MM-DD`.
pub fn parse_quick(input: &str, subjects: &[Subject], today: &str) -> QuickTask {
    let mut toks = tokenize(input);
    let mut due = today.to_owned();
    let mut due_time = None;
    let mut subject = None;

    // #subject
    for i in 0..toks.len() {
        let Some(rest) = toks[i].norm.strip_prefix('#') else {
            continue;
        };
        let valid = !rest.is_empty()
            && rest
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-');
        if let Some(found) = valid.then(|| find_subject(rest, subjects)).flatten() {
            subject = Some(found.name.clone());
            toks.remove(i);
            break;
        }
    }

    // time, optionally introduced by `at` / `a las`
    for i in 0..toks.len() {
        let (len, minutes) = match time_of(&toks[i].norm) {
            Some(m) => (1, m),
            None => {
                let bare = (toks[i].norm == "at" || toks[i].norm == "las")
                    .then(|| toks.get(i + 1))
                    .flatten()
                    .and_then(|t| {
                        time_of(&t.norm)
                            .or_else(|| digits(&t.norm, 1, 2).filter(|h| *h < 24).map(|h| h * 60))
                    });
                match bare {
                    Some(m) => (2, m),
                    None => continue,
                }
            }
        };
        let mut start = i;
        if len == 2 && toks[i].norm == "las" && i > 0 && toks[i - 1].norm == "a" {
            start -= 1;
        } else if len == 1 && i > 0 && matches!(toks[i - 1].norm.as_str(), "at" | "las") {
            start -= 1;
            if start > 0 && toks[start].norm == "las" && toks[start - 1].norm == "a" {
                start -= 1;
            }
        }
        due_time = Some(date::format_time(minutes));
        toks.drain(start..i + len);
        break;
    }

    // date: phrases, then weekdays, then numeric forms
    let mut found = false;
    for i in 0..toks.len() {
        if let Some((n, d)) = date_phrase(&toks, i, today) {
            due = d;
            cut(&mut toks, i, i + n);
            found = true;
            break;
        }
    }
    if !found {
        for i in 0..toks.len() {
            if let Some((start, end, d)) = weekday_phrase(&toks, i, today) {
                due = d;
                cut(&mut toks, start, end);
                found = true;
                break;
            }
        }
    }
    if !found {
        for i in 0..toks.len() {
            if let Some(d) = numeric_date(&toks[i].norm, today) {
                due = d;
                cut(&mut toks, i, i + 1);
                break;
            }
        }
    }

    let kind = kind_of(&toks);
    let title = toks
        .iter()
        .map(|t| t.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    QuickTask {
        title,
        due,
        due_time,
        subject,
        kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subjects() -> Vec<Subject> {
        ["Programación", "Análisis Matemático", "Bases de Datos"]
            .iter()
            .map(|n| Subject {
                name: (*n).to_owned(),
                color: "#112233".to_owned(),
            })
            .collect()
    }

    // Sunday 22 November 2026.
    const TODAY: &str = "2026-11-22";

    fn q(input: &str) -> QuickTask {
        parse_quick(input, &subjects(), TODAY)
    }

    #[test]
    fn recognises_relative_date_time_and_subject() {
        let p = q("Repasar tema 4 mañana 18:00 #prog");
        assert_eq!(p.title, "Repasar tema 4");
        assert_eq!(p.due, "2026-11-23");
        assert_eq!(p.due_time.as_deref(), Some("18:00"));
        assert_eq!(p.subject.as_deref(), Some("Programación"));
    }

    #[test]
    fn finds_subject_by_any_word_without_accents() {
        assert_eq!(
            q("Ejercicios #analisis").subject.as_deref(),
            Some("Análisis Matemático")
        );
        assert_eq!(
            q("Modelo ER #datos").subject.as_deref(),
            Some("Bases de Datos")
        );
        assert_eq!(
            q("Ejercicios #matematico").subject.as_deref(),
            Some("Análisis Matemático")
        );
        assert_eq!(
            q("x #basesdedatos").subject.as_deref(),
            Some("Bases de Datos")
        );
    }

    #[test]
    fn keeps_hash_text_when_no_subject_fits() {
        let p = q("Leer #historia");
        assert_eq!(p.subject, None);
        assert_eq!(p.title, "Leer #historia");
    }

    #[test]
    fn weekdays_today_counts_when_it_matches() {
        assert_eq!(q("Examen viernes").due, "2026-11-27");
        assert_eq!(q("Entrega domingo").due, "2026-11-22");
        assert_eq!(q("Práctica el miércoles").due, "2026-11-25");
        assert_eq!(q("Práctica el miércoles").title, "Práctica");
    }

    #[test]
    fn day_after_tomorrow_in_n_days_and_weeks() {
        assert_eq!(q("A pasado mañana").due, "2026-11-24");
        assert_eq!(q("A pasado mañana").title, "A");
        assert_eq!(q("B en 3 días").due, "2026-11-25");
        assert_eq!(q("C en 2 semanas").due, "2026-12-06");
    }

    #[test]
    fn dd_mm_rolls_to_next_year_and_rejects_impossible_dates() {
        assert_eq!(q("Final 12/12").due, "2026-12-12");
        assert_eq!(q("Recuperación 10/02").due, "2027-02-10");
        let bad = q("Algo 31/02");
        assert_eq!(bad.due, TODAY);
        assert_eq!(bad.title, "Algo 31/02");
    }

    #[test]
    fn accepts_9h_and_9_30_times() {
        assert_eq!(q("Tutoría 9h").due_time.as_deref(), Some("09:00"));
        assert_eq!(q("Tutoría a las 9:30").due_time.as_deref(), Some("09:30"));
        assert_eq!(q("Tutoría a las 9:30").title, "Tutoría");
    }

    #[test]
    fn without_date_due_is_today() {
        let p = q("Comprar apuntes");
        assert_eq!(p.title, "Comprar apuntes");
        assert_eq!(p.due, TODAY);
        assert_eq!(p.due_time, None);
        assert_eq!(p.kind, TaskKind::Task);
    }

    #[test]
    fn english_dates_and_times() {
        assert_eq!(q("Read paper tomorrow").due, "2026-11-23");
        assert_eq!(q("Read paper tomorrow").title, "Read paper");
        assert_eq!(q("Submit fri").due, "2026-11-27");
        assert_eq!(q("Submit on Friday").title, "Submit");
        assert_eq!(q("Call in 3 days").due, "2026-11-25");
        assert_eq!(q("Call in 2 weeks").due, "2026-12-06");
        assert_eq!(q("Review next week").due, "2026-11-29");
        assert_eq!(q("Review day after tomorrow").due, "2026-11-24");
        assert_eq!(q("Review next sunday").due, "2026-11-29");
        assert_eq!(q("Report 2026-12-24").due, "2026-12-24");
        assert_eq!(q("Report 24/12/2026").due, "2026-12-24");
        assert_eq!(q("Report 24/12/26").due, "2026-12-24");
        assert_eq!(q("Standup 9am").due_time.as_deref(), Some("09:00"));
        assert_eq!(q("Standup at 9:30pm").due_time.as_deref(), Some("21:30"));
        assert_eq!(q("Standup at 9:30pm").title, "Standup");
        assert_eq!(q("Gym 12am").due_time.as_deref(), Some("00:00"));
        assert_eq!(q("Gym 12pm").due_time.as_deref(), Some("12:00"));
        assert_eq!(q("Gym at 7").due_time.as_deref(), Some("07:00"));
        assert_eq!(q("Dinner 18:00").due_time.as_deref(), Some("18:00"));
        assert_eq!(q("Dinner 25:00").due_time, None);
    }

    #[test]
    fn kind_from_leading_word() {
        let p = q("Practice 2 fri 18:00 #math");
        assert_eq!(
            (p.kind, p.title.as_str()),
            (TaskKind::Practice, "Practice 2 #math")
        );
        assert_eq!(q("Examen parcial viernes #calculo").kind, TaskKind::Exam);
        assert_eq!(q("exam algebra").kind, TaskKind::Exam);
        assert_eq!(q("Test chapter 3").kind, TaskKind::Exam);
        assert_eq!(q("Lab 4").kind, TaskKind::Practice);
        assert_eq!(q("Práctica 3 mañana").kind, TaskKind::Practice);
        assert_eq!(q("Study for exam").kind, TaskKind::Task);
    }

    #[test]
    fn empty_input_is_a_blank_task_for_today() {
        let p = q("   ");
        assert_eq!((p.title.as_str(), p.due.as_str()), ("", TODAY));
    }
}
