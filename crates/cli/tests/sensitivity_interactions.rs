use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const MODEL: &str = r"
model GuardInteractions {
    const checksSignature: Bool
    const checksEpoch: Bool
    const traffic: Bool
    var incorrectAdmission: Bool
    var rememberedDenied: Bool
    var mixedChecks: Bool
    init { not incorrectAdmission and not rememberedDenied and not mixedChecks }

    action admit() when traffic and not checksSignature and not checksEpoch and not incorrectAdmission {
        incorrectAdmission := true
    }
    action rememberDenied() when traffic and checksSignature and not checksEpoch and not rememberedDenied {
        rememberedDenied := true
    }
    action mixChecks() when traffic and checksSignature != checksEpoch and not mixedChecks {
        mixedChecks := true
    }

    invariant AdmissionSafe = not incorrectAdmission
    invariant CacheSafe = not rememberedDenied
    invariant ModesAgree = not mixedChecks
    scenario Active { bind checksSignature = true bind checksEpoch = true bind traffic = true }
    scenario Quiet extends Active { bind traffic = false }
}";

fn sensitivity(model: &Path, flags: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_model-workbench"))
        .arg("sensitivity")
        .arg(model)
        .args([
            "--scenario",
            "Quiet",
            "--scenario",
            "Active",
            "--property",
            "ModesAgree",
            "--property",
            "CacheSafe",
            "--property",
            "AdmissionSafe",
            "--rules",
            "checksSignature,checksEpoch",
            "--pairs",
        ])
        .args(flags)
        .output()
        .unwrap()
}

fn blocks(text: &str) -> [&str; 3] {
    let (_, explanations) = text
        .split_once("\n\nAdmissionSafe in Active (joint violation)\n")
        .unwrap();
    let (joint, rest) = explanations
        .split_once("\nCacheSafe in Active (masked violation)\n")
        .unwrap();
    let (masked_one, rest) = rest
        .split_once("\nModesAgree in Active (masked violation)\n")
        .unwrap();
    let (masked_both, _) = rest.split_once("Charged work ").unwrap();
    [joint, masked_one, masked_both]
}

#[test]
fn explains_the_exact_comparisons_and_replays_all_reported_failures() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("admission.model");
    fs::write(&model, MODEL).unwrap();
    let evidence = directory.path().join("trace files");
    fs::create_dir(&evidence).unwrap();
    let text = sensitivity(&model, &["--trace-dir", evidence.to_str().unwrap()]);
    assert_eq!(text.status.code(), Some(1), "{text:?}");
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(!text.contains("in Quiet ("), "{text}");
    let [joint, masked_one, masked_both] = blocks(&text);
    for (block, statuses, witness_files) in [
        (
            joint,
            ["Holds", "Holds", "Holds", "Violation"],
            &["003-000.trace.json"][..],
        ),
        (
            masked_one,
            ["Holds", "Violation", "Holds", "Holds"],
            &["001-001.trace.json"][..],
        ),
        (
            masked_both,
            ["Holds", "Violation", "Violation", "Holds"],
            &["001-002.trace.json", "002-002.trace.json"][..],
        ),
    ] {
        let labels = [
            "Baseline",
            "Remove checksEpoch",
            "Remove checksSignature",
            "Remove checksEpoch, checksSignature",
        ];
        for (label, status) in labels.into_iter().zip(statuses) {
            assert!(block.contains(&format!("  {label}\t{status}\n")), "{block}");
        }
        assert_eq!(
            block.matches("Counterexample verified").count(),
            witness_files.len()
        );
        for &trace in witness_files {
            let variant = format!("{}.model", &trace[..3]);
            assert!(block.contains(&format!("Model {:?}", evidence.join(&variant))));
            assert!(block.contains(&format!("Trace {:?}", evidence.join(trace))));
            let replayed = Command::new(env!("CARGO_BIN_EXE_model-workbench"))
                .arg("replay")
                .arg(evidence.join(variant))
                .arg(evidence.join(trace))
                .output()
                .unwrap();
            assert!(replayed.status.success(), "{replayed:?}");
            assert!(String::from_utf8_lossy(&replayed.stdout).contains("verdict=valid-replay"));
        }
    }
}

