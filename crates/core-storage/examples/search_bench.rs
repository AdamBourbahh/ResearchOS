//! Search benchmark: 50k synthetic notes, full scan, then 1,000 mixed queries; then the
//! same 50k notes split over 5 workspaces of a library, searched together.
//!
//! `cargo run --release -p core-storage --example search_bench`

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::Instant;

use core_domain::{SearchHit, SearchQuery};
use core_storage::Index;
use core_storage::library_index::{self, LibraryIndexes, PeerSpec};

const WORDS: &[&str] = &[
    "attention",
    "transformer",
    "gradient",
    "optimizer",
    "residual",
    "network",
    "embedding",
    "diffusion",
    "latent",
    "policy",
    "reward",
    "agent",
    "reinforcement",
    "language",
    "model",
    "scaling",
    "law",
    "dataset",
    "benchmark",
    "evaluation",
    "ablation",
    "regularization",
    "dropout",
    "normalization",
    "batch",
    "layer",
    "convolution",
    "pooling",
    "sparse",
    "dense",
    "kernel",
    "quantization",
    "distillation",
    "retrieval",
    "generation",
    "contrastive",
    "supervised",
    "unsupervised",
    "pretraining",
    "finetuning",
    "alignment",
    "safety",
    "memory",
    "context",
    "window",
    "tokenizer",
    "vocabulary",
    "sampling",
    "temperature",
    "entropy",
    "variance",
    "bias",
    "loss",
    "curve",
    "learning",
    "rate",
    "schedule",
    "warmup",
    "decay",
    "momentum",
    "adam",
    "sgd",
    "hessian",
    "curvature",
    "manifold",
    "topology",
    "graph",
    "node",
    "edge",
    "message",
    "passing",
    "spectral",
    "fourier",
    "wavelet",
    "signal",
    "noise",
    "robust",
    "adversarial",
    "federated",
    "privacy",
    "causal",
    "inference",
    "bayesian",
    "prior",
    "posterior",
    "kernel",
    "gaussian",
    "process",
    "mixture",
    "expert",
    "routing",
    "pruning",
];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn word(&mut self) -> &'static str {
        WORDS[(self.next() % WORDS.len() as u64) as usize]
    }
    /// Zipf-like skew over a large vocabulary (common words are common, most are rare).
    fn body_word<'a>(&mut self, vocab: &'a [String]) -> &'a str {
        let u = (self.next() % 1_000_000) as f64 / 1_000_000.0;
        &vocab[((vocab.len() as f64) * u * u * u) as usize]
    }
}

