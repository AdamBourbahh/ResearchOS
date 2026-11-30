//! Column-oriented snapshots. Anonymous mmap avoids unsafe file mappings of live logs:
//! another process may truncate a training log at any time. The snapshot is read-only
//! before rayon sees it; large file contents never occupy a second heap buffer.
use crate::{LabError, Result};
use rayon::prelude::*;
use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, SystemTime},
};

const MMAP_THRESHOLD: u64 = 8 * 1024 * 1024;
const CHUNK_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Column {
    pub name: String,
    pub values: Vec<f32>,
}
#[derive(Debug, Clone)]
pub struct Dataset {
    pub rows: usize,
    pub columns: Vec<Column>,
    /// Absolute epoch seconds removed before conversion to f32, if `time` is absolute.
    pub time_origin: Option<f64>,
}
impl Dataset {
    pub fn column(&self, name: &str) -> Option<&[f32]> {
        self.columns
            .iter()
            .find(|c| c.name == name)
            .map(|c| c.values.as_slice())
    }
    pub fn metrics(&self) -> Vec<core_domain::MetricInfo> {
        self.columns
            .iter()
            .filter_map(|c| {
                let mut n = 0u32;
                let mut min = f64::INFINITY;
                let mut max = f64::NEG_INFINITY;
                let mut last = None;
                for &v in &c.values {
                    if v.is_finite() {
                        n = n.saturating_add(1);
                        min = min.min(f64::from(v));
                        max = max.max(f64::from(v));
                        last = Some(f64::from(v));
                    }
                }
                (n > 0).then(|| core_domain::MetricInfo {
                    name: c.name.clone(),
                    n_points: n,
                    min: Some(min),
                    max: Some(max),
                    last,
                })
            })
            .collect()
    }
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(LabError::Cancelled)
    } else {
        Ok(())
    }
}

/// Read CSV/TSV, JSONL/NDJSON or (with `parquet`) Parquet. `columns` projects the
/// required columns at ingestion, including Parquet's physical column projection.
pub fn ingest(path: &Path, columns: Option<&[&str]>, cancel: &AtomicBool) -> Result<Dataset> {
    ingest_at(path, columns, cancel, SystemTime::now())
}

/// A file whose mtime is at least this old is considered finished by its writer.
pub const QUIESCENCE: Duration = Duration::from_secs(2);

/// `ingest` with an injectable clock. An unterminated final line is kept only when the
/// file is quiescent (mtime at least [`QUIESCENCE`] before `now`) and the whole file,
/// including that line, parses; otherwise it is dropped as a partial write that the
/// next watcher event will pick up.
pub fn ingest_at(
    path: &Path,
    columns: Option<&[&str]>,
    cancel: &AtomicBool,
    now: SystemTime,
) -> Result<Dataset> {
    check(cancel)?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "parquet" | "pq") {
        return read_parquet(path, columns, cancel);
    }
    let mut f = File::open(path)?;
    let meta = f.metadata()?;
    let size = meta.len();
    let quiescent = meta
        .modified()
        .ok()
        .and_then(|m| now.duration_since(m).ok())
        .is_some_and(|age| age >= QUIESCENCE);
    let parse = |bytes: &[u8]| match ext.as_str() {
        "csv" | "tsv" => csv(
            bytes,
            if ext == "tsv" { b'\t' } else { b',' },
            columns,
            cancel,
        ),
        "jsonl" | "ndjson" => jsonl(bytes, columns, cancel),
        _ => Err(LabError::Invalid(format!("unsupported log format: {ext}"))),
    };
    // The size is read once: bytes appended while reading are ignored, and a trailing
    // partial line (a writer mid-flush) is dropped; the next watcher event refreshes it.
    if size > MMAP_THRESHOLD {
        let len = usize::try_from(size).map_err(|_| LabError::Invalid("log too large".into()))?;
        let mut map = memmap2::MmapMut::map_anon(len)?;
        for part in map.chunks_mut(CHUNK_BYTES) {
            check(cancel)?;
            f.read_exact(part)?;
        }
        let map = map.make_read_only()?;
        parse_tail(&map, quiescent, parse)
    } else {
        let mut bytes = Vec::with_capacity(size as usize);
        f.take(size).read_to_end(&mut bytes)?;
        parse_tail(&bytes, quiescent, parse)
    }
}

