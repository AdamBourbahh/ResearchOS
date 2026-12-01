//! Weighted grade averages and the needed-grade calculator (Locked-In `grades.ts`).
//!
//! Scores are normalised to a 0..=10 scale (`score / max * 10`); weights are percentages of
//! the final grade. Items with `max <= 0` or `weight <= 0` are ignored.

use core_domain::planner::{Component, Grade, GradeSummary, NeededGrade, NeededStatus, Subject};

/// Targets always reported by [`summarize`].
pub const DEFAULT_TARGETS: [f64; 3] = [5.0, 7.0, 9.0];

const EPS: f64 = 1e-9;

/// Outcome of [`needed_score`] with every figure Locked-In computes.
#[derive(Debug, Clone, PartialEq)]
pub enum NeededScore {
    /// At or above the target even scoring 0 on everything left.
    Passed {
        target: f64,
        guaranteed: f64,
        remaining_weight: f64,
        covered_weight: f64,
    },
    /// Reachable: needs `needed` (0..=10) on the remaining weight.
    Achievable {
        target: f64,
        needed: f64,
        remaining_weight: f64,
        covered_weight: f64,
    },
    /// Even a 10 on the rest falls short; `max_reachable` is the best possible final grade.
    Impossible {
        target: f64,
        needed: f64,
        max_reachable: f64,
        remaining_weight: f64,
        covered_weight: f64,
    },
    /// No weight left to evaluate; `final_average` is the definitive grade.
    Complete {
        target: f64,
        final_average: Option<f64>,
        reached: bool,
        covered_weight: f64,
    },
}

impl NeededScore {
    /// The wire shape: `needed` is only set when the target is achievable.
    pub fn to_dto(&self) -> NeededGrade {
        let (target, status, needed) = match *self {
            Self::Passed { target, .. } => (target, NeededStatus::Passed, None),
            Self::Achievable { target, needed, .. } => {
                (target, NeededStatus::Achievable, Some(needed))
            }
            Self::Impossible { target, .. } => (target, NeededStatus::Impossible, None),
            Self::Complete { target, .. } => (target, NeededStatus::Complete, None),
        };
        NeededGrade {
            target,
            status,
            needed,
        }
    }
}

fn valid(g: &&Grade) -> bool {
    g.max > 0.0 && g.weight > 0.0 && g.score.is_finite() && g.weight.is_finite()
}

/// `(sum of score/max*10*weight, sum of weight)` over the valid grades.
fn points_and_weight<'a>(grades: impl Iterator<Item = &'a Grade>) -> (f64, f64) {
    grades.filter(valid).fold((0.0, 0.0), |(p, w), g| {
        (p + g.score / g.max * 10.0 * g.weight, w + g.weight)
    })
}

/// Weighted average (0..=10) of the valid grades, `None` when there is no weight.
pub fn weighted_average<'a>(grades: impl Iterator<Item = &'a Grade>) -> Option<f64> {
    let (points, weight) = points_and_weight(grades);
    (weight > 0.0).then(|| points / weight)
}

/// Grade (0..=10) needed on the not-yet-evaluated weight to reach `target` as a final grade.
pub fn needed_score(grades: &[Grade], target: f64) -> NeededScore {
    let (points, covered_weight) = points_and_weight(grades.iter());
    let remaining_weight = (100.0 - covered_weight).max(0.0);
    if remaining_weight <= EPS {
        let final_average = (covered_weight > 0.0).then(|| points / covered_weight);
        return NeededScore::Complete {
            target,
            reached: final_average.is_some_and(|a| a >= target - EPS),
            final_average,
            covered_weight,
        };
    }
    let needed = (target * 100.0 - points) / remaining_weight;
    if needed <= EPS {
        NeededScore::Passed {
            target,
            guaranteed: points / 100.0,
            remaining_weight,
            covered_weight,
        }
    } else if needed > 10.0 + EPS {
        NeededScore::Impossible {
            target,
            needed,
            max_reachable: (points + 10.0 * remaining_weight) / 100.0,
            remaining_weight,
            covered_weight,
        }
    } else {
        NeededScore::Achievable {
            target,
            needed,
            remaining_weight,
            covered_weight,
        }
    }
}

fn targets(extra: &[f64]) -> Vec<f64> {
    let mut all: Vec<f64> = DEFAULT_TARGETS
        .iter()
        .copied()
        .chain(
            extra
                .iter()
                .copied()
                .filter(|t| t.is_finite() && (0.0..=10.0).contains(t)),
        )
        .collect();
    all.sort_by(f64::total_cmp);
    all.dedup_by(|a, b| (*a - *b).abs() < EPS);
    all
}

/// Summary of one subject's grades (those of `grades` whose `subject` equals `subject`),
/// with needed-grade results for 5/7/9 plus any valid `extra_targets`.
pub fn summarize(subject: &str, grades: &[Grade], extra_targets: &[f64]) -> GradeSummary {
    let own: Vec<Grade> = grades
        .iter()
        .filter(|g| g.subject == subject)
        .cloned()
        .collect();
    let of = |c: Component| weighted_average(own.iter().filter(|g| g.component == Some(c)));
    let (points, graded_weight) = points_and_weight(own.iter());
    GradeSummary {
        subject: subject.to_owned(),
        average: weighted_average(own.iter()),
        theory: of(Component::Theory),
        practice: of(Component::Practice),
        graded_weight,
        secured: points / 100.0,
        needed: targets(extra_targets)
            .into_iter()
            .map(|t| needed_score(&own, t).to_dto())
            .collect(),
    }
}

