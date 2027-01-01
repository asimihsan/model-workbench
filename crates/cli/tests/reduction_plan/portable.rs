// SPDX-License-Identifier: MPL-2.0
use model_workbench_protocol::reduced_safety::portable::Run;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, process::Command};

pub(super) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn portable_checks_match_each_cli_report_and_return_exact_replay_bytes() {
    let source = super::MODEL;
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("peers.model");
    fs::write(&model, source).unwrap();
    let schema: Value = serde_json::from_str(include_str!(
        "../../../../schemas/portable-reduced-safety-v1.json"
    ))
    .unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let mut session = model_workbench::wire::Session::default();
    for (property, limit, expected) in [
        ("Reflexive", "0", "cutoff"),
        ("Reflexive", "50000", "holds"),
        ("NeverA", "50000", "violation"),
    ] {
        for use_class in [true, false] {
            let trace = dir
                .path()
                .join(format!("{property}-{limit}-{use_class}.json"));
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
            cmd.arg("check")
                .arg(&model)
                .args([
                    "--scenario",
                    "Fixed",
                    "--property",
                    property,
                    "--work-limit",
                    limit,
                    "--reduce-safety",
                    "--json",
                    "--trace",
                ])
                .arg(&trace);
            let mut classes = vec![];
            if use_class {
                cmd.args(["--symmetry-class", "Peer=B,C"]);
                classes.push(json!({"sort":"Peer","members":["B","C"]}));
            }
            let output = cmd.output().unwrap();
            let native: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(
                native["check"]["result"]["verdict"]["kind"], expected,
                "{native}"
            );
            let request = json!({"operation":"check_reduced_safety","source":source,"request":{"scenario":"Fixed","property":property,"work_limit":limit,"classes":classes}});
            let raw = session.execute_json(&request.to_string());
            let reply: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(raw, reply.to_string());
            assert_eq!(session.presentation_sha256(), Some(digest(raw.as_bytes())));
            let envelope = &reply["report"];
            validator.validate(envelope).unwrap();
            let run = Run::read(envelope, digest).unwrap();
            assert_eq!(envelope["report"], native);
            if expected == "violation" {
                for field in ["scenario", "property"] {
                    let mut swapped = envelope.clone();
                    swapped["report"]["request"][field] = json!("Different");
                    assert!(Run::read(&swapped, digest).is_none());
                }
                let mut wrong = envelope.clone();
                wrong["report"]["trace"]["sha256"] = json!(digest(b"not JSON"));
                wrong["trace"] = json!("not JSON");
                assert!(Run::read(&wrong, digest).is_none());
                let bytes = fs::read(&trace).unwrap();
                assert_eq!(run.trace.unwrap().as_bytes(), bytes);
                model_workbench::replay(
                    &model_workbench::prepare(source).unwrap(),
                    &bytes,
                    Some(50000),
                )
                .unwrap();
            } else {
                assert!(!trace.exists() && run.trace.is_none());
            }
            let mut corrupt = envelope.clone();
            corrupt["trace"] = json!("altered");
            assert!(Run::read(&corrupt, digest).is_none());
            corrupt["trace"] = Value::Null;
            if expected == "violation" {
                assert!(Run::read(&corrupt, digest).is_none());
            }
            let mut malformed = request.clone();
            malformed["request"]["classes"] = json!([["Peer", ["B", "C"]]]);
            let rejected: Value =
                serde_json::from_str(&session.execute_json(&malformed.to_string())).unwrap();
            assert_eq!(rejected["ok"], false);
            assert!(session.presentation_sha256().is_none());
        }
    }
}

#[test]
fn portable_outbox_never_publishes_a_partial_replay() {
    let source = include_str!("../../../../examples/transactional-outbox/inductive_outbox.model");
    let check = |limit: &str, cap: Option<&str>| {
        let mut request = json!({"operation":"check_reduced_safety","source":source,"request":{
            "scenario":"Speculative","property":"DurablePublication","work_limit":limit,"classes":[]}});
        if let Some(cap) = cap {
            request["request"]["analysis_work_limit"] = json!(cap);
        }
        let reply: Value =
            serde_json::from_str(&model_workbench::wire::execute_json(&request.to_string()))
                .unwrap();
        let run = &reply["report"];
        assert!(Run::read(run, digest).is_some(), "{reply}");
        run.clone()
    };
    let complete = check("10000", None);
    let full = &complete["report"]["check"]["result"];
    assert_eq!(
        full["verdict"],
        json!({"kind":"violation","replayed_steps":"2"})
    );
    let used = full["work"]["used"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    for (stopped, phase) in [
        (check(&(used - 1).to_string(), None), "replay"),
        (check("10000", Some("0")), "dependency_analysis"),
    ] {
        assert_eq!(
            stopped["report"]["check"]["result"]["verdict"],
            json!({"kind":"cutoff","reason":phase})
        );
        assert!(stopped["trace"].is_null());
        assert_eq!(stopped["report"]["trace"]["status"], "unavailable");
    }
    let mut forged = complete;
    forged["report"]["check"]["result"]["verdict"]["replayed_steps"] = json!("1");
    assert!(Run::read(&forged, digest).is_none());
}
