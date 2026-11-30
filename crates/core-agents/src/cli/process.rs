//! Running CLI processes: terminal mode through a PTY (ConPTY on Windows), structured mode
//! through plain pipes. Every process is registered under an id; kill terminates the
//! whole process tree, and dropping the registry kills everything still running.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use core_domain::{CliEvent, CliMode, CliSpawn, CliTemplate, WorkspaceId};
use parking_lot::Mutex;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tempfile::TempPath;

use super::argv::check_launcher_path;
use super::{
    CliError, Interpreters, SpawnVars, StructuredParser, TrustStore, Utf8Carry, mode_argv,
    plan_command, resolve_program,
};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How long the PTY reader may keep draining after the child exited before the
/// pseudoconsole is closed (ConPTY keeps its output pipe open until then).
const DRAIN_GRACE: Duration = Duration::from_millis(500);

/// Everything needed to start one CLI process.
#[derive(Debug, Clone, Copy)]
pub struct SpawnRequest<'a> {
    pub workspace: &'a WorkspaceId,
    /// Workspace root: the process cwd and `{cwd}`.
    pub root: &'a Path,
    /// `WorkspaceConfig.env`, added to the app's environment.
    pub env: &'a BTreeMap<String, String>,
    pub template: &'a CliTemplate,
    pub spawn: &'a CliSpawn,
    /// MCP client config file (`{mcp_config}`; built-in claude gets `--mcp-config`).
    pub mcp_config: Option<&'a Path>,
}

type Sink = Arc<dyn Fn(CliEvent) + Send + Sync>;

enum Io {
    Pty {
        master: Box<dyn MasterPty + Send>,
        writer: Box<dyn Write + Send>,
    },
    Pipe,
}

struct Running {
    pid: Option<u32>,
    io: Io,
    killer: Option<Box<dyn ChildKiller + Send + Sync>>,
}

type Table = Arc<Mutex<HashMap<u64, Running>>>;

/// Registry of running CLI processes.
pub struct CliProcesses {
    table: Table,
    next: AtomicU64,
    interpreters: Interpreters,
}

impl fmt::Debug for CliProcesses {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CliProcesses")
            .field("running", &self.ids())
            .finish()
    }
}

impl Default for CliProcesses {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for CliProcesses {
    fn drop(&mut self) {
        self.kill_all();
    }
}

fn pty_err(e: impl fmt::Display) -> CliError {
    CliError::Pty(e.to_string())
}

/// Kill `pid` and all its descendants (Windows: `taskkill /T /F`; Unix: the process group,
/// which every bridge child leads). An already-exited process is not an error.
pub fn kill_tree(pid: u32) -> Result<(), CliError> {
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let system = std::env::var_os("SystemRoot")
            .map(|r| PathBuf::from(r).join("System32"))
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32"));
        let mut cmd = Command::new(system.join("taskkill.exe"));
        cmd.args(["/T", "/F", "/PID", &pid.to_string()])
            .creation_flags(CREATE_NO_WINDOW);
        cmd
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut cmd = Command::new("kill");
        cmd.args(["-KILL", "--", &format!("-{pid}")]);
        cmd
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    Ok(())
}

fn write_launcher(script: &str) -> Result<TempPath, CliError> {
    let mut file = tempfile::Builder::new()
        .prefix("ros-cli-")
        .suffix(".cmd")
        .tempfile()?;
    check_launcher_path(file.path())?;
    file.write_all(script.as_bytes())?;
    file.as_file().sync_all()?;
    Ok(file.into_temp_path())
}

/// ConPTY (created with `PSEUDOCONSOLE_INHERIT_CURSOR`) starts by asking the terminal for
/// the cursor position (`ESC[6n`) and blocks until it gets an answer. The bridge answers
/// that first query itself (and hides it from the UI) so a process runs even before a
/// terminal emulator is attached, and the emulator never sends a second, stray reply.
const CURSOR_QUERY: &str = "\x1b[6n";
const CURSOR_REPLY: &[u8] = b"\x1b[1;1R";

/// Remove the first cursor-position query from `data`; `true` if there was one.
fn take_cursor_query(data: &mut String) -> bool {
    match data.find(CURSOR_QUERY) {
        Some(at) => {
            data.replace_range(at..at + CURSOR_QUERY.len(), "");
            true
        }
        None => false,
    }
}

fn answer_cursor_query(table: &Mutex<HashMap<u64, Running>>, id: u64) {
    if let Some(Running {
        io: Io::Pty { writer, .. },
        ..
    }) = table.lock().get_mut(&id)
    {
        let _ = writer.write_all(CURSOR_REPLY);
        let _ = writer.flush();
    }
}

/// Split `reader` into lines (lossy UTF-8, line ending stripped) and pass each to `f`.
fn for_each_line(reader: impl Read, mut f: impl FnMut(&str)) {
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let line = String::from_utf8_lossy(&buf);
                f(line.trim_end_matches(['\r', '\n']));
            }
        }
    }
}

