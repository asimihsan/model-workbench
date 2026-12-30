use std::collections::BTreeSet;

use serde::de;

use super::*;
use crate::quality::QUALITY_EVENT_LIMIT;
use crate::strict_json::{Strict, binding_shapes, value_shapes};

impl QualityReport {
    /// Read a bounded saved report. This validates its contract, including
    /// scope and evidence consistency. The caller supplies the source bytes
    /// and invokes the checker when semantic verification is required.
    pub fn decode(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        if bytes.len() > 16 * 1024 * 1024 {
            return Err(de::Error::custom("quality report exceeds its byte limit"));
        }
        let Strict(value) = serde_json::from_slice(bytes)?;
        if !value.is_object()
            || !value["engine"].is_object()
            || !value["probes"]
                .as_array()
                .is_some_and(|probes| probes.iter().all(probe_shape))
        {
            return Err(de::Error::custom(
                "expected a quality report object with probe objects",
            ));
        }
        // A flattened optional struct can swallow a field decoding error. Check
        // the assertion object explicitly before consuming the report.
        let asserted_version = value["schema"] != "model-workbench/quality/v1";
        let mut assertions = Vec::new();
        for probe in value["probes"].as_array().expect("array checked above") {
            let fields: serde_json::Map<_, _> = ["expect", "judgement", "reason"]
                .into_iter()
                .filter_map(|field| {
                    probe
                        .get(field)
                        .cloned()
                        .map(|value| (field.to_owned(), value))
                })
                .collect();
            match (asserted_version, fields.len()) {
                (false, 0) => assertions.push(None),
                (true, 3) => {
                    let assertion: Assertion =
                        serde_json::from_value(serde_json::Value::Object(fields))?;
                    if assertion.expect.is_some() != assertion.judgement.is_some()
                        || (assertion.expect.is_none() && assertion.reason.is_some())
                    {
                        return Err(de::Error::custom(
                            "quality judgement requires the corresponding expectation",
                        ));
                    }
                    assertions.push(Some(assertion));
                }
                _ => {
                    return Err(de::Error::custom(
                        "quality assertion fields do not match the report version",
                    ));
                }
            }
        }
        let mut report: Self = serde_json::from_value(value)?;
        for (probe, assertion) in report.probes.iter_mut().zip(assertions) {
            probe.assertion = assertion;
        }
        report
            .validate()
            .map_err(<serde_json::Error as de::Error>::custom)?;
        Ok(report)
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut ids = BTreeSet::new();
        if self.probes.is_empty()
            || self.probes.len() > crate::quality::manifest::MAX_PROBES
            || self
                .probes
                .iter()
                .any(|probe| probe.id.is_empty() || !ids.insert(&probe.id))
        {
            return Err("invalid quality report probe inventory".into());
        }
        if !is_digest(&self.source_sha256) {
            return Err("invalid quality report source digest".into());
        }
        let modern = self.schema != ReportSchema::V1;
        if modern
            && !self.probes.iter().any(|probe| {
                probe
                    .assertion
                    .as_ref()
                    .is_some_and(|assertion| assertion.expect.is_some())
            })
        {
            return Err("quality reports v2 and v3 require an expectation".into());
        }
        let mut work = 0u64;
        let mut lower_bound = false;
        let mut expected_status = ReportStatus::Complete;
        for probe in &self.probes {
            if (work == self.completion.work_limit.0 || lower_bound)
                && probe.status != ProbeStatus::Unstarted
            {
                return Err("quality report continued after its work allowance ended".into());
            }
            if probe.assertion.is_some() != modern {
                return Err("quality assertion fields do not match the report version".into());
            }
            if let Some(assertion) = probe.assertion.as_ref()
                && (assertion.expect.is_some() != assertion.judgement.is_some()
                    || (assertion.expect.is_none() && assertion.reason.is_some())
                    || assertion.expect.as_ref().is_some_and(|expectation| {
                        if expectation.is_branch() {
                            probe.kind != ProbeKind::Branch
                        } else {
                            probe.kind != ProbeKind::Trigger
                        }
                    })
                    || (probe.status != ProbeStatus::Complete
                        && matches!(assertion.judgement, Some(Judgement::Met | Judgement::Unmet)))
                    || (probe.status == ProbeStatus::Complete
                        && assertion.judgement == Some(Judgement::Unresolved)))
            {
                return Err(
                    "quality judgement is inconsistent with its expectation or probe".into(),
                );
            }
            let probe_lower_bound = match &probe.evidence {
                Some(Evidence::Standard(evidence)) => evidence.work_is_lower_bound,
                Some(Evidence::Branch(evidence)) => evidence.work_is_lower_bound,
                None => false,
            };
            if probe_lower_bound && probe.status == ProbeStatus::Complete {
                return Err("a completed quality probe needs an exact work charge".into());
            }
            lower_bound |= probe_lower_bound;
            match probe.status {
                ProbeStatus::Error => expected_status = ReportStatus::Error,
                ProbeStatus::Cutoff | ProbeStatus::Unstarted
                    if expected_status == ReportStatus::Complete =>
                {
                    expected_status = ReportStatus::Cutoff;
                }
                _ => {}
            }
            if probe.kind == ProbeKind::Branch && self.schema != ReportSchema::V3 {
                return Err("branch evidence requires quality report v3".into());
            }
            work = work
                .checked_add(probe.validate()?)
                .ok_or("quality report work overflow")?;
        }
        if expected_status != self.completion.status {
            return Err("quality report status disagrees with its probes".into());
        }
        if work != self.completion.work.0
            || work > self.completion.work_limit.0
            || lower_bound != self.completion.work_is_lower_bound
        {
            return Err("quality report work differs from its probe totals or limit".into());
        }
        Ok(())
    }
}

