//! Shared application state: workspace registry, the open workspace and the event sink.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use core_domain::{CommandEntry, IndexEvent, IpcError, IpcErrorCode, Workspace};
use core_storage::{Index, Registry, WorkspaceWatcher};
use parking_lot::{Mutex, RwLock};
use tauri::ipc::Channel;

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

/// The currently open workspace with its index and file watcher.
pub struct Active {
    pub workspace: Workspace,
    pub index: Arc<Index>,
    pub lab: Arc<core_lab::Lab>,
    pub literature: Arc<core_storage::literature::Literature>,
    pub scanning: Arc<AtomicBool>,
    _watcher: WorkspaceWatcher,
    _lab_watcher: core_lab::LabWatcher,
}

impl Drop for Active {
    fn drop(&mut self) {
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

impl Active {
    /// Opens the index, starts the watcher and kicks off a background full scan.
    /// Blocking: call from `spawn_blocking`.
    pub fn start(
        workspace: Workspace,
        commands: Vec<CommandEntry>,
        sink: EventSink,
    ) -> Result<Self, IpcError> {
        let root = Path::new(&workspace.root).to_path_buf();
        let index = Arc::new(Index::open(&root)?);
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
        let watcher_lit = Arc::clone(&literature);
        let watcher = WorkspaceWatcher::start(&root, Arc::clone(&index), move |e| {
            if let IndexEvent::Changed { paths, .. } = &e
                && paths.iter().any(|path| {
                    let lower = path.to_ascii_lowercase();
                    matches!(lower.as_str(), "library" | "sota")
                        || lower.starts_with("library/")
                        || lower.starts_with("sota/")
                        || lower.ends_with(".bib")
                        || lower.ends_with(".pdf")
                        || !lower.rsplit('/').next().unwrap_or("").contains('.')
                })
            {
                watcher_lit.request_scan();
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
            workspace,
            index,
            lab,
            literature,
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

#[derive(Debug)]
pub struct AppState {
    pub registry: Mutex<Registry>,
    pub active: RwLock<Option<Active>>,
    pub commands: Mutex<Vec<CommandEntry>>,
    pub sink: EventSink,
    /// Workspace opened from the command line at startup, still in progress.
    pub boot: Mutex<Option<std::thread::JoinHandle<()>>>,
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
    pub fn new(registry: Registry) -> Self {
        Self {
            registry: Mutex::new(registry),
            active: RwLock::new(None),
            commands: Mutex::new(Vec::new()),
            sink: EventSink::default(),
            boot: Mutex::new(None),
        }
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
    pub fn lab(&self) -> Result<Arc<core_lab::Lab>, IpcError> {
        self.active
            .read()
            .as_ref()
            .map(|a| Arc::clone(&a.lab))
            .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))
    }
    pub fn literature(&self) -> Result<Arc<core_storage::literature::Literature>, IpcError> {
        self.active
            .read()
            .as_ref()
            .map(|active| Arc::clone(&active.literature))
            .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let active = Active::start(ws, Vec::new(), state.sink.clone())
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