fn parse_tail(
    bytes: &[u8],
    quiescent: bool,
    parse: impl Fn(&[u8]) -> Result<Dataset>,
) -> Result<Dataset> {
    let complete = complete_lines(bytes);
    let tail = &bytes[complete.len()..];
    if quiescent && !tail.iter().all(u8::is_ascii_whitespace) {
        match parse(bytes) {
            Err(LabError::Cancelled) => return Err(LabError::Cancelled),
            Err(_) => {}
            ok => return ok,
        }
    }
    parse(complete)
}

/// Bytes up to and including the last newline.
fn complete_lines(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.iter().rposition(|&b| b == b'\n').map_or(0, |p| p + 1)]
}

/// Record boundaries honor quoted newlines and doubled quotes; chunk order is preserved.
fn records(bytes: &[u8], quoted: bool) -> impl Iterator<Item = &[u8]> {
    let mut start = 0;
    let mut at = 0;
    let mut quote = false;
    std::iter::from_fn(move || {
        while at < bytes.len() {
            let c = bytes[at];
            at += 1;
            if quoted && c == b'"' {
                quote = !quote;
            }
            if c == b'\n' && !quote {
                let r = &bytes[start..at - 1];
                start = at;
                return Some(r);
            }
        }
        if start < at {
            let r = &bytes[start..at];
            start = at;
            Some(r)
        } else {
            None
        }
    })
}
fn fields<'a>(row: &'a [u8], delimiter: u8, out: &mut Vec<&'a [u8]>) -> Result<()> {
    out.clear();
    let mut start = 0;
    let mut quote = false;
    for (i, &c) in row.iter().enumerate() {
        if c == b'"' {
            quote = !quote;
        }
        if c == delimiter && !quote {
            out.push(&row[start..i]);
            start = i + 1;
        }
    }
    if quote {
        return Err(LabError::Parse("unterminated quoted CSV field".into()));
    }
    out.push(&row[start..]);
    Ok(())
}
fn trimmed(mut b: &[u8]) -> &[u8] {
    while b.first().is_some_and(u8::is_ascii_whitespace) {
        b = &b[1..];
    }
    while b.last().is_some_and(u8::is_ascii_whitespace) {
        b = &b[..b.len() - 1];
    }
    if b.len() >= 2 && b[0] == b'"' && b[b.len() - 1] == b'"' {
        &b[1..b.len() - 1]
    } else {
        b
    }
}
fn chunks(bytes: &[u8], quoted: bool) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut quote = false;
    for (i, &c) in bytes.iter().enumerate() {
        if quoted && c == b'"' {
            quote = !quote;
        }
        if c == b'\n' && !quote && i + 1 - start >= CHUNK_BYTES {
            out.push(&bytes[start..=i]);
            start = i + 1;
        }
    }
    if start < bytes.len() {
        out.push(&bytes[start..]);
    }
    out
}
fn merge(names: Vec<String>, parts: Vec<(usize, Vec<Vec<f32>>)>) -> Dataset {
    let rows = parts.iter().map(|p| p.0).sum();
    let mut columns: Vec<Column> = names
        .into_iter()
        .map(|name| Column {
            name,
            values: Vec::with_capacity(rows),
        })
        .collect();
    for (_, part) in parts {
        for (c, values) in columns.iter_mut().zip(part) {
            c.values.extend(values);
        }
    }
    Dataset {
        rows,
        columns,
        time_origin: None,
    }
}
fn csv(
    bytes: &[u8],
    delimiter: u8,
    project: Option<&[&str]>,
    cancel: &AtomicBool,
) -> Result<Dataset> {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let header = records(bytes, true)
        .next()
        .ok_or_else(|| LabError::Parse("CSV has no header".into()))?;
    let mut fs = Vec::new();
    fields(header, delimiter, &mut fs)?;
    let names: Vec<String> = fs
        .iter()
        .map(|v| std::str::from_utf8(trimmed(v)).map(|v| v.replace("\"\"", "\"")))
        .collect::<std::result::Result<_, _>>()
        .map_err(|e| LabError::Parse(e.to_string()))?;
    if names.iter().any(String::is_empty)
        || names.iter().collect::<BTreeSet<_>>().len() != names.len()
    {
        return Err(LabError::Parse(
            "CSV header has empty or duplicate columns".into(),
        ));
    }
    let selected: Vec<usize> = names
        .iter()
        .enumerate()
        .filter(|(_, n)| project.is_none_or(|p| p.contains(&n.as_str())))
        .map(|(i, _)| i)
        .collect();
    let body = &bytes[(header.len() + 1).min(bytes.len())..];
    let time_index = names.iter().position(|n| n == "time");
    let time_origin = if let Some(i) = time_index {
        let mut fs = Vec::new();
        let mut origin = None;
        for row in records(body, true) {
            fields(row, delimiter, &mut fs)?;
            if let Some(v) = fs
                .get(i)
                .and_then(|v| fast_float2::parse::<f64, _>(trimmed(v)).ok())
                .filter(|v| v.is_finite())
            {
                origin = (v >= 100_000_000.).then_some(v);
                break;
            }
        }
        origin
    } else {
        None
    };
    let parts: Result<Vec<_>> = chunks(body, true)
        .par_iter()
        .map(|chunk| {
            check(cancel)?;
            let mut values = vec![Vec::new(); selected.len()];
            let mut count = 0;
            let mut fs = Vec::with_capacity(names.len());
            for row in records(chunk, true) {
                if row.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                if count % 4096 == 0 {
                    check(cancel)?;
                }
                fields(row, delimiter, &mut fs)?;
                if fs.len() != names.len() {
                    return Err(LabError::Parse(format!(
                        "CSV row has {} fields, expected {}",
                        fs.len(),
                        names.len()
                    )));
                }
                for (out, &i) in values.iter_mut().zip(&selected) {
                    let v = if Some(i) == time_index {
                        (fast_float2::parse::<f64, _>(trimmed(fs[i])).unwrap_or(f64::NAN)
                            - time_origin.unwrap_or(0.)) as f32
                    } else {
                        fast_float2::parse::<f32, _>(trimmed(fs[i])).unwrap_or(f32::NAN)
                    };
                    out.push(if v.is_finite() { v } else { f32::NAN });
                }
                count += 1;
            }
            Ok((count, values))
        })
        .collect();
    let mut result = merge(selected.iter().map(|&i| names[i].clone()).collect(), parts?);
    result.time_origin = time_origin;
    Ok(result)
}

