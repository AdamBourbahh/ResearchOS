//! Domain errors and the serialisable error shape returned by every Tauri command.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Validation errors raised by domain constructors.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DomainError {
    #[error("invalid {kind} id: {value:?}")]
    InvalidId { kind: &'static str, value: String },
    #[error("unknown {kind}: {value:?}")]
    UnknownVariant { kind: &'static str, value: String },
    #[error("SOTA matrix {matrix:?}: {reason}")]
    InvalidSota { matrix: String, reason: String },
}

/// Stable machine-readable error category for the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum IpcErrorCode {
    InvalidInput,
    NotFound,
    Conflict,
    Io,
    Parse,
    Storage,
    Network,
    Cancelled,
    Internal,
    /// An external service's saved login expired (e.g. the Gemini Notebook `nlm` login).
    AuthExpired,
}

/// The only error type a `#[tauri::command]` may return.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[error("{code:?}: {message}")]
pub struct IpcError {
    pub code: IpcErrorCode,
    pub message: String,
}

impl IpcError {
    pub fn new(code: IpcErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl From<DomainError> for IpcError {
    fn from(e: DomainError) -> Self {
        Self::new(IpcErrorCode::InvalidInput, e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_error_maps_to_invalid_input() {
        let e: IpcError = DomainError::InvalidId {
            kind: "run",
            value: "a b".into(),
        }
        .into();
        assert_eq!(e.code, IpcErrorCode::InvalidInput);
        assert!(e.message.contains("invalid run id"));
        let json = serde_json::to_string(&e).expect("ser");
        assert_eq!(
            json,
            r#"{"code":"invalidInput","message":"invalid run id: \"a b\""}"#
        );
    }
}
