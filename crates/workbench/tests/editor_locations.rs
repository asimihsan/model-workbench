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

fn bindings(source: &str) -> Vec<(String, String, Vec<String>, Vec<String>)> {
    describe(source)
        .declarations
        .into_iter()
        .filter_map(|d| {
            let Target::Binding {
                owner,
                value,
                choices,
                inherited_by,
            } = d.target
            else {
                return None;
            };
            Some((
                owner,
                value.text(source).unwrap().into(),
                choices,
                inherited_by,
            ))
        })
        .collect()
}

#[test]
fn only_plain_local_values_can_change() {
    let source = include_str!("../../../examples/rollback/rollback.model");
    let options = vec!["Fifo".to_string(), "Reorderable".to_string()];
    assert_eq!(
        bindings(source),
        vec![
            ("fifo".into(), "Fifo".into(), options.clone(), vec![]),
            ("reorderable".into(), "Reorderable".into(), options, vec![]),
        ]
    );
    for unsupported in ["(Fifo)", "if true then Fifo else Reorderable", "bus"] {
        let input = source.replace("bind order = Fifo", &format!("bind order = {unsupported}"));
        assert_eq!(bindings(&input).len(), 1);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn overrides_cut_off_inheritance(
        overrides in prop::collection::vec(any::<bool>(),1..8), crlf in any::<bool>()
    ){
        let mut source="model Trial { const retry: Bool\nscenario S0 {bind retry = true}\n".to_owned();
        let mut expected=vec![("S0".to_owned(),Vec::new())];
        for (i,local) in overrides.iter().enumerate(){
            let name=format!("S{}",i+1);
            let directive=if *local {
                expected.push((name.clone(),vec![]));
                "bind retry = false"
            } else {
                expected.last_mut().unwrap().1.push(name.clone());
                ""
            };
            source+=&format!("scenario {name} extends S{i} {{ // 📬\n {directive} }}\n");
        }
        source+="predicate Ready = retry\nfind instance Ready in S0\n}";
        if crlf {source=source.replace('\n',"\r\n");}
        let actual=bindings(&source);
        prop_assert_eq!(actual.len(),expected.len());
        for ((owner,value,options,children),(name,expected_children)) in actual.into_iter().zip(expected) {
            prop_assert_eq!(&owner,&name);
            prop_assert_eq!(value,if owner=="S0"{"true"}else{"false"});
            prop_assert_eq!(options,["false","true"]);
            prop_assert_eq!(children,expected_children);
        }
    }
}

#[test]
fn unqueried_computed_override_shields_its_branch() {
    let rows = bindings(
        "model Tree {
        enum Item { Empty, Filled(Bool) }
        const item: Item
        const retry: Bool
        scenario Root { bind retry = true bind item = Empty }
        scenario Left extends Root {}
        scenario Right extends Root { bind retry = not false }
        scenario Leaf extends Right {}
        scenario Other extends Left {}
        predicate Ready = retry
        find instance Ready in Left
    }",
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "Root");
    assert_eq!(rows[0].3, ["Left", "Other"]);
}

fn with_actions(source: &str) -> Locations {
    let v1 = describe(source);
    let request = json!({"operation":"describe","source":source,"include_action_locations":true});
    let answer: Value = serde_json::from_str(&execute_json(&request.to_string())).unwrap();
    let v2: Locations = serde_json::from_value(answer["report"]["locations"].clone()).unwrap();
    use model_workbench_protocol::editor::Schema;
    assert_eq!(v1.schema, Schema::V1);
    assert_eq!(v2.schema, Schema::V2);
    assert_eq!(v1.source_sha256, v2.source_sha256);
    assert_eq!(
        v1.declarations,
        v2.declarations
            .iter()
            .filter(|row| !matches!(row.target, Target::Action { .. }))
            .cloned()
            .collect::<Vec<_>>()
    );
    v2
}

#[test]
fn relational_action_has_no_invented_writes() {
    let source = include_str!("../../../examples/fair-lock/fair_lock.model");
    let locations = with_actions(source);
    assert!(locations.declarations.iter().any(|d|{
        d.name.text(source)==Some("acquire") &&
        matches!(&d.target, Target::Action {guard:None, assignments} if assignments.is_empty())
    }));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn written_assignments_preserve_original_byte_locations(
        prefix in 0usize..5, crlf in any::<bool>(), suffix in "[A-Z]{1,5}"
    ){
        let name = format!("step{suffix}");
        let decoy = format!("// {} action {name}() when ready {{ ready := false }}", "📬".repeat(prefix));
        let text = format!("model Test {{\n{decoy}\nvar ready: Bool\nvar done: Bool\ninit {{ ready and not done }}\naction {name}() when ready {{\n ready := ready\n done := not done\n}}\ninvariant Safe = ready\nscenario S {{}}\ncheck Safe in S\n}}");
        let source = if crlf {text.replace('\n',"\r\n")}else{text};
        let rows = with_actions(&source).declarations;
        let [(row,guard,assignments)] = rows.iter().filter_map(|row| match &row.target {
            Target::Action{guard:Some(guard),assignments}=>Some((row,guard,assignments)),
            _=>None,
        }).collect::<Vec<_>>()[..] else {panic!("expected exactly one guarded action")};
        prop_assert_eq!(row.name.text(&source),Some(name.as_str()));
        prop_assert_eq!(row.name.start as usize,source.rfind(&name).unwrap());
        prop_assert_eq!(guard.text(&source),Some("ready"));
        prop_assert_eq!(assignments.iter().map(|a|(a.variable.text(&source),a.expression.text(&source))).collect::<Vec<_>>(),
            vec![(Some("ready"),Some("ready")),(Some("done"),Some("not done"))]);
    }
}

