use crate::{Dataset, LabError, Result};
use core_domain::{BandMode, SeriesRequest};

#[derive(Debug, Clone)]
pub struct Series {
    pub id: String,
    pub x: Vec<f32>,
    pub y: Vec<f32>,
    pub lo: Option<Vec<f32>>,
    pub hi: Option<Vec<f32>>,
    pub n_source: u32,
}

pub fn validate_request(r: &SeriesRequest) -> Result<()> {
    if r.run_ids.is_empty()
        || r.run_ids.len() > 64
        || r.metric.trim().is_empty()
        || r.metric.len() > 256
        || r.x.is_empty()
        || r.x.len() > 256
        || !(3..=8192).contains(&r.max_points)
        || !r.smooth.is_finite()
        || !(0.0..1.0).contains(&r.smooth)
        || r.range
            .is_some_and(|[a, b]| !a.is_finite() || !b.is_finite() || a >= b)
        || (r.band != BandMode::None && r.run_ids.len() < 2)
        || r.run_ids
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            != r.run_ids.len()
    {
        return Err(LabError::Invalid("series requires 1..64 unique runs, a metric and x, 3..8192 points, smooth in [0,1), an increasing finite range, and >=2 runs for a band".into()));
    }
    Ok(())
}

/// LTTB indices. A non-finite y gets priority so gaps survive down-sampling.
fn lttb(x: &[f32], y: &[f32], target: usize) -> Vec<usize> {
    if x.len() <= target {
        return (0..x.len()).collect();
    }
    let every = (x.len() - 2) as f64 / (target - 2) as f64;
    let mut out = Vec::with_capacity(target);
    out.push(0);
    let mut a = 0;
    for i in 0..target - 2 {
        let from = (((i + 1) as f64 * every).floor() as usize + 1).min(x.len() - 1);
        let to = (((i + 2) as f64 * every).floor() as usize + 1).min(x.len());
        let mut avg_x = 0.;
        let mut avg_y = 0.;
        let mut count = 0.;
        for j in from..to {
            if y[j].is_finite() {
                avg_x += f64::from(x[j]);
                avg_y += f64::from(y[j]);
                count += 1.;
            }
        }
        if count > 0. {
            avg_x /= count;
            avg_y /= count;
        } else {
            avg_x = f64::from(x[from]);
        }
        let start = (i as f64 * every).floor() as usize + 1;
        let end = (((i + 1) as f64 * every).floor() as usize + 1).min(x.len() - 1);
        let ax = f64::from(x[a]);
        let ay = if y[a].is_finite() {
            f64::from(y[a])
        } else {
            avg_y
        };
        let mut best = start;
        let mut area = -1.;
        for j in start..end {
            let v = if y[j].is_finite() {
                ((ax - avg_x) * (f64::from(y[j]) - ay) - (ax - f64::from(x[j])) * (avg_y - ay))
                    .abs()
            } else {
                f64::INFINITY
            };
            if v > area {
                best = j;
                area = v;
            }
        }
        out.push(best);
        a = best;
    }
    out.push(x.len() - 1);
    out
}

pub fn process(id: &str, data: &Dataset, r: &SeriesRequest) -> Result<Series> {
    process_with_limit(id, data, r, r.max_points as usize)
}
pub(crate) fn process_with_limit(
    id: &str,
    data: &Dataset,
    r: &SeriesRequest,
    limit: usize,
) -> Result<Series> {
    validate_request(r)?;
    let raw_y = data
        .column(&r.metric)
        .ok_or_else(|| LabError::Invalid(format!("metric {:?} missing in {id}", r.metric)))?;
    let raw_x = data.column(&r.x);
    if raw_x.is_some_and(|x| x.len() != raw_y.len()) {
        return Err(LabError::Invalid("column lengths differ".into()));
    }
    if raw_x.is_none() && r.x != "step" {
        return Err(LabError::Invalid(format!(
            "x column {:?} missing in {id}",
            r.x
        )));
    }
    let mut x = Vec::new();
    let mut y = Vec::new();
    let mut ema: Option<f32> = None;
    for (i, &value) in raw_y.iter().enumerate() {
        let at = raw_x.map_or(i as f32, |x| x[i]);
        let value = if value.is_finite() {
            let next = ema.map_or(value, |prev| r.smooth * prev + (1. - r.smooth) * value);
            ema = Some(next);
            next
        } else {
            ema = None;
            f32::NAN
        };
        if !at.is_finite() {
            continue;
        }
        if x.last().is_some_and(|prev| at <= *prev) {
            return Err(LabError::Parse(format!(
                "{id}: x must be strictly increasing (or exceed f32 precision)"
            )));
        }
        if r.range.is_some_and(|[lo, hi]| at < lo || at > hi) {
            continue;
        }
        x.push(at);
        y.push(value);
    }
    let n_source = u32::try_from(x.len()).map_err(|_| LabError::Invalid("too many rows".into()))?;
    let take = lttb(&x, &y, limit);
    Ok(Series {
        id: id.into(),
        x: take.iter().map(|&i| x[i]).collect(),
        y: take.iter().map(|&i| y[i]).collect(),
        lo: None,
        hi: None,
        n_source,
    })
}

