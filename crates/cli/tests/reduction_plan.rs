#![cfg(feature = "behavioral-reduction-study")]

use std::{fs, path::Path, process::Command};

use model_workbench_protocol::reduction_plan::{Report, schema};
use serde_json::Value;

const MODEL: &str = r"
model Peers {
  enum Peer { A, B, C }
  const active: Bool
  fact Active = active
  var peer: Peer
  var scratch: Bool
  init { not scratch }
  action take(p: Peer) when active {
    peer := p
    scratch := not scratch
  }
  invariant Reflexive = peer == peer
  invariant NeverA = peer != A
  predicate Marked = scratch
  scenario Fixed { bind active = true }
  scenario Impossible { bind active = false }
  scenario Free {}
  check Reflexive in Fixed expect holds
  check NeverA in Fixed expect violation
  check Reflexive in Impossible
  check Reflexive in Free
  find reachable Marked in Fixed expect found
}
";

fn inspect(model: &Path, scenario: &str, property: &str, extra: &[&str]) -> (i32, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("inspect-property")
        .arg(model)
        .args([
            "--scenario",
            scenario,
            "--property",
            property,
            "--explain-search",
            "--json",
        ])
        .args(extra)
        .output()
        .unwrap();
    let report = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"));
    let schema = serde_json::to_value(schema()).unwrap();
    jsonschema::draft202012::new(&schema)
        .unwrap()
        .validate(&report)
        .unwrap();
    Report::decode(&output.stdout).unwrap();
    let request = serde_json::json!({
        "operation":"inspect_reduction",
        "source":fs::read_to_string(model).unwrap(),
        "request":report["request"],
    });
    let mut session = model_workbench::wire::Session::default();
    let reply = session.execute_json(&request.to_string());
    let response: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(response["report"], report, "{reply}");
    assert_eq!(reply, response.to_string());
    assert_eq!(
        session.presentation_sha256(),
        Some(portable::digest(reply.as_bytes()))
    );
    assert!(session.execute_json("{}").contains(r#""ok":false"#));
    assert!(session.presentation_sha256().is_none());
    (output.status.code().unwrap(), report)
}

#[test]
fn inspection_keeps_admission_distinct_from_search_and_covers_exact_limits() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("peers.model");
    fs::write(&model, MODEL).unwrap();
    for classes in [&[][..], &["--symmetry-class", "Peer=B,C"]] {
        let (status, report) = inspect(&model, "Fixed", "Reflexive", classes);
        assert_eq!(status, 0);
        assert_eq!(report["decision"]["status"], "ready");
        assert_eq!(
            report["decision"]["required_state"],
            serde_json::json!(["peer"])
        );
        assert_eq!(
            report["decision"]["omitted_state"],
            serde_json::json!(["scratch"])
        );
        assert!(report["decision"].get("verdict").is_none());

        assert!(report["request"].get("analysis_work_limit").is_none());
        let (status, mut explicit) = inspect(
            &model,
            "Fixed",
            "Reflexive",
            &[classes, &["--analysis-work-limit", "131072"]].concat(),
        );
        assert_eq!(status, 0);
        assert_eq!(explicit["decision"], report["decision"]);
        assert_eq!(explicit["work"], report["work"]);
        assert_eq!(explicit["request"]["analysis_work_limit"], "131072");
        explicit["request"]["analysis_work_limit"] = serde_json::json!("0");
        assert!(Report::decode(&serde_json::to_vec(&explicit).unwrap()).is_err());

        let (status, short) = inspect(
            &model,
            "Fixed",
            "Reflexive",
            &[classes, &["--analysis-work-limit", "0"]].concat(),
        );
        assert_eq!(status, 3);
        assert_eq!(
            short["decision"],
            serde_json::json!({"status":"cutoff","phase":"dependency_analysis"})
        );
        let mut wrong_cap = short.clone();
        wrong_cap["request"]["analysis_work_limit"] = serde_json::json!("65536");
        assert!(Report::decode(&serde_json::to_vec(&wrong_cap).unwrap()).is_err());
        wrong_cap["request"]["analysis_work_limit"] = short["work"].clone();
        assert!(Report::decode(&serde_json::to_vec(&wrong_cap).unwrap()).is_err());
        let (status, tie) = inspect(
            &model,
            "Fixed",
            "Reflexive",
            &[
                classes,
                &[
                    "--analysis-work-limit",
                    "0",
                    "--work-limit",
                    short["work"].as_str().unwrap(),
                ],
            ]
            .concat(),
        );
        assert_eq!(status, 3);
        assert_eq!(
            tie["decision"],
            serde_json::json!({"status":"cutoff","phase":"planning"})
        );

        let work: u64 = report["work"].as_str().unwrap().parse().unwrap();
        let exact = work.to_string();
        let one_below = (work - 1).to_string();
        let (status, exact_report) = inspect(
            &model,
            "Fixed",
            "Reflexive",
            &[classes, &["--work-limit", &exact]].concat(),
        );
        assert_eq!(status, 0);
        assert_eq!(exact_report["work"], report["work"]);

        let (status, cutoff) = inspect(
            &model,
            "Fixed",
            "Reflexive",
            &[classes, &["--work-limit", &one_below]].concat(),
        );
        assert_eq!(status, 3);
        assert_eq!(
            cutoff["decision"],
            serde_json::json!({"status":"cutoff","phase":"planning"})
        );
    }

    fs::write(
        &model,
        MODEL.replace("init { not scratch }", "init { false }"),
    )
    .unwrap();
    let (_, plan) = inspect(&model, "Fixed", "Reflexive", &[]);
    assert_eq!(plan["decision"]["status"], "ready");
    let checked = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&model)
        .args([
            "--scenario",
            "Fixed",
            "--property",
            "Reflexive",
            "--reduce-safety",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(checked.status.code(), Some(2), "{checked:?}");
    let report: Value = serde_json::from_slice(&checked.stdout).unwrap();
    assert_eq!(report["check"]["diagnostic"]["kind"], "no_initial_state");
}

#[test]
fn explains_declined_symmetry_unbound_constants_and_inadmissible_configurations() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("peers.model");
    fs::write(&model, MODEL).unwrap();
    for classes in [&[][..], &["--symmetry-class", "Peer=B,C"]] {
        for (scenario, property, reason) in [
            ("Free", "Reflexive", "fixed_configuration"),
            ("Fixed", "Marked", "query_kind"),
        ] {
            let (status, report) = inspect(&model, scenario, property, classes);
            assert_eq!(status, 2);
            assert_eq!(report["decision"]["status"], "declined");
            assert_eq!(report["decision"]["reason"], reason);
        }
        let (status, report) = inspect(&model, "Impossible", "Reflexive", classes);
        assert_eq!(status, 2);
        assert_eq!(report["decision"]["status"], "no_admissible_configuration");
    }
    let (status, cutoff) = inspect(&model, "Free", "Reflexive", &["--work-limit", "0"]);
    assert_eq!(status, 3);
    assert_eq!(
        cutoff["decision"],
        serde_json::json!({"status":"cutoff","phase":"planning"})
    );
    let (status, fixed_late) = inspect(&model, "Free", "Reflexive", &[]);
    assert_eq!(status, 2);
    assert_ne!(fixed_late["work"], "0");

    let (status, report) = inspect(&model, "Fixed", "NeverA", &["--symmetry-class", "Peer=A,B"]);
    assert_eq!(status, 2);
    assert_eq!(report["decision"]["status"], "declined");
    assert_eq!(report["decision"]["reason"], "symmetry_certificate");
    let (status, report) = inspect(
        &model,
        "Fixed",
        "Reflexive",
        &["--symmetry-class", "Missing=A,B"],
    );
    assert_eq!(status, 2);
    assert_eq!(report["decision"]["reason"], "symmetry_class");
    assert!(
        report["decision"]["detail"]
            .as_str()
            .unwrap()
            .contains("unknown enum Missing")
    );
}

#[test]
fn a_relational_action_decline_names_the_first_blocking_action() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("fair-lock.model");
    fs::write(
        &model,
        include_str!("../../../examples/fair-lock/fair_lock.model"),
    )
    .unwrap();
    let (status, report) = inspect(&model, "Weak", "MutualExclusion", &[]);
    assert_eq!(status, 2);
    assert_eq!(
        report["decision"],
        serde_json::json!({
            "status": "declined",
            "reason": "transition_form",
            "detail": "Action acquire uses a relational transition.",
        })
    );
    let work: u64 = report["work"].as_str().unwrap().parse().unwrap();
    let limit = (work - 1).to_string();
    let (status, cutoff) = inspect(&model, "Weak", "MutualExclusion", &["--work-limit", &limit]);
    assert_eq!(status, 3);
    assert_eq!(
        cutoff["decision"],
        serde_json::json!({"status":"cutoff","phase":"planning"})
    );

    let ordinary = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&model)
        .args(["--scenario", "Weak", "--property", "MutualExclusion"])
        .output()
        .unwrap();
    assert!(ordinary.status.success(), "{ordinary:?}");
    let ordinary = String::from_utf8(ordinary.stdout).unwrap();
    assert!(ordinary.contains("coverage=labeled"), "{ordinary}");
    assert!(ordinary.contains("verdict=holds"), "{ordinary}");
    assert!(ordinary.contains("states=8 named_edges=14"), "{ordinary}");

    let source = MODEL.replace(
        "  invariant Reflexive",
        "  action relation() where { peer' == peer and scratch' == scratch }\n  invariant Reflexive",
    );
    fs::write(&model, source).unwrap();
    let (status, report) = inspect(
        &model,
        "Fixed",
        "Reflexive",
        &["--symmetry-class", "Peer=B,C"],
    );
    assert_eq!(status, 2);
    assert_eq!(
        report["decision"],
        serde_json::json!({
            "status": "declined",
            "reason": "transition_form",
            "detail": "Action relation uses a relational transition.",
        })
    );
}

