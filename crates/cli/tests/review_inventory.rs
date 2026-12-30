use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use model_workbench_protocol::{
    check::v2::{Check, Verdict},
    review::{Fairness, Inventory, Replay},
};
use sha2::{Digest, Sha256};

const MODEL: &str = include_str!("../../../examples/delivery-policy/order_delivery.model");

fn run(root: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(root)
        .args(arguments)
        .output()
        .unwrap()
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn fixture() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("source.model"), MODEL).unwrap();
    directory
}

fn write_review(root: &Path, bytes: &[u8], markers: &str) {
    fs::write(root.join("inventory.json"), bytes).unwrap();
    fs::write(
        root.join("review.md"),
        format!(
            "<!-- workbench-inventory: {} -->\n{markers}\n",
            digest(bytes),
        ),
    )
    .unwrap();
}

const COVERED: &str = "The baseline and its scheduling alternative can both fail.\n\
<!-- workbench-cite: 1 -->\n\
<!-- workbench-cite: 2 -->\n\
<!-- workbench-omit: 3 The proposed full change is discussed in a separate review. -->";

#[test]
fn order_delivery_inventory_binds_all_declared_results_and_replays() {
    let directory = fixture();
    let root = directory.path();
    let result = run(root, &["review", "inventory", "source.model"]);
    assert!(result.status.success(), "{result:?}");
    let schema = schemars::generate::SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<Inventory<'static>>();
    let wire: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let schema = serde_json::to_value(schema).unwrap();
    assert!(jsonschema::validator_for(&schema).unwrap().is_valid(&wire));
    let inventory = Inventory::decode(&result.stdout).unwrap();
    assert_eq!(inventory.header.source_sha256, digest(MODEL.as_bytes()));
    assert_eq!(
        inventory.header.executable_sha256,
        digest(&fs::read(env!("CARGO_BIN_EXE_model-workbench")).unwrap())
    );
    let expected = [
        ("BestEffort", Verdict::Violation, 1),
        ("ScheduledRetry", Verdict::Violation, 2),
        ("NeverForget", Verdict::Holds, 2),
    ];
    assert_eq!(inventory.entries.len(), expected.len());
    for (index, (entry, (scenario, verdict, obligations))) in
        inventory.entries.iter().zip(expected).enumerate()
    {
        assert_eq!(entry.id, index + 1);
        assert_eq!(entry.query.scenario, scenario);
        let Check::Checked { result } = &entry.check else {
            panic!()
        };
        assert_eq!(result.verdict, verdict);
        let Fairness::Inspected { report } = &entry.assumptions else {
            panic!()
        };
        assert_eq!(report.obligations.len(), obligations);
        if index < 2 {
            let Replay::Verified { sha256, trace, .. } = &entry.replay else {
                panic!()
            };
            assert_eq!(sha256, digest(trace.as_bytes()).as_str());
            fs::write(root.join("saved.trace"), trace.as_bytes()).unwrap();
            assert!(
                run(root, &["replay", "source.model", "saved.trace"])
                    .status
                    .success()
            );
        } else {
            assert!(matches!(entry.replay, Replay::NotApplicable {}));
        }
    }
    write_review(root, &result.stdout, COVERED);
    let verified = run(
        root,
        &[
            "review",
            "verify",
            "source.model",
            "inventory.json",
            "review.md",
        ],
    );
    assert!(verified.status.success(), "{verified:?}");
    assert!(
        String::from_utf8(verified.stdout)
            .unwrap()
            .contains("3 declared checks (2 cited)")
    );
}

