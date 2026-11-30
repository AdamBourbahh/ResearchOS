//! Append-only token/cost ledger: `.researchos/agents/ledger.jsonl`, one line per request.
//! Survives cache rebuilds; blocking I/O (call from `spawn_blocking`).

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use core_domain::{LedgerRow, LedgerSummary, SessionId, TokenUsage, UnixMillis};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

pub const LEDGER_FILE: &str = ".researchos/agents/ledger.jsonl";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerEntry {
    pub at: UnixMillis,
    pub session: SessionId,
    pub provider: String,
    pub model: String,
    pub usage: TokenUsage,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LedgerError {
    #[error("ledger I/O error: {0}")]
    Io(String),
}

fn io(e: std::io::Error) -> LedgerError {
    LedgerError::Io(e.to_string())
}

#[derive(Debug)]
pub struct Ledger {
    path: PathBuf,
    lock: Mutex<()>,
}

impl Ledger {
    /// Ledger of the workspace at `workspace_root` (file created on first append).
    pub fn new(workspace_root: &Path) -> Self {
        Self::at(workspace_root.join(LEDGER_FILE))
    }

    pub fn at(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends one entry and fsyncs. A partial last line left by a crash is terminated
    /// first so the new entry stays parseable.
    pub fn append(&self, entry: &LedgerEntry) -> Result<(), LedgerError> {
        let _guard = self.lock.lock();
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let mut f = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(&self.path)
            .map_err(io)?;
        let mut line = String::new();
        if needs_newline(&mut f).map_err(io)? {
            line.push('\n');
        }
        line.push_str(&serde_json::to_string(entry).map_err(|e| LedgerError::Io(e.to_string()))?);
        line.push('\n');
        f.write_all(line.as_bytes()).map_err(io)?;
        f.sync_data().map_err(io)
    }

    /// Every parseable entry (corrupt or partial lines are skipped).
    pub fn read_all(&self) -> Result<Vec<LedgerEntry>, LedgerError> {
        let f = match File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io(e)),
        };
        let mut out = Vec::new();
        for line in BufReader::new(f).lines() {
            let line = line.map_err(io)?;
            if let Ok(e) = serde_json::from_str::<LedgerEntry>(&line) {
                out.push(e);
            }
        }
        Ok(out)
    }

    pub fn summary(&self, since: Option<UnixMillis>) -> Result<LedgerSummary, LedgerError> {
        Ok(summarize(&self.read_all()?, since))
    }
}

fn needs_newline(f: &mut File) -> std::io::Result<bool> {
    let len = f.metadata()?.len();
    if len == 0 {
        return Ok(false);
    }
    f.seek(SeekFrom::Start(len - 1))?;
    let mut last = [0u8; 1];
    f.read_exact(&mut last)?;
    Ok(last[0] != b'\n')
}

/// Groups entries at or after `since` by (provider, model), sorted by that key.
pub fn summarize(entries: &[LedgerEntry], since: Option<UnixMillis>) -> LedgerSummary {
    let mut groups: BTreeMap<(&str, &str), (u32, TokenUsage)> = BTreeMap::new();
    let mut total = TokenUsage::default();
    for e in entries.iter().filter(|e| since.is_none_or(|s| e.at >= s)) {
        let g = groups
            .entry((e.provider.as_str(), e.model.as_str()))
            .or_default();
        g.0 = g.0.saturating_add(1);
        g.1.add(&e.usage);
        total.add(&e.usage);
    }
    let rows = groups
        .into_iter()
        .map(|((provider, model), (requests, usage))| LedgerRow {
            provider: provider.to_owned(),
            model: model.to_owned(),
            requests,
            usage,
            cache_hit_ratio: usage.cache_hit_ratio() as f32,
        })
        .collect();
    LedgerSummary { rows, total, since }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(
        at: UnixMillis,
        provider: &str,
        model: &str,
        input: u64,
        read: u64,
        cost: u64,
    ) -> LedgerEntry {
        LedgerEntry {
            at,
            session: "s-1".parse().expect("id"),
            provider: provider.into(),
            model: model.into(),
            usage: TokenUsage {
                input,
                output: 10,
                cache_read: read,
                cache_write: 0,
                cost_micro_usd: cost,
            },
        }
    }

    #[test]
    fn append_read_and_summary() {
        let dir = tempfile::tempdir().expect("tmp");
        let l = Ledger::new(dir.path());
        assert!(l.read_all().expect("read").is_empty());
        assert_eq!(l.summary(None).expect("sum").rows, vec![]);
        l.append(&entry(100, "anthropic", "claude-opus-5-5", 100, 300, 50))
            .expect("append");
        l.append(&entry(200, "anthropic", "claude-opus-5-5", 100, 100, 70))
            .expect("append");
        l.append(&entry(300, "openai", "gpt-5", 10, 0, 0))
            .expect("append");
        assert!(l.path().ends_with("ledger.jsonl"));
        let s = l.summary(None).expect("sum");
        assert_eq!(s.rows.len(), 2);
        assert_eq!(
            (s.rows[0].provider.as_str(), s.rows[0].requests),
            ("anthropic", 2)
        );
        assert_eq!(s.rows[0].usage.cost_micro_usd, 120);
        assert!((s.rows[0].cache_hit_ratio - 0.6667).abs() < 1e-3);
        assert_eq!(s.total.input, 210);
        let s = l.summary(Some(200)).expect("sum");
        assert_eq!(
            (s.rows[0].requests, s.total.input, s.since),
            (1, 110, Some(200))
        );
    }

    #[test]
    fn tolerates_partial_last_line_and_repairs_on_append() {
        let dir = tempfile::tempdir().expect("tmp");
        let l = Ledger::new(dir.path());
        l.append(&entry(1, "gemini", "gemini-2.5-pro", 5, 0, 0))
            .expect("append");
        let mut f = OpenOptions::new()
            .append(true)
            .open(l.path())
            .expect("open");
        f.write_all(b"{\"at\":2,\"sess").expect("write");
        drop(f);
        assert_eq!(l.read_all().expect("read").len(), 1);
        l.append(&entry(3, "gemini", "gemini-2.5-pro", 7, 0, 0))
            .expect("append");
        let all = l.read_all().expect("read");
        assert_eq!(all.iter().map(|e| e.at).collect::<Vec<_>>(), vec![1, 3]);
        let text = std::fs::read_to_string(l.path()).expect("read");
        assert!(text.ends_with("}\n") && text.lines().count() == 3);
    }

    #[test]
    fn entry_json_shape() {
        let j = serde_json::to_value(entry(1, "openai", "gpt-5", 1, 0, 0)).expect("ser");
        assert_eq!(j["session"], "s-1");
        assert_eq!(j["usage"]["cacheRead"], 0);
        assert_eq!(summarize(&[], None).total, TokenUsage::default());
        assert!(
            Ledger::at(PathBuf::from("x.jsonl"))
                .path()
                .ends_with("x.jsonl")
        );
    }
}
