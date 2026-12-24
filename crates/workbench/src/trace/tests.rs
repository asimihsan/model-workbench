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
