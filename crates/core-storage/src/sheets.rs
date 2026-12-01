mod formula;

use crate::{Result, StorageError};
use core_domain::data::{SheetEdit, SheetFile, SheetOrder, SheetPage, SheetQuery, SheetRow};
use csv::{Position, Reader, ReaderBuilder, StringRecord, Terminator, WriterBuilder};
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::fs::{File, Metadata};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

pub const ROW_LIMIT: u32 = 50;
pub const COLUMN_PAGE: usize = 16;
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ROWS: usize = 5_000_000;
const MAX_COLUMNS: usize = 256;
const MAX_CELL_BYTES: usize = 2_048;
const SORT_TEXT_BUDGET: usize = 48 * 1024 * 1024;
const PAGE_BYTES: usize = 54 * 1024;

#[derive(Debug)]
pub struct Sheets {
    root: PathBuf,
    current: Mutex<Option<Sheet>>,
    closed: AtomicBool,
}

#[derive(Debug)]
struct Sheet {
    file: SheetFile,
    /// [`stamp`] of the file when `offsets` were scanned.
    fs_stamp: String,
    delimiter: u8,
    bom: bool,
    crlf: bool,
    offsets: Vec<u64>,
    cached: Option<(SheetOrder, Vec<u32>)>,
}

fn invalid(message: impl Into<String>) -> StorageError {
    StorageError::Invalid(message.into())
}

fn parse(error: csv::Error) -> StorageError {
    invalid(format!("Could not read the CSV: {error}"))
}

fn changed() -> StorageError {
    StorageError::Conflict("The CSV changed on disk. Reload it before saving or continuing.".into())
}

/// Cheap file stamp (length + mtime): only a hint that the cached scan may still be valid.
/// The public revision is the content hash ([`content_hash`]).
fn stamp(meta: &Metadata) -> Result<String> {
    let mtime = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Ok(format!("{}-{}", meta.len(), mtime.as_nanos()))
}

/// Revision of a CSV: blake3 of its bytes, hex.
fn content_hash(path: &Path) -> Result<String> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(File::open(path)?)?;
    Ok(hasher.finalize().to_hex().to_string())
}

fn reader(file: File, delimiter: u8) -> Reader<File> {
    ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(file)
}

fn field_text(value: &str) -> String {
    if value.len() <= MAX_CELL_BYTES {
        return value.to_owned();
    }
    let end = boundary(value, MAX_CELL_BYTES);
    format!("{}…", &value[..end])
}

fn boundary(value: &str, max: usize) -> usize {
    let mut end = value.len().min(max);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    end
}

fn json_string_bytes(value: &str) -> usize {
    3 + value
        .bytes()
        .map(|b| match b {
            b'"' | b'\\' => 2,
            0..=31 => 6,
            _ => 1,
        })
        .sum::<usize>()
}

fn dialect(path: &Path) -> Result<(u8, bool, bool)> {
    let file = File::open(path)?;
    let mut buffer = BufReader::new(file);
    let sample = buffer.fill_buf()?;
    let bom = sample.starts_with(&[0xEF, 0xBB, 0xBF]);
    let crlf = sample
        .iter()
        .position(|b| *b == b'\n')
        .is_some_and(|end| end > 0 && sample[end - 1] == b'\r');
    let mut quoted = false;
    let mut counts = [0_usize; 3];
    for &byte in sample {
        match byte {
            b'"' => quoted = !quoted,
            b'\r' | b'\n' if !quoted => break,
            b',' if !quoted => counts[0] += 1,
            b';' if !quoted => counts[1] += 1,
            b'\t' if !quoted => counts[2] += 1,
            _ => {}
        }
    }
    let choice = if counts[1] > counts[0] && counts[1] >= counts[2] {
        1
    } else if counts[2] > counts[0] {
        2
    } else {
        0
    };
    Ok((b",;\t"[choice], bom, crlf))
}

