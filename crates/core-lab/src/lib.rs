//! Experiment ingestion and numeric processing for ResearchOS.
mod binary;
#[cfg(feature = "parquet")]
pub mod convert;
mod export;
mod ingest;
mod lab;
mod series;
mod watcher;

pub use binary::{IPC_BINARY_VERSION, encode};
pub use export::{diff_runs, latex_table};
pub use ingest::{Column, Dataset, QUIESCENCE, ingest, ingest_at};
pub use lab::{Lab, ScanOutcome};
pub use series::{Series, bands, process, validate_request};
pub use watcher::LabWatcher;

#[derive(Debug, thiserror::Error)]
pub enum LabError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("ingestion cancelled")]
    Cancelled,
    #[error(transparent)]
    Storage(#[from] core_storage::StorageError),
}
pub type Result<T> = std::result::Result<T, LabError>;

impl From<LabError> for core_domain::IpcError {
    fn from(e: LabError) -> Self {
        use core_domain::{IpcError, IpcErrorCode};
        let code = match &e {
            LabError::Io(_) => IpcErrorCode::Io,
            LabError::Parse(_) => IpcErrorCode::Parse,
            LabError::Invalid(_) => IpcErrorCode::InvalidInput,
            LabError::Cancelled => IpcErrorCode::Cancelled,
            LabError::Storage(_) => {
                return match e {
                    LabError::Storage(e) => e.into(),
                    _ => unreachable!(),
                };
            }
        };
        IpcError::new(code, e.to_string())
    }
}
