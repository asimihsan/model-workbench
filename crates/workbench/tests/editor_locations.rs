use model_workbench::wire::execute_json;
use model_workbench_protocol::editor::{Locations, Target};
use proptest::prelude::*;
use serde_json::{Value, json};

fn describe(source: &str) -> Locations {
    let mut request = json!({"operation":"describe","source":source,"include_variables":true});
    let answer =
        |req: &Value| serde_json::from_str::<Value>(&execute_json(&req.to_string())).unwrap();
    let original = answer(&request);
    request["include_locations"] = json!(true);
    let mut result = answer(&request);
    assert_eq!(result["ok"], true, "{result}");
    let locations = result["report"]
        .as_object_mut()
        .unwrap()
        .remove("locations")
        .unwrap();
    assert_eq!(original, result);
    serde_json::from_value(locations).unwrap()
}

#[test]
fn rollback_targets_an_exact_declared_pair() {
    let source = include_str!("../../../examples/rollback/rollback.model");
    let locations = describe(source);
    assert_eq!(
        locations.source_sha256,
        model_workbench::prepare(source).unwrap().source_sha256()
    );
    let queries = locations
        .declarations
        .iter()
        .filter_map(|d| {
            if let Target::Query { scenario } = d.target {
                Some((
                    d.span.text(source).unwrap(),
                    d.name.text(source).unwrap(),
                    scenario.text(source).unwrap(),
                ))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(queries.len(), 4);
    assert_eq!(
        queries[0],
        ("find reachable Quiescent in fifo", "Quiescent", "fifo")
    );
    assert_eq!(
        queries[3],
        (
            "check ConvergedWhenQuiescent in reorderable",
            "ConvergedWhenQuiescent",
            "reorderable"
        )
    );
    assert_eq!(queries[2].2, "fifo");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn byte_positions_ignore_decoys_and_preserve_declaration_order(
        name in "[a-z][A-Z]{1,6}", crlf in any::<bool>(), count in 0usize..6
    ){
        let lines = [
            "model Test {".to_owned(),
            format!("// {} var {name}: Bool","📬é".repeat(count)),
            format!("var {name}: Bool"),
            format!("invariant Ready = {name}"),
            "scenario S {}".into(),
            "check Ready in S expect holds".into(),
            "}".into(),
        ];
        let newline=if crlf {"\r\n"} else {"\n"};
        let source=lines.join(newline);
        let locations=describe(&source);
        prop_assert_eq!(locations.declarations.len(),3);
        for (declaration,index) in locations.declarations.iter().zip([2,3,5]){
            let start=lines[..index].iter().map(|line|line.len()+newline.len()).sum::<usize>();
            prop_assert_eq!(declaration.span.start as usize,start);
            prop_assert_eq!(declaration.name.start as usize,start+lines[index].find(' ').unwrap()+1);
            prop_assert_eq!(declaration.span.text(&source),Some(lines[index].as_str()));
            prop_assert_eq!(declaration.name.text(&source),Some(if index==2{name.as_str()}else{"Ready"}));
        }
    }
}

#[test]
fn only_queries_carry_scenario_locations() {
    for kind in ["variable", "invariant"] {
        assert!(
            serde_json::from_value::<Target>(json!({"kind":kind,"scenario":{"start":0,"end":2}}))
                .is_err(),
            "{kind} accepted a scenario"
        );
    }
}
