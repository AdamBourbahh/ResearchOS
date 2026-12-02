//! `.researchos/agent_context/`: plain-text extracts of the workspace files agents and
//! NotebookLM cannot read well (PDF pages, notebooks without base64 blobs, table schemas).
//! Git- and sync-ignored and rebuilt from the files at any time; `manifest.json` records
//! which file each extract came from and when.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use core_domain::{FilePreview, NotebookCellKind, NotebookOutput};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

/// Workspace-relative folder of the extracts.
pub const AGENT_CONTEXT_DIR: &str = ".researchos/agent_context";
const MANIFEST: &str = "manifest.json";
const MANIFEST_VERSION: u32 = 1;
/// Rows shown in table samples.
const SAMPLE_ROWS: usize = 10;
/// Files larger than this are not extracted (mostly scans or data dumps).
const MAX_SOURCE_BYTES: u64 = 200 * 1024 * 1024;

/// Kind of file an extract is made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExtractKind {
    Pdf,
    Notebook,
    Table,
}

impl ExtractKind {
    pub fn of(rel: &str) -> Option<Self> {
        let ext = rel.rsplit_once('.')?.1.to_ascii_lowercase();
        match ext.as_str() {
            "pdf" => Some(Self::Pdf),
            "ipynb" => Some(Self::Notebook),
            "csv" | "tsv" | "parquet" | "pq" => Some(Self::Table),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestEntry {
    pub kind: ExtractKind,
    /// Extract path relative to the agent context folder.
    pub extract: String,
    pub source_mtime: i64,
    pub source_size: u64,
    pub chars: usize,
    /// Why extraction failed (the extract then holds only this message).
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Manifest {
    pub version: u32,
    /// By workspace-relative source path.
    pub entries: BTreeMap<String, ManifestEntry>,
}

/// What a refresh did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refresh {
    pub written: usize,
    pub removed: usize,
}

fn mtime_ms(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Folders never walked: hidden ones (`.git`, `.researchos`...) and build/dependency trees.
pub(crate) fn skipped_dir(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "node_modules" | "target" | "__pycache__")
}

/// Workspace-relative `/` paths of every file under `root` (skipped folders excluded).
pub(crate) fn walk_files(root: &Path) -> Vec<String> {
    WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| {
            e.depth() == 0
                || !(e.file_type().is_dir() && skipped_dir(&e.file_name().to_string_lossy()))
        })
        .filter_map(std::result::Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            e.path()
                .strip_prefix(root)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        })
        .collect()
}

/// Write `bytes` to `path` through a temporary file in the same folder.
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    std::io::Write::write_all(&mut tmp, bytes)?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// The text extract of the file at `abs`.
pub fn extract(abs: &Path, kind: ExtractKind) -> Result<String, String> {
    let meta = fs::metadata(abs).map_err(|e| e.to_string())?;
    if meta.len() > MAX_SOURCE_BYTES {
        return Err("file too large to extract".into());
    }
    match kind {
        ExtractKind::Pdf => pdf_text(abs),
        ExtractKind::Notebook => notebook_text(abs),
        ExtractKind::Table => table_summary(abs),
    }
}

fn pdf_text(abs: &Path) -> Result<String, String> {
    let pdf = core_parse::pdf::extract(abs, || false)?;
    let mut out = String::new();
    for (page, text) in &pdf.pages {
        let _ = writeln!(out, "--- PAGE {page} ---\n{text}\n");
    }
    if pdf.pages.is_empty() {
        let _ = writeln!(
            out,
            "(no extractable text in {} pages: scanned or handwritten PDF)",
            pdf.page_count
        );
    }
    if let Some(message) = pdf.message {
        let _ = writeln!(out, "({message})");
    }
    Ok(out)
}

/// Markdown cells as is, code cells fenced, text outputs and tracebacks kept, images and
/// HTML replaced by a marker (never base64).
pub fn notebook_text(abs: &Path) -> Result<String, String> {
    let FilePreview::Notebook {
        language,
        cells,
        truncated,
    } = core_storage::notebook_preview(abs).map_err(|e| e.to_string())?
    else {
        return Err("not a notebook".into());
    };
    let lang = language.unwrap_or_default();
    let mut out = String::new();
    for (i, cell) in cells.iter().enumerate() {
        let kind = match cell.kind {
            NotebookCellKind::Markdown => "markdown",
            NotebookCellKind::Code => "code",
            NotebookCellKind::Raw => "raw",
        };
        let _ = writeln!(out, "--- CELL {} ({kind}) ---", i + 1);
        match cell.kind {
            NotebookCellKind::Code => {
                let _ = writeln!(out, "```{lang}\n{}\n```", cell.source.trim_end());
            }
            _ => {
                let _ = writeln!(out, "{}", cell.source.trim_end());
            }
        }
        for output in &cell.outputs {
            match output {
                NotebookOutput::Text { text, .. } => {
                    let _ = writeln!(out, "Output:\n```\n{}\n```", text.trim_end());
                }
                NotebookOutput::Markdown { text } => {
                    let _ = writeln!(out, "Output:\n{}", text.trim_end());
                }
                NotebookOutput::Image { .. } => out.push_str("[image output omitted]\n"),
                other => {
                    let _ = writeln!(out, "Output:\n```\n{}\n```", output_text(other));
                }
            }
        }
        out.push('\n');
    }
    if truncated {
        out.push_str("(notebook truncated: more cells than the extractor keeps)\n");
    }
    Ok(out)
}

/// Error tracebacks and any other output variant, as plain text.
fn output_text(output: &NotebookOutput) -> String {
    serde_json::to_value(output)
        .ok()
        .and_then(|v| {
            let obj = v.as_object()?;
            let parts: Vec<String> = obj
                .iter()
                .filter(|(k, _)| *k != "type")
                .filter_map(|(_, v)| match v {
                    serde_json::Value::String(s) => Some(s.clone()),
                    serde_json::Value::Array(items) => Some(
                        items
                            .iter()
                            .filter_map(serde_json::Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                    _ => None,
                })
                .collect();
            Some(parts.join("\n"))
        })
        .unwrap_or_default()
}

fn markdown_table(header: &[String], rows: &[Vec<String>]) -> String {
    let cell = |s: &str| s.replace('|', "\\|").replace('\n', " ");
    let mut out = format!(
        "| {} |\n|{}|\n",
        header
            .iter()
            .map(|h| cell(h))
            .collect::<Vec<_>>()
            .join(" | "),
        header.iter().map(|_| "---").collect::<Vec<_>>().join("|")
    );
    for row in rows {
        let _ = writeln!(
            out,
            "| {} |",
            row.iter().map(|c| cell(c)).collect::<Vec<_>>().join(" | ")
        );
    }
    out
}

fn table_summary(abs: &Path) -> Result<String, String> {
    let ext = abs
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "parquet" | "pq") {
        parquet_summary(abs)
    } else {
        csv_summary(abs, if ext == "tsv" { b'\t' } else { b',' })
    }
}

fn csv_summary(abs: &Path, delimiter: u8) -> Result<String, String> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .flexible(true)
        .from_path(abs)
        .map_err(|e| e.to_string())?;
    let header: Vec<String> = reader
        .headers()
        .map_err(|e| e.to_string())?
        .iter()
        .map(str::to_owned)
        .collect();
    let mut numeric = vec![true; header.len()];
    let mut sample = Vec::new();
    let mut rows = 0_u64;
    for record in reader.records() {
        let record = record.map_err(|e| e.to_string())?;
        rows += 1;
        for (i, value) in record.iter().enumerate() {
            if let Some(n) = numeric.get_mut(i) {
                *n &= value.trim().is_empty() || value.trim().parse::<f64>().is_ok();
            }
        }
        if sample.len() < SAMPLE_ROWS {
            sample.push(record.iter().map(str::to_owned).collect());
        }
    }
    let mut out = format!(
        "Table: {} rows, {} columns\n\nColumns:\n",
        rows,
        header.len()
    );
    for (name, n) in header.iter().zip(&numeric) {
        let _ = writeln!(out, "- {name}: {}", if *n { "number" } else { "text" });
    }
    let _ = write!(
        out,
        "\nFirst {} rows:\n\n{}",
        sample.len(),
        markdown_table(&header, &sample)
    );
    Ok(out)
}

fn parquet_summary(abs: &Path) -> Result<String, String> {
    use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
    let file = fs::File::open(abs).map_err(|e| e.to_string())?;
    let builder = ParquetRecordBatchReaderBuilder::try_new(file).map_err(|e| e.to_string())?;
    let rows = builder.metadata().file_metadata().num_rows();
    let schema = builder.schema().clone();
    let reader = builder
        .with_batch_size(SAMPLE_ROWS)
        .build()
        .map_err(|e| e.to_string())?;
    let header: Vec<String> = schema.fields().iter().map(|f| f.name().clone()).collect();
    let mut out = format!("Table: {rows} rows, {} columns\n\nColumns:\n", header.len());
    for f in schema.fields() {
        let _ = writeln!(out, "- {}: {}", f.name(), f.data_type());
    }
    let mut sample: Vec<Vec<String>> = Vec::new();
    let options = arrow_cast::display::FormatOptions::default();
    if let Some(batch) = reader.into_iter().next() {
        let batch = batch.map_err(|e| e.to_string())?;
        let formatters: Vec<_> = batch
            .columns()
            .iter()
            .map(|c| arrow_cast::display::ArrayFormatter::try_new(c.as_ref(), &options))
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        for row in 0..batch.num_rows().min(SAMPLE_ROWS) {
            sample.push(
                formatters
                    .iter()
                    .map(|f| f.value(row).to_string())
                    .collect(),
            );
        }
    }
    let _ = write!(
        out,
        "\nFirst {} rows:\n\n{}",
        sample.len(),
        markdown_table(&header, &sample)
    );
    Ok(out)
}

/// The agent context of one workspace.
#[derive(Debug, Clone)]
pub struct AgentContext {
    root: PathBuf,
}

impl AgentContext {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    pub fn dir(&self) -> PathBuf {
        self.root.join(AGENT_CONTEXT_DIR)
    }