#[test]
fn changed_evidence_and_hidden_or_missing_markers_cannot_verify() {
    let directory = fixture();
    let root = directory.path();
    let inventory = run(root, &["review", "inventory", "source.model"]);
    assert!(inventory.status.success());
    let verify = || {
        run(
            root,
            &[
                "review",
                "verify",
                "source.model",
                "inventory.json",
                "review.md",
            ],
        )
    };
    for markers in [
        "<!-- workbench-cite: 1 -->\n<!-- workbench-cite: 2 -->",
        "<!-- workbench-cite: 1 -->\n<!-- workbench-cite: 2 -->\n```md\n<!-- workbench-cite: 3 -->\n```",
        "<!-- workbench-cite: 1 -->\n<!-- workbench-cite: 2 -->\n<!-- workbench-omit: 3 -->",
        "<!-- workbench-cite: 1 -->\n<!-- workbench-cite: 2 -->\n<!-- example begins\n<!-- workbench-cite: 3 -->",
        "<!-- workbench-cite: 1 -->\n<!-- workbench-cite: 2 -->\n<pre>\n\n<!-- workbench-cite: 3 -->\n</pre>",
        "<!-- workbench-cite: 1 -->\n<!-- workbench-cite: 2 -->\n```md\n```\u{00a0}\n<!-- workbench-cite: 3 -->\n```",
        "<!-- workbench-cite: 1 -->\n<!-- workbench-cite: 2 -->\n<!-- workbench-omit: 3 -->visible<!-- -->",
        "<!-- workbench-cite: 1 -->\n<!-- workbench-cite: 2 -->\n<!DOCTYPE html\n\n<!-- workbench-cite: 3 -->",
        "<!-- workbench-cite: 1 -->\n<!-- workbench-cite: 2 -->\n<!doctype html\n\n<!-- workbench-cite: 3 -->",
        "<!-- workbench-cite: 1 -->\n<!-- workbench-cite: 2 -->\n<div>\n\u{00a0}\n<!-- workbench-cite: 3 -->",
    ] {
        write_review(root, &inventory.stdout, markers);
        assert_eq!(verify().status.code(), Some(2));
    }
    let mut substituted: serde_json::Value = serde_json::from_slice(&inventory.stdout).unwrap();
    substituted["entries"][0]["replay"] = substituted["entries"][1]["replay"].clone();
    let substituted = serde_json::to_vec(&substituted).unwrap();
    write_review(
        root,
        &substituted,
        "<!-- workbench-cite: 1 -->\n<!-- workbench-cite: 2 -->",
    );
    let incomplete = verify();
    assert_eq!(incomplete.status.code(), Some(2));
    assert!(incomplete.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&incomplete.stderr).contains("review does not account for check 3"),
        "{incomplete:?}"
    );

    write_review(root, &substituted, COVERED);
    let rejected = verify();
    assert_eq!(rejected.status.code(), Some(2));
    assert!(
        String::from_utf8(rejected.stderr)
            .unwrap()
            .contains("independently reproduced")
    );
    write_review(root, &inventory.stdout, COVERED);
    fs::write(
        root.join("source.model"),
        format!("{MODEL}\n// Changed source"),
    )
    .unwrap();
    let stale = verify();
    assert_eq!(stale.status.code(), Some(2));
    assert!(
        String::from_utf8(stale.stderr)
            .unwrap()
            .contains("different model source")
    );
}

#[test]
fn a_review_of_incomplete_checks_retains_the_cutoff() {
    let directory = fixture();
    let root = directory.path();
    let result = run(
        root,
        &["review", "inventory", "source.model", "--work-limit", "0"],
    );
    assert_eq!(result.status.code(), Some(3), "{result:?}");
    let inventory = Inventory::decode(&result.stdout).unwrap();
    assert!(inventory.entries.iter().all(|entry| match &entry.check {
        Check::Checked { result } => result.verdict == Verdict::Cutoff,
        Check::Error { diagnostic } =>
            diagnostic.kind == model_workbench_protocol::check::v2::DiagnosticKind::Cutoff,
    }));
    write_review(root, &result.stdout, COVERED);
    let reproduced = run(
        root,
        &[
            "review",
            "verify",
            "source.model",
            "inventory.json",
            "review.md",
            "--work-limit",
            "0",
        ],
    );
    assert_eq!(reproduced.status.code(), Some(3), "{reproduced:?}");
}

