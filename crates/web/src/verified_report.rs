//! Validate a portable Worker result before projecting it into the results view.

use model_workbench_protocol::check::v2::{
    Basis, Budget, CheckResultV2, Evidence, Expectation, Judgement, SolverEngine,
    SolverSelectionReason, Stop, StructuralProofPhase,
};
use model_workbench_protocol::{Instance, configuration::ConfigurationArtifact};
use serde_json::{Value, json};

use crate::{artifact_digest::sha256, state::Inputs};

fn expectation_note(expected: Expectation, judgement: Option<Judgement>) -> String {
    let word = match expected {
        Expectation::Holds => "holds",
        Expectation::Violation => "violation",
        Expectation::Found | Expectation::InstanceFound => "found",
        Expectation::Unreachable => "unreachable",
        Expectation::InstanceNotFound => "not_found",
    };
    let status = match judgement {
        Some(Judgement::Met) => "met",
        Some(Judgement::Unmet) => "unmet",
        Some(Judgement::Unresolved) => "unresolved",
        None => "not assessed",
    };
    format!("Expected {word} · {status}")
}

pub(crate) fn read(
    report: &Value,
    inputs: &Inputs,
    declared: Option<Expectation>,
) -> Option<Value> {
    project(report, inputs, declared, false)
}

// A group row is a summary only. It cannot be saved or used as a pin.
// Rerunning the individual check produces a separately verified artifact.
pub(crate) fn summary(
    report: &Value,
    inputs: &Inputs,
    declared: Option<Expectation>,
) -> Option<Value> {
    project(report, inputs, declared, true)
}