    /// Absolute path of the extract of workspace file `rel`.
    pub fn extract_path(&self, rel: &str) -> PathBuf {
        self.dir().join(format!("{rel}.md"))
    }

    pub fn manifest(&self) -> Manifest {
        fs::read(self.dir().join(MANIFEST))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save_manifest(&self, manifest: &Manifest) -> std::io::Result<()> {
        let mut manifest = manifest.clone();
        manifest.version = MANIFEST_VERSION;
        let json = serde_json::to_vec_pretty(&manifest).map_err(std::io::Error::other)?;
        atomic_write(&self.dir().join(MANIFEST), &json)
    }

    /// Keep `.researchos/.gitignore` ignoring the extracts.
    fn ensure_ignored(&self) -> std::io::Result<()> {
        let path = self.root.join(".researchos/.gitignore");
        let current = fs::read_to_string(&path).unwrap_or_default();
        if current.lines().any(|l| l.trim() == "agent_context/") {
            return Ok(());
        }
        let mut next = current;
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str("agent_context/\n");
        atomic_write(&path, next.as_bytes())
    }

    /// Save a rendered page image of `pdf_rel` (PNG, base64) for an agent to read; returns
    /// its workspace-relative path.
    pub fn save_page_image(
        &self,
        pdf_rel: &str,
        page: u32,
        png_base64: &str,
    ) -> std::io::Result<String> {
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(png_base64.trim())
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        if !bytes.starts_with(b"\x89PNG") {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "not a PNG image",
            ));
        }
        self.ensure_ignored()?;
        let rel = format!("{AGENT_CONTEXT_DIR}/pages/{pdf_rel}.p{page}.png");
        atomic_write(&self.root.join(&rel), &bytes)?;
        Ok(rel)
    }

