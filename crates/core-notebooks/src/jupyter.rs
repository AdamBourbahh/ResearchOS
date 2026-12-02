//! Primary kernel: `python -m ipykernel_launcher -f <connection file>` spoken to over the
//! Jupyter wire protocol (ZeroMQ, `jupyter-zmq-client`), no Jupyter server involved. The
//! kernel thread runs a single-threaded Tokio runtime that multiplexes app commands, IOPub
//! messages and the kernel process.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use core_domain::{KernelBackend, KernelEvent, KernelInfo, KernelState, PythonEnv};
use jupyter_protocol::connection_info::Transport;
use jupyter_protocol::{
    ConnectionInfo, ExecuteRequest, ExecutionState, InterruptRequest, JupyterMessage,
    JupyterMessageContent, KernelInfoRequest, ShutdownRequest,
};
use jupyter_zmq_client::{
    ClientControlConnection, ClientIoPubConnection, ClientShellConnection,
    create_client_control_connection, create_client_iopub_connection,
    create_client_shell_connection_with_identity, peek_ports, peer_identity_for_session,
};
use serde_json::{Value, json};

use crate::kernel::{Command, Commands, Execution, KernelHandle};
use crate::{NotebookError, Result};

const READY_TIMEOUT: Duration = Duration::from_secs(60);
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
const EXIT_GRACE: Duration = Duration::from_secs(3);

fn kernel_err(e: impl std::fmt::Display) -> NotebookError {
    NotebookError::Kernel(e.to_string())
}

/// nbformat output for an IOPub message (`None` for messages that are not outputs).
pub(crate) fn to_output(content: &JupyterMessageContent) -> Option<Value> {
    let (kind, body) = match content {
        JupyterMessageContent::StreamContent(c) => ("stream", serde_json::to_value(c).ok()?),
        JupyterMessageContent::DisplayData(c) => ("display_data", serde_json::to_value(c).ok()?),
        JupyterMessageContent::ExecuteResult(c) => {
            ("execute_result", serde_json::to_value(c).ok()?)
        }
        JupyterMessageContent::ErrorOutput(c) => ("error", serde_json::to_value(c).ok()?),
        _ => return None,
    };
    let mut obj = body.as_object()?.clone();
    // Transient display ids are not part of saved notebooks.
    obj.remove("transient");
    obj.insert("output_type".into(), json!(kind));
    if kind != "stream" && kind != "error" {
        obj.entry("metadata").or_insert_with(|| json!({}));
    }
    Some(Value::Object(obj))
}

struct Running {
    exec: Execution,
    msg_id: String,
    count: Option<u32>,
    ok: bool,
}

struct Session {
    shell: ClientShellConnection,
    iopub: ClientIoPubConnection,
    control: ClientControlConnection,
    child: tokio::process::Child,
}

pub(crate) fn start(env: &PythonEnv, cwd: &Path) -> Result<KernelHandle> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut connection_file = tempfile::Builder::new()
        .prefix("allinone-kernel-")
        .suffix(".json")
        .tempfile()?;
    let (session, info_file) = runtime.block_on(async {
        let ports = peek_ports(IpAddr::V4(Ipv4Addr::LOCALHOST), 5)
            .await
            .map_err(kernel_err)?;
        let [shell, iopub, stdin, control, hb] = ports[..] else {
            return Err(NotebookError::Kernel(
                "no free local ports for the kernel".into(),
            ));
        };
        let info = ConnectionInfo {
            ip: Ipv4Addr::LOCALHOST.to_string(),
            transport: Transport::TCP,
            shell_port: shell,
            iopub_port: iopub,
            stdin_port: stdin,
            control_port: control,
            hb_port: hb,
            key: uuid::Uuid::new_v4().to_string(),
            signature_scheme: "hmac-sha256".into(),
            kernel_name: Some("python3".into()),
        };
        let session = connect(env, cwd, &info, &mut connection_file).await?;
        Ok::<_, NotebookError>((session, info))
    })?;
    drop(info_file);
    let info = KernelInfo {
        backend: KernelBackend::Jupyter,
        env: env.clone(),
    };
    KernelHandle::spawn(info, "ros-kernel-jupyter", move |cmds| {
        runtime.block_on(run(session, cmds));
        drop(connection_file);
    })
}

