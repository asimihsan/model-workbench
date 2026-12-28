use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const SOURCE: &str = "model M {\r\n  var x: Bool\r\n  init { not x }\r\n  action flip() when true { x := not x }\r\n  invariant Safe = not x\r\n  temporal Live = always(true implies eventually(x))\r\n  scenario S {}\r\n  scenario Existing {}\r\n  check Safe in Existing expect violation\r\n} // tail λ }\r\n";

fn run(path: &Path, command: &str, args: &[&str], code: i32) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg(command)
        .arg(path)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{command} {args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn ad_hoc_evidence_replays_only_against_the_exact_derived_source() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("source.model");
    let derived = temp.path().join("derived.model");
    let trace = temp.path().join("trace.json");
    fs::write(&model, SOURCE).unwrap();
    let selection = ["--scenario", "S", "--property", "Safe"];
    run(&model, "check", &selection, 2);
    let output = run(
        &model,
        "check",
        &[
            &selection[..],
            &[
                "--ad-hoc",
                "--json-v1",
                "--derived-model",
                derived.to_str().unwrap(),
                "--trace",
                trace.to_str().unwrap(),
            ],
        ]
        .concat(),
        1,
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["request"]["ad_hoc"], true);
    assert_eq!(json["result"]["verdict"], "violation");
    assert!(json["result"]["expectation"].is_null());
    let actual = fs::read_to_string(&derived).unwrap();
    assert_eq!(
        actual,
        SOURCE.replace("} // tail", "\r\n  check Safe in S\r\n} // tail")
    );
    assert_eq!(fs::read_to_string(&model).unwrap(), SOURCE);
    let baseline = model_workbench::prepare(SOURCE).unwrap();
    assert_eq!(
        json["request"]["baseline_source_sha256"],
        baseline.source_sha256()
    );
    let effective = model_workbench::prepare(&actual).unwrap();
    assert_eq!(json["source_sha256"], effective.source_sha256());
    run(&derived, "replay", &[trace.to_str().unwrap()], 0);
    run(&model, "replay", &[trace.to_str().unwrap()], 2);
    run(
        &model,
        "check",
        &["--scenario", "Existing", "--property", "Safe"],
        0,
    );
    run(
        &model,
        "check",
        &["--scenario", "Existing", "--property", "Safe", "--ad-hoc"],
        2,
    );
    run(&model, "check", &["--all"], 0);
    run(
        &model,
        "check",
        &["--scenario", "S", "--property", "Live", "--ad-hoc"],
        1,
    );
}

#[test]
fn ad_hoc_rejects_injection_and_requires_derived_source_to_save_evidence() {
    let temp = tempfile::tempdir().unwrap();
    let model = temp.path().join("source.model");
    let trace = temp.path().join("trace.json");
    fs::write(&model, SOURCE).unwrap();
    run(
        &model,
        "check",
        &[
            "--scenario",
            "S",
            "--property",
            "Safe in S\ncheck Live",
            "--ad-hoc",
        ],
        2,
    );
    run(
        &model,
        "check",
        &["--scenario", "S } //", "--property", "Safe", "--ad-hoc"],
        2,
    );
    run(
        &model,
        "check",
        &[
            "--scenario",
            "S",
            "--property",
            "Safe",
            "--ad-hoc",
            "--trace",
            trace.to_str().unwrap(),
        ],
        2,
    );
    run(
        &model,
        "check",
        &[
            "--scenario",
            "S",
            "--property",
            "Safe",
            "--ad-hoc",
            "--derived-model",
            model.to_str().unwrap(),
            "--trace",
            trace.to_str().unwrap(),
        ],
        2,
    );
    assert!(!trace.exists());
    assert_eq!(fs::read_to_string(&model).unwrap(), SOURCE);
    run(
        &model,
        "check",
        &[
            "--scenario",
            "S",
            "--property",
            "Safe",
            "--ad-hoc",
            "--instance",
            "x",
        ],
        2,
    );
    run(&model, "check", &["--all", "--ad-hoc"], 2);
}

#[test]
fn ad_hoc_rechecks_the_source_size_after_insertion() {
    let mut source = String::from(SOURCE);
    source.push_str("//");
    source.push_str(&" ".repeat(model_workbench::SOURCE_BYTE_LIMIT - source.len()));
    assert!(model_workbench::prepare(&source).is_ok());
    let error = model_workbench::prepare_ad_hoc(&source, "S", "Safe").unwrap_err();
    assert_eq!(error.kind, model_workbench::DiagnosticKind::Cutoff);
}
