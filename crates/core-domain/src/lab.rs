//! Small lab IPC contracts. Numeric series are exclusively binary (ROS1).
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{ExperimentRun, HypothesisId, RunId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum BandMode {
    #[default]
    None,
    Std,
    Minmax,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SeriesRequest {
    pub run_ids: Vec<RunId>,
    pub metric: String,
    #[serde(default = "default_x")]
    pub x: String,
    pub max_points: u32,
    #[serde(default)]
    pub smooth: f32,
    #[serde(default)]
    pub band: BandMode,
    #[serde(default)]
    pub range: Option<[f32; 2]>,
}
fn default_x() -> String {
    "step".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct RunQuery {
    pub text: String,
    pub hypothesis: Option<HypothesisId>,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunPage {
    pub runs: Vec<ExperimentRun>,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunDifference {
    pub field: String,
    pub left: Option<String>,
    pub right: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunDiff {
    pub left: RunId,
    pub right: RunId,
    pub changes: Vec<RunDifference>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn series_defaults_and_roundtrip() {
        let r: SeriesRequest =
            serde_json::from_str(r#"{"runIds":["a.csv"],"metric":"loss","maxPoints":1024}"#)
                .expect("request");
        assert_eq!(r.x, "step");
        assert_eq!(r.band, BandMode::None);
        assert_eq!(
            r,
            serde_json::from_str(&serde_json::to_string(&r).expect("json")).expect("roundtrip")
        );
        assert!(
            serde_json::from_str::<SeriesRequest>(
                r#"{"runIds":["../x"],"metric":"loss","maxPoints":4}"#
            )
            .is_err()
        );
    }
}
