use super::{ordinary, range};
use model_workbench::{
    DiagnosticKind, Outcome, check_with_options, observe_invariant_branches, prepare,
};

const ROLLBACK: &str = include_str!("../../../../examples/rollback/rollback.model");
const TOMBSTONE: &str =
    include_str!("../../../../examples/tombstone-repair/tombstone_repair.model");
const RETRY: &str = include_str!("../../../../examples/retry-backlog/retry_backlog.model");

#[test]
fn real_guarantees_hold_even_when_faults_hide_their_conditions() {
    for (
        source,
        scenario,
        property,
        implication,
        original,
        fault,
        before,
        after,
        fault_takes_step,
        graph,
    ) in [
        (
            ROLLBACK,
            "fifo",
            "ConvergedWhenQuiescent",
            "Quiescent implies running == intent",
            "when queueCanTake(pending, id, order == Fifo)",
            "when false and queueCanTake(pending, id, order == Fifo)",
            "Upgrade in pending and not (RollbackCommand in published)",
            "Upgrade in published and not (RollbackCommand in published) and pending == [] and running[target] == V2",
            false,
            [(6, 6), (3, 2)],
        ),
        (
            TOMBSTONE,
            "AcknowledgedCompaction",
            "NoResurrection",
            "committed == Deleted implies primary != Original",
            "when committed == Original",
            "when false and committed == Original",
            "committed == Original",
            "committed == Deleted",
            false,
            [(7, 9), (1, 0)],
        ),
        (
            RETRY,
            "ReservedCapacity",
            "CompletionRequiresAdmission",
            "completed implies admitted",
            "completed := completed or head(queue) == Fresh",
            "completed := completed",
            "admitted and queue == [Fresh]",
            "admitted and queue == []",
            true,
            [(10, 15), (10, 15)],
        ),
    ] {
        assert_eq!(source.matches(original).count(), 1);
        let fault = source.replace(original, fault);
        for (index, (text, observed)) in [(source, 0b11), (&fault, 0b01)].into_iter().enumerate() {
            let text = format!(
                "{}
                    predicate BeforeFault = {before}
                    predicate AfterFault = {after}
                    find reachable BeforeFault in {scenario}
                    find reachable AfterFault in {scenario}
                }}",
                text.trim_end().strip_suffix('}').unwrap(),
            );
            let document = prepare(&text).unwrap();
            let reach = |property| {
                check_with_options(&document, scenario, property, &ordinary(None)).unwrap()
            };
            assert_eq!(reach("BeforeFault").outcome, Outcome::Found, "{property}");
            assert_eq!(
                reach("AfterFault").outcome,
                if index == 0 || fault_takes_step {
                    Outcome::Found
                } else {
                    Outcome::Unreachable
                },
                "{property}",
            );
            let coverage = observe_invariant_branches(
                &document,
                scenario,
                property,
                range(&text, implication),
                None,
            )
            .unwrap();
            let reference =
                check_with_options(&document, scenario, property, &ordinary(None)).unwrap();
            assert_eq!(reference.outcome, Outcome::Holds, "{property}");
            assert_eq!(coverage.check.outcome, reference.outcome, "{property}");
            assert_eq!(
                coverage.check.stats.work, reference.stats.work,
                "{property}"
            );
            assert_eq!(
                (
                    coverage.check.stats.states,
                    coverage.check.stats.named_edges
                ),
                graph[index],
                "{property}"
            );
            assert!(coverage.exhaustive, "{property}");
            assert_eq!(coverage.entered, observed, "{property}");
        }
    }
}

#[test]
fn implication_observes_only_completed_antecedents_and_preserves_work() {
    let implication = "flag implies head(q)";
    let source = "
    model Branches {
        var flag: Bool
        var q: Seq<Bool, 1>
        init { flag == false and q == [] }
        invariant Safe = flag implies head(q)
        scenario S {}
        check Safe in S
    }";
    let document = prepare(source).unwrap();
    let site = range(source, implication);
    let full = observe_invariant_branches(&document, "S", "Safe", site.clone(), None).unwrap();
    assert!(full.exhaustive);
    assert_eq!(full.entered, 0b01);
    let work = full.check.stats.work;
    for budget in 0..=work {
        let reference =
            check_with_options(&document, "S", "Safe", &ordinary(Some(budget))).unwrap();
        let measured =
            observe_invariant_branches(&document, "S", "Safe", site.clone(), Some(budget)).unwrap();
        assert_eq!(measured.check.outcome, reference.outcome);
        assert_eq!(measured.check.stats.work, reference.stats.work);
        assert_eq!(measured.exhaustive, budget == work);
    }
    let fault = source.replace("flag == false", "flag == true");
    let document = prepare(&fault).unwrap();
    let measured =
        observe_invariant_branches(&document, "S", "Safe", range(&fault, implication), None)
            .unwrap_err();
    let reference = check_with_options(&document, "S", "Safe", &ordinary(None)).unwrap_err();
    assert_eq!(measured.kind, reference.kind);
    assert_eq!(measured.message, reference.message);
    assert_eq!(measured.span, reference.span);
}

#[test]
fn incomplete_and_empty_checks_do_not_establish_absence() {
    let implication = "flag implies false";
    let source = "
    model Branches {
        var flag: Bool
        init { flag == false }
        action flip() when not flag { flag := true }
        invariant Safe = flag implies false
        scenario S {}
        check Safe in S
    }";
    let document = prepare(source).unwrap();
    let site = range(source, implication);
    let full = observe_invariant_branches(&document, "S", "Safe", site.clone(), None).unwrap();
    assert_eq!(full.check.outcome, Outcome::Violation);
    assert_eq!(full.entered, 0b11);
    assert!(!full.exhaustive);
    assert!((0..full.check.stats.work).any(|work| {
        let report =
            observe_invariant_branches(&document, "S", "Safe", site.clone(), Some(work)).unwrap();
        report.check.outcome == Outcome::Cutoff && report.entered == 0b01 && !report.exhaustive
    }));
    let empty = source.replace("flag == false", "false");
    let document = prepare(&empty).unwrap();
    let result =
        observe_invariant_branches(&document, "S", "Safe", range(&empty, implication), None)
            .unwrap_err();
    let reference = check_with_options(&document, "S", "Safe", &ordinary(None)).unwrap_err();
    assert_eq!(result.kind, DiagnosticKind::NoInitialState);
    assert_eq!(result.kind, reference.kind);
    assert_eq!(result.message, reference.message);
}
