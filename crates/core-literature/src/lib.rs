//! Literature providers for user-initiated imports.
//!
//! Fixed-host, single-record clients for arXiv (Atom API + PDF download) and Crossref
//! (JSON works API). Responses are size-capped and decoded into [`core_domain::Paper`].
//! Blocking I/O: call from a blocking thread (`spawn_blocking`), never from async code.
mod provider;

pub use provider::{arxiv, doi, download_arxiv};

use core_domain::{DomainError, IpcError, IpcErrorCode};

/// Provider failure. Messages are user-facing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    /// Transport, HTTP status, rate limit or malformed provider response.
    #[error("{0}")]
    Network(String),
    /// The identifier or URL entered by the user is not acceptable.
    #[error("{0}")]
    InvalidInput(String),
    /// The provider has no record for the identifier.
    #[error("{0}")]
    NotFound(String),
    /// Local file I/O while saving a download.
    #[error("{0}")]
    Io(String),
}

impl From<DomainError> for ProviderError {
    fn from(err: DomainError) -> Self {
        Self::InvalidInput(err.to_string())
    }
}

impl From<ProviderError> for IpcError {
    fn from(err: ProviderError) -> Self {
        let code = match &err {
            ProviderError::Network(_) => IpcErrorCode::Network,
            ProviderError::InvalidInput(_) => IpcErrorCode::InvalidInput,
            ProviderError::NotFound(_) => IpcErrorCode::NotFound,
            ProviderError::Io(_) => IpcErrorCode::Io,
        };
        IpcError::new(code, err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_errors_map_to_ipc_codes_with_the_same_message() {
        for (err, code) in [
            (ProviderError::Network("n".into()), IpcErrorCode::Network),
            (
                ProviderError::InvalidInput("i".into()),
                IpcErrorCode::InvalidInput,
            ),
            (ProviderError::NotFound("f".into()), IpcErrorCode::NotFound),
            (ProviderError::Io("o".into()), IpcErrorCode::Io),
        ] {
            let message = err.to_string();
            let ipc = IpcError::from(err);
            assert_eq!(ipc.code, code);
            assert_eq!(ipc.message, message);
        }
        let domain = "a b"
            .parse::<core_domain::CiteKey>()
            .expect_err("invalid key");
        assert!(matches!(
            ProviderError::from(domain),
            ProviderError::InvalidInput(_)
        ));
    }
}
