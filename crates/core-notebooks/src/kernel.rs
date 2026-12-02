//! Running kernels: one per open notebook, each on its own thread, killed when the handle is
//! dropped (notebook closed, workspace closed, app exiting).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use core_domain::{KernelEvent, KernelInfo, PythonEnv};
use parking_lot::Mutex;

use crate::{NotebookError, Result};

/// Receives the events of one cell execution.
pub type Sink = Arc<dyn Fn(KernelEvent) + Send + Sync>;

/// A queued cell run.
pub struct Execution {
    pub cell_id: String,
    pub code: String,
    pub sink: Sink,
}

impl std::fmt::Debug for Execution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Execution")
            .field("cell_id", &self.cell_id)
            .finish_non_exhaustive()
    }
}

/// Messages to a kernel's thread.
#[derive(Debug)]
pub enum Command {
    Execute(Execution),
    Interrupt,
    Shutdown,
}

pub(crate) type Commands = tokio::sync::mpsc::UnboundedReceiver<Command>;

/// A started kernel. Dropping it shuts the kernel down and waits for its thread.
#[derive(Debug)]
pub struct KernelHandle {
    pub info: KernelInfo,
    tx: tokio::sync::mpsc::UnboundedSender<Command>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl KernelHandle {
    /// Spawn the kernel thread running `body` with the command receiver.
    pub(crate) fn spawn(
        info: KernelInfo,
        name: &str,
        body: impl FnOnce(Commands) + Send + 'static,
    ) -> Result<Self> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || body(rx))?;
        Ok(Self {
            info,
            tx,
            thread: Some(thread),
        })
    }

    fn send(&self, cmd: Command) -> Result<()> {
        self.tx
            .send(cmd)
            .map_err(|_| NotebookError::Kernel("the kernel is not running".into()))
    }

    pub fn execute(&self, execution: Execution) -> Result<()> {
        self.send(Command::Execute(execution))
    }

    pub fn interrupt(&self) -> Result<()> {
        self.send(Command::Interrupt)
    }

    pub fn is_alive(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
}

impl Drop for KernelHandle {
    fn drop(&mut self) {
        let _ = self.send(Command::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Start a kernel for a notebook in `cwd`: Jupyter protocol when the environment has
/// `ipykernel`, else the bundled bridge.
pub fn start(env: &PythonEnv, cwd: &Path) -> Result<KernelHandle> {
    if env.has_ipykernel {
        crate::jupyter::start(env, cwd)
    } else {
        crate::bridge::start(env, cwd)
    }
}

/// The kernels of one workspace, by notebook path.
#[derive(Debug, Default)]
pub struct Kernels {
    map: Mutex<HashMap<String, KernelHandle>>,
}

impl Kernels {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn info(&self, notebook: &str) -> Option<KernelInfo> {
        let mut map = self.map.lock();
        if map.get(notebook).is_some_and(|k| !k.is_alive()) {
            map.remove(notebook);
        }
        map.get(notebook).map(|k| k.info.clone())
    }

    /// The running kernel of `notebook`, or a new one on `env`.
    pub fn ensure(&self, notebook: &str, env: &PythonEnv, cwd: &Path) -> Result<KernelInfo> {
        if let Some(info) = self.info(notebook)
            && info.env.id == env.id
        {
            return Ok(info);
        }
        self.restart(notebook, env, cwd)
    }

    pub fn restart(&self, notebook: &str, env: &PythonEnv, cwd: &Path) -> Result<KernelInfo> {
        // The old kernel (if any) shuts down outside the lock before the new one starts.
        let old = self.map.lock().remove(notebook);
        drop(old);
        let handle = start(env, cwd)?;
        let info = handle.info.clone();
        self.map.lock().insert(notebook.to_owned(), handle);
        Ok(info)
    }

    pub fn execute(&self, notebook: &str, execution: Execution) -> Result<()> {
        self.with(notebook, |k| k.execute(execution))
    }

    pub fn interrupt(&self, notebook: &str) -> Result<()> {
        self.with(notebook, KernelHandle::interrupt)
    }

    pub fn shutdown(&self, notebook: &str) {
        let old = self.map.lock().remove(notebook);
        drop(old);
    }

    pub fn shutdown_all(&self) {
        let all: Vec<KernelHandle> = self.map.lock().drain().map(|(_, k)| k).collect();
        drop(all);
    }

    fn with<T>(&self, notebook: &str, f: impl FnOnce(&KernelHandle) -> Result<T>) -> Result<T> {
        let map = self.map.lock();
        let kernel = map.get(notebook).ok_or_else(|| {
            NotebookError::Kernel("start a kernel for this notebook first".into())
        })?;
        f(kernel)
    }
}

impl Drop for Kernels {
    fn drop(&mut self) {
        self.shutdown_all();
    }
}