/// Bands use only the common x interval and interpolate neighboring finite samples.
/// The common grid and band down-sampling are computed in Rust, never in the WebView.
pub fn bands(series: &[Series], mode: BandMode, max_points: usize) -> Result<Series> {
    if series.len() < 2 || mode == BandMode::None || !(3..=8192).contains(&max_points) {
        return Err(LabError::Invalid(
            "band requires >=2 runs and a valid mode/point limit".into(),
        ));
    }
    if series.iter().any(|s| {
        s.x.is_empty()
            || s.x.len() != s.y.len()
            || s.x.iter().any(|v| !v.is_finite())
            || s.x.windows(2).any(|p| p[0] >= p[1])
    }) {
        return Err(LabError::Invalid(
            "band requires nonempty runs with increasing x and equal column lengths".into(),
        ));
    }
    let lower = series
        .iter()
        .map(|s| s.x[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let upper = series
        .iter()
        .filter_map(|s| s.x.last().copied())
        .fold(f32::INFINITY, f32::min);
    let x: Vec<f32> = series[0]
        .x
        .iter()
        .copied()
        .filter(|v| *v >= lower && *v <= upper)
        .collect();
    if x.is_empty() {
        return Err(LabError::Invalid("runs have no common x interval".into()));
    }
    let mut y = Vec::new();
    let mut lo = Vec::new();
    let mut hi = Vec::new();
    let mut positions = vec![0; series.len()];
    let mut values = Vec::with_capacity(series.len());
    for &at in &x {
        values.clear();
        values.extend(series.iter().zip(&mut positions).map(|(s, position)| {
            while *position < s.x.len() && s.x[*position] < at {
                *position += 1;
            }
            let p = *position;
            if p < s.x.len() && s.x[p] == at {
                return f64::from(s.y[p]);
            }
            if p == 0 || p == s.x.len() {
                return f64::NAN;
            }
            let f = f64::from((at - s.x[p - 1]) / (s.x[p] - s.x[p - 1]));
            f64::from(s.y[p - 1]) * (1. - f) + f64::from(s.y[p]) * f
        }));
        if values.iter().any(|v| !v.is_finite()) {
            y.push(f32::NAN);
            lo.push(f32::NAN);
            hi.push(f32::NAN);
            continue;
        }
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        let (low, high) = match mode {
            BandMode::Std => {
                let std = (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>()
                    / values.len() as f64)
                    .sqrt();
                (mean - std, mean + std)
            }
            _ => (
                values.iter().copied().fold(f64::INFINITY, f64::min),
                values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            ),
        };
        y.push(mean as f32);
        lo.push(low as f32);
        hi.push(high as f32);
    }
    let take = lttb(&x, &y, max_points);
    Ok(Series {
        id: "band".into(),
        n_source: series.iter().map(|s| s.n_source).max().unwrap_or(0),
        x: take.iter().map(|&i| x[i]).collect(),
        y: take.iter().map(|&i| y[i]).collect(),
        lo: Some(take.iter().map(|&i| lo[i]).collect()),
        hi: Some(take.iter().map(|&i| hi[i]).collect()),
    })
}