    /// Re-extract the given workspace files when they changed, drop extracts of files that
    /// are gone. Returns what changed.
    pub fn refresh(&self, rels: &[String]) -> std::io::Result<Refresh> {
        let mut manifest = self.manifest();
        let mut done = Refresh::default();
        for rel in rels {
            let rel = rel.replace('\\', "/");
            let Some(kind) = ExtractKind::of(&rel) else {
                continue;
            };
            if rel.split('/').any(skipped_dir) {
                continue;
            }
            let abs = self.root.join(&rel);
            let Some(meta) = fs::metadata(&abs).ok().filter(fs::Metadata::is_file) else {
                if manifest.entries.remove(&rel).is_some() {
                    let _ = fs::remove_file(self.extract_path(&rel));
                    done.removed += 1;
                }
                continue;
            };
            let (mtime, size) = (mtime_ms(&meta), meta.len());
            if manifest
                .entries
                .get(&rel)
                .is_some_and(|e| e.source_mtime == mtime && e.source_size == size)
                && self.extract_path(&rel).is_file()
            {
                continue;
            }
            let (text, error) = match extract(&abs, kind) {
                Ok(text) => (text, None),
                Err(e) => (format!("(could not extract {rel}: {e})\n"), Some(e)),
            };
            if done.written == 0 && done.removed == 0 {
                self.ensure_ignored()?;
            }
            atomic_write(&self.extract_path(&rel), text.as_bytes())?;
            manifest.entries.insert(
                rel.clone(),
                ManifestEntry {
                    kind,
                    extract: format!("{rel}.md"),
                    source_mtime: mtime,
                    source_size: size,
                    chars: text.chars().count(),
                    error,
                },
            );
            done.written += 1;
        }
        if done.written + done.removed > 0 {
            self.save_manifest(&manifest)?;
        }
        Ok(done)
    }

