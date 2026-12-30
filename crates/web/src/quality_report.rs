//! Read source-bound branch observations from the native quality report.

use std::ops::Range;

use model_workbench_protocol::quality::v3::{
    BranchEvidence, Evidence, ProbeKind, ProbeStatus as Status, QualityReport, ReportSchema,
};

use crate::artifact_digest::sha256;

pub(crate) fn status_description(status: Status) -> &'static str {
    match status {
        Status::Complete => "Complete",
        Status::Cutoff => "Work limit reached",
        Status::Error => "Probe failed",
        Status::Unstarted => "Probe did not run",
    }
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
        let report = QualityReport::decode(text.as_bytes())
            .map_err(|error| format!("Invalid quality report: {error}"))?;
        if report.schema != ReportSchema::V3 {
            return Err("Expected a version 3 Workbench quality report.".into());
        }
        if report.source_sha256 != sha256(source.as_bytes()) {
            return Err("This quality report was produced from a different model source.".into());
        }

        let mut probes = Vec::new();
        for probe in report
            .probes
            .into_iter()
            .filter(|probe| probe.kind == ProbeKind::Branch)
        {
            let coverage = coverage(&probe, source)?;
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

fn coverage(
    probe: &model_workbench_protocol::quality::v3::ProbeReport,
    source: &str,
) -> Result<Option<Coverage>, String> {
    let Some(Evidence::Branch(BranchEvidence {
        branches: Some(branches),
        result: Some(result),
        ..
    })) = probe.evidence.as_ref()
    else {
        return Ok(None);
    };
    let span = branches.start..branches.end;
    if source.get(span.clone()).is_none() {
        return Err(format!("Invalid branch evidence for probe {}.", probe.id));
    }
    Ok(Some(Coverage {
        verdict: result.verdict.as_str().into(),
        span,
        entered_arms: branches.entered_arms.clone(),
        unentered_arms: (0..branches.arm_count)
            .filter(|arm| !branches.entered_arms.contains(arm))
            .collect(),
        absence_established: probe.status == Status::Complete && branches.exhaustive,
    }))
}

pub(crate) fn live(
    response: serde_json::Value,
    inputs: &crate::state::Inputs,
) -> Result<model_workbench_protocol::quality::live::Report, String> {
    let invalid = "The worker returned invalid coverage evidence.";
    if response["ok"] == false {
        return Err(response["error"]["message"]
            .as_str()
            .unwrap_or(invalid)
            .to_owned());
    }
    let report: model_workbench_protocol::quality::live::Report =
        serde::Deserialize::deserialize(&response["report"]).map_err(|_| invalid)?;
    if response["ok"] != true
        || report.scenario != inputs.scenario
        || report.property != inputs.property
        || report.work_limit.0.to_string() != inputs.work_limit
        || report.source_sha256 != sha256(inputs.source.as_bytes())
        || !report.consistent(&inputs.source)
    {
        return Err(invalid.into());
    }
    Ok(report)
}

pub(crate) fn pending(
    response: serde_json::Value,
    inputs: &crate::state::Inputs,
) -> Result<model_workbench_protocol::quality::live::PendingReport, String> {
    let invalid = "The worker returned invalid coverage evidence.";
    if response["ok"] == false {
        return Err(response["error"]["message"]
            .as_str()
            .unwrap_or(invalid)
            .to_owned());
    }
    let report: model_workbench_protocol::quality::live::PendingReport =
        serde::Deserialize::deserialize(&response["report"]).map_err(|_| invalid)?;
    if response["ok"] != true
        || report.scenario != inputs.scenario
        || report.property != inputs.property
        || report.work_limit.0.to_string() != inputs.work_limit
        || report.source_sha256 != sha256(inputs.source.as_bytes())
        || !report.consistent()
    {
        return Err(invalid.into());
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn report(source: &str) -> Value {
        json!({
            "schema": "model-workbench/quality/v3",
            "source_sha256": sha256(source.as_bytes()),
            "engine": {"version":"0.1.0", "revision":null},
            "status":"complete", "work":"2", "work_limit":"100", "work_is_lower_bound":false,
            "probes": [{
                "id": "site",
                "kind": "branch",
                "scenario": "S",
                "property": "Safe",
                "status": "complete",
                "diagnostic": null,
                "expect": {"kind":"holds_with_visited_arms","arms":[0]},
                "judgement": "met", "reason": null,
                "evidence": {
                    "work":"2", "work_is_lower_bound":false,
                    "selection": {"model":"M", "scenario": "S", "property": "Safe", "scope":{}, "bindings":[]},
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
        report["probes"].as_array_mut().unwrap().push(json!({
            "id":"actions", "kind":"actions", "scenario":"S", "property":"Safe", "status":"cutoff",
            "diagnostic":{"kind":"cutoff","message":"Stopped","span":null},
            "expect":null, "judgement":null, "reason":null,
            "evidence":{
                "finding":"unknown", "work":"0", "work_is_lower_bound":false,
                "selection":{"model":"M","scenario":"S","property":"Safe","scope":{},"bindings":[]},
                "action_activity":{
                    "exhaustive": false, "initialized_instances": "1",
                    "rows": [{"action":"deliver","named":"0","changing":"0","finding":"disabled"}]
                }
            }
        }));
        report["status"] = json!("cutoff");
        assert!(CoverageReport::read(&report.to_string(), source).is_err());
        report["probes"][1]["evidence"]["action_activity"]["rows"][0]["finding"] = json!("unknown");
        assert!(CoverageReport::read(&report.to_string(), source).is_ok());
        report["status"] = json!("complete");
        report["probes"][1]["status"] = json!("complete");
        report["probes"][1]["diagnostic"] = Value::Null;
        assert!(CoverageReport::read(&report.to_string(), source).is_err());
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
        assert_eq!(status_description(probe.status), "Complete");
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
        data["status"] = json!("cutoff");
        let rows = data["probes"].as_array_mut().unwrap();
        let other = json!({
            "id": "site", "kind": "trigger", "scenario": "S",
            "property": "Progress", "status": "unstarted",
            "expect":null,"judgement":null,"reason":null,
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
        probe["judgement"] = json!("unresolved");
        probe["reason"] = json!("cutoff");
        probe["diagnostic"] = json!({"kind":"cutoff","message":"Stopped","span":null});
        probe["evidence"]["result"]["verdict"] = json!("cutoff");
        probe["evidence"]["branches"]["exhaustive"] = json!(false);
        data["status"] = json!("cutoff");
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

#[cfg(test)]
mod live_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_completed_and_initialized_evidence_can_claim_absence() {
        let inputs = crate::state::Inputs {
            source: "é implies true".into(),
            scenario: "S".into(),
            property: "P".into(),
            work_limit: "10".into(),
            ..Default::default()
        };
        let valid = json!({"ok":true,"report":{
            "kind":"invariant_coverage_v1", "source_sha256":sha256(inputs.source.as_bytes()),
            "scenario":"S","property":"P","work_limit":"10","work":"9","states":"1","verdict":"holds",
            "branches":{"status":"observed","exhaustive":true,"sites":[
                {"start":0,"end":inputs.source.len(),"kind":"implication","entered":[true,false]}
            ]},"actions":{"exhaustive":true,"initialized_instances":"1","rows":[]}
        }});
        live(valid.clone(), &inputs).unwrap();
        for (path, value) in [
            ("/report/work", json!("11")),
            ("/report/work", json!("0")),
            ("/report/source_sha256", json!("other")),
            ("/report/property", json!("Q")),
            ("/report/scenario", json!("T")),
            ("/report/verdict", json!("cutoff")),
            ("/report/verdict", json!("violation")),
            ("/report/branches/sites/0/start", json!(1)),
            ("/report/branches/sites/0/entered", json!([true])),
        ] {
            let mut changed = valid.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(live(changed, &inputs).is_err(), "{path}");
        }
        let mut incomplete = valid;
        incomplete["report"]["actions"]["exhaustive"] = json!(false);
        incomplete["report"]["actions"]["initialized_instances"] = json!("0");
        assert!(live(incomplete.clone(), &inputs).is_err());
        incomplete["report"]["branches"]["exhaustive"] = json!(false);
        incomplete["report"]["verdict"] = json!("violation");
        incomplete["report"]["states"] = json!("0");
        assert!(live(incomplete.clone(), &inputs).is_err());
        incomplete["report"]["verdict"] = json!("cutoff");
        incomplete["report"]["actions"]["initialized_instances"] = json!("1");
        live(incomplete, &inputs).unwrap();
    }

    #[test]
    fn only_current_response_evidence_can_claim_absence() {
        let inputs = crate::state::Inputs {
            source: "model Example {}".into(),
            scenario: "Fair".into(),
            property: "Uploaded".into(),
            work_limit: "10".into(),
            ..Default::default()
        };
        let valid = json!({"ok":true,"report":{
            "kind":"pending_coverage_v1","source_sha256":sha256(inputs.source.as_bytes()),
            "scenario":"Fair","property":"Uploaded","work_limit":"10","work":"9","states":"2","verdict":"holds",
            "exhaustive":true,"rows":[{"action":"drop","named":"1","pending":"0","discharging":"0"}]
        }});
        pending(valid.clone(), &inputs).unwrap();
        for (path, value) in [
            ("/report/source_sha256", json!(sha256(b"other"))),
            ("/report/scenario", json!("Unfair")),
            ("/report/property", json!("Other")),
            ("/report/work_limit", json!("11")),
            ("/report/verdict", json!("cutoff")),
            ("/report/rows/0/pending", json!("00")),
            ("/report/rows/0/discharging", json!("1")),
        ] {
            let mut bad = valid.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(pending(bad, &inputs).is_err(), "{path}");
        }
    }
}
