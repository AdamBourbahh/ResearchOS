use crate::{Learning, Result, checked_existing, invalid, io_error, revision};
use core_domain::{
    DueCard, IpcError, IpcErrorCode, ReviewQueue, ReviewRating, ReviewRequest, UnixMillis,
};
use fsrs::{FSRS, MemoryState};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::path::Path;

const DAY: i64 = 86_400_000;
const REVIEW_PATH: &str = ".researchos/srs/reviews.jsonl";
const BAD_FILE: &str = "reviews.bad.jsonl";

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

/// Result of replaying the append-only log.
struct Replay {
    history: History,
    /// Length of the valid prefix; appends resume here.
    prefix: u64,
    /// Whether a newline is needed before appending.
    separator: bool,
    /// Unreadable lines (corrupt JSON, bad fields, out-of-order timestamps), skipped so one
    /// damaged entry never blocks studying.
    bad: Vec<Vec<u8>>,
}

fn replay(file: &File, model: &FSRS) -> Result<Replay> {
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    let mut out = Replay {
        history: HashMap::new(),
        prefix: 0,
        separator: false,
        bad: Vec::new(),
    };
    loop {
        line.clear();
        let bytes = reader.read_until(b'\n', &mut line).map_err(io_error)?;
        if bytes == 0 {
            return Ok(out);
        }
        let complete = line.ends_with(b"\n");
        if !line.iter().all(u8::is_ascii_whitespace) {
            match serde_json::from_slice::<Review>(&line) {
                Ok(review) if review.at_ms > 0 && !review.card_id.is_empty() => {
                    match update(&mut out.history, model, review) {
                        Ok(()) => {}
                        Err(e) if e.code == IpcErrorCode::InvalidInput => {
                            out.bad.push(trim_line(&line));
                        }
                        Err(e) => return Err(e),
                    }
                }
                // A torn final append is overwritten by the next review.
                Err(error) if !complete && error.is_eof() => return Ok(out),
                _ => out.bad.push(trim_line(&line)),
            }
        }
        out.prefix += bytes as u64;
        if !complete {
            out.separator = true;
            return Ok(out);
        }
    }
}

fn trim_line(line: &[u8]) -> Vec<u8> {
    line.trim_ascii_end().to_vec()
}

/// Copies skipped lines to `reviews.bad.jsonl` (only lines not already quarantined).
fn quarantine(directory: &Path, bad: &[Vec<u8>]) -> Result<()> {
    if bad.is_empty() {
        return Ok(());
    }
    let path = directory.join(BAD_FILE);
    if let Ok(meta) = path.symlink_metadata()
        && !meta.file_type().is_file()
    {
        return Err(invalid("Quarantine log must be a regular file"));
    }
    let existing = fs::read(&path).unwrap_or_default();
    let known: HashSet<&[u8]> = existing
        .split(|b| *b == b'\n')
        .map(<[u8]>::trim_ascii_end)
        .collect();
    let mut add = Vec::new();
    for entry in bad {
        if !known.contains(entry.as_slice()) {
            add.extend_from_slice(entry);
            add.push(b'\n');
        }
    }
    if add.is_empty() {
        return Ok(());
    }
    let mut out = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(io_error)?;
    if !existing.is_empty() && !existing.ends_with(b"\n") {
        out.write_all(b"\n").map_err(io_error)?;
    }
    out.write_all(&add)
        .and_then(|()| out.sync_data())
        .map_err(io_error)
}

impl Learning {
    pub(crate) fn history(&self) -> Result<History> {
        let Some(path) = checked_existing(&self.root, &self.root.join(REVIEW_PATH))? else {
            return Ok(History::new());
        };
        let file = File::open(path).map_err(io_error)?;
        file.lock_shared().map_err(io_error)?;
        Ok(replay(&file, &FSRS::default())?.history)
    }

    /// Number of unreadable lines skipped in the review log (0 when healthy). They are
    /// copied to `.researchos/srs/reviews.bad.jsonl` by the next [`Learning::review`].
    pub fn skipped_review_lines(&self) -> Result<u32> {
        let Some(path) = checked_existing(&self.root, &self.root.join(REVIEW_PATH))? else {
            return Ok(0);
        };
        let file = File::open(path).map_err(io_error)?;
        file.lock_shared().map_err(io_error)?;
        let bad = replay(&file, &FSRS::default())?.bad.len();
        Ok(u32::try_from(bad).unwrap_or(u32::MAX))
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
        let Replay {
            mut history,
            prefix,
            separator,
            bad,
        } = replay(&file, &model)?;
        quarantine(&directory, &bad)?;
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
