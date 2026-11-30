//! Offline token estimator: tiktoken `o200k_base` counts, scaled per provider.
//!
//! Exact counts need each provider's own tokenizer (or a network call); this is a fast,
//! deterministic approximation for pre-send estimates. The BPE tables load lazily once.

/// Label shown next to estimates (`ContextEstimate.method`).
pub const METHOD: &str = "o200k\u{2248}";

/// Raw `o200k_base` token count.
pub fn estimate(text: &str) -> u32 {
    if text.is_empty() {
        return 0;
    }
    let n = tiktoken_rs::o200k_base_singleton().count_ordinary(text);
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Multiplier that maps `o200k_base` counts to a provider's tokenizer (measured roughly:
/// Claude's tokenizer yields about 10% more tokens on English prose and code).
pub fn calibration(provider_id: &str) -> f64 {
    if provider_id == "anthropic" { 1.1 } else { 1.0 }
}

/// Calibrated estimate for `provider_id`, rounded up.
pub fn estimate_for(provider_id: &str, text: &str) -> u32 {
    scale(estimate(text), provider_id)
}

/// Applies the provider calibration to a raw count, rounding up.
pub fn scale(raw: u32, provider_id: &str) -> u32 {
    let scaled = (f64::from(raw) * calibration(provider_id)).ceil();
    // `raw` <= u32::MAX and the factor is <= 1.1, so the value fits after clamping.
    scaled.min(f64::from(u32::MAX)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn counts_are_plausible() {
        assert_eq!(estimate(""), 0);
        assert_eq!(estimate("hello"), 1);
        let n = estimate("The quick brown fox jumps over the lazy dog.");
        assert!((8..=12).contains(&n), "{n}");
        assert_eq!(METHOD, "o200k≈");
    }

    #[test]
    fn calibration_per_provider() {
        assert_eq!(calibration("anthropic"), 1.1);
        assert_eq!(calibration("openai"), 1.0);
        assert_eq!(scale(10, "anthropic"), 11);
        assert_eq!(scale(10, "gemini"), 10);
        assert_eq!(scale(1, "anthropic"), 2);
        assert_eq!(scale(u32::MAX, "anthropic"), u32::MAX);
        let text = "fn main() { println!(\"hi\"); }";
        assert!(estimate_for("anthropic", text) >= estimate_for("openai", text));
    }

    /// 100 KB of mixed prose/code must estimate in < 20 ms in release builds
    /// (dependencies build at opt-level 2 in dev too; debug budget is looser).
    #[test]
    fn estimates_100kb_fast() {
        let unit = "Attention is all you need: softmax(QK^T / sqrt(d_k)) V. \
                    for (i, x) in xs.iter().enumerate() { acc += x * w[i]; }\n";
        let text = unit.repeat(100_000 / unit.len() + 1);
        estimate("warm up the lazy tables");
        let t0 = Instant::now();
        let n = estimate(&text);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(n > 10_000, "{n}");
        let budget = if cfg!(debug_assertions) { 200.0 } else { 20.0 };
        assert!(ms < budget, "100 KB took {ms:.2} ms");
        println!("estimate(100 KB) = {n} tokens in {ms:.2} ms");
    }
}
