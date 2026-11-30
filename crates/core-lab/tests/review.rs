use core_domain::{BandMode, RunQuery, SeriesRequest};
use core_lab::{Lab, ingest, process};
use core_storage::Index;
use std::{fs, sync::Arc, sync::atomic::AtomicBool};

fn sparse_csv(rows: usize, every: usize) -> String {
    let mut text = String::from("step,loss,val_loss\n");
    for i in 0..rows {
        if i % every == 0 {
            text.push_str(&format!("{i},1.0,{}\n", 2.0 + (i / every) as f32));
        } else {
            text.push_str(&format!("{i},1.0,\n"));
        }
    }
    text
}
fn sparse_request(max_points: u32, smooth: f32) -> SeriesRequest {
    serde_json::from_str(&format!(
        r#"{{"runIds":["a.csv"],"metric":"val_loss","maxPoints":{max_points},"smooth":{smooth}}}"#
    ))
    .expect("request")
}

#[test]
fn sparse_metric_is_drawable_not_gapped() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("a.csv");
    fs::write(&path, sparse_csv(5000, 100)).expect("write");
    let d = ingest(&path, None, &AtomicBool::new(false)).expect("csv");
    for max in [8192, 512, 20] {
        let s = process("a.csv", &d, &sparse_request(max, 0.)).expect("process");
        assert!(s.y.iter().all(|v| v.is_finite()), "max {max}");
        assert_eq!(s.x.len(), 50.min(max as usize), "max {max}");
        assert_eq!(s.n_source, 50);
    }
    // EMA runs over the sparse points only, so it is not reset between samples.
    let s = process("a.csv", &d, &sparse_request(8192, 0.5)).expect("ema");
    assert_eq!(s.y[0], 2.);
    assert_eq!(s.y[1], 2.5);
    let a = process("a.csv", &d, &sparse_request(8192, 0.)).expect("a");
    let band = core_lab::bands(&[a.clone(), a], BandMode::Std, 8192).expect("band");
    assert!(
        band.y
            .iter()
            .chain(band.lo.iter().flatten())
            .chain(band.hi.iter().flatten())
            .all(|v| v.is_finite())
    );
}

#[test]
fn partial_last_line_is_ignored() {
    let dir = tempfile::tempdir().expect("temp");
    let csv = dir.path().join("a.csv");
    fs::write(&csv, "step,loss\n0,4\n1,2\n2").expect("write");
    let d = ingest(&csv, None, &AtomicBool::new(false)).expect("csv partial");
    assert_eq!(d.rows, 2);
    let json = dir.path().join("a.jsonl");
    fs::write(
        &json,
        "{\"step\":0,\"loss\":4}\n{\"step\":1,\"loss\":2}\n{\"step\":2,\"lo",
    )
    .expect("write");
    let d = ingest(&json, None, &AtomicBool::new(false)).expect("jsonl partial");
    assert_eq!(d.rows, 2);
    assert_eq!(d.column("step").expect("step"), &[0., 1.]);
}

#[test]
fn epoch_time_found_after_many_empty_rows() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("t.csv");
    let mut text = String::from("time,loss\n");
    for _ in 0..5000 {
        text.push_str(",1\n");
    }
    text.push_str("1800000000,1\n1800000001,2\n");
    fs::write(&path, text).expect("write");
    let d = ingest(&path, None, &AtomicBool::new(false)).expect("csv");
    assert_eq!(d.time_origin, Some(1_800_000_000.));
    assert_eq!(d.column("time").expect("time")[5001], 1.);
}

#[test]
fn unterminated_last_line_kept_only_when_file_is_quiescent() {
    use core_lab::{QUIESCENCE, ingest_at};
    use std::time::SystemTime;
    let dir = tempfile::tempdir().expect("temp");
    let fresh = SystemTime::now();
    let later = fresh + QUIESCENCE + std::time::Duration::from_secs(1);
    let off = AtomicBool::new(false);
    let csv = dir.path().join("a.csv");
    fs::write(&csv, "step,loss\n0,4\n1,2").expect("write");
    assert_eq!(ingest_at(&csv, None, &off, later).expect("done").rows, 2);
    assert_eq!(ingest_at(&csv, None, &off, fresh).expect("live").rows, 1);
    // Truncated mid-number but with the right field count: only safe once quiescent.
    fs::write(&csv, "step,loss\n0,4\n1,2.").expect("write");
    assert_eq!(ingest_at(&csv, None, &off, fresh).expect("live").rows, 1);
    // Header-only file without newline.
    fs::write(&csv, "step,loss").expect("write");
    assert_eq!(ingest_at(&csv, None, &off, later).expect("hdr").rows, 0);
    // A malformed tail is dropped even when quiescent.
    fs::write(&csv, "step,loss\n0,4\n1").expect("write");
    assert_eq!(
        ingest_at(&csv, None, &off, later).expect("bad tail").rows,
        1
    );
    let json = dir.path().join("a.jsonl");
    fs::write(&json, "{\"step\":0,\"loss\":4}\n{\"step\":1,\"loss\":2}").expect("write");
    assert_eq!(ingest_at(&json, None, &off, later).expect("done").rows, 2);
    assert_eq!(ingest_at(&json, None, &off, fresh).expect("live").rows, 1);
    fs::write(&json, "{\"step\":0,\"loss\":4}\n{\"step\":1,\"lo").expect("write");
    assert_eq!(ingest_at(&json, None, &off, later).expect("bad").rows, 1);
    fs::write(&json, "{\"step\":0,\"loss\":4}").expect("write");
    assert_eq!(ingest_at(&json, None, &off, later).expect("single").rows, 1);
}