/// One summary per subject: first the `subjects` in order, then subjects that only appear in
/// `grades` (alphabetical).
pub fn summarize_all(
    subjects: &[Subject],
    grades: &[Grade],
    extra_targets: &[f64],
) -> Vec<GradeSummary> {
    let mut names: Vec<&str> = subjects.iter().map(|s| s.name.as_str()).collect();
    let mut extra: Vec<&str> = grades
        .iter()
        .map(|g| g.subject.as_str())
        .filter(|n| !names.contains(n))
        .collect();
    extra.sort_unstable();
    extra.dedup();
    names.extend(extra);
    names
        .into_iter()
        .map(|n| summarize(n, grades, extra_targets))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grade(score: f64, weight: f64, max: f64) -> Grade {
        Grade {
            id: format!("{score}-{weight}"),
            subject: "s".into(),
            title: "Prueba".into(),
            component: Some(Component::Theory),
            score,
            max,
            weight,
            date: None,
            notes: None,
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn without_grades_needs_the_target_on_the_full_weight() {
        assert_eq!(
            needed_score(&[], 5.0),
            NeededScore::Achievable {
                target: 5.0,
                needed: 5.0,
                remaining_weight: 100.0,
                covered_weight: 0.0
            }
        );
    }

    #[test]
    fn computes_what_is_missing_over_the_remaining_weight() {
        let NeededScore::Achievable {
            needed,
            remaining_weight,
            ..
        } = needed_score(&[grade(6.8, 40.0, 10.0)], 5.0)
        else {
            panic!("expected achievable");
        };
        assert!(close(needed, 3.8));
        assert!(close(remaining_weight, 60.0));
    }

    #[test]
    fn normalises_scores_on_another_scale() {
        let NeededScore::Achievable { needed, .. } = needed_score(&[grade(16.0, 50.0, 20.0)], 7.0)
        else {
            panic!("expected achievable");
        };
        assert!(close(needed, 6.0));
    }

    #[test]
    fn detects_a_secured_pass() {
        assert!(matches!(
            needed_score(&[grade(10.0, 60.0, 10.0)], 5.0),
            NeededScore::Passed { .. }
        ));
    }

    #[test]
    fn detects_impossible_targets_and_gives_the_best_reachable() {
        let NeededScore::Impossible { max_reachable, .. } =
            needed_score(&[grade(2.0, 80.0, 10.0)], 5.0)
        else {
            panic!("expected impossible");
        };
        assert!(close(max_reachable, 3.6));
    }

    #[test]
    fn with_everything_graded_returns_the_final_grade() {
        let r = needed_score(&[grade(6.0, 50.0, 10.0), grade(8.0, 50.0, 10.0)], 7.0);
        let NeededScore::Complete {
            reached,
            final_average,
            ..
        } = r
        else {
            panic!("expected complete");
        };
        assert!(reached);
        assert!(close(final_average.unwrap(), 7.0));
    }

    #[test]
    fn weighted_average_matches() {
        let g = [grade(6.0, 50.0, 10.0), grade(8.0, 50.0, 10.0)];
        assert!(close(weighted_average(g.iter()).unwrap(), 7.0));
        assert_eq!(weighted_average([].iter()), None);
    }

    #[test]
    fn dto_only_carries_needed_when_achievable() {
        let d = needed_score(&[grade(2.0, 80.0, 10.0)], 5.0).to_dto();
        assert_eq!((d.status, d.needed), (NeededStatus::Impossible, None));
        let d = needed_score(&[grade(6.8, 40.0, 10.0)], 5.0).to_dto();
        assert_eq!(d.status, NeededStatus::Achievable);
        assert!(close(d.needed.unwrap(), 3.8));
    }

    #[test]
    fn summary_splits_theory_practice_and_reports_secured() {
        let mut p = grade(10.0, 20.0, 10.0);
        p.component = Some(Component::Practice);
        let t = grade(5.0, 30.0, 10.0);
        let mut other = grade(1.0, 50.0, 10.0);
        other.subject = "other".into();
        let s = summarize("s", &[p, t, other], &[6.0, 5.0, 11.0, f64::NAN]);
        assert!(close(s.average.unwrap(), 7.0));
        assert!(close(s.theory.unwrap(), 5.0));
        assert!(close(s.practice.unwrap(), 10.0));
        assert!(close(s.graded_weight, 50.0));
        assert!(close(s.secured, 3.5));
        let targets: Vec<f64> = s.needed.iter().map(|n| n.target).collect();
        assert_eq!(targets, [5.0, 6.0, 7.0, 9.0]);
        // 3.5 secured, 50% left: target 5 needs 3.0 on the rest.
        assert!(close(s.needed[0].needed.unwrap(), 3.0));
    }

    #[test]
    fn summarize_all_lists_subjects_then_orphans() {
        let subjects = vec![Subject {
            name: "B".into(),
            color: "#000000".into(),
        }];
        let mut g = grade(5.0, 10.0, 10.0);
        g.subject = "A".into();
        let all = summarize_all(&subjects, &[g], &[]);
        let names: Vec<_> = all.iter().map(|s| s.subject.as_str()).collect();
        assert_eq!(names, ["B", "A"]);
        assert_eq!(all[0].average, None);
        assert_eq!(all[0].needed.len(), 3);
    }
}
