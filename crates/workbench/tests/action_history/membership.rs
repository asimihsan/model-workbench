use model_workbench::{HistoryMembershipChange, MembershipDirection};

use super::*;

fn added(stage: usize, variable: &str) -> HistoryMembershipChange {
    HistoryMembershipChange {
        stage,
        variable: variable.into(),
        direction: MembershipDirection::Added,
    }
}

#[test]
fn a_named_replay_cannot_claim_visibility_established_by_a_snapshot() {
    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Replay", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let drop = call("dropEvent", "event", "Alpha");
    let request = call("requestReplay", "event", "Alpha");
    let replay = call("showReplay", "delivery", "Alpha");
    let snapshot = call("showSnapshot", "item", "Alpha");
    let pattern = recovery_pattern();
    let changes = [added(1, "dropped"), added(3, "visible")];
    for (calls, expected) in [
        (
            vec![
                drop.clone(),
                request.clone(),
                replay.clone(),
                snapshot.clone(),
            ],
            ActionHistoryFinding::Matched {
                steps: vec![1, 2, 3],
            },
        ),
        (
            vec![drop, request, snapshot, replay],
            ActionHistoryFinding::AbsentInPrefix,
        ),
    ] {
        let run = bound.run(None, &calls, LIMIT).unwrap();
        assert!(run.failure.is_none());
        let action_only = bound
            .match_action_history(&run.prefix, &pattern, LIMIT, 4)
            .unwrap();
        assert!(matches!(
            action_only.finding,
            ActionHistoryFinding::Matched { .. }
        ));
        let observed = bound
            .match_action_history_with_membership(
                &run.prefix,
                &pattern,
                &changes,
                action_only.model_work,
                4,
            )
            .unwrap();
        assert_eq!(observed.finding, expected);
        assert_eq!(observed.model_work, action_only.model_work);
        assert!(matches!(bound.match_action_history_with_membership(
            &run.prefix, &pattern, &changes, action_only.model_work - 1, 4,
        ), Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Cutoff));
    }
}

#[test]
fn membership_requirements_check_direction_and_set_sort() {
    let source = r"
model Visibility {
  enum Event { Alpha, Beta }
  enum Snapshot { Alpha, Beta }
  var visible: Set<Event>
  var snapshots: Set<Snapshot>
  init { visible == {Alpha, Beta} and snapshots == {} }
  action hide(item: Event) when item in visible { visible := {} }
  action hideOther(item: Event) when Beta in visible { visible := {Alpha} }
  invariant Defined = true
  scenario Visible {}
  check Defined in Visible expect holds
}
";
    let document = prepare(source).unwrap();
    let model = SessionModel::prepare(&document, "Visible", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let run = bound
        .run(None, &[call("hide", "item", "Alpha")], LIMIT)
        .unwrap();
    assert!(run.failure.is_none());
    let pattern = pattern(&[("hide", "item")]);
    let removed = HistoryMembershipChange {
        stage: 1,
        variable: "visible".into(),
        direction: MembershipDirection::Removed,
    };
    for (requirement, finding) in [
        (removed, ActionHistoryFinding::Matched { steps: vec![1] }),
        (added(1, "visible"), ActionHistoryFinding::AbsentInPrefix),
    ] {
        let report = bound
            .match_action_history_with_membership(&run.prefix, &pattern, &[requirement], LIMIT, 1)
            .unwrap();
        assert_eq!(report.finding, finding);
    }
    for requirements in [
        vec![added(1, "snapshots")],
        vec![added(1, "missing")],
        vec![added(0, "visible")],
        vec![added(2, "visible")],
    ] {
        assert!(matches!(bound.match_action_history_with_membership(
            &run.prefix, &pattern, &requirements, 0, 0,
        ), Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Input));
    }
    let two_stages = ActionHistoryPattern {
        identity: pattern.identity.clone(),
        stages: vec![stage("hideOther", "item"), stage("hide", "item")],
    };
    assert!(matches!(
        bound.match_action_history_with_membership(
            &run.prefix, &two_stages, &[added(1, "visible"), added(1, "visible")], 0, 0,
        ),
        Err(SessionError::Diagnostic(error)) if error.message.contains("one membership change")
    ));
    let other = bound
        .run(None, &[call("hideOther", "item", "Alpha")], LIMIT)
        .unwrap();
    assert!(other.failure.is_none());
    let other_pattern = ActionHistoryPattern {
        identity: pattern.identity,
        stages: vec![stage("hideOther", "item")],
    };
    let report = bound
        .match_action_history_with_membership(
            &other.prefix,
            &other_pattern,
            &[HistoryMembershipChange {
                direction: MembershipDirection::Removed,
                ..added(1, "visible")
            }],
            LIMIT,
            1,
        )
        .unwrap();
    assert_eq!(report.finding, ActionHistoryFinding::AbsentInPrefix);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn guarded_stages_match_independently_enumerated_membership_changes(
        trace in prop::collection::vec((0usize..4, any::<bool>()), 0..9),
        selectors in prop::collection::vec((0usize..4, any::<bool>()), 1..5),
        observation_limit in 0usize..10,
    ) {
        let document = prepare(SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Replay", "Defined").unwrap();
        let bound = model.bind(None, LIMIT).unwrap();
        let calls = trace.iter().map(|&(action, alpha)| {
            let (name, parameter) = ACTIONS[action];
            call(name, parameter, if alpha { "Alpha" } else { "Beta" })
        }).collect::<Vec<_>>();
        let query = pattern(&selectors.iter().map(|&(action, _)| ACTIONS[action]).collect::<Vec<_>>());
        let changes = selectors.iter().enumerate().filter(|(_, (_, guarded))| *guarded)
            .map(|(index, (action, _))| added(index + 1, if *action == 0 { "dropped" } else { "visible" }))
            .collect::<Vec<_>>();
        let run = bound.run(None, &calls, LIMIT).unwrap();
        prop_assert!(run.failure.is_none());
        let observed = observation_limit.min(trace.len());
        let first_drop = trace.iter().position(|&(action, alpha)| alpha && action == 0);
        let first_visibility = trace.iter().position(|&(action, alpha)| alpha && action >= 2);
        let expected = (0usize..1usize << observed)
            .filter(|mask| mask.count_ones() as usize == selectors.len())
            .map(|mask| (0..observed).filter(|index| mask & (1 << index) != 0).collect::<Vec<_>>())
            .filter(|positions| positions.iter().zip(&selectors).all(|(&index, &(selector, guarded))| {
                let state_change = if selector == 0 { first_drop } else { first_visibility };
                trace[index] == (selector, true) && (!guarded || state_change == Some(index))
            }))
            .min()
            .map(|steps| ActionHistoryFinding::Matched {
                steps: steps.into_iter().map(|index| index + 1).collect(),
            })
            .unwrap_or(if trace.len() == observed {
                ActionHistoryFinding::AbsentInPrefix
            } else {
                ActionHistoryFinding::ObservationLimit
            });
        let report = bound.match_action_history_with_membership(
            &run.prefix, &query, &changes, LIMIT, observation_limit,
        ).unwrap();
        prop_assert_eq!(report.finding, expected);
    }
}
