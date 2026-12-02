//! Command-palette search: FTS5 (bm25) merged with nucleo fuzzy matching over titles.

use std::cmp::Ordering;
use std::collections::HashMap;

use core_domain::{CommandEntry, SearchHit, SearchKind, SearchQuery};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Matcher, Utf32Str};
use rusqlite::params;

use crate::Result;
use crate::index::Index;

/// Candidates kept from each of the two engines before merging.
const CANDIDATES: usize = 100;
const FUZZY_WEIGHT: f32 = 0.6;
const FTS_WEIGHT: f32 = 0.4;
/// Body matches expand prefixes only for tokens at least this long; shorter tokens match
/// exactly (a 2-3 letter prefix matches a large share of the corpus and ranking it is slow).
const BODY_PREFIX_MIN: usize = 4;
const BOTH_BONUS: f32 = 0.2;

#[derive(Default)]
struct Candidate {
    title: String,
    snippet: Option<String>,
    fuzzy: Option<u32>,
    title_matches: Vec<u32>,
    bm25: Option<f64>,
}

type FtsRow = (String, String, String, f64, String);

type Key = (SearchKind, String);

/// FTS5 MATCH expression: every alphanumeric token quoted as a prefix term, AND-ed.
/// `None` when the text has no tokens.
pub(crate) fn fts_expression(text: &str, prefix_min: usize) -> Option<String> {
    let mut out = String::new();
    for tok in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
    {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push('"');
        out.push_str(&tok.replace('"', "\"\""));
        out.push('"');
        if tok.chars().count() >= prefix_min {
            out.push('*');
        }
    }
    (!out.is_empty()).then_some(out)
}

fn cmp_hits(a: &SearchHit, b: &SearchHit) -> Ordering {
    b.score
        .total_cmp(&a.score)
        .then_with(|| a.title.cmp(&b.title))
        .then_with(|| a.ref_id.cmp(&b.ref_id))
}

/// Fuzzy score of a command: best of its title and keywords; indices only for the title.
fn score_command(
    pattern: &Pattern,
    matcher: &mut Matcher,
    cmd: &CommandEntry,
) -> Option<(u32, Vec<u32>)> {
    let mut buf = Vec::new();
    let mut indices = Vec::new();
    let title = pattern.indices(Utf32Str::new(&cmd.title, &mut buf), matcher, &mut indices);
    let keyword = cmd
        .keywords
        .iter()
        .filter_map(|k| pattern.score(Utf32Str::new(k, &mut buf), matcher))
        .max();
    match (title, keyword) {
        (Some(t), Some(k)) if k > t => Some((k, Vec::new())),
        (Some(t), _) => Some((t, indices)),
        (None, Some(k)) => Some((k, Vec::new())),
        (None, None) => None,
    }
}

impl Index {
    /// Ranked palette search over notes (FTS + fuzzy titles) and registered commands.
    pub fn search(&self, q: &SearchQuery) -> Result<Vec<SearchHit>> {
        let text = q.text.trim();
        let limit = q.effective_limit();
        if text.is_empty() {
            return Ok(self.default_hits(q, limit));
        }
        // FTS (reader connection) and fuzzy (title cache) are independent: run them in parallel.
        let mut fts_map: HashMap<Key, Candidate> = HashMap::new();
        let mut merged: HashMap<Key, Candidate> = HashMap::new();
        let (fts_res, ()) = rayon::join(
            || {
                if SearchKind::ALL
                    .into_iter()
                    .any(|k| k != SearchKind::Command && q.wants(k))
                {
                    self.collect_fts(text, q, &mut fts_map)
                } else {
                    Ok(())
                }
            },
            || self.collect_fuzzy(text, q, &mut merged),
        );
        fts_res?;
        for (key, c) in fts_map {
            let e = merged.entry(key).or_default();
            e.title = c.title;
            e.snippet = c.snippet;
            e.bm25 = c.bm25;
        }

        let max_fuzzy = merged
            .values()
            .filter_map(|c| c.fuzzy)
            .max()
            .map_or(1.0, |m| m.max(1) as f32);
        let (best, worst) = merged
            .values()
            .filter_map(|c| c.bm25)
            .fold((f64::MAX, f64::MIN), |(lo, hi), b| (lo.min(b), hi.max(b)));
        let fts_norm = |b: f64| -> f32 {
            if (worst - best).abs() < f64::EPSILON {
                1.0
            } else {
                (0.1 + 0.9 * (worst - b) / (worst - best)) as f32
            }
        };

        let mut hits: Vec<SearchHit> = merged
            .into_iter()
            .map(|((kind, ref_id), c)| {
                let f = c.fuzzy.map(|s| s as f32 / max_fuzzy);
                let t = c.bm25.map(fts_norm);
                let mut score = f.unwrap_or(0.0) * FUZZY_WEIGHT + t.unwrap_or(0.0) * FTS_WEIGHT;
                if f.is_some() && t.is_some() {
                    score += BOTH_BONUS;
                }
                SearchHit {
                    kind,
                    ref_id,
                    title: c.title,
                    snippet: c.snippet,
                    title_matches: c.title_matches,
                    score,
                    workspace: None,
                }
            })
            .collect();
        hits.sort_by(cmp_hits);
        hits.truncate(limit);
        Ok(hits)
    }

