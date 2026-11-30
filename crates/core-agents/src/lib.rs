//! Agent hub core. API providers implement [`adapter::AgentAdapter`] and stream
//! [`core_domain::AgentEvent`]s; CLI bridges and the MCP server live alongside.
//! No Tauri dependency: `src-tauri` wraps these in thin commands.

pub mod adapter;
pub mod cli;
pub mod context;
pub mod http;
pub mod hub;
pub mod keystore;
pub mod ledger;
pub mod pricing;
pub mod providers;
pub mod sessions;
pub mod sse;
pub mod tokens;

#[cfg(test)]
mod testkit;

pub use adapter::{AgentAdapter, AgentError, CompletedTurn, PreparedRequest, SystemBlock};
pub use context::{ContextComposer, ContextError, ContextSource};
pub use hub::{AgentHub, BaseUrls, CompatEndpoint, HubError};
pub use keystore::{InMemoryStore, KeyringStore, Secret, SecretStore, WithEnvFallback};
pub use ledger::{Ledger, LedgerEntry};
pub use pricing::PriceTable;
pub use sessions::SessionStore;
