use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

struct TestDirectory(std::path::PathBuf);

impl TestDirectory {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = env::temp_dir().join(format!(
            "model-workbench-mutation-matrix-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn inbox_matrix(output: &Path, limit: u64) -> Matrix {
    let source = format!(
        "{}{DECLARATIONS}}}\n",
        SOURCE.trim_end().strip_suffix('}').unwrap()
    );
    measure(
        &prepare(&source).unwrap(),
        serde_json::from_str(MANIFEST).unwrap(),
        output,
        limit,
    )
    .unwrap()
}

#[test]
fn fair_lock_mutation_exposes_the_duplicate_alice_guarantee() {
    use model_workbench::{Atom, Outcome, Value, check, replay};

    let document = prepare(include_str!(
        "../../../../examples/fair-lock/coverage-controls.model"
    ))
    .unwrap();
    let directory = TestDirectory::new();
    let manifest = serde_json::from_str(include_str!(
        "../../../../examples/fair-lock/coverage-mutations.json"
    ))
    .unwrap();
    let matrix = measure(&document, manifest, &directory.0, DEFAULT_WORK_LIMIT).unwrap();
    assert!(matrix.complete());
    let [mutation] = matrix.mutations.as_slice() else {
        panic!("expected exactly one Fair Lock mutation");
    };
    assert_eq!(mutation.reference_activation.outcome, "unreachable");
    assert_eq!(mutation.mutant_activation.outcome, "found");
    let [full, duplicate, safety] = mutation.properties.as_slice() else {
        panic!("expected progress and safety controls");
    };
    assert_eq!(full.property, "NoStarvation");
    assert_eq!(full.score, Score::Detected);
    assert_eq!(duplicate.property, "AliceTwice");
    assert_eq!(duplicate.score, Score::Survived);
    assert_eq!(safety.property, "MutualExclusion");
    assert_eq!(safety.score, Score::Survived);

    let bytes = full.mutant.trace.as_deref().unwrap();
    replay(&document, bytes, None).unwrap();
    let artifact: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    let bob = Value::Atom(Atom {
        sort: "Client".into(),
        name: "bob".into(),
    });
    let grounding = &artifact["payload"]["lasso"]["grounding"];
    assert_eq!(
        grounding,
        &serde_json::json!([{ "name": "c", "value": bob }])
    );

    // Reaching Bob's critical phase requires the removed grounded edge.
    let reference = check(&document, "Strong", "BobCritical", None).unwrap();
    assert_eq!(reference.outcome, Outcome::Found);
    let witness = reference.witness.unwrap();
    assert_eq!(witness.steps[0].action, "request");
    let acquire = &witness.steps[1];
    assert_eq!(acquire.action, "acquire");
    assert_eq!(acquire.arguments[0].value, bob);
    let mutant = check(&document, "BobBlocked", "BobCritical", None).unwrap();
    assert_eq!(mutant.outcome, Outcome::Unreachable);
    assert_eq!((mutant.stats.states, mutant.stats.named_edges), (6, 9));
}

#[test]
fn durable_inbox_controls_score_and_retain_the_original_traces() {
    let directory = TestDirectory::new();
    let matrix = inbox_matrix(&directory.0, DEFAULT_WORK_LIMIT);
    for (mutation, scores) in matrix.mutations.iter().zip([
        [Score::Detected, Score::Survived, Score::Survived],
        [Score::Detected, Score::Survived, Score::Survived],
        [Score::Survived, Score::Detected, Score::Survived],
    ]) {
        assert_eq!(mutation.reference_activation.outcome, "unreachable");
        assert_eq!(mutation.mutant_activation.outcome, "found");
        assert_eq!(mutation.properties.len(), scores.len());
        for (cell, expected) in mutation.properties.iter().zip(scores) {
            assert_eq!(cell.score, expected, "{}/{}", mutation.id, cell.property);
            if expected == Score::Detected {
                let bytes = fs::read(
                    directory
                        .0
                        .join(&mutation.id)
                        .join(format!("{}-mutant.json", cell.property)),
                )
                .unwrap();
                assert_eq!(cell.mutant.trace.as_deref(), Some(bytes.as_slice()));
                let expected_path = if cell.property == "AtMostOnce" {
                    "blocked"
                } else {
                    "no_violation_on_path"
                };
                assert_eq!(cell.contrast.as_deref(), Some(expected_path));
            }
        }
    }
    assert_eq!(matrix.mutations.len(), 3);
    assert!(matrix.known_work.parse::<u64>().unwrap() <= DEFAULT_WORK_LIMIT);
}

#[test]
fn zero_budget_leaves_all_cells_inconclusive() {
    let directory = TestDirectory::new();
    let matrix = inbox_matrix(&directory.0, 0);
    assert_eq!(matrix.known_work, "0");
    for mutation in matrix.mutations {
        assert_eq!(mutation.reference_activation.outcome, "cutoff");
        assert_eq!(mutation.mutant_activation.outcome, "cutoff");
        for cell in mutation.properties {
            assert_eq!(cell.score, Score::Inconclusive);
            assert!(cell.contrast.is_none());
        }
    }
}

#[test]
fn missing_property_keeps_the_other_cells() {
    let directory = TestDirectory::new();
    let source = format!(
        "{}{DECLARATIONS}}}\n",
        SOURCE.trim_end().strip_suffix('}').unwrap()
    );
    let document = prepare(&source).unwrap();
    let mut manifest: Manifest = serde_json::from_str(MANIFEST).unwrap();
    manifest.mutations.truncate(1);
    manifest.properties.insert(0, "UnknownProperty".into());
    let matrix = measure(&document, manifest, &directory.0, DEFAULT_WORK_LIMIT).unwrap();
    let cells = &matrix.mutations[0].properties;
    assert_eq!(cells[0].score, Score::Inconclusive);
    assert!(cells[0].reference.reason.is_some());
    assert!(cells[0].mutant.reason.is_some());
    assert_eq!(cells[1].score, Score::Detected);
    assert!(!matrix.complete());
}

#[test]
fn contrast_cutoff_keeps_the_detection_but_marks_the_run_incomplete() {
    let source = format!(
        "{}{DECLARATIONS}}}\n",
        SOURCE.trim_end().strip_suffix('}').unwrap()
    );
    let document = prepare(&source).unwrap();
    let run = |limit| {
        let directory = TestDirectory::new();
        let mut manifest: Manifest = serde_json::from_str(MANIFEST).unwrap();
        manifest.mutations.truncate(1);
        manifest.properties.truncate(1);
        measure(&document, manifest, &directory.0, limit).unwrap()
    };
    let full = run(DEFAULT_WORK_LIMIT);
    let exact: u64 = full.known_work.parse().unwrap();
    assert!(full.complete());
    assert_eq!(
        full.mutations[0].properties[0].contrast.as_deref(),
        Some("blocked")
    );
    let limited = run(exact - 1);
    let cell = &limited.mutations[0].properties[0];
    assert_eq!(cell.score, Score::Detected);
    assert_eq!(cell.contrast.as_deref(), Some("cutoff"));
    assert!(!limited.complete());
}

#[test]
fn changing_fairness_does_not_count_as_detecting_a_policy_fault() {
    let directory = TestDirectory::new();
    let document = prepare(
        r#"
model FairnessControl {
  const flag: Bool
  var done: Bool
  init { not done }
  action finish() when not done { done := true }
  predicate Fault = flag
  temporal Progress = always((not done) implies eventually(done))
  scenario Reference {
    bind flag = false
    assume weak_fair(finish())
  }
  scenario Changed { bind flag = true }
  find reachable Fault in Reference
  find reachable Fault in Changed
  check Progress in Reference
  check Progress in Changed
}
"#,
    )
    .unwrap();
    let manifest = Manifest {
        reference: "Reference".into(),
        changed_binding: "flag".into(),
        properties: vec!["Progress".into()],
        mutations: vec![Mutation {
            id: "changed".into(),
            scenario: "Changed".into(),
            activation: "Fault".into(),
        }],
    };
    let matrix = measure(&document, manifest, &directory.0, DEFAULT_WORK_LIMIT).unwrap();
    let cell = &matrix.mutations[0].properties[0];
    assert_eq!(cell.reference.outcome, "holds");
    assert_eq!(cell.mutant.outcome, "violation");
    assert_eq!(cell.score, Score::Inconclusive);
    assert_eq!(
        cell.reason.as_deref(),
        Some("mutation also changes grounded fairness obligations")
    );
    assert!(!matrix.complete());
}

#[test]
fn missing_middle_activation_keeps_other_mutations_and_resolves_the_scope() {
    let directory = TestDirectory::new();
    let prefix = SOURCE.trim_end().strip_suffix('}').unwrap();
    let declarations = DECLARATIONS.replace(
        "  find reachable DedupLossActivated in Forgotten expect found\n",
        "",
    );
    assert_ne!(declarations, DECLARATIONS);
    let document = prepare(&format!("{prefix}{declarations}}}\n")).unwrap();
    let manifest = serde_json::from_str(MANIFEST).unwrap();
    let matrix = measure(&document, manifest, &directory.0, DEFAULT_WORK_LIMIT).unwrap();
    assert_eq!(matrix.mutations.len(), 3);
    assert_eq!(matrix.mutations[0].properties[0].score, Score::Detected);
    let forgotten = &matrix.mutations[1];
    assert!(forgotten.mutant_instance.is_some());
    assert_eq!(forgotten.reference_activation.outcome, "unreachable");
    assert_eq!(forgotten.mutant_activation.outcome, "error");
    assert!(forgotten.mutant_activation.reason.is_some());
    assert!(
        forgotten
            .properties
            .iter()
            .all(|cell| cell.score == Score::Inconclusive)
    );
    assert_eq!(matrix.mutations[2].properties[1].score, Score::Detected);
    assert!(!matrix.complete());
}
