//! Weekly schedule: validation, occurrences for a date range, overlap conflicts and the
//! current / next block.

use core_domain::planner::{BlockOccurrence, ScheduleBlock};
use core_domain::{UnixMillis, WorkspaceId};

use crate::{PlannerError, date};

/// Longest range [`occurrences`] expands (guards against absurd UI input).
pub const MAX_RANGE_DAYS: i64 = 400;

/// A block that overlaps a candidate on the same weekday (and overlapping term dates).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub block_id: String,
    /// Block title, else its subject, else empty.
    pub title: String,
    pub day: u8,
    pub start: String,
    pub end: String,
}

impl Conflict {
    /// "Overlaps with Algebra (10:00-11:00)".
    pub fn describe(&self) -> String {
        let name = if self.title.is_empty() {
            "another block"
        } else {
            &self.title
        };
        format!("overlaps with {name} ({}-{})", self.start, self.end)
    }
}

/// Estimate in minutes accepted by the planner: an integer in 5..=1440.
pub fn normalize_estimate(minutes: Option<i64>) -> Option<u32> {
    minutes
        .filter(|m| (5..=1440).contains(m))
        .and_then(|m| u32::try_from(m).ok())
}

/// Two `[start, end)` time ranges overlap (touching ranges do not).
pub fn blocks_overlap(start: &str, end: &str, other_start: &str, other_end: &str) -> bool {
    start < other_end && end > other_start
}

/// A block valid from `starts_on` to `ends_on` touches the visible range `[range_start, range_end]`.
pub fn is_block_active(
    starts_on: Option<&str>,
    ends_on: Option<&str>,
    range_start: &str,
    range_end: &str,
) -> bool {
    starts_on.is_none_or(|s| s <= range_end) && ends_on.is_none_or(|e| e >= range_start)
}

fn periods_overlap(a: &ScheduleBlock, b: &ScheduleBlock) -> bool {
    a.from
        .as_deref()
        .is_none_or(|from| b.until.as_deref().is_none_or(|until| from <= until))
        && a.until
            .as_deref()
            .is_none_or(|until| b.from.as_deref().is_none_or(|from| until >= from))
}

/// Reject malformed blocks: day 1..=7, `HH:MM` times with `end > start`, valid term dates
/// with `from <= until`.
pub fn validate_block(b: &ScheduleBlock) -> Result<(), PlannerError> {
    let bad = |m: &str| Err(PlannerError::Invalid(m.to_owned()));
    if !(1..=7).contains(&b.day) {
        return bad("day must be 1 (Monday) to 7 (Sunday)");
    }
    let (Some(s), Some(e)) = (date::parse_time(&b.start), date::parse_time(&b.end)) else {
        return bad("start and end must be HH:MM");
    };
    if e <= s {
        return bad("end must be after start");
    }
    for d in [&b.from, &b.until].into_iter().flatten() {
        if !date::is_valid_date(d) {
            return bad("from/until must be YYYY-MM-DD");
        }
    }
    if let (Some(f), Some(u)) = (&b.from, &b.until)
        && f > u
    {
        return bad("from must not be after until");
    }
    Ok(())
}

/// Blocks of `existing` that overlap `candidate` (same weekday, overlapping times and term
/// dates); the candidate's own id is ignored so edits do not conflict with themselves.
pub fn find_conflicts(existing: &[ScheduleBlock], candidate: &ScheduleBlock) -> Vec<Conflict> {
    existing
        .iter()
        .filter(|b| {
            b.id != candidate.id
                && b.day == candidate.day
                && blocks_overlap(&candidate.start, &candidate.end, &b.start, &b.end)
                && periods_overlap(b, candidate)
        })
        .map(|b| Conflict {
            block_id: b.id.clone(),
            title: b
                .title
                .clone()
                .or_else(|| b.subject.clone())
                .unwrap_or_default(),
            day: b.day,
            start: b.start.clone(),
            end: b.end.clone(),
        })
        .collect()
}

