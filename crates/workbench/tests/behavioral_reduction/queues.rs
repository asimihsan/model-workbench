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
