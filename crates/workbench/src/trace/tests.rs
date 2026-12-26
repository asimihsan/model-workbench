use serde_json::Value as Json;

use super::*;
use crate::{check, prepare};

const LOCK: &str = include_str!("../../../../examples/fair-lock/fair_lock.model");

fn rewrite(bytes: &[u8], edit: impl FnOnce(&mut Json)) -> Vec<u8> {
    let mut envelope: Json = serde_json::from_slice(bytes).unwrap();
    edit(&mut envelope["payload"]);
    let trace: Trace = serde_json::from_value(envelope["payload"].clone()).unwrap();
    envelope["sha256"] = digest(&trace.payload()).unwrap().into();
    serde_json::to_vec(&envelope).unwrap()
}

#[test]
fn fixed_trace_bytes_remain_compatible() {
    // Digests produced by the original version-one trace encoder.
    for (source, scenario, property, expected) in [
        (
            LOCK,
            "Weak",
            "BothWaiting",
            "2775c64e79b516056a1d360a8636981b3d35ca078361a92437fa43ef708440c5",
        ),
        (
            include_str!("../../../../examples/archive/legacy/packages.model"),
            "fixture",
            "InstalledDependencies",
            "90ef3df36de9a5680d638f5263d91e07e1c3575d354dcf668494c31059477fc2",
        ),
    ] {
        let document = prepare(source).unwrap();
        let report = check(&document, scenario, property, None).unwrap();
        let trace = encode_trace(&report).unwrap();
        assert_eq!(crate::lower_hex(&Sha256::digest(&trace)), expected);
        assert_eq!(
            crate::replay(&document, &trace, None).unwrap().witness,
            report.witness.unwrap()
        );
    }
}

#[test]
fn fixed_v1_trace_replays_at_its_original_exact_budget() {
    let document = prepare(LOCK).unwrap();
    let report = check(&document, "Weak", "BothWaiting", None).unwrap();
    let trace = encode_trace(&report).unwrap();
    // The original version-one trace requires 199 work units.
    assert_eq!(
        crate::replay(&document, &trace, Some(199)).unwrap().work,
        199
    );
    assert_eq!(
        crate::replay(&document, &trace, Some(198))
            .unwrap_err()
            .kind,
        DiagnosticKind::Cutoff
    );
}

#[test]
fn generated_replay_rechecks_the_complete_pinned_binding() {
    let document = prepare(
        "model M {
        const fixed: Bool const generated: Bool
        fact Chosen = generated
        init { true }
        invariant P = false
        scenario S { bind fixed = true }
        check P in S
    }",
    )
    .unwrap();
    let report = check(&document, "S", "P", None).unwrap();
    let trace = encode_trace(&report).unwrap();
    let replayed = crate::replay(&document, &trace, None).unwrap();
    assert_eq!(Some(replayed.instance), report.instance);
    type Mutation = fn(&mut Json);
    let cases: [Mutation; 5] = [
        |p| {
            p["bindings"].as_array_mut().unwrap().pop();
        },
        |p| p["bindings"][1] = p["bindings"][0].clone(),
        |p| p["bindings"][1]["value"] = serde_json::json!({"kind":"nat", "value":1}),
        |p| p["bindings"][0]["value"]["value"] = false.into(),
        |p| p["bindings"][1]["value"]["value"] = false.into(),
    ];
    for edit in cases {
        let invalid = rewrite(&trace, edit);
        assert_eq!(
            crate::replay(&document, &invalid, None).unwrap_err().kind,
            DiagnosticKind::InvalidReplay
        );
    }
}

#[test]
fn rehashed_trace_changes_are_checked_semantically() {
    let document = prepare(LOCK).unwrap();
    let report = check(&document, "Weak", "BothWaiting", None).unwrap();
    let bytes = encode_trace(&report).unwrap();
    type Mutation = fn(&mut Json);
    let cases: [(Mutation, &str); 6] = [
        (
            |p| {
                p["witness"]["initial"][0]["value"]["value"][0][1]["value"]["name"] =
                    "Waiting".into()
            },
            "invalid initial state",
        ),
        (
            |p| p["witness"]["steps"][0]["arguments"][0]["value"]["value"]["name"] = "bob".into(),
            "invalid witness edge 1",
        ),
        (
            |p| p["witness"]["steps"][0]["destination"] = p["witness"]["initial"].clone(),
            "invalid witness edge 1",
        ),
        (
            |p| {
                p["witness"]["steps"].as_array_mut().unwrap().pop();
            },
            "witness endpoint",
        ),
        (
            |p| p["witness"]["steps"][0]["arguments"][0]["value"]["value"]["name"] = "carol".into(),
            "unknown atom",
        ),
        (
            |p| {
                let map = p["witness"]["initial"][0]["value"]["value"]
                    .as_array_mut()
                    .unwrap();
                map.insert(0, map[0].clone());
            },
            "duplicate or out-of-order map key",
        ),
    ];
    for (edit, message) in cases {
        let bytes = rewrite(&bytes, edit);
        let error = crate::replay(&document, &bytes, None).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
        assert!(
            error.message.contains(message),
            "expected {message:?}, got {error}"
        );
    }
}

