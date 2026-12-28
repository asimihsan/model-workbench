mod paging;
mod solution_sets;

use super::*;
use crate::{Value, check_instance, decode_instance, enumerate_instances, prepare};
use proptest::prelude::*;

const SOURCE: &str = r"
model Plans {
  sig Worker
  const first: Bool
  const second: Bool
  const reviewer: Worker
  const guests: Set<Worker>
  const ready: TotalMap<Worker, Bool>
  const backup: TotalMap<Worker, Worker>
  predicate P = first or second
  predicate All = true
  predicate Absent = false
  scenario S { scope Worker = {a, b} bind reviewer = a bind second = false }
  scenario Fixed extends S {
    bind first = true
    bind guests = {}
    bind ready = {a: false, b: false}
    bind backup = {a: a, b: a}
  }
  find instance P in S
  find instance P in Fixed
  find instance All in S
  find instance Absent in S
}
";

fn cap(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

#[test]
fn preserves_labels_scope_pins_and_completeness() {
    let doc = prepare(SOURCE).unwrap();
    let expected = enumerate_instances(&doc, "S", "P", None, cap(128), None).unwrap();
    let actual = enumerate_owned_study(&doc, "S", "P", cap(128), 2_000_000).unwrap();
    assert_eq!(actual.status, EnumerationStatus::Exhausted);
    assert_eq!(expected.status, EnumerationStatus::Exhausted);
    assert_eq!(actual.artifacts.len(), 64);
    assert_eq!(actual.blocking_literals, 64 * 7);
    let expected = expected
        .artifacts
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>();
    let observed = actual
        .artifacts
        .iter()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(observed.len(), actual.artifacts.len());
    assert_eq!(observed, expected);
    for artifact in actual.artifacts {
        let pin = decode_instance(&doc, &artifact).unwrap();
        assert_eq!(
            check_instance(&doc, "S", "P", &pin, None).unwrap().outcome,
            Outcome::InstanceFound
        );
    }
    let fixed = enumerate_owned_study(&doc, "Fixed", "P", cap(1), 100_000).unwrap();
    assert_eq!(fixed.status, EnumerationStatus::Exhausted);
    assert_eq!(fixed.artifacts.len(), 1);
    assert_eq!(fixed.blocking_literals, 0);
}

#[test]
fn distinguishes_another_match_exhaustion_and_cutoff() {
    let doc = prepare(SOURCE).unwrap();
    let first = enumerate_owned_study(&doc, "S", "P", cap(2), 2_000_000).unwrap();
    assert_eq!(first.status, EnumerationStatus::More);
    assert_eq!(first.artifacts.len(), 2);
    assert_eq!(first.solves, 3);
    let exact = enumerate_owned_study(&doc, "S", "P", cap(2), first.work_used()).unwrap();
    assert_eq!(exact.status, EnumerationStatus::More);
    assert_eq!(exact.artifacts, first.artifacts);
    let cutoff = enumerate_owned_study(&doc, "S", "P", cap(2), first.work_used() - 1).unwrap();
    assert_eq!(cutoff.status, EnumerationStatus::Cutoff);
    assert!(!cutoff.artifacts.is_empty());
    assert!(first.artifacts.starts_with(&cutoff.artifacts));

    let no_match = enumerate_owned_study(&doc, "S", "Absent", cap(1), 100_000).unwrap();
    assert_eq!(no_match.status, EnumerationStatus::Exhausted);
    assert_eq!(no_match.solves, 2);
    assert!(no_match.artifacts.is_empty());
    let document =
        prepare(&SOURCE.replace("  predicate P", "  fact Impossible = false\n  predicate P"))
            .unwrap();
    let no_facts = enumerate_owned_study(&document, "S", "P", cap(1), 100_000).unwrap();
    assert_eq!(no_facts.status, EnumerationStatus::NoInstance);
    assert!(no_facts.artifacts.is_empty());
}

#[test]
fn exact_width_can_advance_while_a_wider_block_reports_cutoff() {
    let source = "model Wide {
        sig Item
        const members: Set<Item>
        predicate All = true
        scenario S { scope Item = exactly 256 }
        find instance All in S
    }";
    let exact = prepare(source).unwrap();
    let result = enumerate_owned_study(&exact, "S", "All", cap(1), 500_000).unwrap();
    assert_eq!(result.artifacts.len(), 1);
    assert_eq!(result.blocking_literals, 256);
    assert_eq!(result.status, EnumerationStatus::More);

    let wide = prepare(&source.replace("exactly 256", "exactly 257")).unwrap();
    let result = enumerate_owned_study(&wide, "S", "All", cap(1), 500_000).unwrap();
    assert_eq!(result.artifacts.len(), 1);
    assert_eq!(result.blocking_literals, 0);
    assert_eq!(result.status, EnumerationStatus::Cutoff);

    let page = enumerate_owned_page(&wide, "S", "All", None, cap(1), u64::MAX).unwrap();
    assert_eq!(page.report.artifacts, result.artifacts);
    assert_eq!(page.report.status, EnumerationStatus::Cutoff);
    assert_eq!(page.report.cutoff, Some(OwnedEnumerationCutoff::Blocking));
    assert!(page.next_cursor.is_none());

    let error = enumerate_owned_study(&exact, "S", "All", cap(129), 500_000).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
}