/// Concrete occurrences of `blocks` on every date in `from..=to` (inclusive), honouring each
/// block's `from`/`until`, sorted by start. `tz_offset_min` converts local time to instants.
/// Invalid blocks are skipped; the range is capped at [`MAX_RANGE_DAYS`].
pub fn occurrences(
    workspace: &WorkspaceId,
    blocks: &[ScheduleBlock],
    from: &str,
    to: &str,
    tz_offset_min: i32,
) -> Vec<BlockOccurrence> {
    let (Some(first), Some(last)) = (date::days_of(from), date::days_of(to)) else {
        return Vec::new();
    };
    let last = last.min(first + MAX_RANGE_DAYS - 1);
    let valid: Vec<(&ScheduleBlock, u32, u32)> = blocks
        .iter()
        .filter(|b| validate_block(b).is_ok())
        .filter_map(|b| Some((b, date::parse_time(&b.start)?, date::parse_time(&b.end)?)))
        .collect();
    let mut out = Vec::new();
    for day in first..=last {
        let iso = date::date_of_days(day);
        // 1970-01-01 (day 0) was a Thursday.
        let wd = (day + 3).rem_euclid(7) + 1;
        for (b, s, e) in &valid {
            if i64::from(b.day) != wd
                || !is_block_active(b.from.as_deref(), b.until.as_deref(), &iso, &iso)
            {
                continue;
            }
            let (Some(starts_at), Some(ends_at)) = (
                date::local_ms(&iso, *s, tz_offset_min),
                date::local_ms(&iso, *e, tz_offset_min),
            ) else {
                continue;
            };
            out.push(BlockOccurrence {
                subject_color: None,
                workspace: workspace.clone(),
                block: (*b).clone(),
                date: iso.clone(),
                starts_at,
                ends_at,
            });
        }
    }
    out.sort_by(|a, b| (a.starts_at, &a.block.id).cmp(&(b.starts_at, &b.block.id)));
    out
}

