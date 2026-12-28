use std::time::Instant;

use model_workbench::{
    CheckOptions, Coverage, ExecutionMode, GenerationMode, Outcome, check_with_options,
    observe_invariant_branches, prepare,
};

use super::{ordinary, range};

pub(super) const DEVICE_LOG: &str = include_str!("../fixtures/device_log.model");
pub(super) const IMPLICATION: &str =
    "(not below(position, number(e)) and write == Idle) implies e in stored";

#[test]
fn branch_probe_preserves_certified_initialization_within_a_practical_budget() {
    let document = prepare(DEVICE_LOG).unwrap();
    let span = range(DEVICE_LOG, IMPLICATION);
    let budget = 1_000_000;
    let ordinary = |limit| {
        check_with_options(&document, "Proposed", "NothingSkipped", &ordinary(limit)).unwrap()
    };
    let enumerated = |limit| {
        check_with_options(
            &document,
            "Proposed",
            "NothingSkipped",
            &CheckOptions {
                work_limit: limit,
                execution: ExecutionMode::Enumerate,
                generation: GenerationMode::Generic,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let started = Instant::now();
    let complete = ordinary(Some(budget));
    let ordinary_elapsed = started.elapsed();
    assert_eq!(complete.outcome, Outcome::Holds);
    assert!(complete.execution.direct_initialization);
    assert_eq!(complete.coverage, Coverage::Labeled);

    let started = Instant::now();
    let observed = observe_invariant_branches(
        &document,
        "Proposed",
        "NothingSkipped",
        span.clone(),
        Some(budget),
    )
    .unwrap();
    let observed_elapsed = started.elapsed();
    assert!(observed.exhaustive);
    assert_eq!(observed.check.stats, complete.stats);

    let work = complete.stats.work;
    for limit in [work - 1, work, work + 1] {
        let baseline = ordinary(Some(limit));
        let observed = observe_invariant_branches(
            &document,
            "Proposed",
            "NothingSkipped",
            span.clone(),
            Some(limit),
        )
        .unwrap();
        assert_eq!(observed.check.outcome, baseline.outcome);
        assert_eq!(observed.check.execution, baseline.execution);
        assert_eq!(observed.check.stats, baseline.stats);
        assert_eq!(observed.check.coverage, baseline.coverage);
        assert_eq!(observed.check.engine, baseline.engine);
        assert_eq!(observed.exhaustive, limit >= work);
        if observed.exhaustive {
            assert_eq!(observed.entered, 0b11);
        }
    }

    assert_eq!(enumerated(Some(budget)).outcome, Outcome::Cutoff);
    let started = Instant::now();
    let reference = enumerated(Some(100_000_000));
    let enumerated_elapsed = started.elapsed();
    assert_eq!(reference.outcome, complete.outcome);
    assert_eq!(reference.coverage, complete.coverage);
    assert_eq!(reference.stats.states, complete.stats.states);
    assert_eq!(reference.stats.named_edges, complete.stats.named_edges);
    assert!(reference.stats.work > budget);
    println!(
        "Device Log initial check work and elapsed: ordinary {}, {:?}; observed {}, {:?}; enumerated {}, {:?}",
        complete.stats.work,
        ordinary_elapsed,
        observed.check.stats.work,
        observed_elapsed,
        reference.stats.work,
        enumerated_elapsed
    );
}

const DEVICE_LOG_THREE: &str = include_str!("../fixtures/device_log_three.model");
const EVERY_ENTRY: &str = "EveryEntryStored";

#[test]
fn timer_fault_survives_branch_and_action_coverage_but_fails_per_entry_progress() {
    use model_workbench::{
        Judgement, QualityProbe, describe, encode_trace, inspect_quality, replay,
    };

    for (source, full, original_graph, mutant_graph) in [
        (DEVICE_LOG, "N2", (1_006, 3_126), (936, 2_790)),
        (DEVICE_LOG_THREE, "N3", (3_118, 10_200), (2_912, 9_247)),
    ] {
        let source = source.replace(
            "  temporal Arrives",
            "  temporal EveryEntryStored = all e in Entry:\n    always((not below(head, number(e))) implies eventually(e in stored))\n  temporal Arrives",
        );
        let source = source.replace(
            "  check Arrives in Proposed expect holds",
            "  check Arrives in Proposed expect holds\n  check EveryEntryStored in Proposed",
        );
        let guard_tail = "and answer == NoAnswer { asked := true }";
        assert_eq!(source.matches(guard_tail).count(), 1);
        let mutant = source.replacen(
            guard_tail,
            &format!("and answer == NoAnswer and head == {full} {{ asked := true }}"),
            1,
        );

        for (source, graph, expected) in [
            (source, original_graph, Outcome::Holds),
            (mutant, mutant_graph, Outcome::Violation),
        ] {
            let document = prepare(&source).unwrap();
            let declared = describe(&document).unwrap().queries;
            assert_eq!(
                declared
                    .iter()
                    .filter(|query| query.expectation.is_some())
                    .count(),
                14
            );
            for query in declared.iter().filter(|query| query.expectation.is_some()) {
                let result = model_workbench::check(
                    &document,
                    &query.scenario,
                    &query.property,
                    Some(100_000_000),
                )
                .unwrap();
                assert_eq!(result.judgement(), Some(Judgement::Met), "{query:?}");
                if let Some(witness) = &result.witness {
                    let replayed =
                        replay(&document, &encode_trace(&result).unwrap(), None).unwrap();
                    assert_eq!(&replayed.witness, witness);
                    assert_eq!(replayed.lasso, result.lasso);
                }
            }

            let observed = observe_invariant_branches(
                &document,
                "Proposed",
                "NothingSkipped",
                range(&source, IMPLICATION),
                Some(100_000_000),
            )
            .unwrap();
            assert!(observed.exhaustive);
            assert_eq!(observed.entered, 0b11);
            assert_eq!(
                (
                    observed.check.stats.states,
                    observed.check.stats.named_edges
                ),
                graph
            );

            let activity = inspect_quality(
                &document,
                "Proposed",
                "NothingSkipped",
                None,
                QualityProbe::Actions,
                Some(100_000_000),
            )
            .unwrap();
            assert!(activity.diagnostic.is_none());
            let activity = activity.action_activity.unwrap();
            assert!(activity.exhaustive);
            assert_eq!(activity.rows.len(), 11);
            assert!(activity.rows.iter().all(|row| row.named > 0));
            assert_eq!(
                activity.rows.iter().map(|row| row.named).sum::<u64>(),
                graph.1
            );

            let strengthened =
                model_workbench::check(&document, "Proposed", EVERY_ENTRY, Some(100_000_000))
                    .unwrap();
            assert_eq!(strengthened.outcome, expected, "full log at {full}");
            if expected == Outcome::Violation {
                let bytes = encode_trace(&strengthened).unwrap();
                let replayed = replay(&document, &bytes, None).unwrap();
                assert_eq!(replayed.lasso.as_ref(), strengthened.lasso.as_ref());
                assert_stranded_entry(&replayed, full);
            }
        }
    }
}

fn assert_stranded_entry(replayed: &model_workbench::ReplayReport, full: &str) {
    use model_workbench::{State, Value};

    let lasso = replayed.lasso.as_ref().unwrap();
    let [entry] = &lasso.grounding[..] else {
        panic!("expected one pending entry");
    };
    assert_eq!(entry.name, "e");
    let number = match &entry.value {
        Value::Atom(atom) if atom.name == "First" => 1,
        Value::Atom(atom) if atom.name == "Second" && full == "N3" => 2,
        other => panic!("unexpected pending entry {other:?} for {full}"),
    };

    fn field<'a>(state: &'a State, name: &str) -> &'a Value {
        &state
            .iter()
            .find(|binding| binding.name == name)
            .unwrap()
            .value
    }

    let states = std::iter::once(&replayed.witness.initial)
        .chain(replayed.witness.steps.iter().map(|step| &step.destination));
    for state in states.skip(lasso.trigger as usize) {
        let Value::Set(stored) = field(state, "stored") else {
            panic!("stored must be a set");
        };
        assert!(!stored.contains(&entry.value));
        let Value::Atom(head) = field(state, "head") else {
            panic!("head must be a log position");
        };
        assert_ne!(head.name, full);
        assert!(head.name[1..].parse::<u8>().unwrap() >= number);
    }
}

#[test]
fn observation_keeps_the_certified_relational_action() {
    let source = include_str!("../../../../examples/fair-lock/fair_lock.model");
    let document = prepare(source).unwrap();
    let span = range(
        source,
        "(phase[a] == Critical and phase[b] == Critical) implies a == b",
    );
    let baseline =
        check_with_options(&document, "Weak", "MutualExclusion", &ordinary(None)).unwrap();
    assert_eq!(baseline.execution.direct_actions, 1);
    let observed = observe_invariant_branches(
        &document,
        "Weak",
        "MutualExclusion",
        span,
        Some(baseline.stats.work),
    )
    .unwrap();
    assert!(observed.exhaustive);
    assert_eq!(observed.entered, 0b11);
    assert_eq!(observed.check.execution, baseline.execution);
    assert_eq!(observed.check.stats, baseline.stats);
}

#[test]
fn observation_preserves_automatic_structured_generation() {
    use model_workbench::GenerationEngine;
    let expression = "if bit then true else true";
    let source = r"
model Labeling {
    sig Vertex
    const edges: Rel<Vertex, Vertex>
    fact Acyclic = acyclic(edges)
    var bit: Bool
    init { bit == false }
    action enable() when not bit { bit := true }
    invariant Safe = if bit then true else true
    scenario S { scope Vertex = exactly 2 }
    check Safe in S
}";
    let document = prepare(source).unwrap();
    let run = |generation| {
        check_with_options(
            &document,
            "S",
            "Safe",
            &CheckOptions {
                generation,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let structured = run(GenerationMode::Structured);
    let generic = run(GenerationMode::Generic);
    let observed =
        observe_invariant_branches(&document, "S", "Safe", range(source, expression), None)
            .unwrap();
    assert!(observed.exhaustive);
    assert_eq!(observed.entered, 0b11);
    assert_eq!(observed.check.engine, GenerationEngine::Structured);
    assert_eq!(generic.engine, GenerationEngine::Generic);
    assert_eq!(observed.check.execution, generic.execution);
    assert_eq!(observed.check.coverage, Coverage::Labeled);
    assert_eq!(observed.check.outcome, generic.outcome);
    assert_eq!(observed.check.stats, structured.stats);
    assert_eq!(observed.check.stats.admissible_instances, 3);
    assert_eq!(observed.check.stats.states, generic.stats.states);
    assert_eq!(observed.check.stats.named_edges, generic.stats.named_edges);
}
