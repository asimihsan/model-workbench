use std::{fs, process::Command};

use serde_json::{Value, json};

const SOURCE: &str = include_str!("../../../examples/fair-lock/coverage-controls.model");
const MANIFEST: &str = include_str!("../../../examples/fair-lock/entity-coverage.json");

fn run(manifest: &Value, limit: Option<&str>, exit: i32) -> Value {
    run_source(SOURCE, manifest, limit, exit)
}

fn run_source(source: &str, manifest: &Value, limit: Option<&str>, exit: i32) -> Value {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("fair-lock.model");
    let manifest_file = root.path().join("entity-coverage.json");
    fs::write(&model, source).unwrap();
    fs::write(&manifest_file, serde_json::to_vec(manifest).unwrap()).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
    command.arg("quality").arg(model).arg(manifest_file);
    if let Some(limit) = limit {
        command.args(["--work-limit", limit]);
    }
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(exit), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn fixed_entity_projection_detects_a_same_count_duplicate() {
    let manifest = serde_json::from_str(MANIFEST).unwrap();
    let report = run(&manifest, None, 1);
    assert_eq!(report["status"], "complete");
    for (i, (property, judgement, reason, projection)) in [
        ("NoStarvation", "met", Value::Null, "matches"),
        (
            "AliceTwice",
            "unmet",
            json!("entity_projection_mismatch"),
            "mismatch",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let row = &report["probes"][i];
        assert_eq!(row["status"], "complete");
        assert_eq!(row["judgement"], judgement);
        assert_eq!(row["reason"], reason);
        let evidence = &row["evidence"];
        assert_eq!(evidence["selection"]["property"], property);
        assert_eq!(evidence["selection"]["scenario"], "Strong");
        assert_eq!(evidence["result"]["verdict"], "holds");
        let observed = &evidence["entity_projection"];
        assert_eq!(observed["finding"], projection);
        let missing = if i == 0 { json!([]) } else { json!(["bob"]) };
        for side in ["trigger", "response"] {
            assert_eq!(observed[side]["missing_entities"], missing);
        }
        assert_eq!(evidence["trigger_coverage"]["responses"][0]["pending"], "2");
        assert_eq!(
            evidence["trigger_coverage"]["responses"][0]["pending_seeds"],
            "6"
        );
    }
}

#[test]
fn entity_checks_keep_unsupported_cutoff_and_failed_properties_distinct() {
    let mut manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["probes"].as_array_mut().unwrap().truncate(1);
    let holding = run(&manifest, None, 0);
    assert_eq!(holding["probes"][0]["judgement"], "met");
    let cutoff = run(&manifest, Some("0"), 3);
    assert_eq!(cutoff["probes"][0]["judgement"], "unresolved");
    assert_eq!(cutoff["probes"][0]["reason"], "unstarted");
    let cutoff = run(&manifest, Some("1"), 3);
    assert_eq!(cutoff["probes"][0]["judgement"], "unresolved");
    assert_eq!(cutoff["probes"][0]["reason"], "cutoff");

    manifest["probes"][0]["scenario"] = json!("BobBlocked");
    let fault = run(&manifest, None, 1);
    assert_eq!(fault["probes"][0]["reason"], "violation");
    assert_eq!(
        fault["probes"][0]["evidence"]["entity_projection"]["finding"],
        "matches"
    );
    manifest["probes"][0]["property"] = json!("AliceTwice");
    let missed = run(&manifest, None, 1);
    assert_eq!(missed["probes"][0]["reason"], "entity_projection_mismatch");
    assert_eq!(
        missed["probes"][0]["evidence"]["trigger_coverage"]["responses"][0]["pending"],
        "2"
    );
    assert_eq!(
        missed["probes"][0]["evidence"]["trigger_coverage"]["responses"][0]["pending_seeds"],
        "4"
    );
    manifest["probes"][0]["scenario"] = json!("Strong");
    manifest["probes"][0]["property"] = json!("AliceOnly");
    let unsupported = run(&manifest, None, 2);
    assert_eq!(unsupported["probes"][0]["judgement"], "unresolved");
    assert_eq!(unsupported["probes"][0]["reason"], "unsupported_projection");
    assert_eq!(
        unsupported["probes"][0]["diagnostic"]["kind"],
        "unsupported"
    );

    manifest["probes"][0]["property"] = json!("NoStarvation");
    manifest["probes"][0]["expect"]["projection"]["entities"] = json!(["alice", "alice"]);
    let incorrect = run(&manifest, None, 2);
    assert_eq!(incorrect["probes"][0]["judgement"], "unresolved");
    assert_eq!(incorrect["probes"][0]["diagnostic"]["kind"], "input");
}

#[test]
fn projection_names_the_side_that_omits_a_client() {
    let mut manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["probes"].as_array_mut().unwrap().truncate(1);
    manifest["probes"][0]["property"] = json!("OnlyOneSide");
    let prefix = SOURCE.trim_end().strip_suffix('}').unwrap();
    for (trigger, response, absent_trigger, absent_response) in [
        ("alice", "c", json!(["bob"]), json!([])),
        ("c", "alice", json!([]), json!(["bob"])),
    ] {
        let source = format!(
            "{prefix}
             temporal OnlyOneSide = all c in Client:
               always((phase[{trigger}] == Waiting) implies eventually(phase[{response}] == Critical))
             check OnlyOneSide in Strong
             }}"
        );
        let report = run_source(&source, &manifest, None, 1);
        let evidence = &report["probes"][0]["evidence"]["entity_projection"];
        assert_eq!(evidence["trigger"]["missing_entities"], absent_trigger);
        assert_eq!(evidence["response"]["missing_entities"], absent_response);
    }
}