#[test]
fn evidence_publication_failure_does_not_claim_a_saved_trace() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("admission.model");
    fs::write(&model, MODEL).unwrap();
    let evidence = directory.path().join("collisions");
    fs::create_dir(&evidence).unwrap();
    let collision = evidence.join("003-000.trace.json");
    fs::write(&collision, b"existing trace").unwrap();

    let unsaved = sensitivity(&model, &[]);
    assert_eq!(unsaved.status.code(), Some(1), "{unsaved:?}");
    let unsaved = String::from_utf8(unsaved.stdout).unwrap();
    let [joint, ..] = blocks(&unsaved);
    assert!(joint.contains("Counterexample verified. Use --trace-dir to save it."));

    let failed = sensitivity(&model, &["--trace-dir", evidence.to_str().unwrap()]);
    assert_eq!(failed.status.code(), Some(2), "{failed:?}");
    assert_eq!(fs::read(collision).unwrap(), b"existing trace");
    let failed = String::from_utf8(failed.stdout).unwrap();
    let [joint, ..] = blocks(&failed);
    assert!(
        joint.contains("Counterexample verified. Saving failed."),
        "{joint}"
    );
    assert!(!joint.contains("    Model") && !joint.contains("    Trace"));

    let cutoff = sensitivity(&model, &["--work-limit", "0"]);
    assert_eq!(cutoff.status.code(), Some(3), "{cutoff:?}");
    let cutoff = String::from_utf8(cutoff.stdout).unwrap();
    assert!(!cutoff.contains("in Active (") && !cutoff.contains("Counterexample verified"));
}

#[test]
fn a_violation_with_incomplete_replay_keeps_its_interaction_but_has_no_link() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("admission.model");
    fs::write(&model, MODEL).unwrap();
    let full = sensitivity(&model, &["--json"]);
    assert_eq!(full.status.code(), Some(1), "{full:?}");
    let report: serde_json::Value = serde_json::from_slice(&full.stdout).unwrap();
    let rows = report["rows"].as_array().unwrap();
    let count = |value: &serde_json::Value| value.as_str().unwrap().parse::<u64>().unwrap();
    let charged = |cell: &serde_json::Value| {
        let replay = &cell["evidence"]["work"];
        count(&cell["work"]) + if replay.is_null() { 0 } else { count(replay) }
    };
    let prefix = rows[..3]
        .iter()
        .flat_map(|row| row["cells"].as_array().unwrap());
    let prefix_work: u64 = prefix.clone().map(charged).sum();
    let pair = &rows[3]["cells"][0];
    assert_eq!(pair["property"], "AdmissionSafe");
    assert_eq!(pair["evidence"]["status"], "verified");
    assert!(count(&pair["evidence"]["work"]) > 0);
    let limit = prefix_work + count(&pair["work"]);
    let cap = prefix.map(charged).max().unwrap().max(charged(pair));
    assert!(
        cap > 0 && limit / cap >= 2,
        "the partial replay must fund parallel cells"
    );
    let limit = limit.to_string();
    let cap = cap.to_string();
    let flags = ["--work-limit", &limit, "--cell-work-limit", &cap];
    let partial = sensitivity(&model, &flags);
    let parallel = sensitivity(&model, &[flags.as_slice(), &["--jobs", "4"]].concat());
    assert_eq!(parallel.status, partial.status, "{parallel:?}");
    assert_eq!(parallel.stdout, partial.stdout);
    assert_eq!(parallel.stderr, partial.stderr);
    assert_eq!(partial.status.code(), Some(1), "{partial:?}");
    let text = String::from_utf8(partial.stdout).unwrap();
    let (_, joint) = text
        .split_once("\nAdmissionSafe in Active (joint violation)\n")
        .unwrap();
    let joint = joint.split("\n\n").next().unwrap();
    assert!(
        joint.contains("Counterexample verification incomplete"),
        "{joint}"
    );
    assert!(!joint.contains("Counterexample verified") && !joint.contains("    Trace"));
}
