//! Model prices (micro-USD per million tokens) and integer cost arithmetic.
//!
//! Built-ins cover Anthropic models; any model can be priced or re-priced per workspace in
//! `.researchos/agents/pricing.toml`:
//! ```toml
//! [models."gpt-5"]
//! input = 1.25        # USD per MTok
//! output = 10.0
//! cache_read = 0.125  # optional, defaults to `input`
//! cache_write = 1.25  # optional, defaults to `input`
//! ```

use std::collections::HashMap;
use std::path::Path;

use core_domain::{ModelPrice, TokenUsage};
use serde::Deserialize;

pub const PRICING_FILE: &str = ".researchos/agents/pricing.toml";

/// Built-in Anthropic catalogue: (id, label, input, output, cache_read) in micro-USD/MTok.
/// Cache writes (5-minute TTL) cost 1.25x input for every model.
pub(crate) const ANTHROPIC_MODELS: &[(&str, &str, u64, u64, u64)] = &[
    (
        "claude-opus-5-5",
        "Claude Opus 5.5",
        4_000_000,
        20_000_000,
        200_000,
    ),
    (
        "claude-sonnet-5-5",
        "Claude Sonnet 5.5",
        2_000_000,
        10_000_000,
        100_000,
    ),
    (
        "claude-haiku-5-5",
        "Claude Haiku 5.5",
        100_000,
        500_000,
        10_000,
    ),
    (
        "claude-fable-5-2",
        "Claude Fable 5.2",
        8_000_000,
        40_000_000,
        200_000,
    ),
    (
        "claude-opus-5",
        "Claude Opus 5",
        5_000_000,
        25_000_000,
        500_000,
    ),
];

/// Built-in price for a model id, if known.
pub fn builtin_price(model: &str) -> Option<ModelPrice> {
    ANTHROPIC_MODELS
        .iter()
        .find(|m| m.0 == model)
        .map(|&(_, _, input, output, cache_read)| ModelPrice {
            input,
            output,
            cache_write: input + input / 4,
            cache_read,
        })
}