fn project(
    report: &Value,
    inputs: &Inputs,
    declared: Option<Expectation>,
    summary: bool,
) -> Option<Value> {
    let kind = if summary {
        "group_summary"
    } else {
        "verified_check"
    };
    if report["kind"] != kind || !inputs.matches_canonical_keys(report) {
        return None;
    }
    let result = CheckResultV2::decode(&serde_json::to_vec(&report["result"]).ok()?).ok()?;
    // A pin restricts the investigation to one assignment. Expectations
    // apply to the original query across its declared scope.
    let expected = declared.filter(|_| inputs.pin.is_none());
    if result.expectation != expected
        || result.source_sha256 != sha256(inputs.source.as_bytes())
        || result.selection.scenario != inputs.scenario
        || result.selection.property != inputs.property
        || result.solver.requested != Some(inputs.solver?)
        || result.work_limit.0.to_string() != inputs.work_limit
        || (result.solver.reason == SolverSelectionReason::PinnedConfiguration)
            != inputs.pin.is_some()
    {
        return None;
    }

    let identity = inputs
        .pin
        .as_ref()
        .map(|pin| json!(sha256(pin.text.as_bytes())));
    if report.get("pin_sha256") != identity.as_ref() {
        return None;
    }
    if let Some(pin) = &inputs.pin {
        let supplied = configuration(pin.text.as_str(), &result, false)?;
        if !result.matches_pin(&supplied) {
            return None;
        }
    }
    let trace = nullable_string(report.get("trace")?)?;
    let instance_artifact = if summary {
        if inputs.pin.is_some()
            || report.get("instance_artifact").is_some()
            || result.solver.selected != SolverEngine::Exhaustive
        {
            return None;
        }
        None
    } else {
        let instance_artifact = nullable_string(report.get("instance_artifact")?)?;
        match (result.instance.as_deref(), instance_artifact) {
            (Some(expected), Some(artifact))
                if &configuration(artifact, &result, true)? == expected => {}
            (None, None) => {}
            _ => return None,
        }
        instance_artifact
    };
    let (engine, coverage, stats, witness, lasso, assurance) = match &result.evidence {
        Evidence::Exhaustive {
            generation,
            coverage,
            stats,
            witness,
            lasso,
            ..
        } => {
            if !inputs.accepts_search_policy(
                &report["result"]["evidence"],
                report["result"]["verdict"] == "cutoff",
            ) || witness.is_some() != trace.is_some()
            {
                return None;
            }
            (
                json!(generation),
                json!(coverage),
                json!(stats),
                json!(witness),
                json!(lasso),
                "Exhaustive checker",
            )
        }
        Evidence::ExhaustiveNoInstance if trace.is_none() => (
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
            "The explored scope has no admissible configuration.",
        ),
        Evidence::StructuralSat(sat) if trace.is_none() => {
            if inputs.generation != "auto"
                || inputs.execution != "auto"
                || !inputs.canonical_keys.trim().is_empty()
            {
                return None;
            }
            let Budget::Verified { used, .. } = sat.work.budget else {
                return None;
            };
            let assurance = match sat.basis {
                Basis::TypedTargetWitness => "Configuration checked against the original model.",
                Basis::CheckedContradiction {
                    phase: StructuralProofPhase::Target,
                } => "Contradiction proof checked and a legal configuration confirmed.",
                Basis::CheckedContradiction {
                    phase: StructuralProofPhase::Facts,
                } => "A checked proof shows that the model facts are inconsistent.",
                Basis::Incomplete { ref reason } => match reason {
                    Stop::Search { .. } => "The search reached its work limit.",
                    Stop::TypedVerification => "Configuration checking reached its work limit.",
                    Stop::ProofRecording { .. } => "Proof recording reached a resource limit.",
                    Stop::ProofChecking { .. } => "The proof checker reached its work limit.",
                    Stop::LearnedStorage { .. } => {
                        "The solver reached its learned-clause storage limit."
                    }
                    Stop::UnspecifiedLimit => "The solver reached a resource limit.",
                },
                Basis::Unsupported => "The owned solver could not answer this query.",
                Basis::ReportedContradiction { .. } => return None,
            };
            (
                Value::Null,
                Value::Null,
                json!({"work": used}),
                Value::Null,
                Value::Null,
                assurance,
            )
        }
        _ => return None,
    };

    let solver_label = match result.solver.selected {
        SolverEngine::Exhaustive => "Exhaustive",
        SolverEngine::Owned => "Owned structural solver",
    };
    let reason = match result.solver.reason {
        SolverSelectionReason::Default => "Default solver",
        SolverSelectionReason::Explicit => "Requested solver",
        SolverSelectionReason::ExistingCheckOptions => {
            "Selected options require exhaustive checking"
        }
        SolverSelectionReason::PinnedConfiguration => "Pinned configuration",
        SolverSelectionReason::BehavioralQuery => "Behavioral query",
        SolverSelectionReason::TemporalQuery => "Temporal query",
        SolverSelectionReason::SolverUnavailable => "Owned solver unavailable in this build",
        SolverSelectionReason::SmallSearchSpace => "Small search space",
        SolverSelectionReason::UnsupportedExpression => "Expression requires exhaustive checking",
        SolverSelectionReason::CompilationBounds => "Structural compilation bounds",
        SolverSelectionReason::SupportedStructuralQuery => "Supported structural query",
    };

    Some(json!({
        "kind": "check",
        "selection": result.selection,
        "outcome": result.verdict,
        "expectation_note": expected.map(|e|expectation_note(e,result.judgement)),
        "engine": engine,
        "coverage": coverage,
        "stats": stats,
        "instance": result.instance,
        "witness": witness,
        "lasso": lasso,
        "instance_artifact": instance_artifact,
        "trace": trace,
        "verification": {"selected": result.solver.selected, "solver": solver_label, "reason": reason, "evidence": assurance}
    }))
}

fn configuration(
    artifact: &str,
    result: &CheckResultV2<'_>,
    current_origin: bool,
) -> Option<Instance> {
    let payload = configuration_payload(artifact, &result.source_sha256)?;
    if payload.model != result.selection.model
        || (current_origin && payload.origin_scenario != result.selection.scenario)
    {
        return None;
    }
    Some(payload.instance)
}

pub(crate) fn configuration_payload(
    artifact: &str,
    source_sha256: &str,
) -> Option<model_workbench_protocol::configuration::ConfigurationPayload> {
    let record = ConfigurationArtifact::read(artifact.as_bytes())?;
    let payload = &record.payload;
    if payload.source_sha256 != source_sha256
        || record.sha256 != sha256(&serde_json::to_vec(payload).ok()?)
    {
        return None;
    }
    Some(record.payload)
}

