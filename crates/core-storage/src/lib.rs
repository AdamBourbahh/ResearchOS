//! ResearchOS storage layer.
//!
//! Plain files in the workspace are the source of truth; the SQLite database under
//! `.researchos/cache/index.db` is a rebuildable cache (see `schema/schema.sql`).
//!
//! * [`workspace`]: create / open workspaces and stable workspace ids.
//! * [`registry`]: per-install JSON list of known workspaces.
//! * [`index`]: incremental Markdown indexer and command-palette search.
//! * [`watcher`]: debounced file watcher feeding the index.

mod bib;
pub mod cache;
pub mod error;
mod extract;
mod file_tags;
mod files;
mod graph;
pub mod inbox;
pub mod index;
mod knowledge;
pub mod lab;
pub mod library;
pub mod library_index;
#[cfg(feature = "pdf")]
pub mod literature;
mod note;
mod note_files;
mod note_views;
mod notebook;
pub mod pdf_notes;
pub mod planner;
pub mod raw;
pub mod registry;
mod search;
#[cfg(feature = "spreadsheet")]
pub mod sheets;
mod study;
pub mod watcher;
pub mod workspace;

pub use error::StorageError;
pub use inbox::Inbox;
pub use index::Index;
pub use notebook::preview as notebook_preview;
pub use registry::Registry;
pub use study::CardLocator;
pub use watcher::WorkspaceWatcher;
pub use workspace::{create_workspace, open_workspace, save_config, workspace_id_for};

use core_domain::UnixMillis;

/// Result alias used by every fallible function in this crate.
pub type Result<T> = std::result::Result<T, StorageError>;

/// Current wall-clock time in milliseconds since the Unix epoch.
pub fn now_ms() -> UnixMillis {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn now_ms_is_plausible() {
        // After 2020-01-01.
        assert!(super::now_ms() > 1_577_836_800_000);
    }
}
