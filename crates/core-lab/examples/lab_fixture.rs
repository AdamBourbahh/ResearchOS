//! A disposable eight-run lab workspace for app E2E and performance probes.
use std::{
    fs,
    io::{BufWriter, Write},
    path::PathBuf,
};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("expected output directory")?,
    );
    let rows = std::env::args()
        .nth(2)
        .map_or(Ok(1_000_000), |v| v.parse::<usize>())?;
    if root.exists() {
        return Err("fixture output must not already exist".into());
    }
    for d in [".researchos", "notes", "hypotheses", "experiments"] {
        fs::create_dir_all(root.join(d))?;
    }
    fs::write(
        root.join(".researchos/workspace.toml"),
        "version = 1\nname = \"Lab acceptance\"\nkind = \"research\"\n",
    )?;
    fs::write(
        root.join("hypotheses/H-01.md"),
        "---\nid: H-01\nstatement: Warmup reduces loss spikes\nstatus: testing\nsuccessCriteria: [Peak loss below 4]\n---\n\nEvidence from eight seeds.\n",
    )?;
    fs::write(
        root.join("notes/lab-report.md"),
        "# Lab report\n\n![[hypothesis:H-01]]\n\n![[chart:run-1.csv,run-2.csv|metric=loss|smooth=0.5]]\n\nObservations follow the live views.\n",
    )?;
    for run in 1..=8 {
        let mut f = BufWriter::new(fs::File::create(
            root.join(format!("experiments/run-{run}.csv")),
        )?);
        writeln!(f, "step,time,loss,accuracy")?;
        for i in 0..rows {
            writeln!(
                f,
                "{i},{:.3},{:.6},{:.6}",
                i as f64 * 0.1,
                4. / (1. + i as f64 / 5000.) + (i as f64 / 1000. + run as f64).sin() * 0.1,
                1. - 1. / (1. + i as f64 / 5000.)
            )?;
        }
        f.flush()?;
        fs::write(
            root.join(format!("experiments/run-{run}.meta.json")),
            format!(
                r#"{{"name":"Seed {run}","status":"completed","hyperparams":{{"seed":{run},"lr":{}}},"hypothesis":"H-01","gitSha":"abc123","startedAt":1800000000000,"endedAt":1800000060000}}"#,
                run as f64 * 0.0001
            ),
        )?;
    }
    println!("{}: 8 runs x {rows} points", root.display());
    Ok(())
}
