//! Table conversion between Parquet and CSV, so Parquet files open in the CSV sheet and
//! edited sheets can be written back as Parquet (column types inferred from the CSV).

use std::fs::File;
use std::io::{BufReader, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{LabError, Result};

/// Rows read when inferring CSV column types.
const INFER_ROWS: usize = 1_000;

fn parse(e: impl std::fmt::Display) -> LabError {
    LabError::Parse(e.to_string())
}

/// A free path next to `src` with extension `ext` (`name.csv`, `name (2).csv`, ...).
pub fn sibling(src: &Path, ext: &str) -> PathBuf {
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "table".into());
    let dir = src.parent().unwrap_or(Path::new("."));
    let mut candidate = dir.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    candidate
}

/// Write every row of Parquet `src` to CSV `dest` (header row first).
pub fn parquet_to_csv(src: &Path, dest: &Path) -> Result<u64> {
    use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
    let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(src)?)
        .map_err(parse)?
        .build()
        .map_err(parse)?;
    let tmp = tempfile::NamedTempFile::new_in(dest.parent().unwrap_or(Path::new(".")))?;
    let mut writer = arrow_csv::WriterBuilder::new()
        .with_header(true)
        .build(tmp.reopen()?);
    let mut rows = 0_u64;
    for batch in reader {
        let batch = batch.map_err(parse)?;
        rows += batch.num_rows() as u64;
        writer.write(&batch).map_err(parse)?;
    }
    drop(writer);
    tmp.persist(dest).map_err(|e| LabError::Io(e.error))?;
    Ok(rows)
}

/// Write CSV `src` to Parquet `dest`, inferring column types from the first rows.
pub fn csv_to_parquet(src: &Path, dest: &Path) -> Result<u64> {
    let mut file = BufReader::new(File::open(src)?);
    let format = arrow_csv::reader::Format::default().with_header(true);
    let (schema, _) = format
        .infer_schema(&mut file, Some(INFER_ROWS))
        .map_err(parse)?;
    file.rewind()?;
    let schema = Arc::new(schema);
    let reader = arrow_csv::ReaderBuilder::new(Arc::clone(&schema))
        .with_format(format)
        .build(file)
        .map_err(parse)?;
    let tmp = tempfile::NamedTempFile::new_in(dest.parent().unwrap_or(Path::new(".")))?;
    let mut writer =
        parquet::arrow::ArrowWriter::try_new(tmp.reopen()?, schema, None).map_err(parse)?;
    let mut rows = 0_u64;
    for batch in reader {
        let batch = batch.map_err(parse)?;
        rows += batch.num_rows() as u64;
        writer.write(&batch).map_err(parse)?;
    }
    writer.close().map_err(parse)?;
    tmp.persist(dest).map_err(|e| LabError::Io(e.error))?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_and_parquet_round_trip_with_inferred_types() {
        let dir = tempfile::tempdir().expect("tmp");
        let csv = dir.path().join("runs.csv");
        std::fs::write(&csv, "step,loss,name\n1,0.5,a\n2,0.25,b\n").expect("csv");
        let pq = sibling(&csv, "parquet");
        assert_eq!(pq, dir.path().join("runs.parquet"));
        assert_eq!(csv_to_parquet(&csv, &pq).expect("to parquet"), 2);
        let back = sibling(&pq, "csv");
        assert_eq!(back, dir.path().join("runs (2).csv"), "never overwrites");
        assert_eq!(parquet_to_csv(&pq, &back).expect("to csv"), 2);
        assert_eq!(
            std::fs::read_to_string(&back).expect("read"),
            "step,loss,name\n1,0.5,a\n2,0.25,b\n"
        );
    }

    #[test]
    fn bad_input_is_a_parse_error() {
        let dir = tempfile::tempdir().expect("tmp");
        let bogus = dir.path().join("x.parquet");
        std::fs::write(&bogus, "not parquet").expect("w");
        assert!(matches!(
            parquet_to_csv(&bogus, &dir.path().join("x.csv")),
            Err(LabError::Parse(_))
        ));
    }
}
