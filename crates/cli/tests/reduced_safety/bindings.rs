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
    let default = read(
        check(
            &source,
            "Queued",
            "DeliveryRequiresTicket",
            &["--symmetry-class", "Peer=First,Second", "--json"],
        ),
        0,
    );
    assert_eq!(default["request"]["binding_strategy"], "membership");
    assert_eq!(default, indexed);
    let enumerated = run("enumerate");
    assert!(enumerated["request"].get("binding_strategy").is_none());
    assert!(enumerated.get("binding_execution").is_none());
    assert_eq!(indexed["request"]["binding_strategy"], "membership");
    assert_eq!(
        indexed["check"]["result"]["verdict"],
        json!({"kind":"holds"})
    );
    for field in ["verdict", "representatives", "generated_named_edges"] {
        assert_eq!(
            enumerated["check"]["result"][field],
            indexed["check"]["result"][field]
        );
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

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(24))]
    #[test]
    fn default_and_enumerated_checks_agree_with_ticket_oracle(
        tickets in proptest::collection::vec(proptest::prelude::any::<(bool, bool)>(), 1..=2),
    ) {
        use serde_json::Value;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tickets.model");
        let entries = tickets.iter().map(|(flag, allowed)| format!("ticket({flag}, {allowed})"))
            .collect::<Vec<_>>().join(", ");
        let source = include_str!("../../../../examples/authorization-scale/index_cache_control.model")
            .replace("Seq<Ticket, 1>", "Seq<Ticket, 2>")
            .replace("[ticket(false, true)]", &format!("[{entries}]"))
            .replace("(delivered implies ticket(false, true) in queue)", "not delivered")
            .replace(" expect holds", "");
        fs::write(&path, &source).unwrap();
        let expected = if tickets.iter().any(|(_, allowed)| *allowed) { "violation" } else { "holds" };
        for policy in [&[][..], &["--binding-strategy", "enumerate"]] {
            let flags = [policy, &["--symmetry-class", "Peer=First,Second", "--json"]].concat();
            let out = check(&path, "Queued", "DeliveryRequiresTicket", &flags);
            proptest::prop_assert_eq!(out.status.code(), Some(i32::from(expected == "violation")));
            let report: Value = serde_json::from_slice(&out.stdout).unwrap();
            proptest::prop_assert_eq!(&report["check"]["result"]["verdict"]["kind"], expected, "{}", report);
        }
    }
}
