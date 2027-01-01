use model_workbench_protocol::contrast::distinguish::Report;
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

const SOURCE: &str = include_str!("../../../examples/parcel-signature/two_reasons.model");

fn run(model: &Path, baseline: &str, alternative: &str, extra: &[&str], code: i32) -> Vec<u8> {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("contrast")
        .arg(model)
        .args([
            "--mode",
            "distinguish",
            "--property",
            "NothingLost",
            "--baseline",
            baseline,
            "--alternative",
            alternative,
        ])
        .args(extra)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    output.stdout
}

fn decode(bytes: &[u8]) -> Value {
    let schema = schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<Report<'static>>();
    let validator = jsonschema::draft202012::new(schema.as_value()).unwrap();
    let value: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(
        value["schema"],
        "model-workbench/distinguishing-schedule/v1"
    );
    validator.validate(&value).unwrap();
    let report = Report::decode(bytes).unwrap();
    assert_eq!(serde_json::to_value(&report).unwrap(), value);
    value
}

#[test]
fn a_blocked_signature_is_not_a_repair() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("parcel.model");
    fs::write(&model, SOURCE).unwrap();
    let flags = ["--json", "--trace-dir", root.path().to_str().unwrap()];
    let value = decode(&run(&model, "New", "Old", &flags, 0));
    let result = &value["result"];
    assert_eq!(result["status"], "distinguished");
    let check = &result["verification"];
    assert_eq!(check["assessment"]["disposition"], "blocked");
    assert_eq!(check["assessment"]["path"]["blocked_step"]["call"], 3);
    assert_eq!(check["alternative"]["result"]["verdict"], "violation");
    let trace = fs::read(root.path().join("01-baseline.trace.json")).unwrap();
    let doc = model_workbench::prepare(SOURCE).unwrap();
    let witness = model_workbench::replay(&doc, &trace, None).unwrap().witness;
    assert_eq!(serde_json::to_value(witness).unwrap(), result["witness"]);
    let stale = model_workbench::prepare(&format!("{SOURCE}\n")).unwrap();
    assert!(model_workbench::replay(&stale, &trace, None).is_err());
    let collision = decode(&run(&model, "New", "Old", &flags, 2));
    assert_eq!(collision["result"]["status"], "distinguished");
    assert_eq!(
        fs::read(root.path().join("01-baseline.trace.json")).unwrap(),
        trace
    );
    for (pointer, change) in [
        (
            "/result/verification/assessment/property/final_baseline_truth",
            json!(false),
        ),
        (
            "/result/verification/assessment/property/first_truth_difference",
            json!({"state":1,"baseline":false,"alternative":true}),
        ),
        (
            "/result/verification/alternative/result/selection/scenario",
            json!("New"),
        ),
        (
            "/result/verification/alternative/result/selection/property",
            json!("Other"),
        ),
        (
            "/result/verification/alternative/result/has_witness",
            json!(false),
        ),
        ("/baseline", json!("Other")),
        ("/progress/shared_failures", json!("999999")),
        ("/work_limit", json!("0")),
        ("/result/witness/steps/2/action", json!("tear")),
    ] {
        let mut altered = value.clone();
        *altered.pointer_mut(pointer).unwrap() = change;
        assert!(
            Report::decode(&serde_json::to_vec(&altered).unwrap()).is_err(),
            "{pointer}"
        );
    }
    // Serde can read a struct from a positional array. Public reports
    // require named fields, including the independent verification.
    let fields = [
        "schema",
        "engine",
        "source_sha256",
        "property",
        "baseline",
        "alternative",
        "work_limit",
        "pair_limit",
        "value_limit",
        "progress",
        "result",
    ];
    let positional = fields.map(|name| &value[name]);
    assert!(Report::decode(&serde_json::to_vec(&positional).unwrap()).is_err());
    let text = String::from_utf8(run(&model, "New", "Old", &[], 0)).unwrap();
    assert!(
        text.contains("Shortest distinguishing schedule")
            && text.contains("3. sign")
            && text.contains("alternative")
            && text.contains("violation"),
        "{text}"
    );
}

#[test]
fn exhaustion_cutoffs_and_bad_requests_are_distinct() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("parcel.model");
    fs::write(&model, SOURCE).unwrap();
    assert_eq!(
        decode(&run(&model, "Old", "New", &["--json"], 0))["result"]["status"],
        "exhausted"
    );
    assert_eq!(
        decode(&run(
            &model,
            "New",
            "Old",
            &["--json", "--work-limit", "0"],
            3
        ))["result"],
        json!({"status":"cutoff","phase":"initialization"})
    );
    assert_eq!(
        decode(&run(&model, "New", "Absent", &["--json"], 2))["result"]["status"],
        "error"
    );
    for extra in [
        ["--baseline-trace", "unavailable"],
        ["--observe", "state"],
        ["--alternative", "New"],
    ] {
        assert!(run(&model, "New", "Old", &extra, 2).is_empty());
    }
}

