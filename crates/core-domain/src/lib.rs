//! ALL-IN-ONE (codename ResearchOS) domain types.
//!
//! Pure data + invariants, no I/O. Every type crossing the IPC boundary derives `ts_rs::TS`
//! and is exported to `apps/desktop/src/bindings/` by `cargo test -p core-domain`
//! (export dir set in `.cargo/config.toml`).

pub mod agent;
pub mod agent_hub;
pub mod data;
pub mod error;
pub mod experiment;
pub mod files;
pub mod hypothesis;
pub mod ids;
pub mod lab;
pub mod learning;
pub mod library;
pub mod links;
mod note_files;
pub mod notebooklm;
pub mod notebooks;
pub use note_files::{NoteFileOperation, NoteFileResult};
pub mod literature;
pub mod paper;
pub mod planner;
pub mod refs;
pub mod search;
pub mod sota;
pub mod workspace;

pub use agent::{ContextChip, TokenUsage};
pub use agent_hub::{
    AgentEvent, AssistantMode, AssistantRequest, AssistantStatus, AssistantTurn, ChatMessage,
    ChatRole, CitationTarget, CliEvent, CliMode, CliSpawn, CliTemplate, McpStatus, McpToolInfo,
    StopReason,
};
pub use error::{DomainError, IpcError, IpcErrorCode};
pub use experiment::{ExperimentRun, HardwareInfo, LogFormat, MetricInfo, ParamValue, RunStatus};
pub use hypothesis::{Hypothesis, HypothesisStatus, Variable, VariableRole};
pub use ids::{CiteKey, HypothesisId, NoteId, RunId, SessionId, WorkspaceId};
pub use lab::{BandMode, RunDiff, RunDifference, RunPage, RunQuery, SeriesRequest};
pub use learning::*;
pub use library::{DEFAULT_LIBRARY_DIR, LibraryInfo, SyncConflict, SyncTool};
pub use links::{
    Backlink, CompletionItem, CompletionKind, CompletionQuery, GraphData, GraphEdge, GraphNode,
    GraphNodeKind, GraphScope, LinkKind, NoteCreate, NoteRef, NoteSaved, NoteWrite,
    UnlinkedMention,
};
pub use literature::*;
pub use notebooklm::{
    ARTIFACTS_DIR, AgentKind, NOTEBOOKLM_BINDING_PATH, NlmAnswer, NlmCitation, NlmHealth,
    NlmNotebook, NlmQuery, NlmSource, NlmUsage, NlmUsageWindow, NotebookBinding, SourceSyncState,
    SourceSyncStatus, StudioArtifact, StudioKind, SyncFailure, SyncReport, SyncedSource,
};
pub use notebooks::{
    KernelBackend, KernelEvent, KernelInfo, KernelState, NbCell, NbCellType, NbDoc, PythonEnv,
    PythonEnvKind,
};
pub use paper::{Author, Highlight, Paper, Rect};
pub use refs::EntityRef;
pub use search::{
    CommandEntry, IndexEvent, IndexStats, NoteContent, NoteSummary, SearchHit, SearchKind,
    SearchQuery, SearchScope,
};
pub use sota::{CellValue, SotaColumn, SotaColumnType, SotaMatrix, SotaRow};
pub use workspace::{
    AgentRules, WORKSPACE_CONFIG_PATH, Workspace, WorkspaceConfig, WorkspaceKind, WorkspaceSummary,
};

/// Milliseconds since the Unix epoch (UTC). Exported to TS as `number` (safe below 2^53).
pub type UnixMillis = i64;

/// Version of the SQLite cache schema in `schema/schema.sql` (`PRAGMA user_version`).
/// A mismatch on open means: drop the cache and rebuild from files.
pub const SCHEMA_VERSION: u32 = 9;

pub use files::{
    ARCHIVE_PREVIEW_ENTRIES, ArchiveEntry, DuplicateGroup, FileEntry, FileKind, FileListQuery,
    FileOp, FileOpResult, FilePreview, FileTo, InboxCapture, InboxItem, InboxSource,
    NOTEBOOK_MAX_CELLS, NotebookCell, NotebookCellKind, NotebookOutput, TagCount,
};
pub use planner::{
    BlockKind, BlockOccurrence, ChecklistItem, Component, DayMinutes, FocusSession, FocusStats,
    Grade, GradeSummary, ImportReport, NeededGrade, NeededStatus, NotifySettings, PlannerTask,
    QuickTask, SUBJECT_GROUP_DEPTH, ScheduleBlock, Subject, SubjectCatalog, SubjectGroup,
    TaskBucket, TaskGroup, TaskKind, TaskPriority, TaskQuery, TaskStatus, TaskUpsert, TodayView,
};
