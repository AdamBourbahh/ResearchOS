use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashSet},
    fs,
    path::PathBuf,
    sync::Arc,
    time::SystemTime,
};

use core_domain::{
    CellValue, CiteKey, EntityRef, IndexEvent, SotaColumnType, SotaEdit, SotaMatrix, SotaPage,
    SotaRow, SotaSummary,
};
use rusqlite::params;

use super::{
    Literature, MAX_JSON_BYTES, MISSING_REVISION, event, invalid, read_bounded, revision, save_json,
};
use crate::{Result, StorageError};

#[derive(Debug, Clone)]
pub(super) struct MatrixSnapshot {
    stamp: (SystemTime, u64),
    revision: String,
    matrix: Arc<SotaMatrix>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && !super::reserved_windows_name(id)
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

impl Literature {
    fn matrix_path(&self, id: &str) -> Result<PathBuf> {
        if !valid_id(id) {
            return Err(invalid("Invalid SOTA matrix ID"));
        }
        Ok(self.root.join("sota").join(format!("{id}.json")))
    }

    fn snapshot(&self, id: &str, force: bool) -> Result<MatrixSnapshot> {
        let path = self.existing_file(&self.matrix_path(id)?)?;
        let meta = fs::metadata(&path)?;
        let stamp = (meta.modified()?, meta.len());
        if !force && let Some(entry) = self.matrices.lock().get(id).filter(|x| x.stamp == stamp) {
            return Ok(entry.clone());
        }
        let bytes = read_bounded(&path, MAX_JSON_BYTES)?;
        let matrix: SotaMatrix = serde_json::from_slice(&bytes)?;
        matrix.validate()?;
        if matrix.name.trim().is_empty() || matrix.name.len() > 512 {
            return Err(invalid("Invalid matrix name"));
        }
        let entry = MatrixSnapshot {
            stamp,
            revision: revision(&bytes),
            matrix: Arc::new(matrix),
        };
        let mut cache = self.matrices.lock();
        if cache.len() >= 8 {
            cache.clear();
        }
        cache.insert(id.into(), entry.clone());
        Ok(entry)
    }

