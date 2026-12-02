//! Real kernels: the bundled bridge on the system `python3`, and (with `--ignored` plus
//! `RESEARCHOS_TEST_IPYKERNEL_PYTHON` naming a Python that has ipykernel) the Jupyter backend.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_domain::{KernelBackend, KernelEvent, PythonEnv, PythonEnvKind};
use core_notebooks::{Execution, Kernels};
use parking_lot::Mutex;
use serde_json::Value;

type Events = Arc<Mutex<Vec<KernelEvent>>>;

fn python3() -> PathBuf {
    let out = std::process::Command::new("python3")
        .args(["-c", "import sys; print(sys.executable)"])
        .output()
        .expect("python3 on PATH");
    PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
}

fn env_for(python: &Path, has_ipykernel: bool) -> PythonEnv {
    PythonEnv {
        id: python.to_string_lossy().into_owned(),
        label: "test".into(),
        kind: PythonEnvKind::System,
        has_ipykernel,
    }
}

fn run(kernels: &Kernels, cell: &str, code: &str) -> Events {
    let events: Events = Arc::default();
    let sink_events = Arc::clone(&events);
    kernels
        .execute(
            "nb.ipynb",
            Execution {
                cell_id: cell.into(),
                code: code.into(),
                sink: Arc::new(move |e| sink_events.lock().push(e)),
            },
        )
        .expect("execute");
    events
}

fn wait_done(events: &Events, cell: &str) -> (Option<u32>, bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some((count, ok)) = events.lock().iter().find_map(|e| match e {
            KernelEvent::Done {
                cell_id,
                execution_count,
                ok,
            } if cell_id == cell => Some((*execution_count, *ok)),
            _ => None,
        }) {
            return (count, ok);
        }
        assert!(
            Instant::now() < deadline,
            "cell {cell} did not finish: {:?}",
            events.lock()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn outputs(events: &Events) -> Vec<Value> {
    events
        .lock()
        .iter()
        .filter_map(|e| match e {
            KernelEvent::Output { output, .. } => Some(output.clone()),
            _ => None,
        })
        .collect()
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => String::new(),
    }
}

/// Shared behaviour of both backends.
fn exercise(kernels: &Kernels) {
    let first = run(kernels, "c1", "print('hi')\nx = 20\nx + 1");
    let (count, ok) = wait_done(&first, "c1");
    assert!(ok);
    assert_eq!(count, Some(1));
    let out = outputs(&first);
    let stdout: String = out
        .iter()
        .filter(|o| o["output_type"] == "stream" && o["name"] == "stdout")
        .map(|o| text_of(&o["text"]))
        .collect();
    assert_eq!(stdout, "hi\n");
    let result = out
        .iter()
        .find(|o| o["output_type"] == "execute_result")
        .expect("result");
    assert_eq!(text_of(&result["data"]["text/plain"]), "21");

    let second = run(kernels, "c2", "x * 2");
    assert_eq!(
        wait_done(&second, "c2"),
        (Some(2), true),
        "state persists between cells"
    );
    let out = outputs(&second);
    assert_eq!(text_of(&out[0]["data"]["text/plain"]), "40");

    let failing = run(kernels, "c3", "raise ValueError('bad value')");
    let (_, ok) = wait_done(&failing, "c3");
    assert!(!ok);
    let err = outputs(&failing)
        .into_iter()
        .find(|o| o["output_type"] == "error")
        .expect("error");
    assert_eq!(err["ename"], "ValueError");
    assert_eq!(err["evalue"], "bad value");
    assert!(err["traceback"].as_array().is_some_and(|t| !t.is_empty()));

    let slow = run(kernels, "c4", "import time\ntime.sleep(30)");
    std::thread::sleep(Duration::from_millis(1500));
    kernels.interrupt("nb.ipynb").expect("interrupt");
    let started = Instant::now();
    let (_, ok) = wait_done(&slow, "c4");
    assert!(!ok);
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "interrupted, not timed out"
    );
    let err = outputs(&slow)
        .into_iter()
        .find(|o| o["output_type"] == "error")
        .expect("interrupt error");
    assert_eq!(err["ename"], "KeyboardInterrupt");

    let after = run(kernels, "c5", "x");
    assert!(
        wait_done(&after, "c5").1,
        "the kernel survives an interrupt"
    );
}

#[test]
fn bridge_backend_runs_cells_keeps_state_reports_errors_and_interrupts() {
    let dir = tempfile::tempdir().expect("tmp");
    let kernels = Kernels::new();
    let info = kernels
        .ensure("nb.ipynb", &env_for(&python3(), false), dir.path())
        .expect("start bridge");
    assert_eq!(info.backend, KernelBackend::Bridge);
    exercise(&kernels);
    kernels.shutdown("nb.ipynb");
    assert!(kernels.info("nb.ipynb").is_none());
}

#[test]
#[ignore = "needs RESEARCHOS_TEST_IPYKERNEL_PYTHON pointing to a Python with ipykernel"]
fn jupyter_backend_runs_cells_keeps_state_reports_errors_and_interrupts() {
    let python = std::env::var_os("RESEARCHOS_TEST_IPYKERNEL_PYTHON")
        .map(PathBuf::from)
        .expect("RESEARCHOS_TEST_IPYKERNEL_PYTHON");
    let dir = tempfile::tempdir().expect("tmp");
    let kernels = Kernels::new();
    let info = kernels
        .ensure("nb.ipynb", &env_for(&python, true), dir.path())
        .expect("start ipykernel");
    assert_eq!(info.backend, KernelBackend::Jupyter);
    exercise(&kernels);
    let restarted = kernels
        .restart("nb.ipynb", &env_for(&python, true), dir.path())
        .expect("restart");
    assert_eq!(restarted.backend, KernelBackend::Jupyter);
    let fresh = run(&kernels, "r1", "'x' in dir()");
    assert!(wait_done(&fresh, "r1").1);
    assert_eq!(
        text_of(&outputs(&fresh)[0]["data"]["text/plain"]),
        "False",
        "restart clears state"
    );
    kernels.shutdown_all();
}