#[test]
fn draft_binds_exact_inventory_and_requires_an_author_decision() {
    let directory = fixture();
    let root = directory.path();
    let inventory = run(root, &["review", "inventory", "source.model"]);
    assert!(inventory.status.success(), "{inventory:?}");
    fs::write(root.join("inventory.json"), &inventory.stdout).unwrap();
    let draft = || run(root, &["review", "draft", "source.model", "inventory.json"]);
    let output = draft();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains(&format!(
        "<!-- workbench-inventory: {} -->",
        digest(&inventory.stdout)
    )));
    for (index, scenario) in ["BestEffort", "ScheduledRetry", "NeverForget"]
        .into_iter()
        .enumerate()
    {
        let id = index + 1;
        assert!(text.contains(&format!("## Check {id}\n\nScenario `{scenario}`, property")));
        assert!(text.contains(&format!("<!-- workbench-pending: {id} -->")));
    }
    let verify = || {
        run(
            root,
            &[
                "review",
                "verify",
                "source.model",
                "inventory.json",
                "review.md",
            ],
        )
    };
    fs::write(root.join("review.md"), &text).unwrap();
    let pending = verify();
    assert_eq!(pending.status.code(), Some(2), "{pending:?}");
    assert!(
        String::from_utf8(pending.stderr)
            .unwrap()
            .contains("pending a citation or explained omission")
    );
    let edited = text
        .replace("workbench-pending: 1", "workbench-cite: 1")
        .replace("workbench-pending: 2", "workbench-cite: 2")
        .replace(
            "workbench-pending: 3",
            "workbench-omit: 3 Discussed in the companion review.",
        );
    fs::write(root.join("review.md"), edited).unwrap();
    assert!(verify().status.success());

    let changed = [inventory.stdout.as_slice(), b" "].concat();
    fs::write(root.join("inventory.json"), changed).unwrap();
    let rejected = draft();
    assert_eq!(rejected.status.code(), Some(2), "{rejected:?}");
    assert!(rejected.stdout.is_empty());
}

#[test]
fn draft_retains_incomplete_evidence_status() {
    let directory = fixture();
    let root = directory.path();
    let inventory = run(
        root,
        &["review", "inventory", "source.model", "--work-limit", "0"],
    );
    assert_eq!(inventory.status.code(), Some(3), "{inventory:?}");
    fs::write(root.join("inventory.json"), &inventory.stdout).unwrap();
    let draft = run(
        root,
        &[
            "review",
            "draft",
            "source.model",
            "inventory.json",
            "--work-limit",
            "0",
        ],
    );
    assert_eq!(draft.status.code(), Some(3), "{draft:?}");
    assert!(
        String::from_utf8(draft.stdout)
            .unwrap()
            .contains("Some evidence remains unresolved.")
    );
}

