use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use model_workbench_protocol::{
    check::v2::Verdict,
    contrast::{
        distinguish_temporal::Report,
        v1::{Disposition, ReportStatus},
    },
    review::comparison::{ComparisonInventory, TemporalOutcome},
};
use serde_json::Value;
use sha2::{Digest, Sha256};

const MODEL: &str = include_str!("../../../examples/outcome-inventory/service_desk_closure.model");

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn run(root: &Path, arguments: &[&str], code: i32) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .current_dir(root)
        .args(arguments)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    output
}

fn contrast(root: &Path, alternative: &str, work: &str, extra: &[&str], code: i32) -> Vec<u8> {
    let command = [
        "contrast",
        "desk.model",
        "--mode",
        "distinguish-temporal",
        "--property",
        "NextCustomerServed",
        "--baseline",
        "TryFirst",
        "--alternative",
        alternative,
        "--work-limit",
        work,
        "--prefix-limit",
        "1",
        "--loop-limit",
        "2",
        "--json",
    ];
    run(root, &[command.as_slice(), extra].concat(), code).stdout
}

#[test]
fn reproducible_review_separates_the_temporal_distinction_and_the_cutoff() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(root.join("desk.model"), MODEL).unwrap();
    // A report with published trace metadata can be reproduced without rewriting those files.
    fs::write(
        root.join("distinct.json"),
        contrast(root, "Flexible", "5000000", &["--trace-dir", "traces"], 0),
    )
    .unwrap();
    fs::write(
        root.join("limit.json"),
        contrast(root, "Flexible", "5000000", &["--value-limit", "0"], 3),
    )
    .unwrap();
    let trace = fs::read(root.join("traces/01-baseline.trace.json")).unwrap();
    let both = [
        "--temporal-comparison",
        "distinct.json",
        "--temporal-comparison",
        "limit.json",
    ];
    let inventory = run(
        root,
        &[&["review", "inventory", "desk.model"][..], &both].concat(),
        3,
    );
    let report = ComparisonInventory::decode(&inventory.stdout).unwrap();
    assert_eq!(
        report.temporal_comparisons[0].report_sha256,
        digest(&fs::read(root.join("distinct.json")).unwrap())
    );
    assert_eq!(report.entries.len(), 2);
    assert!(report.recordings.is_empty());
    assert_eq!(report.temporal_comparisons[0].id, 3);
    assert!(matches!(
        report.temporal_comparisons[0].outcome,
        TemporalOutcome::Distinguished {
            disposition: Disposition::ExcludedByFairness,
            verification: ReportStatus::Complete,
            alternative_verdict: Some(Verdict::Violation),
        }
    ));
    assert_eq!(report.temporal_comparisons[1].id, 4);
    assert!(matches!(
        report.temporal_comparisons[1].outcome,
        TemporalOutcome::Cutoff { .. }
    ));
    fs::write(root.join("inventory.json"), &inventory.stdout).unwrap();
    let draft = run(
        root,
        &[
            &["review", "draft", "desk.model", "inventory.json"][..],
            &both,
        ]
        .concat(),
        3,
    );
    let text = String::from_utf8(draft.stdout).unwrap();
    assert!(text.contains("## Temporal comparison 3"));
    assert!(text.contains("## Temporal comparison 4"));
    let digest = digest(&inventory.stdout);
    let body = format!(
        "<!-- workbench-inventory: {digest} -->\n\n\
         <!-- workbench-cite: 1 -->\n<!-- workbench-cite: 2 -->\n<!-- workbench-cite: 3 -->\n"
    );
    fs::write(root.join("review.md"), &body).unwrap();
    let verify = [
        "review",
        "verify",
        "desk.model",
        "inventory.json",
        "review.md",
    ];
    let missing = run(root, &[verify.as_slice(), &both].concat(), 2);
    assert!(String::from_utf8_lossy(&missing.stderr).contains("does not account for check 4"));
    fs::write(
        root.join("review.md"),
        format!("{body}<!-- workbench-cite: 4 -->\n"),
    )
    .unwrap();
    let verified = run(root, &[verify.as_slice(), &both].concat(), 3);
    assert!(String::from_utf8_lossy(&verified.stdout).contains("2 temporal comparisons (4 cited)"));
    use model_workbench_protocol::review::verification::{
        Disposition as CitationDisposition, ItemKind, Status, Verification,
    };
    fs::write(
        root.join("review.md"),
        format!("{body}<!-- workbench-omit: 4 No definitive result -->\n"),
    )
    .unwrap();
    let json = run(root, &[verify.as_slice(), &both, &["--json"]].concat(), 3);
    let receipt = Verification::decode(&json.stdout).unwrap();
    assert_eq!(receipt.status, Status::Unresolved);
    assert_eq!(receipt.items[3].kind, ItemKind::TemporalComparison);
    assert_eq!(receipt.items[3].disposition, CitationDisposition::Omitted);
    assert_eq!(
        fs::read(root.join("traces/01-baseline.trace.json")).unwrap(),
        trace
    );
    let swapped = [
        "--temporal-comparison",
        "limit.json",
        "--temporal-comparison",
        "distinct.json",
    ];
    let wrong = run(root, &[verify.as_slice(), &swapped].concat(), 2);
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("same temporal comparisons in order"));
    let mut respaced = fs::read(root.join("distinct.json")).unwrap();
    respaced.push(b' ');
    fs::write(root.join("distinct.json"), &respaced).unwrap();
    let changed = run(root, &[verify.as_slice(), &both].concat(), 2);
    assert!(
        String::from_utf8_lossy(&changed.stderr).contains("same temporal comparisons in order")
    );

    // Structurally coherent progress from the same model still needs reproduction.
    let mut forged: Value =
        serde_json::from_slice(&fs::read(root.join("distinct.json")).unwrap()).unwrap();
    let shared = forged["progress"]["shared_lassos"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    forged["progress"]["shared_lassos"] = (shared + 1).to_string().into();
    let bytes = serde_json::to_vec(&forged).unwrap();
    Report::decode(&bytes).unwrap();
    fs::write(root.join("forged.json"), bytes).unwrap();
    let invalid = run(
        root,
        &[
            "review",
            "inventory",
            "desk.model",
            "--temporal-comparison",
            "forged.json",
        ],
        2,
    );
    assert!(
        String::from_utf8_lossy(&invalid.stderr)
            .contains("differs from independently reproduced evidence")
    );
}

