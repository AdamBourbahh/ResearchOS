use core_domain::{RunQuery, SeriesRequest};
use core_lab::{Lab, LabWatcher, diff_runs, latex_table};
use core_storage::Index;
use std::{fs, sync::Arc};

#[test]
fn scan_metadata_diff_export_delete_and_rebuild() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    fs::create_dir_all(root.join("experiments/a")).expect("mkdir");
    fs::write(root.join("experiments/a/log.csv"), "step,loss\n0,4\n1,2\n").expect("csv");
    fs::write(root.join("experiments/a/meta.json"), r#"{"name":"Adam_w & test","status":"completed","hyperparams":{"lr":0.01},"hypothesis":"H-01","startedAt":100,"endedAt":200}"#).expect("meta");
    let index = Arc::new(Index::open(root).expect("index"));
    let lab = Lab::new(root, Arc::clone(&index)).expect("lab");
    let h = lab
        .create_hypothesis("Warmup improves loss")
        .expect("create");
    assert_eq!(h.id.as_str(), "H-01");
    let hits = index
        .search(&core_domain::SearchQuery {
            text: "H-01".into(),
            limit: 10,
            kinds: vec![core_domain::SearchKind::Hypothesis],
        })
        .expect("search hypothesis id");
    assert_eq!(hits[0].ref_id, "H-01");
    let page = index.runs(&RunQuery::default()).expect("runs");
    assert_eq!(page.total, 1);
    assert_eq!(page.runs[0].metric("loss").expect("metric").last, Some(2.));
    let h = index.hypothesis(&h.id).expect("hypothesis");
    assert_eq!(h.runs.len(), 1);
    let r: SeriesRequest =
        serde_json::from_str(r#"{"runIds":["a/log.csv"],"metric":"loss","maxPoints":10}"#)
            .expect("request");
    assert_eq!(&lab.series(&r).expect("binary")[..4], b"ROS1");
    assert_eq!(
        index
            .runs(&RunQuery {
                text: "Adam".into(),
                ..Default::default()
            })
            .expect("search")
            .total,
        1
    );
    assert!(
        lab.scan(&[], &mut |_, _| {})
            .expect("scan")
            .changed
            .is_empty()
    );
    let mut b = page.runs[0].clone();
    b.hyperparams.clear();
    assert!(
        diff_runs(&page.runs[0], &b)
            .changes
            .iter()
            .any(|c| c.field == "hyperparams.lr" && c.right.is_none())
    );
    let tex = latex_table(&page.runs, &["loss".into()]);
    assert!(tex.contains("Adam\\_w \\& test"));
    assert!(tex.contains("2.000000"));
    fs::write(
        root.join("experiments/a/meta.json"),
        r#"{"name":"SGD","hypothesis":"H-01"}"#,
    )
    .expect("meta");
    lab.scan(&[root.join("experiments/a/meta.json")], &mut |_, _| {})
        .expect("rescan");
    assert_eq!(index.run(&r.run_ids[0]).expect("run").name, "SGD");
    fs::remove_file(root.join("experiments/a/log.csv")).expect("delete");
    lab.scan(&[], &mut |_, _| {}).expect("scan");
    assert_eq!(index.runs(&RunQuery::default()).expect("runs").total, 0);
    assert!(index.hypothesis(&h.id).expect("hypothesis").runs.is_empty());
    assert_eq!(
        lab.create_hypothesis("Next").expect("create").id.as_str(),
        "H-02"
    );
    // Deliberately invalidate cache version and verify both registries rebuild from disk.
    drop(lab);
    drop(index);
    let db = root.join(".researchos/cache/index.db");
    fs::remove_file(db).expect("remove cache");
    let index = Arc::new(Index::open(root).expect("index"));
    let lab = Lab::new(root, Arc::clone(&index)).expect("lab");
    lab.scan(&[], &mut |_, _| {}).expect("rebuild");
    assert_eq!(index.hypotheses(0, 100).expect("list").len(), 2);
}

#[test]
fn watcher_updates_run_and_hypothesis_and_reports_bad_logs() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    fs::create_dir(root.join("experiments")).expect("mkdir");
    let index = Arc::new(Index::open(root).expect("index"));
    let lab = Arc::new(Lab::new(root, Arc::clone(&index)).expect("lab"));
    let (tx, rx) = std::sync::mpsc::channel();
    let watcher = LabWatcher::start(Arc::clone(&lab), move |e| {
        let _ = tx.send(e);
    })
    .expect("watcher");
    fs::write(
        root.join("experiments/live.jsonl"),
        "{\"step\":0,\"loss\":1}\n",
    )
    .expect("write");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let e = rx
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .expect("event");
        if matches!(
            e,
            core_domain::IndexEvent::EntityChanged {
                entity: core_domain::EntityRef::Run { .. }
            }
        ) {
            break;
        }
    }
    assert_eq!(index.runs(&RunQuery::default()).expect("runs").total, 1);
    fs::write(root.join("experiments/live.jsonl"), "broken\n").expect("write");
    let out = lab
        .scan(&[root.join("experiments/live.jsonl")], &mut |_, _| {})
        .expect("scan");
    assert_eq!(out.errors.len(), 1);
    assert_eq!(
        index.runs(&RunQuery::default()).expect("last good").total,
        1
    );
    drop(watcher);
    assert!(lab.scan(&[], &mut |_, _| {}).is_err());
}

#[test]
fn nested_hypothesis_cannot_replace_flat_registry_identity() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    fs::create_dir_all(root.join("hypotheses/archive")).expect("mkdir");
    fs::write(
        root.join("hypotheses/H-01.md"),
        "---\nstatement: Canonical statement\n---\n",
    )
    .expect("write");
    fs::write(
        root.join("hypotheses/archive/H-01.md"),
        "---\nstatement: Archived copy\n---\n",
    )
    .expect("write");
    let index = Arc::new(Index::open(root).expect("index"));
    let lab = Lab::new(root, Arc::clone(&index)).expect("lab");
    let out = lab.scan(&[], &mut |_, _| {}).expect("scan");
    assert_eq!(out.indexed, 1);
    assert_eq!(
        index
            .hypothesis(&"H-01".parse().expect("id"))
            .expect("hypothesis")
            .statement,
        "Canonical statement"
    );
    assert_eq!(index.lab_stamps().expect("files").len(), 1);
}
