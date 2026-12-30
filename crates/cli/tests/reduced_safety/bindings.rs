use super::*;

#[test]
fn explicit_binding_strategy_reports_activation_and_preserves_concrete_replay() {
    use model_workbench_protocol::reduced_safety::{Report, schema};
    use serde_json::{Value, json};

    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("bindings.model");
    let validator = jsonschema::draft202012::new(&serde_json::to_value(schema()).unwrap()).unwrap();
    let read = |output: Output, status| {
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        Report::decode(&output.stdout).unwrap();
        let value = serde_json::from_slice::<Value>(&output.stdout).unwrap();
        validator.validate(&value).unwrap();
        value
    };
    fs::write(
        &source,
        include_str!("../../../../examples/authorization-scale/index_cache_control.model"),
    )
    .unwrap();
    let run = |mode| {
        read(
            check(
                &source,
                "Queued",
                "DeliveryRequiresTicket",
                &[
                    "--symmetry-class",
                    "Peer=First,Second",
                    "--binding-strategy",
                    mode,
                    "--json",
                ],
            ),
            0,
        )
    };
    let prefix = run("prefix");
    let indexed = run("membership");
    assert_eq!(indexed["request"]["binding_strategy"], "membership");
    assert_eq!(
        indexed["check"]["result"]["verdict"],
        json!({"kind":"holds"})
    );
    for field in ["verdict", "representatives", "generated_named_edges"] {
        assert_eq!(
            indexed["check"]["result"][field],
            prefix["check"]["result"][field]
        );
    }
    assert_eq!(
        prefix["binding_execution"]["planned_actions"]["membership"],
        "0"
    );
    assert_eq!(
        indexed["binding_execution"]["planned_actions"]["membership"],
        "2"
    );
    let indexed_groups = indexed["binding_execution"]["started_groups"]["membership"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert!(indexed_groups > 0);

    fs::write(
        &source,
        include_str!("../../../../examples/authorization-scale/approval_membership_control.model"),
    )
    .unwrap();
    let fallback = read(
        check(
            &source,
            "Review",
            "RecordedMatchesEndorsement",
            &[
                "--symmetry-class",
                "Reviewer=FirstReviewer,SecondReviewer",
                "--binding-strategy",
                "membership",
                "--json",
            ],
        ),
        0,
    );
    assert_eq!(
        fallback["check"]["result"]["verdict"],
        json!({"kind":"holds"})
    );
    assert_eq!(
        fallback["binding_execution"]["planned_actions"]["membership"],
        "0"
    );
    assert_eq!(
        fallback["binding_execution"]["started_groups"]["membership"],
        "0"
    );

    fs::write(&source, model()).unwrap();
    let trace = directory.path().join("joint.trace.json");
    let trace_path = trace.to_str().unwrap();
    let joint = |work, cap| {
        check(
            &source,
            "JointPromotion",
            "NoUnexpectedAdmin",
            &[
                "--symmetry-class",
                "Role=Viewer,Role2",
                "--binding-strategy",
                "membership",
                "--json",
                "--work-limit",
                work,
                "--analysis-work-limit",
                cap,
                "--trace",
                trace_path,
            ],
        )
    };
    let bounded = read(joint("50000000", "0"), 3);
    assert!(bounded.get("binding_execution").is_none());
    assert_eq!(
        bounded["check"]["result"]["verdict"]["reason"],
        "dependency_analysis"
    );
    assert!(!trace.exists());
    let violated = read(joint("50000000", "131072"), 0);
    assert_eq!(
        violated["check"]["result"]["verdict"],
        json!({"kind":"violation","replayed_steps":"5"})
    );
    let document = model_workbench::prepare(&model()).unwrap();
    let replay = model_workbench::replay(&document, &fs::read(&trace).unwrap(), None).unwrap();
    assert_eq!(
        replay
            .witness
            .steps
            .iter()
            .map(|step| step.action.as_str())
            .collect::<Vec<_>>(),
        ["issue", "accept", "delegate", "review", "promote"]
    );
    fs::remove_file(&trace).unwrap();
    let work = violated["check"]["result"]["work"]["used"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    let partial = read(joint(&(work - 1).to_string(), "131072"), 3);
    assert_eq!(partial["check"]["result"]["verdict"]["reason"], "replay");
    assert!(partial.get("binding_execution").is_some());
    assert!(!trace.exists());

    let unsupported = check(
        &source,
        "Repaired",
        "AuthorizationSafe",
        &["--binding-strategy", "membership"],
    );
    assert_eq!(unsupported.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&unsupported.stderr).contains("with --symmetry-class"));
}