#[test]
fn same_scenario_bounds_and_an_incomplete_alternative_are_usable_evidence() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(root.join("desk.model"), MODEL).unwrap();
    for (alternative, work, code) in [("TryFirst", "5000000", 0), ("Flexible", "1544", 3)] {
        fs::write(
            root.join("contrast.json"),
            contrast(root, alternative, work, &[], code),
        )
        .unwrap();
        let receipt = run(
            root,
            &[
                "review",
                "inventory",
                "desk.model",
                "--temporal-comparison",
                "contrast.json",
            ],
            code,
        );
        let report = ComparisonInventory::decode(&receipt.stdout).unwrap();
        let [evidence] = report.temporal_comparisons.as_slice() else {
            panic!("expected one comparison")
        };
        if code == 0 {
            assert!(matches!(
                evidence.outcome,
                TemporalOutcome::BoundsReached {}
            ));
            assert_eq!(evidence.baseline, evidence.alternative);
        } else {
            assert!(matches!(
                evidence.outcome,
                TemporalOutcome::Distinguished {
                    disposition: Disposition::ExcludedByFairness,
                    verification: ReportStatus::Cutoff,
                    alternative_verdict: Some(Verdict::Cutoff),
                }
            ));
        }
        fs::write(root.join("inventory.json"), receipt.stdout).unwrap();
        run(
            root,
            &[
                "review",
                "draft",
                "desk.model",
                "inventory.json",
                "--temporal-comparison",
                "contrast.json",
            ],
            code,
        );
    }
}

