// Independent schedule enumeration. A parcel can leave Coming once and
// there is only one signature, so three calls cover every legal history.
use std::collections::BTreeSet;

use model_workbench::{
    BehaviorPath, ContrastAssessment, ContrastStatus, Outcome, SessionInstance,
    assess_behavior_contrast,
};

use super::*;

const SOURCE: &str = include_str!("../../../../examples/parcel-signature/two_reasons.model");
const PROPERTY: &str = "NothingLost";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Operation {
    Tear,
    Soak,
    Take,
    Sign,
}
use Operation::*;
type Call = (Operation, usize);

fn legal(history: &[Call], (op, p): Call, new_rule: bool) -> bool {
    if op == Sign {
        history.contains(&(Take, p))
            && !history
                .iter()
                .any(|&(action, _)| action == Sign || (!new_rule && action == Soak))
    } else {
        !history
            .iter()
            .any(|&(action, id)| action != Sign && id == p)
    }
}

fn lost(history: &[Call]) -> bool {
    let has = |op| history.iter().any(|&(action, _)| action == op);
    has(Sign) && (has(Tear) || has(Soak))
}

fn input((op, p): Call) -> SessionCall {
    let action = match op {
        Tear => "tear",
        Soak => "soak",
        Take => "take",
        Sign => "sign",
    };
    SessionCall::new(
        action,
        [Binding::new("p", Value::atom("Parcel", ["P1", "P2"][p]))],
    )
}

fn enumerate(
    instance: &SessionInstance<'_>,
    new_rule: bool,
    history: &mut Vec<Call>,
    failures: &mut BTreeSet<Vec<Call>>,
) {
    let mut session = instance.open(LIMIT).unwrap();
    session.select_unique_initial().unwrap();
    for &call in history.iter() {
        let command = input(call);
        session.apply(&command.action, &command.arguments).unwrap();
    }
    assert_eq!(session.evaluate().unwrap(), !lost(history), "{history:?}");
    let choices = [Tear, Soak, Take, Sign]
        .into_iter()
        .flat_map(|op| [(op, 0), (op, 1)])
        .filter(|&call| legal(history, call, new_rule))
        .collect::<Vec<_>>();
    let actual = session
        .enabled_edges()
        .unwrap()
        .into_iter()
        .map(|step| SessionCall::new(step.action, step.arguments))
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        choices.iter().copied().map(input).collect::<Vec<_>>(),
        "{history:?}"
    );
    if lost(history) {
        assert!(choices.is_empty());
        assert!(failures.insert(history.clone()));
        return;
    }
    for choice in choices {
        assert!(history.len() < 3);
        history.push(choice);
        enumerate(instance, new_rule, history, failures);
        history.pop();
    }
}

#[test]
fn shared_first_witness_hides_four_other_first_failure_schedules() {
    let document = prepare(SOURCE).unwrap();
    let schedules = |scenario, new_rule| {
        let model = SessionModel::prepare(&document, scenario, PROPERTY).unwrap();
        let instance = model.bind(None, LIMIT).unwrap();
        let mut failures = BTreeSet::new();
        enumerate(&instance, new_rule, &mut vec![], &mut failures);
        failures
    };
    let old = schedules("Old", false);
    let new = schedules("New", true);
    assert_eq!(old.len(), 8);
    assert!(old.is_subset(&new));
    // In particular, signing *before* the rain is a shared failure.
    assert!(old.contains(&vec![(Take, 0), (Sign, 0), (Soak, 1)]));
    let distinct = new.difference(&old).cloned().collect::<BTreeSet<_>>();
    let expected = BTreeSet::from([
        vec![(Soak, 0), (Take, 1), (Sign, 1)],
        vec![(Take, 1), (Soak, 0), (Sign, 1)],
        vec![(Soak, 1), (Take, 0), (Sign, 0)],
        vec![(Take, 0), (Soak, 1), (Sign, 0)],
    ]);
    assert_eq!(distinct, expected);
    for path in &distinct {
        assert!(!legal(&path[..2], path[2], false));
    }
    let report =
        assess_behavior_contrast(&document, PROPERTY, "New", "Old", &Default::default()).unwrap();
    assert_eq!(report.status, ContrastStatus::Complete);
    let Some(ContrastAssessment::Behavior(assessment)) = report.assessment else {
        panic!("expected behavior contrast")
    };
    assert!(matches!(assessment.path, BehaviorPath::Completed));
    assert_eq!(assessment.first_false, Some(3));
    assert_eq!(
        report.alternative.check.unwrap().result.unwrap().outcome,
        Outcome::Violation
    );
    let trace = report.baseline.trace.unwrap();
    let witness = &trace.replay().witness;
    assert_eq!(witness.steps[0].action, "tear");
    let calls = witness
        .steps
        .iter()
        .map(|s| SessionCall::new(&s.action, s.arguments.clone()))
        .collect::<Vec<_>>();
    assert!(
        old.iter()
            .any(|path| path.iter().copied().map(input).eq(calls.iter().cloned()))
    );
}