    /// Empty query: commands in registration order, then most recently updated notes.
    fn default_hits(&self, q: &SearchQuery, limit: usize) -> Vec<SearchHit> {
        let mut out: Vec<SearchHit> = Vec::new();
        if q.wants(SearchKind::Command) {
            for c in self.commands.read().iter().take(limit) {
                out.push(SearchHit {
                    kind: SearchKind::Command,
                    ref_id: c.id.clone(),
                    title: c.title.clone(),
                    snippet: None,
                    title_matches: Vec::new(),
                    score: 0.0,
                    workspace: None,
                });
            }
        }
        if q.wants(SearchKind::Note) && out.len() < limit {
            let cache = self.titles.read();
            let mut recent: Vec<&crate::index::NoteEntry> = cache.entries.iter().collect();
            let order = |a: &&crate::index::NoteEntry, b: &&crate::index::NoteEntry| {
                b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id))
            };
            let want = limit - out.len();
            if recent.len() > want {
                recent.select_nth_unstable_by(want, order);
                recent.truncate(want);
            }
            recent.sort_by(order);
            for n in recent {
                out.push(SearchHit {
                    kind: SearchKind::Note,
                    ref_id: n.id.clone(),
                    title: n.title.clone(),
                    snippet: None,
                    title_matches: Vec::new(),
                    score: 0.0,
                    workspace: None,
                });
            }
        }
        // Strictly decreasing scores so the order survives re-sorting on the UI side.
        let n = out.len().max(1) as f32;
        for (i, h) in out.iter_mut().enumerate() {
            h.score = 1.0 - i as f32 / n;
        }
        out
    }

    fn collect_fts(
        &self,
        text: &str,
        q: &SearchQuery,
        merged: &mut HashMap<Key, Candidate>,
    ) -> Result<()> {
        let (Some(title_expr), Some(body_expr)) = (
            fts_expression(text, 1),
            fts_expression(text, BODY_PREFIX_MIN),
        ) else {
            return Ok(());
        };
        let reader = self.reader.lock();
        // Title-only pass first: cheap even for very common prefixes. When it already fills
        // the candidate list, body-only matches are skipped (they cannot outrank it by much
        // and ranking every body match of a stop-word-like prefix blows the latency budget).
        let mut rows = Self::run_fts(&reader, &format!("{{title}} : ({title_expr})"), q)?;
        if rows.len() < CANDIDATES {
            rows = Self::run_fts(&reader, &body_expr, q)?;
        }
        for (kind, ref_id, title, bm25, snippet) in rows {
            // File text documents ('file') surface as notes whose ref is "file:<path>"; the UI
            // opens those refs in the file manager.
            let (kind, ref_id) = if kind == "file" {
                (SearchKind::Note, format!("file:{ref_id}"))
            } else if let Ok(kind) = kind.parse::<SearchKind>() {
                (kind, ref_id)
            } else {
                continue;
            };
            if !q.wants(kind) {
                continue;
            }
            // A paper can match through two documents (metadata and PDF text); rows arrive
            // best-first, so the first one supplies score and snippet.
            let c = merged.entry((kind, ref_id)).or_default();
            if !title.is_empty() {
                c.title = title;
            }
            if c.bm25.is_none() {
                let snippet = snippet.trim();
                c.snippet = (!snippet.is_empty()).then(|| snippet.to_owned());
                c.bm25 = Some(bm25);
            }
        }
        Ok(())
    }

    fn run_fts(reader: &rusqlite::Connection, expr: &str, q: &SearchQuery) -> Result<Vec<FtsRow>> {
        let mut kinds = q
            .kinds
            .iter()
            .map(|k| k.as_str())
            .collect::<Vec<_>>()
            .join(",");
        if q.kinds.contains(&SearchKind::Note) {
            kinds.push_str(",file");
        }
        let mut stmt = reader.prepare_cached(
            // PDF text documents ('<key>#pdf', no title) map back to their paper.
            "SELECT d.kind,
                    CASE WHEN d.kind = 'paper' AND d.ref_id GLOB '*#pdf'
                         THEN substr(d.ref_id, 1, length(d.ref_id) - 4) ELSE d.ref_id END,
                    CASE WHEN d.kind = 'paper' AND d.ref_id GLOB '*#pdf'
                         THEN coalesce((SELECT p.title FROM papers p
                                        WHERE p.cite_key = substr(d.ref_id, 1, length(d.ref_id) - 4)), '')
                         ELSE d.title END,
                    bm25(search_fts, 10.0, 1.0),
                    snippet(search_fts, 1, '', '', '…', 10)
             FROM search_fts JOIN search_docs d ON d.id = search_fts.rowid
             WHERE search_fts MATCH ?1 AND (?3='' OR instr(',' || ?3 || ',', ',' || d.kind || ',')>0) ORDER BY 4 LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![expr, CANDIDATES as i64, kinds], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, f64>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn collect_fuzzy(&self, text: &str, q: &SearchQuery, merged: &mut HashMap<Key, Candidate>) {
        let pattern = Pattern::parse(text, CaseMatching::Smart, Normalization::Smart);
        let mut matcher = self.matcher.lock();
        let mut buf = Vec::new();

        if q.wants(SearchKind::Note) {
            let cache = self.titles.read();
            let mut scored: Vec<(u32, usize)> = cache
                .entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| {
                    pattern
                        .score(Utf32Str::new(&e.title, &mut buf), &mut matcher)
                        .map(|s| (s, i))
                })
                .collect();
            let order = |a: &(u32, usize), b: &(u32, usize)| {
                let (ea, eb) = (&cache.entries[a.1], &cache.entries[b.1]);
                b.0.cmp(&a.0)
                    .then_with(|| ea.title.cmp(&eb.title))
                    .then_with(|| ea.id.cmp(&eb.id))
            };
            if scored.len() > CANDIDATES {
                scored.select_nth_unstable_by(CANDIDATES, order);
                scored.truncate(CANDIDATES);
            }
            for (score, i) in scored {
                let e = &cache.entries[i];
                let mut indices = Vec::new();
                pattern.indices(
                    Utf32Str::new(&e.title, &mut buf),
                    &mut matcher,
                    &mut indices,
                );
                indices.sort_unstable();
                indices.dedup();
                let c = merged.entry((SearchKind::Note, e.id.clone())).or_default();
                c.title.clone_from(&e.title);
                c.fuzzy = Some(score);
                c.title_matches = indices;
            }
        }

        if q.wants(SearchKind::Command) {
            for cmd in self.commands.read().iter() {
                if let Some((score, mut indices)) = score_command(&pattern, &mut matcher, cmd) {
                    indices.sort_unstable();
                    indices.dedup();
                    let c = merged
                        .entry((SearchKind::Command, cmd.id.clone()))
                        .or_default();
                    c.title.clone_from(&cmd.title);
                    c.fuzzy = Some(score);
                    c.title_matches = indices;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
        fs::write(p, text).expect("write");
    }

    fn fixture() -> (tempfile::TempDir, Index) {
        let dir = tempfile::tempdir().expect("tmp");
        let r = dir.path();
        write(
            r,
            "ml/attention.md",
            "---\ntitle: Attention Is All You Need\n---\nTransformers use self-attention over tokens.",
        );
        write(
            r,
            "ml/resnet.md",
            "# Residual Networks\nSkip connections help optimisation.",
        );
        write(
            r,
            "ideas/atencion.md",
            "# Atención y memoria\nCognición, café y más.",
        );
        write(
            r,
            "misc/groceries.md",
            "# Groceries\nmilk, eggs, attention to detail",
        );
        let idx = Index::open(r).expect("open");
        idx.full_scan(&mut |_, _| {}).expect("scan");
        idx.set_commands(vec![
            CommandEntry {
                id: "open-settings".into(),
                title: "Open Settings".into(),
                keywords: vec!["preferences".into(), "config".into()],
                shortcut: Some("Ctrl+,".into()),
            },
            CommandEntry {
                id: "new-note".into(),
                title: "New Note".into(),
                keywords: vec![],
                shortcut: None,
            },
        ]);
        (dir, idx)
    }

    fn ids(hits: &[SearchHit]) -> Vec<&str> {
        hits.iter().map(|h| h.ref_id.as_str()).collect()
    }

    #[test]
    fn fts_expression_quotes_and_prefixes() {
        assert_eq!(
            fts_expression("attn is", 1).as_deref(),
            Some("\"attn\"* \"is\"*")
        );
        assert_eq!(fts_expression("a\"b", 1).as_deref(), Some("\"a\"* \"b\"*"));
        assert_eq!(fts_expression("  ?! ", 1).as_deref(), None);
        assert_eq!(fts_expression("café", 1).as_deref(), Some("\"café\"*"));
    }

    #[test]
    fn prefix_query_finds_title_and_body() {
        let (_d, idx) = fixture();
        let hits = idx.search(&SearchQuery::new("attent")).expect("search");
        let got = ids(&hits);
        assert_eq!(got[0], "ml/attention", "title match ranks first: {got:?}");
        assert!(
            got.contains(&"misc/groceries"),
            "body-only match present: {got:?}"
        );
        assert!(hits.iter().any(|h| h.snippet.is_some()));
        assert!(hits.windows(2).all(|w| w[0].score >= w[1].score));
    }

    #[test]
    fn fuzzy_typo_finds_attention() {
        let (_d, idx) = fixture();
        let hits = idx.search(&SearchQuery::new("atn")).expect("search");
        assert!(ids(&hits).contains(&"ml/attention"), "{:?}", ids(&hits));
        let h = hits
            .iter()
            .find(|h| h.ref_id == "ml/attention")
            .expect("hit");
        assert_eq!(h.kind, SearchKind::Note);
        assert!(!h.title_matches.is_empty());
        assert!(h.title_matches.windows(2).all(|w| w[0] < w[1]));
        assert!(
            h.title_matches
                .iter()
                .all(|&i| (i as usize) < h.title.chars().count())
        );
    }

    #[test]
    fn short_body_tokens_match_exactly() {
        let dir = tempfile::tempdir().expect("tmp");
        write(
            dir.path(),
            "a.md",
            "# Alpha
Trained on one GPU overnight",
        );
        write(
            dir.path(),
            "b.md",
            "# Beta
Gpus are expensive",
        );
        let idx = Index::open(dir.path()).expect("open");
        idx.full_scan(&mut |_, _| {}).expect("scan");
        let hits = idx.search(&SearchQuery::new("gpu")).expect("search");
        assert_eq!(
            ids(&hits),
            ["a"],
            "3-letter body token is exact, not a prefix"
        );
        let hits = idx.search(&SearchQuery::new("gpus")).expect("search");
        assert_eq!(ids(&hits), ["b"]);
    }

    #[test]
    fn multi_word_query_is_and() {
        let (_d, idx) = fixture();
        let hits = idx.search(&SearchQuery::new("skip optim")).expect("search");
        assert_eq!(ids(&hits), ["ml/resnet"]);
    }

    #[test]
    fn diacritics_are_folded() {
        let (_d, idx) = fixture();
        let hits = idx.search(&SearchQuery::new("atencion")).expect("search");
        assert_eq!(hits[0].ref_id, "ideas/atencion", "{:?}", ids(&hits));
        let hits = idx.search(&SearchQuery::new("cognicion")).expect("search");
        assert_eq!(ids(&hits), ["ideas/atencion"]);
        let hits = idx.search(&SearchQuery::new("café")).expect("search");
        assert_eq!(ids(&hits), ["ideas/atencion"]);
    }

    #[test]
    fn kinds_filter_and_commands() {
        let (_d, idx) = fixture();
        let mut q = SearchQuery::new("note");
        q.kinds = vec![SearchKind::Command];
        let hits = idx.search(&q).expect("search");
        assert_eq!(ids(&hits), ["new-note"]);
        assert_eq!(hits[0].kind, SearchKind::Command);
        q.kinds = vec![SearchKind::Note];
        assert!(
            idx.search(&q)
                .expect("search")
                .iter()
                .all(|h| h.kind == SearchKind::Note)
        );
        q.kinds = vec![SearchKind::Paper];
        assert!(idx.search(&q).expect("search").is_empty());
    }

    #[test]
    fn command_keywords_match() {
        let (_d, idx) = fixture();
        let hits = idx.search(&SearchQuery::new("prefer")).expect("search");
        assert_eq!(hits[0].ref_id, "open-settings");
        assert!(
            hits[0].title_matches.is_empty(),
            "keyword match highlights nothing"
        );
        let hits = idx.search(&SearchQuery::new("opn set")).expect("search");
        assert_eq!(hits[0].ref_id, "open-settings");
        assert!(!hits[0].title_matches.is_empty());
    }

    #[test]
    fn empty_query_lists_commands_then_recent_notes() {
        let (_d, idx) = fixture();
        let hits = idx.search(&SearchQuery::new("   ")).expect("search");
        assert_eq!(&ids(&hits)[..2], ["open-settings", "new-note"]);
        assert_eq!(hits.len(), 6);
        assert!(hits.windows(2).all(|w| w[0].score > w[1].score));
        let mut q = SearchQuery::new("");
        q.limit = 3;
        assert_eq!(idx.search(&q).expect("search").len(), 3);
        q.kinds = vec![SearchKind::Note];
        q.limit = 2;
        let notes = idx.search(&q).expect("search");
        assert_eq!(notes.len(), 2);
        assert!(notes.iter().all(|h| h.kind == SearchKind::Note));
    }

    #[test]
    fn recency_orders_notes() {
        let (dir, idx) = fixture();
        std::thread::sleep(std::time::Duration::from_millis(30));
        write(dir.path(), "ml/resnet.md", "# Residual Networks\nedited");
        idx.apply_changes(&[idx.root.join("ml/resnet.md")])
            .expect("apply");
        let mut q = SearchQuery::new("");
        q.kinds = vec![SearchKind::Note];
        let hits = idx.search(&q).expect("search");
        assert_eq!(hits[0].ref_id, "ml/resnet");
    }

    #[test]
    fn deleted_and_renamed_notes_leave_search() {
        let (dir, idx) = fixture();
        fs::remove_file(dir.path().join("ml/attention.md")).expect("rm");
        idx.full_scan(&mut |_, _| {}).expect("scan");
        let hits = idx
            .search(&SearchQuery::new("transformers"))
            .expect("search");
        assert!(hits.is_empty(), "{:?}", ids(&hits));
        let hits = idx
            .search(&SearchQuery::new("attention is all"))
            .expect("search");
        assert!(!ids(&hits).contains(&"ml/attention"));
    }

    #[test]
    fn ordering_is_deterministic_and_limit_respected() {
        let dir = tempfile::tempdir().expect("tmp");
        for i in 0..30 {
            write(
                dir.path(),
                &format!("n{i:02}.md"),
                "# Same Title\nsame body",
            );
        }
        let idx = Index::open(dir.path()).expect("open");
        idx.full_scan(&mut |_, _| {}).expect("scan");
        let mut q = SearchQuery::new("same");
        q.limit = 10;
        let a = idx.search(&q).expect("search");
        let b = idx.search(&q).expect("search");
        assert_eq!(a, b);
        assert_eq!(a.len(), 10);
        let got = ids(&a);
        let mut sorted = got.clone();
        sorted.sort_unstable();
        assert_eq!(got, sorted, "ties break by title then ref_id");
    }

    #[test]
    fn punctuation_only_and_quote_queries_do_not_error() {
        let (_d, idx) = fixture();
        assert!(idx.search(&SearchQuery::new("?!")).is_ok());
        assert!(idx.search(&SearchQuery::new("\"attention")).is_ok());
        assert!(idx.search(&SearchQuery::new("a OR NOT (b")).is_ok());
    }
}