fn lab_with(root: &std::path::Path) -> (Lab, Arc<Index>) {
    let index = Arc::new(Index::open(root).expect("index"));
    (Lab::new(root, Arc::clone(&index)).expect("lab"), index)
}

#[test]
fn meta_with_unknown_keys_still_indexes() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    fs::create_dir_all(root.join("experiments/a")).expect("mkdir");
    fs::write(root.join("experiments/a/log.csv"), "step,loss\n0,4\n1,2\n").expect("csv");
    fs::write(
        root.join("experiments/a/meta.json"),
        r#"{"name":"x","seed":42,"notes":"hello","hyperparams":{"lr":0.1}}"#,
    )
    .expect("meta");
    let (lab, index) = lab_with(root);
    let out = lab.scan(&[], &mut |_, _| {}).expect("scan");
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(index.runs(&RunQuery::default()).expect("runs").total, 1);
}

#[test]
fn zoom_and_pan_do_not_reread_logs_and_stamp_change_invalidates() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    fs::create_dir_all(root.join("experiments/a")).expect("mkdir");
    let log = root.join("experiments/a/log.csv");
    fs::write(&log, sparse_csv(1000, 1)).expect("csv");
    let (lab, _) = lab_with(root);
    lab.scan(&[], &mut |_, _| {}).expect("scan");
    let req = |range: &str, max: u32| -> SeriesRequest {
        serde_json::from_str(&format!(
            r#"{{"runIds":["a/log.csv"],"metric":"loss","maxPoints":{max}{range}}}"#
        ))
        .expect("request")
    };
    let full = lab.series(&req("", 100)).expect("full");
    assert_eq!(lab.log_reads(), 1);
    let zoom = lab.series(&req(r#","range":[100,199]"#, 50)).expect("zoom");
    let pan = lab.series(&req(r#","range":[200,299]"#, 400)).expect("pan");
    assert_eq!(lab.log_reads(), 1);
    assert_ne!(full, zoom);
    // Header (16 bytes) + n_source of the zoomed window = 100 rows.
    let n_source = |b: &[u8]| {
        let id_len = u32::from_le_bytes(b[16..20].try_into().expect("len")) as usize;
        let at = 20 + id_len.next_multiple_of(4) + 4;
        u32::from_le_bytes(b[at..at + 4].try_into().expect("n_source"))
    };
    assert_eq!(n_source(&zoom), 100);
    assert_eq!(n_source(&pan), 100);
    let mut text = fs::read_to_string(&log).expect("read");
    text.push_str("1000,1.0,\n1001,1.0,\n");
    fs::write(&log, text).expect("append");
    let grown = lab.series(&req("", 100)).expect("grown");
    assert_eq!(lab.log_reads(), 2);
    assert_eq!(n_source(&grown), 1002);
}

#[test]
fn million_row_sparse_metric_completes_quickly() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    fs::create_dir_all(root.join("experiments")).expect("mkdir");
    let mut text = String::from("step,loss,val_loss\n");
    for i in 0..1_000_000 {
        if i % 100 == 0 {
            text.push_str(&format!("{i},1.0,{}\n", 1. / (1. + i as f64)));
        } else {
            text.push_str(&format!("{i},1.0,\n"));
        }
    }
    fs::write(root.join("experiments/big.csv"), text).expect("csv");
    let (lab, _) = lab_with(root);
    lab.scan(&[], &mut |_, _| {}).expect("scan");
    let r: SeriesRequest =
        serde_json::from_str(r#"{"runIds":["big.csv"],"metric":"val_loss","maxPoints":512}"#)
            .expect("request");
    let start = std::time::Instant::now();
    let bytes = lab.series(&r).expect("series");
    let ms = start.elapsed().as_millis();
    eprintln!("1M-row sparse series: {ms} ms");
    assert_eq!(&bytes[..4], b"ROS1");
    // Generous bound so debug builds on slow CI do not flake; release is far below.
    assert!(
        ms < if cfg!(debug_assertions) {
            20_000
        } else {
            1_000
        }
    );
}
