//! Read source-bound branch observations from the native quality report.

use std::{collections::HashSet, ops::Range};

use model_workbench_protocol::quality::v3::ActionActivity;
use serde::Deserialize;

use crate::artifact_digest::sha256;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status {
    Complete,
    Cutoff,
    Error,
    Unstarted,
}

impl Status {
    pub(crate) fn description(self) -> &'static str {
        match self {
            Self::Complete => "Complete",
            Self::Cutoff => "Work limit reached",
            Self::Error => "Probe failed",
            Self::Unstarted => "Probe did not run",
        }
    }
}

#[derive(Debug, Deserialize)]
struct Report {
    schema: String,
    source_sha256: String,
    probes: Vec<Probe>,
}

#[derive(Debug, Deserialize)]
struct Probe {
    id: String,
    kind: String,
    scenario: String,
    property: String,
    status: Status,
    evidence: Option<Evidence>,
}

#[derive(Debug, Deserialize)]
struct Evidence {
    selection: Option<Selection>,
    result: Option<CheckResult>,
    branches: Option<Branches>,
    #[serde(rename = "action_activity")]
    _action_activity: Option<ActionActivity>,
}

#[derive(Debug, Deserialize)]
struct Selection {
    scenario: String,
    property: String,
}

#[derive(Debug, Deserialize)]
struct CheckResult {
    verdict: String,
    states: String,
}

#[derive(Debug, Deserialize)]
struct Branches {
    start: usize,
    end: usize,
    arm_count: u8,
    entered_arms: Vec<u8>,
    exhaustive: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct CoverageReport {
    source: String,
    pub(crate) probes: Vec<CoverageProbe>,
}

#[derive(Clone, Debug)]
pub(crate) struct CoverageProbe {
    pub(crate) id: String,
    pub(crate) scenario: String,
    pub(crate) property: String,
    pub(crate) status: Status,
    pub(crate) coverage: Option<Coverage>,
}

#[derive(Clone, Debug)]
pub(crate) struct Coverage {
    pub(crate) verdict: String,
    pub(crate) span: Range<usize>,
    pub(crate) entered_arms: Vec<u8>,
    pub(crate) unentered_arms: Vec<u8>,
    pub(crate) absence_established: bool,
}

impl CoverageReport {
    pub(crate) fn read(text: &str, source: &str) -> Result<Self, String> {
        let report: Report = serde_json::from_str(text)
            .map_err(|error| format!("Invalid quality report: {error}"))?;
        if report.schema != "model-workbench/quality/v3" {
            return Err("Expected a version 3 Workbench quality report.".into());
        }
        if report.source_sha256 != sha256(source.as_bytes()) {
            return Err("This quality report was produced from a different model source.".into());
        }

        // Bound rendering by the same inventory limit as the native quality manifest.
        const MAX_PROBES: usize = 128;
        let mut ids = HashSet::new();
        if report.probes.is_empty()
            || report.probes.len() > MAX_PROBES
            || report
                .probes
                .iter()
                .any(|probe| probe.id.is_empty() || !ids.insert(&probe.id))
        {
            return Err("Expected 1 to 128 quality probes with unique, nonempty IDs.".into());
        }
        let mut probes = Vec::new();
        for probe in report
            .probes
            .into_iter()
            .filter(|probe| probe.kind == "branch")
        {
            let coverage = probe.coverage(source)?;
            probes.push(CoverageProbe {
                id: probe.id,
                scenario: probe.scenario,
                property: probe.property,
                status: probe.status,
                coverage,
            });
        }
        if probes.is_empty() {
            return Err("This quality report contains no branch probes.".into());
        }
        Ok(Self {
            source: source.into(),
            probes,
        })
    }

