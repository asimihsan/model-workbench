// SPDX-License-Identifier: MPL-2.0

use model_workbench::{
    BehaviorPath, ContrastAssessment, ContrastOptions, ContrastStatus, Outcome,
    assess_behavior_contrast, check, encode_trace, prepare, replay,
};

use super::{Policy, graph, validate};

const SOURCE: &str = include_str!("../../../../examples/fencing/fence_ack.model");

#[test]
fn early_acknowledgment_fails_after_restart_and_both_repairs_hold() {
    let document = prepare(SOURCE).unwrap();
    for (scenario, policy) in [
        ("Early", Policy::EarlyAck),
        ("Durable", Policy::DurableAck),
        ("AtomicWrite", Policy::Safe),
    ] {
        let (states, edges) = graph(policy);
        let complete = check(&document, scenario, "Defined", None).unwrap();
        assert_eq!(complete.outcome, Outcome::Holds);
        assert_eq!(complete.stats.states, u64::try_from(states.len()).unwrap());
        assert_eq!(
            complete.stats.named_edges,
            u64::try_from(edges.len()).unwrap()
        );
        assert!(states.keys().all(|state| !state.stale || state.restarted));

        let safety = check(&document, scenario, "NoStaleWrites", None).unwrap();
        let shortest = states
            .iter()
            .filter(|(state, _)| state.stale)
            .map(|(_, distance)| *distance)
            .min();
        if policy == Policy::EarlyAck {
            assert_eq!(shortest, Some(7));
            assert_eq!(safety.outcome, Outcome::Violation);
            let witness = safety.witness.as_ref().unwrap();
            assert_eq!(Some(witness.steps.len()), shortest);
            assert!(validate(witness, policy).stale);

            let trace = encode_trace(&safety).unwrap();
            assert_eq!(replay(&document, &trace, None).unwrap().witness, *witness);
            let changed_source = format!("{SOURCE}\n// Changed model revision\n");
            let changed = prepare(&changed_source).unwrap();
            assert!(replay(&changed, &trace, None).is_err());

            for (alternative, first_blocked) in [
                ("Durable", "acknowledgeFence"),
                ("AtomicWrite", "stageFence"),
            ] {
                let contrast = assess_behavior_contrast(
                    &document,
                    "NoStaleWrites",
                    "Early",
                    alternative,
                    &ContrastOptions {
                        baseline_trace: Some(&trace),
                        ..Default::default()
                    },
                )
                .unwrap();
                assert_eq!(contrast.status, ContrastStatus::Complete);
                assert_eq!(
                    contrast.alternative.check.unwrap().result.unwrap().outcome,
                    Outcome::Holds
                );
                let Some(ContrastAssessment::Behavior(assessment)) = contrast.assessment else {
                    panic!("expected a behavior contrast");
                };
                let BehaviorPath::Blocked(blocked) = assessment.path else {
                    panic!("expected the saved early acknowledgment sequence to be blocked");
                };
                assert_eq!(blocked.action, first_blocked);
            }
        } else {
            assert_eq!(shortest, None);
            assert_eq!(safety.outcome, Outcome::Holds);
        }
    }
}

#[test]
fn coverage_distinguishes_fence_persistence_from_an_accepted_new_owner_write() {
    let check_persistence = |source: &str, expected| {
        let document = prepare(source).unwrap();
        assert_eq!(
            check(&document, "Durable", "NewOwnerWrote", None)
                .unwrap()
                .outcome,
            Outcome::Found
        );
        let dedicated = check(&document, "Durable", "FenceBeforeAnyWrite", None).unwrap();
        assert_eq!(dedicated.outcome, expected);
        dedicated.witness
    };
    let document = prepare(SOURCE).unwrap();
    for (scenario, expected) in [("Early", Outcome::Found), ("Durable", Outcome::Unreachable)] {
        assert_eq!(
            check(&document, scenario, "AckBeforeDurable", None)
                .unwrap()
                .outcome,
            expected
        );
    }

    let witness = check_persistence(SOURCE, Outcome::Found).unwrap();
    let state = validate(&witness, Policy::DurableAck);
    assert_eq!(state.acknowledged, 2);
    assert_eq!(state.applied, 0);
    assert!(
        witness
            .steps
            .iter()
            .any(|step| step.action == "persistFence")
    );

    let omit_persistence =
        SOURCE.replace("persistFence() when staged", "persistFence() when false");
    assert_ne!(omit_persistence, SOURCE);
    assert!(check_persistence(&omit_persistence, Outcome::Unreachable).is_none());

    for (source, expected) in [
        (SOURCE.to_owned(), Outcome::Holds),
        (
            SOURCE.replace("if staged then Two else stored", "stored"),
            Outcome::Violation,
        ),
    ] {
        let document = prepare(&source).unwrap();
        let checked = check(&document, "Early", "NoStaleBeforeRestart", None).unwrap();
        assert_eq!(checked.outcome, expected);
        if expected == Outcome::Violation {
            let witness = checked
                .witness
                .expect("expected a pre-restart violation trace");
            assert_eq!(witness.steps.len(), 6);
            assert!(witness.steps.iter().all(|step| step.action != "restart"));
        } else {
            assert!(checked.witness.is_none());
        }
    }
}

#[cfg(feature = "behavioral-reduction-study")]
#[test]
fn dependency_projection_preserves_the_restart_failure_and_cuts_durable_representatives() {
    let document = prepare(SOURCE).unwrap();
    for (scenario, policy) in [("Early", Policy::EarlyAck), ("Durable", Policy::DurableAck)] {
        let (states, edges) = graph(policy);
        let shortest = states
            .iter()
            .filter_map(|(state, distance)| state.stale.then_some(*distance))
            .min();
        let checked = model_workbench::check_reduced_safety(
            &document,
            scenario,
            "NoStaleWrites",
            &[],
            5_000_000,
            true,
        )
        .unwrap();
        assert!(checked.projection.cutoff.is_none(), "{scenario}");
        if let Some(depth) = shortest {
            assert_eq!(checked.outcome().unwrap(), Outcome::Violation);
            let trace = checked.trace.unwrap().unwrap();
            let replayed = replay(&document, &trace, None).unwrap();
            assert_eq!(replayed.selection.scenario, scenario);
            assert_eq!(replayed.selection.property, "NoStaleWrites");
            assert_eq!(replayed.witness.steps.len(), depth);
            let endpoint = validate(&replayed.witness, policy);
            assert!(endpoint.stale && endpoint.restarted);
        } else {
            assert_eq!(checked.outcome().unwrap(), Outcome::Holds);
            assert!(checked.trace.is_none());
            assert!(checked.projection.stats.states < states.len());
            assert!(checked.projection.stats.named_edges < edges.len() as u64);
        }
    }
}
