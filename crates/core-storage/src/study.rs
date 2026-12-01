use crate::{Index, Result, StorageError, note::NoteRow};
use core_domain::{CardKind, NoteId, Paper, StudyCard};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::{HashMap, HashSet};

/// Minimal card metadata used for scheduling and concept membership.
#[derive(Debug)]
pub struct CardLocator {
    pub id: String,
    pub note_id: String,
    pub anchor: String,
    pub kind: CardKind,
}

pub(crate) fn write_cards(tx: &Connection, note: &NoteRow) -> Result<()> {
    tx.prepare_cached("DELETE FROM cards WHERE note_id = ?1")?
        .execute([&note.id])?;
    if note.cards.is_empty() {
        return Ok(());
    }
    let mut anchors = HashSet::new();
    let mut occurrences = HashMap::new();
    let mut insert = tx.prepare_cached(
        "INSERT INTO cards(id, note_id, anchor, line, kind, front, back)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for card in &note.cards {
        let kind = card.kind.as_str();
        let anchor = if let Some(anchor) = &card.anchor {
            if !anchors.insert(anchor) {
                continue;
            }
            anchor.clone()
        } else {
            let number = occurrences
                .entry((kind, card.front.as_str()))
                .or_insert(0_u32);
            *number += 1;
            format!(
                "~{}-{}-{}",
                kind,
                blake3::hash(card.front.as_bytes()).to_hex(),
                number
            )
        };
        let id = blake3::hash(format!("{}\0{}", note.id, anchor).as_bytes())
            .to_hex()
            .to_string();
        insert.execute(params![
            id, note.id, anchor, card.line, kind, card.front, card.back
        ])?;
    }
    Ok(())
}

fn kind(value: &str) -> CardKind {
    if value == "recall" {
        CardKind::Recall
    } else {
        CardKind::Derivation
    }
}

fn read_card(row: &Row<'_>) -> rusqlite::Result<StudyCard> {
    let note: String = row.get(1)?;
    let note_id = note.parse::<NoteId>().map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(StudyCard {
        id: row.get(0)?,
        note_id,
        note_title: row.get(2)?,
        anchor: row.get(3)?,
        line: row.get(4)?,
        kind: kind(&row.get::<_, String>(5)?),
        front: row.get(6)?,
        back: row.get(7)?,
    })
}

impl Index {
    pub fn bibliography_batch(&self, after: &str) -> Result<Vec<Paper>> {
        let reader = self.reader.lock();
        let mut stmt = reader.prepare_cached(
            "SELECT json FROM papers WHERE cite_key > ?1 ORDER BY cite_key LIMIT 64",
        )?;
        let rows = stmt.query_map([after], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }

    pub fn study_card_locations(&self) -> Result<Vec<CardLocator>> {
        let reader = self.reader.lock();
        let mut stmt = reader
            .prepare_cached("SELECT id, note_id, anchor, kind FROM cards ORDER BY note_id, line")?;
        let rows = stmt.query_map([], |row| {
            Ok(CardLocator {
                id: row.get(0)?,
                note_id: row.get(1)?,
                anchor: row.get(2)?,
                kind: kind(&row.get::<_, String>(3)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn study_card(&self, id: &str) -> Result<StudyCard> {
        self.reader
            .lock()
            .prepare_cached(
                "SELECT c.id, n.id, n.title, c.anchor, c.line, c.kind, c.front, c.back
             FROM cards c JOIN notes n ON n.id = c.note_id WHERE c.id = ?1",
            )?
            .query_row([id], read_card)
            .optional()?
            .ok_or_else(|| StorageError::NotFound("Study card".into()))
    }

    /// Fetch export batches so the archive writer never retains every card body.
    pub fn study_card_batch(&self, after: &str) -> Result<Vec<StudyCard>> {
        let reader = self.reader.lock();
        let mut stmt = reader.prepare_cached(
            "SELECT c.id, n.id, n.title, c.anchor, c.line, c.kind, c.front, c.back
             FROM cards c JOIN notes n ON n.id = c.note_id WHERE c.id > ?1 ORDER BY c.id LIMIT 64",
        )?;
        let rows = stmt.query_map([after], read_card)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
