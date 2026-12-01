//! Planner benchmark: 5 workspaces x 500 tasks. Times the cross-workspace `today()` and
//! `tasks()` reads without a cache (file scan) and with the SQLite cache. Budget: < 50 ms.
//!
//! `cargo run --release -p core-storage --example planner_bench`

use std::fmt::Write as _;
use std::fs;
use std::time::Instant;

use core_domain::WorkspaceId;
use core_domain::planner::{BlockKind, ScheduleBlock, TaskQuery};
use core_planner::date;
use core_storage::{Index, planner};

const WORKSPACES: usize = 5;
const TASKS: usize = 500;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn median(mut runs: Vec<f64>) -> f64 {
    runs.sort_by(f64::total_cmp);
    runs[runs.len() / 2]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dirs: Vec<_> = (0..WORKSPACES)
        .map(|_| tempfile::tempdir())
        .collect::<Result<_, _>>()?;
    let mut roots = Vec::new();
    for (w, dir) in dirs.iter().enumerate() {
        let tasks = dir.path().join("planner/tasks");
        fs::create_dir_all(&tasks)?;
        for i in 0..TASKS {
            let day = 1 + (i % 28);
            let mut text = format!(
                "---\ntype: task\ntitle: \"Task {i} of workspace {w}\"\nstatus: {}\nkind: task\npriority: normal\ndue: 2026-11-{day:02}\ndueTime: \"18:00\"\nsubject: \"Math\"\n---\n\nSome body text for the task.\n\n",
                if i % 5 == 0 { "done" } else { "open" }
            );
            for c in 0..4 {
                let _ = writeln!(text, "- [ ] step {c}");
            }
            fs::write(tasks.join(format!("task-{i}.md")), text)?;
        }
        for day in 1..=5 {
            planner::upsert_block(
                dir.path(),
                ScheduleBlock {
                    id: String::new(),
                    subject: Some("Math".into()),
                    kind: BlockKind::Class,
                    title: None,
                    room: None,
                    day,
                    start: "09:00".into(),
                    end: "10:00".into(),
                    from: None,
                    until: None,
                    component: None,
                    task: None,
                },
                false,
            )?;
        }
        roots.push((
            format!("ws{w}").parse::<WorkspaceId>()?,
            dir.path().to_path_buf(),
        ));
    }
    let now = date::local_ms("2026-11-16", 10 * 60, 60).ok_or("bad date")?;
    let query = TaskQuery::default();

    let run = |label: &str| {
        let today: Vec<f64> = (0..9)
            .map(|_| {
                let t = Instant::now();
                let view = planner::today(&roots, now, 60);
                assert!(view.skipped.is_empty());
                ms(t)
            })
            .collect();
        let list: Vec<f64> = (0..9)
            .map(|_| {
                let t = Instant::now();
                let (b, _) = planner::tasks(&query, &roots, "2026-11-16");
                assert!(!b.is_empty());
                ms(t)
            })
            .collect();
        println!(
            "{label:<12} today() p50 {:6.1} ms   tasks() p50 {:6.1} ms",
            median(today),
            median(list)
        );
    };

    run("file scan");
    let t = Instant::now();
    for (_, root) in &roots {
        let idx = Index::open(root)?;
        idx.full_scan(&mut |_, _| {})?;
    }
    println!(
        "indexing {} task files: {:.0} ms",
        WORKSPACES * TASKS,
        ms(t)
    );
    run("sqlite cache");
    Ok(())
}