impl ProbeReport {
    fn validate(&self) -> Result<u64, String> {
        let invalid = || format!("inconsistent evidence for probe {}", self.id);
        match (
            self.status,
            self.diagnostic.as_ref().map(|diagnostic| diagnostic.kind),
        ) {
            (ProbeStatus::Complete | ProbeStatus::Unstarted, None)
            | (ProbeStatus::Cutoff, Some(DiagnosticKind::Cutoff)) => {}
            (ProbeStatus::Error, Some(kind)) if kind != DiagnosticKind::Cutoff => {}
            _ => return Err(invalid()),
        }
        match &self.evidence {
            None if self.status != ProbeStatus::Complete => Ok(0),
            None => Err(invalid()),
            Some(_) if self.status == ProbeStatus::Unstarted => Err(invalid()),
            Some(Evidence::Branch(branch)) if self.kind == ProbeKind::Branch => branch
                .validate(self)
                .then_some(branch.work.0)
                .ok_or_else(invalid),
            Some(Evidence::Standard(standard)) if self.kind != ProbeKind::Branch => {
                if !self.matches_selection(&standard.selection) || !standard.validate(self) {
                    return Err(invalid());
                }
                Ok(standard.work.0)
            }
            _ => Err(invalid()),
        }
    }

    fn has_expectation_error(&self) -> bool {
        self.status == ProbeStatus::Error
            && self
                .diagnostic
                .as_ref()
                .is_some_and(|error| error.kind == DiagnosticKind::Input)
            && self.assertion.as_ref().is_some_and(|assertion| {
                assertion.expect.is_some() && assertion.reason.as_deref() == Some("error")
            })
    }

    fn matches_selection(&self, selection: &Selection) -> bool {
        self.scenario == selection.scenario && self.property == selection.property
    }
}

impl BranchEvidence {
    fn validate(&self, probe: &ProbeReport) -> bool {
        let (selection, result, branches) = match (&self.selection, &self.result, &self.branches) {
            (Some(selection), Some(result), Some(branches)) => (selection, result, branches),
            (None, None, None) => return probe.status != ProbeStatus::Complete,
            _ => return false,
        };
        let met = probe
            .assertion
            .as_ref()
            .is_some_and(|assertion| assertion.judgement == Some(Judgement::Met));
        let meets_expectation = probe
            .assertion
            .as_ref()
            .and_then(|assertion| assertion.expect.as_ref())
            .is_some_and(|expectation| match expectation {
                Expectation::VisitedArms { arms } => {
                    arms.iter().all(|arm| branches.entered_arms.contains(arm))
                }
                _ => false,
            });
        probe.matches_selection(selection)
            && (!met || (branches.exhaustive && meets_expectation))
            && branches.start < branches.end
            && (1..=64).contains(&branches.arm_count)
            && branches
                .entered_arms
                .iter()
                .all(|arm| *arm < branches.arm_count)
            && branches.entered_arms.iter().collect::<BTreeSet<_>>().len()
                == branches.entered_arms.len()
            && matches!(
                result.verdict,
                Verdict::Holds | Verdict::Violation | Verdict::Cutoff
            )
            && (!branches.exhaustive || (result.verdict == Verdict::Holds && result.states.0 != 0))
            && (probe.status != ProbeStatus::Cutoff || result.verdict == Verdict::Cutoff)
            && (probe.status != ProbeStatus::Complete
                || matches!(
                    (result.verdict, branches.exhaustive),
                    (Verdict::Holds, true) | (Verdict::Violation, false)
                ))
    }
}

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

