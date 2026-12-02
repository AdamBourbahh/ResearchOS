//! Shared application state: workspace registry, the open workspace and the event sink.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use core_domain::{CommandEntry, IndexEvent, IpcError, IpcErrorCode, SessionId, Workspace};
use core_storage::{Index, Registry, WorkspaceWatcher};
use parking_lot::{Mutex, RwLock};
use tauri::ipc::Channel;
use tokio_util::sync::CancellationToken;

/// Latest UI subscriber for indexer events (replaced on every `workspace_events` call).
#[derive(Clone, Default)]
pub struct EventSink(Arc<Mutex<Option<Channel<IndexEvent>>>>);

impl std::fmt::Debug for EventSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventSink")
            .field("subscribed", &self.0.lock().is_some())
            .finish()
    }
}

impl EventSink {
    pub fn emit(&self, event: IndexEvent) {
        if let Some(ch) = self.0.lock().as_ref() {
            // A closed WebView just drops the message; nothing to recover.
            let _ = ch.send(event);
        }
    }

    pub fn set(&self, ch: Channel<IndexEvent>) {
        *self.0.lock() = Some(ch);
    }
}

/// Keeps `.researchos/agent_context` current for one workspace on a background thread:
/// a full rebuild when the workspace opens, then the files the watcher reports. The thread
/// ends when the workspace closes (the sender is dropped).
#[derive(Debug)]
pub struct ContextWorker {
    tx: std::sync::mpsc::Sender<Vec<String>>,
}

impl ContextWorker {
    pub fn start(root: &Path) -> Result<Self, IpcError> {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<String>>();
        let ctx = core_notebooklm::AgentContext::new(root);
        std::thread::Builder::new()
            .name("ros-agent-context".into())
            .spawn(move || {
                if let Err(e) = ctx.rebuild() {
                    eprintln!("[agent-context] rebuild failed: {e}");
                }
                while let Ok(mut batch) = rx.recv() {
                    while let Ok(more) = rx.try_recv() {
                        batch.extend(more);
                    }
                    batch.sort_unstable();
                    batch.dedup();
                    if let Err(e) = ctx.refresh(&batch) {
                        eprintln!("[agent-context] refresh failed: {e}");
                    }
                }
            })
            .map_err(|e| IpcError::new(IpcErrorCode::Internal, format!("agent context: {e}")))?;
        Ok(Self { tx })
    }

    pub fn changed(&self, paths: Vec<String>) {
        // A closed worker only means the workspace is closing.
        let _ = self.tx.send(paths);
    }
}

/// The currently open workspace with its index, lab, literature, agent hub and watchers.
pub struct Active {
    pub workspace: Workspace,
    pub index: Arc<Index>,
    pub lab: Arc<core_lab::Lab>,
    pub literature: Arc<core_storage::literature::Literature>,
    pub learning: Arc<core_learning::Learning>,
    pub sheets: Arc<core_storage::sheets::Sheets>,
    pub agents: Arc<core_agents::AgentHub>,
    pub cli: Arc<core_agents::cli::CliProcesses>,
    pub cancels: Arc<Mutex<HashMap<SessionId, (u64, CancellationToken)>>>,
    pub scanning: Arc<AtomicBool>,
    _watcher: WorkspaceWatcher,
    _lab_watcher: core_lab::LabWatcher,
}

impl Drop for Active {
    fn drop(&mut self) {
        self.sheets.close();
        self.learning.close();
        for (_, (_, token)) in self.cancels.lock().drain() {
            token.cancel();
        }
        self.cli.kill_all();
        self.literature.close();
    }
}

impl std::fmt::Debug for Active {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Active")
            .field("workspace", &self.workspace.id)
            .field("scanning", &self.scanning.load(Ordering::Relaxed))
            .finish()
    }
}

/// Command-line switch that unlocks the `RESEARCHOS_*` test overrides in release builds.
pub const TEST_HARNESS_FLAG: &str = "--test-harness";