#[test]
fn replay_budget_applies_before_decoding_unvisited_edges() {
    let document = prepare(LOCK).unwrap();
    let report = check(&document, "Weak", "BothWaiting", None).unwrap();
    let bytes = rewrite(&encode_trace(&report).unwrap(), |payload| {
        payload["witness"]["steps"][1]["action"] = "unknown".into();
    });
    let error = crate::replay(&document, &bytes, Some(0)).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Cutoff);
    let error = crate::replay(&document, &bytes, None).unwrap_err();
    assert!(error.message.contains("unknown action"));
    let bytes = rewrite(&bytes, |payload| {
        payload["witness"]["steps"][0]["destination"] = payload["witness"]["initial"].clone();
    });
    let error = crate::replay(&document, &bytes, None).unwrap_err();
    assert!(error.message.contains("invalid witness edge 1"));
}

#[test]
fn detects_unhashed_changes_unknown_fields_and_invalid_versions() {
    let document = prepare(LOCK).unwrap();
    let report = check(&document, "Weak", "BothWaiting", None).unwrap();
    let bytes = encode_trace(&report).unwrap();
    let mut envelope: Json = serde_json::from_slice(&bytes).unwrap();
    envelope["payload"]["property"] = "MutualExclusion".into();
    let error =
        crate::replay(&document, &serde_json::to_vec(&envelope).unwrap(), None).unwrap_err();
    assert!(error.message.contains("digest mismatch"));
    envelope["version"] = 3.into();
    let error =
        crate::replay(&document, &serde_json::to_vec(&envelope).unwrap(), None).unwrap_err();
    assert!(error.message.contains("unsupported trace version"));
    envelope["version"] = 1.into();
    envelope["unexpected"] = true.into();
    let error =
        crate::replay(&document, &serde_json::to_vec(&envelope).unwrap(), None).unwrap_err();
    assert!(error.message.contains("unknown field"));
}

#[test]
fn trace_encoding_stops_at_byte_limit() {
    let document = prepare(LOCK).unwrap();
    let mut report = check(&document, "Weak", "BothWaiting", None).unwrap();
    report.selection.model = "x".repeat(TRACE_BYTE_LIMIT);
    assert_eq!(
        encode_trace(&report).unwrap_err().kind,
        DiagnosticKind::Cutoff
    );
}

fn rewrite_temporal(bytes: &[u8], edit: impl FnOnce(&mut Json)) -> Vec<u8> {
    let mut envelope: Json = serde_json::from_slice(bytes).unwrap();
    edit(&mut envelope["payload"]);
    let trace: temporal::TemporalTrace =
        serde_json::from_value(envelope["payload"].clone()).unwrap();
    envelope["sha256"] = digest(&trace.payload()).unwrap().into();
    serde_json::to_vec(&envelope).unwrap()
}