impl StandardEvidence {
    fn validate(&self, probe: &ProbeReport) -> bool {
        if let Some(assertion) = &probe.assertion
            && assertion.judgement == Some(Judgement::Met)
            && !self.supports_pending_expectation(assertion.expect.as_ref())
        {
            return false;
        }
        if (self.entity_projection.is_some() && probe.kind != ProbeKind::Trigger)
            || (matches!(
                &self.trigger_coverage,
                Some(TriggerCoverage::Observed { .. })
            ) && probe.kind != ProbeKind::Trigger)
            || (probe.status == ProbeStatus::Complete && !self.supports_complete_status(probe.kind))
        {
            return false;
        }

        if self.action_activity.as_ref().is_some_and(|action| {
            probe.kind != ProbeKind::Actions
                || (action.exhaustive() && probe.status != ProbeStatus::Complete)
        }) || self.verified_witness.as_ref().is_some_and(|witness| {
            probe.kind != ProbeKind::Witness
                || (witness.complete && probe.status != ProbeStatus::Complete)
                || !(1..=QUALITY_EVENT_LIMIT).contains(&witness.events.len())
                || !is_digest(&witness.trace_sha256)
                || witness.events.iter().any(|event| {
                    event
                        .first_call
                        .is_some_and(|position| position == 0 || position > witness.calls)
                })
        }) {
            return false;
        }
        let verdict = self.result.as_ref().map(|result| result.verdict);
        if let Some(result) = &self.result {
            let valid = match probe.kind {
                ProbeKind::Fault => matches!(
                    (probe.status, result.verdict, result.has_witness),
                    (ProbeStatus::Complete, Verdict::Found, true)
                        | (ProbeStatus::Complete, Verdict::Unreachable, false)
                        | (ProbeStatus::Cutoff, Verdict::Cutoff, false)
                ),
                ProbeKind::Trigger => match (result.verdict, result.has_witness) {
                    (Verdict::Holds, false) | (Verdict::Violation, true) => {
                        probe.status == ProbeStatus::Complete
                            || (probe.has_expectation_error()
                                && self.supports_complete_status(ProbeKind::Trigger))
                    }
                    (Verdict::Cutoff, false) => probe.status == ProbeStatus::Cutoff,
                    _ => false,
                },
                ProbeKind::Actions | ProbeKind::Witness | ProbeKind::Branch => false,
            };
            if !valid {
                return false;
            }
        }
        match self.finding {
            QualityFinding::FaultReachable => {
                return probe.kind == ProbeKind::Fault && verdict == Some(Verdict::Found);
            }
            QualityFinding::FaultUnreachable => {
                return probe.kind == ProbeKind::Fault && verdict == Some(Verdict::Unreachable);
            }
            QualityFinding::WitnessRequirementsMet | QualityFinding::WitnessEventsMissing => {
                return self.verified_witness.as_ref().is_some_and(|witness| {
                    witness.complete
                        && (witness
                            .events
                            .iter()
                            .all(|event| event.first_call.is_some())
                            == (self.finding == QualityFinding::WitnessRequirementsMet))
                });
            }
            _ => {}
        }
        if let Some(TriggerCoverage::Observed {
            exhaustive,
            admissible_instances,
            initialized_instances,
            responses,
        }) = &self.trigger_coverage
        {
            if (*exhaustive
                && (verdict != Some(Verdict::Holds)
                    || initialized_instances != admissible_instances))
                || initialized_instances.0 > admissible_instances.0
                || responses.iter().any(|response| {
                    response.pending_seeds.0 < response.pending.0
                        || (initialized_instances.0 == 0
                            && (response.no_trigger.0 != 0
                                || response.immediate.0 != 0
                                || response.pending_seeds.0 != 0))
                })
            {
                return false;
            }
            let present = responses
                .iter()
                .any(|response| response.pending.0 != 0 || response.immediate.0 != 0);
            if self.finding == QualityFinding::TriggerAbsent {
                return !present
                    && *exhaustive
                    && initialized_instances.0 != 0
                    && responses.iter().any(|response| response.no_trigger.0 != 0)
                    && self
                        .result
                        .as_ref()
                        .is_some_and(|result| result.verdict == Verdict::Holds)
                    && (probe.status == ProbeStatus::Complete || probe.has_expectation_error());
            }
            if self.finding == QualityFinding::TriggerPresent {
                return present;
            }
        } else if matches!(
            self.finding,
            QualityFinding::TriggerAbsent | QualityFinding::TriggerPresent
        ) {
            return false;
        }
        true
    }