#[test]
fn action_locations_take_precedence_without_losing_variables_or_inventing_actions() {
    let source = include_str!("../../../examples/fencing/fencing.model");
    let request = json!({"operation":"describe","source":source,"include_variables":true,
        "include_locations":true,"include_action_locations":true});
    let response: Value = serde_json::from_str(&execute_json(&request.to_string())).unwrap();
    let v2: Locations = serde_json::from_value(response["report"]["locations"].clone()).unwrap();
    assert_eq!(v2, with_actions(source));
    assert!(
        response["report"]["variables"]
            .as_array()
            .unwrap()
            .contains(&json!("stored"))
    );
    let names = v2
        .declarations
        .iter()
        .filter(|d| matches!(d.target, Target::Action { .. }))
        .map(|d| d.name.text(source).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "expire", "grant", "pause", "resume", "publish", "deliver", "fence", "restart"
        ]
    );
}

#[test]
fn changed_inventories_cannot_borrow_a_valid_digest_or_another_document() {
    let source = include_str!("../../../examples/fencing/fencing.model");
    let mut session = model_workbench::wire::Session::default();
    let request = json!({"operation":"describe","source":source,"include_action_locations":true});
    let response: Value =
        serde_json::from_str(&session.execute_json(&request.to_string())).unwrap();
    let locations = &response["report"]["locations"];
    let valid = locations.to_string();
    assert!(session.matches_action_locations(source, &valid));
    assert!(!session.matches_action_locations(&format!("{source} "), &valid));
    for row in 0..locations["declarations"].as_array().unwrap().len() {
        let mut corrupted = locations.clone();
        corrupted["declarations"][row]["name"]["start"] = json!(0);
        assert!(!session.matches_action_locations(source, &corrupted.to_string()));
    }
    let mut malformed = locations.clone();
    let name = &mut malformed["declarations"][0]["name"];
    *name = json!([name["start"], name["end"]]);
    assert!(!session.matches_action_locations(source, &malformed.to_string()));
    let duplicated = valid.replacen('{', r#"{"declarations":[],"#, 1);
    assert!(!session.matches_action_locations(source, &duplicated));
    let mut malformed = locations.clone();
    malformed["declarations_sha256"] = json!([locations["declarations_sha256"]]);
    assert!(!session.matches_action_locations(source, &malformed.to_string()));
    let other = include_str!("../../../examples/fair-lock/fair_lock.model");
    let request = json!({"operation":"describe","source":other,"include_action_locations":true});
    let mut report: Value =
        serde_json::from_str(&session.execute_json(&request.to_string())).unwrap();
    let rows = &mut report["report"]["locations"];
    assert!(session.matches_action_locations(other, &rows.to_string()));
    let relational = rows["declarations"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["target"]["kind"] == "action" && row["target"]["guard"].is_null())
        .unwrap();
    assert_eq!(
        relational["target"]
            .as_object_mut()
            .unwrap()
            .remove("guard"),
        Some(Value::Null)
    );
    assert!(!session.matches_action_locations(other, &rows.to_string()));
    assert!(!session.matches_action_locations(source, &valid));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn reduction_choices_preserve_only_source_variants_without_payloads(
        count in 1..21usize, position in 0..21usize
    ) {
        let names: Vec<_> = (0..count).map(|i| format!("Peer{i}")).collect();
        let mut variants=names.clone();
        variants.insert(position % (count+1), "Attached(Bool)".to_owned());
        let source=format!("model Directory {{ enum Peer {{ {} }} enum Packet {{ NoneHere, ForPeer(Peer) }} var p: Peer init {{ true }} invariant Same = p == p scenario S {{}} check Same in S }}",variants.join(", "));
        let mut input=json!({"operation":"describe","source":source});
        let legacy:Value=serde_json::from_str(&execute_json(&input.to_string())).unwrap();
        prop_assert_eq!(legacy["ok"].as_bool(),Some(true),"{}",legacy);
        input["include_reduction_choices"]=json!(true);
        let mut reply:Value=serde_json::from_str(&execute_json(&input.to_string())).unwrap();
        prop_assert_eq!(reply["ok"].as_bool(),Some(true),"{}",reply);
        let choices=reply["report"].as_object_mut().unwrap().remove("reduction_choices");
        prop_assert_eq!(choices,Some(if count<2 {json!({})} else {json!({"Peer":names})}));
        prop_assert_eq!(reply,legacy);
    }
}