    pub(crate) fn matches_source(&self, source: &str) -> bool {
        self.source == source
    }
}

impl Probe {
    fn coverage(&self, source: &str) -> Result<Option<Coverage>, String> {
        let invalid = || format!("Invalid branch evidence for probe {}.", self.id);
        let observation = self
            .evidence
            .as_ref()
            .map(|evidence| (&evidence.selection, &evidence.result, &evidence.branches));
        let (selection, result, branches) = match observation {
            Some((Some(selection), Some(result), Some(branches))) => (selection, result, branches),
            None | Some((None, None, None))
                if matches!(
                    self.status,
                    Status::Cutoff | Status::Error | Status::Unstarted
                ) =>
            {
                return Ok(None);
            }
            _ => return Err(invalid()),
        };
        if selection.scenario != self.scenario
            || selection.property != self.property
            || self.status == Status::Unstarted
        {
            return Err(invalid());
        }
        let span = branches.start..branches.end;
        if span.is_empty()
            || source.get(span.clone()).is_none()
            || !(1..=64).contains(&branches.arm_count)
        {
            return Err(invalid());
        }
        let mut seen = [false; 64];
        for &arm in &branches.entered_arms {
            if arm >= branches.arm_count || std::mem::replace(&mut seen[usize::from(arm)], true) {
                return Err(invalid());
            }
        }
        let states = result.states.parse::<u64>().map_err(|_| invalid())?;
        if !matches!(result.verdict.as_str(), "holds" | "violation" | "cutoff")
            || (branches.exhaustive && (result.verdict != "holds" || states == 0))
            || (self.status == Status::Cutoff && result.verdict != "cutoff")
            || (self.status == Status::Complete
                && !matches!(
                    (result.verdict.as_str(), branches.exhaustive),
                    ("holds", true) | ("violation", false)
                ))
        {
            return Err(invalid());
        }

        Ok(Some(Coverage {
            verdict: result.verdict.clone(),
            span,
            entered_arms: branches.entered_arms.clone(),
            unentered_arms: (0..branches.arm_count)
                .filter(|arm| !seen[usize::from(*arm)])
                .collect(),
            absence_established: self.status == Status::Complete && branches.exhaustive,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn report(source: &str) -> Value {
        json!({
            "schema": "model-workbench/quality/v3",
            "source_sha256": sha256(source.as_bytes()),
            "probes": [{
                "id": "site",
                "kind": "branch",
                "scenario": "S",
                "property": "Safe",
                "status": "complete",
                "evidence": {
                    "selection": {"scenario": "S", "property": "Safe"},
                    "result": {"verdict": "holds", "states": "2"},
                    "branches": {"start": 4, "end": 8, "arm_count": 2, "entered_arms": [0], "exhaustive": true},
                },
            }],
        })
    }

    #[test]
    fn rejects_an_absence_claim_from_incomplete_action_activity() {
        let source = "é\r\ntrue";
        let mut report = report(source);
        let activity = &mut report["probes"][0]["evidence"]["action_activity"];
        *activity = json!({
            "exhaustive": false, "initialized_instances": "1",
            "rows": [{"action":"deliver","named":"0","changing":"0","finding":"disabled"}]
        });
        assert!(CoverageReport::read(&report.to_string(), source).is_err());
        report["probes"][0]["evidence"]["action_activity"]["rows"][0]["finding"] = json!("unknown");
        assert!(CoverageReport::read(&report.to_string(), source).is_ok());
    }

    #[test]
    fn accepted_absence_is_bound_to_exact_source_bytes() {
        let source = "é\r\ntrue";
        let text = report(source).to_string();
        let report = CoverageReport::read(&text, source).unwrap();
        assert!(report.matches_source(source));
        assert!(!report.matches_source("é\ntrue"));
        assert!(CoverageReport::read(&text, "é\ntrue").is_err());
        let probe = &report.probes[0];
        assert_eq!(
            (&*probe.id, &*probe.scenario, &*probe.property),
            ("site", "S", "Safe")
        );
        assert_eq!(probe.status.description(), "Complete");
        let coverage = probe.coverage.as_ref().unwrap();
        assert_eq!(coverage.verdict, "holds");
        assert_eq!(&source[coverage.span.clone()], "true");
        assert_eq!(coverage.entered_arms, [0]);
        assert_eq!(coverage.unentered_arms, [1]);
        assert!(coverage.absence_established);
    }

    #[test]
    fn counts_all_probe_kinds_and_requires_unique_ids() {
        let source = "é\r\ntrue";
        let mut data = report(source);
        let rows = data["probes"].as_array_mut().unwrap();
        let other = json!({
            "id": "site", "kind": "trigger", "scenario": "S",
            "property": "Progress", "status": "unstarted",
        });
        rows.push(other.clone());
        assert!(CoverageReport::read(&data.to_string(), source).is_err());
        let rows = data["probes"].as_array_mut().unwrap();
        rows.pop();
        for index in 1..128 {
            let mut probe = other.clone();
            probe["id"] = json!(format!("trigger-{index}"));
            rows.push(probe);
        }
        assert_eq!(
            CoverageReport::read(&data.to_string(), source)
                .unwrap()
                .probes
                .len(),
            1
        );
        let mut extra = other;
        extra["id"] = json!("extra");
        data["probes"].as_array_mut().unwrap().push(extra);
        assert!(CoverageReport::read(&data.to_string(), source).is_err());
    }

    #[test]
    fn cutoff_and_malformed_reports_do_not_assert_absence() {
        let source = "é\r\ntrue";
        let mut data = report(source);
        let probe = &mut data["probes"][0];
        probe["status"] = json!("cutoff");
        probe["evidence"]["result"]["verdict"] = json!("cutoff");
        probe["evidence"]["branches"]["exhaustive"] = json!(false);
        let parsed = CoverageReport::read(&data.to_string(), source).unwrap();
        assert!(
            !parsed.probes[0]
                .coverage
                .as_ref()
                .unwrap()
                .absence_established
        );

        let mut data = report(source);
        data["probes"][0]["evidence"]["branches"]["start"] = json!(1);
        assert!(CoverageReport::read(&data.to_string(), source).is_err());

        let mut data = report(source);
        data["probes"][0]["evidence"]["branches"]["entered_arms"] = json!([0, 0]);
        assert!(CoverageReport::read(&data.to_string(), source).is_err());

        let mut data = report(source);
        data["probes"][0]["evidence"]["selection"]["scenario"] = json!("Different");
        assert!(CoverageReport::read(&data.to_string(), source).is_err());
    }
}