fn jsonl(bytes: &[u8], project: Option<&[&str]>, cancel: &AtomicBool) -> Result<Dataset> {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let chunks = chunks(bytes, false);
    // Discover the schema without retaining per-row JSON objects. Late/sparse metrics
    // are backfilled as NaN and missing step columns can use the generated row index.
    let schemas: Result<Vec<_>> = chunks
        .par_iter()
        .map(|chunk| {
            check(cancel)?;
            let mut names = BTreeSet::new();
            let mut first_time = None;
            for (i, row) in records(chunk, false).enumerate() {
                if i % 4096 == 0 {
                    check(cancel)?;
                }
                if row.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                let value: serde_json::Map<String, serde_json::Value> =
                    serde_json::from_slice(row).map_err(|e| LabError::Parse(e.to_string()))?;
                if first_time.is_none() {
                    first_time = value
                        .get("time")
                        .and_then(|v| v.as_f64())
                        .filter(|v| v.is_finite());
                }
                for (key, v) in value {
                    if v.is_number() || v.is_null() {
                        names.insert(key);
                    }
                }
            }
            Ok((names, first_time))
        })
        .collect();
    let schemas = schemas?;
    let time_origin = schemas
        .iter()
        .find_map(|(_, t)| *t)
        .filter(|v| *v >= 100_000_000.);
    let names: Vec<String> = schemas
        .into_iter()
        .flat_map(|(n, _)| n)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|n| project.is_none_or(|p| p.contains(&n.as_str())))
        .collect();
    let parts: Result<Vec<_>> = chunks
        .par_iter()
        .map(|chunk| {
            let mut values = vec![Vec::new(); names.len()];
            let mut count = 0;
            for row in records(chunk, false) {
                if row.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                if count % 4096 == 0 {
                    check(cancel)?;
                }
                let value: serde_json::Map<String, serde_json::Value> =
                    serde_json::from_slice(row).map_err(|e| LabError::Parse(e.to_string()))?;
                for (n, out) in names.iter().zip(&mut values) {
                    let v = value.get(n).and_then(|v| v.as_f64()).unwrap_or(f64::NAN)
                        - if n == "time" {
                            time_origin.unwrap_or(0.)
                        } else {
                            0.
                        };
                    let v = v as f32;
                    out.push(if v.is_finite() { v } else { f32::NAN });
                }
                count += 1;
            }
            Ok((count, values))
        })
        .collect();
    let mut out = merge(names, parts?);
    out.time_origin = time_origin;
    Ok(out)
}