#[test]
fn ready_text_preserves_the_options_needed_to_run_the_inspected_search() {
    let dir = tempfile::tempdir().unwrap();
    let model = dir.path().join("peer control.model");
    fs::write(&model, MODEL).unwrap();
    let selection = ["--scenario", "Fixed", "--property", "Reflexive"];
    let plan = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("inspect-property")
        .arg(&model)
        .args(selection)
        .args([
            "--explain-search",
            "--symmetry-class",
            "Peer=B,C",
            "--work-limit",
            "50000",
            "--analysis-work-limit",
            "8192",
        ])
        .output()
        .unwrap();
    assert!(plan.status.success(), "{plan:?}");
    let text = String::from_utf8(plan.stdout).unwrap();
    let flags = text
        .lines()
        .find_map(|line| line.strip_prefix("Check flags: "))
        .expect("a ready plan should show the flags for the matching check");
    let checked = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("check")
        .arg(&model)
        .args(selection)
        .args(flags.split_whitespace())
        .arg("--json")
        .output()
        .unwrap();
    assert!(checked.status.success(), "{checked:?}");
    let report: Value = serde_json::from_slice(&checked.stdout).unwrap();
    assert_eq!(report["request"]["work_limit"], "50000");
    assert_eq!(report["request"]["analysis_work_limit"], "8192");
    assert_eq!(
        report["request"]["classes"],
        serde_json::json!([{"sort":"Peer","members":["B","C"]}])
    );
    assert_eq!(report["check"]["result"]["verdict"]["kind"], "holds");
}

