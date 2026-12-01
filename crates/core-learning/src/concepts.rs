use crate::{Learning, Result, checked_existing, invalid, io_error, reviews::Schedule};
use core_domain::{
    CardKind, ConceptCatalog, ConceptCourse, ConceptStatus, Mastery, NoteId, ReviewRating,
};
use core_storage::CardLocator;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

const MAX_COURSE_BYTES: u64 = 256 * 1024;
const MAX_CONCEPTS: usize = 1_000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CourseSpec {
    title: String,
    concepts: Vec<ConceptSpec>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConceptSpec {
    id: String,
    title: String,
    note: Option<NoteId>,
    #[serde(default)]
    cards: Vec<String>,
    #[serde(default)]
    prerequisites: Vec<String>,
}

fn atom(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn course(
    id: String,
    spec: CourseSpec,
    cards: &HashMap<&str, Vec<&CardLocator>>,
    history: &HashMap<String, Schedule>,
) -> Result<ConceptCourse> {
    if spec.title.trim().is_empty() || spec.title.len() > 200 || spec.concepts.len() > MAX_CONCEPTS
    {
        return Err(invalid("Invalid course title or too many concepts"));
    }
    let mut ids = BTreeMap::new();
    for (i, concept) in spec.concepts.iter().enumerate() {
        if !atom(&concept.id)
            || ids.insert(concept.id.as_str(), i).is_some()
            || concept.title.trim().is_empty()
            || concept.title.len() > 200
            || (!concept.cards.is_empty() && concept.note.is_none())
            || concept.cards.iter().any(|key| !atom(key))
        {
            return Err(invalid(format!(
                "Invalid or duplicate concept {}",
                concept.id
            )));
        }
    }
    let mut pending = vec![0; spec.concepts.len()];
    let mut outgoing = vec![Vec::new(); spec.concepts.len()];
    for (i, concept) in spec.concepts.iter().enumerate() {
        for parent in &concept.prerequisites {
            let Some(&j) = ids.get(parent.as_str()) else {
                return Err(invalid(format!(
                    "Unknown prerequisite {parent} for {}",
                    concept.id
                )));
            };
            if outgoing[j].last() == Some(&i) {
                return Err(invalid(format!(
                    "Repeated prerequisite {parent} for {}",
                    concept.id
                )));
            }
            outgoing[j].push(i);
            pending[i] += 1;
        }
    }
    let mut ready: VecDeque<_> = (0..pending.len()).filter(|&i| pending[i] == 0).collect();
    let mut levels = vec![Mastery::Unseen; pending.len()];
    let mut concepts = Vec::with_capacity(pending.len());
    while let Some(i) = ready.pop_front() {
        let concept = &spec.concepts[i];
        let linked = concept
            .note
            .as_ref()
            .and_then(|note| cards.get(note.as_str()));
        let assigned: Vec<_> = linked
            .into_iter()
            .flatten()
            .copied()
            .filter(|card| concept.cards.is_empty() || concept.cards.contains(&card.anchor))
            .collect();
        let reviewed = assigned.iter().filter_map(|card| history.get(&card.id));
        let blocked_by: Vec<_> = concept
            .prerequisites
            .iter()
            .filter(|parent| levels[ids[parent.as_str()]] != Mastery::Mastered)
            .cloned()
            .collect();
        let missing_cards = concept
            .cards
            .iter()
            .any(|anchor| !assigned.iter().any(|card| card.anchor == *anchor));
        let mastery = if !assigned.is_empty()
            && !missing_cards
            && blocked_by.is_empty()
            && assigned.iter().all(|card| {
                history.get(&card.id).is_some_and(|s| {
                    s.memory.stability >= 21.0
                        && matches!(s.active_rating, ReviewRating::Good | ReviewRating::Easy)
                })
            }) {
            Mastery::Mastered
        } else if assigned.iter().any(|card| {
            card.kind == CardKind::Derivation
                && history.get(&card.id).is_some_and(|s| {
                    matches!(s.active_rating, ReviewRating::Good | ReviewRating::Easy)
                })
        }) {
            Mastery::Derived
        } else if reviewed.count() > 0 {
            Mastery::Learning
        } else {
            Mastery::Unseen
        };
        levels[i] = mastery;
        concepts.push(ConceptStatus {
            id: concept.id.clone(),
            title: concept.title.clone(),
            prerequisites: concept.prerequisites.clone(),
            blocked_by,
            note: concept.note.clone(),
            card_count: assigned.len() as u32,
            mastery,
        });
        for &j in &outgoing[i] {
            pending[j] -= 1;
            if pending[j] == 0 {
                ready.push_back(j);
            }
        }
    }
    if concepts.len() != pending.len() {
        return Err(invalid("The prerequisite graph contains a cycle"));
    }
    Ok(ConceptCourse {
        id,
        title: spec.title,
        concepts,
    })
}

fn read_course(path: &Path) -> Result<CourseSpec> {
    let mut body = Vec::new();
    File::open(path)
        .map_err(io_error)?
        .take(MAX_COURSE_BYTES + 1)
        .read_to_end(&mut body)
        .map_err(io_error)?;
    if body.len() as u64 > MAX_COURSE_BYTES {
        return Err(invalid("Course file exceeds 256 KiB"));
    }
    serde_yaml_ng::from_slice(&body).map_err(|error| {
        core_domain::IpcError::new(core_domain::IpcErrorCode::Parse, error.to_string())
    })
}

impl Learning {
    pub fn concepts(&self) -> Result<ConceptCatalog> {
        let mut result = ConceptCatalog {
            courses: Vec::new(),
            issues: Vec::new(),
        };
        let Some(root) = checked_existing(&self.root, &self.root.join("courses"))? else {
            return Ok(result);
        };
        let history = self.history()?;
        let locations = self.index.study_card_locations()?;
        let mut cards = HashMap::<_, Vec<_>>::new();
        for card in &locations {
            cards.entry(card.note_id.as_str()).or_default().push(card);
        }
        let mut entries = fs::read_dir(root)
            .map_err(io_error)?
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(io_error)?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            if !entry.file_type().map_err(io_error)?.is_dir() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path().join("concepts.yaml");
            let outcome = checked_existing(&self.root, &path).and_then(|path| {
                path.map(|path| course(id.clone(), read_course(&path)?, &cards, &history))
                    .transpose()
            });
            match outcome {
                Ok(Some(course)) => result.courses.push(course),
                Ok(None) => {}
                Err(error) => result
                    .issues
                    .push(format!("courses/{id}/concepts.yaml: {}", error.message)),
            }
        }
        Ok(result)
    }
}
