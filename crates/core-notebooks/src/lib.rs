//! ALL-IN-ONE executable Jupyter notebooks.
//!
//! * [`nbformat`]: lossless `.ipynb` editing (unknown metadata kept, nbformat formatting).
//! * [`kernel`]: one kernel per notebook; [`jupyter`] speaks the Jupyter wire protocol to
//!   `ipykernel` (no Jupyter server), [`bridge`] is the bundled stdio worker used when the
//!   environment lacks `ipykernel`.
//! * [`envs`]: workspace venvs, conda envs, kernelspecs and system Python.

pub mod bridge;
pub mod envs;
pub mod jupyter;
pub mod kernel;
pub mod nbformat;

use std::io::Write as _;
use std::path::Path;

use core_domain::{IpcError, IpcErrorCode, NbCell, NbDoc, UnixMillis};

pub use kernel::{Execution, Kernels, Sink};
pub use nbformat::Notebook;

#[derive(Debug, thiserror::Error)]
pub enum NotebookError {
    #[error("invalid notebook: {0}")]
    Parse(String),
    #[error("{0}")]
    Invalid(String),
    #[error("the notebook changed on disk since it was opened")]
    Conflict,
    #[error("kernel: {0}")]
    Kernel(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, NotebookError>;

impl From<NotebookError> for IpcError {
    fn from(e: NotebookError) -> Self {
        let code = match &e {
            NotebookError::Parse(_) => IpcErrorCode::Parse,
            NotebookError::Invalid(_) => IpcErrorCode::InvalidInput,
            NotebookError::Conflict => IpcErrorCode::Conflict,
            NotebookError::Kernel(_) => IpcErrorCode::Internal,
            NotebookError::Io(io) if io.kind() == std::io::ErrorKind::NotFound => {
                IpcErrorCode::NotFound
            }
            NotebookError::Io(_) => IpcErrorCode::Io,
        };
        IpcError::new(code, e.to_string())
    }
}

fn mtime_ms(path: &Path) -> Result<UnixMillis> {
    Ok(std::fs::metadata(path)?
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX)))
}

/// Open workspace notebook `rel` (an empty notebook is created when the file is empty).
pub fn open(root: &Path, rel: &str) -> Result<NbDoc> {
    let path = root.join(rel);
    let nb = if std::fs::metadata(&path)?.len() == 0 {
        Notebook::empty()
    } else {
        Notebook::read(&path)?
    };
    Ok(NbDoc {
        path: rel.to_owned(),
        language: nb.language(),
        cells: nb.cells_view(),
        mtime: mtime_ms(&path)?,
    })
}

/// Write `cells` into notebook `rel` atomically and return its new mtime. With `base_mtime`
/// set, a file that changed on disk since is not overwritten.
pub fn save(
    root: &Path,
    rel: &str,
    cells: &[NbCell],
    base_mtime: Option<UnixMillis>,
) -> Result<UnixMillis> {
    let path = root.join(rel);
    let current = mtime_ms(&path)?;
    if base_mtime.is_some_and(|base| base != current) {
        return Err(NotebookError::Conflict);
    }
    let mut nb = if std::fs::metadata(&path)?.len() == 0 {
        Notebook::empty()
    } else {
        Notebook::read(&path)?
    };
    nb.set_cells(cells)?;
    let text = nb.to_text()?;
    let dir = path.parent().unwrap_or(root);
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(&path).map_err(|e| e.error)?;
    mtime_ms(&path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_domain::NbCellType;

    #[test]
    fn save_round_trips_and_detects_conflicts() {
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::write(dir.path().join("a.ipynb"), "").expect("empty file");
        let doc = open(dir.path(), "a.ipynb").expect("open empty");
        assert!(doc.cells.is_empty());
        assert_eq!(doc.language.as_deref(), Some("python"));
        let cell = NbCell {
            id: "c1".into(),
            cell_type: NbCellType::Code,
            source: "1 + 1".into(),
            execution_count: Some(1),
            outputs: vec![
                serde_json::json!({"output_type": "execute_result", "execution_count": 1, "data": {"text/plain": "2"}, "metadata": {}}),
            ],
        };
        let mtime = save(dir.path(), "a.ipynb", std::slice::from_ref(&cell), None).expect("save");
        let back = open(dir.path(), "a.ipynb").expect("reopen");
        assert_eq!(back.cells, vec![cell.clone()]);
        assert_eq!(back.mtime, mtime);
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(
            dir.path().join("a.ipynb"),
            Notebook::empty().to_text().expect("text"),
        )
        .expect("external edit");
        assert!(matches!(
            save(dir.path(), "a.ipynb", &[cell], Some(mtime)),
            Err(NotebookError::Conflict)
        ));
    }
}
