use std::{path::Path, process::Command};

use model_workbench_protocol::fairness::v1::{self, Completion, Mode, Report};
use serde_json::Value;

#[test]
fn native_fairness_reports_match_the_portable_reader_and_schema() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let schema = serde_json::to_value(v1::schema()).unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    for (selectors, mode, work, expected_exit) in [
        (
            ["--scenario", "Weak", "--scenario", "Strong"],
            Mode::Scenarios,
            "100000",
            0,
        ),
        (
            ["--setting", "Weak=0", "--setting", "Strong=1"],
            Mode::Settings,
            "0",
            3,
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .current_dir(&root)
            .args([
                "fairness",
                "examples/fair-lock/fair_lock.model",
                "--property",
                "NoStarvation",
            ])
            .args(selectors)
            .args(["--work-limit", work, "--json"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(expected_exit), "{output:?}");
        let raw: Value = serde_json::from_slice(&output.stdout).unwrap();
        validator.validate(&raw).unwrap();
        let decoded = Report::decode(&output.stdout).unwrap();
        assert_eq!(decoded.header.request.mode, mode);
        assert_eq!(decoded.rows.len(), 2);
        let summary = decoded.summary.as_ref().unwrap();
        if expected_exit == 0 {
            assert_eq!(summary.comparison, Completion::Complete);
            assert_eq!(summary.sufficient.as_ref().unwrap().scenario, "Strong");
        } else {
            assert_eq!(summary.comparison, Completion::Partial);
            assert!(summary.sufficient.is_none());
        }
        assert_eq!(serde_json::to_value(decoded).unwrap(), raw);
    }
}

#[test]
fn browser_fairness_outputs_validate_separately_and_reject_wrong_shapes() {
    use model_workbench::wire::execute_json;
    use serde_json::json;
    const SOURCE: &str = include_str!("../../../examples/fair-lock/fair_lock.model");
    fn report(request: Value) -> Value {
        let mut result: Value = serde_json::from_str(&execute_json(&request.to_string())).unwrap();
        assert_eq!(result["ok"], true, "{result}");
        result["report"].take()
    }
    let inspected = report(
        json!({"operation":"inspect_fairness","work_limit":"5000000","source":SOURCE,
        "scenario":"Weak","property":"NoStarvation"}),
    );
    let checked = report(json!({"operation":"check_verified","source":SOURCE,
        "scenario":"Weak","property":"NoStarvation","solver":"auto"}));
    let replay = report(json!({"operation":"replay","source":SOURCE,
        "trace":checked["trace"],"explain_fairness":true,"guard_work_limit":"100000"}));
    assert_eq!(inspected.get("pin_sha256"), Some(&Value::Null));
    let read = |value: Value| serde_json::from_value::<v1::Inspection>(value);
    assert!(read(inspected.clone()).is_ok());
    let mut absent = inspected.clone();
    absent.as_object_mut().unwrap().remove("pin_sha256");
    assert!(read(absent).is_err());
    for (schema, actual, field) in [
        (
            include_str!("../../../schemas/fairness-assumptions-v1.json"),
            &inspected,
            "pin_sha256",
        ),
        (
            include_str!("../../../schemas/fairness-assumptions-v1.json"),
            &inspected,
            "scenario",
        ),
        (
            include_str!("../../../schemas/replay-fairness-v1.json"),
            &replay["fairness"],
            "loop_positions",
        ),
        (
            include_str!("../../../schemas/replay-disabling-v1.json"),
            &replay["disabling_edges"],
            "rules",
        ),
        (
            include_str!("../../../schemas/replay-guards-v1.json"),
            &replay["guards"],
            "work_limit",
        ),
    ] {
        let schema: Value = serde_json::from_str(schema).unwrap();
        jsonschema::draft202012::meta::validate(&schema).unwrap();
        let validator = jsonschema::draft202012::new(&schema).unwrap();
        validator.validate(actual).unwrap();
        let mut altered = actual.clone();
        altered.as_object_mut().unwrap().remove(field);
        assert!(!validator.is_valid(&altered));
        let mut altered = actual.clone();
        altered["kind"] = json!("unrecognized");
        assert!(!validator.is_valid(&altered));
    }
}

#[test]
fn a_false_guard_has_an_explicit_nullable_location() {
    use model_workbench_protocol::replay_guards::Guards;
    use serde_json::json;
    let schema: Value =
        serde_json::from_str(include_str!("../../../schemas/replay-guards-v1.json")).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let mut raw = json!({"kind":"replay_guards_v1","work_limit":"200","work":"30","exhausted":false,
        "unstarted":0,"edges":[{"rule":1,"source":0,"evidence":{"status":"false_guard","span":null}}]});
    assert!(validator.is_valid(&raw));
    assert!(serde_json::from_value::<Guards>(raw.clone()).is_ok());
    raw["edges"][0]["evidence"]
        .as_object_mut()
        .unwrap()
        .remove("span");
    assert!(!validator.is_valid(&raw));
    assert!(serde_json::from_value::<Guards>(raw).is_err());
}

#[test]
fn a_stopped_fairness_phase_cannot_resume_at_a_later_row() {
    let run = |limit: u64, exit: i32| {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .args([
                "fairness",
                "examples/transactional-outbox/outbox.model",
                "--property",
                "EventuallyFulfilled",
                "--scenario",
                "WeakRelay",
                "--scenario",
                "UnscheduledConsumer",
                "--scenario",
                "ScheduledRelay",
                "--work-limit",
                &limit.to_string(),
                "--json",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(exit), "{output:?}");
        Report::decode(&output.stdout).unwrap();
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let full = run(100_000, 0);
    let units = |value: &Value| value.as_str().unwrap().parse::<u64>().unwrap();
    let checks = units(&full["summary"]["check_work"]);
    let mut numeric = full.clone();
    numeric["rows"][0]["result"]["stats"]["work"] = units(&full["rows"][0]["work"]).into();
    assert!(Report::decode(&serde_json::to_vec(&numeric).unwrap()).is_err());
    let mut underpaid = full.clone();
    underpaid["rows"][0]["work"] = (units(&full["rows"][0]["work"]) - 1).to_string().into();
    underpaid["summary"]["check_work"] = (checks - 1).to_string().into();
    assert!(Report::decode(&serde_json::to_vec(&underpaid).unwrap()).is_err());
    let first = units(&full["rows"][0]["evidence"]["verified_work"]);
    let second = units(&full["rows"][1]["evidence"]["verified_work"]);
    for remaining in [first, first + second - 1] {
        let mut partial = run(checks + remaining, 3);
        assert_eq!(partial["summary"]["comparison"], "complete");
        assert_eq!(partial["summary"]["evidence"], "partial");
        assert_eq!(partial["rows"][0]["evidence"]["status"], "verified");
        let second_status = if remaining == first {
            "unstarted"
        } else {
            "diagnostic"
        };
        assert_eq!(partial["rows"][1]["evidence"]["status"], second_status);
        let mut impossible = partial.clone();
        let adjusted = if remaining == first { first + 1 } else { first };
        impossible["request"]["work_limit"] = (checks + adjusted).to_string().into();
        assert!(
            Report::decode(&serde_json::to_vec(&impossible).unwrap()).is_err(),
            "wrong start boundary for {second_status}"
        );
        let (one, two) = partial["rows"].as_array_mut().unwrap().split_at_mut(1);
        std::mem::swap(&mut one[0]["evidence"], &mut two[0]["evidence"]);
        assert!(
            Report::decode(&serde_json::to_vec(&partial).unwrap()).is_err(),
            "replay resumed after stop"
        );
    }
    run(checks + first + second, 0);
    let mut interrupted = run(units(&full["rows"][0]["work"]) + 1, 3);
    let (started, suffix) = interrupted["rows"].as_array_mut().unwrap().split_at_mut(2);
    for field in ["status", "work", "result", "diagnostic", "trigger_coverage"] {
        std::mem::swap(&mut started[1][field], &mut suffix[0][field]);
    }
    assert!(
        Report::decode(&serde_json::to_vec(&interrupted).unwrap()).is_err(),
        "check resumed after stop"
    );
}