/// The block running at `now` (`start <= now < end`) and the next one starting after it.
/// `occs` must be sorted by start (as returned by [`occurrences`]).
pub fn current_and_next(
    occs: &[BlockOccurrence],
    now: UnixMillis,
) -> (Option<BlockOccurrence>, Option<BlockOccurrence>) {
    let current = occs.iter().find(|o| o.starts_at <= now && now < o.ends_at);
    let next = occs.iter().find(|o| o.starts_at > now);
    (current.cloned(), next.cloned())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use core_domain::planner::BlockKind;

    pub(crate) fn block(id: &str, day: u8, start: &str, end: &str) -> ScheduleBlock {
        ScheduleBlock {
            id: id.to_owned(),
            subject: Some("Algebra".into()),
            kind: BlockKind::Class,
            title: None,
            room: None,
            day,
            start: start.to_owned(),
            end: end.to_owned(),
            from: None,
            until: None,
            component: None,
            task: None,
        }
    }

    fn ws() -> WorkspaceId {
        "ws".parse().unwrap()
    }

    #[test]
    fn validates_times_strictly() {
        assert!(date::is_valid_time("09:30"));
        assert!(date::is_valid_time("23:59"));
        assert!(!date::is_valid_time("9:30"));
        assert!(!date::is_valid_time("24:00"));
    }

    #[test]
    fn estimates_stay_within_reasonable_limits() {
        assert_eq!(normalize_estimate(Some(25)), Some(25));
        assert_eq!(normalize_estimate(Some(4)), None);
        assert_eq!(normalize_estimate(Some(1441)), None);
        assert_eq!(normalize_estimate(None), None);
    }

    #[test]
    fn contiguous_blocks_do_not_overlap() {
        assert!(blocks_overlap("10:00", "11:00", "10:30", "12:00"));
        assert!(!blocks_overlap("10:00", "11:00", "11:00", "12:00"));
    }

    #[test]
    fn block_active_only_when_term_touches_the_visible_range() {
        assert!(is_block_active(
            Some("2026-10-01"),
            Some("2026-10-31"),
            "2026-10-26",
            "2026-11-01"
        ));
        assert!(!is_block_active(
            Some("2026-11-02"),
            None,
            "2026-10-26",
            "2026-11-01"
        ));
        assert!(is_block_active(None, None, "2026-10-26", "2026-11-01"));
    }

    #[test]
    fn days_until_matches_the_civil_day() {
        assert_eq!(
            crate::tasks::days_until("2026-11-22", "2026-11-22"),
            Some(0)
        );
        assert_eq!(
            crate::tasks::days_until("2026-11-20", "2026-11-22"),
            Some(-2)
        );
        assert_eq!(
            crate::tasks::days_until("2026-11-25", "2026-11-22"),
            Some(3)
        );
    }

    #[test]
    fn validate_rejects_bad_blocks() {
        assert!(validate_block(&block("a", 1, "09:00", "10:00")).is_ok());
        assert!(validate_block(&block("a", 0, "09:00", "10:00")).is_err());
        assert!(validate_block(&block("a", 8, "09:00", "10:00")).is_err());
        assert!(validate_block(&block("a", 1, "10:00", "10:00")).is_err());
        assert!(validate_block(&block("a", 1, "9:00", "10:00")).is_err());
        let mut b = block("a", 1, "09:00", "10:00");
        b.from = Some("2026-12-01".into());
        b.until = Some("2026-11-01".into());
        assert!(validate_block(&b).is_err());
        b.until = Some("nope".into());
        assert!(validate_block(&b).is_err());
    }

    #[test]
    fn conflicts_need_same_day_time_overlap_and_overlapping_terms() {
        let mut spring = block("s", 1, "10:00", "11:00");
        spring.from = Some("2027-02-01".into());
        let existing = vec![
            block("a", 1, "10:30", "12:00"),
            block("b", 1, "11:00", "12:00"),
            block("c", 2, "10:00", "11:00"),
            spring,
        ];
        let cand = {
            let mut c = block("new", 1, "10:00", "11:00");
            c.until = Some("2026-12-31".into());
            c
        };
        let found = find_conflicts(&existing, &cand);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].block_id, "a");
        assert_eq!(found[0].describe(), "overlaps with Algebra (10:30-12:00)");
        // Editing a block never conflicts with itself.
        let mut edited = existing[0].clone();
        edited.end = "10:45".into();
        edited.until = Some("2026-12-31".into());
        assert!(find_conflicts(&existing, &edited).is_empty());
    }

    #[test]
    fn occurrences_honour_range_weekday_and_term() {
        // Mondays 10:00-11:00 (UTC+1), term until 2026-11-23.
        let mut b = block("m", 1, "10:00", "11:00");
        b.until = Some("2026-11-23".into());
        let occs = occurrences(&ws(), &[b.clone()], "2026-11-16", "2026-11-30", 60);
        let dates: Vec<_> = occs.iter().map(|o| o.date.as_str()).collect();
        assert_eq!(dates, ["2026-11-16", "2026-11-23"]);
        assert_eq!(
            occs[0].starts_at,
            date::local_ms("2026-11-16", 600, 60).unwrap()
        );
        assert_eq!(occs[0].ends_at - occs[0].starts_at, 3_600_000);
        let mut from = b;
        from.until = None;
        from.from = Some("2026-11-20".into());
        let dates: Vec<_> = occurrences(&ws(), &[from], "2026-11-16", "2026-11-30", 0)
            .into_iter()
            .map(|o| o.date)
            .collect();
        assert_eq!(dates, ["2026-11-23", "2026-11-30"]);
        assert!(
            occurrences(
                &ws(),
                &[block("x", 1, "09:00", "10:00")],
                "bad",
                "2026-11-30",
                0
            )
            .is_empty()
        );
    }

    #[test]
    fn occurrences_are_sorted_and_skip_invalid_blocks() {
        let blocks = vec![
            block("late", 7, "15:00", "16:00"),
            block("early", 7, "08:00", "09:00"),
            block("broken", 7, "9:00", "10:00"),
        ];
        let occs = occurrences(&ws(), &blocks, "2026-11-22", "2026-11-22", 0);
        let ids: Vec<_> = occs.iter().map(|o| o.block.id.as_str()).collect();
        assert_eq!(ids, ["early", "late"]);
    }

    #[test]
    fn current_and_next_at_a_given_instant() {
        let blocks = vec![
            block("a", 7, "08:00", "09:00"),
            block("b", 7, "10:00", "11:00"),
        ];
        let occs = occurrences(&ws(), &blocks, "2026-11-22", "2026-11-22", 0);
        let at = |m| date::local_ms("2026-11-22", m, 0).unwrap();
        let (cur, next) = current_and_next(&occs, at(8 * 60 + 30));
        assert_eq!(cur.map(|o| o.block.id), Some("a".into()));
        assert_eq!(next.map(|o| o.block.id), Some("b".into()));
        let (cur, next) = current_and_next(&occs, at(9 * 60));
        assert!(cur.is_none());
        assert_eq!(next.map(|o| o.block.id), Some("b".into()));
        let (cur, next) = current_and_next(&occs, at(11 * 60));
        assert!(cur.is_none() && next.is_none());
    }
}
