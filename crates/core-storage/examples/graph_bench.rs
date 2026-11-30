//! Graph benchmark: 5k synthetic notes with ~3 wikilinks each (about 15k edges), then
//! timings for `graph()` (global + local), backlinks, resolve and completion.
//!
//! `cargo run --release -p core-storage --example graph_bench`

use std::fmt::Write as _;
use std::fs;
use std::time::Instant;

use core_domain::{CompletionKind, CompletionQuery, GraphScope, NoteId};
use core_storage::Index;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const NOTES: usize = 5_000;
    const LINKS_PER_NOTE: usize = 3;
    let dir = tempfile::tempdir()?;
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);

    for i in 0..NOTES {
        let sub = dir.path().join(format!("topic{:02}", i % 40));
        if i < 40 {
            fs::create_dir_all(&sub)?;
        }
        let mut text = format!("# Note number {i}\n\n");
        for _ in 0..LINKS_PER_NOTE {
            // Preferential attachment-ish: low ids are linked more often.
            let a = rng.below(NOTES);
            let b = rng.below(NOTES);
            let target = a.min(b);
            let _ = write!(text, "see [[note{target}]] and ");
        }
        text.push_str("some more words for the body.\n");
        fs::write(sub.join(format!("note{i}.md")), text)?;
    }

    let idx = Index::open(dir.path())?;
    let t = Instant::now();
    let stats = idx.full_scan(&mut |_, _| {})?;
    println!("full_scan: {:.0} ms ({} notes)", ms(t), stats.notes);

    // Stems are not unique across folders here (note{i} is), so links resolve by stem.
    let g = idx.graph(&GraphScope::Global)?; // warm-up
    let mut times = Vec::new();
    for _ in 0..7 {
        let t = Instant::now();
        let g = idx.graph(&GraphScope::Global)?;
        times.push(ms(t));
        std::hint::black_box(&g);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "graph(global): {} nodes, {} edges, truncated={}: median {:.1} ms  min {:.1} ms  max {:.1} ms",
        g.nodes.len(),
        g.edges.len(),
        g.truncated,
        times[times.len() / 2],
        times[0],
        times[times.len() - 1]
    );

    let hub: NoteId = "topic00/note0".parse()?;
    let t = Instant::now();
    let local = idx.graph(&GraphScope::Local {
        note: hub.clone(),
        depth: 2,
    })?;
    println!(
        "graph(local depth 2 of hub): {} nodes in {:.1} ms",
        local.nodes.len(),
        ms(t)
    );

    let t = Instant::now();
    let bl = idx.backlinks(&hub)?;
    println!("backlinks(hub): {} in {:.2} ms", bl.len(), ms(t));
    let t = Instant::now();
    let um = idx.unlinked_mentions(&hub, 50)?;
    println!("unlinked_mentions(hub): {} in {:.2} ms", um.len(), ms(t));
    let t = Instant::now();
    let r = idx.resolve("note1234")?;
    println!(
        "resolve: {:?} in {:.3} ms",
        r.map(|id| id.to_string()),
        ms(t)
    );
    let t = Instant::now();
    let c = idx.complete(&CompletionQuery {
        kind: CompletionKind::Note,
        prefix: "note num 12".into(),
        limit: 20,
    })?;
    println!("complete: {} items in {:.2} ms", c.len(), ms(t));
    Ok(())
}