    fn supports_complete_status(&self, kind: ProbeKind) -> bool {
        let verdict = self.result.as_ref().map(|result| result.verdict);
        match kind {
            ProbeKind::Actions => self
                .action_activity
                .as_ref()
                .is_some_and(ActionActivity::exhaustive),
            ProbeKind::Trigger => {
                let Some(TriggerCoverage::Observed {
                    exhaustive,
                    initialized_instances,
                    ..
                }) = &self.trigger_coverage
                else {
                    return false;
                };
                initialized_instances.0 != 0
                    && matches!(
                        (verdict, *exhaustive),
                        (Some(Verdict::Holds), true) | (Some(Verdict::Violation), false)
                    )
            }
            ProbeKind::Fault => matches!(
                (verdict, self.finding),
                (Some(Verdict::Found), QualityFinding::FaultReachable)
                    | (Some(Verdict::Unreachable), QualityFinding::FaultUnreachable)
            ),
            ProbeKind::Witness => {
                self.verified_witness
                    .as_ref()
                    .is_some_and(|witness| witness.complete)
                    && matches!(
                        self.finding,
                        QualityFinding::WitnessRequirementsMet
                            | QualityFinding::WitnessEventsMissing
                    )
            }
            ProbeKind::Branch => false,
        }
    }

    fn supports_pending_expectation(&self, expectation: Option<&Expectation>) -> bool {
        let expected = match expectation {
            Some(Expectation::AllPending { bindings }) => bindings.get(),
            Some(Expectation::EntityPending { projection })
                if self
                    .entity_projection
                    .as_ref()
                    .is_some_and(|entity| entity.finding == EntityProjectionFinding::Matches) =>
            {
                projection.entities.len() as u64
            }
            _ => return false,
        };
        let Some(TriggerCoverage::Observed {
            exhaustive: true,
            admissible_instances: WorkUnits(1),
            initialized_instances: WorkUnits(1),
            responses,
        }) = &self.trigger_coverage
        else {
            return false;
        };
        let [response] = responses.as_slice() else {
            return false;
        };
        expected != 0
            && response.pending.0 == expected
            && response.immediate.0 == 0
            && response.no_trigger.0 == 0
            && self
                .result
                .as_ref()
                .is_some_and(|result| result.verdict == Verdict::Holds)
    }
}

fn optional_object(value: &serde_json::Value) -> bool {
    value.is_null() || value.is_object()
}

fn probe_shape(probe: &serde_json::Value) -> bool {
    let diagnostic = &probe["diagnostic"];
    let evidence = &probe["evidence"];
    if !probe.is_object() || !optional_object(diagnostic) || !optional_object(&diagnostic["span"]) {
        return false;
    }
    if evidence.is_null() {
        return true;
    }
    let selection = &evidence["selection"];
    let witness = &evidence["verified_witness"];
    let projection = &evidence["entity_projection"];
    evidence.is_object()
        && (selection.is_null()
            || (selection.is_object() && binding_shapes(&selection["bindings"])))
        && [
            "result",
            "branches",
            "action_activity",
            "trigger_coverage",
            "requested_instance",
        ]
        .into_iter()
        .all(|field| optional_object(&evidence[field]))
        && (evidence["trigger_coverage"]["status"] != "observed"
            || evidence["trigger_coverage"]["responses"]
                .as_array()
                .is_some_and(|items| items.iter().all(serde_json::Value::is_object)))
        && (evidence["requested_instance"].is_null()
            || binding_shapes(&evidence["requested_instance"]["bindings"]))
        && (witness.is_null()
            || (witness.is_object()
                && witness["instance"].is_object()
                && binding_shapes(&witness["instance"]["bindings"])
                && witness["events"].as_array().is_some_and(|events| {
                    events.iter().all(|event| {
                        event.is_object()
                            && event["required"].is_object()
                            && binding_shapes(&event["required"]["arguments"])
                    })
                })))
        && (projection.is_null()
            || (projection.is_object()
                && ["trigger", "response"].into_iter().all(|field| {
                    let comparison = &projection[field];
                    comparison.is_object()
                        && comparison["key"].is_object()
                        && value_shapes(&comparison["value"])
                })))
}
