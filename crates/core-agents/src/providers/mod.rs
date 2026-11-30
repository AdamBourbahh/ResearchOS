//! API provider adapters (all implement [`crate::AgentAdapter`] over HTTP + SSE).

pub mod anthropic;
pub mod gemini;
pub mod openai_compat;

pub use anthropic::Anthropic;
pub use gemini::Gemini;
pub use openai_compat::OpenAiCompat;
