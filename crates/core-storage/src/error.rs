//! Storage errors and their mapping to the IPC error shape.

use core_domain::{DomainError, IpcError, IpcErrorCode};

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("toml error: {0}")]
    Toml(String),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("invalid input: {0}")]
    Invalid(String),
}

impl From<toml::de::Error> for StorageError {
    fn from(e: toml::de::Error) -> Self {
        Self::Toml(e.to_string())
    }
}

impl From<toml::ser::Error> for StorageError {
    fn from(e: toml::ser::Error) -> Self {
        Self::Toml(e.to_string())
    }
}

impl From<DomainError> for StorageError {
    fn from(e: DomainError) -> Self {
        Self::Invalid(e.to_string())
    }
}

impl From<StorageError> for IpcError {
    fn from(e: StorageError) -> Self {
        let code = match &e {
            StorageError::Io(_) => IpcErrorCode::Io,
            StorageError::Sqlite(_) => IpcErrorCode::Storage,
            StorageError::Toml(_) | StorageError::Json(_) => IpcErrorCode::Parse,
            StorageError::NotFound(_) => IpcErrorCode::NotFound,
            StorageError::Conflict(_) => IpcErrorCode::Conflict,
            StorageError::Invalid(_) => IpcErrorCode::InvalidInput,
        };
        IpcError::new(code, e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_to_ipc_codes() {
        let cases = [
            (
                StorageError::Io(std::io::Error::other("x")),
                IpcErrorCode::Io,
            ),
            (
                StorageError::Sqlite(rusqlite::Error::InvalidQuery),
                IpcErrorCode::Storage,
            ),
            (StorageError::Toml("x".into()), IpcErrorCode::Parse),
            (
                StorageError::Json(serde_json::from_str::<u8>("x").expect_err("bad json")),
                IpcErrorCode::Parse,
            ),
            (StorageError::NotFound("x".into()), IpcErrorCode::NotFound),
            (StorageError::Conflict("x".into()), IpcErrorCode::Conflict),
            (
                StorageError::Invalid("x".into()),
                IpcErrorCode::InvalidInput,
            ),
        ];
        for (err, code) in cases {
            let ipc: IpcError = err.into();
            assert_eq!(ipc.code, code);
        }
    }
}
