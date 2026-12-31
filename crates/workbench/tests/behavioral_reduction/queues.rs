// SPDX-License-Identifier: MPL-2.0
//! Every reachable queue is a word. Modulo renaming it is a partition
//! of the occupied positions into at most as many blocks as writers.
use model_workbench::{
    ClassDiscovery, Outcome, SafetyGoal, SafetySelection, check, encode_trace, prepare, replay,
    study_discovered_classes, study_safety_selection,
};

fn counts(writers: usize, capacity: usize) -> (u64, u64) {
    // Stirling recurrence: the last position joins an existing block
    // or forms a singleton. Include the empty word in both totals.
    let mut partitions = vec![0; writers + 1];
    partitions[0] = 1;
    let (mut labeled, mut orbits) = (1, 1);
    for _ in 0..capacity {
        for k in (1..=writers).rev() {
            partitions[k] = partitions[k] * k as u64 + partitions[k - 1];
        }
        partitions[0] = 0;
        orbits += partitions.iter().sum::<u64>();
        labeled = labeled * writers as u64 + 1;
    }
    (labeled, orbits)
}

#[test]
fn queue_choices_and_first_failures() {
    for users in 2..=4 {
        for capacity in 1..=6 {
            if counts(users, capacity).0 > 400 {
                break;
            }
            for (policy, params, guard, value, writers) in [
                ("free", "u: User", "", "u", users),
                ("fixed", "", "", "User0", 1),
                ("excluded", "u: User", " and u != User0", "u", users - 1),
            ] {
                let names = (0..users)
                    .map(|i| format!("User{i}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                for (goal, predicate, expected) in [
                    ("empty", "owner == []", Outcome::Violation),
                    ("space", "queueHasRoom(owner)", Outcome::Violation),
                    ("safe", "queueHasRoom(owner) or owner != []", Outcome::Holds),
                ] {
                    let source=format!("model Queue {{
                        enum User {{ {names} }}
                        var owner: Seq<User, {capacity}>
                        init {{ owner == [] }}
                        action enqueue({params}) when queueHasRoom(owner){guard} {{ owner := append(owner, {value}) }}
                        invariant Safe = {predicate}
                        scenario Run {{}}
                        check Safe in Run
                    }}");
                    let doc = prepare(&source).unwrap();
                    let limit = 5_000_000;
                    let ordinary = check(&doc, "Run", "Safe", Some(limit)).unwrap();
                    assert_eq!(ordinary.outcome, expected);
                    let (words, orbits) = counts(writers, capacity);
                    let trace = if expected == Outcome::Holds {
                        assert_eq!(ordinary.stats.states, words);
                        assert_eq!(ordinary.stats.named_edges, words - 1);
                        None
                    } else {
                        let bytes = encode_trace(&ordinary).unwrap();
                        let verified = replay(&doc, &bytes, Some(limit)).unwrap();
                        assert_eq!(
                            verified.witness.steps.len(),
                            if goal == "empty" { 1 } else { capacity }
                        );
                        Some(bytes)
                    };
                    let verify = |result: ClassDiscovery<'_>| {
                        let ClassDiscovery::Attempt {
                            check, proposed, ..
                        } = result
                        else {
                            panic!("expected certified classes")
                        };
                        let first = usize::from(policy != "free");
                        let interchangeable = (first..users)
                            .map(|i| format!("User{i}"))
                            .collect::<Vec<_>>();
                        assert_eq!(proposed.len(), 1);
                        assert_eq!(proposed[0].0, "User");
                        assert_eq!(proposed[0].1, interchangeable);
                        assert_eq!(check.outcome().unwrap(), expected);
                        if expected == Outcome::Holds {
                            assert_eq!(check.projection.stats.states as u64, orbits);
                            let expandable = counts(writers, capacity - 1).1;
                            assert_eq!(
                                check.projection.stats.named_edges,
                                expandable * writers as u64
                            );
                        }
                        assert_eq!(check.trace.transpose().unwrap(), trace);
                        check.projection.stats.work
                    };
                    let explicit = match study_discovered_classes(&doc, "Run", "Safe", limit)
                        .unwrap()
                    {
                        ClassDiscovery::NoCandidates { .. } if users == 2 && policy != "free" => {
                            "none".to_string()
                        }
                        attempt => verify(attempt).to_string(),
                    };
                    let selected = match study_safety_selection(
                        &doc,
                        "Run",
                        "Safe",
                        limit,
                        SafetyGoal::Verdict,
                    )
                    .unwrap()
                    {
                        SafetySelection::Ordinary { report, .. } => {
                            assert_eq!(report.outcome, expected);
                            assert_eq!(report.stats.states, ordinary.stats.states);
                            if trace.is_some() {
                                assert_eq!(Some(encode_trace(&report).unwrap()), trace);
                            }
                            report.stats.work
                        }
                        SafetySelection::Classes(attempt) => verify(attempt),
                        other => panic!("unexpected route: {other:?}"),
                    };
                    println!(
                        "{users} {capacity} {policy} {goal} {} {explicit} {selected}",
                        ordinary.stats.work
                    );
                }
            }
        }
    }
}

