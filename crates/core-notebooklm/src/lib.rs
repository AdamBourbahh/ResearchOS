//! ALL-IN-ONE Gemini Notebook (NotebookLM) bridge.
//!
//! * [`nlm`]: typed wrapper over the `nlm` CLI's `--json` output (auth, notebooks, sources,
//!   grounded queries, Studio artifacts).
//! * [`binding`]: the workspace's notebook link in `.researchos/notebooklm.json` and
//!   SHA-256 based source sync.
//! * [`agent_context`]: `.researchos/agent_context/` text extracts (PDF pages, notebooks
//!   without base64, table schemas) for NotebookLM uploads and local CLI agents.
//! * [`runner`]: child processes, tracked so they can be killed on close.

pub mod agent_context;
pub mod binding;
pub mod citation;
pub mod nlm;
pub mod runner;

pub use agent_context::{AGENT_CONTEXT_DIR, AgentContext};
pub use binding::HashCache;
pub use nlm::{Nlm, NlmError, artifact_extension};
pub use runner::{Children, ProcessRunner, RunOutput, Runner};
