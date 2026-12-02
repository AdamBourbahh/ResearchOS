//! The library folder: one directory holding every workspace and the Inbox, so a single
//! external sync tool (Syncthing, Nextcloud, Dropbox...) covers all of them.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::WorkspaceSummary;

/// Folder name of the default library, created in the user's home directory.
pub const DEFAULT_LIBRARY_DIR: &str = "ALL-IN-ONE";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryInfo {
    /// Absolute path of the library folder.
    pub root: String,
    /// Known workspaces whose folder is not inside the library (they do not sync).
    pub outside: Vec<WorkspaceSummary>,
}

/// Which sync tool left a conflict copy, judged by its file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SyncTool {
    Syncthing,
    /// Dropbox and Nextcloud both write `name (conflicted copy ...)`.
    DropboxOrNextcloud,
}

/// A conflict copy a sync tool created next to the file it could not merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncConflict {
    /// Absolute path of the conflict copy.
    pub path: String,
    /// Path relative to the library, `/`-separated (for display).
    pub relative: String,
    pub tool: SyncTool,
}
