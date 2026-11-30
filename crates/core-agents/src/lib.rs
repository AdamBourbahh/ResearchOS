//! Agent hub core. API providers implement [`adapter::AgentAdapter`] and stream
//! [`core_domain::AgentEvent`]s; CLI bridges and the MCP server live alongside.
//! No Tauri dependency: `src-tauri` wraps these in thin commands.

pub mod adapter;
pub mod cli;

pub use adapter::{AgentAdapter, AgentError, CompletedTurn, PreparedRequest, SystemBlock};
