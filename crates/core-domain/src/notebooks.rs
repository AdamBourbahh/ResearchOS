//! Executable Jupyter notebooks: the editable cells of an `.ipynb` (outputs kept as raw
//! nbformat JSON so nothing is lost), local Python environments and kernel events.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::UnixMillis;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum NbCellType {
    Markdown,
    Code,
    Raw,
}

/// One cell as the editor sees it. Metadata, attachments and unknown fields stay in the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NbCell {
    /// nbformat 4.5 cell id (assigned when the file had none).
    pub id: String,
    pub cell_type: NbCellType,
    pub source: String,
    pub execution_count: Option<u32>,
    /// nbformat output objects (`stream`, `display_data`, `execute_result`, `error`).
    #[ts(type = "Array<Record<string, unknown>>")]
    pub outputs: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NbDoc {
    /// Workspace-relative path.
    pub path: String,
    /// Kernel language from the notebook metadata (`python`...).
    pub language: Option<String>,
    pub cells: Vec<NbCell>,
    #[ts(type = "number")]
    pub mtime: UnixMillis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PythonEnvKind {
    /// `.venv` / `venv` inside the workspace (uv, virtualenv).
    Venv,
    Conda,
    /// A Jupyter kernelspec's Python.
    Kernelspec,
    /// Python on PATH.
    System,
}

/// A Python interpreter notebooks can run on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PythonEnv {
    /// Stable id: the interpreter's absolute path.
    pub id: String,
    pub label: String,
    pub kind: PythonEnvKind,
    /// `ipykernel` is importable: the Jupyter protocol backend can be used.
    pub has_ipykernel: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum KernelBackend {
    /// `ipykernel` over the Jupyter wire protocol (ZeroMQ).
    Jupyter,
    /// The bundled NDJSON stdio worker (no `ipykernel` needed).
    Bridge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KernelInfo {
    pub backend: KernelBackend,
    pub env: PythonEnv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum KernelState {
    Starting,
    Idle,
    Busy,
    Dead,
}

/// Streamed while a cell runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum KernelEvent {
    Status {
        state: KernelState,
    },
    /// An nbformat output object for `cell_id`.
    Output {
        cell_id: String,
        #[ts(type = "Record<string, unknown>")]
        output: Value,
    },
    /// `clear_output` (with `wait`, clear when the next output arrives).
    ClearOutput {
        cell_id: String,
        wait: bool,
    },
    /// The cell finished; `ok` is false after an error or interrupt.
    Done {
        cell_id: String,
        execution_count: Option<u32>,
        ok: bool,
    },
    /// The kernel process ended.
    Exited {
        message: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_tagged() {
        let e = KernelEvent::Done {
            cell_id: "c1".into(),
            execution_count: Some(3),
            ok: true,
        };
        assert_eq!(
            serde_json::to_string(&e).expect("ser"),
            r#"{"type":"done","cell_id":"c1","execution_count":3,"ok":true}"#
        );
    }
}