impl Sheet {
    fn scan(
        path: &Path,
        relative: String,
        revision: String,
        fs_stamp: String,
        closed: &AtomicBool,
    ) -> Result<Self> {
        if path.metadata()?.len() > MAX_BYTES {
            return Err(invalid(
                "The sheet editor supports CSV files up to 256 MiB.",
            ));
        }
        let (delimiter, bom, crlf) = dialect(path)?;
        let mut read = reader(File::open(path)?, delimiter);
        let mut columns = StringRecord::new();
        if !read.read_record(&mut columns).map_err(parse)? {
            return Err(invalid("The CSV is empty. Add a header row first."));
        }
        let mut width = columns.len();
        let mut offsets = Vec::new();
        let mut row = StringRecord::new();
        while read.read_record(&mut row).map_err(parse)? {
            check_active(closed)?;
            width = width.max(row.len());
            if offsets.len() == MAX_ROWS || width > MAX_COLUMNS {
                return Err(invalid(
                    "A sheet can contain up to 5 million rows and 256 columns.",
                ));
            }
            let position = row
                .position()
                .ok_or_else(|| invalid("Missing CSV row position"))?;
            offsets.push(position.byte());
        }
        if width > MAX_COLUMNS {
            return Err(invalid("A sheet can contain up to 256 columns."));
        }
        if stamp(&path.metadata()?)? != fs_stamp {
            return Err(changed());
        }
        let headers = (0..width)
            .map(|i| columns.get(i).map_or_else(String::new, field_text))
            .collect();
        Ok(Self {
            file: SheetFile {
                path: relative,
                headers,
                revision,
                row_count: offsets.len() as u32,
            },
            fs_stamp,
            delimiter,
            bom,
            crlf,
            offsets,
            cached: None,
        })
    }

    fn open_reader(&self, path: &Path) -> Result<Reader<File>> {
        let file = File::open(path)?;
        if stamp(&file.metadata()?)? != self.fs_stamp {
            return Err(changed());
        }
        Ok(reader(file, self.delimiter))
    }

    /// Hash the file now and fail with a conflict unless it still has the loaded revision.
    fn ensure_content(&self, path: &Path) -> Result<()> {
        if content_hash(path)? == self.file.revision {
            Ok(())
        } else {
            Err(changed())
        }
    }

    fn read_at(&self, read: &mut Reader<File>, row: u32, dest: &mut StringRecord) -> Result<()> {
        let byte = *self
            .offsets
            .get(row as usize)
            .ok_or_else(|| invalid("Row is out of range"))?;
        let mut position = Position::new();
        position.set_byte(byte);
        read.seek(position).map_err(parse)?;
        if !read.read_record(dest).map_err(parse)? {
            return Err(changed());
        }
        Ok(())
    }

    fn order(&mut self, path: &Path, order: &SheetOrder, closed: &AtomicBool) -> Result<()> {
        if self.cached.as_ref().is_some_and(|(key, _)| key == order) {
            return Ok(());
        }
        if order.filter.len() > 256
            || [order.sort_column, order.filter_column]
                .into_iter()
                .flatten()
                .any(|col| col as usize >= self.file.headers.len())
        {
            return Err(invalid("Invalid CSV column or filter."));
        }
        let term = order.filter.trim().to_lowercase();
        if term.is_empty() && order.sort_column.is_none() {
            self.cached = None;
            return Ok(());
        }
        let mut read = self.open_reader(path)?;
        let mut record = StringRecord::new();
        read.read_record(&mut record).map_err(parse)?;
        let mut found = Vec::new();
        let mut keys = Vec::new();
        let mut sort_text_budget = SORT_TEXT_BUDGET;
        for row in 0..self.file.row_count {
            check_active(closed)?;
            if !read.read_record(&mut record).map_err(parse)? {
                return Err(changed());
            }
            let includes = |col: usize| {
                record
                    .get(col)
                    .is_some_and(|s| s.to_lowercase().contains(&term))
                    || formula::display(&record, row, col)
                        .is_some_and(|s| s.to_lowercase().contains(&term))
            };
            if !term.is_empty()
                && !order
                    .filter_column
                    .map_or_else(|| (0..record.len()).any(includes), |c| includes(c as usize))
            {
                continue;
            }
            if let Some(col) = order.sort_column {
                let col = col as usize;
                let key = if let Ok(number) = formula::number(&record, row, col) {
                    SortKey::Number(number)
                } else if let Some(value) = record.get(col).filter(|s| !s.trim().is_empty()) {
                    let len = boundary(value, 512);
                    let text = value[..len].to_lowercase();
                    sort_text_budget =
                        sort_text_budget.checked_sub(text.len()).ok_or_else(|| {
                            invalid("Too much text to sort at once. Filter the sheet first.")
                        })?;
                    SortKey::Text(text)
                } else {
                    SortKey::Blank
                };
                keys.push((row, key));
            } else {
                found.push(row);
            }
        }
        if !keys.is_empty() {
            keys.sort_unstable_by(|(row_a, a), (row_b, b)| {
                let order_value = a.compare(b, order.descending);
                order_value.then(row_a.cmp(row_b))
            });
            found = keys.into_iter().map(|(row, _)| row).collect();
        }
        self.cached = Some((order.clone(), found));
        Ok(())
    }
}

