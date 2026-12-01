use crate::{Index, Result, StorageError, note::NoteRow};
use core_domain::data::{NoteViewPage, NoteViewQuery, NoteViewRow};
use rusqlite::{Connection, params};
use std::collections::BTreeMap;

pub(crate) fn write_properties(tx: &Connection, note: &NoteRow) -> Result<()> {
    // The usual no-frontmatter note requires no allocations or property inserts.
    tx.prepare_cached("DELETE FROM note_properties WHERE note_id = ?1")?
        .execute([&note.id])?;
    if note.properties.is_empty() {
        return Ok(());
    }
    let mut insert = tx.prepare_cached(
        "INSERT OR REPLACE INTO note_properties(note_id, field, value, numeric_value) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (field, text, number) in &note.properties {
        let number = number
            .as_ref()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|n| n.is_finite());
        insert.execute(params![note.id, field, text, number])?;
    }
    Ok(())
}

fn end_of_month(month: &str) -> Option<String> {
    let (year, number) = month.split_once('-')?;
    if year.len() != 4
        || number.len() != 2
        || !year
            .bytes()
            .chain(number.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let year = year.parse::<u32>().ok()?;
    let number = number.parse::<u32>().ok()?;
    match number {
        1..=11 => Some(format!("{year:04}-{:02}-01", number + 1)),
        12 if year < 9999 => Some(format!("{:04}-01-01", year + 1)),
        _ => None,
    }
}

impl Index {
    pub fn note_view(&self, query: &NoteViewQuery) -> Result<NoteViewPage> {
        if query.folder.len() > 1024
            || query.filter.len() > 256
            || [&query.filter_field, &query.sort_field, &query.date_field]
                .into_iter()
                .flatten()
                .any(|field| field.is_empty() || field.len() > 80)
            || query.folder.contains('\\')
            || (!query.folder.is_empty()
                && query
                    .folder
                    .split('/')
                    .any(|p| matches!(p, "." | ".." | "")))
        {
            return Err(StorageError::Invalid("Invalid note view query".into()));
        }
        let (start, end) = query
            .month
            .as_ref()
            .map(|month| {
                let end = end_of_month(month).ok_or_else(|| {
                    StorageError::Invalid("Use YYYY-MM for the calendar month".into())
                })?;
                if query.date_field.is_none() {
                    return Err(StorageError::Invalid(
                        "Choose a calendar date property".into(),
                    ));
                }
                Ok((format!("{month}-01"), end))
            })
            .transpose()?
            .unwrap_or_default();
        let folder_start = if query.folder.is_empty() {
            String::new()
        } else {
            format!("{}/", query.folder)
        };
        let folder_end = if query.folder.is_empty() {
            "\u{10ffff}".to_owned()
        } else {
            format!("{}0", query.folder)
        };
        let reader = self.reader.lock();
        let fields = {
            let mut stmt = reader.prepare_cached(
                "SELECT DISTINCT p.field FROM notes n JOIN note_properties p ON p.note_id=n.id
                 WHERE n.path>=?1 AND n.path<?2 ORDER BY p.field LIMIT 64",
            )?;
            stmt.query_map(params![folder_start, folder_end], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let filters = "
            n.path>=?1 AND n.path<?2
            AND (?3='' OR (?4 IS NULL AND (instr(lower(n.title),lower(?3))>0 OR instr(lower(n.path),lower(?3))>0))
                OR EXISTS (SELECT 1 FROM note_properties p WHERE p.note_id=n.id
                    AND (?4 IS NULL OR p.field=?4) AND instr(lower(p.value),lower(?3))>0))
            AND (?6='' OR EXISTS (SELECT 1 FROM note_properties p WHERE p.note_id=n.id
                AND p.field=?5 AND p.value>=?6 AND p.value<?7
                AND date(substr(p.value,1,10), '+0 days')=substr(p.value,1,10)))";
        // SQL fragments are fixed. Every folder, field and search value is bound.
        let total_sql = format!("SELECT count(*) FROM notes n WHERE {filters}");
        let total = reader.prepare_cached(&total_sql)?.query_row(
            params![
                folder_start,
                folder_end,
                query.filter,
                query.filter_field,
                query.date_field,
                start,
                end
            ],
            |row| row.get::<_, u32>(0),
        )?;
        let direction = if query.descending { "DESC" } else { "ASC" };
        let page_sql = format!(
            "SELECT n.id,n.title,n.path FROM notes n
             LEFT JOIN note_properties s ON s.note_id=n.id AND s.field=?8
             WHERE {filters}
             ORDER BY s.value IS NULL, s.numeric_value {direction},
                 COALESCE(s.value,n.title) COLLATE NOCASE {direction}, n.path
             LIMIT ?9 OFFSET ?10"
        );
        let mut pages = reader.prepare_cached(&page_sql)?;
        let rows = pages.query_map(
            params![
                folder_start,
                folder_end,
                query.filter,
                query.filter_field,
                query.date_field,
                start,
                end,
                query.sort_field,
                query.limit.clamp(1, 40),
                query.offset
            ],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )?;
        let mut properties =
            reader.prepare_cached("SELECT field,value FROM note_properties WHERE note_id=?1")?;
        let mut notes = Vec::new();
        for result in rows {
            let (id, title, path) = result?;
            let fields = properties
                .query_map([&id], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
            notes.push(NoteViewRow {
                id: id.parse()?,
                title,
                path,
                fields,
            });
        }
        Ok(NoteViewPage {
            fields,
            total,
            rows: notes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_scalar_frontmatter_by_folder_field_month_and_numeric_order() {
        let tree = tempfile::tempdir().expect("workspace");
        let root = tree.path();
        std::fs::create_dir(root.join("projects")).expect("projects");
        for (path, title, amount, date) in [
            ("projects/a.md", "Alpha", 2, "2026-11-03"),
            ("projects/b.md", "Beta", 20, "2026-11-18"),
            ("projects/c.md", "Other month", 200, "2026-12-01"),
            ("outside.md", "Outside", 500, "2026-11-25"),
        ] {
            std::fs::write(root.join(path), format!("---\ntitle: {title}\nimporte: {amount}\nfecha: {date}\nestado: Listo\n---\n# {title}\n")).expect("note");
        }
        let index = Index::open(root).expect("index");
        index.full_scan(&mut |_, _| {}).expect("scan");
        let query = NoteViewQuery {
            folder: "projects".into(),
            filter: "listo".into(),
            filter_field: Some("estado".into()),
            sort_field: Some("importe".into()),
            descending: true,
            date_field: Some("fecha".into()),
            month: Some("2026-11".into()),
            offset: 0,
            limit: 1,
        };
        let page = index.note_view(&query).expect("query");
        assert_eq!(page.total, 2);
        assert_eq!(page.rows[0].title, "Beta");
        assert_eq!(page.rows[0].fields["fecha"], "2026-11-18");
        std::fs::remove_file(root.join("projects/b.md")).expect("remove fixture note");
        index
            .apply_changes(&[root.join("projects/b.md")])
            .expect("sync");
        assert_eq!(index.note_view(&query).expect("updated").total, 1);
    }
}
