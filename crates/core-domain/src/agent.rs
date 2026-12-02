//! Pinned agent context and the token usage CLI agents report.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::EntityRef;

/// An explicitly pinned piece of context (file, run, SOTA table, PDF highlight).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextChip {
    pub target: EntityRef,
    pub label: String,
    /// Rust-side pre-send token estimate for this chip.
    pub est_tokens: u32,
}

/// Cumulative usage; cost in micro-USD to avoid float drift in the ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TokenUsage {
    #[ts(type = "number")]
    pub input: u64,
    #[ts(type = "number")]
    pub output: u64,
    #[ts(type = "number")]
    pub cache_read: u64,
    #[ts(type = "number")]
    pub cache_write: u64,
    #[ts(type = "number")]
    pub cost_micro_usd: u64,
}

impl TokenUsage {
    pub fn add(&mut self, other: &Self) {
        self.input = self.input.saturating_add(other.input);
        self.output = self.output.saturating_add(other.output);
        self.cache_read = self.cache_read.saturating_add(other.cache_read);
        self.cache_write = self.cache_write.saturating_add(other.cache_write);
        self.cost_micro_usd = self.cost_micro_usd.saturating_add(other.cost_micro_usd);
    }

    /// Share of prompt tokens served from the provider's prompt cache (0..=1).
    pub fn cache_hit_ratio(&self) -> f64 {
        let prompt = self.input + self.cache_read + self.cache_write;
        if prompt == 0 {
            0.0
        } else {
            self.cache_read as f64 / prompt as f64
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_accumulates_and_ratio() {
        let mut u = TokenUsage::default();
        assert_eq!(u.cache_hit_ratio(), 0.0);
        u.add(&TokenUsage {
            input: 100,
            output: 50,
            cache_read: 300,
            cache_write: 100,
            cost_micro_usd: 1_250,
        });
        u.add(&TokenUsage {
            input: u64::MAX,
            ..TokenUsage::default()
        });
        assert_eq!(u.input, u64::MAX);
        assert_eq!(u.cost_micro_usd, 1_250);
        let v = TokenUsage {
            input: 100,
            cache_read: 300,
            cache_write: 100,
            ..TokenUsage::default()
        };
        assert!((v.cache_hit_ratio() - 0.6).abs() < 1e-12);
    }
}
