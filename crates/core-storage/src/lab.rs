//! Lab cache writes share the index's single writer. No ingestion dependency here.
use crate::{Index, Result, StorageError};
use core_domain::{EntityRef, ExperimentRun, Hypothesis, HypothesisId, RunId, RunPage, RunQuery};
use rusqlite::{OptionalExtension, params};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabStamp {
    pub path: String,
    pub mtime: i64,
    pub size: i64,
    pub meta_mtime: i64,
    pub meta_size: i64,
}
#[derive(Debug)]
pub enum LabEntity {
    Run(ExperimentRun),
    Hypothesis(Hypothesis),
}
#[derive(Debug)]
pub struct LabRecord {
    pub stamp: LabStamp,
    pub entity: LabEntity,
    pub body: String,
}

impl Index {
    pub fn lab_stamps(&self) -> Result<Vec<LabStamp>> {
        let c = self.reader.lock();
        let mut st = c.prepare_cached("SELECT f.path, f.mtime_ms, f.size, coalesce(r.meta_mtime_ms,0), coalesce(r.meta_size,0) FROM files f LEFT JOIN runs r ON r.source_path=f.path WHERE f.kind IN ('run','hypothesis')")?;
        Ok(st
            .query_map([], |r| {
                Ok(LabStamp {
                    path: r.get(0)?,
                    mtime: r.get(1)?,
                    size: r.get(2)?,
                    meta_mtime: r.get(3)?,
                    meta_size: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
    /// Atomically update summaries/metrics/search, removing vanished source files.
    pub fn apply_lab(&self, records: &[LabRecord], removed: &[String]) -> Result<Vec<EntityRef>> {
        let mut c = self.writer.lock();
        let tx = c.transaction()?;
        let mut changed = Vec::new();
        for path in removed {
            for (table, kind) in [("runs", "run"), ("hypotheses", "hypothesis")] {
                // Only static table names are interpolated; every value is a parameter.
                let column = if table == "runs" {
                    "source_path"
                } else {
                    "path"
                };
                let mut st =
                    tx.prepare_cached(&format!("SELECT id FROM {table} WHERE {column}=?1"))?;
                let ids: Vec<String> = st
                    .query_map([path], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                for id in ids {
                    changed.push(if kind == "run" {
                        EntityRef::Run { id: id.parse()? }
                    } else {
                        EntityRef::Hypothesis { id: id.parse()? }
                    });
                    tx.prepare_cached("DELETE FROM search_docs WHERE kind=?1 AND ref_id=?2")?
                        .execute(params![kind, id])?;
                }
            }
            tx.prepare_cached("DELETE FROM files WHERE path=?1 AND kind IN ('run','hypothesis')")?
                .execute([path])?;
        }
        for record in records {
            let s = &record.stamp;
            let (kind, id, title) = match &record.entity {
                LabEntity::Run(r) => ("run", r.id.as_str(), r.name.as_str()),
                LabEntity::Hypothesis(h) => ("hypothesis", h.id.as_str(), h.statement.as_str()),
            };
            tx.prepare_cached("INSERT INTO files(path,kind,mtime_ms,size) VALUES (?1,?2,?3,?4) ON CONFLICT(path) DO UPDATE SET kind=excluded.kind,mtime_ms=excluded.mtime_ms,size=excluded.size")?.execute(params![s.path,kind,s.mtime,s.size])?;
            match &record.entity {
                LabEntity::Run(r) => {
                    let format = match r.format {
                        core_domain::LogFormat::Csv => "csv",
                        core_domain::LogFormat::Jsonl => "jsonl",
                        core_domain::LogFormat::Parquet => "parquet",
                    };
                    let status = match r.status {
                        core_domain::RunStatus::Running => "running",
                        core_domain::RunStatus::Completed => "completed",
                        core_domain::RunStatus::Failed => "failed",
                    };
                    tx.prepare_cached("INSERT INTO runs(id,name,source_path,format,status,git_sha,hypothesis_id,started_ms,ended_ms,meta_mtime_ms,meta_size,json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) ON CONFLICT(id) DO UPDATE SET name=excluded.name,source_path=excluded.source_path,format=excluded.format,status=excluded.status,git_sha=excluded.git_sha,hypothesis_id=excluded.hypothesis_id,started_ms=excluded.started_ms,ended_ms=excluded.ended_ms,meta_mtime_ms=excluded.meta_mtime_ms,meta_size=excluded.meta_size,json=excluded.json")?.execute(params![r.id.as_str(),r.name,r.source_path,format,status,r.git_sha,r.hypothesis.as_ref().map(HypothesisId::as_str),r.started_at,r.ended_at,s.meta_mtime,s.meta_size,serde_json::to_string(r)?])?;
                    tx.prepare_cached("DELETE FROM run_metrics WHERE run_id=?1")?
                        .execute([r.id.as_str()])?;
                    let mut st = tx.prepare_cached("INSERT INTO run_metrics(run_id,metric,n_points,min,max,last) VALUES (?1,?2,?3,?4,?5,?6)")?;
                    for m in &r.metrics {
                        st.execute(params![
                            r.id.as_str(),
                            m.name,
                            m.n_points,
                            m.min,
                            m.max,
                            m.last
                        ])?;
                    }
                    changed.push(EntityRef::Run { id: r.id.clone() });
                }
                LabEntity::Hypothesis(h) => {
                    tx.prepare_cached("INSERT INTO hypotheses(id,path,status,statement,updated_ms,json) VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET path=excluded.path,status=excluded.status,statement=excluded.statement,updated_ms=excluded.updated_ms,json=excluded.json")?.execute(params![h.id.as_str(),s.path,h.status.as_str(),h.statement,h.updated,serde_json::to_string(h)?])?;
                    changed.push(EntityRef::Hypothesis { id: h.id.clone() });
                }
            }
            tx.prepare_cached("INSERT INTO search_docs(kind,ref_id,title,body) VALUES (?1,?2,?3,?4) ON CONFLICT(kind,ref_id) DO UPDATE SET title=excluded.title,body=excluded.body")?.execute(params![kind,id,title,record.body])?;
        }
        tx.commit()?;
        Ok(changed)
    }
    pub fn run(&self, id: &RunId) -> Result<ExperimentRun> {
        let c = self.reader.lock();
        let json: Option<String> = c
            .prepare_cached("SELECT json FROM runs WHERE id=?1")?
            .query_row([id.as_str()], |r| r.get(0))
            .optional()?;
        Ok(serde_json::from_str(&json.ok_or_else(|| {
            StorageError::NotFound(format!("run {id}"))
        })?)?)
    }
    pub fn runs(&self, q: &RunQuery) -> Result<RunPage> {
        let c = self.reader.lock();
        let h = q.hypothesis.as_ref().map(HypothesisId::as_str);
        let text = q.text.trim();
        let filter = " WHERE (?1 IS NULL OR hypothesis_id=?1) AND (?2='' OR id IN (SELECT d.ref_id FROM search_fts JOIN search_docs d ON d.id=search_fts.rowid WHERE search_fts MATCH ?3 AND d.kind='run'))";
        let expr = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .map(|s| format!("\"{s}\"*"))
            .collect::<Vec<_>>()
            .join(" ");
        let text = if expr.is_empty() { "" } else { text };
        let total: u32 = c
            .prepare_cached(&format!("SELECT count(*) FROM runs{filter}"))?
            .query_row(params![h, text, expr], |r| r.get(0))?;
        let limit = if q.limit == 0 { 50 } else { q.limit.min(100) };
        let mut st = c.prepare_cached(&format!(
            "SELECT json FROM runs{filter} ORDER BY started_ms DESC,id LIMIT ?4 OFFSET ?5"
        ))?;
        let jsons: Vec<String> = st
            .query_map(params![h, text, expr, limit, q.offset], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let runs = jsons
            .iter()
            .map(|j| serde_json::from_str(j))
            .collect::<std::result::Result<_, _>>()?;
        Ok(RunPage { runs, total })
    }
    pub fn hypothesis(&self, id: &HypothesisId) -> Result<Hypothesis> {
        let c = self.reader.lock();
        let json: Option<String> = c
            .prepare_cached("SELECT json FROM hypotheses WHERE id=?1")?
            .query_row([id.as_str()], |r| r.get(0))
            .optional()?;
        let mut h: Hypothesis = serde_json::from_str(
            &json.ok_or_else(|| StorageError::NotFound(format!("hypothesis {id}")))?,
        )?;
        let mut st = c.prepare_cached("SELECT id FROM runs WHERE hypothesis_id=?1 ORDER BY id")?;
        let runs: Vec<String> = st
            .query_map([id.as_str()], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in runs {
            let id = id.parse()?;
            if !h.runs.contains(&id) {
                h.runs.push(id);
            }
        }
        Ok(h)
    }
    pub fn hypotheses(&self, offset: u32, limit: u32) -> Result<Vec<Hypothesis>> {
        let ids: Vec<String> = {
            let c = self.reader.lock();
            let mut st =
                c.prepare_cached("SELECT id FROM hypotheses ORDER BY id LIMIT ?1 OFFSET ?2")?;
            st.query_map(params![limit.clamp(1, 100), offset], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        ids.into_iter()
            .map(|id| self.hypothesis(&id.parse()?))
            .collect()
    }
}
