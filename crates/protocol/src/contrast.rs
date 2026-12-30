//! Portable types for contrast stage outcomes.

pub mod distinguish;
pub mod distinguish_temporal;

pub mod v1 {
    mod assessment;
    mod assumptions;
    mod batch;
    mod changes;
    mod report;
    pub use assessment::*;
    pub use assumptions::*;
    pub use batch::*;
    pub use changes::*;
    pub use report::*;

    use serde::{Deserialize, Serialize};

    use crate::WorkUnits;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
    #[serde(rename_all = "snake_case")]
    pub enum StageName {
        BaselineCheck,
        BaselineReplay,
        BaselineAssumptions,
        AlternativeAssumptions,
        Assessment,
        AlternativeCheck,
        AlternativeReplay,
    }

    impl StageName {
        pub fn as_str(self) -> &'static str {
            match self {
                Self::BaselineCheck => "baseline_check",
                Self::BaselineReplay => "baseline_replay",
                Self::BaselineAssumptions => "baseline_assumptions",
                Self::AlternativeAssumptions => "alternative_assumptions",
                Self::Assessment => "assessment",
                Self::AlternativeCheck => "alternative_check",
                Self::AlternativeReplay => "alternative_replay",
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
    #[serde(rename_all = "snake_case")]
    pub enum StageStatus {
        Complete,
        Verified,
        Cutoff,
        Error,
        NotApplicable,
        Unstarted,
    }

    /// Work is absent when the stage was skipped or its charged prefix is unknown.
    #[derive(Debug, Serialize, Deserialize)]
    #[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
    #[serde(deny_unknown_fields)]
    pub struct Stage {
        pub name: StageName,
        pub status: StageStatus,
        pub work: Option<WorkUnits>,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::v1::{Stage, StageName, StageStatus};

    #[test]
    fn stage_names_match_between_text_and_json() {
        for stage in [
            StageName::BaselineCheck,
            StageName::BaselineReplay,
            StageName::BaselineAssumptions,
            StageName::AlternativeAssumptions,
            StageName::Assessment,
            StageName::AlternativeCheck,
            StageName::AlternativeReplay,
        ] {
            assert_eq!(serde_json::to_value(stage).unwrap(), stage.as_str());
        }
    }

    #[test]
    fn contrast_stage_round_trips_legacy_status_and_work() {
        for (status, work, expected) in [
            ("verified", json!("9007199254740993"), StageStatus::Verified),
            ("unstarted", json!(null), StageStatus::Unstarted),
            ("cutoff", json!(null), StageStatus::Cutoff),
            ("error", json!("3"), StageStatus::Error),
        ] {
            let raw = json!({"name": "alternative_replay", "status": status, "work": work});
            let stage: Stage = serde_json::from_value(raw.clone()).unwrap();
            assert_eq!(stage.name, StageName::AlternativeReplay);
            assert_eq!(stage.status, expected);
            assert_eq!(serde_json::to_value(stage).unwrap(), raw);
        }
        for (name, status, work) in [
            ("unknown", "verified", json!("1")),
            ("alternative_replay", "unknown", json!(null)),
            ("alternative_replay", "verified", json!(1)),
        ] {
            assert!(
                serde_json::from_value::<Stage>(
                    json!({"name": name, "status": status, "work": work})
                )
                .is_err()
            );
        }
    }
}
