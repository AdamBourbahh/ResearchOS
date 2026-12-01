//! Workspace study queues, review history, concept mastery and exports.

mod concepts;
#[cfg(feature = "capsule")]
mod export;
mod reviews;

#[cfg(feature = "capsule")]
pub use export::DenyFn;

use core_domain::{IpcError, IpcErrorCode, StudyCard};
use core_storage::Index;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

type Result<T> = std::result::Result<T, IpcError>;

#[derive(Debug)]
pub struct Learning {
    root: PathBuf,
    index: Arc<Index>,
    closed: AtomicBool,
}

impl Learning {
    pub fn new(root: PathBuf, index: Arc<Index>) -> Self {
        Self {
            root,
            index,
            closed: AtomicBool::new(false),
        }
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    fn check_open(&self) -> Result<()> {
        if self.closed.load(Ordering::Acquire) {
            return Err(IpcError::new(IpcErrorCode::Cancelled, "Workspace closed"));
        }
        Ok(())
    }
}

fn io_error(error: impl std::fmt::Display) -> IpcError {
    IpcError::new(IpcErrorCode::Io, error.to_string())
}

fn invalid(message: impl Into<String>) -> IpcError {
    IpcError::new(IpcErrorCode::InvalidInput, message)
}

fn checked_existing(root: &Path, path: &Path) -> Result<Option<PathBuf>> {
    match (|| {
        let canonical = path.canonicalize()?;
        let root = root.canonicalize()?;
        if !canonical.starts_with(root) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Path leaves the workspace",
            ));
        }
        Ok(canonical)
    })() {
        Ok(path) => Ok(Some(path)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error(e)),
    }
}

fn revision(card: &StudyCard) -> String {
    let mut hash = blake3::Hasher::new();
    for field in [card.kind.as_str(), &card.front, &card.back] {
        hash.update(&(field.len() as u64).to_le_bytes());
        hash.update(field.as_bytes());
    }
    hash.finalize().to_hex().to_string()
}
