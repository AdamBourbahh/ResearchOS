//! Tool catalogue, JSON Schemas and implementations. Every tool returns plain text; any
//! file-derived content is checked against `agentRules.denyPaths` first.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use core_domain::planner::{PlannerTask, TaskStatus};
use core_domain::{
    BandMode, CellValue, CiteKey, DomainError, ExperimentRun, Hypothesis, HypothesisStatus, NoteId,
    NoteWrite, RunId, RunQuery, SearchKind, SearchQuery, SeriesRequest, WorkspaceId,
};
use core_lab::{Lab, LabError};
use core_storage::literature::Literature;
use core_storage::{Index, StorageError};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::deny::DenyRules;
use crate::{OUTPUT_CAP, ToolSpec};

pub(crate) const CATALOG: [ToolSpec; 15] = [
    ToolSpec {
        name: "search_notes",
        description: "Full-text search over the workspace's Markdown notes. Returns titles, note ids and snippets.",
        write: false,
    },
    ToolSpec {
        name: "read_note",
        description: "Read a note by id (path without .md) or link target (title, alias). Returns its Markdown.",
        write: false,
    },
    ToolSpec {
        name: "backlinks",
        description: "Notes that link to or transclude the given note, with the linking line.",
        write: false,
    },
    ToolSpec {
        name: "list_papers",
        description: "List papers in the workspace library (BibTeX), optionally filtered by a query.",
        write: false,
    },
    ToolSpec {
        name: "read_paper",
        description: "Paper metadata and abstract by cite key; optionally extracted PDF text for a page range like \"3\" or \"2-5\" (max 20 pages).",
        write: false,
    },
    ToolSpec {
        name: "query_sota",
        description: "A state-of-the-art comparison matrix as a Markdown table (best values in bold), optionally restricted to some column keys.",
        write: false,
    },
    ToolSpec {
        name: "list_runs",
        description: "Experiment runs with status, metrics (last values), hypothesis and git commit.",
        write: false,
    },
    ToolSpec {
        name: "run_metrics",
        description: "One metric of a run as (step, value) pairs, LTTB-downsampled to at most maxPoints (<= 512).",
        write: false,
    },
    ToolSpec {
        name: "diff_runs",
        description: "Differences in configuration, hyperparameters and final metrics between two runs.",
        write: false,
    },
    ToolSpec {
        name: "list_hypotheses",
        description: "Hypotheses in the registry with status, theoretical basis, success criteria and linked runs.",
        write: false,
    },
    ToolSpec {
        name: "get_highlight",
        description: "A PDF highlight of a paper: quoted text, page, note and links.",
        write: false,
    },
    ToolSpec {
        name: "list_tasks",
        description: "Planner tasks (planner/tasks/*.md) with status, kind, priority, due date, subject and checklist progress; open ones by default, optionally filtered by text.",
        write: false,
    },
    ToolSpec {
        name: "append_hypothesis",
        description: "Create a new hypothesis (hypotheses/H-xx.md) with a statement and optional theoretical basis and success criteria.",
        write: true,
    },
    ToolSpec {
        name: "append_to_note",
        description: "Append Markdown text to the end of an existing note (append-only; fails if the note changed concurrently).",
        write: true,
    },
    ToolSpec {
        name: "add_task",
        description: "Create a planner task from quick-add text, e.g. \"Practice 2 fri 18:00 #math\" (date words, dd/mm or yyyy-mm-dd, HH:MM, #subject; English or Spanish).",
        write: true,
    },
];

const MAX_PDF_PAGES: u32 = 20;
const PDF_TEXT_CAP: usize = 100 * 1024;
const MAX_APPEND_BYTES: usize = 64 * 1024;
const MAX_LIST: u32 = 2000;
const MAX_TASK_TEXT: usize = 512;

fn object(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}