fn nullable_string(value: &Value) -> Option<Option<&str>> {
    if value.is_null() {
        Some(None)
    } else {
        value.as_str().map(Some)
    }
}

#[cfg(test)]
mod tests {
    use model_workbench_protocol::check::v2::SolverMode;

    use super::*;

    fn inputs() -> Inputs {
        Inputs {
            source: "source identity".into(),
            scenario: "S".into(),
            property: "P".into(),
            solver: Some(SolverMode::Auto),
            ..Inputs::default()
        }
    }

    fn response(inputs: &Inputs) -> Value {
        let mut response = json!({
            "kind": "verified_check",
            "instance_artifact": "instance",
            "trace": null,
            "result": {
                "source_sha256": sha256(inputs.source.as_bytes()),
                "selection": {"model": "Example", "scenario": "S", "property": "P", "scope": {}, "bindings": []},
                "solver": {"requested": "auto", "selected": "owned", "reason": "supported_structural_query"},
                "verdict": "holds",
                "expectation": "holds",
                "judgement": "met",
                "instance": {"scope": {}, "bindings": []},
                "work_limit": "5000000",
                "evidence": {
                    "kind": "structural_sat",
                    "basis": {"kind": "checked_contradiction", "phase": "target"},
                    "work": {
                        "budget": {"kind": "verified", "version": 1, "used": "4"},
                        "target": {"limit": "5000000", "used": "1"},
                        "facts": {"limit": "4999999", "used": "1"},
                        "typed_verification": {"limit": "4999998", "used": "1"},
                        "proof_verification": {"limit": "4999997", "used": "1"}
                    }
                }
            }
        });
        response["instance_artifact"] = json!(artifact(&response));
        response
    }

    fn artifact(response: &Value) -> String {
        use model_workbench_protocol::configuration::ConfigurationPayload;
        let result = &response["result"];
        let payload = ConfigurationPayload {
            source_sha256: result["source_sha256"].as_str().unwrap().into(),
            model: result["selection"]["model"].as_str().unwrap().into(),
            origin_scenario: result["selection"]["scenario"].as_str().unwrap().into(),
            instance: serde_json::from_value(result["instance"].clone()).unwrap(),
        };
        serde_json::to_string(&ConfigurationArtifact {
            version: 1,
            sha256: sha256(&serde_json::to_vec(&payload).unwrap()),
            payload,
        })
        .unwrap()
    }

