use crate::{
    LabError, Result, bands, encode, ingest,
    series::{Projected, project},
    validate_request,
};
use core_domain::{
    EntityRef, ExperimentRun, HardwareInfo, Hypothesis, HypothesisId, LogFormat, ParamValue,
    RunStatus, SeriesRequest,
};
use core_storage::{
    Index,
    lab::{LabEntity, LabRecord, LabStamp},
};
use parking_lot::Mutex;
use rayon::prelude::*;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use walkdir::WalkDir;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Metadata {
    name: Option<String>,
    status: RunStatus,
    hyperparams: BTreeMap<String, ParamValue>,
    hardware: Option<HardwareInfo>,
    git_sha: Option<String>,
    hypothesis: Option<HypothesisId>,
    started_at: Option<i64>,
    ended_at: Option<i64>,
}
#[derive(Debug)]
pub struct ScanOutcome {
    pub changed: Vec<EntityRef>,
    pub errors: Vec<String>,
    pub indexed: u32,
    pub removed: u32,
}
#[derive(Debug)]
pub struct Lab {
    pub(crate) root: PathBuf,
    pub index: Arc<Index>,
    pub(crate) cancel: AtomicBool,
    scan_lock: Mutex<()>,
    columns: Mutex<ColumnCache>,
    reads: AtomicU64,
}
fn stamp(path: &Path) -> Result<(i64, i64)> {
    let m = fs::metadata(path)?;
    let t = m
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |t| t.as_millis().min(i64::MAX as u128) as i64);
    Ok((
        t,
        i64::try_from(m.len()).map_err(|_| LabError::Invalid("log too large".into()))?,
    ))
}
/// `None` when the file no longer exists.
fn stamp_if_present(path: &Path) -> Result<Option<(i64, i64)>> {
    match stamp(path) {
        Err(LabError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        other => other.map(Some),
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ColumnKey {
    run: String,
    x: String,
    metric: String,
    smooth: u32,
    stamp: (i64, i64),
    started_at: i64,
}
/// LRU of projected columns bounded by bytes.
#[derive(Debug, Default)]
struct ColumnCache {
    entries: HashMap<ColumnKey, (Arc<Projected>, u64)>,
    bytes: usize,
    tick: u64,
}
const COLUMN_CACHE_BYTES: usize = 256 * 1024 * 1024;
impl ColumnCache {
    fn get(&mut self, key: &ColumnKey) -> Option<Arc<Projected>> {
        self.tick += 1;
        let tick = self.tick;
        self.entries.get_mut(key).map(|(p, used)| {
            *used = tick;
            Arc::clone(p)
        })
    }
    fn insert(&mut self, key: ColumnKey, value: Arc<Projected>) {
        self.insert_bounded(key, value, COLUMN_CACHE_BYTES);
    }
    fn insert_bounded(&mut self, key: ColumnKey, value: Arc<Projected>, cap: usize) {
        let size = value.bytes();
        if size > cap {
            return;
        }
        if let Some((old, _)) = self.entries.remove(&key) {
            self.bytes -= old.bytes();
        }
        while self.bytes + size > cap {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some((old, _)) = self.entries.remove(&oldest) {
                self.bytes -= old.bytes();
            }
        }
        self.tick += 1;
        self.bytes += size;
        self.entries.insert(key, (value, self.tick));
    }
    fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }
}
fn metadata_path(path: &Path) -> PathBuf {
    let specific = path.with_extension("meta.json");
    if specific.exists() {
        specific
    } else {
        path.with_file_name("meta.json")
    }
}
impl Lab {
    pub fn new(root: &Path, index: Arc<Index>) -> Result<Self> {
        Ok(Self {
            root: fs::canonicalize(root)?,
            index,
            cancel: AtomicBool::new(false),
            scan_lock: Mutex::new(()),
            columns: Mutex::new(ColumnCache::default()),
            reads: AtomicU64::new(0),
        })
    }
    fn scoped(&self, rel: &str) -> Result<PathBuf> {
        let path = fs::canonicalize(self.root.join(rel))?;
        if !path.starts_with(&self.root) {
            return Err(LabError::Invalid(
                "source resolves outside workspace".into(),
            ));
        }
        Ok(path)
    }
    /// Incremental scan, atomically updating summaries. Bad in-progress files retain their
    /// last valid cache entry and report an error; the next watcher event retries them.
    pub fn scan(
        &self,
        forced: &[PathBuf],
        progress: &mut dyn FnMut(u32, u32),
    ) -> Result<ScanOutcome> {
        let _guard = self.scan_lock.lock();
        if self.cancel.load(Ordering::Relaxed) {
            return Err(LabError::Cancelled);
        }
        let known: HashMap<String, LabStamp> = self
            .index
            .lab_stamps()?
            .into_iter()
            .map(|s| (s.path.clone(), s))
            .collect();
        let mut seen = HashSet::new();
        let mut candidates = Vec::new();
        let mut errors = Vec::new();
        for folder in ["experiments", "hypotheses"] {
            for entry in WalkDir::new(self.root.join(folder))
                .into_iter()
                .filter_entry(|e| !e.file_name().to_string_lossy().starts_with('.'))
            {
                let entry = match entry {
                    Ok(e) => e,
                    Err(e)
                        if e.io_error()
                            .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
                    {
                        continue;
                    }
                    Err(e) => {
                        errors.push(e.to_string());
                        continue;
                    }
                };
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
                if (folder == "experiments" && LogFormat::from_extension(ext).is_none())
                    || (folder == "hypotheses" && !ext.eq_ignore_ascii_case("md"))
                {
                    continue;
                }
                let rel = path
                    .strip_prefix(&self.root)
                    .map_err(|e| LabError::Invalid(e.to_string()))?
                    .to_string_lossy()
                    .replace('\\', "/");
                // Hypothesis ids are filenames in the specified flat hypotheses/*.md
                // registry. Nested copies must not overwrite a top-level identity.
                if folder == "hypotheses" && rel.matches('/').count() != 1 {
                    continue;
                }
                // A file that vanished mid-scan counts as removed.
                let Some((mtime, size)) = stamp_if_present(path)? else {
                    continue;
                };
                seen.insert(rel.clone());
                let meta = metadata_path(path);
                let (meta_mtime, meta_size) = if folder == "experiments" && meta.exists() {
                    stamp_if_present(&meta)?.unwrap_or((0, 0))
                } else {
                    (0, 0)
                };
                let s = LabStamp {
                    path: rel.clone(),
                    mtime,
                    size,
                    meta_mtime,
                    meta_size,
                };
                let force = forced
                    .iter()
                    .any(|p| p == path || p == &meta || path.starts_with(p));
                if !force && known.get(&rel) == Some(&s) {
                    continue;
                }
                candidates.push(s);
            }
        }
        let total = candidates.len() as u32;
        let mut records = Vec::new();
        let mut done = 0;
        for chunk in candidates.chunks(16) {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(LabError::Cancelled);
            }
            let parsed: Vec<_> = chunk
                .par_iter()
                .map(|s| self.load_record(s.clone()))
                .collect();
            for (s, r) in chunk.iter().zip(parsed) {
                match r {
                    Ok(r) => records.push(r),
                    Err(LabError::Cancelled) => return Err(LabError::Cancelled),
                    Err(e) => errors.push(format!("{}: {e}", s.path)),
                }
            }
            done += chunk.len() as u32;
            progress(done, total);
        }
        let removed: Vec<String> = known.into_keys().filter(|p| !seen.contains(p)).collect();
        let changed = self.index.apply_lab(&records, &removed)?;
        if !changed.is_empty() {
            self.columns.lock().clear();
        }
        Ok(ScanOutcome {
            changed,
            errors,
            indexed: records.len() as u32,
            removed: removed.len() as u32,
        })
    }
    fn load_record(&self, s: LabStamp) -> Result<LabRecord> {
        let path = self.scoped(&s.path)?;
        if s.path.starts_with("hypotheses/") {
            if s.size > 4 * 1024 * 1024 {
                return Err(LabError::Invalid("hypothesis exceeds 4 MB".into()));
            }
            let id: HypothesisId = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .parse()
                .map_err(|e: core_domain::DomainError| LabError::Invalid(e.to_string()))?;
            let text = fs::read_to_string(&path)?;
            let h = core_parse::parse_hypothesis(&text, &id, s.mtime).map_err(LabError::Parse)?;
            let body = format!(
                "{}\n{}",
                serde_json::to_string(&h).map_err(|e| LabError::Parse(e.to_string()))?,
                core_parse::parse_note(&text).plain_text
            );
            return Ok(LabRecord {
                stamp: s,
                entity: LabEntity::Hypothesis(h),
                body,
            });
        }
        let meta_path = metadata_path(&path);
        let meta: Metadata = if meta_path.exists() {
            let canonical = fs::canonicalize(&meta_path)?;
            if !canonical.starts_with(&self.root) {
                return Err(LabError::Invalid(
                    "metadata resolves outside workspace".into(),
                ));
            }
            if fs::metadata(&canonical)?.len() > 1024 * 1024 {
                return Err(LabError::Invalid("metadata exceeds 1 MB".into()));
            }
            serde_json::from_slice(&fs::read(canonical)?)
                .map_err(|e| LabError::Parse(e.to_string()))?
        } else {
            Metadata::default()
        };
        let data = ingest(&path, None, &self.cancel)?;
        let id = s
            .path
            .strip_prefix("experiments/")
            .unwrap_or(&s.path)
            .parse()
            .map_err(|e: core_domain::DomainError| LabError::Invalid(e.to_string()))?;
        let format =
            LogFormat::from_extension(path.extension().and_then(|s| s.to_str()).unwrap_or(""))
                .ok_or_else(|| LabError::Invalid("unknown format".into()))?;
        let name = meta.name.unwrap_or_else(|| {
            s.path
                .strip_prefix("experiments/")
                .unwrap_or(&s.path)
                .to_owned()
        });
        let started_at = meta
            .started_at
            .unwrap_or_else(|| data.time_origin.map_or(s.mtime, |t| (t * 1000.) as i64));
        if meta.ended_at.is_some_and(|e| e < started_at) {
            return Err(LabError::Invalid("endedAt precedes startedAt".into()));
        }
        let run = ExperimentRun {
            id,
            name,
            source_path: s.path.clone(),
            format,
            status: meta.status,
            hyperparams: meta.hyperparams,
            metrics: data.metrics(),
            hardware: meta.hardware,
            git_sha: meta.git_sha,
            hypothesis: meta.hypothesis,
            started_at,
            ended_at: meta.ended_at,
        };
        // A log still being written yields what was read; its stored stamp is the one seen
        // before reading, so the next watcher event re-ingests it.
        let body = serde_json::to_string(&run).map_err(|e| LabError::Parse(e.to_string()))?;
        Ok(LabRecord {
            stamp: s,
            entity: LabEntity::Run(run),
            body,
        })
    }
    pub fn series(&self, request: &SeriesRequest) -> Result<Vec<u8>> {
        validate_request(request)?;
        let sources: Vec<_> = request
            .run_ids
            .iter()
            .map(|id| {
                let run = self.index.run(id)?;
                let path = self.scoped(&run.source_path)?;
                let stat = stamp(&path)?;
                Ok((id, path, stat, run.started_at))
            })
            .collect::<Result<_>>()?;
        let banded = request.band != core_domain::BandMode::None;
        let columns: Result<Vec<_>> = sources
            .par_iter()
            .map(|(id, path, before, started_at)| {
                let projected = self.projected(id.as_str(), path, *before, *started_at, request)?;
                crate::series::window(
                    id.as_str(),
                    &projected,
                    request.range,
                    if banded {
                        usize::MAX
                    } else {
                        request.max_points as usize
                    },
                )
            })
            .collect();
        let result = columns?;
        let result = if banded {
            vec![bands(&result, request.band, request.max_points as usize)?]
        } else {
            result
        };
        encode(&result, request.band)
    }
    /// Number of log files read from disk by `series` (cache misses); a diagnostic.
    pub fn log_reads(&self) -> u64 {
        self.reads.load(Ordering::Relaxed)
    }
    /// Parsed, projected and smoothed columns, cached per (run, x, metric, smooth, stamp).
    /// A log that changed while it was read is used for this request but not cached.
    fn projected(
        &self,
        id: &str,
        path: &Path,
        before: (i64, i64),
        started_at: i64,
        request: &SeriesRequest,
    ) -> Result<Arc<Projected>> {
        let key = ColumnKey {
            run: id.to_owned(),
            x: request.x.clone(),
            metric: request.metric.clone(),
            smooth: request.smooth.to_bits(),
            stamp: before,
            started_at,
        };
        if let Some(hit) = self.columns.lock().get(&key) {
            return Ok(hit);
        }
        self.reads.fetch_add(1, Ordering::Relaxed);
        let mut data = ingest(path, Some(&[&request.x, &request.metric]), &self.cancel)?;
        if request.x == "time"
            && let Some(origin) = data.time_origin
        {
            let shift = (origin - started_at as f64 / 1000.) as f32;
            if let Some(c) = data.columns.iter_mut().find(|c| c.name == "time") {
                for v in &mut c.values {
                    *v += shift;
                }
            }
        }
        let projected = Arc::new(project(id, &data, request)?);
        if stamp(path).is_ok_and(|now| now == before) {
            self.columns.lock().insert(key, Arc::clone(&projected));
        }
        Ok(projected)
    }
    /// New files are installed without overwriting an existing hypothesis, including one
    /// concurrently created by another app. The cache can always be rebuilt from this file.
    pub fn create_hypothesis(&self, statement: &str) -> Result<Hypothesis> {
        let statement = statement.trim();
        if statement.is_empty() || statement.len() > 4096 {
            return Err(LabError::Invalid("statement needs 1..4096 bytes".into()));
        }
        let folder = self.root.join("hypotheses");
        fs::create_dir_all(&folder)?;
        if !fs::canonicalize(&folder)?.starts_with(&self.root) {
            return Err(LabError::Invalid(
                "hypotheses directory resolves outside workspace".into(),
            ));
        }
        for n in 1..1_000_000 {
            let id = HypothesisId::from_number(n).map_err(|e| LabError::Invalid(e.to_string()))?;
            let path = folder.join(format!("{id}.md"));
            if path.exists() {
                continue;
            }
            let now = core_storage::now_ms();
            let h = Hypothesis {
                id,
                statement: statement.into(),
                theoretical_basis: String::new(),
                variables: Vec::new(),
                success_criteria: Vec::new(),
                status: Default::default(),
                papers: Vec::new(),
                runs: Vec::new(),
                created: now,
                updated: now,
            };
            let text = format!(
                "---\n{}\n---\n\n",
                serde_json::to_string_pretty(&h).map_err(|e| LabError::Parse(e.to_string()))?
            );
            let mut tmp = tempfile::NamedTempFile::new_in(&folder)?;
            use std::io::Write;
            tmp.write_all(text.as_bytes())?;
            tmp.as_file().sync_all()?;
            match tmp.persist_noclobber(&path) {
                Ok(_) => {
                    self.scan(&[path], &mut |_, _| {})?;
                    return Ok(h);
                }
                Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.error.into()),
            }
        }
        Err(LabError::Invalid("hypothesis id space exhausted".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projected(n: usize) -> Arc<Projected> {
        let v: Vec<f32> = (0..n).map(|i| i as f32).collect();
        Arc::new(Projected::from_columns(v.clone(), v))
    }
    fn key(run: &str) -> ColumnKey {
        ColumnKey {
            run: run.into(),
            x: "step".into(),
            metric: "loss".into(),
            smooth: 0,
            stamp: (1, 1),
            started_at: 0,
        }
    }

    #[test]
    fn vanished_file_has_no_stamp() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("gone.csv");
        assert_eq!(stamp_if_present(&path).expect("not an error"), None);
        fs::write(&path, "a").expect("write");
        assert_eq!(
            stamp_if_present(&path).expect("stamp").map(|s| s.1),
            Some(1)
        );
    }

    #[test]
    fn column_cache_evicts_least_recently_used_within_bytes() {
        let mut c = ColumnCache::default();
        let cap = projected(10).bytes() * 2;
        c.insert_bounded(key("a"), projected(10), cap);
        c.insert_bounded(key("b"), projected(10), cap);
        assert!(c.get(&key("a")).is_some()); // a is now more recent than b
        c.insert_bounded(key("c"), projected(10), cap);
        assert!(c.get(&key("b")).is_none());
        assert!(c.get(&key("a")).is_some() && c.get(&key("c")).is_some());
        assert!(c.bytes <= cap);
        c.insert_bounded(key("huge"), projected(1000), cap);
        assert!(c.get(&key("huge")).is_none());
        c.clear();
        assert_eq!(c.bytes, 0);
    }
}