/// JSON Schema of a tool's `arguments` (strict: unknown properties are rejected).
pub(crate) fn input_schema(name: &str) -> Value {
    let id = json!({"type": "string", "minLength": 1, "maxLength": 512});
    match name {
        "search_notes" => object(
            json!({
                "query": {"type": "string", "minLength": 1, "maxLength": 512},
                "limit": {"type": "integer", "minimum": 1, "maximum": 50, "default": 10}
            }),
            &["query"],
        ),
        "read_note" | "backlinks" => object(json!({ "id": id }), &["id"]),
        "list_papers" => object(json!({"query": {"type": "string", "maxLength": 512}}), &[]),
        "read_paper" => object(
            json!({
                "citeKey": id,
                "pages": {"type": "string", "pattern": "^[0-9]+(-[0-9]+)?$"}
            }),
            &["citeKey"],
        ),
        "query_sota" => object(
            json!({
                "matrix": id,
                "columns": {"type": "array", "items": {"type": "string"}, "maxItems": 64}
            }),
            &["matrix"],
        ),
        "list_runs" => object(json!({}), &[]),
        "run_metrics" => object(
            json!({
                "runId": id,
                "metric": id,
                "maxPoints": {"type": "integer", "minimum": 3, "maximum": 512, "default": 256}
            }),
            &["runId", "metric"],
        ),
        "diff_runs" => object(json!({ "a": id, "b": id }), &["a", "b"]),
        "list_hypotheses" => object(
            json!({"status": {"type": "string", "enum": HypothesisStatus::ALL.map(HypothesisStatus::as_str)}}),
            &[],
        ),
        "get_highlight" => object(
            json!({ "citeKey": id, "highlightId": id }),
            &["citeKey", "highlightId"],
        ),
        "append_hypothesis" => object(
            json!({
                "statement": {"type": "string", "minLength": 1, "maxLength": 4096},
                "theoreticalBasis": {"type": "string", "maxLength": 16384},
                "successCriteria": {
                    "type": "array",
                    "items": {"type": "string", "maxLength": 1024},
                    "maxItems": 32
                }
            }),
            &["statement"],
        ),
        "append_to_note" => object(
            json!({
                "id": id,
                "text": {"type": "string", "minLength": 1, "maxLength": MAX_APPEND_BYTES}
            }),
            &["id", "text"],
        ),
        "list_tasks" => object(
            json!({
                "status": {"type": "string", "enum": ["open", "done", "discarded", "all"], "default": "open"},
                "query": {"type": "string", "maxLength": 512}
            }),
            &[],
        ),
        "add_task" => object(
            json!({
                "text": {"type": "string", "minLength": 1, "maxLength": MAX_TASK_TEXT},
                "today": {"type": "string", "pattern": "^[0-9]{4}-[0-9]{2}-[0-9]{2}$"}
            }),
            &["text"],
        ),
        _ => object(json!({}), &[]),
    }
}

#[derive(Debug)]
pub(crate) enum ToolError {
    /// Bad arguments (JSON-RPC -32602).
    InvalidParams(String),
    /// The tool ran and failed (`isError: true`).
    Failed(String),
}

impl From<StorageError> for ToolError {
    fn from(e: StorageError) -> Self {
        Self::Failed(e.to_string())
    }
}

impl From<LabError> for ToolError {
    fn from(e: LabError) -> Self {
        Self::Failed(e.to_string())
    }
}

impl From<DomainError> for ToolError {
    fn from(e: DomainError) -> Self {
        Self::InvalidParams(e.to_string())
    }
}

/// What a tool call may touch.
pub(crate) struct Ctx<'a> {
    /// Canonical workspace root.
    pub root: &'a Path,
    pub workspace: &'a WorkspaceId,
    pub index: &'a Index,
    pub lab: &'a Lab,
    pub lit: &'a Literature,
    pub deny: &'a DenyRules,
}

impl Ctx<'_> {
    fn check(&self, rel: &str) -> Result<(), ToolError> {
        if self.deny.denies(rel) {
            return Err(ToolError::Failed(format!(
                "access denied: {rel} matches agentRules.denyPaths"
            )));
        }
        Ok(())
    }

    /// Note id from an id or a link target (title, alias, stem).
    fn note_id(&self, raw: &str) -> Result<NoteId, ToolError> {
        match self.index.resolve(raw)? {
            Some(id) => Ok(id),
            None => Ok(raw.parse()?),
        }
    }

    fn run(&self, raw: &str) -> Result<ExperimentRun, ToolError> {
        let id: RunId = raw.parse()?;
        let run = self.index.run(&id)?;
        self.check(&run.source_path)?;
        Ok(run)
    }
}

