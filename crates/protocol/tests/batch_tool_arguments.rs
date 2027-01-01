use model_workbench_protocol::{
    WorkUnits,
    check::v2::SolverMode,
    tools::batch::{CheckAllToolArguments, CompareScenariosToolArguments},
    wire::{check::CheckRequest, describe::DescribeRequest},
};
use serde_json::json;

#[test]
fn check_all_preserves_exact_filters_and_defaults_sharing() {
    let no_filters: CheckAllToolArguments =
        serde_json::from_value(json!({"source":"m","solver":"auto","work_limit":"0"})).unwrap();
    assert!(no_filters.share_safety());
    let DescribeRequest::Describe(no_filters) = no_filters.describe_request();
    assert!(no_filters.filters.is_empty());

    let args: CheckAllToolArguments = serde_json::from_value(json!({
        "source":"m","solver":"exhaustive","work_limit":"5","scenarios":["Z","A"],
        "properties":["P2","P1"],"share_safety":false
    }))
    .unwrap();
    assert!(!args.share_safety());
    let DescribeRequest::Describe(declaration) = args.describe_request();
    assert!(declaration.include_variables);
    assert_eq!(declaration.filters.scenarios, ["Z", "A"]);
    assert_eq!(declaration.filters.properties, ["P2", "P1"]);
    let CheckRequest::CheckVerified(request) = args.row_request("A", "P2") else {
        panic!("expected a verified row");
    };
    assert_eq!(request.solver, SolverMode::Exhaustive);
    assert_eq!(request.options.work_limit, Some(WorkUnits(5)));
    assert_eq!(request.source, "m");
    assert_eq!(request.scenario, "A");
    assert_eq!(request.property, "P2");
    assert!(request.instance.is_none());
}

#[test]
fn one_sided_batch_filters_preserve_an_empty_opposite_list() {
    let query = json!({"source":"m","solver":"auto","work_limit":"1"});
    let omitted: CheckAllToolArguments = serde_json::from_value(query.clone()).unwrap();
    assert!(
        serde_json::to_value(omitted.describe_request())
            .unwrap()
            .get("filters")
            .is_none()
    );
    for (field, other) in [("scenarios", "properties"), ("properties", "scenarios")] {
        let mut input = query.clone();
        input[field] = json!(["Z", "A"]);
        let args: CheckAllToolArguments = serde_json::from_value(input).unwrap();
        let wire = serde_json::to_value(args.describe_request()).unwrap();
        assert_eq!(wire["filters"][field], json!(["Z", "A"]));
        assert_eq!(wire["filters"][other], json!([]));
    }
    for field in ["scenarios", "properties", "share_safety"] {
        let mut input = query.clone();
        input[field] = json!(null);
        assert!(
            serde_json::from_value::<CheckAllToolArguments>(input).is_err(),
            "{field}"
        );
    }
}

#[test]
fn comparison_keeps_the_baseline_first_and_the_budget_per_row() {
    let args: CompareScenariosToolArguments = serde_json::from_value(json!({
        "source":"m","solver":"auto","work_limit":"5000000","property":"P","scenarios":["Z","B","A"]
    }))
    .unwrap();
    let rows: Vec<_> = args.row_requests().collect();
    for (row, scenario) in rows.iter().zip(["Z", "B", "A"]) {
        let CheckRequest::CheckVerified(row) = row else {
            panic!("expected a verified comparison row");
        };
        assert_eq!(row.scenario, scenario);
        assert_eq!(row.property, "P");
        assert_eq!(row.options.work_limit, Some(WorkUnits(5_000_000)));
    }
    assert_eq!(rows.len(), 3);
}

#[test]
fn ordered_lists_enforce_distinct_elements_and_each_root_has_distinct_limits() {
    for invalid in [
        json!(null),
        json!([]),
        json!(["Z", "Z"]),
        json!(["A", " "]),
        json!(["A", 1]),
    ] {
        assert!(
            serde_json::from_value::<CheckAllToolArguments>(
                json!({"source":"m","solver":"auto","work_limit":"1","scenarios":invalid})
            )
            .is_err()
        );
        assert!(serde_json::from_value::<CompareScenariosToolArguments>(
            json!({"source":"m","solver":"auto","work_limit":"1","property":"P","scenarios":invalid})
        ).is_err());
    }
    let names = (0..32).map(|index| format!("S{index}")).collect::<Vec<_>>();
    assert!(
        serde_json::from_value::<CompareScenariosToolArguments>(
            json!({"source":"m","solver":"auto","work_limit":"1","property":"P","scenarios":names})
        )
        .is_ok()
    );
    assert!(
        serde_json::from_value::<CheckAllToolArguments>(
            json!({"source":"m","solver":"auto","work_limit":"1","scenarios":["S"]})
        )
        .is_ok()
    );
    assert!(
        serde_json::from_value::<CompareScenariosToolArguments>(
            json!({"source":"m","solver":"auto","work_limit":"1","property":"P","scenarios":["S"]})
        )
        .is_err()
    );
    let mut extra = names;
    extra.push("Extra".into());
    assert!(
        serde_json::from_value::<CheckAllToolArguments>(
            json!({"source":"m","solver":"auto","work_limit":"1","properties":extra})
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<CompareScenariosToolArguments>(
            json!({"source":"m","solver":"auto","work_limit":"1","property":"P","scenarios":extra})
        )
        .is_err()
    );
}

#[cfg(feature = "report-schema")]
#[test]
fn generated_batch_roots_preserve_closed_distinct_list_registrations() {
    let load = |name| {
        let root = model_workbench_protocol::schema_catalog::ENTRIES
            .iter()
            .find(|entry| entry.name == name)
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&root.bytes().unwrap()).unwrap()
    };
    let all = load("tool-check-all-arguments");
    let comparison = load("tool-compare-scenarios-arguments");
    assert_eq!(all["additionalProperties"], false);
    assert_eq!(comparison["additionalProperties"], false);
    assert_eq!(all["required"], json!(["source", "solver", "work_limit"]));
    assert_eq!(
        comparison["required"],
        json!(["source", "property", "scenarios", "solver", "work_limit"])
    );
    for (schema, minimum) in [(&all, 1), (&comparison, 2)] {
        let names = &schema["properties"]["scenarios"];
        assert_eq!(names["minItems"], minimum);
        assert_eq!(names["maxItems"], 32);
        assert_eq!(names["uniqueItems"], true);
        assert_eq!(names["items"]["maxLength"], 65_536);
    }
}
