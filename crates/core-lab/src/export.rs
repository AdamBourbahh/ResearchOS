use core_domain::{ExperimentRun, RunDiff, RunDifference};

pub fn diff_runs(left: &ExperimentRun, right: &ExperimentRun) -> RunDiff {
    fn flatten(r: &ExperimentRun) -> std::collections::BTreeMap<String, String> {
        let mut out = std::collections::BTreeMap::new();
        out.insert("status".into(), format!("{:?}", r.status));
        out.insert("format".into(), format!("{:?}", r.format));
        out.insert("startedAt".into(), r.started_at.to_string());
        if let Some(v) = r.ended_at {
            out.insert("endedAt".into(), v.to_string());
        }
        if let Some(v) = &r.git_sha {
            out.insert("gitSha".into(), v.clone());
        }
        if let Some(v) = &r.hypothesis {
            out.insert("hypothesis".into(), v.to_string());
        }
        if let Some(v) = &r.hardware {
            out.insert(
                "hardware".into(),
                serde_json::to_string(v).unwrap_or_default(),
            );
        }
        for (k, v) in &r.hyperparams {
            out.insert(
                format!("hyperparams.{k}"),
                serde_json::to_string(v).unwrap_or_default(),
            );
        }
        for m in &r.metrics {
            for (field, value) in [
                ("last", m.last),
                ("min", m.min),
                ("max", m.max),
                ("nPoints", Some(f64::from(m.n_points))),
            ] {
                if let Some(v) = value {
                    out.insert(format!("metrics.{}.{field}", m.name), v.to_string());
                }
            }
        }
        out
    }
    let a = flatten(left);
    let b = flatten(right);
    let keys: std::collections::BTreeSet<_> = a.keys().chain(b.keys()).collect();
    RunDiff {
        left: left.id.clone(),
        right: right.id.clone(),
        changes: keys
            .into_iter()
            .filter(|k| a.get(*k) != b.get(*k))
            .map(|k| RunDifference {
                field: k.clone(),
                left: a.get(k).cloned(),
                right: b.get(k).cloned(),
            })
            .collect(),
    }
}
fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\textbackslash{}"),
            '&' | '%' | '$' | '#' | '_' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            '~' => out.push_str("\\textasciitilde{}"),
            '^' => out.push_str("\\textasciicircum{}"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}
pub fn latex_table(runs: &[ExperimentRun], metrics: &[String]) -> String {
    let mut out = format!(
        "\\begin{{tabular}}{{l{}}}\n\\hline\nRun",
        "r".repeat(metrics.len())
    );
    for metric in metrics {
        out.push_str(" & ");
        out.push_str(&escape(metric));
    }
    out.push_str(" \\\\\n\\hline\n");
    for run in runs {
        out.push_str(&escape(&run.name));
        for name in metrics {
            out.push_str(" & ");
            out.push_str(
                &run.metric(name)
                    .and_then(|m| m.last)
                    .map_or_else(|| "--".into(), |n| format!("{n:.6}")),
            );
        }
        out.push_str(" \\\\\n");
    }
    out.push_str("\\hline\n\\end{tabular}\n");
    out
}
