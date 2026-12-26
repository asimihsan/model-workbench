use model_workbench::{
    BehaviorPath, ContrastAssessment, ContrastOptions, ContrastStatus, Outcome, Value,
    assess_behavior_contrast, check, encode_trace, prepare,
};

const SOURCE: &str = r"
model AlignedCalls {
  enum Phase { Start, First, Second, End }
  const alternative: Bool
  const canFinish: Bool
  var phase: Phase
  var near: Bool
  var late: Bool
  var steady: Bool
  init { phase == Start and not near and not late and steady }
  action begin() when phase == Start {
    phase := First
    near := alternative
  }
  action advance() when phase == First {
    phase := Second
    near := false
    late := alternative
  }
  action finish() when phase == Second and canFinish {
    phase := End
    late := false
  }
  invariant Safe = alternative or phase != End
  scenario Base { bind alternative = false bind canFinish = true }
  scenario Changed extends Base { bind alternative = true }
  scenario Blocked extends Changed { bind canFinish = false }
  check Safe in Base
  check Safe in Changed
  check Safe in Blocked
}
";

#[test]
fn requested_observations_retain_differences_after_reconvergence() {
    let document = prepare(SOURCE).unwrap();
    let trace = encode_trace(&check(&document, "Base", "Safe", None).unwrap()).unwrap();
    let names = ["late", "steady", "near"].map(str::to_owned);
    let run = |alternative, work_limit| {
        assess_behavior_contrast(
            &document,
            "Safe",
            "Base",
            alternative,
            &ContrastOptions {
                baseline_trace: Some(&trace),
                observables: &names,
                work_limit,
                ..Default::default()
            },
        )
        .unwrap()
    };
    let full = run("Changed", None);
    assert_eq!(full.status, ContrastStatus::Complete);
    assert_eq!(
        full.alternative.check.unwrap().result.unwrap().outcome,
        Outcome::Holds
    );
    let Some(ContrastAssessment::Behavior(path)) = full.assessment else {
        panic!("expected an aligned behavior path");
    };
    assert!(matches!(path.path, BehaviorPath::Completed));
    assert_eq!(path.first_difference.unwrap().state, 1);
    let report = path.observations.unwrap();
    assert_eq!((report.compared_states, report.scheduled_states), (4, 4));
    let [late, steady, near] = report.variables.as_slice() else {
        panic!("expected three observed variables");
    };
    assert_eq!(
        (
            &*late.name,
            late.first_different_state,
            late.differing_states
        ),
        ("late", Some(2), 1)
    );
    assert_eq!(
        (
            &*near.name,
            near.first_different_state,
            near.differing_states
        ),
        ("near", Some(1), 1)
    );
    assert_eq!(
        (steady.first_different_state, steady.differing_states),
        (None, 0)
    );
    for variable in [late, near] {
        assert_eq!(variable.last_state_differs, Some(false));
        let values = variable.first_difference.as_ref().unwrap();
        assert_eq!(values.baseline, Value::Bool(false));
        assert_eq!(values.alternative, Value::Bool(true));
    }

    let blocked = run("Blocked", None);
    assert_eq!(blocked.status, ContrastStatus::Complete);
    let Some(ContrastAssessment::Behavior(path)) = blocked.assessment else {
        panic!("expected an aligned behavior path");
    };
    assert!(matches!(path.path, BehaviorPath::Blocked(_)));
    let report = path.observations.unwrap();
    assert_eq!((report.compared_states, report.scheduled_states), (3, 4));
    assert_eq!(report.variables[0].last_state_differs, Some(true));

    let mut saw_partial_observations = false;
    for limit in 0..full.work {
        let partial = run("Changed", Some(limit));
        if let Some(ContrastAssessment::Behavior(path)) = partial.assessment {
            let report = path.observations.unwrap();
            let compared = report.compared_states;
            assert!(compared <= 4);
            if let Some(difference) = &path.first_difference {
                assert!(difference.state < compared, "work limit {limit}");
            }
            saw_partial_observations |= (1..4).contains(&compared);
            let [late, steady, near] = report.variables.as_slice() else {
                panic!("expected all requested variables even on a cutoff");
            };
            assert_eq!(late.differing_states, usize::from(compared > 2));
            assert_eq!(near.differing_states, usize::from(compared > 1));
            assert_eq!(steady.differing_states, 0);
            assert_eq!(steady.last_state_differs, (compared != 0).then_some(false));
        }
    }
    assert!(saw_partial_observations);
}

#[test]
fn temporal_observations_include_the_closing_attempt_even_when_the_loop_opens() {
    let document = prepare(
        r"
        model ProjectedPoll {
          const changes: Bool
          var ready: Bool
          var flag: Bool
          init { not ready and not flag }
          action poll() when true { flag := if changes then not flag else flag }
          temporal Progress = always(not ready implies eventually(ready))
          scenario Base { bind changes = false }
          scenario Changed { bind changes = true }
          check Progress in Base
          check Progress in Changed
        }
        ",
    )
    .unwrap();
    let mut baseline = check(&document, "Base", "Progress", None).unwrap();
    let witness = baseline.witness.as_mut().unwrap();
    assert_eq!(witness.steps.len(), 1);
    witness.steps[0].action = "poll".into();
    let trace = encode_trace(&baseline).unwrap();
    let result = assess_behavior_contrast(
        &document,
        "Progress",
        "Base",
        "Changed",
        &ContrastOptions {
            baseline_trace: Some(&trace),
            observables: &["flag".into(), "ready".into()],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(result.status, ContrastStatus::Complete);
    let Some(ContrastAssessment::Behavior(path)) = result.assessment else {
        panic!("expected a behavior assessment");
    };
    assert_eq!(path.disposition(), Some("loop_open"));
    let observations = path.observations.unwrap();
    assert_eq!(
        (observations.compared_states, observations.scheduled_states),
        (2, 2)
    );
    assert_eq!(observations.variables[0].first_different_state, Some(1));
    assert_eq!(observations.variables[1].differing_states, 0);
}

#[test]
fn invalid_observation_requests_are_rejected_before_work() {
    let document = prepare(SOURCE).unwrap();
    for names in [
        vec!["missing".into()],
        vec!["near".into(), "near".into()],
        vec!["near".into(); 17],
    ] {
        let error = assess_behavior_contrast(
            &document,
            "Safe",
            "Base",
            "Changed",
            &ContrastOptions {
                observables: &names,
                work_limit: Some(0),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(error.kind, model_workbench::DiagnosticKind::Input);
    }
}