impl CliProcesses {
    pub fn new() -> Self {
        Self {
            table: Arc::default(),
            next: AtomicU64::new(1),
            interpreters: Interpreters::detect(),
        }
    }

    /// Ids of running processes.
    pub fn ids(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self.table.lock().keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// Start a trusted template. Events (output, parsed agent events, then exactly one
    /// `Exited`) are delivered to `sink` from background threads.
    pub fn spawn(
        &self,
        trust: &TrustStore,
        req: &SpawnRequest,
        sink: impl Fn(CliEvent) + Send + Sync + 'static,
    ) -> Result<u64, CliError> {
        if req.spawn.template_id != req.template.id {
            return Err(CliError::UnknownTemplate(req.spawn.template_id.clone()));
        }
        if !trust.is_trusted(req.workspace, req.template, req.env) {
            return Err(CliError::Untrusted(req.template.id.clone()));
        }
        let argv = mode_argv(req.template, req.spawn.mode, req.mcp_config.is_some())?;
        let program =
            resolve_program(&argv[0]).ok_or_else(|| CliError::Unavailable(argv[0].clone()))?;
        let prompt = match req.spawn.mode {
            CliMode::Terminal => None,
            CliMode::Structured => Some(
                req.spawn
                    .prompt
                    .as_deref()
                    .filter(|p| !p.trim().is_empty())
                    .ok_or_else(|| {
                        CliError::Unsupported("structured mode needs a prompt".into())
                    })?,
            ),
        };
        let vars = SpawnVars {
            prompt,
            cwd: req.root,
            mcp_config: req.mcp_config,
        };
        let plan = plan_command(&program, &argv, &vars, &self.interpreters)?;
        let launcher = plan.script.as_deref().map(write_launcher).transpose()?;
        let mut args = plan.args;
        if let Some(path) = &launcher {
            args.push(path.to_string_lossy().into_owned());
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let sink: Sink = Arc::new(sink);
        let launch = Launch {
            id,
            program: plan.program,
            args,
            stdin: plan.stdin,
            launcher,
        };
        match req.spawn.mode {
            CliMode::Terminal => self.spawn_pty(launch, req, sink)?,
            CliMode::Structured => self.spawn_piped(launch, req, sink)?,
        }
        Ok(id)
    }

    fn spawn_pty(&self, l: Launch, req: &SpawnRequest, sink: Sink) -> Result<(), CliError> {
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: req.spawn.rows.max(1),
                cols: req.spawn.cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(pty_err)?;
        let mut cmd = CommandBuilder::new(&l.program);
        cmd.args(&l.args);
        cmd.cwd(req.root);
        for (k, v) in req.env {
            cmd.env(k, v);
        }
        let mut child = pair.slave.spawn_command(cmd).map_err(pty_err)?;
        drop(pair.slave);
        let pid = child.process_id();
        let fail = |e: CliError, child: &mut Box<dyn portable_pty::Child + Send + Sync>| {
            let _ = child.kill();
            e
        };
        let mut reader = match pair.master.try_clone_reader() {
            Ok(r) => r,
            Err(e) => return Err(fail(pty_err(e), &mut child)),
        };
        let writer = match pair.master.take_writer() {
            Ok(w) => w,
            Err(e) => return Err(fail(pty_err(e), &mut child)),
        };
        let killer = child.clone_killer();
        self.table.lock().insert(
            l.id,
            Running {
                pid,
                io: Io::Pty {
                    master: pair.master,
                    writer,
                },
                killer: Some(killer),
            },
        );
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let out = Arc::clone(&sink);
        let replies = Arc::clone(&self.table);
        let id = l.id;
        let reader_thread = thread::Builder::new()
            .name("ros-cli-pty-read".into())
            .spawn(move || {
                let mut carry = Utf8Carry::new();
                let mut buf = [0_u8; 8192];
                let mut awaiting_cursor_query = cfg!(windows);
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let mut data = carry.push(&buf[..n]);
                            if awaiting_cursor_query && take_cursor_query(&mut data) {
                                awaiting_cursor_query = false;
                                answer_cursor_query(&replies, id);
                            }
                            if !data.is_empty() {
                                out(CliEvent::Output { data });
                            }
                        }
                    }
                }
                let data = carry.finish();
                if !data.is_empty() {
                    out(CliEvent::Output { data });
                }
                let _ = done_tx.send(());
            });
        let reader_thread = match reader_thread {
            Ok(t) => t,
            Err(e) => {
                self.abort(l.id);
                return Err(e.into());
            }
        };
        let table = Arc::clone(&self.table);
        let launcher = l.launcher;
        let id = l.id;
        let waiter = thread::Builder::new()
            .name("ros-cli-pty-wait".into())
            .spawn(move || {
                // Exit codes are u32 on Windows (NTSTATUS); keep the bit pattern.
                let code = child
                    .wait()
                    .ok()
                    .map(|s| i32::from_ne_bytes(s.exit_code().to_ne_bytes()));
                let _ = done_rx.recv_timeout(DRAIN_GRACE);
                // Closing the master ends the pseudoconsole so the reader sees EOF.
                let entry = table.lock().remove(&id);
                drop(entry);
                let _ = reader_thread.join();
                drop(launcher);
                sink(CliEvent::Exited { code });
            });
        if let Err(e) = waiter {
            self.abort(id);
            return Err(e.into());
        }
        Ok(())
    }

    fn spawn_piped(&self, l: Launch, req: &SpawnRequest, sink: Sink) -> Result<(), CliError> {
        let mut cmd = Command::new(&l.program);
        cmd.args(&l.args)
            .current_dir(req.root)
            .envs(req.env)
            .stdin(if l.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let mut child = cmd.spawn()?;
        let pid = child.id();
        self.table.lock().insert(
            l.id,
            Running {
                pid: Some(pid),
                io: Io::Pipe,
                killer: None,
            },
        );
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            self.abort(l.id);
            return Err(CliError::Pty("child pipes unavailable".into()));
        };
        if let (Some(input), Some(mut pipe)) = (l.stdin, child.stdin.take()) {
            // A writer thread: a large prompt must not block on a full pipe here.
            let spawned = thread::Builder::new()
                .name("ros-cli-stdin".into())
                .spawn(move || {
                    let _ = pipe.write_all(input.as_bytes());
                });
            if let Err(e) = spawned {
                self.abort(l.id);
                return Err(e.into());
            }
        }
        let err_sink = Arc::clone(&sink);
        let stderr_thread = thread::Builder::new()
            .name("ros-cli-stderr".into())
            .spawn(move || {
                for_each_line(stderr, |line| {
                    err_sink(CliEvent::Output {
                        data: format!("{line}\n"),
                    });
                });
            });
        let stderr_thread = match stderr_thread {
            Ok(t) => t,
            Err(e) => {
                self.abort(l.id);
                return Err(e.into());
            }
        };
        let table = Arc::clone(&self.table);
        let launcher = l.launcher;
        let id = l.id;
        let waiter = thread::Builder::new()
            .name("ros-cli-stdout".into())
            .spawn(move || {
                let mut parser = StructuredParser::new();
                for_each_line(stdout, |line| {
                    for event in parser.line(line) {
                        sink(event);
                    }
                });
                let _ = stderr_thread.join();
                let code = child.wait().ok().and_then(|s| s.code());
                table.lock().remove(&id);
                drop(launcher);
                sink(CliEvent::Exited { code });
            });
        if let Err(e) = waiter {
            self.abort(id);
            return Err(e.into());
        }
        Ok(())
    }

    /// Kill and unregister a process whose bookkeeping threads could not start.
    fn abort(&self, id: u64) {
        let entry = self.table.lock().remove(&id);
        if let Some(pid) = entry.as_ref().and_then(|r| r.pid) {
            let _ = kill_tree(pid);
        }
    }

    /// Send input bytes to a terminal-mode process.
    pub fn write(&self, id: u64, data: &[u8]) -> Result<(), CliError> {
        let mut table = self.table.lock();
        let running = table.get_mut(&id).ok_or(CliError::NotRunning(id))?;
        match &mut running.io {
            Io::Pty { writer, .. } => {
                writer.write_all(data)?;
                writer.flush()?;
                Ok(())
            }
            Io::Pipe => Err(CliError::Unsupported(
                "structured processes take no input".into(),
            )),
        }
    }

    /// Resize a terminal-mode process.
    pub fn resize(&self, id: u64, cols: u16, rows: u16) -> Result<(), CliError> {
        let table = self.table.lock();
        let running = table.get(&id).ok_or(CliError::NotRunning(id))?;
        match &running.io {
            Io::Pty { master, .. } => master
                .resize(PtySize {
                    rows: rows.max(1),
                    cols: cols.max(1),
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(pty_err),
            Io::Pipe => Err(CliError::Unsupported(
                "structured processes have no terminal".into(),
            )),
        }
    }

    /// Kill a process and its whole tree; `Exited` follows on the event sink.
    pub fn kill(&self, id: u64) -> Result<(), CliError> {
        let (pid, killer) = {
            let table = self.table.lock();
            let running = table.get(&id).ok_or(CliError::NotRunning(id))?;
            (
                running.pid,
                running.killer.as_ref().map(|k| k.clone_killer()),
            )
        };
        if let Some(pid) = pid {
            kill_tree(pid)?;
        }
        if let Some(mut killer) = killer {
            // Already gone after the tree kill in the normal case.
            let _ = killer.kill();
        }
        Ok(())
    }

    /// Kill every running process (best effort).
    pub fn kill_all(&self) {
        for id in self.ids() {
            let _ = self.kill(id);
        }
    }
}

struct Launch {
    id: u64,
    program: PathBuf,
    args: Vec<String>,
    stdin: Option<String>,
    /// Temporary `.cmd` launcher, deleted once the process exited.
    launcher: Option<TempPath>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_domain::AgentEvent;
    use std::time::Instant;

    const WAIT: Duration = Duration::from_secs(30);

    struct Fixture {
        dir: tempfile::TempDir,
        trust: TrustStore,
        ws: WorkspaceId,
        env: BTreeMap<String, String>,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().expect("tmp");
        let trust = TrustStore::load(&dir.path().join("trust.json")).expect("trust");
        Fixture {
            dir,
            trust,
            ws: "ws-1".parse().expect("id"),
            env: BTreeMap::from([("ROS_TEST_VAR".to_owned(), "from-workspace".to_owned())]),
        }
    }

    fn template(terminal: &[&str], structured: Option<&[&str]>) -> CliTemplate {
        let v = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        CliTemplate {
            id: "test".into(),
            label: "Test".into(),
            terminal: v(terminal),
            structured: structured.map(v),
            builtin: false,
            trusted: false,
            available: false,
        }
    }

    fn spawn_req(mode: CliMode, prompt: Option<&str>) -> CliSpawn {
        CliSpawn {
            template_id: "test".into(),
            mode,
            prompt: prompt.map(str::to_owned),
            cols: 80,
            rows: 24,
        }
    }

    fn start(
        f: &Fixture,
        procs: &CliProcesses,
        t: &CliTemplate,
        s: &CliSpawn,
    ) -> Result<(u64, mpsc::Receiver<CliEvent>), CliError> {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let req = SpawnRequest {
            workspace: &f.ws,
            root: f.dir.path(),
            env: &f.env,
            template: t,
            spawn: s,
            mcp_config: None,
        };
        let id = procs.spawn(&f.trust, &req, move |e| {
            let _ = tx.lock().send(e);
        })?;
        Ok((id, rx))
    }

    /// Collect events until `Exited`; returns (all output text, agent events, exit code).
    fn collect(rx: &mpsc::Receiver<CliEvent>) -> (String, Vec<AgentEvent>, Option<i32>) {
        let deadline = Instant::now() + WAIT;
        let mut out = String::new();
        let mut agent = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left).expect("process did not exit in time") {
                CliEvent::Output { data } => out.push_str(&data),
                CliEvent::Agent { event } => agent.push(event),
                CliEvent::Exited { code } => return (out, agent, code),
            }
        }
    }

    #[test]
    fn first_cursor_query_is_answered_and_hidden() {
        let mut data = "\x1b[?9001h\x1b[6nhello\x1b[6n".to_owned();
        assert!(take_cursor_query(&mut data));
        assert_eq!(data, "\x1b[?9001hhello\x1b[6n");
        let mut plain = "no query".to_owned();
        assert!(!take_cursor_query(&mut plain));
        let table: Mutex<HashMap<u64, Running>> = Mutex::default();
        answer_cursor_query(&table, 9); // unknown id: no-op
    }

    #[test]
    fn untrusted_templates_never_spawn() {
        let f = fixture();
        let procs = CliProcesses::new();
        let t = template(&["cmd"], None);
        let err =
            start(&f, &procs, &t, &spawn_req(CliMode::Terminal, None)).expect_err("untrusted");
        assert!(matches!(err, CliError::Untrusted(_)));
        // Trusting with a different env does not count.
        f.trust.trust(&f.ws, &t, &BTreeMap::new()).expect("trust");
        let err = start(&f, &procs, &t, &spawn_req(CliMode::Terminal, None)).expect_err("env");
        assert!(matches!(err, CliError::Untrusted(_)));
        assert!(procs.ids().is_empty());
    }

    #[test]
    fn terminal_mode_streams_output_with_workspace_env() {
        let f = fixture();
        let procs = CliProcesses::new();
        let t = if cfg!(windows) {
            template(&["cmd", "/d", "/c", "echo", "pty-%ROS_TEST_VAR%"], None)
        } else {
            template(&["sh", "-c", "echo pty-$ROS_TEST_VAR"], None)
        };
        f.trust.trust(&f.ws, &t, &f.env).expect("trust");
        let (_, rx) = start(&f, &procs, &t, &spawn_req(CliMode::Terminal, None)).expect("spawn");
        let (out, _, code) = collect(&rx);
        assert!(out.contains("pty-from-workspace"), "{out:?}");
        assert_eq!(code, Some(0));
        assert!(procs.ids().is_empty());
    }

    #[test]
    fn terminal_mode_write_and_resize() {
        let f = fixture();
        let procs = CliProcesses::new();
        let t = if cfg!(windows) {
            template(&["cmd", "/d", "/q"], None)
        } else {
            template(&["sh"], None)
        };
        f.trust.trust(&f.ws, &t, &f.env).expect("trust");
        let (id, rx) = start(&f, &procs, &t, &spawn_req(CliMode::Terminal, None)).expect("spawn");
        procs.resize(id, 100, 30).expect("resize");
        let nl = if cfg!(windows) { "\r\n" } else { "\n" };
        procs
            .write(id, format!("echo marker-{}{nl}exit{nl}", 6 * 7).as_bytes())
            .expect("write");
        let (out, _, _) = collect(&rx);
        assert!(out.contains("marker-42"), "{out:?}");
        assert!(matches!(
            procs.write(id, b"x"),
            Err(CliError::NotRunning(_))
        ));
        assert!(matches!(
            procs.resize(id, 1, 1),
            Err(CliError::NotRunning(_))
        ));
    }

    #[test]
    fn structured_mode_parses_json_lines() {
        let f = fixture();
        std::fs::write(
            f.dir.path().join("claude.jsonl"),
            include_str!("fixtures/claude_stream.jsonl"),
        )
        .expect("fixture");
        let procs = CliProcesses::new();
        let t = if cfg!(windows) {
            template(&["cmd"], Some(&["cmd", "/d", "/c", "type", "claude.jsonl"]))
        } else {
            template(&["sh"], Some(&["cat", "claude.jsonl"]))
        };
        f.trust.trust(&f.ws, &t, &f.env).expect("trust");
        let s = spawn_req(CliMode::Structured, Some("summarise"));
        let (id, rx) = start(&f, &procs, &t, &s).expect("spawn");
        assert!(matches!(
            procs.write(id, b"x"),
            Err(CliError::Unsupported(_)) | Err(CliError::NotRunning(_))
        ));
        let (out, agent, code) = collect(&rx);
        assert_eq!(code, Some(0));
        assert!(out.contains("npm warn: not json"));
        assert!(matches!(agent.first(), Some(AgentEvent::Started { .. })));
        assert!(
            matches!(agent.last(), Some(AgentEvent::Completed { usage, .. }) if usage.cost_micro_usd == 12_346)
        );
        let missing = start(&f, &procs, &t, &spawn_req(CliMode::Structured, None));
        assert!(matches!(missing, Err(CliError::Unsupported(_))));
    }

    #[cfg(windows)]
    #[test]
    fn batch_shims_receive_the_prompt_on_stdin_only() {
        let f = fixture();
        let bin = tempfile::tempdir().expect("bin");
        let shim = bin.path().join("echo-agent.cmd");
        // Echo every stdin line, then the first argument.
        std::fs::write(&shim, "@findstr \"^\"\r\n@echo arg=[%~1]\r\n").expect("shim");
        let shim_s = shim.to_string_lossy().into_owned();
        let t = template(&[&shim_s], Some(&[&shim_s, "{prompt}", "--flag"]));
        f.trust.trust(&f.ws, &t, &f.env).expect("trust");
        let procs = CliProcesses::new();
        let prompt = "& echo INJECTED & \"%PATH%\" | calc";
        let (_, rx) = start(
            &f,
            &procs,
            &t,
            &spawn_req(CliMode::Structured, Some(prompt)),
        )
        .expect("spawn");
        let (out, _, code) = collect(&rx);
        assert_eq!(code, Some(0), "{out}");
        // The prompt comes back verbatim exactly once (echoed from stdin), never executed.
        assert!(out.contains(prompt), "{out:?}");
        assert_eq!(out.matches("INJECTED").count(), 1, "{out:?}");
        assert!(out.contains("arg=[--flag]"), "{out:?}");
    }

    #[test]
    fn kill_tree_ends_grandchildren() {
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/d", "/c", "ping -n 30 127.0.0.1"]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", "sleep 30; echo done"]);
            c
        };
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn");
        let mut stdout = child.stdout.take().expect("stdout");
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut sink = Vec::new();
            let _ = stdout.read_to_end(&mut sink);
            let _ = tx.send(());
        });
        thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        kill_tree(child.id()).expect("kill");
        // The pipe only closes once the grandchild (ping/sleep) holding it is gone too.
        rx.recv_timeout(Duration::from_secs(15))
            .expect("grandchild still holds the pipe");
        assert!(started.elapsed() < Duration::from_secs(15));
        let _ = child.wait();
        kill_tree(child.id()).expect("already gone is fine");
    }

    #[test]
    fn registry_kill_terminates_and_reports_exit() {
        let f = fixture();
        let procs = CliProcesses::new();
        let t = if cfg!(windows) {
            template(&["cmd"], Some(&["ping", "-n", "30", "127.0.0.1"]))
        } else {
            template(&["sh"], Some(&["sleep", "30"]))
        };
        f.trust.trust(&f.ws, &t, &f.env).expect("trust");
        let (id, rx) =
            start(&f, &procs, &t, &spawn_req(CliMode::Structured, Some("x"))).expect("spawn");
        assert_eq!(procs.ids(), [id]);
        assert!(format!("{procs:?}").contains("running"));
        let started = Instant::now();
        procs.kill(id).expect("kill");
        let _ = collect(&rx);
        assert!(started.elapsed() < Duration::from_secs(15));
        assert!(procs.ids().is_empty());
        assert!(matches!(procs.kill(id), Err(CliError::NotRunning(_))));
    }

    #[test]
    fn dropping_the_registry_kills_everything() {
        let f = fixture();
        let t = if cfg!(windows) {
            template(&["cmd"], Some(&["ping", "-n", "30", "127.0.0.1"]))
        } else {
            template(&["sh"], Some(&["sleep", "30"]))
        };
        f.trust.trust(&f.ws, &t, &f.env).expect("trust");
        let procs = CliProcesses::default();
        let (_, rx) =
            start(&f, &procs, &t, &spawn_req(CliMode::Structured, Some("x"))).expect("spawn");
        let started = Instant::now();
        drop(procs);
        let _ = collect(&rx);
        assert!(started.elapsed() < Duration::from_secs(15));
    }
}
