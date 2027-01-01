//! Version 1 fairness comparison envelope and row contracts.

use std::borrow::Cow;

use serde::{Deserialize, Serialize, de};
use serde_json::Value;

use super::{ReplayEvidence, TracePublication};
use crate::{
    Instance, WorkUnits,
    check::v2::{DiagnosticReport, Engine},
    quality::v3::TriggerCoverage,
    strict_json::Strict,
};

const ROW_LIMIT: usize = 64;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/fairness/v1")]
    FairnessV1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Header<'a> {
    pub schema: Schema,
    pub engine: Engine<'a>,
    pub source_sha256: Option<Cow<'a, str>>,
    pub request: Request<'a>,
    pub diagnostic: Option<DiagnosticReport<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Scenarios,
    Settings,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Order {
    CallerCoordinates,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Universe {
    Listed,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Scenario<'a> {
    pub ordinal: usize,
    pub scenario: Cow<'a, str>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct RequestedScenario<'a> {
    #[serde(flatten)]
    pub identity: Scenario<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coordinates: Option<Cow<'a, [u8]>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Request<'a> {
    pub property: Cow<'a, str>,
    pub mode: Mode,
    pub order: Option<Order>,
    pub universe: Option<Universe>,
    pub scenarios: Vec<RequestedScenario<'a>>,
    pub instance_requested: bool,
    pub instance: Option<Cow<'a, Instance>>,
    pub trace_requested: bool,
    pub reuse_graph: bool,
    pub work_limit: WorkUnits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RowStatus {
    Checked,
    Diagnostic,
    Unstarted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Minimality {
    MinimalAmongListed,
    Dominated,
    UnresolvedPredecessor,
    Violates,
    Unresolved,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Setting<'a> {
    pub coordinates: Cow<'a, [u8]>,
    pub minimality: Minimality,
    pub predecessor: Option<Scenario<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "report-schema", schemars(rename = "Row"))]
pub struct Row<'a, T = Value> {
    #[serde(flatten)]
    pub identity: Scenario<'a>,
    pub status: RowStatus,
    pub work: Option<WorkUnits>,
    /// Embedded legacy check/v1 result. Its producer owns that contract.
    pub result: Option<T>,
    pub diagnostic: Option<DiagnosticReport<'a>>,
    pub trigger_coverage: Option<TriggerCoverage>,
    pub setting: Option<Setting<'a>>,
    pub evidence: Option<ReplayEvidence<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Completion {
    Complete,
    Partial,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Summary<'a> {
    pub sufficient: Option<Scenario<'a>>,
    pub comparison: Completion,
    pub evidence: Completion,
    pub check_work: WorkUnits,
    pub verified_replay_work: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "report-schema", schemars(rename = "Report"))]
pub struct Report<'a, T = Value> {
    #[serde(flatten)]
    pub header: Header<'a>,
    pub rows: Vec<Row<'a, T>>,
    pub summary: Option<Summary<'a>>,
}

impl Report<'static> {
    /// Read a fairness comparison and check its envelope consistency.
    /// The model checker is still needed to verify any claimed outcome.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let Strict(value) = serde_json::from_slice(bytes)?;
        let report: Self = serde_json::from_value(value)?;
        let request = &report.header.request;
        let settings = request.mode == Mode::Settings;
        let valid_row_count = if report.summary.is_some() {
            !report.rows.is_empty()
                && report.rows.len() == request.scenarios.len()
                && (!settings || valid_settings(&request.scenarios))
        } else {
            report.header.diagnostic.is_some() && report.rows.is_empty()
        };
        if request.order.is_some() != settings
            || request.universe.is_some() != settings
            || report.rows.len() > ROW_LIMIT
            || !valid_row_count
            || request
                .scenarios
                .iter()
                .enumerate()
                .any(|(index, scenario)| {
                    scenario.identity.ordinal != index || scenario.coordinates.is_some() != settings
                })
            || report
                .rows
                .iter()
                .zip(&request.scenarios)
                .any(|(row, scenario)| {
                    row.identity != scenario.identity
                        || row
                            .setting
                            .as_ref()
                            .map(|setting| setting.coordinates.as_ref())
                            != scenario.coordinates.as_deref()
                        || !row.coherent()
                        || row
                            .setting
                            .as_ref()
                            .is_some_and(|setting| !setting.coherent(row, &report.rows))
                })
        {
            return Err(de::Error::custom("inconsistent fairness comparison report"));
        }
        if let Some(summary) = &report.summary {
            let sufficient = report
                .rows
                .iter()
                .find(|row| row.verdict() == Some("holds"));
            let complete = report
                .rows
                .iter()
                .all(|row| matches!(row.verdict(), Some("holds" | "violation")));
            let evidence_complete = report.header.diagnostic.is_none()
                && report.rows.iter().all(|row| {
                    matches!(
                        row.evidence.as_ref(),
                        None | Some(ReplayEvidence::Verified {
                            trace: TracePublication::Saved { .. }
                                | TracePublication::NotRequested {},
                            ..
                        })
                    )
                });
            if !summary.accounts_for(&report)
                || summary.sufficient.as_ref() != sufficient.map(|row| &row.identity)
                || (summary.comparison == Completion::Complete) != complete
                || (summary.evidence == Completion::Complete) != evidence_complete
            {
                return Err(de::Error::custom(
                    "inconsistent fairness comparison summary",
                ));
            }
        }
        Ok(report)
    }
}