#[test]
fn a_bounded_review_stays_unresolved_when_an_alternative_loop_is_open() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(
        root.join("pulse.model"),
        r#"model Pulse {
          const toggles: Bool
          var bit: Bool
          init { not bit }
          action pulse() when true { bit := if toggles then not bit else bit }
          temporal Progress = always(true implies eventually(false))
          scenario Fixed { bind toggles = false }
          scenario Toggle { bind toggles = true }
          check Progress in Fixed expect violation
          check Progress in Toggle expect violation
        }"#,
    )
    .unwrap();
    let contrast = run(
        root,
        &[
            "contrast",
            "pulse.model",
            "--mode",
            "distinguish-temporal",
            "--property",
            "Progress",
            "--baseline",
            "Fixed",
            "--alternative",
            "Toggle",
            "--prefix-limit",
            "0",
            "--loop-limit",
            "1",
            "--json",
        ],
        0,
    );
    let report = Report::decode(&contrast.stdout).unwrap();
    let progress = report.progress.unwrap();
    // Implicit stutter closes on both sides. A named pulse closes only
    // in Fixed because Toggle changes the bit on the same call.
    assert_eq!(progress.shared_lassos.0, 1);
    assert_eq!(progress.open_alternatives.0, 1);
    fs::write(root.join("contrast.json"), &contrast.stdout).unwrap();
    let attachment = ["--temporal-comparison", "contrast.json"];
    let inventory = run(
        root,
        &[&["review", "inventory", "pulse.model"][..], &attachment].concat(),
        3,
    );
    let report = ComparisonInventory::decode(&inventory.stdout).unwrap();
    assert!(matches!(
        report.temporal_comparisons[0].outcome,
        TemporalOutcome::BoundsReached {}
    ));
    fs::write(root.join("inventory.json"), &inventory.stdout).unwrap();

    let draft = run(
        root,
        &[
            &["review", "draft", "pulse.model", "inventory.json"][..],
            &attachment,
        ]
        .concat(),
        3,
    );
    assert!(
        String::from_utf8_lossy(&draft.stdout)
            .contains("Temporal comparison 3 left 1 alternative loop open.")
    );
    fs::write(
        root.join("review.md"),
        format!(
            "<!-- workbench-inventory: {} -->\n\n\
             <!-- workbench-cite: 1 -->\n\
             <!-- workbench-cite: 2 -->\n\
             <!-- workbench-omit: 3 Needs further analysis -->\n",
            digest(&inventory.stdout)
        ),
    )
    .unwrap();
    let verify = [
        "review",
        "verify",
        "pulse.model",
        "inventory.json",
        "review.md",
    ];
    let verified = run(root, &[verify.as_slice(), &attachment].concat(), 3);
    assert!(
        String::from_utf8_lossy(&verified.stdout)
            .contains("Temporal comparison 3 left 1 alternative loop open.")
    );
    let json = run(
        root,
        &[verify.as_slice(), &attachment, &["--json"]].concat(),
        3,
    );
    let receipt =
        model_workbench_protocol::review::verification::Verification::decode(&json.stdout).unwrap();
    assert_eq!(
        receipt.status,
        model_workbench_protocol::review::verification::Status::Unresolved
    );
}

