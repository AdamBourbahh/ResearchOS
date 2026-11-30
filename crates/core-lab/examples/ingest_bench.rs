use std::{
    fs,
    io::{BufWriter, Write},
    sync::atomic::AtomicBool,
    time::Instant,
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("million.csv");
    let mut f = BufWriter::new(fs::File::create(&path)?);
    writeln!(f, "step,loss,accuracy")?;
    for i in 0..1_000_000 {
        writeln!(
            f,
            "{i},{:.6},{:.6}",
            1. / (1. + i as f64 / 1000.),
            i as f64 / 1_000_000.
        )?;
    }
    f.flush()?;
    drop(f);
    let mut times = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        let d = core_lab::ingest(&path, None, &AtomicBool::new(false))?;
        assert_eq!(d.rows, 1_000_000);
        times.push(start.elapsed().as_secs_f64() * 1000.);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "CSV 1M rows / 3 columns: median {:.1} ms, max {:.1} ms (budget <300 ms)",
        times[3], times[6]
    );
    Ok(())
}