impl Summary<'_> {
    fn accounts_for(&self, report: &Report<'_>) -> bool {
        let rows = &report.rows;
        let request = &report.header.request;
        let limit = request.work_limit;
        let mut remaining = limit.0;
        let mut stopped = false;
        for row in rows {
            if (row.status == RowStatus::Unstarted) != (stopped || remaining == 0) {
                return false;
            }
            stopped = !matches!(row.verdict(), Some("holds" | "violation"));
            if let Some(WorkUnits(work)) = row.work {
                if let Some(stats) = row.result.as_ref().and_then(|r| r.get("stats"))
                    && WorkUnits::deserialize(&stats["work"]).ok() != row.work
                {
                    return false;
                }
                let Some(left) = remaining.checked_sub(work) else {
                    return false;
                };
                remaining = left;
            }
        }
        if limit.0 - remaining != self.check_work.0 {
            return false;
        }

        // Only verified replays report a charge. A diagnostic closes the
        // phase because its cost is unknown. A file write failure does not.
        let replay_budget = remaining;
        // The CLI creates the trace directory after checks but before
        // replay. A setup diagnostic prevents every replay from starting.
        let mut failed = report.header.diagnostic.is_some();
        if failed && !request.trace_requested {
            return false;
        }
        for evidence in rows.iter().filter_map(|row| row.evidence.as_ref()) {
            let unstarted = matches!(evidence, ReplayEvidence::Unstarted { .. });
            if unstarted != (failed || remaining == 0) {
                return false;
            }
            match evidence {
                ReplayEvidence::Unstarted { .. } => {}
                ReplayEvidence::Diagnostic { .. } => failed = true,
                ReplayEvidence::Verified {
                    verified_work,
                    trace,
                } => {
                    if matches!(trace, TracePublication::NotRequested {}) == request.trace_requested
                    {
                        return false;
                    }
                    let Some(left) = remaining.checked_sub(verified_work.0) else {
                        return false;
                    };
                    remaining = left;
                }
            }
        }
        replay_budget - remaining == self.verified_replay_work.0
    }
}

impl Row<'_> {
    fn verdict(&self) -> Option<&str> {
        self.result
            .as_ref()
            .and_then(|result| result["verdict"].as_str())
    }

    fn coherent(&self) -> bool {
        let checked = self.status == RowStatus::Checked;
        let started = self.status != RowStatus::Unstarted;
        let verdict = self.verdict();
        matches!(verdict, Some("holds" | "violation" | "cutoff")) == checked
            && self.result.is_some() == checked
            && self.diagnostic.is_some() == (self.status == RowStatus::Diagnostic)
            && self.work.is_some() == started
            && self.trigger_coverage.is_some() == started
            && self.evidence.is_some() == (verdict == Some("violation"))
    }
}

// A diagnostic can echo a rejected input. Only a comparison with a
// summary makes claims about a finite universe of coordinate vectors.
fn valid_settings(settings: &[RequestedScenario<'_>]) -> bool {
    use std::collections::BTreeSet;
    let mut names = BTreeSet::new();
    let mut points = BTreeSet::new();
    let Some(first) = settings.first().and_then(|s| s.coordinates.as_deref()) else {
        return false;
    };
    first.len() <= 64
        && settings.iter().all(|s| {
            s.coordinates.as_deref().is_some_and(|point| {
                point.len() == first.len()
                    && points.insert(point)
                    && names.insert(s.identity.scenario.as_ref())
            })
        })
}

impl Setting<'_> {
    fn coherent(&self, row: &Row<'_>, rows: &[Row<'_>]) -> bool {
        let lower = |candidate: &&Row<'_>| {
            candidate.setting.as_ref().is_some_and(|setting| {
                let (before, after) = (&setting.coordinates, &self.coordinates);
                before.len() == after.len()
                    && before != after
                    && before.iter().zip(after.iter()).all(|(a, b)| a <= b)
            })
        };
        let (expected, predecessor) = match row.verdict() {
            Some("holds") => {
                let mut lower_rows = rows.iter().filter(lower);
                if let Some(holding) = lower_rows
                    .clone()
                    .find(|candidate| candidate.verdict() == Some("holds"))
                {
                    (Minimality::Dominated, Some(holding))
                } else if let Some(unresolved) =
                    lower_rows.find(|candidate| candidate.verdict() != Some("violation"))
                {
                    (Minimality::UnresolvedPredecessor, Some(unresolved))
                } else {
                    (Minimality::MinimalAmongListed, None)
                }
            }
            Some("violation") => (Minimality::Violates, None),
            _ => (Minimality::Unresolved, None),
        };
        self.minimality == expected
            && self.predecessor.as_ref() == predecessor.map(|candidate| &candidate.identity)
    }
}

