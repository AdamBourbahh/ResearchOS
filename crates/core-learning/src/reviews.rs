use crate::{Learning, Result, checked_existing, invalid, io_error, revision};
use core_domain::{
    DueCard, IpcError, IpcErrorCode, ReviewQueue, ReviewRating, ReviewRequest, UnixMillis,
};
use fsrs::{FSRS, MemoryState};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};

const DAY: i64 = 86_400_000;
const REVIEW_PATH: &str = ".researchos/srs/reviews.jsonl";

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Review {
    card_id: String,
    at_ms: UnixMillis,
    rating: ReviewRating,
}

#[derive(Debug)]
pub(crate) struct Schedule {
    pub due_ms: UnixMillis,
    pub last_ms: UnixMillis,
    pub memory: MemoryState,
    pub active_rating: ReviewRating,
}

type History = HashMap<String, Schedule>;

fn update(history: &mut History, model: &FSRS, review: Review) -> Result<()> {
    let previous = history.get(&review.card_id);
    let elapsed = previous.map_or(0, |p| review.at_ms.saturating_sub(p.last_ms));
    if elapsed < 0 {
        return Err(invalid(
            "Review timestamps must be chronological for each card",
        ));
    }
    let days = u32::try_from(elapsed / DAY).unwrap_or(u32::MAX);
    let states = model
        .next_states(previous.map(|p| p.memory), 0.9, days)
        .map_err(|error| {
            IpcError::new(IpcErrorCode::Internal, format!("FSRS schedule: {error}"))
        })?;
    let state = match review.rating {
        ReviewRating::Again => states.again,
        ReviewRating::Hard => states.hard,
        ReviewRating::Good => states.good,
        ReviewRating::Easy => states.easy,
    };
    let interval = if review.rating == ReviewRating::Again {
        // A short relearning step allows another attempt in the same session.
        600_000
    } else {
        ((f64::from(state.interval) * DAY as f64).round() as i64).clamp(600_000, 36_500 * DAY)
    };
    history.insert(
        review.card_id,
        Schedule {
            due_ms: review.at_ms.saturating_add(interval),
            last_ms: review.at_ms,
            memory: state.memory,
            active_rating: review.rating,
        },
    );
    Ok(())
}

// Returns the valid prefix and whether a newline is needed before appending.
fn replay(file: &File, model: &FSRS) -> Result<(History, u64, bool)> {
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    let mut history = HashMap::new();
    let mut prefix = 0;
    let mut line_number = 0;
    loop {
        line.clear();
        let bytes = reader.read_until(b'\n', &mut line).map_err(io_error)?;
        if bytes == 0 {
            return Ok((history, prefix, false));
        }
        line_number += 1;
        let complete = line.ends_with(b"\n");
        if !line.iter().all(u8::is_ascii_whitespace) {
            match serde_json::from_slice::<Review>(&line) {
                Ok(review) if review.at_ms > 0 && !review.card_id.is_empty() => {
                    update(&mut history, model, review)?;
                }
                Err(error) if !complete && error.is_eof() => return Ok((history, prefix, false)),
                _ => {
                    return Err(IpcError::new(
                        IpcErrorCode::Parse,
                        format!("Invalid review log entry on line {line_number}"),
                    ));
                }
            }
        }
        prefix += bytes as u64;
        if !complete {
            return Ok((history, prefix, true));
        }
    }
}

impl Learning {
    pub(crate) fn history(&self) -> Result<History> {
        let Some(path) = checked_existing(&self.root, &self.root.join(REVIEW_PATH))? else {
            return Ok(History::new());
        };
        let file = File::open(path).map_err(io_error)?;
        file.lock_shared().map_err(io_error)?;
        Ok(replay(&file, &FSRS::default())?.0)
    }

    pub fn queue(&self, now: UnixMillis) -> Result<ReviewQueue> {
        let history = self.history()?;
        let cards = self.index.study_card_locations()?;
        let mut next = None;
        let mut due = 0_u32;
        let mut next_due_ms = None;
        for locator in &cards {
            let scheduled = history.get(&locator.id);
            let at = scheduled.map_or(0, |s| s.due_ms);
            if at <= now {
                due = due.saturating_add(1);
                // Review scheduled items before introducing unseen cards.
                let rank = (scheduled.is_none(), at);
                if next.as_ref().is_none_or(|(best, _, _)| rank < *best) {
                    next = Some((rank, &locator.id, scheduled));
                }
            } else {
                next_due_ms = Some(next_due_ms.map_or(at, |best: i64| best.min(at)));
            }
        }
        let next = next
            .map(|((_, due_ms), id, scheduled)| -> Result<DueCard> {
                let card = self.index.study_card(id)?;
                Ok(DueCard {
                    revision: revision(&card),
                    card,
                    due_ms,
                    last_review_ms: scheduled.map(|s| s.last_ms),
                })
            })
            .transpose()?;
        Ok(ReviewQueue {
            next,
            due,
            total: u32::try_from(cards.len()).unwrap_or(u32::MAX),
            next_due_ms,
        })
    }

    pub fn review(&self, request: ReviewRequest, now: UnixMillis) -> Result<()> {
        self.check_open()?;
        let card = self.index.study_card(&request.id)?;
        if revision(&card) != request.revision {
            return Err(IpcError::new(
                IpcErrorCode::Conflict,
                "The card changed. Reload the review queue.",
            ));
        }
        let path = self.root.join(REVIEW_PATH);
        let config = self.root.join(".researchos");
        checked_existing(&self.root, &config)?
            .ok_or_else(|| invalid("Workspace metadata is missing"))?;
        let directory = config.join("srs");
        match fs::create_dir(&directory) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(io_error(error)),
        }
        checked_existing(&self.root, &directory)?
            .ok_or_else(|| invalid("Review directory is missing"))?;
        if let Ok(meta) = path.symlink_metadata()
            && !meta.file_type().is_file()
        {
            return Err(invalid("Review history must be a regular file"));
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(io_error)?;
        file.lock().map_err(io_error)?;
        let model = FSRS::default();
        let (mut history, prefix, separator) = replay(&file, &model)?;
        let last = history.get(&card.id);
        if request.last_review_ms != last.map(|s| s.last_ms) || last.is_some_and(|s| s.due_ms > now)
        {
            return Err(IpcError::new(
                IpcErrorCode::Conflict,
                "This card has already been rescheduled. Reload the review queue.",
            ));
        }
        let review = Review {
            card_id: card.id,
            at_ms: now.max(1),
            rating: request.rating,
        };
        let record = serde_json::to_vec(&review).map_err(io_error)?;
        update(&mut history, &model, review)?;
        self.check_open()?;
        if file.metadata().map_err(io_error)?.len() != prefix {
            file.set_len(prefix).map_err(io_error)?;
        }
        file.seek(SeekFrom::Start(prefix)).map_err(io_error)?;
        let mut line = Vec::with_capacity(record.len() + 2);
        if separator {
            line.push(b'\n');
        }
        line.extend_from_slice(&record);
        line.push(b'\n');
        file.write_all(&line)
            .and_then(|()| file.sync_data())
            .map_err(io_error)?;
        Ok(())
    }
}