#[test]
fn malformed_typed_values_are_input_errors_but_in_domain_mismatches_are_unmet() {
    let mut manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["probes"].as_array_mut().unwrap().truncate(1);
    for bad in [
        json!({"kind": "atom", "value": {"sort": "Phase", "name": "Wating"}}),
        json!({"kind": "atom", "value": {"sort": "Client", "name": "alice"}}),
        json!({"kind": "bool", "value": true}),
    ] {
        manifest["probes"][0]["expect"]["projection"]["pending"] = bad;
        let report = run(&manifest, None, 2);
        let row = &report["probes"][0];
        assert_eq!(row["judgement"], "unresolved");
        assert_eq!(row["diagnostic"]["kind"], "input");
        assert_eq!(report["work"], "0");
    }
    manifest["probes"][0]["expect"]["projection"]["pending"] =
        json!({"kind": "atom", "value": {"sort": "Phase", "name": "Idle"}});
    let report = run(&manifest, None, 1);
    let row = &report["probes"][0];
    assert_eq!(row["reason"], "entity_projection_mismatch");
    assert_eq!(
        row["evidence"]["entity_projection"]["trigger"]["missing_entities"],
        json!(["alice", "bob"])
    );
}

#[test]
fn constant_keys_do_not_count_as_entity_bindings_in_a_singleton_domain() {
    let source = r#"
model SingleClient {
  sig Client
  enum Phase { Waiting, Critical }
  var phase: TotalMap<Client, Phase>

  init { all c in Client: phase[c] == Waiting }
  action acquire(c: Client) when phase[c] == Waiting {
    phase := put(phase, c, Critical)
  }

  temporal NoStarvation = all c in Client:
    always((phase[c] == Waiting) implies eventually(phase[c] == Critical))
  temporal AliceTwice = all c in Client:
    always((phase[alice] == Waiting) implies eventually(phase[alice] == Critical))

  scenario Strong {
    scope Client = {alice}
    assume all c in Client: weak_fair(acquire(c))
  }
  check NoStarvation in Strong expect holds
  check AliceTwice in Strong expect holds
}
"#;
    let mut manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    for probe in manifest["probes"].as_array_mut().unwrap() {
        probe["expect"]["projection"]["entities"] = json!(["alice"]);
    }

    let report = run_source(source, &manifest, None, 1);
    for (row, judgement, projection) in [
        (&report["probes"][0], "met", "matches"),
        (&report["probes"][1], "unmet", "mismatch"),
    ] {
        assert_eq!(row["judgement"], judgement);
        let evidence = &row["evidence"];
        assert_eq!(evidence["result"]["verdict"], "holds");
        assert_eq!(evidence["trigger_coverage"]["responses"][0]["pending"], "1");
        let observed = &evidence["entity_projection"];
        assert_eq!(observed["finding"], projection);
        for side in ["trigger", "response"] {
            assert_eq!(observed[side]["missing_entities"], json!([]));
        }
    }
}