#[test]
fn rehashed_temporal_trace_checks_grounding_prefix_closure_and_fairness() {
    let document = prepare(LOCK).unwrap();
    let report = check(&document, "Weak", "NoStarvation", None).unwrap();
    let bytes = encode_trace(&report).unwrap();
    assert_eq!(
        serde_json::from_slice::<Json>(&bytes).unwrap()["version"],
        2
    );
    assert_eq!(
        crate::replay(&document, &bytes, None).unwrap().lasso,
        report.lasso
    );
    type Mutation = fn(&mut Json);
    let cases: [Mutation; 5] = [
        |p| p["lasso"]["grounding"][0]["value"]["value"]["name"] = "unknown".into(),
        |p| p["lasso"]["trigger"] = 0.into(),
        |p| {
            let step_count = p["witness"]["steps"].as_array().unwrap().len();
            p["lasso"]["loop_start"] = step_count.into();
        },
        |p| p["scenario"] = "Strong".into(),
        |p| p["property"] = "MutualExclusion".into(),
    ];
    for edit in cases {
        let forged = rewrite_temporal(&bytes, edit);
        assert_eq!(
            crate::replay(&document, &forged, None).unwrap_err().kind,
            DiagnosticKind::InvalidReplay
        );
    }

    // A correctly rehashed finite envelope cannot request a temporal verdict.
    let mut envelope: Json = serde_json::from_slice(&bytes).unwrap();
    envelope["version"] = 1.into();
    envelope["payload"].as_object_mut().unwrap().remove("lasso");
    let trace: Trace = serde_json::from_value(envelope["payload"].clone()).unwrap();
    envelope["sha256"] = digest(&trace.payload()).unwrap().into();
    let forged = serde_json::to_vec(&envelope).unwrap();
    assert_eq!(
        crate::replay(&document, &forged, None).unwrap_err().kind,
        DiagnosticKind::InvalidReplay
    );
}

#[test]
fn explicit_temporal_stutter_must_preserve_state_and_have_no_arguments() {
    let document = prepare(
        "model M {
        var x: Bool init { x == false }
        temporal Live = always(true implies eventually(x))
        scenario S {} check Live in S
    }",
    )
    .unwrap();
    let report = check(&document, "S", "Live", None).unwrap();
    let trace = encode_trace(&report).unwrap();
    assert_eq!(
        report.witness.as_ref().unwrap().steps[0].action,
        crate::STUTTER_ACTION
    );
    assert!(crate::replay(&document, &trace, None).is_ok());
    for change in [
        (|p: &mut Json| p["witness"]["steps"][0]["destination"][0]["value"]["value"] = true.into())
            as fn(&mut Json),
        |p| {
            p["witness"]["steps"][0]["arguments"] = p["witness"]["steps"][0]["destination"].clone();
        },
    ] {
        let forged = rewrite_temporal(&trace, change);
        assert_eq!(
            crate::replay(&document, &forged, None).unwrap_err().kind,
            DiagnosticKind::InvalidReplay
        );
    }
}

