use crate::{LabError, Result, bands, encode, ingest, validate_request};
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
        atomic::{AtomicBool, Ordering},
    },
};
use walkdir::WalkDir;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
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
    cache: Mutex<HashMap<String, Vec<u8>>>,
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
            cache: Mutex::new(HashMap::new()),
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
                seen.insert(rel.clone());
                let (mtime, size) = stamp(path)?;
                let meta = metadata_path(path);
                let (meta_mtime, meta_size) = if folder == "experiments" && meta.exists() {
                    stamp(&meta)?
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
            self.cache.lock().clear();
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
        // Detect truncations/modifications during the snapshot. A later watcher pass retries.
        if stamp(&path)? != (s.mtime, s.size) {
            return Err(LabError::Parse(
                "log changed during ingestion; retrying on next event".into(),
            ));
        }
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
        let key = format!(
            "{}:{:?}",
            serde_json::to_string(request).map_err(|e| LabError::Invalid(e.to_string()))?,
            sources.iter().map(|s| (s.2, s.3)).collect::<Vec<_>>()
        );
        if let Some(bytes) = self.cache.lock().get(&key) {
            return Ok(bytes.clone());
        }
        let result: Result<Vec<_>> = sources
            .par_iter()
            .map(|(id, path, before, started_at)| {
                let mut data = ingest(path, Some(&[&request.x, &request.metric]), &self.cancel)?;
                if request.x == "time"
                    && let Some(origin) = data.time_origin
                {
                    let shift = (origin - *started_at as f64 / 1000.) as f32;
                    if let Some(c) = data.columns.iter_mut().find(|c| c.name == "time") {
                        for v in &mut c.values {
                            *v += shift;
                        }
                    }
                }
                if stamp(path)? != *before {
                    return Err(LabError::Parse(
                        "log changed during series read; retry".into(),
                    ));
                }
                crate::series::process_with_limit(
                    id.as_str(),
                    &data,
                    request,
                    if request.band == core_domain::BandMode::None {
                        request.max_points as usize
                    } else {
                        usize::MAX
                    },
                )
            })
            .collect();
        let result = result?;
        let result = if request.band == core_domain::BandMode::None {
            result
        } else {
            vec![bands(&result, request.band, request.max_points as usize)?]
        };
        let bytes = encode(&result, request.band)?;
        let mut cache = self.cache.lock();
        if cache.values().map(Vec::len).sum::<usize>() + bytes.len() > 8 * 1024 * 1024 {
            cache.clear();
        }
        cache.insert(key, bytes.clone());
        Ok(bytes)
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