#[test]
fn executable_repair_and_forged_exhaustion() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("safe.model");
    fs::write(
        &model,
        "model Safe {
const unsafeRule: Bool
var bad: Bool
init { not bad }
action sign() when true { bad := unsafeRule }
invariant NothingLost = not bad
scenario New { bind unsafeRule = true }
scenario Old { bind unsafeRule = false }
check NothingLost in New
check NothingLost in Old
}",
    )
    .unwrap();
    let run_json = |flags: &[&str], code| decode(&run(&model, "New", "Old", flags, code));
    let mut safe = run_json(&["--json"], 0);
    let v = &mut safe["result"]["verification"];
    assert_eq!(v["assessment"]["disposition"], "no_violation_on_path");
    assert_eq!(v["alternative"]["result"]["verdict"], "holds");
    v["assessment"]["property"]["first_truth_difference"]["state"] = json!(0);
    assert!(Report::decode(&serde_json::to_vec(&safe).unwrap()).is_err());
    let mut altered = run_json(&["--json", "--work-limit", "0"], 3);
    altered["progress"]["pairs"] = json!("1");
    altered["result"] = json!({"status":"exhausted"});
    assert!(Report::decode(&serde_json::to_vec(&altered).unwrap()).is_err());
}

#[test]
fn independent_error_or_cutoff_does_not_erase_verified_schedule() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("partial.model");
    fs::write(
        &model,
        "model Partial {
const allow: Bool
var bad: Bool
var q: Seq<Bool, 1>
init { not bad and q == [] }
action fire() when allow { bad := true }
action probe() when true { bad := head(q) }
invariant NothingLost = not bad
scenario New { bind allow = true }
scenario Old { bind allow = false }
check NothingLost in New
check NothingLost in Old
}",
    )
    .unwrap();
    let value = decode(&run(&model, "New", "Old", &["--json"], 2));
    assert_eq!(value["result"]["status"], "distinguished");
    let v = &value["result"]["verification"];
    assert_eq!(v["status"], "error");
    assert_eq!(v["assessment"]["disposition"], "blocked");
    let units = |v: &Value| v.as_str().unwrap().parse::<u64>().unwrap();
    let exact = units(&value["progress"]["search_work"])
        + v["stages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| matches!(s["name"].as_str(), Some("baseline_replay" | "assessment")))
            .map(|s| units(&s["work"]))
            .sum::<u64>();
    let limited = |n: u64| {
        decode(&run(
            &model,
            "New",
            "Old",
            &["--json", "--work-limit", &n.to_string()],
            3,
        ))
    };
    let fit = limited(exact);
    assert_eq!(fit["result"]["status"], "distinguished");
    assert_eq!(fit["result"]["verification"]["status"], "cutoff");
    assert_eq!(
        limited(exact - 1)["result"],
        json!({"status":"cutoff","phase":"verification"})
    );
}

#[test]
fn retention_limits_preserve_the_witness_and_cut_off_at_the_boundary() {
    let root = tempfile::tempdir().unwrap();
    let model = root.path().join("parcel.model");
    fs::write(&model, SOURCE).unwrap();
    let run_json = |extra: &[&str], code| decode(&run(&model, "New", "Old", extra, code));
    let default = run_json(&["--json"], 0);
    assert_eq!(default["pair_limit"], "100000");
    assert_eq!(default["value_limit"], "1000000");
    assert_eq!(default["result"]["status"], "distinguished");

    for (flag, limit, measurement) in [
        ("--pair-limit", "pair_limit", "pairs"),
        ("--value-limit", "value_limit", "retained_values"),
    ] {
        let used = default["progress"][measurement].as_str().unwrap();
        let exact = run_json(&["--json", flag, used], 0);
        assert_eq!(exact[limit], used);
        assert_eq!(exact["progress"], default["progress"]);
        assert_eq!(exact["result"], default["result"]);
        let below = (used.parse::<u64>().unwrap() - 1).to_string();
        for allowance in [&below, "0"] {
            let cutoff = run_json(&["--json", flag, allowance], 3);
            assert_eq!(cutoff[limit], allowance);
            assert_eq!(
                cutoff["result"],
                json!({"status":"cutoff","phase":"retention"})
            );
        }
        for invalid in ["-1", "18446744073709551616"] {
            assert!(run(&model, "New", "Old", &[flag, invalid], 2).is_empty());
        }
        assert!(run(&model, "New", "Old", &[flag, "1", flag, "2"], 2).is_empty());
    }
}

#[test]
fn retention_limits_require_distinguishing_mode() {
    for (mode, flag) in [("behavior", "--pair-limit"), ("fairness", "--value-limit")] {
        let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .args([
                "contrast",
                "unused.model",
                "--property",
                "Progress",
                "--baseline",
                "Before",
                "--alternative",
                "After",
                "--mode",
                mode,
                flag,
                "10",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let diagnostic = String::from_utf8(output.stderr).unwrap();
        assert!(
            diagnostic.contains("require --mode distinguish"),
            "{diagnostic}"
        );
    }
}
