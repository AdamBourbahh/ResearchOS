//! Errors of the pure planner logic.

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PlannerError {
    /// A value is out of range or malformed (bad time, day, weights, ...).
    #[error("invalid planner data: {0}")]
    Invalid(String),
    /// The Locked-In backup JSON could not be read.
    #[error("invalid backup: {0}")]
    Backup(String),
}
