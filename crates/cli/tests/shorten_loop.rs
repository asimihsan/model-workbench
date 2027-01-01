use std::{fs, path::Path, process::Command};

const SOURCE: &str = include_str!("../../../examples/delivery-policy/order_delivery.model");

#[test]
fn shortening_publishes_new_verified_trace_and_protects_the_original() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("delivery.model");
    let input = directory.path().join("original.json");
    let output = directory.path().join("short.json");
    fs::write(&model, SOURCE).unwrap();
    let document = model_workbench::prepare(SOURCE).unwrap();
    let mut report = model_workbench::check(
        &document,
        "ScheduledRetry",
        "DeliveredAfterAcceptance",
        None,
    )
    .unwrap();
    let loop_start = report.lasso.as_ref().unwrap().loop_start as usize;
    let witness = report.witness.as_mut().unwrap();
    let cycle = witness.steps[loop_start..].to_vec();
    witness.steps.extend(cycle);
    let repeated = model_workbench::encode_trace(&report).unwrap();
    fs::write(&input, &repeated).unwrap();

    let run = |target: &Path, flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("replay")
            .arg(&model)
            .arg(&input)
            .arg("--shorten-loop")
            .arg(target)
            .args(flags)
            .output()
            .unwrap()
    };
    let stopped = run(&output, &["--work-limit", "0"]);
    assert_eq!(stopped.status.code(), Some(3), "{stopped:?}");
    assert!(!output.exists());

    let shortened = run(&output, &[]);
    assert_eq!(shortened.status.code(), Some(0), "{shortened:?}");
    assert!(
        String::from_utf8(shortened.stdout)
            .unwrap()
            .contains("status=shortened")
    );
    let bytes = fs::read(&output).unwrap();
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../schemas/loop-shortening-v1.json")).unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    for (trace, limit, expected) in [
        (&repeated, "5000000", "shortened"),
        (&bytes, "5000000", "unchanged"),
        (&repeated, "0", "cutoff"),
    ] {
        let request = serde_json::json!({"operation":"shorten_loop","source":SOURCE,"trace":std::str::from_utf8(trace).unwrap(),"work_limit":limit});
        let mut response: serde_json::Value =
            serde_json::from_str(&model_workbench::wire::execute_json(&request.to_string()))
                .unwrap();
        let report = &mut response["report"];
        validator.validate(report).unwrap();
        assert_eq!(report["outcome"]["status"], expected);
        if expected == "shortened" {
            assert_eq!(
                report["outcome"]["trace"].as_str().unwrap().as_bytes(),
                bytes
            );
            report["outcome"].as_object_mut().unwrap().remove("trace");
        } else {
            report["outcome"]["trace"] = serde_json::json!("unexpected");
        }
        assert!(!validator.is_valid(report));
    }
    let checked = model_workbench::replay(&document, &bytes, None).unwrap();
    assert_eq!(checked.lasso, report.lasso);
    assert!(checked.witness.steps.len() < report.witness.unwrap().steps.len());
    assert_eq!(run(&output, &[]).status.code(), Some(2));
    assert_eq!(run(&input, &[]).status.code(), Some(2));
    assert_eq!(run(&model, &[]).status.code(), Some(2));
    let fresh = directory.path().join("unused.json");
    let conflict = run(&fresh, &["--explain-fairness"]);
    assert_eq!(conflict.status.code(), Some(2));
    assert!(
        String::from_utf8(conflict.stderr)
            .unwrap()
            .contains("cannot be used with")
    );
    assert!(!fresh.exists());
    let missing = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(directory.path())
        .arg("replay")
        .arg(&model)
        .arg(&input)
        .args(["--shorten-loop", "--explain-fairness"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));
    assert!(missing.stdout.is_empty());
    assert!(
        String::from_utf8(missing.stderr)
            .unwrap()
            .contains("a value is required for '--shorten-loop <NEW_TRACE>'")
    );
    assert!(!directory.path().join("--explain-fairness").exists());
    assert_eq!(fs::read(&input).unwrap(), repeated);
    assert_eq!(fs::read(&output).unwrap(), bytes);
    assert_eq!(fs::read_to_string(&model).unwrap(), SOURCE);
}
