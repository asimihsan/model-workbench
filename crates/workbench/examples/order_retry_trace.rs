//! Save a strictly replayed failure from the selected Order Delivery retry branch.
// SPDX-License-Identifier: MPL-2.0

use std::io::{self, Write};

use model_workbench::{
    Binding, ChoiceCompleteness, ContinuationOutcome, Document, Outcome, ReplayOptions, Step,
    TemporalBranchPoint, TemporalContinuationRequest, Value, check, continuation_choices,
    continue_temporal, encode_trace, prepare, replay,
};

const SOURCE: &str = include_str!("../../../examples/delivery-policy/order_delivery.model");
const PROPERTY: &str = "DeliveredAfterAcceptance";

fn parcel_status(step: &Step) -> Option<&str> {
    let [
        Binding {
            name,
            value: Value::Map(orders),
        },
    ] = step.destination.as_slice()
    else {
        return None;
    };
    let [(Value::Atom(order), Value::Atom(status))] = orders.as_slice() else {
        return None;
    };
    (name == "status" && order.name == "parcel").then_some(status.name.as_str())
}

fn retry_branch(document: &Document, scenario: &str) -> ContinuationOutcome {
    let report = check(document, scenario, PROPERTY, None).expect("check the order model");
    assert_eq!(report.outcome, Outcome::Violation);
    let trace = encode_trace(&report).expect("encode the original violation");
    let replayed = replay(document, &trace, None).expect("verify the original violation");
    let [accept, ..] = replayed.witness.steps.as_slice() else {
        panic!("expected a violation beginning with order acceptance");
    };
    assert_eq!(accept.action, "accept");
    assert_eq!(parcel_status(accept), Some("Accepted"));

    let options = ReplayOptions::default();
    let point = TemporalBranchPoint {
        trace: &trace,
        scenario,
        property: PROPERTY,
        instance: &replayed.instance,
        through: 1,
    };
    let choices =
        continuation_choices(document, &point, 8, &options).expect("list accepted choices");
    assert_eq!(choices.completeness, ChoiceCompleteness::Complete);
    let selected = choices
        .choices
        .iter()
        .find(|step| step.action == "attempt" && parcel_status(step) == Some("RetryQueued"))
        .expect("find the attempt that queues the order");
    let request = TemporalContinuationRequest {
        trace: &trace,
        scenario,
        property: PROPERTY,
        instance: &replayed.instance,
        through: point.through,
        selected,
    };
    let result = continue_temporal(document, &request, &options).expect("check the retry branch");
    if let ContinuationOutcome::FairFailure { trace } = &result.outcome {
        let branch = replay(document, trace, None).expect("verify the retry failure");
        assert_eq!(branch.witness.steps.get(1), Some(selected));
    }
    result.outcome
}

fn main() -> io::Result<()> {
    let document = prepare(SOURCE).expect("prepare the bundled order model");
    let ContinuationOutcome::FairFailure { trace } = retry_branch(&document, "BestEffort") else {
        panic!("expected a fair failure with an unscheduled retry");
    };
    io::stdout().lock().write_all(&trace)
}

#[cfg(test)]
mod tests {
    use model_workbench::{
        ContrastAssessment, ContrastOptions, ContrastStatus, FairnessKind,
        assess_fairness_contrast_with_options,
    };

    use super::*;

    #[test]
    fn scheduled_retry_excludes_a_saved_loop_but_the_design_can_still_forget() {
        let document = prepare(SOURCE).unwrap();
        let ContinuationOutcome::FairFailure { trace } = retry_branch(&document, "BestEffort")
        else {
            panic!("expected an execution that waits after queuing the order");
        };
        let report = assess_fairness_contrast_with_options(
            &document,
            PROPERTY,
            "BestEffort",
            "ScheduledRetry",
            &ContrastOptions {
                baseline_trace: Some(&trace),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(report.status, ContrastStatus::Complete);
        assert_eq!(report.baseline.trace.unwrap().bytes(), trace);
        let Some(ContrastAssessment::Lasso(assessment)) = report.assessment else {
            panic!("expected a fairness assessment of the supplied loop");
        };
        let added = report.fairness_changes.unwrap().added;
        assert_eq!(added.len(), 1);
        let obligation = &report.alternative.assumptions.unwrap().obligations[added[0]];
        assert_eq!(obligation.action, "retry");
        assert_eq!(obligation.kind, FairnessKind::Weak);
        let evidence = report.rule_evidence.unwrap();
        let index = evidence
            .iter()
            .find(|item| item.obligation == added[0])
            .unwrap()
            .first_raw;
        let rule = &assessment.rules[index];
        assert!(rule.rejects);
        assert_eq!(rule.enabled_count, assessment.loop_positions);
        assert_eq!(rule.satisfied_count, 0);
        assert_eq!(
            report.alternative.check.unwrap().result.unwrap().outcome,
            Outcome::Violation
        );
        let alternate = report.alternative.trace.unwrap();
        let alternate_run = replay(&document, alternate.bytes(), None).unwrap();
        assert!(
            alternate_run
                .witness
                .steps
                .iter()
                .any(|step| parcel_status(step) == Some("Forgotten"))
        );
        assert_eq!(
            retry_branch(&document, "ScheduledRetry"),
            ContinuationOutcome::NoFairFailure
        );
        assert_eq!(
            check(&document, "NeverForget", PROPERTY, None)
                .unwrap()
                .outcome,
            Outcome::Holds
        );
    }
}
