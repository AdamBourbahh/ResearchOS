//! Phase 8 filing DTOs: any-file manager, previews, tags, global Inbox.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{UnixMillis, WorkspaceId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum FileKind {
    Folder,
    Note,
    Pdf,
    Image,
    /// docx/pptx/xlsx/odt/ods/odp.
    Office,
    Text,
    Code,
    Csv,
    Bib,
    Archive,
    Audio,
    Video,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileEntry {
    /// Workspace-relative, `/`-separated.
    pub path: String,
    pub name: String,
    pub kind: FileKind,
    #[ts(type = "number")]
    pub size: u64,
    #[ts(type = "number")]
    pub modified: UnixMillis,
    pub tags: Vec<String>,
    /// Folder entries: number of direct children.
    pub children: Option<u32>,
}

/// Directory listing. `folder` = `None` lists the workspace root.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct FileListQuery {
    pub folder: Option<String>,
    /// Filter by tag (any of).
    pub tags: Vec<String>,
    pub kinds: Vec<FileKind>,
    /// Include dot-folders (never `.researchos`).
    pub show_hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum FilePreview {
    /// Plain text / code / Markdown / extracted office text (capped).
    Text {
        text: String,
        truncated: bool,
        language: Option<String>,
    },
    /// Image served by the workspace file protocol (`wsfile`); TIFF is transcoded to PNG.
    Image {
        path: String,
        width: Option<u32>,
        height: Option<u32>,
    },
    /// Audio or video streamed by the workspace file protocol (HTTP ranges).
    Media {
        path: String,
        mime: String,
        video: bool,
    },
    /// Entries of a zip / tar / tar.gz archive (first `ARCHIVE_PREVIEW_ENTRIES`).
    Archive {
        entries: Vec<ArchiveEntry>,
        /// Number of entries in the archive.
        total: u32,
    },
    /// Hex dump of the first bytes of a binary file nothing else can show.
    Hex {
        text: String,
        truncated: bool,
    },
    /// Open in the existing PDF reader by path.
    Pdf {
        path: String,
        pages: Option<u32>,
    },
    /// Open in the existing CSV sheet view by path.
    Csv {
        path: String,
    },
    TooLarge {
        /// File size in KiB (saturating).
        kilobytes: u32,
    },
    Unsupported {
        kind: FileKind,
    },
}

/// Archive previews list at most this many entries.
pub const ARCHIVE_PREVIEW_ENTRIES: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ArchiveEntry {
    /// Path inside the archive, `/`-separated.
    pub name: String,
    /// Uncompressed size in bytes.
    #[ts(type = "number")]
    pub size: u64,
    pub directory: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum FileOp {
    Move {
        paths: Vec<String>,
        /// Destination folder (workspace-relative).
        target: String,
    },
    Copy {
        paths: Vec<String>,
        /// Destination folder (workspace-relative).
        target: String,
    },
    Rename {
        path: String,
        name: String,
    },
    /// To the OS Recycle Bin / Trash (never permanent delete).
    Trash {
        paths: Vec<String>,
    },
    NewFolder {
        parent: Option<String>,
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileOpResult {
    /// New paths of moved/copied/renamed/created entries (same order as input).
    pub paths: Vec<String>,
    /// Notes whose links were rewritten because of a move/rename.
    pub relinked: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TagCount {
    pub tag: String,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DuplicateGroup {
    pub hash: String,
    #[ts(type = "number")]
    pub size: u64,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum InboxSource {
    File,
    Link,
    Text,
}

/// Something dropped into the global Inbox workspace, awaiting filing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InboxItem {
    /// Path inside the Inbox workspace.
    pub path: String,
    pub name: String,
    pub kind: FileKind,
    pub source: InboxSource,
    #[ts(type = "number")]
    pub added: UnixMillis,
    pub tags: Vec<String>,
    /// Link URL or first line of text.
    pub summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum InboxCapture {
    /// Absolute paths from an OS drag-drop; files are COPIED into the Inbox.
    Files {
        paths: Vec<String>,
    },
    /// Saved as a Markdown link note (no network fetch).
    Link {
        url: String,
        title: Option<String>,
    },
    Text {
        text: String,
    },
}

/// Move an Inbox item into a workspace folder with tags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileTo {
    pub item: String,
    pub workspace: WorkspaceId,
    pub folder: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Optional new file name.
    #[serde(default)]
    pub name: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tagged_shapes() {
        let op: FileOp = serde_json::from_str(r#"{"type":"trash","paths":["a.pdf"]}"#).expect("de");
        assert_eq!(
            op,
            FileOp::Trash {
                paths: vec!["a.pdf".into()]
            }
        );
        let c: InboxCapture =
            serde_json::from_str(r#"{"type":"link","url":"https://x.org","title":null}"#)
                .expect("de");
        assert!(matches!(c, InboxCapture::Link { .. }));
        let q: FileListQuery = serde_json::from_str("{}").expect("de");
        assert_eq!(q.folder, None);
    }
}
