//! Local CLI agents: PTY/structured bridges for claude, codex, aider and agy, the
//! Workspace Assistant's prompt composition and history, and pinned-context rendering.
//! No Tauri dependency: `src-tauri` wraps these in thin commands.

pub mod assistant;
pub mod cli;
pub mod context;

pub use context::{ContextComposer, ContextError, ContextSource};
