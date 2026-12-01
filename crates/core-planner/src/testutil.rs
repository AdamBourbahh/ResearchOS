//! Shared fixtures for unit tests.

use core_domain::planner::{PlannerTask, TaskKind, TaskPriority, TaskStatus};

pub(crate) fn task(
    id: &str,
    due: Option<&str>,
    time: Option<&str>,
    priority: TaskPriority,
) -> PlannerTask {
    PlannerTask {
        subject_color: None,
        id: id.parse().unwrap(),
        workspace: "ws".parse().unwrap(),
        title: id.to_owned(),
        status: TaskStatus::Open,
        kind: TaskKind::Task,
        priority,
        due: due.map(str::to_owned),
        due_time: time.map(str::to_owned),
        estimate_min: None,
        subject: None,
        component: None,
        checklist: vec![],
        excerpt: String::new(),
        mtime: 0,
    }
}
