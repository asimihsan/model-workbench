use model_workbench::{DiagnosticKind, Outcome, check, prepare};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

const LABELS: [&str; 3] = ["A", "B", "C"];

fn cases() -> impl Strategy<Value = (usize, Vec<usize>, usize, bool)> {
    (0usize..=5).prop_flat_map(|cap| {
        (
            Just(cap),
            prop::collection::vec(0usize..LABELS.len(), 0..=cap),
            0usize..LABELS.len(),
            any::<bool>(),
        )
    })
}

fn literal(queue: &[usize]) -> String {
    let items = queue.iter().map(|&i| LABELS[i]).collect::<Vec<_>>();
    format!("[{}]", items.join(", "))
}

fn model(cap: usize, queue: &str, fifo: bool, declarations: &str, predicate: &str) -> String {
    format!(
        "model Queues {{
            enum Id {{ A, B, C }}
            const q: Seq<Id, {cap}>
            const fifo: Bool
            {declarations}
            init {{ true }}
            invariant Correct = {predicate}
            scenario Fixed {{ bind q = {queue} bind fifo = {fifo} }}
            check Correct in Fixed
        }}"
    )
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn queue_guards_and_updates_match_vec_oracle((cap, queue, id, fifo) in cases()) {
        let room = queue.len() < cap;
        let take = if fifo {
            queue.first().copied() == Some(id)
        } else {
            queue.contains(&id)
        };

        let mut appended = queue.clone();
        if room {
            appended.push(id);
        }
        let mut removed = queue.clone();
        if take {
            let index = removed.iter().position(|&item| item == id).unwrap();
            removed.remove(index);
        }
        let label = LABELS[id];
        let append = literal(&appended);
        let remove = literal(&removed);
        let predicate = format!(
            "(queueHasRoom(q) == {room})
            and (queueCanTake(q, {label}, fifo) == {take})
            and (if queueHasRoom(q) then append(q, {label}) == {append} else true)
            and (if queueCanTake(q, {label}, fifo) then removeFirst(q, {label}) == {remove} else true)"
        );
        let source = model(cap, &literal(&queue), fifo, "", &predicate);
        let doc = prepare(&source).unwrap();
        let report = check(&doc, "Fixed", "Correct", None).unwrap();
        prop_assert_eq!(report.outcome, Outcome::Holds);
    }
}

#[test]
fn membership_scans_charge_only_the_inspected_prefix() {
    let check_queue = |queue, fifo, limit| {
        let source = model(4, queue, fifo, "", "not queueCanTake(q, B, fifo)");
        let doc = prepare(&source).unwrap();
        check(&doc, "Fixed", "Correct", limit).unwrap()
    };
    let queue = "[A, A, A, A]";
    let fifo = check_queue(queue, true, None);
    let reorder = check_queue(queue, false, None);
    assert_eq!(fifo.outcome, Outcome::Holds);
    assert_eq!(reorder.outcome, Outcome::Holds);
    assert_eq!(reorder.stats.work - fifo.stats.work, 3);
    assert_eq!(
        check_queue(queue, false, Some(fifo.stats.work)).outcome,
        Outcome::Cutoff
    );

    // An immediate hit ends the reorder scan at the same point as FIFO.
    let queue = "[B, A, A, A]";
    let fifo = check_queue(queue, true, None);
    let reorder = check_queue(queue, false, None);
    assert_eq!(fifo.outcome, Outcome::Violation);
    assert_eq!(reorder.outcome, Outcome::Violation);
    assert_eq!(reorder.stats.work, fifo.stats.work);
}

#[test]
fn queue_guard_arguments_are_evaluated_left_to_right_even_for_an_empty_queue() {
    let declarations = "
        const empty: Seq<Id, 2>
        fn badQueue(): Seq<Id, 2> = if head(empty) == A then q else q
        fn badId(): Id = head(removeFirst(q, B))
        fn badMode(): Bool = head(empty) == A
    ";
    for (predicate, expected) in [
        ("queueCanTake(badQueue(), badId(), badMode())", "EmptyHead"),
        ("queueCanTake(empty, badId(), badMode())", "MissingElement"),
        ("queueCanTake(empty, A, badMode())", "EmptyHead"),
    ] {
        let source = model(2, "[A]", false, declarations, predicate)
            .replace("bind q =", "bind empty = [] bind q =");
        let error = check(&prepare(&source).unwrap(), "Fixed", "Correct", None).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Evaluation);
        assert!(error.message.contains(expected), "{error}");
    }
}

#[test]
fn queue_guards_type_check_and_user_functions_keep_precedence() {
    for predicate in [
        "queueHasRoom(true)",
        "queueCanTake(q, true, false)",
        "queueCanTake(q, A, B)",
        "queueCanTake(q, A)",
    ] {
        let source = model(2, "[A]", false, "", predicate);
        let error = check(&prepare(&source).unwrap(), "Fixed", "Correct", None).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Input);
        assert!(error.span.is_some());
    }

    let source = model(
        2,
        "[A]",
        false,
        "fn queueHasRoom(x: Bool): Bool = x fn queueCanTake(x: Bool): Bool = not x",
        "queueHasRoom(true) and queueCanTake(false)",
    );
    let report = check(&prepare(&source).unwrap(), "Fixed", "Correct", None).unwrap();
    assert_eq!(report.outcome, Outcome::Holds);
}
