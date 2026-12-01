//! Planner logic ported from Locked-In (pure functions over `core_domain::planner` DTOs).
//!
//! No I/O: the storage layer reads/writes the files and calls into here.
//!
//! * [`date`]: civil dates, times and fixed-offset local instants.
//! * [`quick`]: natural-language quick add.
//! * [`tasks`]: task grouping and ordering.
//! * [`schedule`]: weekly blocks, occurrences, conflicts, current/next.
//! * [`grades`]: weighted averages and the needed-grade calculator.
//! * [`focus`]: focus statistics and the JSONL line format.
//! * [`ics`]: RFC 5545 export.
//! * [`reminders`]: due notifications with deterministic dedupe keys.
//! * [`backup`]: Locked-In backup JSON v1/v2 parser.

#![cfg_attr(test, allow(clippy::unwrap_used))]

pub mod backup;
pub mod date;
mod error;
pub mod focus;
pub mod grades;
pub mod ics;
pub mod quick;
pub mod reminders;
pub mod schedule;
pub mod tasks;
#[cfg(test)]
mod testutil;

pub use error::PlannerError;
