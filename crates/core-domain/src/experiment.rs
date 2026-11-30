//! Experiment runs discovered under `experiments/` (CSV / JSONL / Parquet logs).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

use crate::{HypothesisId, RunId, UnixMillis};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LogFormat {
    Csv,
    Jsonl,
    Parquet,
}

impl LogFormat {
    /// Detects the format from a file extension (case-insensitive, without the dot).
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "csv" | "tsv" => Some(Self::Csv),
            "jsonl" | "ndjson" => Some(Self::Jsonl),
            "parquet" | "pq" => Some(Self::Parquet),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RunStatus {
    #[default]
    Running,
    Completed,
    Failed,
}

/// A hyper-parameter value as captured from the run's config.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum ParamValue {
    Bool(bool),
    Number(f64),
    Text(String),
}

/// Summary of one metric column; the series itself only crosses IPC as binary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MetricInfo {
    pub name: String,
    pub n_points: u32,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub last: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct HardwareInfo {
    pub host: Option<String>,
    pub cpu: Option<String>,
    pub gpus: Vec<String>,
    pub ram_mb: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExperimentRun {
    pub id: RunId,
    pub name: String,
    /// Workspace-relative path of the log file.
    pub source_path: String,
    pub format: LogFormat,
    #[serde(default)]
    pub status: RunStatus,
    #[serde(default)]
    pub hyperparams: BTreeMap<String, ParamValue>,
    #[serde(default)]
    pub metrics: Vec<MetricInfo>,
    #[serde(default)]
    pub hardware: Option<HardwareInfo>,
    #[serde(default)]
    pub git_sha: Option<String>,
    #[serde(default)]
    pub hypothesis: Option<HypothesisId>,
    #[ts(type = "number")]
    pub started_at: UnixMillis,
    #[serde(default)]
    #[ts(type = "number | null")]
    pub ended_at: Option<UnixMillis>,
}

impl ExperimentRun {
    pub fn metric(&self, name: &str) -> Option<&MetricInfo> {
        self.metrics.iter().find(|m| m.name == name)
    }

    /// Wall-clock duration in ms, if the run has ended.
    pub fn duration_ms(&self) -> Option<i64> {
        self.ended_at.map(|e| e - self.started_at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_from_extension() {
        assert_eq!(LogFormat::from_extension("CSV"), Some(LogFormat::Csv));
        assert_eq!(LogFormat::from_extension("ndjson"), Some(LogFormat::Jsonl));
        assert_eq!(
            LogFormat::from_extension("parquet"),
            Some(LogFormat::Parquet)
        );
        assert_eq!(LogFormat::from_extension("txt"), None);
    }

    #[test]
    fn untagged_params_and_round_trip() {
        let run: ExperimentRun = serde_json::from_str(
            r#"{
              "id":"vit-b16-lr3e-4","name":"ViT-B/16","sourcePath":"experiments/vit/log.jsonl",
              "format":"jsonl","status":"completed",
              "hyperparams":{"lr":0.0003,"amp":true,"optim":"adamw"},
              "metrics":[{"name":"val_loss","nPoints":1000000,"min":1.9,"max":7.2,"last":1.95}],
              "gitSha":"a1b2c3d","startedAt":1000,"endedAt":61000
            }"#,
        )
        .expect("de");
        assert_eq!(run.hyperparams["lr"], ParamValue::Number(0.0003));
        assert_eq!(run.hyperparams["amp"], ParamValue::Bool(true));
        assert_eq!(run.hyperparams["optim"], ParamValue::Text("adamw".into()));
        assert_eq!(run.metric("val_loss").map(|m| m.n_points), Some(1_000_000));
        assert_eq!(run.duration_ms(), Some(60_000));
        let back: ExperimentRun =
            serde_json::from_str(&serde_json::to_string(&run).expect("ser")).expect("de");
        assert_eq!(back, run);
    }
}