    #[test]
    fn saved_pins_require_ordered_collections_even_with_matching_digests() {
        let mut report = response(&inputs());
        let digest = report["result"]["source_sha256"]
            .as_str()
            .unwrap()
            .to_owned();
        for (kind, accepted) in [("seq", true), ("set", false), ("map", false)] {
            for numbers in [[2, 10], [10, 2], [2, 2]] {
                let items = numbers.map(|n| {
                    let key = json!({"kind":"nat","value":n});
                    if kind == "map" {
                        json!([key,{"kind":"bool","value":true}])
                    } else {
                        key
                    }
                });
                report["result"]["instance"]["bindings"] =
                    json!([{"name":"items","value":{"kind":kind,"value":items}}]);
                let saved = artifact(&report);
                let pretty =
                    serde_json::to_string_pretty(&serde_json::from_str::<Value>(&saved).unwrap())
                        .unwrap();
                for bytes in [&saved, &pretty] {
                    assert_eq!(
                        configuration_payload(bytes, &digest).is_some(),
                        accepted || numbers == [2, 10],
                        "{kind} {numbers:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn owned_evidence_requires_compatible_search_options() {
        let mut inputs = inputs();
        let report = response(&inputs);
        for generation in ["auto", "generic", "structured", "projected"] {
            for execution in ["auto", "enumerate"] {
                for keys in ["", "  ", "routing"] {
                    inputs.generation = generation.into();
                    inputs.execution = execution.into();
                    inputs.canonical_keys = keys.into();
                    assert_eq!(
                        read(&report, &inputs, Some(Expectation::Holds)).is_some(),
                        generation == "auto" && execution == "auto" && keys.trim().is_empty(),
                        "{generation}, {execution}, {keys:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn checked_proof_shows_work_without_synthetic_enumerator_counts() {
        let inputs = inputs();
        let rendered = read(&response(&inputs), &inputs, Some(Expectation::Holds)).unwrap();
        assert_eq!(rendered["outcome"], "holds");
        assert_eq!(rendered["expectation_note"], "Expected holds · met");
        assert_eq!(rendered["stats"]["work"], "4");
        assert!(rendered["stats"].get("states").is_none());
        assert_eq!(
            rendered["verification"]["solver"],
            "Owned structural solver"
        );
        assert!(
            rendered["verification"]["evidence"]
                .as_str()
                .unwrap()
                .contains("proof checked")
        );
    }

    #[test]
    fn rejects_stale_scope_unknown_verdict_and_uncertified_evidence() {
        let inputs = inputs();
        for (path, value) in [
            ("/result/source_sha256", json!("a".repeat(64))),
            ("/result/selection/property", json!("unrelated")),
            ("/result/verdict", json!("new_verdict")),
            (
                "/result/evidence/basis/kind",
                json!("reported_contradiction"),
            ),
            ("/instance_artifact", Value::Null),
            ("/trace", json!("unexpected trace")),
        ] {
            let mut report = response(&inputs);
            *report.pointer_mut(path).unwrap() = value;
            assert!(
                read(&report, &inputs, Some(Expectation::Holds)).is_none(),
                "{path}"
            );
        }
    }

    #[test]
    fn self_consistent_but_substituted_expectation_is_rejected() {
        let inputs = inputs();
        let mut report = response(&inputs);
        report["result"]["expectation"] = json!("violation");
        report["result"]["judgement"] = json!("unmet");
        assert!(read(&report, &inputs, Some(Expectation::Holds)).is_none());
        assert!(read(&report, &inputs, None).is_none());
        let accepted = read(&report, &inputs, Some(Expectation::Violation)).unwrap();
        assert_eq!(accepted["outcome"], "holds");
        assert_eq!(accepted["expectation_note"], "Expected violation · unmet");
        report["result"]["judgement"] = json!("met");
        assert!(read(&report, &inputs, Some(Expectation::Violation)).is_none());
    }

    #[test]
    fn rejects_a_swapped_download_and_preserves_pinned_bindings() {
        let mut inputs = inputs();
        let mut report = response(&inputs);
        let mut different = report.clone();
        let fixed = json!({"name": "flag", "value": {"kind": "bool", "value": true}});
        different["result"]["instance"]["bindings"] = json!([fixed.clone()]);
        report["instance_artifact"] = json!(artifact(&different));
        assert!(read(&report, &inputs, Some(Expectation::Holds)).is_none());

        inputs.pin = Some(crate::state::Artifact {
            text: artifact(&different).into(),
            source_at_load: inputs.source.clone(),
        });
        report["instance_artifact"] = Value::Null;
        report["result"]["instance"] = Value::Null;
        report["result"]["expectation"] = Value::Null;
        report["result"]["judgement"] = Value::Null;
        report["result"]["solver"] = json!({
            "requested": "auto", "selected": "exhaustive", "reason": "pinned_configuration"
        });
        report["result"]["evidence"] = json!({
            "kind": "exhaustive", "generation": "pinned", "coverage": "labeled",
            "execution": {"mode": "auto", "direct_initialization": false, "direct_actions": 0},
            "stats": {"work": "1", "structural_work": "1", "transition_work": "0",
                "candidates_started": "1", "admissible_instances": "1", "states": "0", "named_edges": "0"},
            "witness": null, "lasso": null
        });
        assert!(read(&report, &inputs, Some(Expectation::Holds)).is_none());
        report["pin_sha256"] = json!(sha256(inputs.pin.as_ref().unwrap().text.as_bytes()));
        assert!(read(&report, &inputs, Some(Expectation::Holds)).is_some());
        report["result"]["selection"]["bindings"] = json!([fixed]);
        assert!(read(&report, &inputs, Some(Expectation::Holds)).is_some());
        report["result"]["selection"]["bindings"][0]["value"]["value"] = json!(false);
        assert!(read(&report, &inputs, Some(Expectation::Holds)).is_none());
    }
}