enum SortKey {
    Number(f64),
    Text(String),
    Blank,
}

impl SortKey {
    fn compare(&self, other: &Self, descending: bool) -> std::cmp::Ordering {
        use std::cmp::Ordering::{Equal, Greater, Less};
        let value = match (self, other) {
            (Self::Blank, Self::Blank) => return Equal,
            (Self::Blank, _) => return Greater,
            (_, Self::Blank) => return Less,
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            (Self::Number(_), Self::Text(_)) => Less,
            (Self::Text(_), Self::Number(_)) => Greater,
        };
        if descending { value.reverse() } else { value }
    }
}

fn check_active(closed: &AtomicBool) -> Result<()> {
    if closed.load(Ordering::Relaxed) {
        return Err(StorageError::Conflict("The workspace has closed.".into()));
    }
    Ok(())
}

impl Sheets {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            current: Mutex::new(None),
            closed: AtomicBool::new(false),
        }
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
    }

    fn path(&self, requested: &Path) -> Result<(PathBuf, String)> {
        check_active(&self.closed)?;
        let root = self.root.canonicalize()?;
        let candidate = self.root.join(requested).canonicalize()?;
        let relative = candidate
            .strip_prefix(&root)
            .map_err(|_| invalid("Choose a CSV inside the open workspace."))?
            .to_str()
            .ok_or_else(|| invalid("CSV path must be valid Unicode."))?
            .replace('\\', "/");
        if relative.split('/').any(|p| p.starts_with('.'))
            || !candidate.is_file()
            || !candidate
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
        {
            return Err(invalid(
                "Choose a .csv file from a visible workspace folder.",
            ));
        }
        Ok((candidate, relative))
    }

    fn load<'a>(
        &self,
        sheet: &'a mut Option<Sheet>,
        path: &Path,
        relative: String,
        expected: Option<&str>,
    ) -> Result<&'a mut Sheet> {
        let fs_stamp = stamp(&path.metadata()?)?;
        if sheet
            .as_ref()
            .is_none_or(|value| value.file.path != relative || value.fs_stamp != fs_stamp)
        {
            let revision = content_hash(path)?;
            if expected.is_some_and(|value| value != revision) {
                return Err(changed());
            }
            *sheet = Some(Sheet::scan(
                path,
                relative,
                revision,
                fs_stamp,
                &self.closed,
            )?);
        } else if expected.is_some_and(|value| {
            sheet
                .as_ref()
                .is_some_and(|loaded| loaded.file.revision != value)
        }) {
            return Err(changed());
        }
        sheet
            .as_mut()
            .ok_or_else(|| invalid("Could not open the CSV"))
    }

    pub fn open(&self, selected: &Path) -> Result<SheetFile> {
        let (path, relative) = self.path(selected)?;
        Ok(self
            .load(&mut self.current.lock(), &path, relative, None)?
            .file
            .clone())
    }

    pub fn page(&self, query: &SheetQuery) -> Result<SheetPage> {
        let (path, relative) = self.path(Path::new(&query.path))?;
        let mut current = self.current.lock();
        let sheet = self.load(&mut current, &path, relative, Some(&query.revision))?;
        sheet.order(&path, &query.order, &self.closed)?;
        let total = sheet
            .cached
            .as_ref()
            .map_or(sheet.file.row_count, |(_, rows)| rows.len() as u32);
        let mut read = sheet.open_reader(&path)?;
        let mut record = StringRecord::new();
        let mut rows = Vec::new();
        let mut encoded_size = 0;
        for i in query.offset
            ..query
                .offset
                .saturating_add(query.limit.clamp(1, ROW_LIMIT))
                .min(total)
        {
            let row = sheet
                .cached
                .as_ref()
                .map_or(i, |(_, rows)| rows[i as usize]);
            sheet.read_at(&mut read, row, &mut record)?;
            let columns = (query.column as usize)
                ..(query.column as usize)
                    .saturating_add(COLUMN_PAGE)
                    .min(sheet.file.headers.len());
            let computed: Vec<_> = columns
                .clone()
                .map(|col| formula::display(&record, row, col))
                .collect();
            let values: Vec<_> = columns
                .map(|col| record.get(col).map_or_else(String::new, field_text))
                .collect();
            let row_size = 64
                + values.iter().map(|s| json_string_bytes(s)).sum::<usize>()
                + computed
                    .iter()
                    .map(|s| s.as_deref().map_or(5, json_string_bytes))
                    .sum::<usize>();
            if !rows.is_empty() && encoded_size + row_size > PAGE_BYTES {
                break;
            }
            encoded_size += row_size;
            rows.push(SheetRow {
                row,
                values,
                computed,
            });
        }
        if stamp(&path.metadata()?)? != sheet.fs_stamp {
            return Err(changed());
        }
        Ok(SheetPage { total, rows })
    }

    pub fn chart(
        &self,
        relative: &str,
        revision: &str,
        column: u32,
    ) -> Result<(Vec<f32>, Vec<f32>, u32)> {
        let (path, relative) = self.path(Path::new(relative))?;
        let mut current = self.current.lock();
        let sheet = self.load(&mut current, &path, relative, Some(revision))?;
        if column as usize >= sheet.file.headers.len() {
            return Err(invalid("Column is out of range"));
        }
        let mut read = sheet.open_reader(&path)?;
        let mut record = StringRecord::new();
        read.read_record(&mut record).map_err(parse)?;
        let n = sheet.file.row_count;
        let size = n.div_ceil(480).max(1);
        let (mut x, mut y) = (Vec::new(), Vec::new());
        let (mut sum, mut count) = (0.0, 0_u32);
        for row in 0..n {
            check_active(&self.closed)?;
            if !read.read_record(&mut record).map_err(parse)? {
                return Err(changed());
            }
            if let Ok(value) = formula::number(&record, row, column as usize) {
                sum += value;
                count += 1;
            }
            if (row + 1) % size == 0 || row + 1 == n {
                let mean = (sum / f64::from(count)) as f32;
                if mean.is_finite() {
                    x.push((row + 2) as f32);
                    y.push(mean);
                }
                (sum, count) = (0.0, 0);
            }
        }
        if stamp(&path.metadata()?)? != sheet.fs_stamp {
            return Err(changed());
        }
        Ok((x, y, n))
    }

    pub fn save(&self, relative: &str, revision: &str, edits: Vec<SheetEdit>) -> Result<SheetFile> {
        let (path, relative) = self.path(Path::new(relative))?;
        let mut current = self.current.lock();
        let sheet = self.load(&mut current, &path, relative.clone(), Some(revision))?;
        if edits.is_empty() {
            return Ok(sheet.file.clone());
        }
        if edits.len() > 500
            || edits.iter().any(|edit| {
                edit.row >= sheet.file.row_count
                    || edit.column as usize >= sheet.file.headers.len()
                    || edit.value.len() > MAX_CELL_BYTES
            })
        {
            return Err(invalid(
                "A save supports up to 500 valid cells, each up to 2 KiB.",
            ));
        }
        let mut pending = BTreeMap::<u32, BTreeMap<usize, String>>::new();
        for edit in edits {
            pending
                .entry(edit.row)
                .or_default()
                .insert(edit.column as usize, edit.value);
        }
        let mut read = sheet.open_reader(&path)?;
        let owner = path
            .parent()
            .ok_or_else(|| invalid("Missing CSV parent folder"))?;
        let mut temporary = tempfile::NamedTempFile::new_in(owner)?;
        if sheet.bom {
            temporary.write_all(&[0xEF, 0xBB, 0xBF])?;
        }
        {
            let terminator = if sheet.crlf {
                Terminator::CRLF
            } else {
                Terminator::Any(b'\n')
            };
            let mut writer = WriterBuilder::new()
                .delimiter(sheet.delimiter)
                .terminator(terminator)
                .flexible(true)
                .from_writer(temporary.as_file_mut());
            let mut record = StringRecord::new();
            if !read.read_record(&mut record).map_err(parse)? {
                return Err(changed());
            }
            writer.write_record(&record).map_err(parse)?;
            for row in 0..sheet.file.row_count {
                check_active(&self.closed)?;
                if !read.read_record(&mut record).map_err(parse)? {
                    return Err(changed());
                }
                if let Some(edit) = pending.remove(&row) {
                    let width = edit
                        .last_key_value()
                        .map_or(record.len(), |(&last, _)| record.len().max(last + 1));
                    writer
                        .write_record((0..width).map(|i| {
                            edit.get(&i)
                                .map_or_else(|| record.get(i).unwrap_or(""), String::as_str)
                        }))
                        .map_err(parse)?;
                } else {
                    writer.write_record(&record).map_err(parse)?;
                }
            }
            writer.flush()?;
        }
        drop(read);
        // Authoritative re-check immediately before the rename: the cheap stamp can miss an
        // edit that keeps length and mtime, the content hash cannot.
        sheet.ensure_content(&path)?;
        let meta = path.metadata()?;
        temporary.as_file().set_permissions(meta.permissions())?;
        temporary.as_file().sync_all()?;
        check_active(&self.closed)?;
        temporary.persist(&path).map_err(|error| error.error)?;
        *current = None;
        Ok(self.load(&mut current, &path, relative, None)?.file.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_pages_filters_sorts_charts_and_saves_csv_in_its_original_dialect() {
        let temp = tempfile::tempdir().expect("tmp");
        let path = temp.path().join("tab.csv");
        std::fs::write(&path, "\u{feff}title;qty;price;cost\r\n\"alpha; beta\";3;2;=B2*C2\r\ngamma;10;1;=B3*C3\r\ndelta;1;4;=SUM(B4:C4)\r\n").expect("seed");
        let sheets = Sheets::new(temp.path().into());
        let file = sheets.open(&path).expect("open");
        assert_eq!(file.headers, ["title", "qty", "price", "cost"]);
        let mut query = SheetQuery {
            path: file.path.clone(),
            revision: file.revision.clone(),
            column: 0,
            offset: 0,
            limit: 3,
            order: SheetOrder {
                sort_column: Some(3),
                descending: true,
                ..SheetOrder::default()
            },
        };
        let page = sheets.page(&query).expect("page");
        assert_eq!(page.rows[0].row, 1);
        assert_eq!(page.rows[0].computed[3].as_deref(), Some("10"));
        assert_eq!(page.rows[1].values[0], "alpha; beta");
        query.order.filter = "alpha".into();
        assert_eq!(sheets.page(&query).expect("filtered").total, 1);
        assert_eq!(
            sheets
                .chart(&file.path, &file.revision, 3)
                .expect("chart")
                .1,
            [6.0, 10.0, 5.0]
        );
        let updated = sheets
            .save(
                &file.path,
                &file.revision,
                vec![SheetEdit {
                    row: 0,
                    column: 1,
                    value: "30".into(),
                }],
            )
            .expect("save");
        assert_ne!(updated.revision, file.revision);
        assert!(matches!(
            sheets.page(&query),
            Err(StorageError::Conflict(_))
        ));
        let bytes = std::fs::read_to_string(path).expect("csv");
        assert!(bytes.starts_with("\u{feff}title;qty;price;cost\r\n"));
        assert!(bytes.contains("\"alpha; beta\";30;2;=B2*C2\r\n"));
    }

    #[test]
    fn revision_is_a_content_hash_so_same_size_same_mtime_edits_conflict() {
        let temp = tempfile::tempdir().expect("tmp");
        let path = temp.path().join("t.csv");
        std::fs::write(&path, "a,b\n1,2\n").expect("seed");
        let sheets = Sheets::new(temp.path().into());
        let file = sheets.open(&path).expect("open");
        assert_eq!(
            file.revision,
            blake3::hash(b"a,b\n1,2\n").to_hex().to_string()
        );
        let before = std::fs::metadata(&path)
            .expect("meta")
            .modified()
            .expect("mtime");
        std::fs::write(&path, "a,b\n1,9\n").expect("same size edit");
        std::fs::File::options()
            .write(true)
            .open(&path)
            .expect("open")
            .set_modified(before)
            .expect("restore mtime");
        let edit = vec![SheetEdit {
            row: 0,
            column: 1,
            value: "5".into(),
        }];
        assert!(matches!(
            sheets.save("t.csv", &file.revision, edit),
            Err(StorageError::Conflict(_))
        ));
        assert_eq!(std::fs::read_to_string(&path).expect("kept"), "a,b\n1,9\n");
    }

    #[test]
    fn save_rechecks_the_content_right_before_persisting() {
        let temp = tempfile::tempdir().expect("tmp");
        let path = temp.path().join("t.csv");
        std::fs::write(&path, "a,b\n1,2\n").expect("seed");
        let sheets = Sheets::new(temp.path().into());
        let file = sheets.open(&path).expect("open");
        let (_, relative) = sheets.path(&path).expect("path");
        let mut current = sheets.current.lock();
        let sheet = sheets
            .load(&mut current, &path, relative, Some(&file.revision))
            .expect("load");
        std::fs::write(&path, "a,b\n1,9\n").expect("concurrent same-size write");
        assert!(matches!(
            sheet.ensure_content(&path),
            Err(StorageError::Conflict(_))
        ));
    }
}