fn note_path(id: &NoteId) -> String {
    format!("{id}.md")
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, ToolError> {
    serde_json::from_value(args).map_err(|e| ToolError::InvalidParams(e.to_string()))
}

/// Cap `text` to [`OUTPUT_CAP`] bytes on a char boundary, with a marker.
pub(crate) fn cap(mut text: String) -> String {
    if text.len() <= OUTPUT_CAP {
        return text;
    }
    let marker = format!("\n[... truncated: output exceeded {OUTPUT_CAP} bytes]");
    let mut cut = OUTPUT_CAP - marker.len();
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text.truncate(cut);
    text.push_str(&marker);
    text
}

fn enum_str<T: serde::Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(Value::String(s)) => s,
        _ => String::new(),
    }
}

/// Run a tool. Unknown names are filtered out by the caller.
pub(crate) fn call(ctx: &Ctx, name: &str, args: Value) -> Result<String, ToolError> {
    let text = match name {
        "search_notes" => search_notes(ctx, parse(args)?),
        "read_note" => read_note(ctx, parse(args)?),
        "backlinks" => backlinks(ctx, parse(args)?),
        "list_papers" => list_papers(ctx, parse(args)?),
        "read_paper" => read_paper(ctx, parse(args)?),
        "query_sota" => query_sota(ctx, parse(args)?),
        "list_runs" => {
            parse::<NoArgs>(args)?;
            list_runs(ctx)
        }
        "run_metrics" => run_metrics(ctx, parse(args)?),
        "diff_runs" => diff_runs(ctx, parse(args)?),
        "list_hypotheses" => list_hypotheses(ctx, parse(args)?),
        "get_highlight" => get_highlight(ctx, parse(args)?),
        "append_hypothesis" => append_hypothesis(ctx, parse(args)?),
        "append_to_note" => append_to_note(ctx, parse(args)?),
        "list_tasks" => list_tasks(ctx, parse(args)?),
        "add_task" => add_task(ctx, parse(args)?),
        other => Err(ToolError::InvalidParams(format!("unknown tool {other:?}"))),
    }?;
    Ok(cap(text))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchArgs {
    query: String,
    limit: Option<u32>,
}

fn search_notes(ctx: &Ctx, a: SearchArgs) -> Result<String, ToolError> {
    if a.query.trim().is_empty() || a.query.len() > 512 {
        return Err(ToolError::InvalidParams("query needs 1..512 bytes".into()));
    }
    let limit = a.limit.unwrap_or(10).clamp(1, 50) as usize;
    let hits = ctx.index.search(&SearchQuery {
        text: a.query,
        // Over-fetch: denied notes are dropped afterwards.
        limit: SearchQuery::MAX_LIMIT,
        kinds: vec![SearchKind::Note],
    })?;
    let mut out = String::new();
    let mut n = 0;
    for hit in hits.iter().filter(|h| h.kind == SearchKind::Note) {
        // File-text hits are "file:<workspace path>"; everything else is a note id.
        let path = match hit.ref_id.strip_prefix("file:") {
            Some(file) => file.to_owned(),
            None => match NoteId::try_from(hit.ref_id.clone()) {
                Ok(id) => note_path(&id),
                Err(_) => continue,
            },
        };
        if ctx.deny.denies(&path) {
            continue;
        }
        let _ = writeln!(out, "- {} [{}]", hit.title, hit.ref_id);
        if let Some(snippet) = hit.snippet.as_deref().filter(|s| !s.is_empty()) {
            let _ = writeln!(out, "  {}", snippet.replace('\n', " "));
        }
        n += 1;
        if n == limit {
            break;
        }
    }
    if n == 0 {
        out.push_str("No matching notes.");
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdArgs {
    id: String,
}

fn read_note(ctx: &Ctx, a: IdArgs) -> Result<String, ToolError> {
    let id = ctx.note_id(&a.id)?;
    ctx.check(&note_path(&id))?;
    let note = ctx.index.read_note(&id)?;
    ctx.check(&note.path)?;
    Ok(format!(
        "# {}\nid: {}\npath: {}\n\n{}",
        note.title, note.id, note.path, note.text
    ))
}

fn backlinks(ctx: &Ctx, a: IdArgs) -> Result<String, ToolError> {
    let id = ctx.note_id(&a.id)?;
    ctx.check(&note_path(&id))?;
    let mut out = String::new();
    for b in ctx.index.backlinks(&id)? {
        if ctx.deny.denies(&note_path(&b.source)) {
            continue;
        }
        let _ = writeln!(
            out,
            "- {} [{}] line {} ({}): {}",
            b.source_title,
            b.source,
            b.line,
            enum_str(&b.kind),
            b.context
        );
    }
    if out.is_empty() {
        out = format!("No backlinks to {id}.");
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListPapersArgs {
    query: Option<String>,
}

fn list_papers(ctx: &Ctx, a: ListPapersArgs) -> Result<String, ToolError> {
    let page = ctx.lit.list(a.query.as_deref().unwrap_or(""), 0, 100)?;
    let mut out = format!("{} papers (showing {})\n", page.total, page.items.len());
    for p in &page.items {
        let _ = write!(out, "- @{}: {} ({}", p.cite_key, p.title, p.label());
        if let Some(v) = p.venue.as_deref().filter(|v| !v.is_empty()) {
            let _ = write!(out, ", {v}");
        }
        out.push_str(")\n");
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReadPaperArgs {
    cite_key: String,
    pages: Option<String>,
}

fn page_range(spec: &str) -> Result<(u32, u32), ToolError> {
    let bad = || ToolError::InvalidParams(format!("pages {spec:?}: use \"N\" or \"A-B\""));
    let (a, b) = spec.split_once('-').unwrap_or((spec, spec));
    let from: u32 = a.trim().parse().map_err(|_| bad())?;
    let to: u32 = b.trim().parse().map_err(|_| bad())?;
    if from == 0 || to < from {
        return Err(bad());
    }
    if to - from >= MAX_PDF_PAGES {
        return Err(ToolError::InvalidParams(format!(
            "at most {MAX_PDF_PAGES} pages per call"
        )));
    }
    Ok((from, to))
}

fn read_paper(ctx: &Ctx, a: ReadPaperArgs) -> Result<String, ToolError> {
    let key: CiteKey = a.cite_key.parse()?;
    let range = a.pages.as_deref().map(page_range).transpose()?;
    let p = ctx.lit.paper(&key)?;
    let mut out = format!("@{}\nTitle: {}\n", p.cite_key, p.title);
    let authors: Vec<String> = p
        .authors
        .iter()
        .map(|a| match &a.given {
            Some(g) => format!("{g} {}", a.family),
            None => a.family.clone(),
        })
        .collect();
    if !authors.is_empty() {
        let _ = writeln!(out, "Authors: {}", authors.join("; "));
    }
    for (label, value) in [
        ("Year", p.year.map(|y| y.to_string())),
        ("Venue", p.venue.clone()),
        ("DOI", p.doi.clone()),
        ("arXiv", p.arxiv_id.clone()),
    ] {
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            let _ = writeln!(out, "{label}: {v}");
        }
    }
    if !p.tags.is_empty() {
        let _ = writeln!(out, "Tags: {}", p.tags.join(", "));
    }
    if let Some(abs) = p.abstract_text.as_deref().filter(|a| !a.is_empty()) {
        let _ = write!(out, "\nAbstract:\n{abs}\n");
    }
    let Some((from, to)) = range else {
        return Ok(out);
    };
    let detail = ctx.lit.paper_detail(&key)?;
    let rel = detail
        .paper
        .pdf_path
        .ok_or_else(|| ToolError::Failed(format!("@{key} has no PDF")))?;
    ctx.check(&rel)?;
    let pdf = core_parse::pdf::extract(&ctx.root.join(&rel), || false)
        .map_err(|e| ToolError::Failed(format!("PDF text extraction failed: {e}")))?;
    let _ = write!(
        out,
        "\nPDF text, pages {from}-{to} of {}:\n",
        pdf.page_count
    );
    let mut text = String::new();
    for (page, body) in pdf.pages.iter().filter(|(n, _)| (from..=to).contains(n)) {
        let _ = write!(text, "\n--- page {page} ---\n{body}\n");
        if text.len() > PDF_TEXT_CAP {
            let mut cut = PDF_TEXT_CAP;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            text.push_str("\n[... PDF text truncated]");
            break;
        }
    }
    if text.is_empty() {
        text = "\n(no extractable text on these pages)".into();
    }
    out.push_str(&text);
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SotaArgs {
    matrix: String,
    columns: Option<Vec<String>>,
}

fn cell(v: Option<&CellValue>) -> String {
    let s = match v {
        None | Some(CellValue::Empty) => String::new(),
        Some(CellValue::Text(t) | CellValue::Url(t)) => t.clone(),
        Some(CellValue::Number(n)) => n.to_string(),
        Some(CellValue::Bool(b)) => if *b { "yes" } else { "no" }.into(),
    };
    s.replace('|', "\\|").replace(['\r', '\n'], " ")
}

fn query_sota(ctx: &Ctx, a: SotaArgs) -> Result<String, ToolError> {
    ctx.check(&format!("sota/{}.json", a.matrix))?;
    let first = ctx.lit.sota_page(&a.matrix, 0, 100, None, None, None)?;
    let mut rows = first.rows.clone();
    while (rows.len() as u32) < first.total && rows.len() < 10_000 {
        let page = ctx
            .lit
            .sota_page(&a.matrix, rows.len() as u32, 100, None, None, None)?;
        if page.rows.is_empty() {
            break;
        }
        rows.extend(page.rows);
    }
    let columns: Vec<_> = match &a.columns {
        None => first.columns.iter().collect(),
        Some(keys) => keys
            .iter()
            .map(|k| {
                first.columns.iter().find(|c| &c.key == k).ok_or_else(|| {
                    let known: Vec<_> = first.columns.iter().map(|c| c.key.as_str()).collect();
                    ToolError::Failed(format!(
                        "unknown column {k:?}; available: {}",
                        known.join(", ")
                    ))
                })
            })
            .collect::<Result<_, _>>()?,
    };
    let mut out = format!("## {}\n", first.name);
    if let Some(d) = first.description.as_deref().filter(|d| !d.is_empty()) {
        let _ = writeln!(out, "{d}");
    }
    out.push_str("\n| Paper |");
    for c in &columns {
        match c.unit.as_deref().filter(|u| !u.is_empty()) {
            Some(u) => {
                let _ = write!(out, " {} ({u}) |", c.label.replace('|', "\\|"));
            }
            None => {
                let _ = write!(out, " {} |", c.label.replace('|', "\\|"));
            }
        }
    }
    out.push_str("\n|---|");
    for _ in &columns {
        out.push_str("---|");
    }
    out.push('\n');
    for row in &rows {
        let _ = write!(out, "| @{} |", row.paper);
        for c in &columns {
            let v = cell(row.cells.get(&c.key));
            if !v.is_empty() && first.best.get(&c.key) == Some(&row.paper) {
                let _ = write!(out, " **{v}** |");
            } else {
                let _ = write!(out, " {v} |");
            }
        }
        out.push('\n');
    }
    let _ = write!(out, "\n{} rows", first.total);
    Ok(out)
}

fn list_runs(ctx: &Ctx) -> Result<String, ToolError> {
    let mut out = String::new();
    let mut offset = 0;
    let mut shown = 0;
    loop {
        let page = ctx.index.runs(&RunQuery {
            text: String::new(),
            hypothesis: None,
            offset,
            limit: 100,
        })?;
        if page.runs.is_empty() {
            break;
        }
        offset += page.runs.len() as u32;
        for r in page
            .runs
            .iter()
            .filter(|r| !ctx.deny.denies(&r.source_path))
        {
            let _ = write!(out, "- {}: {} [{}]", r.id, r.name, enum_str(&r.status));
            let metrics: Vec<String> = r
                .metrics
                .iter()
                .map(|m| match m.last {
                    Some(v) => format!("{}={v}", m.name),
                    None => m.name.clone(),
                })
                .collect();
            if !metrics.is_empty() {
                let _ = write!(out, " metrics(last): {}", metrics.join(", "));
            }
            if let Some(h) = &r.hypothesis {
                let _ = write!(out, " hypothesis: {h}");
            }
            if let Some(sha) = &r.git_sha {
                let _ = write!(out, " git: {sha}");
            }
            out.push('\n');
            shown += 1;
        }
        if offset >= page.total || offset >= MAX_LIST {
            break;
        }
    }
    if shown == 0 {
        out.push_str("No runs.");
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RunMetricsArgs {
    run_id: String,
    metric: String,
    max_points: Option<u32>,
}

fn run_metrics(ctx: &Ctx, a: RunMetricsArgs) -> Result<String, ToolError> {
    let run = ctx.run(&a.run_id)?;
    if !run.metrics.iter().any(|m| m.name == a.metric) {
        let known: Vec<_> = run.metrics.iter().map(|m| m.name.as_str()).collect();
        return Err(ToolError::Failed(format!(
            "run {} has no metric {:?}; available: {}",
            run.id,
            a.metric,
            known.join(", ")
        )));
    }
    let path = std::fs::canonicalize(ctx.root.join(&run.source_path))
        .map_err(|e| ToolError::Failed(format!("{}: {e}", run.source_path)))?;
    if !path.starts_with(ctx.root) {
        return Err(ToolError::Failed(
            "run log resolves outside the workspace".into(),
        ));
    }
    let has_step = run.metrics.iter().any(|m| m.name == "step");
    let columns: Vec<&str> = if has_step && a.metric != "step" {
        vec!["step", &a.metric]
    } else {
        vec![&a.metric]
    };
    let data = core_lab::ingest(&path, Some(&columns), &AtomicBool::new(false))?;
    let max_points = a.max_points.unwrap_or(256).clamp(3, 512);
    let series = core_lab::process(
        run.id.as_str(),
        &data,
        &SeriesRequest {
            run_ids: vec![run.id.clone()],
            metric: a.metric.clone(),
            x: "step".into(),
            max_points,
            smooth: 0.0,
            band: BandMode::None,
            range: None,
        },
    )?;
    let mut out = format!(
        "run {} metric {}: {} points (LTTB from {})\nstep\tvalue\n",
        run.id,
        a.metric,
        series.x.len(),
        series.n_source
    );
    for (x, y) in series.x.iter().zip(&series.y) {
        let _ = writeln!(out, "{x}\t{y}");
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiffArgs {
    a: String,
    b: String,
}

fn diff_runs(ctx: &Ctx, a: DiffArgs) -> Result<String, ToolError> {
    let left = ctx.run(&a.a)?;
    let right = ctx.run(&a.b)?;
    let diff = core_lab::diff_runs(&left, &right);
    let mut out = format!(
        "{} vs {}: {} differences\n",
        diff.left,
        diff.right,
        diff.changes.len()
    );
    for c in &diff.changes {
        let _ = writeln!(
            out,
            "- {}: {} -> {}",
            c.field,
            c.left.as_deref().unwrap_or("(none)"),
            c.right.as_deref().unwrap_or("(none)")
        );
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HypothesesArgs {
    status: Option<HypothesisStatus>,
}

fn hypothesis_path(h: &Hypothesis) -> String {
    format!("hypotheses/{}.md", h.id)
}

fn list_hypotheses(ctx: &Ctx, a: HypothesesArgs) -> Result<String, ToolError> {
    let mut out = String::new();
    let mut offset = 0;
    loop {
        let page = ctx.index.hypotheses(offset, 100)?;
        let n = page.len() as u32;
        for h in page
            .iter()
            .filter(|h| a.status.is_none_or(|s| s == h.status))
            .filter(|h| !ctx.deny.denies(&hypothesis_path(h)))
        {
            let _ = writeln!(out, "- {} [{}] {}", h.id, h.status.as_str(), h.statement);
            if !h.theoretical_basis.is_empty() {
                let _ = writeln!(out, "  basis: {}", h.theoretical_basis);
            }
            if !h.success_criteria.is_empty() {
                let _ = writeln!(out, "  success criteria: {}", h.success_criteria.join("; "));
            }
            if !h.runs.is_empty() {
                let runs: Vec<_> = h.runs.iter().map(RunId::as_str).collect();
                let _ = writeln!(out, "  runs: {}", runs.join(", "));
            }
            if !h.papers.is_empty() {
                let papers: Vec<_> = h.papers.iter().map(|p| format!("@{p}")).collect();
                let _ = writeln!(out, "  papers: {}", papers.join(", "));
            }
        }
        offset += n;
        if n < 100 || offset >= MAX_LIST {
            break;
        }
    }
    if out.is_empty() {
        out.push_str("No hypotheses.");
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct HighlightArgs {
    cite_key: String,
    highlight_id: String,
}

fn get_highlight(ctx: &Ctx, a: HighlightArgs) -> Result<String, ToolError> {
    let key: CiteKey = a.cite_key.parse()?;
    ctx.check(&format!("library/highlights/{key}.json"))?;
    // Highlight text is quoted from the PDF: deny it with the PDF.
    if let Some(pdf) = ctx.lit.paper_detail(&key)?.paper.pdf_path {
        ctx.check(&pdf)?;
    }
    let page = ctx.lit.highlights(&key)?;
    let h = page
        .items
        .iter()
        .map(|i| &i.highlight)
        .find(|h| h.id == a.highlight_id)
        .ok_or_else(|| ToolError::Failed(format!("no highlight {:?} on @{key}", a.highlight_id)))?;
    let mut out = format!("@{key} page {} highlight {}\n> {}\n", h.page, h.id, h.text);
    if let Some(note) = h.note.as_deref().filter(|n| !n.is_empty()) {
        let _ = writeln!(out, "Note: {note}");
    }
    if !h.links.is_empty() {
        let links: Vec<_> = h
            .links
            .iter()
            .map(|l| format!("[[{}]]", l.to_link_target()))
            .collect();
        let _ = writeln!(out, "Links: {}", links.join(", "));
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct AppendHypothesisArgs {
    statement: String,
    theoretical_basis: Option<String>,
    success_criteria: Option<Vec<String>>,
}

fn append_hypothesis(ctx: &Ctx, a: AppendHypothesisArgs) -> Result<String, ToolError> {
    if ctx.deny.denies("hypotheses") || ctx.deny.denies("hypotheses/H-01.md") {
        return Err(ToolError::Failed(
            "access denied: hypotheses/ matches agentRules.denyPaths".into(),
        ));
    }
    let basis = a.theoretical_basis.unwrap_or_default();
    let criteria: Vec<String> = a
        .success_criteria
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.trim().to_owned())
        .filter(|c| !c.is_empty())
        .collect();
    if basis.len() > 16_384 || criteria.len() > 32 || criteria.iter().any(|c| c.len() > 1024) {
        return Err(ToolError::InvalidParams(
            "theoreticalBasis <= 16 KiB, successCriteria <= 32 items of <= 1 KiB".into(),
        ));
    }
    let mut h = ctx.lab.create_hypothesis(&a.statement)?;
    let path = ctx.root.join("hypotheses").join(format!("{}.md", h.id));
    if !basis.trim().is_empty() || !criteria.is_empty() {
        h.theoretical_basis = basis.trim().to_owned();
        h.success_criteria = criteria;
        // Same layout as `Lab::create_hypothesis` (JSON is valid YAML frontmatter).
        let body =
            serde_json::to_string_pretty(&h).map_err(|e| ToolError::Failed(e.to_string()))?;
        let folder = ctx.root.join("hypotheses");
        let write = || -> std::io::Result<()> {
            let mut tmp = tempfile::NamedTempFile::new_in(&folder)?;
            tmp.write_all(format!("---\n{body}\n---\n\n").as_bytes())?;
            tmp.as_file().sync_all()?;
            tmp.persist(&path).map_err(|e| e.error)?;
            Ok(())
        };
        write().map_err(|e| ToolError::Failed(e.to_string()))?;
        ctx.lab.scan(std::slice::from_ref(&path), &mut |_, _| {})?;
    }
    Ok(format!(
        "Created {} (hypotheses/{}.md): {}",
        h.id, h.id, h.statement
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppendNoteArgs {
    id: String,
    text: String,
}

fn append_to_note(ctx: &Ctx, a: AppendNoteArgs) -> Result<String, ToolError> {
    if a.text.trim().is_empty() || a.text.len() > MAX_APPEND_BYTES {
        return Err(ToolError::InvalidParams("text needs 1..64 KiB".into()));
    }
    let id = ctx.note_id(&a.id)?;
    ctx.check(&note_path(&id))?;
    let note = ctx.index.read_note(&id)?;
    ctx.check(&note.path)?;
    let mut text = note.text;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&a.text);
    if !a.text.ends_with('\n') {
        text.push('\n');
    }
    // `base_mtime` makes the write fail if the file changed since it was read.
    let saved = ctx.index.write_note(&NoteWrite {
        id: id.clone(),
        text,
        base_mtime: Some(note.mtime),
    })?;
    Ok(format!(
        "Appended {} bytes to {} ({}).",
        a.text.len(),
        saved.id,
        note.path
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListTasksArgs {
    status: Option<String>,
    query: Option<String>,
}

fn task_line(t: &PlannerTask) -> String {
    let mut line = format!(
        "- {} [{}] {}, {}",
        t.title,
        enum_str(&t.status),
        enum_str(&t.kind),
        enum_str(&t.priority)
    );
    if let Some(due) = &t.due {
        let _ = write!(line, " due {due}");
        if let Some(time) = &t.due_time {
            let _ = write!(line, " {time}");
        }
    }
    if let Some(subject) = &t.subject {
        let _ = write!(line, "; subject: {subject}");
    }
    if !t.checklist.is_empty() {
        let done = t.checklist.iter().filter(|c| c.done).count();
        let _ = write!(line, "; checklist {done}/{}", t.checklist.len());
    }
    let _ = write!(line, " [{}]", t.id);
    line
}

fn list_tasks(ctx: &Ctx, a: ListTasksArgs) -> Result<String, ToolError> {
    let status = match a.status.as_deref().unwrap_or("open") {
        "all" => None,
        s => Some(serde_json::from_value::<TaskStatus>(json!(s)).map_err(|_| {
            ToolError::InvalidParams(format!("status {s:?}: use open, done, discarded or all"))
        })?),
    };
    let query = a.query.unwrap_or_default().trim().to_lowercase();
    let tasks = core_storage::planner::list_tasks(ctx.root, ctx.workspace)?;
    let mut out = String::new();
    let mut shown = 0_u32;
    for t in tasks
        .iter()
        .filter(|t| status.is_none_or(|s| s == t.status))
        .filter(|t| !ctx.deny.denies(&note_path(&t.id)))
        .filter(|t| {
            query.is_empty()
                || t.title.to_lowercase().contains(&query)
                || t.subject
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(&query))
                || t.excerpt.to_lowercase().contains(&query)
        })
    {
        out.push_str(&task_line(t));
        out.push('\n');
        shown += 1;
        if shown == MAX_LIST {
            break;
        }
    }
    if shown == 0 {
        out.push_str("No tasks.");
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddTaskArgs {
    text: String,
    today: Option<String>,
}

fn add_task(ctx: &Ctx, a: AddTaskArgs) -> Result<String, ToolError> {
    if a.text.trim().is_empty() || a.text.len() > MAX_TASK_TEXT {
        return Err(ToolError::InvalidParams("text needs 1..512 bytes".into()));
    }
    let today = match a.today {
        Some(d) if core_planner::date::is_valid_date(&d) => d,
        Some(d) => {
            return Err(ToolError::InvalidParams(format!(
                "today {d:?}: use YYYY-MM-DD"
            )));
        }
        None => {
            let offset_min = chrono::Local::now().offset().local_minus_utc() / 60;
            core_planner::date::local_date_of(core_storage::now_ms(), offset_min)
        }
    };
    if ctx.deny.denies("planner/tasks") || ctx.deny.denies("planner/tasks/task.md") {
        return Err(ToolError::Failed(
            "access denied: planner/tasks/ matches agentRules.denyPaths".into(),
        ));
    }
    let task = core_storage::planner::quick_add(ctx.root, ctx.workspace, &a.text, &today)?;
    let rel = note_path(&task.id);
    ctx.index.apply_changes(&[ctx.root.join(&rel)])?;
    Ok(format!("Created task {rel}:\n{}", task_line(&task)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemas_are_strict_objects() {
        for t in CATALOG {
            let s = input_schema(t.name);
            assert_eq!(s["type"], "object", "{}", t.name);
            assert_eq!(s["additionalProperties"], false, "{}", t.name);
            for r in s["required"].as_array().expect("required") {
                let key = r.as_str().expect("str");
                assert!(s["properties"].get(key).is_some(), "{}: {key}", t.name);
            }
        }
        assert_eq!(
            input_schema("list_hypotheses")["properties"]["status"]["enum"][0],
            "proposed"
        );
    }

    #[test]
    fn cap_truncates_on_char_boundary() {
        assert_eq!(cap("short".into()), "short");
        let long = "é".repeat(OUTPUT_CAP);
        let capped = cap(long);
        assert!(capped.len() <= OUTPUT_CAP);
        assert!(capped.ends_with("bytes]"));
    }

    #[test]
    fn page_ranges() {
        assert_eq!(page_range("3").expect("one"), (3, 3));
        assert_eq!(page_range("2-5").expect("range"), (2, 5));
        for bad in ["0", "5-2", "x", "1-30"] {
            assert!(
                matches!(page_range(bad), Err(ToolError::InvalidParams(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn cells_render_and_escape() {
        assert_eq!(cell(Some(&CellValue::Number(88.5))), "88.5");
        assert_eq!(cell(Some(&CellValue::Text("a|b\nc".into()))), "a\\|b c");
        assert_eq!(cell(Some(&CellValue::Bool(true))), "yes");
        assert_eq!(cell(None), "");
        assert_eq!(enum_str(&HypothesisStatus::Testing), "testing");
    }
}