fn capitalise(w: &str) -> String {
    let mut c = w.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// `count` synthetic notes in 50 topic folders under `root`.
fn generate(root: &Path, count: usize, rng: &mut Rng, vocab: &[String]) -> std::io::Result<()> {
    for i in 0..count {
        let sub = root.join(format!("topic{:02}", i % 50));
        if i < 50 {
            fs::create_dir_all(&sub)?;
        }
        let title = format!(
            "{} {} {}",
            capitalise(rng.word()),
            rng.word(),
            capitalise(rng.word())
        );
        let mut text = format!("---\ntitle: {title}\n---\n# {title}\n\n");
        for w in 0..80 {
            text.push_str(rng.body_word(vocab));
            text.push(if w % 15 == 14 { '\n' } else { ' ' });
        }
        fs::write(sub.join(format!("note{i}.md")), text)?;
    }
    Ok(())
}

/// Run every query once and print p50/p95/p99 under `label`.
fn measure(
    label: &str,
    queries: &[String],
    search: impl Fn(&SearchQuery) -> core_storage::Result<Vec<SearchHit>>,
) -> Result<(), Box<dyn std::error::Error>> {
    for q in queries.iter().take(20) {
        search(&SearchQuery::new(q.as_str()))?; // warm-up
    }
    let mut times: Vec<f64> = Vec::with_capacity(queries.len());
    let mut slow: Vec<(f64, String)> = Vec::new();
    let mut total_hits = 0;
    for q in queries {
        let t = Instant::now();
        let hits = search(&SearchQuery::new(q.as_str()))?;
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        times.push(ms);
        slow.push((ms, q.clone()));
        total_hits += hits.len();
    }
    slow.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (ms, q) in slow.iter().take(8) {
        println!("  slow: {ms:6.2} ms  {q:?}");
    }
    times.sort_by(f64::total_cmp);
    let pct = |p: f64| times[((times.len() as f64 * p) as usize).min(times.len() - 1)];
    let mut line = String::new();
    write!(
        line,
        "{label} x{}: p50 {:.2} ms  p95 {:.2} ms  p99 {:.2} ms  max {:.2} ms  (avg hits {:.1})",
        times.len(),
        pct(0.50),
        pct(0.95),
        pct(0.99),
        times[times.len() - 1],
        total_hits as f64 / times.len() as f64
    )?;
    println!("{line}");
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const NOTES: usize = 50_000;
    const WORKSPACES: usize = 5;
    let dir = tempfile::tempdir()?;
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);

    let vocab = make_vocab(&mut rng, 6000);
    let started = Instant::now();
    generate(dir.path(), NOTES, &mut rng, &vocab)?;
    println!("generated {NOTES} notes in {:.1?}", started.elapsed());

    let idx = Index::open(dir.path())?;
    let t = Instant::now();
    let stats = idx.full_scan(&mut |_, _| {})?;
    println!("full_scan: {:.2?} ({} notes)", t.elapsed(), stats.notes);
    let t = Instant::now();
    let again = idx.full_scan(&mut |_, _| {})?;
    println!(
        "rescan (unchanged): {:.2?} (indexed {})",
        t.elapsed(),
        again.indexed
    );

    let mut queries = Vec::with_capacity(1000);
    for i in 0..1000 {
        let q = match i % 5 {
            0 => {
                let w = rng.word();
                w[..w.len().min(3 + (rng.next() % 3) as usize)].to_owned()
            }
            1 => format!("{} {}", rng.word(), &rng.word()[..3]),
            2 => format!("{} {} {}", rng.word(), rng.word(), &rng.word()[..2]),
            3 => {
                // Fuzzy fragment: drop vowels from a word.
                rng.word()
                    .chars()
                    .filter(|c| !"aeiou".contains(*c))
                    .collect()
            }
            _ => {
                let w = rng.word();
                let mid = w.len() / 2;
                w[mid - 1..mid + 2].to_owned()
            }
        };
        queries.push(q);
    }
    measure("search", &queries, |q| idx.search(q))?;

    let library = tempfile::tempdir()?;
    let started = Instant::now();
    let roots: Vec<_> = (0..WORKSPACES)
        .map(|w| library.path().join(format!("Subject {w}")))
        .collect();
    for root in &roots {
        generate(root, NOTES / WORKSPACES, &mut rng, &vocab)?;
    }
    let local = Index::open(&roots[0])?;
    local.full_scan(&mut |_, _| {})?;
    let indexes = LibraryIndexes::new();
    let specs: Vec<PeerSpec> = roots[1..]
        .iter()
        .enumerate()
        .map(|(i, root)| PeerSpec {
            id: format!("subject-{i}").parse().expect("workspace id"),
            root: root.clone(),
            name: format!("Subject {}", i + 1),
            subject: None,
        })
        .collect();
    indexes.peers(&specs);
    indexes.wait_idle();
    println!(
        "library: {WORKSPACES} workspaces x {} notes ready in {:.1?}",
        NOTES / WORKSPACES,
        started.elapsed()
    );
    measure("library search", &queries, |q| {
        let peers = indexes.peers(&specs);
        library_index::search(&local, &peers, q)
    })?;
    Ok(())
}

/// Real words first (most frequent), then pseudo-words built from syllables.
fn make_vocab(rng: &mut Rng, size: usize) -> Vec<String> {
    const SYL: &[&str] = &[
        "ka", "to", "mi", "ra", "ne", "lo", "su", "vi", "de", "pa", "ro", "li", "ma", "no", "te",
        "sa", "ki", "bo", "fu", "ze", "gra", "pre", "tri", "con", "dis", "ex", "in", "per",
    ];
    let mut v: Vec<String> = WORDS.iter().map(|w| (*w).to_owned()).collect();
    while v.len() < size {
        let n = 2 + (rng.next() % 3) as usize;
        let w: String = (0..n)
            .map(|_| SYL[(rng.next() % SYL.len() as u64) as usize])
            .collect();
        v.push(w);
    }
    v
}
