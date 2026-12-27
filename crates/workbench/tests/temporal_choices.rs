// SPDX-License-Identifier: MPL-2.0

use model_workbench::{
    CONTINUATION_CHOICE_LIMIT, ChoiceCompleteness, ContinuationOutcome, ContrastAssessment,
    ContrastOptions, ContrastStatus, DiagnosticKind, Outcome, ReplayOptions, STUTTER_ACTION,
    TemporalBranchPoint, TemporalContinuationRequest, Value, assess_fairness_contrast_with_options,
    check, continuation_choices, continue_temporal, encode_trace, prepare, replay,
};

const SOURCE: &str = include_str!("../../../examples/delivery-policy/order_delivery.model");
const SCENARIO: &str = "ScheduledRetry";
const PROPERTY: &str = "DeliveredAfterAcceptance";

#[test]
fn choice_limits_preserve_exact_destinations_and_stutter() {
    let document = prepare(SOURCE).unwrap();
    let original = check(&document, SCENARIO, PROPERTY, None).unwrap();
    let trace = encode_trace(&original).unwrap();
    let instance = original.instance.unwrap();
    let point = TemporalBranchPoint {
        trace: &trace,
        scenario: SCENARIO,
        property: PROPERTY,
        instance: &instance,
        through: 1,
    };
    let options = ReplayOptions::default();
    let all = continuation_choices(&document, &point, CONTINUATION_CHOICE_LIMIT, &options).unwrap();
    assert_eq!(all.completeness, ChoiceCompleteness::Complete);
    assert_eq!(all.choices.len(), 4);
    assert_eq!(all.through, 1);
    assert_eq!(all.trace_sha256.len(), 64);
    let stutter = all.choices.last().unwrap();
    assert_eq!(stutter.action, STUTTER_ACTION);
    assert!(stutter.arguments.is_empty());
    assert_eq!(
        stutter.destination,
        original.witness.unwrap().steps[0].destination
    );
    let named_only = continuation_choices(&document, &point, 3, &options).unwrap();
    assert!(
        named_only.work + 1 < all.work,
        "truncation must skip the trailing retry check"
    );

    for limit in 0..=all.choices.len() + 1 {
        let result = continuation_choices(&document, &point, limit, &options).unwrap();
        assert_eq!(result.choices, all.choices[..limit.min(all.choices.len())]);
        assert_eq!(
            result.completeness,
            if limit < all.choices.len() {
                ChoiceCompleteness::Truncated
            } else {
                ChoiceCompleteness::Complete
            },
        );
        for work_limit in [result.work - 1, result.work] {
            let limited = ReplayOptions {
                work_limit: Some(work_limit),
                ..options.clone()
            };
            let measured = continuation_choices(&document, &point, limit, &limited).unwrap();
            if work_limit < result.work {
                assert_eq!(measured.completeness, ChoiceCompleteness::Cutoff);
                assert!(measured.choices.is_empty());
            } else {
                assert_eq!(measured, result);
            }
        }
    }
    let mut destinations = std::collections::BTreeSet::new();
    for selected in &all.choices {
        let request = TemporalContinuationRequest {
            trace: &trace,
            scenario: SCENARIO,
            property: PROPERTY,
            instance: &instance,
            through: 1,
            selected,
        };
        let result = continue_temporal(&document, &request, &options).unwrap();
        if selected.action == STUTTER_ACTION {
            assert!(matches!(
                result.outcome,
                ContinuationOutcome::FairFailure { .. }
            ));
            continue;
        }
        assert_eq!(selected.action, "attempt");
        assert_eq!(selected.arguments, all.choices[0].arguments);
        let Value::Map(statuses) = &selected.destination[0].value else {
            panic!("expected a status map");
        };
        let Value::Atom(status) = &statuses[0].1 else {
            panic!("expected an order status");
        };
        assert!(destinations.insert(status.name.as_str()));
        match (status.name.as_str(), result.outcome) {
            ("Delivered", ContinuationOutcome::Discharged)
            | ("RetryQueued", ContinuationOutcome::NoFairFailure) => {}
            ("Forgotten", ContinuationOutcome::FairFailure { trace }) => {
                replay(&document, &trace, None).unwrap();
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
    assert_eq!(
        destinations,
        ["Delivered", "Forgotten", "RetryQueued"].into()
    );
}

#[test]
fn choice_listing_replays_first_and_accepts_the_final_prefix() {
    let document = prepare(SOURCE).unwrap();
    let mut original = check(&document, SCENARIO, PROPERTY, None).unwrap();
    let trace = encode_trace(&original).unwrap();
    let point = TemporalBranchPoint {
        trace: &trace,
        scenario: SCENARIO,
        property: PROPERTY,
        instance: original.instance.as_ref().unwrap(),
        through: original.witness.as_ref().unwrap().steps.len(),
    };
    let options = ReplayOptions::default();
    let final_choices = continuation_choices(&document, &point, 1, &options).unwrap();
    assert_eq!(final_choices.completeness, ChoiceCompleteness::Complete);
    assert_eq!(final_choices.choices[0].action, STUTTER_ACTION);
    let changed = prepare(&format!("{SOURCE}\n")).unwrap();
    assert_eq!(
        continuation_choices(&changed, &point, 0, &options)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay,
    );
    let outside = TemporalBranchPoint {
        through: point.through + 1,
        ..point
    };
    assert_eq!(
        continuation_choices(&document, &outside, 0, &options)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay,
    );
    original.witness.as_mut().unwrap().steps.swap(0, 1);
    let malformed = encode_trace(&original).unwrap();
    let malformed = TemporalBranchPoint {
        trace: &malformed,
        ..point
    };
    assert_eq!(
        continuation_choices(&document, &malformed, 0, &options)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay,
    );
    assert_eq!(
        continuation_choices(&document, &point, CONTINUATION_CHOICE_LIMIT + 1, &options)
            .unwrap_err()
            .kind,
        DiagnosticKind::Input,
    );
}

#[test]
fn granting_the_starved_lock_client_discharges_the_selected_obligation() {
    let document = prepare(include_str!("../../../examples/fair-lock/fair_lock.model")).unwrap();
    let scenario = "Weak";
    let property = "NoStarvation";
    let original = check(&document, scenario, property, None).unwrap();
    assert_eq!(original.outcome, Outcome::Violation);
    let trace = encode_trace(&original).unwrap();
    let original = replay(&document, &trace, None).unwrap();
    let witness = &original.witness;
    let lasso = original.lasso.as_ref().unwrap();
    assert_eq!(lasso.grounding.len(), 1);
    let through = (lasso.loop_start as usize..witness.steps.len())
        .find(|&position| {
            let state = if position == 0 {
                &witness.initial
            } else {
                &witness.steps[position - 1].destination
            };
            let Value::Map(phases) = &state[0].value else {
                panic!("expected a client phase map");
            };
            witness.steps[position].action == "acquire"
                && phases
                    .iter()
                    .all(|(_, phase)| matches!(phase, Value::Atom(atom) if atom.name == "Waiting"))
        })
        .expect("a weakly fair starvation loop lets the other client acquire while both wait");
    let point = TemporalBranchPoint {
        trace: &trace,
        scenario,
        property,
        instance: &original.instance,
        through,
    };
    let options = ReplayOptions::default();
    let choices =
        continuation_choices(&document, &point, CONTINUATION_CHOICE_LIMIT, &options).unwrap();
    assert_eq!(choices.completeness, ChoiceCompleteness::Complete);
    let grant_starved = choices
        .choices
        .iter()
        .find(|step| step.action == "acquire" && step.arguments == lasso.grounding)
        .expect("the starved client can also acquire at this point");
    let original_edge = &witness.steps[through];
    assert!(choices.choices.contains(original_edge));
    assert_ne!(original_edge.arguments, grant_starved.arguments);

    let request = TemporalContinuationRequest {
        trace: &trace,
        scenario,
        property,
        instance: &original.instance,
        through,
        selected: grant_starved,
    };
    let repaired = continue_temporal(&document, &request, &options).unwrap();
    assert_eq!(repaired.outcome, ContinuationOutcome::Discharged);

    let continued = continue_temporal(
        &document,
        &TemporalContinuationRequest {
            selected: original_edge,
            ..request
        },
        &options,
    )
    .unwrap();
    let ContinuationOutcome::FairFailure {
        trace: branch_trace,
    } = continued.outcome
    else {
        panic!("following the original edge still admits a fair failure");
    };
    let branch = replay(&document, &branch_trace, None).unwrap();
    assert_eq!(branch.selection, original.selection);
    assert_eq!(branch.instance, original.instance);
    assert_eq!(branch.witness.initial, witness.initial);
    assert_eq!(
        &branch.witness.steps[..=through],
        &witness.steps[..=through]
    );
    let branch_lasso = branch.lasso.unwrap();
    assert_eq!(branch_lasso.trigger, lasso.trigger);
    assert_eq!(branch_lasso.grounding, lasso.grounding);

    let contrast = assess_fairness_contrast_with_options(
        &document,
        property,
        scenario,
        "Strong",
        &ContrastOptions {
            baseline_trace: Some(&branch_trace),
            instance: Some(&original.instance),
            ..ContrastOptions::default()
        },
    )
    .unwrap();
    assert_eq!(contrast.status, ContrastStatus::Complete);
    assert_eq!(
        contrast.baseline.trace.as_ref().unwrap().bytes(),
        branch_trace
    );
    let Some(ContrastAssessment::Lasso(assessment)) = contrast.assessment else {
        panic!("expected a fairness assessment of the continued lasso");
    };
    let mut blockers = contrast
        .rule_evidence
        .as_ref()
        .unwrap()
        .iter()
        .filter(|evidence| assessment.rules[evidence.first_raw].rejects);
    let blocker = blockers
        .next()
        .expect("the stronger assumption excludes the branch");
    assert!(blockers.next().is_none());
    let rejecting = &assessment.rules[blocker.first_raw];
    assert!(rejecting.enabled_count > 0);
    assert!(rejecting.enabled_count < assessment.loop_positions);
    assert_eq!(rejecting.satisfied_count, 0);
    let assumptions = contrast.alternative.assumptions.as_ref().unwrap();
    let rejecting_grounding = &assumptions.obligations[blocker.obligation];
    assert_eq!(rejecting_grounding.action, "acquire");
    assert_eq!(rejecting_grounding.arguments, lasso.grounding);
    assert_eq!(
        contrast.alternative.check.unwrap().result.unwrap().outcome,
        Outcome::Holds
    );
}
