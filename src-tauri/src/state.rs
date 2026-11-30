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
    pub scanning: Arc<AtomicBool>,
    _watcher: WorkspaceWatcher,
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

        let watch_sink = sink.clone();
        let watcher =
            WorkspaceWatcher::start(&root, Arc::clone(&index), move |e| watch_sink.emit(e))?;

        let scanning = Arc::new(AtomicBool::new(true));
        let (scan_index, scan_flag) = (Arc::clone(&index), Arc::clone(&scanning));
        std::thread::Builder::new()
            .name("ros-full-scan".into())
            .spawn(move || {
                sink.emit(IndexEvent::ScanStarted);
                let result = scan_index.full_scan(&mut |done, total| {
                    sink.emit(IndexEvent::ScanProgress { done, total })
                });
                scan_flag.store(false, Ordering::Release);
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
            scanning,
            _watcher: watcher,
        })
    }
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
}