#[test]
fn temporal_replay_counts_overlapping_relations_independently_of_the_edge_label() {
    let document = prepare(
        "model M {
        var x: Bool init { x == false }
        action a() where { x' != x }
        action b() where { x' != x }
        temporal Live = always(not x implies eventually(false))
        scenario S { assume strong_fair(a()) assume strong_fair(b()) }
        check Live in S
    }",
    )
    .unwrap();
    let report = check(&document, "S", "Live", None).unwrap();
    let bytes = encode_trace(&report).unwrap();
    let single_label = rewrite_temporal(&bytes, |payload| {
        for step in payload["witness"]["steps"].as_array_mut().unwrap() {
            if step["action"] == "b" {
                step["action"] = "a".into();
            }
        }
    });
    assert!(crate::replay(&document, &single_label, None).is_ok());
}

#[test]
fn temporal_records_reject_positional_arrays_even_with_the_original_digest() {
    let document = prepare(LOCK).unwrap();
    let report = check(&document, "Weak", "NoStarvation", None).unwrap();
    let bytes = encode_trace(&report).unwrap();
    let envelope: Json = serde_json::from_slice(&bytes).unwrap();
    for (pointer, fields) in [
        (
            "/payload/lasso",
            &["grounding", "trigger", "loop_start"][..],
        ),
        ("/payload/witness", &["initial", "steps"]),
        (
            "/payload/witness/steps/0",
            &["action", "arguments", "destination"],
        ),
        ("/payload/lasso/grounding/0", &["name", "value"]),
        ("/payload/lasso/grounding/0/value/value", &["sort", "name"]),
    ] {
        let mut forged = envelope.clone();
        let value = forged.pointer_mut(pointer).unwrap();
        *value = Json::Array(fields.iter().map(|field| value[*field].clone()).collect());
        let error =
            crate::replay(&document, &serde_json::to_vec(&forged).unwrap(), None).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
        assert!(
            error.message.contains("records must be JSON objects"),
            "{error}"
        );
    }
    let duplicated = String::from_utf8(bytes).unwrap().replacen(
        "\"loop_start\":",
        "\"loop_start\":0,\"loop_start\":",
        1,
    );
    let error = crate::replay(&document, duplicated.as_bytes(), None).unwrap_err();
    assert!(error.message.contains("duplicate field"), "{error}");
}

#[test]
fn replay_rejects_a_false_trigger_before_evaluating_its_response() {
    let document = prepare(
        "model M {
        const empty: Seq<Bool, 0>
        var x: Bool init { not x }
        action turnOn() when not x { x := true }
        temporal Live = always(x implies eventually(if x then false else head(empty)))
        scenario S { bind empty = [] }
        check Live in S
    }",
    )
    .unwrap();
    let report = check(&document, "S", "Live", None).unwrap();
    assert_eq!(report.lasso.as_ref().unwrap().trigger, 1);
    let bytes = encode_trace(&report).unwrap();
    let forged = rewrite_temporal(&bytes, |payload| payload["lasso"]["trigger"] = 0.into());
    let error = crate::replay(&document, &forged, None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
}

#[test]
fn a_finite_trace_has_no_fairness_explanation_and_preserves_its_cutoff() {
    use crate::{ReplayOptions, replay_with_fairness};

    let document = prepare(LOCK).unwrap();
    let report = check(&document, "Weak", "BothWaiting", None).unwrap();
    let trace = encode_trace(&report).unwrap();
    let options = |work| ReplayOptions {
        work_limit: Some(work),
        ..Default::default()
    };
    assert_eq!(
        replay_with_fairness(&document, &trace, &options(198)).unwrap_err(),
        crate::replay(&document, &trace, Some(198)).unwrap_err(),
    );
    let observed = replay_with_fairness(&document, &trace, &options(199)).unwrap();
    assert_eq!(observed.report.work, 199);
    assert!(observed.fairness.is_none());
}

#[test]
fn reported_rule_and_position_limits_do_not_hide_late_fairness_evidence() {
    use crate::{
        Atom, ReplayFairnessReason, ReplayOptions, STUTTER_ACTION, State, Step, Value,
        replay_with_fairness_transitions,
    };

    let source = format!(
        "model Long {{
            sig Node
            var at: Node
            init {{ at == start }}
            action chosen() where {{ at == start and at' == end }}
            action alternate() where {{ at == start and at' == end }}
            action reset() where {{ at == end and at' == start }}
            action skipped() where {{ at == start and at' == spare }}
            temporal Live = always(true implies eventually(false))
            scenario S {{
                scope Node = {{start, end, spare}}
                assume strong_fair(chosen())
                assume weak_fair(skipped())
                {}
            }}
            check Live in S
        }}",
        "assume strong_fair(chosen())
"
        .repeat(31)
    );
    let document = prepare(&source).unwrap();
    let mut report = check(&document, "S", "Live", None).unwrap();
    let state = |name: &str| -> State {
        vec![Binding {
            name: "at".to_owned(),
            value: Value::Atom(Atom {
                sort: "Node".to_owned(),
                name: name.to_owned(),
            }),
        }]
    };
    let step = |action: &str, to: &str| Step {
        action: action.to_owned(),
        arguments: vec![],
        destination: state(to),
    };
    let mut steps = vec![step(STUTTER_ACTION, "start"); 128];
    steps.extend([step("alternate", "end"), step("reset", "start")]);
    report.witness = Some(Witness {
        initial: state("start"),
        steps,
    });
    let lasso = report.lasso.as_mut().unwrap();
    lasso.trigger = 0;
    lasso.loop_start = 0;
    let bytes = encode_trace(&report).unwrap();
    let observed =
        replay_with_fairness_transitions(&document, &bytes, &ReplayOptions::default()).unwrap();
    assert_eq!(observed.disabling_edges.len(), 32);
    assert_eq!(observed.disabling_edges[1].count, 1);
    assert_eq!(observed.disabling_edges[1].sources, [128]);
    let observed = observed.replay;
    let explanation = observed.fairness.unwrap();
    assert_eq!(explanation.grounded_rules, 33);
    assert_eq!(explanation.rules.len(), 32);
    assert_eq!(explanation.loop_positions, 130);
    assert_eq!(explanation.shown_positions, 128);
    let satisfied_late = &explanation.rules[0];
    assert_eq!(satisfied_late.enabled_count, 129);
    assert_eq!(satisfied_late.satisfied_count, 1);
    assert_eq!(
        satisfied_late.reason,
        ReplayFairnessReason::SatisfyingStatePair
    );
    let disabled_late = &explanation.rules[1];
    assert_eq!(disabled_late.enabled_count, 129);
    assert_eq!(disabled_late.satisfied_count, 0);
    assert_eq!(
        disabled_late.reason,
        ReplayFairnessReason::WeakNotContinuouslyEnabled
    );
    for row in &explanation.rules {
        assert_eq!(row.positions.len(), 128);
        assert!(row.positions.iter().all(|p| p.enabled && !p.satisfies));
    }
    assert_eq!(
        observed.report.work,
        crate::replay(&document, &bytes, None).unwrap().work
    );

    let invalid = rewrite_temporal(&bytes, |payload| {
        payload["witness"]["steps"][129]["action"] = "alternate".into();
    });
    assert_eq!(
        replay_with_fairness_transitions(&document, &invalid, &ReplayOptions::default())
            .unwrap_err(),
        crate::replay(&document, &invalid, None).unwrap_err()
    );

    let witness = report.witness.as_mut().unwrap();
    witness.steps = vec![
        step("alternate", "end"),
        step("reset", "start"),
        step("alternate", "end"),
    ];
    report.lasso.as_mut().unwrap().loop_start = 1;
    let closing = replay_with_fairness_transitions(
        &document,
        &encode_trace(&report).unwrap(),
        &ReplayOptions::default(),
    )
    .unwrap();
    assert_eq!(closing.disabling_edges[1].count, 1);
    assert_eq!(closing.disabling_edges[1].sources, [2]);

    report.witness.as_mut().unwrap().steps = (0..129)
        .flat_map(|_| [step("alternate", "end"), step("reset", "start")])
        .collect();
    report.lasso.as_mut().unwrap().loop_start = 0;
    let bytes = encode_trace(&report).unwrap();
    let capped =
        replay_with_fairness_transitions(&document, &bytes, &ReplayOptions::default()).unwrap();
    assert_eq!(capped.disabling_edges[1].count, 129);
    assert_eq!(
        capped.disabling_edges[1].sources,
        (0..256).step_by(2).collect::<Vec<_>>(),
    );
    assert_eq!(
        capped.replay.report.work,
        crate::replay(&document, &bytes, None).unwrap().work
    );
}

#[test]
fn guard_diagnostics_explain_only_validated_disabling_edges() {
    use crate::{GuardEvidence, ReplayOptions, State, Step, Value, replay_with_fairness_guards};

    let source = "model Guard {
        const empty: Seq<Bool,0>
        var enabled: Bool
        var flag: Bool
        init { enabled and not flag }
        action drain() when enabled { enabled := false }
        action reset() when not enabled { enabled := true }
        action guarded(want: Bool) when true and
            ((enabled == want) and (if enabled == want then true else head(empty))) {
            flag := not flag
        }
        action possiblyUnchanged() when true { flag := enabled and not flag }
        action related() where { enabled and not enabled' and flag' == flag }
        temporal Live = always(true implies eventually(false))
        scenario S {
            bind empty = []
            assume weak_fair(guarded(true))
            assume weak_fair(guarded(false))
            assume weak_fair(possiblyUnchanged())
            assume weak_fair(related())
        }
        check Live in S
    }";
    let document = prepare(source).unwrap();
    let mut report = check(&document, "S", "Live", None).unwrap();
    let state = |enabled| -> State {
        vec![
            Binding {
                name: "enabled".to_owned(),
                value: Value::Bool(enabled),
            },
            Binding {
                name: "flag".to_owned(),
                value: Value::Bool(false),
            },
        ]
    };
    report.witness = Some(Witness {
        initial: state(true),
        steps: vec![
            Step {
                action: "drain".to_owned(),
                arguments: vec![],
                destination: state(false),
            },
            Step {
                action: "reset".to_owned(),
                arguments: vec![],
                destination: state(true),
            },
        ],
    });
    let lasso = report.lasso.as_mut().unwrap();
    lasso.trigger = 0;
    lasso.loop_start = 0;
    let trace = encode_trace(&report).unwrap();

    let options = ReplayOptions::default();
    let ordinary = crate::replay(&document, &trace, None).unwrap();
    let detailed = replay_with_fairness_guards(&document, &trace, &options, 10_000).unwrap();
    assert_eq!(detailed.transitions.replay.report.work, ordinary.work);
    assert_eq!(detailed.transitions.replay.report.witness, ordinary.witness);
    let guards = detailed.guards;
    assert!(!guards.exhausted);
    assert_eq!(guards.unstarted, 0);
    for (rule, edge) in guards.edges[..2].iter().enumerate() {
        let GuardEvidence::FalseGuard { span, excerpt } = &edge.evidence else {
            panic!("expected a false guard: {edge:?}");
        };
        assert_eq!(excerpt.as_deref(), Some("(enabled == want)"));
        assert_eq!(&source[span.clone().unwrap()], "(enabled == want)");
        assert_eq!(edge.rule, rule);
        assert_eq!(edge.source, rule);
    }
    assert_eq!(guards.edges[2].evidence, GuardEvidence::UnchangedUpdate);
    assert_eq!(
        guards.edges[3].evidence,
        GuardEvidence::RelationWithoutChangingSuccessor
    );

    let exhausted = replay_with_fairness_guards(&document, &trace, &options, 0).unwrap();
    assert_eq!(exhausted.transitions.replay.report.work, ordinary.work);
    assert!(exhausted.guards.exhausted);
    assert_eq!(exhausted.guards.unstarted, 3);
    assert_eq!(exhausted.guards.edges[0].evidence, GuardEvidence::Cutoff);

    let during_localization = (0..guards.work)
        .map(|work| replay_with_fairness_guards(&document, &trace, &options, work).unwrap().guards)
        .find(|partial| {
            partial.exhausted && partial.unstarted == 3
                && matches!(
                    &partial.edges[0].evidence,
                    GuardEvidence::FalseGuard { excerpt: Some(text), .. } if text.contains("head(empty)")
                )
        });
    assert!(
        during_localization.is_some(),
        "whole guard must survive a localization cutoff"
    );

    let invalid = rewrite_temporal(&trace, |payload| {
        payload["witness"]["steps"][1]["action"] = "drain".into();
    });
    assert_eq!(
        replay_with_fairness_guards(&document, &invalid, &options, 10_000).unwrap_err(),
        crate::replay(&document, &invalid, None).unwrap_err(),
    );
}

#[test]
fn supplied_baseline_separates_envelope_identity_and_semantic_replay() {
    use crate::{
        ContrastOptions, ContrastStage, ContrastStatus, assess_fairness_contrast_with_options,
    };

    let source = LOCK.replace(
        "check NoStarvation in Weak",
        "temporal OtherProgress = always(true implies eventually(false))\n  check OtherProgress in Weak\n  check NoStarvation in Weak",
    );
    assert_ne!(source, LOCK);
    let document = prepare(&source).unwrap();
    let trace_for =
        |property| encode_trace(&check(&document, "Weak", property, None).unwrap()).unwrap();
    let bytes = trace_for("NoStarvation");
    let malformed = rewrite_temporal(&bytes, |payload| {
        payload["lasso"]["loop_start"] = u32::MAX.into();
    });
    let bad_checksum = {
        let mut envelope: Json = serde_json::from_slice(&bytes).unwrap();
        envelope["sha256"] = "0".repeat(64).into();
        serde_json::to_vec(&envelope).unwrap()
    };
    let contrast = |bytes: &[u8], work_limit| {
        assess_fairness_contrast_with_options(
            &document,
            "NoStarvation",
            "Weak",
            "Strong",
            &ContrastOptions {
                baseline_trace: Some(bytes),
                work_limit,
                ..Default::default()
            },
        )
    };
    for invalid in [
        malformed,
        bad_checksum,
        trace_for("BothWaiting"),
        trace_for("OtherProgress"),
        vec![b' '; TRACE_BYTE_LIMIT + 1],
    ] {
        assert_eq!(
            contrast(&invalid, Some(0)).unwrap_err().kind,
            DiagnosticKind::InvalidReplay
        );
    }

    let impossible = rewrite_temporal(&bytes, |payload| {
        payload["witness"]["steps"][0]["action"] = "missingAction".into();
    });
    assert_eq!(
        contrast(&impossible, Some(0)).unwrap().status,
        ContrastStatus::Cutoff(None)
    );
    let report = contrast(&impossible, None).unwrap();
    assert!(matches!(
        report.status, ContrastStatus::Error(error) if error.kind == DiagnosticKind::InvalidReplay
    ));
    assert_eq!(report.stages.len(), 1);
    assert_eq!(report.stages[0].stage, ContrastStage::BaselineReplay);
    assert!(report.baseline.trace.is_none());
    assert!(report.baseline.assumptions.is_none());
    assert!(report.assessment.is_none());
    assert!(report.alternative.check.is_none());
}