/// Test overrides (provider base URLs, in-memory keystore, MCP binary, app data dir) are
/// allowed in debug builds, or when the exe was started with `--test-harness`. A plain
/// environment variable alone must never redirect a release build: a poisoned environment
/// could otherwise point API calls (and keys) at an attacker's server or launch a planted
/// MCP binary.
fn harness_allowed(debug_build: bool, mut args: impl Iterator<Item = OsString>) -> bool {
    debug_build || args.any(|a| a == TEST_HARNESS_FLAG)
}

pub fn test_harness() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| harness_allowed(cfg!(debug_assertions), std::env::args_os().skip(1)))
}

/// Reads a test-override variable; `None` unless [`test_harness`] is on.
pub fn harness_env(name: &str) -> Option<OsString> {
    test_harness().then(|| std::env::var_os(name)).flatten()
}

/// The workspace folder passed on the command line (first argument that is not a flag).
pub fn workspace_arg(mut args: impl Iterator<Item = OsString>) -> Option<OsString> {
    args.find(|a| !a.to_string_lossy().starts_with("--"))
}

fn env_url(name: &str) -> Option<String> {
    harness_env(name)
        .and_then(|s| s.into_string().ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn base_urls_from_env() -> core_agents::BaseUrls {
    core_agents::BaseUrls {
        anthropic: env_url("RESEARCHOS_ANTHROPIC_BASE_URL"),
        openai: env_url("RESEARCHOS_OPENAI_BASE_URL"),
        deepseek: env_url("RESEARCHOS_DEEPSEEK_BASE_URL"),
        gemini: env_url("RESEARCHOS_GEMINI_BASE_URL"),
    }
}

impl Active {
    /// Opens the index, starts the watcher and kicks off a background full scan.
    /// Blocking: call from `spawn_blocking`.
    pub fn start(
        workspace: Workspace,
        commands: Vec<CommandEntry>,
        sink: EventSink,
        keystore: Arc<dyn core_agents::SecretStore>,
        app_data_dir: PathBuf,
    ) -> Result<Self, IpcError> {
        let root = Path::new(&workspace.root).to_path_buf();
        let index = Arc::new(Index::open(&root)?);
        let learning = Arc::new(core_learning::Learning::new(
            root.clone(),
            Arc::clone(&index),
        ));
        index.set_commands(commands);
        let lab = Arc::new(core_lab::Lab::new(&root, Arc::clone(&index))?);
        let lab_sink = sink.clone();
        let lab_watcher = core_lab::LabWatcher::start(Arc::clone(&lab), move |e| lab_sink.emit(e))?;

        let watch_sink = sink.clone();
        let lit_sink = sink.clone();
        let literature =
            core_storage::literature::Literature::start(Arc::clone(&index), move |e| {
                lit_sink.emit(e)
            })?;

        let source = Arc::new(crate::agents::WorkspaceContextSource::new(
            &root,
            Arc::clone(&index),
            Arc::clone(&literature),
            workspace.config.agent_rules.clone(),
            workspace.id.clone(),
            crate::agents::mcp_permissions_path(&app_data_dir),
        ));
        let agents = Arc::new(
            core_agents::AgentHub::open(
                &root,
                workspace.id.clone(),
                workspace.config.agent_rules.clone(),
                keystore,
                source,
            )?
            .with_base_urls(base_urls_from_env()),
        );
        let cli = Arc::new(core_agents::cli::CliProcesses::new());
        let cancels = Arc::default();

        let watcher_lit = Arc::clone(&literature);
        let watcher_agents = Arc::clone(&agents);
        let watcher_root = root.clone();
        let context = ContextWorker::start(&root)?;
        let watcher = WorkspaceWatcher::start(&root, Arc::clone(&index), move |e| {
            if let IndexEvent::Changed { paths, .. } = &e {
                context.changed(paths.clone());
                if paths.iter().any(|path| {
                    let lower = path.to_ascii_lowercase();
                    matches!(lower.as_str(), "library" | "sota")
                        || lower.starts_with("library/")
                        || lower.starts_with("sota/")
                        || lower.ends_with(".bib")
                        || lower.ends_with(".pdf")
                        || !lower.rsplit('/').next().unwrap_or("").contains('.')
                }) {
                    watcher_lit.request_scan();
                }
                if paths.iter().any(|path| {
                    path.replace('\\', "/")
                        .eq_ignore_ascii_case(core_domain::WORKSPACE_CONFIG_PATH)
                }) && let Ok(cfg) = crate::agents::read_workspace_config(&watcher_root)
                {
                    watcher_agents.set_rules(cfg.agent_rules);
                }
            }
            watch_sink.emit(e);
        })?;

        let scanning = Arc::new(AtomicBool::new(true));
        let (scan_index, scan_flag) = (Arc::clone(&index), Arc::clone(&scanning));
        let scan_lab = Arc::clone(&lab);
        let scan_lit = Arc::clone(&literature);
        std::thread::Builder::new()
            .name("ros-full-scan".into())
            .spawn(move || {
                let started = std::time::Instant::now();
                sink.emit(IndexEvent::ScanStarted);
                let mut result = initial_scan(
                    || {
                        scan_index.full_scan(&mut |done, total| {
                            sink.emit(IndexEvent::ScanProgress { done, total })
                        })
                    },
                    || scan_lit.finish_initial_scan(),
                );
                match scan_lab.scan(&[], &mut |done, total| {
                    sink.emit(IndexEvent::ScanProgress { done, total })
                }) {
                    Ok(out) => {
                        if let Ok(stats) = result.as_mut() {
                            stats.indexed = stats.indexed.saturating_add(out.indexed);
                            stats.removed = stats.removed.saturating_add(out.removed);
                        }
                        for entity in out.changed {
                            sink.emit(IndexEvent::EntityChanged { entity });
                        }
                        for message in out.errors {
                            sink.emit(IndexEvent::Error { message });
                        }
                    }
                    Err(core_lab::LabError::Cancelled) => {}
                    Err(e) => sink.emit(IndexEvent::Error {
                        message: e.to_string(),
                    }),
                }
                scan_flag.store(false, Ordering::Release);
                if let Ok(stats) = result.as_mut() {
                    if let Ok(current) = scan_index.stats() {
                        stats.files = current.files;
                        stats.notes = current.notes;
                    }
                    stats.elapsed_ms =
                        u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
                }
                match result {
                    Ok(stats) => sink.emit(IndexEvent::ScanFinished { stats }),
                    Err(e) => sink.emit(IndexEvent::Error {
                        message: e.to_string(),
                    }),
                }
            })
            .map_err(|e| {
                IpcError::new(IpcErrorCode::Internal, format!("spawn scan thread: {e}"))
            })?;

        Ok(Self {
            sheets: Arc::new(core_storage::sheets::Sheets::new(root)),
            workspace,
            index,
            lab,
            literature,
            learning,
            agents,
            cli,
            cancels,
            scanning,
            _watcher: watcher,
            _lab_watcher: lab_watcher,
        })
    }
}

/// Run the initial full scan, then release literature reconciliation whatever the outcome:
/// a failed scan leaves a partial cache, but literature must not stay locked for the whole
/// session. The caller surfaces the error (`IndexEvent::Error`).
fn initial_scan<T, E>(scan: impl FnOnce() -> Result<T, E>, ready: impl FnOnce()) -> Result<T, E> {
    let result = scan();
    ready();
    result
}

fn default_keystore() -> Arc<dyn core_agents::SecretStore> {
    if cfg!(test) || harness_env("RESEARCHOS_IN_MEMORY_KEYSTORE").is_some() {
        Arc::new(core_agents::WithEnvFallback::new(
            core_agents::InMemoryStore::new(),
        ))
    } else {
        Arc::new(core_agents::WithEnvFallback::new(
            core_agents::KeyringStore::new(),
        ))
    }
}

pub struct AppState {
    pub app_data_dir: PathBuf,
    pub keystore: Arc<dyn core_agents::SecretStore>,
    pub registry: Mutex<Registry>,
    pub active: RwLock<Option<Active>>,
    pub commands: Mutex<Vec<CommandEntry>>,
    pub sink: EventSink,
    /// Workspace opened from the command line at startup, still in progress.
    pub boot: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Global Inbox workspace, created on first use (see files.rs).
    pub inbox: std::sync::OnceLock<Arc<core_storage::Inbox>>,
    /// Folder holding every workspace and the Inbox (see library.rs).
    pub library: RwLock<PathBuf>,
    /// Indexes of the workspaces that are not open (library search, links and graph).
    pub library_indexes: core_storage::library_index::LibraryIndexes,
    /// Gemini Notebook `nlm` processes and source hashes.
    pub notebooklm: crate::notebooklm::NotebookLmState,
}

impl AppState {
    /// Stop every child process the app still runs (called when the app exits).
    pub fn shutdown(&self) {
        self.notebooklm.children.kill_all();
        self.active.write().take();
    }
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("app_data_dir", &self.app_data_dir)
            .field("active", &self.active)
            .field("sink", &self.sink)
            .finish_non_exhaustive()
    }
}

impl AppState {
    // Both paths acquire active -> commands, atomically syncing registrations that
    // arrive while Active::start is opening a new workspace off the main thread.
    pub fn install_active(&self, active: Active) {
        let mut slot = self.active.write();
        active.index.set_commands(self.commands.lock().clone());
        *slot = Some(active);
    }
    pub fn register_commands(&self, commands: Vec<CommandEntry>) {
        let active = self.active.read();
        let mut registered = self.commands.lock();
        *registered = commands.clone();
        if let Some(a) = active.as_ref() {
            a.index.set_commands(commands);
        }
    }
    pub fn with_data_dir(registry: Registry, app_data_dir: PathBuf) -> Self {
        // Unit tests never touch the real home folder.
        let home = if cfg!(test) {
            Some(app_data_dir.clone())
        } else {
            std::env::home_dir()
        };
        let library = crate::library::load_root(&app_data_dir, home.as_deref());
        Self {
            library: RwLock::new(library),
            app_data_dir,
            keystore: default_keystore(),
            registry: Mutex::new(registry),
            active: RwLock::new(None),
            commands: Mutex::new(Vec::new()),
            sink: EventSink::default(),
            boot: Mutex::new(None),
            inbox: std::sync::OnceLock::new(),
            library_indexes: core_storage::library_index::LibraryIndexes::new(),
            notebooklm: crate::notebooklm::NotebookLmState::default(),
        }
    }
    #[cfg(test)]
    pub fn new(registry: Registry) -> Self {
        let dir = std::env::temp_dir().join(format!("researchos-test-{}", std::process::id()));
        Self::with_data_dir(registry, dir)
    }

    /// Blocks until the startup workspace open (if any) has finished. Blocking: call from
    /// `spawn_blocking`.
    pub fn wait_boot(&self) {
        let handle = self.boot.lock().take();
        if let Some(h) = handle {
            // A panicked boot thread just means no workspace is open.
            let _ = h.join();
        }
    }

    pub fn index(&self) -> Result<Arc<Index>, IpcError> {
        self.active
            .read()
            .as_ref()
            .map(|a| Arc::clone(&a.index))
            .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))
    }

    pub fn sheets(&self) -> Result<Arc<core_storage::sheets::Sheets>, IpcError> {
        self.active
            .read()
            .as_ref()
            .map(|active| Arc::clone(&active.sheets))
            .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))
    }
    pub fn lab(&self) -> Result<Arc<core_lab::Lab>, IpcError> {
        self.active
            .read()
            .as_ref()
            .map(|a| Arc::clone(&a.lab))
            .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))
    }
    pub fn learning(&self) -> Result<Arc<core_learning::Learning>, IpcError> {
        self.active
            .read()
            .as_ref()
            .map(|active| Arc::clone(&active.learning))
            .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))
    }
    pub fn literature(&self) -> Result<Arc<core_storage::literature::Literature>, IpcError> {
        self.active
            .read()
            .as_ref()
            .map(|active| Arc::clone(&active.literature))
            .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))
    }
    pub fn agents(&self) -> Result<Arc<core_agents::AgentHub>, IpcError> {
        self.active
            .read()
            .as_ref()
            .map(|active| Arc::clone(&active.agents))
            .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> impl Iterator<Item = OsString> {
        a.iter().map(OsString::from).collect::<Vec<_>>().into_iter()
    }

    #[test]
    fn test_overrides_need_debug_build_or_harness_flag() {
        assert!(!harness_allowed(false, args(&[])));
        assert!(!harness_allowed(false, args(&["C:/ws"])));
        assert!(!harness_allowed(false, args(&["--test"])));
        assert!(harness_allowed(false, args(&["--test-harness"])));
        assert!(harness_allowed(false, args(&["C:/ws", "--test-harness"])));
        assert!(harness_allowed(true, args(&[])));
    }

    #[test]
    fn workspace_argument_skips_flags() {
        assert_eq!(workspace_arg(args(&[])), None);
        assert_eq!(workspace_arg(args(&["--test-harness"])), None);
        assert_eq!(
            workspace_arg(args(&["--test-harness", "C:/ws"])),
            Some(OsString::from("C:/ws"))
        );
        assert_eq!(
            workspace_arg(args(&["C:/ws", "--test-harness"])),
            Some(OsString::from("C:/ws"))
        );
    }

    #[test]
    fn harness_env_reads_variables_in_debug_builds() {
        // Tests run as a debug build, where overrides are allowed.
        assert!(test_harness());
        assert_eq!(harness_env("RESEARCHOS_SURELY_UNSET_VARIABLE"), None);
    }

    #[test]
    fn failed_initial_scan_still_makes_literature_ready() {
        let dir = tempfile::tempdir().expect("temp");
        let index = Arc::new(Index::open(dir.path()).expect("index"));
        let lit = core_storage::literature::Literature::start(index, |_| {}).expect("literature");
        let result: Result<(), &str> =
            initial_scan(|| Err("disk I/O error"), || lit.finish_initial_scan());
        assert_eq!(result, Err("disk I/O error"));
        lit.sota_create("bench", "Bench", None)
            .expect("literature accepts edits after a failed scan");
        lit.close();
    }

    #[test]
    fn command_registration_during_workspace_open_is_retained() {
        let dir = tempfile::tempdir().expect("temp");
        let registry = Registry::load(&dir.path().join("registry.json")).expect("registry");
        let state = AppState::new(registry);
        let ws = core_storage::create_workspace(
            &dir.path().join("ws"),
            "Lab",
            core_domain::WorkspaceKind::Research,
        )
        .expect("workspace");
        let active = Active::start(
            ws,
            Vec::new(),
            state.sink.clone(),
            Arc::clone(&state.keystore),
            state.app_data_dir.clone(),
        )
        .expect("active with old registration snapshot");
        state.register_commands(vec![CommandEntry {
            id: "lab.runs".into(),
            title: "Open experiment ledger".into(),
            keywords: vec!["lab".into()],
            shortcut: None,
        }]);
        state.install_active(active);
        let hits = state
            .index()
            .expect("index")
            .search(&core_domain::SearchQuery {
                text: "Open experiment ledger".into(),
                limit: 10,
                kinds: vec![core_domain::SearchKind::Command],
            })
            .expect("search");
        assert_eq!(hits[0].ref_id, "lab.runs");
    }
}
