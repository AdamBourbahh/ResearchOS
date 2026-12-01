use core_domain::data::{SheetOrder, SheetQuery};
use core_storage::sheets::Sheets;
use std::io::{BufWriter, Write};
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("measurements.csv");
    let mut out = BufWriter::new(std::fs::File::create(&path)?);
    writeln!(out, "step,run,value")?;
    for i in 0..1_000_000 {
        writeln!(out, "{i},trial-{},{}", i % 10, 999_999 - i)?;
    }
    out.flush()?;
    drop(out);
    let sheets = Sheets::new(temp.path().to_path_buf());
    let start = Instant::now();
    let file = sheets.open(&path)?;
    let open = start.elapsed();
    assert_eq!(file.row_count, 1_000_000);
    let mut query = SheetQuery {
        path: file.path.clone(),
        revision: file.revision.clone(),
        column: 0,
        offset: 500_000,
        limit: 50,
        order: SheetOrder::default(),
    };
    let mut pages = Vec::new();
    for page in 0..30 {
        query.offset = 15_000 + page * 31_000;
        let start = Instant::now();
        let result = sheets.page(&query)?;
        pages.push(start.elapsed());
        assert_eq!(result.rows.len(), 50);
        assert_eq!(result.rows[0].row, query.offset);
    }
    pages.sort_unstable();
    query.order.sort_column = Some(2);
    query.offset = 0;
    let start = Instant::now();
    let sorted = sheets.page(&query)?;
    let sort = start.elapsed();
    assert_eq!(sorted.rows[0].values[2], "0");
    let start = Instant::now();
    let (x, _, count) = sheets.chart(&file.path, &file.revision, 2)?;
    let chart = start.elapsed();
    assert_eq!(count, file.row_count);
    assert!(x.len() <= 480);
    println!(
        "1M CSV rows / 3 columns: open {:.1} ms, page p95 {:.2} ms, cold sort {:.1} ms, chart {:.1} ms ({} points)",
        open.as_secs_f64() * 1000.0,
        pages[28].as_secs_f64() * 1000.0,
        sort.as_secs_f64() * 1000.0,
        chart.as_secs_f64() * 1000.0,
        x.len()
    );
    Ok(())
}
