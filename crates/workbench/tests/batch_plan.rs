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
        "model Groups { var bit: Bool init { not bit } action tick() when true { bit := bit } predicate Ready = not bit scenario S {}",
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
    let mut sequential = plan.sequential(&document).unwrap();
    assert_eq!(sequential.sharing_stats(), Default::default());
    let actual = sequential.by_ref().collect::<Vec<_>>();
    // One self-loop per physical walk, charged once per safety property.
    // The final reachability query must contribute nothing.
    assert_eq!(
        sequential.sharing_stats(),
        model_workbench::SharingStats {
            groups: 2,
            queries: 10,
            generated_edges: 2,
            query_edges: 10,
        }
    );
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

#[cfg(feature = "shared-safety-study")]
#[test]
fn early_retirement_counts_only_the_prefix_but_the_whole_group_is_evaluated_at_once() {
    let document = prepare(
        r"
model Prefix {
    var bit: Bool
    init { not bit }
    action set() when true { bit := true }
    invariant Early = not bit
    invariant Full = bit or not bit
    scenario S {}
    check Early in S expect violation
    check Full in S expect holds
}",
    )
    .unwrap();
    let plan = BatchCheckPlan::prepare(
        &document,
        BatchFilters::default(),
        BatchCheckOptions {
            share_safety: true,
            ..Default::default()
        },
    )
    .unwrap();
    let mut rows = plan.sequential(&document).unwrap();
    let stats = model_workbench::SharingStats {
        groups: 1,
        queries: 2,
        generated_edges: 2,
        query_edges: 3,
    };
    for outcome in [Outcome::Violation, Outcome::Holds] {
        assert_eq!(
            rows.next().unwrap().1.unwrap().verdict(),
            SolverVerdict::Query(outcome)
        );
        assert_eq!(rows.sharing_stats(), stats);
    }
    assert!(rows.next().is_none());
    assert_eq!(rows.sharing_stats(), stats);
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(40))]
    #[test]
    fn describe_selects_only_declared_pairs(mask in 1u8..16, scenarios in 0u8..4, properties in 0u8..4) {
        use serde_json::{Value, json};
        let mut source = String::from("model Pairs { invariant A = true invariant B = true scenario X {} scenario Y {}\n");
        let mut rows = Vec::new();
        for (i, (s, p)) in [("Y","A"),("X","B"),("X","A"),("Y","B")].into_iter().enumerate() {
            if mask & (1 << i) != 0 {
                source.push_str(&format!("check {p} in {s}\n"));
                rows.push((s,p));
            }
        }
        source.push('}');
        let names = |bits:u8, options:[&'static str;2]| options.into_iter().enumerate()
            .filter_map(|(i, name)| (bits & (1 << i) != 0).then_some(name)).collect::<Vec<_>>();
        let ss = names(scenarios, ["X","Y"]);
        let ps = names(properties, ["B","A"]);
        let selected: Vec<_> = rows.iter().enumerate().filter_map(|(i,(s,p))|
            ((ss.is_empty() || ss.contains(s)) && (ps.is_empty() || ps.contains(p))).then_some(i)).collect();
        let matches = ss.iter().all(|s| selected.iter().any(|&i| rows[i].0 == *s))
            && ps.iter().all(|p| selected.iter().any(|&i| rows[i].1 == *p));
        let request = json!({"operation":"describe","source":source,"include_variables":true,
            "filters":{"scenarios":ss,"properties":ps}});
        let response:Value=serde_json::from_str(&model_workbench::wire::execute_json(&request.to_string())).unwrap();
        proptest::prop_assert_eq!(response["ok"].as_bool(),Some(matches),"{}",response);
        if matches {
            let report=&response["report"];
            proptest::prop_assert_eq!(report["description"]["queries"].as_array().unwrap().len(),rows.len());
            if ss.is_empty() && ps.is_empty() {
                proptest::prop_assert!(report.get("selection").is_none());
            } else {
                let missing=(ss.len()*ps.len()).saturating_sub(selected.len());
                proptest::prop_assert_eq!(&report["selection"]["indices"],&json!(selected));
                proptest::prop_assert_eq!(&report["selection"]["missing_combinations"],&json!(missing.to_string()));
            }
        }
    }
}

#[test]
fn describe_requires_named_filter_fields() {
    for filters in [r#"[["fifo"],[]]"#, "[[],[]]", "null"] {
        let request = serde_json::json!({
            "operation":"describe",
            "source":include_str!("../../../examples/rollback/rollback.model"),
            "filters":serde_json::from_str::<serde_json::Value>(filters).unwrap()
        });
        let reply = model_workbench::wire::execute_json(&request.to_string());
        let value: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(value["ok"], false, "{filters}: {reply}");
        assert!(value.get("report").is_none());
    }
}

#[cfg(feature = "shared-safety-study")]
proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(32))]
    #[test]
    fn only_fixed_scenarios_reserve_a_worker_for_multiple_rows(
        parent in 0u8..4, child in 0u8..4, filter in proptest::bool::ANY
    ) {
        let binds = |mask: u8, value: bool| {
            ["left", "right"]
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, name)| format!("bind {name} = {value} "))
                .collect::<String>()
        };
        let source = format!(
            "model Choices {{
                const left: Bool const right: Bool
                var bit: Bool init {{ not bit }}
                action set() when left or right {{ bit := true }}
                invariant Early = not bit
                invariant Full = bit or not bit
                scenario Base {{ {} }}
                scenario Child extends Base {{ {} }}
                check Early in Base check Full in Base
                check Early in Child check Full in Child
            }}",
            binds(parent, false),
            binds(child, true)
        );
        let document = prepare(&source).unwrap();
        let filters = BatchFilters {
            scenarios: if filter { vec!["Child".into()] } else { vec![] },
            ..Default::default()
        };
        let plan = BatchCheckPlan::prepare(
            &document,
            filters,
            BatchCheckOptions {
                share_safety: true,
                ..Default::default()
            },
        )
        .unwrap();
        let offset = if filter { 0 } else { 2 };
        if !filter {
            proptest::prop_assert_eq!(plan.proposed_group_len(0), if parent == 3 { 2 } else { 1 });
        }
        proptest::prop_assert_eq!(
            plan.proposed_group_len(offset),
            if parent | child == 3 { 2 } else { 1 }
        );
        let mut rows = plan.sequential(&document).unwrap();
        for (index, (_, result)) in rows.by_ref().enumerate() {
            let expected = plan.check_independent(&document, index).unwrap();
            proptest::prop_assert_eq!(result.unwrap().verdict(), expected.verdict());
        }
        proptest::prop_assert_eq!(
            rows.sharing_stats().groups,
            usize::from(!filter && parent == 3) + usize::from(parent | child == 3)
        );
    }
}

#[cfg(feature = "shared-safety-study")]
#[test]
fn two_free_queries_do_not_collapse_to_one_worker() {
    let document = prepare(
        "model Free {
            const flag: Bool
            var bit: Bool
            init { not bit }
            action set() when flag { bit := true }
            invariant First = not bit
            invariant Second = bit or not bit
            scenario S {}
            check First in S
            check Second in S
        }",
    )
    .unwrap();
    let plan = BatchCheckPlan::prepare(
        &document,
        BatchFilters::default(),
        BatchCheckOptions {
            share_safety: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(plan.proposed_group_len(0), 1);
    assert_eq!(plan.proposed_group_len(1), 1);
}