#[test]
fn empty_pages_require_certified_absence_or_inconsistent_facts() {
    let legal = prepare(SOURCE).unwrap();
    let impossible =
        prepare(&SOURCE.replace("  predicate P", "  fact Impossible = false\n  predicate P"))
            .unwrap();
    for (document, property, terminal) in [
        (&legal, "Absent", EnumerationStatus::Exhausted),
        (&impossible, "P", EnumerationStatus::NoInstance),
    ] {
        let report = enumerate_owned_study(document, "S", property, cap(1), 100_000).unwrap();
        assert_eq!(report.status, terminal);
        assert!(report.proof_work > 0);
        assert!(report.artifacts.is_empty());
        let exact = report.work_used();
        let incomplete = enumerate_owned_study(document, "S", property, cap(1), exact - 1).unwrap();
        assert_eq!(incomplete.status, EnumerationStatus::Cutoff);
        assert!(incomplete.artifacts.is_empty());
        for budget in [exact, exact + 1] {
            let report = enumerate_owned_study(document, "S", property, cap(1), budget).unwrap();
            assert_eq!(report.status, terminal);
            assert_eq!(report.work_used(), exact);
        }
    }
}

#[test]
fn blocks_source_values_even_with_a_free_auxiliary_solver_variable() {
    let doc = prepare(
        "model Flags {
        const flag: Bool
        predicate All = true
        scenario S {}
        find instance All in S
    }",
    )
    .unwrap();
    let mut formula = crate::satisfiability::compile(&doc, "S", "All").unwrap();
    formula.variables += 1;
    let page = enumerate_formula(&formula, &doc, "Flags", "S", 2, 100_000).unwrap();
    assert_eq!(page.status, EnumerationStatus::Exhausted);
    assert_eq!(page.solves, 3);
    assert_eq!(page.blocking_literals, 2);
    let flags: Vec<_> = page
        .artifacts
        .iter()
        .map(|artifact| {
            decode_instance(&doc, artifact).unwrap().bindings[0]
                .value
                .clone()
        })
        .collect();
    assert_eq!(flags.len(), 2);
    assert!(flags.contains(&Value::Bool(false)));
    assert!(flags.contains(&Value::Bool(true)));
}

#[test]
fn residual_proof_fails_when_the_last_blocker_is_removed() {
    let doc = prepare(SOURCE).unwrap();
    let formula = crate::satisfiability::compile(&doc, "Fixed", "P").unwrap();
    let mut clauses = formula.clauses.clone();
    clauses.push(vec![formula.target]);
    let unblocked = bounded_formula(formula.variables as usize, &clauses).unwrap();
    // The one fully pinned assignment has an empty blocker.
    clauses.push(Vec::new());
    let blocked = bounded_formula(formula.variables as usize, &clauses).unwrap();
    let (report, _) = run_formula(&formula, &doc, "Plans", "Fixed", 1, 0, None).unwrap();
    let mut study = Study {
        formula: &formula,
        document: &doc,
        model: "Plans",
        scenario: "Fixed",
        work_limit: 100_000,
        report,
        artifact_bytes: 0,
    };
    let proof = record_search(&blocked, NonZeroU64::new(100_000).unwrap()).unwrap();
    assert_eq!(proof.answer.verdict, BooleanVerdict::Unsat);
    let invalid = study.check_proof(&unblocked, proof.proof).unwrap_err();
    assert_eq!(invalid.kind, DiagnosticKind::Evaluation);
    let missing = study.check_proof(&blocked, Ok(None)).unwrap_err();
    assert_eq!(missing.kind, DiagnosticKind::Evaluation);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn a_block_matches_the_complement_of_the_decoded_value(
        source_size in 1_usize..=6,
        first in any::<u8>(),
    ) {
        let vars: Vec<_> = (0..source_size).map(|i| format!("c{i}")).collect();
        let mut source = String::from("model Plans {\n");
        for name in &vars {
            source += &format!("const {name}: Bool\n");
        }
        source += "predicate All = true\nscenario S {}\nfind instance All in S\n}";
        let doc = prepare(&source).unwrap();
        let mut formula = crate::satisfiability::compile(&doc, "S", "All").unwrap();
        // Literal one is the circuit's always-true sentinel.
        prop_assert_eq!(formula.variables as usize, source_size + 1);
        formula.variables += 1;
        let bits = |mask: usize, aux| {
            let mut assignment = vec![true];
            assignment.extend((0..source_size).map(|index| mask & (1 << index) != 0));
            assignment.push(aux);
            assignment
        };
        let first = bits(usize::from(first), false);
        let configuration = formula.decode_values(&first, true).unwrap();
        let blocked = formula.block_labeled_assignment(&first).unwrap();
        for mask in 0..(1 << source_size) {
            let other = bits(mask, true);
            let admitted = blocked.iter().any(|literal| other[literal.unsigned_abs() as usize - 1] == (*literal > 0));
            let same = formula.decode_values(&other, true).unwrap() == configuration;
            prop_assert_eq!(admitted, !same);
        }
    }
}
