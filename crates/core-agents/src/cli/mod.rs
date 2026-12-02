//! Local CLI agent bridges (claude, codex, aider and custom templates).
//!
//! * [`templates`]: built-in and workspace templates, PATH resolution.
//! * [`trust`]: per-install trust store; nothing spawns until the user trusted the exact
//!   argv (and workspace env) for that workspace.
//! * [`argv`]: per-element placeholder substitution and the Windows script-shim launcher
//!   (never a shell command line built from untrusted text).
//! * [`stream`]: JSON-lines parsers (Claude Code `stream-json`, Codex `exec --json`).
//! * [`process`]: PTY (terminal) and piped (structured) processes, kill of whole trees.

pub mod argv;
pub mod process;
pub mod stream;
pub mod templates;
pub mod trust;

pub use argv::{CommandPlan, Interpreters, ProgramKind, SpawnVars, batch_quote, plan_command};
pub use process::{CliProcesses, SpawnRequest, kill_tree};
pub use stream::{StructuredParser, Utf8Carry};
pub use templates::{
    AGY, CLAUDE_EDITOR, CLAUDE_VERIFIER, CUSTOM_TEMPLATES_PATH, builtin_templates, find_template,
    list_templates, load_custom_templates, mode_argv, resolve_program, user_bin_dirs,
};
pub use trust::{TrustStore, template_digest};

use core_domain::{IpcError, IpcErrorCode};

#[derive(Debug, thiserror::Error)]
pub enum CliError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid CLI template file: {0}")]
    Config(String),
    #[error("unknown CLI template {0:?}")]
    UnknownTemplate(String),
    #[error("CLI template {0:?} is not trusted for this workspace")]
    Untrusted(String),
    #[error("program {0:?} was not found on PATH")]
    Unavailable(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("argument cannot be passed safely: {0}")]
    UnsafeArgument(String),
    #[error("terminal error: {0}")]
    Pty(String),
    #[error("no running CLI process {0}")]
    NotRunning(u64),
}

impl From<CliError> for IpcError {
    fn from(e: CliError) -> Self {
        let code = match &e {
            CliError::Io(_) | CliError::Pty(_) => IpcErrorCode::Io,
            CliError::Config(_) => IpcErrorCode::Parse,
            CliError::UnknownTemplate(_) | CliError::NotRunning(_) => IpcErrorCode::NotFound,
            CliError::Untrusted(_)
            | CliError::Unavailable(_)
            | CliError::Unsupported(_)
            | CliError::UnsafeArgument(_) => IpcErrorCode::InvalidInput,
        };
        IpcError::new(code, e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_map_to_ipc_codes() {
        let e: IpcError = CliError::Untrusted("claude".into()).into();
        assert_eq!(e.code, IpcErrorCode::InvalidInput);
        assert!(e.message.contains("not trusted"));
        let e: IpcError = CliError::NotRunning(3).into();
        assert_eq!(e.code, IpcErrorCode::NotFound);
        let e: IpcError = CliError::Config("bad".into()).into();
        assert_eq!(e.code, IpcErrorCode::Parse);
    }
}
