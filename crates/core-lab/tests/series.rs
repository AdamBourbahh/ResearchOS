use core_domain::{BandMode, SeriesRequest};
use core_lab::{Column, Dataset, Series, encode, ingest, process};
use std::sync::atomic::AtomicBool;

#[test]
fn csv_jsonl_projection_and_gaps() {
    let dir = tempfile::tempdir().expect("temp");
    let csv = dir.path().join("a.csv");
    std::fs::write(
        &csv,
        "step,loss,label\r\n0,4,\"a,b\"\r\n1,,ok\r\n2,2,ok\r\n",
    )
    .expect("write");
    let data = ingest(&csv, Some(&["step", "loss"]), &AtomicBool::new(false)).expect("csv");
    assert_eq!(data.column("step").expect("step"), &[0., 1., 2.]);
    assert!(data.column("loss").expect("loss")[1].is_nan());
    let json = dir.path().join("a.jsonl");
    std::fs::write(
        &json,
        "{\"step\":0,\"loss\":4}\n{\"step\":1}\n{\"step\":2,\"loss\":2}\n",
    )
    .expect("write");
    let j = ingest(&json, None, &AtomicBool::new(false)).expect("jsonl");
    assert_eq!(j.rows, 3);
    assert!(j.column("loss").expect("loss")[1].is_nan());
}

fn request() -> SeriesRequest {
    serde_json::from_str(r#"{"runIds":["a.csv"],"metric":"loss","maxPoints":8}"#).expect("request")
}
#[test]
fn lttb_limits_endpoints_range_ema_and_binary_alignment() {
    let data = Dataset {
        time_origin: None,
        rows: 100,
        columns: vec![
            Column {
                name: "step".into(),
                values: (0..100).map(|i| i as f32).collect(),
            },
            Column {
                name: "loss".into(),
                values: (0..100)
                    .map(|i| if i == 50 { 1000. } else { i as f32 })
                    .collect(),
            },
        ],
    };
    let r = request();
    let s = process("a.csv", &data, &r).expect("process");
    assert_eq!(s.x.len(), 8);
    assert_eq!((s.x[0], s.x[7]), (0., 99.));
    assert!(s.y.contains(&1000.));
    let b = encode(&[s], BandMode::None).expect("encode");
    assert_eq!(&b[..4], b"ROS1");
    assert_eq!(u32::from_le_bytes(b[8..12].try_into().expect("u32")), 1);
    assert_eq!(b.len() % 4, 0);
    let mut r = r;
    r.range = Some([10., 20.]);
    r.smooth = 0.5;
    let s = process("a.csv", &data, &r).expect("range");
    assert_eq!((s.x[0], *s.x.last().expect("last")), (10., 20.));
    assert_eq!(s.n_source, 11);
    assert!(s.y[0] < 10.); // EMA is applied before zooming, keeping continuity.
}

#[test]
fn bands_shared_x_and_invalid_requests() {
    let a = Series {
        id: "a".into(),
        x: vec![0., 1., 2.],
        y: vec![2., 4., 6.],
        lo: None,
        hi: None,
        n_source: 3,
    };
    let mut b = a.clone();
    b.id = "b".into();
    b.y = vec![4., 6., 8.];
    let band = core_lab::bands(&[a.clone(), b.clone()], BandMode::Std, 8192).expect("band");
    assert_eq!(band.y, vec![3., 5., 7.]);
    assert_eq!(band.lo.as_deref(), Some([2., 4., 6.].as_slice()));
    let bytes = encode(&[a, b], BandMode::None).expect("shared");
    assert_eq!(
        u32::from_le_bytes(bytes[12..16].try_into().expect("flags")),
        1
    );
    let mut r = request();
    r.smooth = 1.;
    assert!(core_lab::validate_request(&r).is_err());
    r.smooth = 0.;
    r.run_ids.clear();
    assert!(core_lab::validate_request(&r).is_err());
}

#[test]
fn cancelled_and_malformed_are_errors() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("a.csv");
    std::fs::write(&path, "step,loss\n0,1\n").expect("write");
    assert!(ingest(&path, None, &AtomicBool::new(true)).is_err());
    std::fs::write(&path, "step,loss\n0,1,2\n").expect("write");
    assert!(ingest(&path, None, &AtomicBool::new(false)).is_err());
}

#[test]
fn time_is_normalized_before_float32_and_missing_steps_are_generated() {
    let dir = tempfile::tempdir().expect("temp");
    for (name, text) in [
        (
            "time.csv",
            "time,loss\n1800000000,4\n1800000000.25,3\n1800000001,2\n",
        ),
        (
            "time.jsonl",
            "{\"time\":1800000000,\"loss\":4}\n{\"time\":1800000000.25,\"loss\":3}\n{\"time\":1800000001,\"loss\":2}\n",
        ),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, text).expect("write");
        let d = ingest(
            &path,
            Some(&["time", "loss", "step"]),
            &AtomicBool::new(false),
        )
        .expect("parse");
        assert_eq!(d.column("time"), Some([0., 0.25, 1.].as_slice()));
        let s = process(name, &d, &request()).expect("synthetic step");
        assert_eq!(s.x, vec![0., 1., 2.]);
    }
}

#[test]
fn csv_mmap_chunks_preserve_order_and_quoted_newlines() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("large.csv");
    let mut text = String::from("step,loss,label\n");
    for i in 0..220_000 {
        text.push_str(&format!(
            "{i},1.5,\"a long quoted label, with\na newline\"\n"
        ));
    }
    assert!(text.len() > 8 * 1024 * 1024);
    std::fs::write(&path, text).expect("write");
    let d = ingest(&path, Some(&["step", "loss"]), &AtomicBool::new(false)).expect("parse");
    assert_eq!(d.rows, 220_000);
    assert_eq!(d.column("step").expect("step")[219_999], 219_999.);
}
