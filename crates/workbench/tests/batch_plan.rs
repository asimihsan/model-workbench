use model_workbench::{
    BatchCheckOptions, BatchCheckPlan, DiagnosticKind, Outcome, SolverMode, SolverVerdict, prepare,
};
use model_workbench_protocol::check::v2::BatchFilters;

#[test]
fn selected_plan_preserves_source_identity_order_and_per_query_work() {
    let source = r"
model Orders {
    var ready: Bool
    init { not ready }
    action advance() when not ready { ready := true }
    invariant BooleanValue = ready or not ready
    invariant NeverReady = not ready
    predicate Ready = ready
    scenario First {}
    scenario Second {}
    check BooleanValue in First expect holds
    find reachable Ready in First expect found
    check NeverReady in Second expect violation
}
";
    let document = prepare(source).unwrap();
    let same_source = prepare(source).unwrap();
    let changed_source = prepare(&format!("{source}\n")).unwrap();
    let options = BatchCheckOptions {
        solver: Some(SolverMode::Exhaustive),
        save_traces: true,
        ..Default::default()
    };
    let plan = BatchCheckPlan::prepare(
        &document,
        BatchFilters {
            scenarios: vec![],
            properties: vec!["NeverReady".into(), "BooleanValue".into()],
        },
        options,
    )
    .unwrap();
    assert_eq!(plan.source_sha256(), document.source_sha256());
    assert_eq!(plan.model(), "Orders");
    assert_eq!(plan.selection().indices, [0, 2]);
    assert_eq!(plan.query(0).unwrap().property, "BooleanValue");
    assert_eq!(plan.query(1).unwrap().property, "NeverReady");
    assert!(plan.query(2).is_none());
    assert_eq!(
        (plan.proposed_group_len(0), plan.proposed_group_len(2)),
        (1, 0)
    );
    assert!(plan.options().save_traces);
    assert!(
        matches!(plan.sequential(&changed_source), Err(error) if error.kind == DiagnosticKind::Input)
    );

    assert_eq!(
        plan.check_independent(&changed_source, 0).unwrap_err().kind,
        DiagnosticKind::Input
    );
    assert_eq!(
        plan.check_independent(&same_source, 2).unwrap_err().kind,
        DiagnosticKind::Input
    );

    let reports = plan.sequential(&same_source).unwrap().collect::<Vec<_>>();
    assert_eq!(reports.len(), 2);
    for (position, ((query, report), outcome)) in reports
        .into_iter()
        .zip([Outcome::Holds, Outcome::Violation])
        .enumerate()
    {
        let report = report.unwrap();
        assert_eq!(report.selection().scenario, query.scenario);
        assert_eq!(report.selection().property, query.property);
        assert_eq!(report.source_sha256, plan.source_sha256());
        assert_eq!(report.verdict(), SolverVerdict::Query(outcome));
        let ordinary = model_workbench::check_with_verified_solver(
            &same_source,
            &query.scenario,
            &query.property,
            &plan.options().check,
            Some(SolverMode::Exhaustive),
        )
        .unwrap();
        let wire = |report: &model_workbench::SolverCheckReport| {
            serde_json::to_value(model_workbench_protocol::check::v2::CheckResultV2::from(
                report,
            ))
            .unwrap()
        };
        assert_eq!(wire(&report), wire(&ordinary));
        let independent = plan.check_independent(&same_source, position).unwrap();
        assert_eq!(wire(&independent), wire(&ordinary));
    }
}

#[cfg(feature = "shared-safety-study")]
#[test]
fn shared_plan_bounds_groups_and_stops_at_other_query_kinds() {
    let mut source = String::from(
        "model Groups { var bit: Bool init { not bit } predicate Ready = not bit scenario S {}",
    );
    for index in 0..10 {
        source.push_str(&format!(" invariant Safe{index} = bit or not bit"));
    }
    for index in 0..10 {
        source.push_str(&format!(" check Safe{index} in S expect holds"));
    }
    source.push_str(" find reachable Ready in S expect found }");
    let document = prepare(&source).unwrap();
    let plan = BatchCheckPlan::prepare(
        &document,
        BatchFilters::default(),
        BatchCheckOptions {
            share_safety: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(plan.proposed_group_len(0), 8);
    assert_eq!(plan.proposed_group_len(8), 2);
    assert_eq!(plan.proposed_group_len(10), 1);
    assert_eq!(plan.proposed_group_len(11), 0);
    let changed = prepare(&format!("{source}\n")).unwrap();
    assert!(
        matches!(plan.sequential_group(&changed, 0), Err(error) if error.kind == DiagnosticKind::Input)
    );
    assert!(
        matches!(plan.sequential_group(&document, 11), Err(error) if error.kind == DiagnosticKind::Input)
    );

    let grouped = [0, 8, 10].map(|start| {
        plan.sequential_group(&document, start)
            .unwrap()
            .collect::<Vec<_>>()
    });
    assert_eq!(grouped.each_ref().map(Vec::len), [8, 2, 1]);
    let semantic = |result: &model_workbench::SolverCheckReport| {
        serde_json::to_value(model_workbench_protocol::check::v2::CheckResultV2::from(
            result,
        ))
        .unwrap()
    };
    let actual = plan.sequential(&document).unwrap().collect::<Vec<_>>();
    assert_eq!(actual.len(), 11);
    for (index, ((query, report), (group_query, group_report))) in actual
        .into_iter()
        .zip(grouped.into_iter().flatten())
        .enumerate()
    {
        assert_eq!(query, plan.query(index).unwrap());
        assert_eq!(query, group_query);
        let expected = if index == 10 {
            Outcome::Found
        } else {
            Outcome::Holds
        };
        let report = report.unwrap();
        assert_eq!(report.verdict(), SolverVerdict::Query(expected));
        assert_eq!(semantic(&report), semantic(&group_report.unwrap()));
    }
}
