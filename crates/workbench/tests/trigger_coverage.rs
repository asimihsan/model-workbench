use model_workbench::{
    Binding, CheckOptions, CheckReport, DiagnosticKind, Instance, Outcome, ResponseCoverage,
    TriggerCoverage, Value, check_instance_with_options, check_with_options,
    check_with_trigger_coverage, encode_trace, prepare, replay,
};
use proptest::prelude::*;

const MODEL: &str = r"
model Delivery {
  const enabled: Bool
  var done: Bool

  init { not done }
  action deliver() when enabled and not done { done := true }

  temporal Progress = always((enabled and not done) implies eventually(done))
  invariant Waiting = not done

  scenario Free {}
  scenario Fixed { bind enabled = true }
  scenario Fair extends Fixed { assume weak_fair(deliver()) }

  check Progress in Free
  check Progress in Fixed
  check Progress in Fair
  check Waiting in Fixed
}
";

fn pin(enabled: bool) -> Instance {
    Instance {
        scope: Default::default(),
        bindings: vec![Binding {
            name: "enabled".into(),
            value: Value::Bool(enabled),
        }],
    }
}

fn same_report(actual: &CheckReport, expected: &CheckReport) {
    assert_eq!(actual.execution, expected.execution);
    assert_eq!(actual.selection, expected.selection);
    assert_eq!(actual.expectation, expected.expectation);
    assert_eq!(actual.outcome, expected.outcome);
    assert_eq!(actual.stats, expected.stats);
    assert_eq!(actual.engine, expected.engine);
    assert_eq!(actual.coverage, expected.coverage);
    assert_eq!(actual.instance, expected.instance);
    assert_eq!(actual.witness, expected.witness);
    assert_eq!(actual.lasso, expected.lasso);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn observed_reports_match_the_ordinary_api_under_limits(
        pinned in any::<bool>(),
        enabled in any::<bool>(),
        fair in any::<bool>(),
        limit in prop_oneof![Just(None), (0u64..160).prop_map(Some)],
    ) {
        let document = prepare(MODEL).unwrap();
        let instance = pinned.then(|| pin(enabled));
        let scenario = if pinned { "Free" } else if fair { "Fair" } else { "Fixed" };
        let options = CheckOptions { work_limit: limit, ..Default::default() };
        let expected = match &instance {
            Some(instance) => check_instance_with_options(&document, scenario, "Progress", instance, &options),
            None => check_with_options(&document, scenario, "Progress", &options),
        }.unwrap();
        let observed = check_with_trigger_coverage(&document, scenario, "Progress", instance.as_ref(), &options);
        let actual = observed.result.unwrap();
        same_report(&actual, &expected);
        prop_assert_eq!(observed.work, expected.stats.work);

        match observed.trigger_coverage {
            TriggerCoverage::Observed { admissible_instances, initialized_instances, scans } => {
                prop_assert_eq!(admissible_instances, actual.stats.admissible_instances);
                prop_assert!(initialized_instances <= admissible_instances);
                prop_assert_eq!(scans.exhaustive, actual.outcome == Outcome::Holds);
                prop_assert_eq!(scans.responses.len(), 1);
                let row = &scans.responses[0];
                let expected_row = if pinned && !enabled {
                    ResponseCoverage { no_trigger: 1, ..Default::default() }
                } else {
                    ResponseCoverage { pending: 1, pending_seeds: 1, ..Default::default() }
                };
                if actual.outcome == Outcome::Cutoff {
                    prop_assert!(row == &ResponseCoverage::default() || row == &expected_row);
                } else {
                    prop_assert_eq!(row, &expected_row);
                }
            }
            TriggerCoverage::NotStarted => prop_assert_eq!(actual.outcome, Outcome::Cutoff),
            TriggerCoverage::NotApplicable => prop_assert!(false, "every generated query is temporal"),
        }
        if actual.outcome == Outcome::Violation {
            let trace = encode_trace(&actual).unwrap();
            prop_assert_eq!(&trace, &encode_trace(&expected).unwrap());
            let replayed = replay(&document, &trace, None).unwrap();
            prop_assert_eq!(replayed.lasso, actual.lasso);
        }
    }
}

#[test]
fn missing_behavior_and_unstarted_checks_have_different_coverage() {
    let source = MODEL.replace("init { not done }", "init { false }");
    let document = prepare(&source).unwrap();
    let options = CheckOptions::default();
    let observed = check_with_trigger_coverage(&document, "Fixed", "Progress", None, &options);
    assert_eq!(
        observed.result.unwrap_err().kind,
        DiagnosticKind::NoInitialState
    );
    assert!(observed.work > 0);
    let TriggerCoverage::Observed {
        admissible_instances,
        initialized_instances,
        scans,
    } = observed.trigger_coverage
    else {
        panic!("expected a completed initialization check");
    };
    assert_eq!((admissible_instances, initialized_instances), (1, 0));
    assert!(!scans.exhaustive);
    assert_eq!(scans.responses, [ResponseCoverage::default()]);

    let cutoff = CheckOptions {
        work_limit: Some(0),
        ..Default::default()
    };
    let observed =
        check_with_trigger_coverage(&document, "Free", "Progress", Some(&pin(true)), &cutoff);
    assert_eq!(observed.result.unwrap().outcome, Outcome::Cutoff);
    assert_eq!(observed.trigger_coverage, TriggerCoverage::NotStarted);
    assert_eq!(observed.work, 0);

    let observed = check_with_trigger_coverage(&document, "Fixed", "Waiting", None, &options);
    assert_eq!(
        observed.result.unwrap_err().kind,
        DiagnosticKind::NoInitialState
    );
    assert_eq!(observed.trigger_coverage, TriggerCoverage::NotApplicable);
}

#[test]
fn evaluation_error_retains_a_completed_trigger_scan() {
    let document = prepare(
        r"
        model Delivery {
          var done: Bool
          var queue: Seq<Bool, 1>

          init { not done and queue == [] }
          action deliver() when not done { done := true }

          temporal Progress = always((not done) implies eventually(done and head(queue)))
          scenario Default {}
          check Progress in Default
        }
        ",
    )
    .unwrap();
    let observed =
        check_with_trigger_coverage(&document, "Default", "Progress", None, &Default::default());
    assert_eq!(
        observed.result.unwrap_err().kind,
        DiagnosticKind::Evaluation
    );
    let TriggerCoverage::Observed { scans, .. } = observed.trigger_coverage else {
        panic!("expected trigger coverage before the evaluation error");
    };
    assert!(!scans.exhaustive);
    assert_eq!(
        scans.responses,
        [ResponseCoverage {
            pending: 1,
            pending_seeds: 1,
            ..Default::default()
        }]
    );
}
