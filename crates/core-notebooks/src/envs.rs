//! Local Python environments for notebooks: workspace virtualenvs (`.venv`, `venv`, uv),
//! conda/mamba envs (`conda info --envs --json`), Jupyter kernelspecs and Python on PATH.
//! Nothing is hard-coded: programs are found through the caller's resolver.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use core_domain::{PythonEnv, PythonEnvKind};
use serde_json::Value;

/// Workspace folders that hold a virtualenv.
const VENV_DIRS: [&str; 3] = [".venv", "venv", "env"];

fn venv_python(dir: &Path) -> Option<PathBuf> {
    let candidates: &[&str] = if cfg!(windows) {
        &["Scripts/python.exe"]
    } else {
        &["bin/python3", "bin/python"]
    };
    candidates.iter().map(|c| dir.join(c)).find(|p| p.is_file())
}

/// Whether `python` can import ipykernel.
pub fn has_ipykernel(python: &Path) -> bool {
    Command::new(python)
        .args(["-c", "import ipykernel"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn env(python: PathBuf, label: String, kind: PythonEnvKind) -> PythonEnv {
    PythonEnv {
        has_ipykernel: has_ipykernel(&python),
        id: python.to_string_lossy().into_owned(),
        label,
        kind,
    }
}

/// Conda env prefixes from `conda info --envs --json`.
fn conda_envs(conda: &Path) -> Vec<PathBuf> {
    let Ok(out) = Command::new(conda)
        .args(["info", "--envs", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    serde_json::from_slice::<Value>(&out.stdout)
        .ok()
        .and_then(|v| v.get("envs").and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
        .map(PathBuf::from)
        .collect()
}

/// Pythons named by `<data dir>/kernels/*/kernel.json` (`argv[0]`).
fn kernelspec_pythons() -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for dir in jupyter_zmq_client::data_dirs() {
        let Ok(entries) = std::fs::read_dir(dir.join("kernels")) else {
            continue;
        };
        for entry in entries.filter_map(std::result::Result::ok) {
            let Ok(text) = std::fs::read_to_string(entry.path().join("kernel.json")) else {
                continue;
            };
            let Ok(spec) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let language = spec
                .get("language")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let argv0 = spec
                .get("argv")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(Value::as_str);
            if let Some(python) = argv0.filter(|_| language.eq_ignore_ascii_case("python")) {
                let name = spec
                    .get("display_name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                out.push((PathBuf::from(python), name));
            }
        }
    }
    out
}

/// Every Python environment usable for notebooks in `workspace`, workspace venvs first.
/// `resolve` finds a program by name (PATH plus the user's binary folders).
pub fn discover(workspace: &Path, resolve: &dyn Fn(&str) -> Option<PathBuf>) -> Vec<PythonEnv> {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut out = Vec::new();
    // Keyed by the path itself: a venv's python links to its base interpreter but is a
    // different environment (its own site-packages).
    let mut add =
        |python: PathBuf, label: String, kind: PythonEnvKind, out: &mut Vec<PythonEnv>| {
            if python.is_file() && seen.insert(python.clone()) {
                out.push(env(python, label, kind));
            }
        };
    for name in VENV_DIRS {
        if let Some(python) = venv_python(&workspace.join(name)) {
            add(
                python,
                format!("Workspace {name}"),
                PythonEnvKind::Venv,
                &mut out,
            );
        }
    }
    for tool in ["conda", "mamba", "micromamba"] {
        if let Some(conda) = resolve(tool) {
            for prefix in conda_envs(&conda) {
                if let Some(python) = venv_python(&prefix) {
                    let name = prefix
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    add(
                        python,
                        format!("conda: {name}"),
                        PythonEnvKind::Conda,
                        &mut out,
                    );
                }
            }
            break;
        }
    }
    for (python, name) in kernelspec_pythons() {
        let python = if python.is_absolute() {
            python
        } else {
            match resolve(&python.to_string_lossy()) {
                Some(p) => p,
                None => continue,
            }
        };
        add(
            python,
            format!("Kernel: {name}"),
            PythonEnvKind::Kernelspec,
            &mut out,
        );
    }
    for name in ["python3", "python"] {
        if let Some(python) = resolve(name) {
            add(
                python,
                format!("System {name}"),
                PythonEnvKind::System,
                &mut out,
            );
        }
    }
    out
}

/// Command that adds ipykernel to `env` (shown to the user, never run silently).
pub fn ipykernel_install_hint(env: &PythonEnv) -> String {
    format!("uv pip install --python \"{}\" ipykernel", env.id)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn workspace_venvs_come_first_and_duplicates_are_dropped() {
        let dir = tempfile::tempdir().expect("tmp");
        let bin = dir.path().join(".venv/bin");
        std::fs::create_dir_all(&bin).expect("mkdir");
        let system = which_python();
        std::os::unix::fs::symlink(&system, bin.join("python3")).expect("link");
        let resolve = |name: &str| (name == "python3").then(|| system.clone());
        let resolve_twice =
            |name: &str| (name == "python3" || name == "python").then(|| system.clone());
        let envs = discover(dir.path(), &resolve);
        assert_eq!(envs[0].kind, PythonEnvKind::Venv);
        assert_eq!(envs[0].label, "Workspace .venv");
        assert!(
            envs.iter().any(|e| e.kind == PythonEnvKind::System),
            "a venv is not its base python"
        );
        assert_eq!(
            discover(dir.path(), &resolve_twice)
                .iter()
                .filter(|e| e.kind == PythonEnvKind::System)
                .count(),
            1,
            "the same interpreter is listed once"
        );
        assert!(ipykernel_install_hint(&envs[0]).starts_with("uv pip install --python"));
    }

    /// The test machine's python3, as reported by itself.
    fn which_python() -> PathBuf {
        let out = Command::new("python3")
            .args(["-c", "import sys; print(sys.executable)"])
            .output()
            .expect("python3 on PATH for the test");
        PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
    }
}
