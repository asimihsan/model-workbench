#![cfg(feature = "shared-safety-study")]

use model_workbench::wire::{Session, execute_json};
use model_workbench_protocol::{
    check::v2::{StudyBatchReport, StudyRowOutcome},
    wire::WireReply,
};
use proptest::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const MODEL: &str = include_str!("../../../examples/durable-inbox/durable_inbox.model");

fn compare(scenario: &str, limit: u64, solver: Option<&str>) -> Vec<(u64, String)> {
    // One identity retains the crash/retry defect and keeps the generated
    // boundary tests fast. The WASM fixtures exercise the full two-ID model.
    let source = MODEL.replace("First, Second", "First");
    let mut request = json!({
        "operation":"study_safety_batch","source":source,"share_safety":true,
        "filters":{"scenarios":[scenario],"properties":["Defined","AtMostOnce"]},
        "work_limit":limit.to_string()
    });
    if let Some(mode) = solver {
        request["solver"] = json!(mode);
    }
    let mut session = Session::default();
    let bytes = session.execute_json(&request.to_string());
    let reply: Value = serde_json::from_str(&bytes).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(
        session.presentation_sha256().unwrap(),
        Sha256::digest(bytes.as_bytes())
            .iter()
            .fold(String::new(), |mut out, b| {
                use std::fmt::Write;
                write!(out, "{b:02x}").unwrap();
                out
            })
    );
    let WireReply::Success { report: typed, .. } =
        serde_json::from_str::<WireReply<StudyBatchReport<'_>>>(&bytes).unwrap()
    else {
        panic!("expected the typed shared batch report: {bytes}");
    };
    let report = &reply["report"];
    assert_eq!(serde_json::to_value(&typed).unwrap(), *report);
    assert_eq!(typed.shared_groups.0, 1);
    let mut work = Vec::new();
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for ((row, typed_row), property) in rows.iter().zip(typed.rows).zip(["AtMostOnce", "Defined"]) {
        let check = json!({"operation":"check_verified","source":source,"scenario":scenario,
            "property":property,"solver":solver.unwrap_or("exhaustive"),"options":{"work_limit":limit.to_string()}});
        let independent: Value = serde_json::from_str(&execute_json(&check.to_string())).unwrap();
        assert_eq!(independent["ok"], true, "{independent}");
        assert_eq!(row["query"]["property"], property);
        assert_eq!(row["check"]["result"], independent["report"]["result"]);
        assert_eq!(row["trace"]["artifact"], independent["report"]["trace"]);
        let Some(StudyRowOutcome::Checked {
            result,
            instance_artifact,
            trace,
        }) = typed_row.into_outcome()
        else {
            panic!("expected a projected check result: {row}");
        };
        assert!(instance_artifact.is_none());
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            independent["report"]["result"]
        );
        assert_eq!(json!(trace), independent["report"]["trace"]);
        work.push((
            row["check"]["result"]["evidence"]["stats"]["work"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap(),
            row["check"]["result"]["verdict"]
                .as_str()
                .unwrap()
                .to_owned(),
        ));
    }
    work
}

#[test]
fn automatic_group_matches_each_separate_check_at_completion_boundaries() {
    for scenario in ["Safe", "Forgotten"] {
        for (index, (used, verdict)) in compare(scenario, 5_000_000, Some("auto"))
            .into_iter()
            .enumerate()
        {
            assert_eq!(
                verdict,
                if scenario == "Forgotten" && index == 0 {
                    "violation"
                } else {
                    "holds"
                }
            );
            assert_eq!(compare(scenario, used - 1, Some("auto"))[index].1, "cutoff");
            assert_eq!(compare(scenario, used, Some("auto"))[index].1, verdict);
        }
        assert_eq!(
            compare(scenario, 5_000_000, None),
            compare(scenario, 5_000_000, Some("exhaustive"))
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]
    #[test]
    fn group_preserves_each_cutoff(limit in 0..50_000u64, safe in any::<bool>(), auto in any::<bool>()){
        compare(if safe {"Safe"} else {"Forgotten"},limit,Some(if auto {"auto"} else {"exhaustive"}));
    }
}

#[test]
fn projected_witness_and_configuration_keep_the_original_text() {
    let source = MODEL.replace("First, Second", "First");
    let batch = json!({"operation":"study_safety_batch","source":source,"share_safety":true,
        "include_instances":true,"filters":{"scenarios":["Forgotten"],"properties":["AtMostOnce"]},
        "solver":"exhaustive","work_limit":"5000000"});
    let individual = json!({"operation":"check_verified","source":source,"scenario":"Forgotten",
        "property":"AtMostOnce","solver":"exhaustive","options":{"work_limit":"5000000"}});
    let raw = execute_json(&batch.to_string());
    let WireReply::Success { report, .. } =
        serde_json::from_str::<WireReply<StudyBatchReport<'_>>>(&raw).unwrap()
    else {
        panic!("expected a grouped checked result: {raw}");
    };
    let row = report.rows.into_iter().next().unwrap();
    let Some(StudyRowOutcome::Checked {
        trace: Some(trace),
        instance_artifact: Some(instance),
        ..
    }) = row.into_outcome()
    else {
        panic!("expected both exact artifacts: {raw}");
    };
    let individual: Value = serde_json::from_str(&execute_json(&individual.to_string())).unwrap();
    assert_eq!(individual["report"]["trace"], trace);
    assert_eq!(individual["report"]["instance_artifact"], instance);
}

#[test]
fn unsupported_selection_never_silently_falls_back() {
    for (solver, property) in [("owned", "AtMostOnce"), ("auto", "RecoveredBoth")] {
        let request = json!({"operation":"study_safety_batch","source":MODEL,"solver":solver,
            "filters":{"scenarios":["Safe"],"properties":[property]},"share_safety":true});
        let reply: Value = serde_json::from_str(&execute_json(&request.to_string())).unwrap();
        assert_eq!(reply["ok"], false, "{reply}");
        assert_eq!(reply["error"]["kind"], "input");
        assert!(reply.get("report").is_none());
    }
}

#[test]
fn shared_output_overflow_is_distinct_from_exhausted_work() {
    let names = (0..5).map(|i| format!("Miss{i}")).collect::<Vec<_>>();
    let mut source = format!(
        "model Counter {{ var x: Seq<Bool, 8> init {{ x == [] }} action {}() when length(x) < 8 {{ x := append(x, true) }}\n",
        "a".repeat(120_000)
    );
    for name in &names {
        source.push_str(&format!("invariant {name} = not (length(x) == 8)\n"));
    }
    source.push_str("scenario S {}\n");
    for name in &names {
        source.push_str(&format!("check {name} in S\n"));
    }
    source.push('}');
    let mut session = Session::default();
    let mut run = |limit: &str| {
        let request = json!({"operation":"study_safety_batch","source":source,"solver":"auto",
            "include_instances":true,"filters":{"scenarios":["S"],"properties":names},
            "share_safety":true,"work_limit":limit});
        serde_json::from_str::<Value>(&session.execute_json(&request.to_string())).unwrap()
    };
    let incomplete = run("0");
    assert_eq!(incomplete["ok"], true);
    let rows = incomplete["report"]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    assert!(
        rows.iter()
            .all(|row| row["check"]["result"]["verdict"] == "cutoff")
    );
    let overflow = run("50000");
    assert_eq!(overflow["ok"], false);
    assert_eq!(overflow["error"]["kind"], "cutoff");
    assert_eq!(overflow["error"]["limit"], "output_bytes");
    assert!(overflow.get("report").is_none());
    assert!(session.presentation_sha256().is_none());
}