#[cfg(not(feature = "parquet"))]
fn read_parquet(_: &Path, _: Option<&[&str]>, _: &AtomicBool) -> Result<Dataset> {
    Err(LabError::Invalid(
        "Parquet support requires the parquet feature".into(),
    ))
}
#[cfg(feature = "parquet")]
fn read_parquet(path: &Path, project: Option<&[&str]>, cancel: &AtomicBool) -> Result<Dataset> {
    use arrow_array::{Array, Float32Array, Float64Array};
    use arrow_schema::DataType;
    use parquet::arrow::{ProjectionMask, arrow_reader::ParquetRecordBatchReaderBuilder};
    let error = |e: parquet::errors::ParquetError| LabError::Parse(e.to_string());
    let builder = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?).map_err(error)?;
    let fields = builder.schema().fields();
    let indices: Vec<usize> = fields
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            f.data_type().is_numeric() && project.is_none_or(|p| p.contains(&f.name().as_str()))
        })
        .map(|(i, _)| i)
        .collect();
    let names: Vec<String> = indices.iter().map(|&i| fields[i].name().clone()).collect();
    let mask = ProjectionMask::roots(builder.parquet_schema(), indices);
    let reader = builder
        .with_projection(mask)
        .with_batch_size(65536)
        .build()
        .map_err(error)?;
    let mut out = Dataset {
        rows: 0,
        time_origin: None,
        columns: names
            .into_iter()
            .map(|name| Column {
                name,
                values: Vec::new(),
            })
            .collect(),
    };
    for batch in reader {
        check(cancel)?;
        let batch = batch.map_err(|e| LabError::Parse(e.to_string()))?;
        out.rows += batch.num_rows();
        for (col, array) in out.columns.iter_mut().zip(batch.columns()) {
            if col.name == "time" {
                let cast = arrow_cast::cast(array, &DataType::Float64)
                    .map_err(|e| LabError::Parse(e.to_string()))?;
                let values = cast
                    .as_any()
                    .downcast_ref::<Float64Array>()
                    .ok_or_else(|| LabError::Parse("time cast failed".into()))?;
                if out.time_origin.is_none() && col.values.iter().all(|v| !v.is_finite()) {
                    out.time_origin = (0..values.len())
                        .find_map(|i| {
                            (!values.is_null(i) && values.value(i).is_finite())
                                .then(|| values.value(i))
                        })
                        .filter(|v| *v >= 100_000_000.);
                }
                col.values.extend((0..values.len()).map(|i| {
                    if values.is_null(i) {
                        f32::NAN
                    } else {
                        (values.value(i) - out.time_origin.unwrap_or(0.)) as f32
                    }
                }));
                continue;
            }
            let cast = arrow_cast::cast(array, &DataType::Float32)
                .map_err(|e| LabError::Parse(e.to_string()))?;
            let values = cast
                .as_any()
                .downcast_ref::<Float32Array>()
                .ok_or_else(|| LabError::Parse("numeric Arrow cast failed".into()))?;
            col.values.extend((0..values.len()).map(|i| {
                if values.is_null(i) || !values.value(i).is_finite() {
                    f32::NAN
                } else {
                    values.value(i)
                }
            }));
        }
    }
    Ok(out)
}