#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    crate::report_schema::for_serialize::<Report<'static>>()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    pub(super) fn settings_report() -> Value {
        json!({
            "schema": "model-workbench/fairness/v1",
            "engine": {"version": "0.1.0", "revision": null},
            "source_sha256": "a".repeat(64),
            "diagnostic": null,
            "request": {
                "property": "EventuallyLocked", "mode": "settings", "order": "caller_coordinates",
                "universe": "listed", "scenarios": [{"ordinal": 0, "scenario": "Strong", "coordinates": [1]}],
                "instance_requested": false, "instance": null, "trace_requested": false, "reuse_graph": false,
                "work_limit": "100"
            },
            "rows": [{
                "ordinal": 0, "scenario": "Strong", "status": "checked", "work": "10",
                "result": {"verdict": "holds"}, "diagnostic": null, "evidence": null,
                "trigger_coverage": {"status": "not_started"},
                "setting": {"coordinates": [1], "minimality": "minimal_among_listed", "predecessor": null},
            }],
            "summary": {
                "sufficient": {"ordinal": 0, "scenario": "Strong"}, "comparison": "complete",
                "evidence": "complete", "check_work": "10", "verified_replay_work": "0",
            }
        })
    }

    #[test]
    fn reads_legacy_setting_rows_and_partial_scenario_rows() {
        let settings = settings_report();
        let parsed = Report::decode(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(parsed).unwrap(), settings);

        let mut partial = settings;
        partial["request"]["work_limit"] = json!("0");
        partial["request"]["mode"] = json!("scenarios");
        partial["request"]["order"] = Value::Null;
        partial["request"]["universe"] = Value::Null;
        partial["request"]["scenarios"] = json!([{"ordinal": 0, "scenario": "Weak"}]);
        partial["rows"] = json!([{
            "ordinal": 0, "scenario": "Weak", "status": "unstarted", "work": null,
            "result": null, "diagnostic": null, "evidence": null, "trigger_coverage": null,
            "setting": null
        }]);
        partial["summary"] = json!({
            "sufficient": null, "comparison": "partial", "evidence": "complete",
            "check_work": "0", "verified_replay_work": "0",
        });
        let parsed = Report::decode(&serde_json::to_vec(&partial).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(parsed).unwrap(), partial);
    }

    #[test]
    fn rejects_misleading_fairness_envelopes() {
        let valid = settings_report();
        for (pointer, replacement) in [
            ("/summary/check_work", json!("9")),
            ("/summary/verified_replay_work", json!("1")),
            ("/request/work_limit", json!("9")),
            ("/rows/0/ordinal", json!(1)),
            ("/rows/0/setting/coordinates", json!([0])),
            ("/rows/0/status", json!("unstarted")),
            ("/rows/0/setting/minimality", json!("dominated")),
            ("/rows/0/trigger_coverage", Value::Null),
            ("/rows/0/result/verdict", json!("cutoff")),
            ("/rows/0/result/verdict", json!("unknown")),
            ("/summary/sufficient/scenario", json!("Weak")),
            ("/request/mode", json!("scenarios")),
        ] {
            let mut malformed = valid.clone();
            *malformed.pointer_mut(pointer).unwrap() = replacement;
            assert!(Report::decode(&serde_json::to_vec(&malformed).unwrap()).is_err());
        }
        let serialized = serde_json::to_string(&valid).unwrap();
        let duplicate = format!("{{\"rows\":null,{}", &serialized[1..]);
        assert!(Report::decode(duplicate.as_bytes()).is_err());

        let mut zero_budget = valid.clone();
        zero_budget["request"]["work_limit"] = json!("0");
        zero_budget["rows"][0]["status"] = json!("unstarted");
        zero_budget["rows"][0]["result"] = Value::Null;
        zero_budget["rows"][0]["work"] = Value::Null;
        zero_budget["rows"][0]["trigger_coverage"] = Value::Null;
        zero_budget["rows"][0]["setting"]["minimality"] = json!("unresolved");
        zero_budget["summary"]["comparison"] = json!("partial");
        zero_budget["summary"]["sufficient"] = Value::Null;
        zero_budget["summary"]["check_work"] = json!("0");
        assert!(Report::decode(&serde_json::to_vec(&zero_budget).unwrap()).is_ok());
        for (pointer, replacement) in [
            ("/summary/comparison", json!("complete")),
            ("/rows/0/setting/minimality", json!("minimal_among_listed")),
        ] {
            let mut invented = zero_budget.clone();
            *invented.pointer_mut(pointer).unwrap() = replacement;
            assert!(Report::decode(&serde_json::to_vec(&invented).unwrap()).is_err());
        }

        let mut violation = valid;
        violation["rows"][0]["result"]["verdict"] = json!("violation");
        violation["rows"][0]["setting"]["minimality"] = json!("violates");
        violation["summary"]["sufficient"] = Value::Null;
        assert!(Report::decode(&serde_json::to_vec(&violation).unwrap()).is_err());
        violation["request"]["work_limit"] = json!("10");
        violation["rows"][0]["evidence"] = json!({"status": "unstarted", "verified_work": null});
        assert!(Report::decode(&serde_json::to_vec(&violation).unwrap()).is_err());
        violation["summary"]["evidence"] = json!("partial");
        assert!(Report::decode(&serde_json::to_vec(&violation).unwrap()).is_ok());
    }

    proptest::proptest! {
        #![proptest_config(proptest::test_runner::Config::with_cases(64))]
        #[test]
        fn check_and_replay_share_one_limit(
            check in 1..=u64::MAX, replay in 1..=u64::MAX,
        ) {
            let mut report = settings_report();
            let total = u128::from(check) + u128::from(replay);
            report["rows"][0]["work"] = json!(check.to_string());
            report["rows"][0]["result"]["verdict"] = json!("violation");
            report["rows"][0]["setting"]["minimality"] = json!("violates");
            report["rows"][0]["evidence"] = json!({
                "status":"verified","verified_work":replay.to_string(),
                "trace":{"status":"not_requested"}
            });
            report["summary"]["sufficient"] = Value::Null;
            report["summary"]["check_work"] = json!(check.to_string());
            report["summary"]["verified_replay_work"] = json!(replay.to_string());
            for bound in [total, total - 1, u128::from(u64::MAX)] {
                let limit = bound.min(u128::from(u64::MAX));
                report["request"]["work_limit"] = json!(limit.to_string());
                let bytes = serde_json::to_vec(&report).unwrap();
                proptest::prop_assert_eq!(Report::decode(&bytes).is_ok(), total <= limit);
            }
        }
    }

    #[test]
    fn a_dominance_predecessor_must_hold_at_strictly_lower_coordinates() {
        let mut report = settings_report();
        let later_lower = json!({"ordinal": 1, "scenario": "Weak"});
        report["request"]["scenarios"]
            .as_array_mut()
            .unwrap()
            .push(json!({"ordinal": 1, "scenario": "Weak", "coordinates": [0]}));
        let mut lower = report["rows"][0].clone();
        lower["ordinal"] = json!(1);
        lower["scenario"] = json!("Weak");
        lower["setting"]["coordinates"] = json!([0]);
        report["rows"].as_array_mut().unwrap().push(lower);
        report["summary"]["check_work"] = json!("20");
        report["rows"][0]["setting"]["minimality"] = json!("dominated");
        report["rows"][0]["setting"]["predecessor"] = later_lower;
        assert!(Report::decode(&serde_json::to_vec(&report).unwrap()).is_ok());
        report["rows"][1]["result"]["verdict"] = json!("violation");
        report["rows"][1]["setting"]["minimality"] = json!("violates");
        report["request"]["work_limit"] = json!("20");
        report["rows"][1]["evidence"] = json!({"status": "unstarted", "verified_work": null});
        report["summary"]["evidence"] = json!("partial");
        assert!(Report::decode(&serde_json::to_vec(&report).unwrap()).is_err());
        report["rows"][0]["setting"]["minimality"] = json!("minimal_among_listed");
        report["rows"][0]["setting"]["predecessor"] = Value::Null;
        assert!(Report::decode(&serde_json::to_vec(&report).unwrap()).is_ok());
    }
}

#[cfg(test)]
mod universe;
