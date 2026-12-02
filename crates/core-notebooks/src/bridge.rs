//! Fallback kernel: the bundled `kernel_bridge.py` worker over NDJSON stdio. Needs only a
//! Python interpreter (no ipykernel). Cells run one at a time in a persistent namespace.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command as Process, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_domain::{KernelBackend, KernelEvent, KernelInfo, KernelState, PythonEnv};
use parking_lot::Mutex;
use serde_json::{Value, json};

use crate::kernel::{Command, Commands, KernelHandle, Sink};
use crate::{NotebookError, Result};

const SCRIPT: &str = include_str!("../assets/kernel_bridge.py");
const READY_TIMEOUT: Duration = Duration::from_secs(20);
const EXIT_GRACE: Duration = Duration::from_secs(3);
/// Last stderr lines kept to explain a crash.
const STDERR_TAIL: usize = 20;

type Pending = Arc<Mutex<VecDeque<(String, Sink)>>>;

fn kill(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Wait up to `grace` for the child to exit on its own, then kill it.
fn reap(child: &mut Child, grace: Duration) {
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    kill(child);
}

/// Route one worker line to the sink of the cell it belongs to.
fn dispatch(msg: &Value, pending: &Pending) {
    let id = msg.get("id").and_then(Value::as_str);
    let sink_of = |id: Option<&str>| {
        let queue = pending.lock();
        match id {
            Some(id) => queue
                .iter()
                .find(|(c, _)| c == id)
                .map(|(_, s)| Arc::clone(s)),
            None => queue.front().map(|(_, s)| Arc::clone(s)),
        }
    };
    match msg.get("type").and_then(Value::as_str) {
        Some("status") => {
            let state = match msg.get("state").and_then(Value::as_str) {
                Some("busy") => KernelState::Busy,
                _ => KernelState::Idle,
            };
            if let Some(sink) = sink_of(None) {
                sink(KernelEvent::Status { state });
            }
        }
        Some("output") => {
            if let (Some(id), Some(output), Some(sink)) = (id, msg.get("output"), sink_of(id)) {
                sink(KernelEvent::Output {
                    cell_id: id.to_owned(),
                    output: output.clone(),
                });
            }
        }
        Some("done") => {
            let Some(id) = id else { return };
            let entry = {
                let mut queue = pending.lock();
                queue
                    .iter()
                    .position(|(c, _)| c == id)
                    .and_then(|i| queue.remove(i))
            };
            if let Some((cell_id, sink)) = entry {
                sink(KernelEvent::Done {
                    cell_id,
                    execution_count: msg
                        .get("execution_count")
                        .and_then(Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok()),
                    ok: msg.get("ok").and_then(Value::as_bool).unwrap_or(false),
                });
            }
        }
        _ => {}
    }
}

/// Fail every queued cell (the worker is gone).
fn fail_all(pending: &Pending, message: &str) {
    let drained: Vec<(String, Sink)> = pending.lock().drain(..).collect();
    for (cell_id, sink) in drained {
        sink(KernelEvent::Done {
            cell_id,
            execution_count: None,
            ok: false,
        });
        sink(KernelEvent::Exited {
            message: Some(message.to_owned()),
        });
    }
}

fn write_line(stdin: &mut ChildStdin, msg: &Value) -> std::io::Result<()> {
    let mut line = msg.to_string();
    line.push('\n');
    stdin.write_all(line.as_bytes())?;
    stdin.flush()
}

pub(crate) fn start(env: &PythonEnv, cwd: &Path) -> Result<KernelHandle> {
    let mut script = tempfile::Builder::new()
        .prefix("allinone-kernel-bridge-")
        .suffix(".py")
        .tempfile()?;
    script.write_all(SCRIPT.as_bytes())?;
    let script = script.into_temp_path();
    let mut child = Process::new(&env.id)
        .arg("-u")
        .arg(&script)
        .current_dir(cwd)
        .env("PYTHONIOENCODING", "utf-8")
        .env("MPLBACKEND", "Agg")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| NotebookError::Kernel(format!("cannot start {}: {e}", env.id)))?;
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        kill(&mut child);
        return Err(NotebookError::Kernel(
            "the kernel's pipes are not available".into(),
        ));
    };

    let tail: Arc<Mutex<VecDeque<String>>> = Arc::default();
    let err_tail = Arc::clone(&tail);
    std::thread::spawn(move || {
        for line in BufReader::new(stderr)
            .lines()
            .map_while(std::result::Result::ok)
        {
            let mut t = err_tail.lock();
            if t.len() == STDERR_TAIL {
                t.pop_front();
            }
            t.push_back(line);
        }
    });

    let pending: Pending = Arc::default();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
    let reader_pending = Arc::clone(&pending);
    let reader_tail = Arc::clone(&tail);
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.by_ref().read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            if msg.get("type").and_then(Value::as_str) == Some("ready") {
                let _ = ready_tx.send(());
            } else {
                dispatch(&msg, &reader_pending);
            }
        }
        let why = reader_tail
            .lock()
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        fail_all(
            &reader_pending,
            if why.is_empty() {
                "the Python process ended"
            } else {
                &why
            },
        );
    });

    if ready_rx.recv_timeout(READY_TIMEOUT).is_err() {
        kill(&mut child);
        let why = tail.lock().iter().cloned().collect::<Vec<_>>().join("\n");
        return Err(NotebookError::Kernel(format!(
            "the Python bridge did not start: {why}"
        )));
    }

    let info = KernelInfo {
        backend: KernelBackend::Bridge,
        env: env.clone(),
    };
    KernelHandle::spawn(info, "ros-kernel-bridge", move |cmds| {
        run(child, stdin, pending, cmds);
        drop(script);
    })
}

fn run(mut child: Child, mut stdin: ChildStdin, pending: Pending, mut cmds: Commands) {
    while let Some(cmd) = cmds.blocking_recv() {
        match cmd {
            Command::Execute(ex) => {
                pending
                    .lock()
                    .push_back((ex.cell_id.clone(), Arc::clone(&ex.sink)));
                let msg = json!({"op": "execute", "id": ex.cell_id, "code": ex.code});
                if write_line(&mut stdin, &msg).is_err() {
                    fail_all(&pending, "the Python process is not running");
                }
            }
            Command::Interrupt => {
                let _ = write_line(&mut stdin, &json!({"op": "interrupt"}));
            }
            Command::Shutdown => break,
        }
    }
    let _ = write_line(&mut stdin, &json!({"op": "shutdown"}));
    drop(stdin);
    reap(&mut child, EXIT_GRACE);
}