#[test]
fn mixed_temporal_and_recording_attachments_keep_disjoint_citation_positions() {
    use serde_json::json;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let source = MODEL.replace("  check NextCustomerServed in TryFirst",
        "  invariant HasPhase = phase == phase\n  check HasPhase in TryFirst expect holds\n  check NextCustomerServed in TryFirst");
    fs::write(root.join("desk.model"), &source).unwrap();
    fs::write(
        root.join("contrast.json"),
        contrast(root, "Flexible", "5000000", &[], 0),
    )
    .unwrap();

    let mapping = serde_json::to_vec(&json!({
        "schema":"model-workbench/observation-mapping/v1",
        "revision":"desk/1",
        "fields":[{"field":"phase","required":true}],
        "commands":[{"command":"close","parameters":[],"alternatives":[{
            "action":"closeDesk","when":[],"arguments":[],"reply":{"kind":"literal","value":"closed"}
        }]}]
    })).unwrap();
    fs::write(root.join("mapping.json"), &mapping).unwrap();
    let phase = |name| json!([{"name":"phase","value":{"kind":"atom","value":{"sort":"DeskPhase","name":name}}}]);
    let recording = json!({
        "schema":"model-workbench/recording/v1",
        "source_sha256":digest(source.as_bytes()),
        "scenario":"TryFirst", "property":"HasPhase",
        "instance":{
            "scope":{"DeskPhase":["Waiting","TryingKey","Closed","Served"]},
            "bindings":[{"name":"canDeferDuringAttempt","value":{"kind":"bool","value":false}}]
        },
        "implementation_revision":"observed desk", "mapping_revision":"desk/1",
        "mapping_sha256": digest(&mapping),
        "initial":phase("Waiting"),
        "steps":[{"command":"close","arguments":[],"reply":"closed","destination":phase("Closed")}],
        "completion":"complete"
    });
    fs::write(
        root.join("recording.json"),
        serde_json::to_vec(&recording).unwrap(),
    )
    .unwrap();
    let attachments = [
        "--temporal-comparison",
        "contrast.json",
        "--recording",
        "TryFirst",
        "mapping.json",
        "recording.json",
    ];
    let inventory = run(
        root,
        &[&["review", "inventory", "desk.model"][..], &attachments].concat(),
        0,
    );
    let decoded = ComparisonInventory::decode(&inventory.stdout).unwrap();
    assert_eq!(decoded.entries.len(), 3);
    assert_eq!(decoded.recordings[0].id, 4);
    assert_eq!(decoded.temporal_comparisons[0].id, 5);
    fs::write(root.join("inventory.json"), inventory.stdout).unwrap();
    let draft = run(
        root,
        &[
            &["review", "draft", "desk.model", "inventory.json"][..],
            &attachments,
        ]
        .concat(),
        0,
    );
    let text = String::from_utf8(draft.stdout).unwrap();
    assert!(text.find("## Recording 4").unwrap() < text.find("## Temporal comparison 5").unwrap());

    let scope = ["--property", "HasPhase"];
    let inventory = run(
        root,
        &[
            &["review", "inventory", "desk.model"][..],
            &scope,
            &attachments,
        ]
        .concat(),
        0,
    );
    let decoded =
        model_workbench_protocol::review::scoped::ScopedInventory::decode(&inventory.stdout)
            .unwrap();
    assert_eq!(decoded.entries.len(), 1);
    assert_eq!(decoded.recordings[0].id, 2);
    assert_eq!(decoded.temporal_comparisons[0].id, 3);
    fs::write(root.join("inventory.json"), &inventory.stdout).unwrap();
    let draft = run(
        root,
        &[
            &["review", "draft", "desk.model", "inventory.json"][..],
            &scope,
            &attachments,
        ]
        .concat(),
        0,
    );
    let text = String::from_utf8(draft.stdout).unwrap();
    assert!(text.contains("Selected 1 of 3 declared checks."));
    fs::write(
        root.join("scoped.md"),
        text.replace("workbench-pending:", "workbench-cite:"),
    )
    .unwrap();
    let verified = run(
        root,
        &[
            &[
                "review",
                "verify",
                "desk.model",
                "inventory.json",
                "scoped.md",
                "--json",
            ][..],
            &scope,
            &attachments,
        ]
        .concat(),
        0,
    );
    use model_workbench_protocol::review::verification::{ItemKind, Verification};
    let receipt = Verification::decode(&verified.stdout).unwrap();
    assert_eq!(
        receipt
            .items
            .iter()
            .map(|item| item.kind)
            .collect::<Vec<_>>(),
        [
            ItemKind::Check,
            ItemKind::Recording,
            ItemKind::TemporalComparison
        ],
    );
}