#[test]
fn gateway_refuses_positional_classes_and_null_caps() {
    let request = serde_json::json!({
        "operation":"inspect_reduction","source":MODEL,
        "request":{"scenario":"Fixed","property":"Reflexive","work_limit":"50000","classes":[]}
    });
    for (field, invalid) in [
        ("classes", serde_json::json!([["Peer", ["A", "B"]]])),
        ("classes", Value::Null),
        ("analysis_work_limit", Value::Null),
        ("work_limit", serde_json::json!(10)),
    ] {
        let mut input = request.clone();
        input["request"][field] = invalid;
        let result = model_workbench::wire::execute_json(&input.to_string());
        let value: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["ok"], false, "{result}");
        assert!(value.get("report").is_none());
    }
}

#[test]
fn gateway_never_receipts_a_plan_too_large_for_the_protocol_reader() {
    // A non-invariant declines before interpreting the class. Its echoed
    // request can still fill the entire portable report.
    let request = |size| {
        serde_json::json!({
            "operation":"inspect_reduction","source":MODEL,
            "request":{"scenario":"Fixed","property":"Marked","work_limit":"0",
                       "classes":[{"sort":"Peer","members":["A","x".repeat(size)]}]}
        })
        .to_string()
    };
    let mut session = model_workbench::wire::Session::default();
    let baseline: Value = serde_json::from_str(&session.execute_json(&request(1))).unwrap();
    assert_eq!(baseline["report"]["decision"]["status"], "declined");
    let limit = 4 * 1024 * 1024;
    let exact = limit - serde_json::to_vec(&baseline["report"]).unwrap().len() + 1;
    let reply: Value = serde_json::from_str(&session.execute_json(&request(exact))).unwrap();
    let encoded = serde_json::to_vec(&reply["report"]).unwrap();
    assert_eq!(encoded.len(), limit);
    Report::decode(&encoded).unwrap();
    assert!(session.presentation_sha256().is_some());
    let oversized: Value =
        serde_json::from_str(&session.execute_json(&request(exact + 1))).unwrap();
    assert_eq!(oversized["ok"], false);
    assert_eq!(oversized["error"]["kind"], "cutoff");
    assert!(session.presentation_sha256().is_none());
}

#[test]
fn suggest_ordinary_search_only_if_neither_projection_nor_classes_reduce_the_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("peers.model");
    for (read_scratch, with_class) in [(true, false), (true, true), (false, false)] {
        let source = if read_scratch {
            MODEL.replace("peer == peer", "peer == peer and scratch == scratch")
        } else {
            MODEL.to_owned()
        };
        fs::write(&path, source).unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_model-workbench"));
        cmd.arg("inspect-property").arg(&path).args([
            "--scenario",
            "Fixed",
            "--property",
            "Reflexive",
            "--explain-search",
        ]);
        if with_class {
            cmd.args(["--symmetry-class", "Peer=B,C"]);
        }
        let output = cmd.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("Reduced search can start"), "{text}");
        assert_eq!(
            text.contains("Try ordinary checking first."),
            read_scratch && !with_class,
            "{text}"
        );
    }
}

#[test]
fn empty_state_lists_cannot_be_mistaken_for_a_variable_named_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bare.model");
    fs::write(&path, "model Bare { var none: Bool init { true } invariant Same = none == none scenario S {} check Same in S }").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("inspect-property")
        .arg(&path)
        .args(["--scenario", "S", "--property", "Same", "--explain-search"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("Required state: none\nOmitted state: (no variables)"),
        "{text}"
    );
}

#[path = "reduction_plan/portable.rs"]
mod portable;
