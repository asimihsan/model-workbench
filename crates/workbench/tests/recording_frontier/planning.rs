use model_workbench::CommandPlan;

use super::*;

#[test]
fn planning_requires_every_history_and_retains_the_frontier_on_cutoff() {
    let document = prepare(MODEL).unwrap();
    let model = SessionModel::prepare(&document, "S", "Safe").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let open = |limit| {
        instance
            .observation_frontier(limit, 16, |_| Ok(Some(())))
            .unwrap()
    };

    let initial = FrontierStatus::Compatible { step: 0, paths: 2 };
    let expose = FrontierCall::named("expose", []);
    let alternatives = [expose.clone(), FrontierCall::named("idle", [])];
    let mut disabled = open(LIMIT);
    let before = disabled.example_path();
    assert_eq!(
        disabled.plan_command(&[expose]).unwrap(),
        CommandPlan::Disabled
    );
    assert_eq!(disabled.status(), initial);
    assert_eq!(disabled.example_path(), before);

    let mut reference = open(LIMIT);
    assert!(reference.command_enabled(&alternatives).unwrap());
    let preflight_work = reference.work();
    let advanced = reference
        .advance(&alternatives, |_, _, _, _| Ok(Some(())))
        .unwrap();
    let exact_work = reference.work();

    let mut finished = open(exact_work);
    assert_eq!(
        finished.plan_command(&alternatives).unwrap(),
        CommandPlan::Advanced
    );
    assert_eq!(finished.status(), advanced);
    assert_eq!(finished.example_path(), reference.example_path());
    assert_eq!(finished.work(), exact_work);

    for limit in [preflight_work - 1, exact_work - 1] {
        let mut stopped = open(limit);
        assert_eq!(
            stopped.plan_command(&alternatives).unwrap(),
            CommandPlan::Cutoff
        );
        assert_eq!(stopped.status(), initial);
        assert_eq!(stopped.example_path(), before);
        assert!(stopped.work() <= limit);
    }
}