// Unlike equality with [r, r], this predicate also catches separated copies.
#[test]
fn guarded_queue_read_uses_ordinary_before_discovery() {
    for n in 2..=5 {
        let names = (0..n)
            .map(|i| format!("R{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        for capacity in 2..=5 {
            for broken in [false, true] {
                let guard = if broken {
                    "length(pending) == 2 or "
                } else {
                    ""
                };
                let source = format!("model Retry {{
                    enum Request {{ {names} }}
                    var pending: Seq<Request, {capacity}>
                    init {{ pending == [] }}
                    action submit(r: Request) when queueHasRoom(pending) and ({guard}not contains(pending, r)) {{ pending := append(pending, r) }}
                    action deliver(r: Request) when queueCanTake(pending, r, true) {{ pending := removeFirst(pending, r) }}
                    fn unique(r: Request): Bool = contains(pending, r) implies not contains(removeFirst(pending, r), r)
                    invariant Safe = all r in Request: unique(r)
                    scenario Run {{}}
                    check Safe in Run
                }}");
                let doc = prepare(&source).unwrap();
                let reference = check(&doc, "Run", "Safe", Some(5_000_000)).unwrap();
                // The first two submissions must be distinct. The third can
                // repeat the first only if a third slot exists.
                let violation = broken && capacity >= 3;
                if violation {
                    let trace = encode_trace(&reference).unwrap();
                    assert_eq!(reference.outcome, Outcome::Violation);
                    assert_eq!(
                        replay(&doc, &trace, Some(5_000_000))
                            .unwrap()
                            .witness
                            .steps
                            .len(),
                        3
                    );
                } else {
                    assert_eq!(reference.outcome, Outcome::Holds);
                    // Reachable queues are all injective words. Every
                    // nonempty word has one incoming append and one FIFO exit.
                    let mut words = 1;
                    let mut layer = 1;
                    for i in 0..capacity.min(n) {
                        layer *= (n - i) as u64;
                        words += layer;
                    }
                    assert_eq!(reference.stats.states, words);
                    assert_eq!(reference.stats.named_edges, 2 * (words - 1));
                }
                for limit in [reference.stats.work, reference.stats.work - 1] {
                    let selected =
                        study_safety_selection(&doc, "Run", "Safe", limit, SafetyGoal::Verdict)
                            .unwrap();
                    let SafetySelection::Ordinary {
                        report,
                        discovery_work: 0,
                        reason: model_workbench::OrdinaryReason::PartialQueueQuery,
                    } = selected
                    else {
                        panic!("partial queue query went to discovery: {n} {capacity} {broken}");
                    };
                    if limit < reference.stats.work {
                        assert_eq!(report.stats.work, limit);
                        assert_eq!(report.outcome, Outcome::Cutoff);
                    } else {
                        assert_eq!(report.stats, reference.stats);
                        assert_eq!(report.outcome, reference.outcome);
                        if violation {
                            assert_eq!(
                                encode_trace(&report).unwrap(),
                                encode_trace(&reference).unwrap()
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn partial_queue_selection_preserves_errors_and_explicit_requests() {
    for (initial, predicate) in [
        ("[]", "head(pending) == head(pending)"),
        ("[]", "all r in Request: removeFirst(pending, r) == []"),
        ("[A, B, C]", "all r in Request: append(pending, r) != []"),
    ] {
        let source = format!(
            "model Retry {{
            enum Request {{ A, B, C, D, E, F }}
            var pending: Seq<Request, 3>
            init {{ pending == {initial} }}
            action submit(r: Request) when queueHasRoom(pending) {{ pending := append(pending, r) }}
            invariant Safe = {predicate}
            scenario Run {{}}
            check Safe in Run
        }}"
        );
        let doc = prepare(&source).unwrap();
        let limit = 100_000;
        let error = check(&doc, "Run", "Safe", Some(limit)).unwrap_err();
        for goal in [SafetyGoal::Verdict, SafetyGoal::Labeled] {
            assert_eq!(
                study_safety_selection(&doc, "Run", "Safe", limit, goal).unwrap_err(),
                error
            );
        }
        let ClassDiscovery::Attempt { check, .. } =
            study_discovered_classes(&doc, "Run", "Safe", limit).unwrap()
        else {
            panic!("explicit discovery must still attempt certification")
        };
        assert_eq!(
            check.projection.outcome,
            model_workbench::ProjectionOutcome::Unsupported
        );
        assert_eq!(check.projection.stats.states, 0);
    }
}

#[test]
fn timeout_creates_separated_copies_while_exact_pair_check_passes() {
    let doc = prepare(include_str!(
        "../../../../examples/ordered-request-queue/retry_window.model"
    ))
    .unwrap();
    let limit = 100_000;
    let run = |scenario, property| {
        study_safety_selection(&doc, scenario, property, limit, SafetyGoal::Verdict).unwrap()
    };
    // Writes in the same actions do not disqualify a total invariant.
    let SafetySelection::Classes(ClassDiscovery::Attempt { check: pair, .. }) =
        run("Requeue", "NoEqualPair")
    else {
        panic!("expected symmetry")
    };
    assert_eq!(pair.outcome().unwrap(), Outcome::Holds);
    // Empty, A, AB, ABC and ABA are all the possible identity patterns.
    assert_eq!(pair.projection.stats.states, 5);
    for (scenario, property, expected) in [
        ("Requeue", "OnePendingCopy", Outcome::Violation),
        ("KeepPosition", "OnePendingCopy", Outcome::Holds),
        ("Requeue", "FrontIsPending", Outcome::Holds),
        ("Requeue", "AppendFits", Outcome::Holds),
    ] {
        let SafetySelection::Ordinary {
            report,
            reason: model_workbench::OrdinaryReason::PartialQueueQuery,
            discovery_work: 0,
        } = run(scenario, property)
        else {
            panic!("expected ordinary search")
        };
        assert_eq!(report.outcome, expected);
        if expected == Outcome::Violation {
            let verified = replay(&doc, &encode_trace(&report).unwrap(), Some(limit)).unwrap();
            assert_eq!(
                verified
                    .witness
                    .steps
                    .iter()
                    .map(|step| step.action.as_str())
                    .collect::<Vec<_>>(),
                ["submit", "submit", "timeout"]
            );
        } else {
            // 40 appends, one exit per nonempty queue and 12 timer
            // edges, including the named retries that preserve state.
            assert_eq!(
                report.stats.named_edges,
                if scenario == "Requeue" { 104 } else { 92 }
            );
            // 1 + 4 + 12 + 24 injective words, plus 12 timeout words.
            assert_eq!(
                report.stats.states,
                if scenario == "Requeue" { 53 } else { 41 }
            );
        }
    }
}