    /// Bring the whole agent context in line with the workspace.
    pub fn rebuild(&self) -> std::io::Result<Refresh> {
        let files: Vec<String> = walk_files(&self.root)
            .into_iter()
            .filter(|rel| ExtractKind::of(rel).is_some())
            .collect();
        let mut stale: Vec<String> = self
            .manifest()
            .entries
            .into_keys()
            .filter(|rel| !files.contains(rel))
            .collect();
        stale.extend(files);
        self.refresh(&stale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NB: &str = r##"{"nbformat":4,"nbformat_minor":5,
      "metadata":{"kernelspec":{"language":"python","name":"python3"}},
      "cells":[
        {"cell_type":"markdown","source":"# Fit"},
        {"cell_type":"code","execution_count":1,"source":"print(1)","outputs":[
          {"output_type":"stream","name":"stdout","text":"1\n"},
          {"output_type":"display_data","data":{"image/png":"iVBORw0KGgoAAAANSUhEUg=="}},
          {"output_type":"error","ename":"ValueError","evalue":"bad","traceback":["ValueError: bad"]}
        ]}]}"##;

    #[test]
    fn notebooks_become_cells_without_base64() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("fit.ipynb");
        fs::write(&path, NB).expect("write");
        let text = notebook_text(&path).expect("text");
        assert!(text.contains("--- CELL 1 (markdown) ---\n# Fit"));
        assert!(text.contains("--- CELL 2 (code) ---\n```python\nprint(1)\n```"));
        assert!(text.contains("[image output omitted]"));
        assert!(text.contains("ValueError"));
        assert!(!text.contains("iVBORw0KGgo"));
    }

    #[test]
    fn csv_summaries_have_schema_and_sample() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("runs.csv");
        let mut csv = String::from("step,loss,name\n");
        for i in 0..25 {
            csv.push_str(&format!("{i},{}.5,run|{i}\n", 25 - i));
        }
        fs::write(&path, csv).expect("write");
        let text = extract(&path, ExtractKind::Table).expect("summary");
        assert!(text.starts_with("Table: 25 rows, 3 columns"));
        assert!(text.contains("- loss: number"));
        assert!(text.contains("- name: text"));
        assert!(text.contains("First 10 rows"));
        assert!(text.contains("run\\|0"));
    }

    #[test]
    fn refresh_writes_updates_and_removes_extracts() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path();
        fs::create_dir_all(root.join(".researchos")).expect("mkdir");
        fs::write(root.join(".researchos/.gitignore"), "cache/\n").expect("gi");
        fs::create_dir_all(root.join("labs")).expect("mkdir");
        fs::write(root.join("labs/fit.ipynb"), NB).expect("nb");
        fs::write(root.join("data.csv"), "a,b\n1,2\n").expect("csv");
        fs::write(root.join("notes.md"), "# not extracted").expect("md");
        let ctx = AgentContext::new(root);
        assert_eq!(ctx.rebuild().expect("rebuild").written, 2);
        assert!(ctx.extract_path("labs/fit.ipynb").is_file());
        let manifest = ctx.manifest();
        assert_eq!(manifest.version, MANIFEST_VERSION);
        assert_eq!(manifest.entries["data.csv"].kind, ExtractKind::Table);
        assert_eq!(
            fs::read_to_string(root.join(".researchos/.gitignore")).expect("gi"),
            "cache/\nagent_context/\n"
        );

        assert_eq!(
            ctx.rebuild().expect("again"),
            Refresh::default(),
            "unchanged files are skipped"
        );

        fs::remove_file(root.join("data.csv")).expect("rm");
        let done = ctx.rebuild().expect("prune");
        assert_eq!(done.removed, 1);
        assert!(!ctx.extract_path("data.csv").exists());
        assert!(!ctx.manifest().entries.contains_key("data.csv"));
    }

    #[test]
    fn page_images_are_saved_as_png_only() {
        let dir = tempfile::tempdir().expect("tmp");
        let ctx = AgentContext::new(dir.path());
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let rel = ctx.save_page_image("notes/hw.pdf", 2, png).expect("save");
        assert_eq!(rel, ".researchos/agent_context/pages/notes/hw.pdf.p2.png");
        assert!(dir.path().join(&rel).is_file());
        assert!(ctx.save_page_image("notes/hw.pdf", 2, "aGVsbG8=").is_err());
    }

    #[test]
    fn unreadable_files_get_an_error_extract() {
        let dir = tempfile::tempdir().expect("tmp");
        fs::write(dir.path().join("broken.pdf"), "not a pdf").expect("w");
        let ctx = AgentContext::new(dir.path());
        ctx.refresh(&["broken.pdf".into()]).expect("refresh");
        let entry = &ctx.manifest().entries["broken.pdf"];
        assert!(entry.error.is_some());
        assert!(
            fs::read_to_string(ctx.extract_path("broken.pdf"))
                .expect("extract")
                .starts_with("(could not extract broken.pdf")
        );
    }
}