async fn connect(
    env: &PythonEnv,
    cwd: &Path,
    info: &ConnectionInfo,
    file: &mut tempfile::NamedTempFile,
) -> Result<Session> {
    let json = serde_json::to_vec(info).map_err(kernel_err)?;
    std::io::Write::write_all(file, &json)?;
    std::io::Write::flush(file)?;
    let mut child = tokio::process::Command::new(&env.id)
        .args(["-m", "ipykernel_launcher", "-f"])
        .arg(file.path())
        .current_dir(cwd)
        .env("MPLBACKEND", "module://matplotlib_inline.backend_inline")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| NotebookError::Kernel(format!("cannot start {}: {e}", env.id)))?;
    let session_id = uuid::Uuid::new_v4().to_string();
    let identity = peer_identity_for_session(&session_id).map_err(kernel_err)?;
    let iopub = create_client_iopub_connection(info, "", &session_id)
        .await
        .map_err(kernel_err)?;
    let mut shell = create_client_shell_connection_with_identity(info, &session_id, identity)
        .await
        .map_err(kernel_err)?;
    let control = create_client_control_connection(info, &session_id)
        .await
        .map_err(kernel_err)?;
    let ready = async {
        shell
            .send(JupyterMessage::new(KernelInfoRequest {}, None))
            .await
            .map_err(kernel_err)?;
        loop {
            let reply = shell.read().await.map_err(kernel_err)?;
            if matches!(reply.content, JupyterMessageContent::KernelInfoReply(_)) {
                return Ok::<(), NotebookError>(());
            }
        }
    };
    tokio::select! {
        r = tokio::time::timeout(READY_TIMEOUT, ready) => {
            match r {
                Ok(Ok(())) => {}
                Ok(Err(e)) => return Err(e),
                Err(_) => return Err(NotebookError::Kernel("the kernel did not answer within 60 s".into())),
            }
        }
        status = child.wait() => {
            let mut stderr = String::new();
            if let Some(mut pipe) = child.stderr.take() {
                let _ = tokio::io::AsyncReadExt::read_to_string(&mut pipe, &mut stderr).await;
            }
            let tail: String = stderr.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
            return Err(NotebookError::Kernel(format!(
                "ipykernel exited ({}): {tail}",
                status.map_or_else(|e| e.to_string(), |s| s.to_string())
            )));
        }
    }
    // Keep the kernel's stderr pipe drained so it never blocks on a full buffer.
    if let Some(mut pipe) = child.stderr.take() {
        tokio::spawn(async move {
            let mut sink = tokio::io::sink();
            let _ = tokio::io::copy(&mut pipe, &mut sink).await;
        });
    }
    Ok(Session {
        shell,
        iopub,
        control,
        child,
    })
}

fn finish(run: Running) {
    (run.exec.sink)(KernelEvent::Status {
        state: KernelState::Idle,
    });
    (run.exec.sink)(KernelEvent::Done {
        cell_id: run.exec.cell_id,
        execution_count: run.count,
        ok: run.ok,
    });
}

fn fail(exec: Execution, message: &str) {
    (exec.sink)(KernelEvent::Done {
        cell_id: exec.cell_id,
        execution_count: None,
        ok: false,
    });
    (exec.sink)(KernelEvent::Exited {
        message: Some(message.to_owned()),
    });
}

async fn begin(s: &mut Session, exec: Execution) -> Option<Running> {
    let request = JupyterMessage::new(
        ExecuteRequest {
            code: exec.code.clone(),
            silent: false,
            store_history: true,
            user_expressions: None,
            allow_stdin: false,
            stop_on_error: true,
        },
        None,
    );
    let msg_id = request.header.msg_id.clone();
    match s.shell.send(request).await {
        Ok(()) => {
            (exec.sink)(KernelEvent::Status {
                state: KernelState::Busy,
            });
            Some(Running {
                exec,
                msg_id,
                count: None,
                ok: true,
            })
        }
        Err(e) => {
            fail(exec, &e.to_string());
            None
        }
    }
}

async fn run(mut s: Session, mut cmds: Commands) {
    let mut queue: VecDeque<Execution> = VecDeque::new();
    let mut current: Option<Running> = None;
    let exit_message = loop {
        if current.is_none()
            && let Some(next) = queue.pop_front()
        {
            current = begin(&mut s, next).await;
            continue;
        }
        tokio::select! {
            cmd = cmds.recv() => match cmd {
                Some(Command::Execute(exec)) => queue.push_back(exec),
                Some(Command::Interrupt) => {
                    queue.clear();
                    let _ = s.control.send(JupyterMessage::new(InterruptRequest {}, None)).await;
                }
                Some(Command::Shutdown) | None => break None,
            },
            msg = s.iopub.read(), if current.is_some() => {
                let Ok(msg) = msg else { continue };
                let Some(run) = current.as_mut() else { continue };
                if msg.parent_header.as_ref().map(|h| h.msg_id.as_str()) != Some(run.msg_id.as_str()) {
                    continue;
                }
                match &msg.content {
                    JupyterMessageContent::ExecuteInput(input) => {
                        run.count = u32::try_from(input.execution_count.value()).ok();
                    }
                    JupyterMessageContent::ClearOutput(c) => {
                        (run.exec.sink)(KernelEvent::ClearOutput { cell_id: run.exec.cell_id.clone(), wait: c.wait });
                    }
                    JupyterMessageContent::Status(st) if st.execution_state == ExecutionState::Idle => {
                        // The matching execute_reply is on the shell socket; read it so the
                        // socket does not back up.
                        let _ = tokio::time::timeout(REPLY_TIMEOUT, s.shell.read()).await;
                        if let Some(done) = current.take() {
                            finish(done);
                        }
                    }
                    content => {
                        if let Some(output) = to_output(content) {
                            if output.get("output_type") == Some(&json!("error")) {
                                run.ok = false;
                            }
                            (run.exec.sink)(KernelEvent::Output { cell_id: run.exec.cell_id.clone(), output });
                        }
                    }
                }
            },
            status = s.child.wait() => {
                break Some(format!("the kernel process ended ({})", status.map_or_else(|e| e.to_string(), |st| st.to_string())));
            }
        }
    };
    let message = exit_message.unwrap_or_else(|| "the kernel was shut down".into());
    if let Some(run) = current.take() {
        fail(run.exec, &message);
    }
    for exec in queue.drain(..) {
        fail(exec, &message);
    }
    let _ = s
        .control
        .send(JupyterMessage::new(
            ShutdownRequest { restart: false },
            None,
        ))
        .await;
    if tokio::time::timeout(EXIT_GRACE, s.child.wait())
        .await
        .is_err()
    {
        let _ = s.child.kill().await;
    }
}