#[test]
fn inventory_decoder_rejects_misbound_and_malformed_evidence() {
    let directory = fixture();
    let output = run(directory.path(), &["review", "inventory", "source.model"]);
    assert!(output.status.success(), "{output:?}");
    let original: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(Inventory::decode(&output.stdout).is_ok());
    for (pointer, value) in [
        ("/header/source_sha256", serde_json::json!("a".repeat(64))),
        ("/entries/1/id", serde_json::json!(1)),
        ("/entries/1/query/kind", serde_json::json!("reachable")),
        ("/entries/1/check/result/work_limit", serde_json::json!("0")),
        (
            "/entries/1/check/result/selection/scenario",
            serde_json::json!("BestEffort"),
        ),
        (
            "/entries/0/replay/work",
            serde_json::json!("18446744073709551615"),
        ),
        (
            "/entries/0/replay",
            serde_json::json!({"status": "not_applicable"}),
        ),
        (
            "/entries/2/assumptions",
            serde_json::json!({"status": "not_applicable"}),
        ),
        (
            "/entries/2/assumptions/report/instance/scope/Order/0",
            serde_json::json!("UnrelatedParcel"),
        ),
        (
            "/entries/0/assumptions/report/groups/0/obligation_indices/0",
            serde_json::json!(999),
        ),
    ] {
        let mut changed = original.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        assert!(
            Inventory::decode(&serde_json::to_vec(&changed).unwrap()).is_err(),
            "accepted mutation at {pointer}"
        );
    }
    let mut repeated_binding = original.clone();
    let bindings = repeated_binding["entries"][2]["assumptions"]["report"]["instance"]["bindings"]
        .as_array_mut()
        .unwrap();
    bindings.push(bindings[0].clone());
    assert!(Inventory::decode(&serde_json::to_vec(&repeated_binding).unwrap()).is_err());
    let mut repeated = original.clone();
    repeated["entries"][1] = repeated["entries"][0].clone();
    repeated["entries"][1]["id"] = 2.into();
    assert!(Inventory::decode(&serde_json::to_vec(&repeated).unwrap()).is_err());
    let repeated_key =
        String::from_utf8(output.stdout)
            .unwrap()
            .replacen(r#""id":1"#, r#""id":1,"id":1"#, 1);
    assert!(repeated_key.contains(r#""id":1,"id":1"#));
    assert!(Inventory::decode(repeated_key.as_bytes()).is_err());
}

#[test]
fn inventory_decoder_accepts_mixed_query_kinds_and_incomplete_evidence() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let startup =
        include_str!("../../../examples/startup/startup.model").replace("exactly 4", "exactly 2");
    fs::write(root.join("startup.model"), startup).unwrap();
    let output = run(root, &["review", "inventory", "startup.model"]);
    // Unbound constants can leave the separate fairness inspection unresolved.
    assert!(matches!(output.status.code(), Some(0 | 3)), "{output:?}");
    let inventory = Inventory::decode(&output.stdout).unwrap();
    let verdicts = inventory.entries.iter().map(|entry| match &entry.check {
        Check::Checked { result } => result.verdict,
        unexpected => panic!("expected a checked result, got {unexpected:?}"),
    });
    assert_eq!(
        verdicts.collect::<Vec<_>>(),
        [
            Verdict::InstanceFound,
            Verdict::InstanceNotFound,
            Verdict::Found,
            Verdict::Holds,
            Verdict::Violation,
            Verdict::Holds,
            Verdict::Violation,
        ]
    );
    assert!(matches!(
        inventory.entries[2].replay,
        Replay::Verified { .. }
    ));
    assert!(matches!(
        inventory.entries[2].assumptions,
        Fairness::NotApplicable {}
    ));
    let cutoff = run(
        root,
        &["review", "inventory", "startup.model", "--work-limit", "0"],
    );
    assert_eq!(cutoff.status.code(), Some(3), "{cutoff:?}");
    assert!(Inventory::decode(&cutoff.stdout).is_ok());
}

#[test]
fn draft_preflight_reports_wrong_inventory_before_reproducing_checks() {
    let directory = fixture();
    let root = directory.path();
    let output = run(root, &["review", "inventory", "source.model"]);
    assert!(output.status.success(), "{output:?}");
    let original: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let check = |bytes: &[u8], limit: Option<&str>, expected: &str| {
        fs::write(root.join("inventory.json"), bytes).unwrap();
        let mut args = vec!["review", "draft", "source.model", "inventory.json"];
        if let Some(limit) = limit {
            args.extend(["--work-limit", limit]);
        }
        let rejected = run(root, &args);
        assert_eq!(rejected.status.code(), Some(2), "{rejected:?}");
        assert!(rejected.stdout.is_empty());
        let stderr = String::from_utf8(rejected.stderr).unwrap();
        assert!(stderr.contains(expected), "{stderr}");
    };
    check(b"{", None, "invalid saved review inventory");
    check(&output.stdout, Some("0"), "requires --work-limit ");
    let mut wrong_executable = original.clone();
    wrong_executable["header"]["executable_sha256"] = "0".repeat(64).into();
    check(
        &serde_json::to_vec(&wrong_executable).unwrap(),
        None,
        "different executable",
    );
    let mut missing_check = original;
    missing_check["entries"].as_array_mut().unwrap().pop();
    check(
        &serde_json::to_vec(&missing_check).unwrap(),
        None,
        "differs from the declared check inventory",
    );
}

#[test]
fn review_verification_retains_unresolved_fairness_alongside_definitive_checks() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let startup =
        include_str!("../../../examples/startup/startup.model").replace("exactly 4", "exactly 2");
    fs::write(root.join("startup.model"), startup).unwrap();
    let output = run(root, &["review", "inventory", "startup.model"]);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let inventory = Inventory::decode(&output.stdout).unwrap();
    assert!(matches!(
        &inventory.entries[5].check,
        Check::Checked { result } if result.verdict == Verdict::Holds
    ));
    assert!(matches!(
        &inventory.entries[5].assumptions,
        Fairness::Unresolved { .. }
    ));
    assert!(matches!(
        &inventory.entries[4].replay,
        Replay::Verified { .. }
    ));
    let markers = (1..=inventory.entries.len())
        .map(|id| format!("<!-- workbench-cite: {id} -->"))
        .collect::<Vec<_>>()
        .join("\n");
    write_review(root, &output.stdout, &markers);
    let verified = run(
        root,
        &[
            "review",
            "verify",
            "startup.model",
            "inventory.json",
            "review.md",
        ],
    );
    assert_eq!(verified.status.code(), Some(3), "{verified:?}");
    let text = String::from_utf8(verified.stdout).unwrap();
    assert!(text.contains("7 declared checks (7 cited)"));
    assert!(text.contains("Some evidence remains unresolved."));
}
