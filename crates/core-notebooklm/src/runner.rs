//! Running the `nlm` binary: every child is registered so the owner can kill whatever is
//! still running when a workspace closes or the app exits.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use parking_lot::Mutex;

/// What one CLI invocation printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutput {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Runs the CLI with `args`. Implemented by [`ProcessRunner`]; tests use canned outputs.
pub trait Runner: Send + Sync {
    fn run(&self, args: &[String]) -> std::io::Result<RunOutput>;
}

/// Children still running, by an internal id.
#[derive(Debug, Clone, Default)]
pub struct Children(Arc<Mutex<HashMap<u64, Child>>>);

impl Children {
    /// Kill every child that is still running.
    pub fn kill_all(&self) {
        for (_, mut child) in self.0.lock().drain() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn running(&self) -> usize {
        self.0.lock().len()
    }
}

/// Runs a resolved program in a fixed working directory with stdin closed.
#[derive(Debug, Clone)]
pub struct ProcessRunner {
    program: PathBuf,
    cwd: Option<PathBuf>,
    children: Children,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
const POLL: Duration = Duration::from_millis(20);

impl ProcessRunner {
    pub fn new(program: PathBuf, children: Children) -> Self {
        Self {
            program,
            cwd: None,
            children,
        }
    }

    /// Run with `cwd` as working directory (downloads land relative to it).
    pub fn in_dir(mut self, cwd: &Path) -> Self {
        self.cwd = Some(cwd.to_path_buf());
        self
    }

    pub fn program(&self) -> &Path {
        &self.program
    }
}

fn drain(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

impl Runner for ProcessRunner {
    fn run(&self, args: &[String]) -> std::io::Result<RunOutput> {
        let mut cmd = Command::new(&self.program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Plain, uncoloured output: the JSON and status lines are parsed.
            .env("NO_COLOR", "1")
            .env("TERM", "dumb");
        if let Some(cwd) = &self.cwd {
            cmd.current_dir(cwd);
        }
        let mut child = cmd.spawn()?;
        let out = child.stdout.take().map(drain);
        let err = child.stderr.take().map(drain);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        self.children.0.lock().insert(id, child);
        let status = loop {
            let mut running = self.children.0.lock();
            let Some(child) = running.get_mut(&id) else {
                // Killed by `kill_all` (workspace closed or app exiting).
                break None;
            };
            if let Some(status) = child.try_wait()? {
                running.remove(&id);
                break Some(status);
            }
            drop(running);
            std::thread::sleep(POLL);
        };
        let Some(status) = status else {
            // Grandchildren may keep the pipes open; the reader threads end with them.
            return Ok(RunOutput {
                success: false,
                stdout: String::new(),
                stderr: "cancelled: the command was stopped".into(),
            });
        };
        let stdout = out.and_then(|h| h.join().ok()).unwrap_or_default();
        let stderr = err.and_then(|h| h.join().ok()).unwrap_or_default();
        Ok(RunOutput {
            success: status.success(),
            stdout,
            stderr,
        })
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::collections::VecDeque;

    /// Answers each call with the next canned output and records the arguments.
    #[derive(Debug, Default)]
    pub struct FakeRunner {
        pub outputs: Mutex<VecDeque<RunOutput>>,
        pub calls: Mutex<Vec<Vec<String>>>,
    }

    impl FakeRunner {
        pub fn ok(self, stdout: &str) -> Self {
            self.outputs.lock().push_back(RunOutput {
                success: true,
                stdout: stdout.into(),
                stderr: String::new(),
            });
            self
        }

        pub fn fail(self, stdout: &str, stderr: &str) -> Self {
            self.outputs.lock().push_back(RunOutput {
                success: false,
                stdout: stdout.into(),
                stderr: stderr.into(),
            });
            self
        }
    }

    impl Runner for FakeRunner {
        fn run(&self, args: &[String]) -> std::io::Result<RunOutput> {
            self.calls.lock().push(args.to_vec());
            self.outputs
                .lock()
                .pop_front()
                .ok_or_else(|| std::io::Error::other("no canned output left"))
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn runs_a_real_program_and_forgets_it_when_done() {
        let children = Children::default();
        let runner = ProcessRunner::new(PathBuf::from("sh"), children.clone());
        let out = runner
            .run(&["-c".into(), "echo out; echo err >&2; exit 3".into()])
            .expect("run");
        assert_eq!(out.stdout.trim(), "out");
        assert_eq!(out.stderr.trim(), "err");
        assert!(!out.success);
        assert_eq!(children.running(), 0);
    }

    #[test]
    fn kill_all_stops_a_running_child() {
        let children = Children::default();
        let runner = ProcessRunner::new(PathBuf::from("sh"), children.clone());
        let handle = std::thread::spawn(move || runner.run(&["-c".into(), "sleep 30".into()]));
        while children.running() == 0 {
            std::thread::sleep(POLL);
        }
        children.kill_all();
        let out = handle.join().expect("join").expect("run");
        assert!(!out.success);
        assert!(out.stderr.contains("cancelled"));
    }
}
