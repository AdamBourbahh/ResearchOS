#![cfg(feature = "parquet")]
use arrow_array::{Float64Array, Int64Array, RecordBatch, StringArray};
use arrow_schema::{DataType, Field, Schema};
use parquet::arrow::ArrowWriter;
use std::{
    fs::File,
    sync::{Arc, atomic::AtomicBool},
};
#[test]
fn projected_parquet_numeric_columns_nulls_and_epoch_precision() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("run.parquet");
    let schema = Arc::new(Schema::new(vec![
        Field::new("step", DataType::Int64, false),
        Field::new("time", DataType::Float64, false),
        Field::new("loss", DataType::Float64, true),
        Field::new("label", DataType::Utf8, false),
    ]));
    let batch = RecordBatch::try_new(
        Arc::clone(&schema),
        vec![
            Arc::new(Int64Array::from(vec![0, 1, 2])),
            Arc::new(Float64Array::from(vec![
                1_800_000_000.,
                1_800_000_000.25,
                1_800_000_001.,
            ])),
            Arc::new(Float64Array::from(vec![Some(4.), None, Some(2.)])),
            Arc::new(StringArray::from(vec!["a", "b", "c"])),
        ],
    )
    .expect("batch");
    let mut writer =
        ArrowWriter::try_new(File::create(&path).expect("file"), schema, None).expect("writer");
    writer.write(&batch).expect("write");
    writer.close().expect("close");
    let d =
        core_lab::ingest(&path, Some(&["time", "loss"]), &AtomicBool::new(false)).expect("parquet");
    assert_eq!(d.columns.len(), 2);
    assert!(d.column("step").is_none());
    assert_eq!(d.column("time"), Some([0., 0.25, 1.].as_slice()));
    assert!(d.column("loss").expect("loss")[1].is_nan());
}
