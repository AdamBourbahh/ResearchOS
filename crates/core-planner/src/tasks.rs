//! Task ordering and grouping (Locked-In "Overdue / Today / Tomorrow / Next 7 days / Later").

use std::cmp::Ordering;

use core_domain::planner::{PlannerTask, TaskBucket, TaskGroup};

use crate::date;

/// Group of a task for local day `today` (`YYYY-MM-DD`). Next 7 days = today+2 ..= today+7.
pub fn group_of(task: &PlannerTask, today: &str) -> TaskGroup {
    let (Some(due), Some(today_n)) = (
        task.due.as_deref().and_then(date::days_of),
        date::days_of(today),
    ) else {
        return TaskGroup::NoDate;
    };
    match due - today_n {
        d if d < 0 => TaskGroup::Overdue,
        0 => TaskGroup::Today,
        1 => TaskGroup::Tomorrow,
        2..=7 => TaskGroup::Next7Days,
        _ => TaskGroup::Later,
    }
}

/// Whole days from `today` to `due` (negative when overdue).
pub fn days_until(due: &str, today: &str) -> Option<i64> {
    Some(date::days_of(due)? - date::days_of(today)?)
}

/// Order: due date asc (undated last), due time asc (all-day after timed), priority desc,
/// then title for stability.
pub fn compare(a: &PlannerTask, b: &PlannerTask) -> Ordering {
    fn key<T: Ord>(v: &Option<T>) -> (bool, Option<&T>) {
        (v.is_none(), v.as_ref())
    }
    key(&a.due)
        .cmp(&key(&b.due))
        .then_with(|| key(&a.due_time).cmp(&key(&b.due_time)))
        .then_with(|| b.priority.cmp(&a.priority))
        .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        .then_with(|| a.id.cmp(&b.id))
}

/// Sort `tasks` and split them into the non-empty buckets, in display order.
pub fn group_tasks(mut tasks: Vec<PlannerTask>, today: &str) -> Vec<TaskBucket> {
    tasks.sort_by(compare);
    let order = [
        TaskGroup::Overdue,
        TaskGroup::Today,
        TaskGroup::Tomorrow,
        TaskGroup::Next7Days,
        TaskGroup::Later,
        TaskGroup::NoDate,
    ];
    let mut buckets: Vec<TaskBucket> = order
        .iter()
        .map(|&group| TaskBucket {
            group,
            tasks: Vec::new(),
        })
        .collect();
    for t in tasks {
        let g = group_of(&t, today);
        if let Some(b) = buckets.iter_mut().find(|b| b.group == g) {
            b.tasks.push(t);
        }
    }
    buckets.retain(|b| !b.tasks.is_empty());
    buckets
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::task;
    use core_domain::planner::TaskPriority;

    #[test]
    fn groups_by_distance_from_today() {
        let t = |d| task("a", d, None, TaskPriority::Normal);
        let today = "2026-11-22";
        assert_eq!(group_of(&t(Some("2026-11-21")), today), TaskGroup::Overdue);
        assert_eq!(group_of(&t(Some("2026-11-22")), today), TaskGroup::Today);
        assert_eq!(group_of(&t(Some("2026-11-23")), today), TaskGroup::Tomorrow);
        assert_eq!(
            group_of(&t(Some("2026-11-24")), today),
            TaskGroup::Next7Days
        );
        assert_eq!(
            group_of(&t(Some("2026-11-29")), today),
            TaskGroup::Next7Days
        );
        assert_eq!(group_of(&t(Some("2026-11-30")), today), TaskGroup::Later);
        assert_eq!(group_of(&t(None), today), TaskGroup::NoDate);
        assert_eq!(group_of(&t(Some("garbage")), today), TaskGroup::NoDate);
    }

    #[test]
    fn sorts_by_due_time_then_priority_desc() {
        let tasks = vec![
            task("late", Some("2026-11-22"), None, TaskPriority::Urgent),
            task("low", Some("2026-11-22"), Some("09:00"), TaskPriority::Low),
            task(
                "high",
                Some("2026-11-22"),
                Some("09:00"),
                TaskPriority::High,
            ),
            task(
                "early",
                Some("2026-11-22"),
                Some("08:00"),
                TaskPriority::Low,
            ),
            task("nodate", None, None, TaskPriority::Urgent),
            task("old", Some("2026-11-20"), None, TaskPriority::Low),
        ];
        let buckets = group_tasks(tasks, "2026-11-22");
        let ids = |g: TaskGroup| {
            buckets
                .iter()
                .find(|b| b.group == g)
                .map(|b| b.tasks.iter().map(|t| t.id.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(ids(TaskGroup::Overdue), Some(vec!["old".to_owned()]));
        assert_eq!(
            ids(TaskGroup::Today),
            Some(vec![
                "early".into(),
                "high".into(),
                "low".into(),
                "late".into()
            ])
        );
        assert_eq!(ids(TaskGroup::NoDate), Some(vec!["nodate".to_owned()]));
        assert_eq!(ids(TaskGroup::Tomorrow), None);
        assert_eq!(buckets.first().map(|b| b.group), Some(TaskGroup::Overdue));
    }
}