    pub(super) fn reconcile_sota(&self, emit: &dyn Fn(IndexEvent)) -> Result<()> {
        let known = {
            let reader = self.index.reader.lock();
            let mut statement = reader.prepare_cached(
                "SELECT s.name, f.hash FROM sota_matrices s JOIN files f ON f.path=s.path",
            )?;
            statement
                .query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
                })?
                .collect::<rusqlite::Result<BTreeMap<_, _>>>()?
        };
        let mut seen = HashSet::new();
        let folder = self.root.join("sota");
        if folder.is_dir() && folder.canonicalize()?.starts_with(&self.root) {
            for dirent in fs::read_dir(&folder)? {
                self.check_active()?;
                let path = dirent?.path();
                if !path.extension().is_some_and(|x| x == "json") {
                    continue;
                }
                let Some(id) = path
                    .file_stem()
                    .and_then(|x| x.to_str())
                    .filter(|x| valid_id(x))
                else {
                    continue;
                };
                seen.insert(id.to_owned());
                let meta = match fs::metadata(&path) {
                    Ok(meta) if meta.is_file() => meta,
                    _ => continue,
                };
                let mtime = crate::index::mtime_ms(&meta);
                match self.snapshot(id, false) {
                    Ok(entry) => {
                        if known
                            .get(id)
                            .is_some_and(|hash| hash == entry.revision.as_bytes())
                        {
                            continue;
                        }
                        self.index_matrix(id, &entry, mtime)?;
                        event(emit, EntityRef::Sota { matrix: id.into() });
                    }
                    Err(error) => {
                        // Preserve the previous index entry during an incomplete external write.
                        emit(IndexEvent::Error {
                            message: format!("SOTA {id}: {error}"),
                        });
                    }
                }
            }
        }
        for id in known.keys().filter(|id| !seen.contains(*id)) {
            let mut writer = self.index.writer.lock();
            let tx = writer.transaction()?;
            tx.prepare_cached("DELETE FROM files WHERE path=?1 AND kind='sota'")?
                .execute([format!("sota/{id}.json")])?;
            tx.prepare_cached("DELETE FROM search_docs WHERE kind='sota' AND ref_id=?1")?
                .execute([id])?;
            tx.commit()?;
            self.matrices.lock().remove(id);
            event(emit, EntityRef::Sota { matrix: id.clone() });
        }
        Ok(())
    }

    fn index_matrix(&self, id: &str, entry: &MatrixSnapshot, mtime: i64) -> Result<()> {
        let path = format!("sota/{id}.json");
        let mut writer = self.index.writer.lock();
        let tx = writer.transaction()?;
        let mat = &entry.matrix;
        tx.prepare_cached("INSERT INTO files(path,kind,mtime_ms,size,hash) VALUES(?1,'sota',?2,?3,?4)
            ON CONFLICT(path) DO UPDATE SET mtime_ms=excluded.mtime_ms,size=excluded.size,hash=excluded.hash")?
            .execute(params![path, mtime, entry.stamp.1 as i64, entry.revision.as_bytes()])?;
        tx.prepare_cached("INSERT INTO sota_matrices(name,title,path,n_rows,n_cols,updated_ms) VALUES(?1,?2,?3,?4,?5,?6)
            ON CONFLICT(name) DO UPDATE SET title=excluded.title,path=excluded.path,n_rows=excluded.n_rows,n_cols=excluded.n_cols,updated_ms=excluded.updated_ms")?
            .execute(params![id, mat.name, path, mat.rows.len() as i64, mat.columns.len() as i64, mtime])?;
        let body = format!(
            "{id} {} {}",
            mat.description.as_deref().unwrap_or_default(),
            mat.columns
                .iter()
                .map(|c| c.label.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        );
        tx.prepare_cached(
            "INSERT INTO search_docs(kind,ref_id,title,body) VALUES('sota',?1,?2,?3)
            ON CONFLICT(kind,ref_id) DO UPDATE SET title=excluded.title,body=excluded.body",
        )?
        .execute(params![id, mat.name, body])?;
        tx.commit()?;
        Ok(())
    }

    pub fn sota_list(&self) -> Result<Vec<SotaSummary>> {
        let reader = self.index.reader.lock();
        let mut statement = reader.prepare_cached(
            "SELECT name,title,n_rows FROM sota_matrices ORDER BY title COLLATE NOCASE,name",
        )?;
        Ok(statement
            .query_map([], |r| {
                Ok(SotaSummary {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    row_count: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn sota_create(
        &self,
        id: &str,
        name: &str,
        description: Option<String>,
    ) -> Result<SotaSummary> {
        let _guard = self.mutations.lock();
        self.check_ready()?;
        if !valid_id(id)
            || id != id.to_ascii_lowercase()
            || name.trim().is_empty()
            || name.len() > 512
        {
            return Err(invalid(
                "Provide a title and a lowercase ID using letters, numbers, hyphens, or underscores",
            ));
        }
        let path = self.matrix_path(id)?;
        self.folder("sota")?;
        let matrix = SotaMatrix {
            name: name.trim().into(),
            description,
            columns: Vec::new(),
            rows: Vec::new(),
        };
        save_json(&path, &matrix, MISSING_REVISION)?;
        let entry = self.snapshot(id, true)?;
        self.index_matrix(id, &entry, crate::index::mtime_ms(&fs::metadata(path)?))?;
        Ok(SotaSummary {
            id: id.into(),
            name: matrix.name,
            row_count: 0,
        })
    }

    pub fn sota_page(
        &self,
        id: &str,
        offset: u32,
        limit: u32,
        sort: Option<&str>,
        descending: Option<bool>,
        paper: Option<&CiteKey>,
    ) -> Result<SotaPage> {
        let entry = self.snapshot(id, false)?;
        let matrix = &entry.matrix;
        let mut rows: Vec<_> = matrix
            .rows
            .iter()
            .filter(|row| paper.is_none_or(|p| &row.paper == p))
            .collect();
        if let Some(key) = sort {
            let column = matrix
                .column(key)
                .ok_or_else(|| invalid("Unknown sort column"))?;
            let descending = descending.unwrap_or(
                column.ty == SotaColumnType::Metric && column.higher_is_better.unwrap_or(true),
            );
            rows.sort_by(|a, b| {
                compare_cells(a.cells.get(key), b.cells.get(key), descending)
                    .then_with(|| a.paper.cmp(&b.paper))
            });
        }
        let total = rows.len() as u32;
        let rows = rows
            .into_iter()
            .skip(offset as usize)
            .take(limit.clamp(1, 100) as usize)
            .cloned()
            .collect();
        let best = matrix
            .columns
            .iter()
            .filter(|c| c.ty == SotaColumnType::Metric)
            .filter_map(|c| {
                matrix
                    .best_in_column(&c.key)
                    .map(|p| (c.key.clone(), p.clone()))
            })
            .collect();
        Ok(SotaPage {
            id: id.into(),
            name: matrix.name.clone(),
            description: matrix.description.clone(),
            revision: entry.revision,
            columns: matrix.columns.clone(),
            rows,
            total,
            best,
        })
    }

    pub fn sota_edit(&self, id: &str, expected: &str, edit: SotaEdit) -> Result<String> {
        let _guard = self.mutations.lock();
        self.check_ready()?;
        let path = self.matrix_path(id)?;
        let entry = self.snapshot(id, true)?;
        if entry.revision != expected {
            return Err(StorageError::Conflict(
                "Matrix changed on disk. Reload and try again.".into(),
            ));
        }
        let mut matrix = (*entry.matrix).clone();
        match edit {
            SotaEdit::Column { previous, column } => {
                if !valid_id(&column.key) || column.label.trim().is_empty() {
                    return Err(invalid("Provide a column label and a key without spaces"));
                }
                if matrix
                    .columns
                    .iter()
                    .any(|c| c.key == column.key && previous.as_deref() != Some(c.key.as_str()))
                {
                    return Err(invalid("A column already uses that key"));
                }
                if let Some(previous) = previous {
                    let old = matrix
                        .columns
                        .iter_mut()
                        .find(|c| c.key == previous)
                        .ok_or_else(|| invalid("Unknown column"))?;
                    let old_key = std::mem::replace(old, column.clone()).key;
                    if old_key != column.key {
                        for row in &mut matrix.rows {
                            if let Some(value) = row.cells.remove(&old_key) {
                                row.cells.insert(column.key.clone(), value);
                            }
                        }
                    }
                } else {
                    matrix.columns.push(column);
                }
            }
            SotaEdit::RemoveColumn { column } => {
                let index = matrix
                    .columns
                    .iter()
                    .position(|c| c.key == column)
                    .ok_or_else(|| invalid("Unknown column"))?;
                matrix.columns.remove(index);
                for row in &mut matrix.rows {
                    row.cells.remove(&column);
                }
            }
            SotaEdit::AddRow { paper } => {
                self.paper(&paper)?;
                matrix.rows.push(SotaRow {
                    paper,
                    cells: BTreeMap::new(),
                });
            }
            SotaEdit::RemoveRow { paper } => {
                let index = matrix
                    .rows
                    .iter()
                    .position(|r| r.paper == paper)
                    .ok_or_else(|| invalid("Unknown row"))?;
                matrix.rows.remove(index);
            }
            SotaEdit::Cell {
                paper,
                column,
                value,
            } => {
                if matrix.column(&column).is_none() {
                    return Err(invalid("Unknown column"));
                }
                let row = matrix
                    .rows
                    .iter_mut()
                    .find(|r| r.paper == paper)
                    .ok_or_else(|| invalid("Unknown row"))?;
                if let CellValue::Url(url) = &value
                    && !url::Url::parse(url)
                        .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
                {
                    return Err(invalid("Enter an HTTP or HTTPS URL"));
                }
                if matches!(value, CellValue::Empty) {
                    row.cells.remove(&column);
                } else {
                    row.cells.insert(column, value);
                }
            }
        }
        matrix.validate()?;
        self.check_active()?;
        let revision = save_json(&path, &matrix, expected)?;
        let entry = self.snapshot(id, true)?;
        self.index_matrix(id, &entry, crate::index::mtime_ms(&fs::metadata(path)?))?;
        Ok(revision)
    }

    pub fn sota_latex(&self, id: &str) -> Result<String> {
        let entry = self.snapshot(id, false)?;
        let matrix = &entry.matrix;
        let alignment: String = std::iter::once('l')
            .chain(matrix.columns.iter().map(|c| {
                if matches!(c.ty, SotaColumnType::Metric | SotaColumnType::Number) {
                    'r'
                } else {
                    'l'
                }
            }))
            .collect();
        let mut out = format!("\\begin{{tabular}}{{{alignment}}}\n\\hline\nPaper");
        for column in &matrix.columns {
            out.push_str(" & ");
            out.push_str(&escape(&column.label));
            if let Some(unit) = column.unit.as_deref().filter(|unit| !unit.is_empty()) {
                out.push_str(&format!(" ({})", escape(unit)));
            }
        }
        out.push_str(" \\\\\n\\hline\n");
        for row in &matrix.rows {
            out.push_str(&escape(row.paper.as_str()));
            for column in &matrix.columns {
                out.push_str(" & ");
                let cell = match row.cells.get(&column.key) {
                    Some(CellValue::Number(n)) => n.to_string(),
                    Some(CellValue::Bool(b)) => {
                        if *b {
                            "Yes".into()
                        } else {
                            "No".into()
                        }
                    }
                    Some(CellValue::Text(t) | CellValue::Url(t)) => escape(t),
                    _ => "--".into(),
                };
                out.push_str(&cell);
            }
            out.push_str(" \\\\\n");
        }
        out.push_str("\\hline\n\\end{tabular}\n");
        Ok(out)
    }
}

fn compare_cells(a: Option<&CellValue>, b: Option<&CellValue>, desc: bool) -> Ordering {
    let order = match (
        a.filter(|v| !matches!(v, CellValue::Empty)),
        b.filter(|v| !matches!(v, CellValue::Empty)),
    ) {
        (None, None) => return Ordering::Equal,
        (None, _) => return Ordering::Greater,
        (_, None) => return Ordering::Less,
        (Some(CellValue::Number(a)), Some(CellValue::Number(b))) => a.total_cmp(b),
        (Some(CellValue::Bool(a)), Some(CellValue::Bool(b))) => a.cmp(b),
        (
            Some(CellValue::Text(a) | CellValue::Url(a)),
            Some(CellValue::Text(b) | CellValue::Url(b)),
        ) => a.to_lowercase().cmp(&b.to_lowercase()),
        _ => Ordering::Equal,
    };
    if desc { order.reverse() } else { order }
}

fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\textbackslash{}"),
            '~' => out.push_str("\\textasciitilde{}"),
            '^' => out.push_str("\\textasciicircum{}"),
            '&' | '%' | '$' | '#' | '_' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}