/// Cost of `usage` in micro-USD, rounded half up (one rounding over the exact sum).
pub fn cost_micro_usd(usage: &TokenUsage, price: &ModelPrice) -> u64 {
    let part = |tokens: u64, per_mtok: u64| u128::from(tokens) * u128::from(per_mtok);
    let pico = part(usage.input, price.input)
        + part(usage.output, price.output)
        + part(usage.cache_read, price.cache_read)
        + part(usage.cache_write, price.cache_write);
    u64::try_from((pico + 500_000) / 1_000_000).unwrap_or(u64::MAX)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PricingError {
    #[error("cannot read {PRICING_FILE}: {0}")]
    Io(String),
    #[error("invalid {PRICING_FILE}: {0}")]
    Parse(String),
}

/// USD per MTok (float, from config) to micro-USD per MTok, rounded half up.
pub fn usd_per_mtok_to_micro(usd: f64) -> Result<u64, PricingError> {
    if !usd.is_finite() || usd < 0.0 || usd > 1.0e6 {
        return Err(PricingError::Parse(format!("price out of range: {usd}")));
    }
    // In range [0, 1e12] after scaling, so the cast is exact for integers and never saturates.
    Ok((usd * 1_000_000.0 + 0.5).floor() as u64)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PriceToml {
    input: f64,
    output: f64,
    cache_write: Option<f64>,
    cache_read: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PricingToml {
    #[serde(default)]
    models: HashMap<String, PriceToml>,
}

/// Built-ins plus workspace overrides (overrides win).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PriceTable {
    overrides: HashMap<String, ModelPrice>,
}

impl PriceTable {
    /// Built-in prices only.
    pub fn builtin() -> Self {
        Self::default()
    }

    /// Parses the contents of `pricing.toml`.
    pub fn parse(text: &str) -> Result<Self, PricingError> {
        let raw: PricingToml =
            toml::from_str(text).map_err(|e| PricingError::Parse(e.to_string()))?;
        let mut overrides = HashMap::with_capacity(raw.models.len());
        for (id, p) in raw.models {
            let input = usd_per_mtok_to_micro(p.input)?;
            let price = ModelPrice {
                input,
                output: usd_per_mtok_to_micro(p.output)?,
                cache_write: p
                    .cache_write
                    .map(usd_per_mtok_to_micro)
                    .transpose()?
                    .unwrap_or(input),
                cache_read: p
                    .cache_read
                    .map(usd_per_mtok_to_micro)
                    .transpose()?
                    .unwrap_or(input),
            };
            overrides.insert(id, price);
        }
        Ok(Self { overrides })
    }

    /// Loads `<root>/.researchos/agents/pricing.toml`; a missing file means built-ins only.
    pub fn load(workspace_root: &Path) -> Result<Self, PricingError> {
        match std::fs::read_to_string(workspace_root.join(PRICING_FILE)) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::builtin()),
            Err(e) => Err(PricingError::Io(e.to_string())),
        }
    }

    pub fn price(&self, model: &str) -> Option<ModelPrice> {
        self.overrides
            .get(model)
            .copied()
            .or_else(|| builtin_price(model))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_prices() {
        let p = builtin_price("claude-opus-5-5").expect("known");
        assert_eq!(
            p,
            ModelPrice {
                input: 4_000_000,
                output: 20_000_000,
                cache_write: 5_000_000,
                cache_read: 200_000
            }
        );
        let h = builtin_price("claude-haiku-5-5").expect("known");
        assert_eq!((h.cache_read, h.cache_write), (10_000, 125_000));
        assert_eq!(
            builtin_price("claude-opus-5").map(|p| p.cache_write),
            Some(6_250_000)
        );
        assert_eq!(builtin_price("gpt-5"), None);
    }

    #[test]
    fn cost_matches_hand_computed_values() {
        let opus = builtin_price("claude-opus-5-5").expect("known");
        // 1000 in * $4 + 500 out * $20 + 10_000 read * $0.20 + 2000 write * $5 per MTok
        // = 4000 + 10_000 + 2000 + 10_000 micro-USD = 26_000.
        let u = TokenUsage {
            input: 1000,
            output: 500,
            cache_read: 10_000,
            cache_write: 2000,
            cost_micro_usd: 0,
        };
        assert_eq!(cost_micro_usd(&u, &opus), 26_000);
        // Haiku: 3 input tokens * 0.1 = 0.3 micro -> 0; 5 -> 0.5 -> rounds half up to 1.
        let haiku = builtin_price("claude-haiku-5-5").expect("known");
        let tiny = |input| TokenUsage {
            input,
            ..TokenUsage::default()
        };
        assert_eq!(cost_micro_usd(&tiny(3), &haiku), 0);
        assert_eq!(cost_micro_usd(&tiny(5), &haiku), 1);
        assert_eq!(cost_micro_usd(&tiny(15), &haiku), 2);
        // One rounding over the sum: 3 in (0.3) + 1 out (0.5) = 0.8 -> 1.
        let u = TokenUsage {
            input: 3,
            output: 1,
            ..TokenUsage::default()
        };
        assert_eq!(cost_micro_usd(&u, &haiku), 1);
        let huge = TokenUsage {
            output: u64::MAX,
            ..TokenUsage::default()
        };
        assert!(cost_micro_usd(&huge, &opus) > 0);
    }

    #[test]
    fn usd_conversion_rounds_half_up() {
        assert_eq!(usd_per_mtok_to_micro(1.25).expect("ok"), 1_250_000);
        assert_eq!(usd_per_mtok_to_micro(0.0000006).expect("ok"), 1);
        assert_eq!(usd_per_mtok_to_micro(0.000002).expect("ok"), 2);
        assert_eq!(usd_per_mtok_to_micro(0.0000004).expect("ok"), 0);
        assert!(usd_per_mtok_to_micro(-1.0).is_err());
        assert!(usd_per_mtok_to_micro(f64::NAN).is_err());
    }

    #[test]
    fn overrides_parse_and_win() {
        let t = PriceTable::parse(
            r#"
            [models."gpt-5"]
            input = 1.25
            output = 10.0
            cache_read = 0.125

            [models."claude-opus-5-5"]
            input = 3.0
            output = 15.0
            cache_write = 3.75
            cache_read = 0.3
            "#,
        )
        .expect("parse");
        let g = t.price("gpt-5").expect("priced");
        assert_eq!(
            (g.input, g.output, g.cache_read, g.cache_write),
            (1_250_000, 10_000_000, 125_000, 1_250_000)
        );
        assert_eq!(t.price("claude-opus-5-5").map(|p| p.input), Some(3_000_000));
        assert_eq!(
            t.price("claude-sonnet-5-5").map(|p| p.input),
            Some(2_000_000)
        );
        assert_eq!(PriceTable::builtin().price("gpt-5"), None);
        assert!(PriceTable::parse("[models.x]\ninput = 1.0\n").is_err());
        assert!(PriceTable::parse("[models.x]\ninput = -1.0\noutput = 1.0\n").is_err());
    }

    #[test]
    fn load_missing_and_present_file() {
        let dir = tempfile::tempdir().expect("tmp");
        assert_eq!(
            PriceTable::load(dir.path()).expect("load"),
            PriceTable::builtin()
        );
        let path = dir.path().join(PRICING_FILE);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(
            &path,
            "[models.\"deepseek-chat\"]\ninput = 0.27\noutput = 1.1\n",
        )
        .expect("write");
        let t = PriceTable::load(dir.path()).expect("load");
        assert_eq!(t.price("deepseek-chat").map(|p| p.output), Some(1_100_000));
        std::fs::write(&path, "not toml [").expect("write");
        assert!(matches!(
            PriceTable::load(dir.path()),
            Err(PricingError::Parse(_))
        ));
    }
}
