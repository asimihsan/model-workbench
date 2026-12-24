use model_workbench::{
    CheckOptions, ReplayOptions, StorageMode, check_with_options, encode_trace, prepare,
    replay_with_options, wire,
};
const SOURCE: &str = include_str!("../../../examples/fair-lock/fair_lock.model");
#[test]
fn generic_and_auto_check_replay_and_sessions_have_identical_wire_semantics() {
    let doc = prepare(SOURCE).unwrap();
    let auto = check_with_options(&doc, "Weak", "BothWaiting", &CheckOptions::default()).unwrap();
    let generic = check_with_options(
        &doc,
        "Weak",
        "BothWaiting",
        &CheckOptions {
            storage: StorageMode::Generic,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        encode_trace(&auto).unwrap(),
        encode_trace(&generic).unwrap()
    );
    assert_eq!(auto.stats.work, generic.stats.work);
    let trace = encode_trace(&auto).unwrap();
    let a_replay = replay_with_options(&doc, &trace, &ReplayOptions::default()).unwrap();
    let g_replay = replay_with_options(
        &doc,
        &trace,
        &ReplayOptions {
            storage: StorageMode::Generic,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(a_replay.witness, g_replay.witness);
    assert_eq!(a_replay.work, g_replay.work);
    let request=serde_json::json!({"operation":"check","source":SOURCE,"scenario":"Weak","property":"BothWaiting"}).to_string();
    let mut a = wire::Session::default();
    let mut g = wire::Session::with_storage(StorageMode::Generic);
    assert_eq!(a.execute_json(&request), g.execute_json(&request));
    assert_eq!(a.execute_json(&request), g.execute_json(&request));
}

#[test]
fn generic_session_covers_structural_temporal_and_lasso_replay() {
    let source = include_str!("../../../examples/startup/startup.model");
    let mut auto = wire::Session::default();
    let mut generic = wire::Session::with_storage(StorageMode::Generic);
    for (source, scenario, property) in [
        (source, "Fair", "HasDependency"),
        (SOURCE, "Strong", "NoStarvation"),
        (SOURCE, "Weak", "NoStarvation"),
    ] {
        let request=serde_json::json!({"operation":"check","source":source,"scenario":scenario,"property":property}).to_string();
        assert_eq!(auto.execute_json(&request), generic.execute_json(&request));
    }
    let doc = prepare(SOURCE).unwrap();
    let report = check_with_options(
        &doc,
        "Weak",
        "NoStarvation",
        &CheckOptions {
            storage: StorageMode::Generic,
            ..Default::default()
        },
    )
    .unwrap();
    let trace = encode_trace(&report).unwrap();
    let a = replay_with_options(&doc, &trace, &ReplayOptions::default()).unwrap();
    let g = replay_with_options(
        &doc,
        &trace,
        &ReplayOptions {
            storage: StorageMode::Generic,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(a.witness, g.witness);
    assert_eq!(a.lasso, g.lasso);
    assert_eq!(a.work, g.work);
}

#[test]
fn pinned_session_uses_requested_storage_for_generated_configuration() {
    let source = include_str!("../../../examples/startup/startup.model");
    let doc = prepare(source).unwrap();
    let report = check_with_options(
        &doc,
        "Fair",
        "HasDependency",
        &CheckOptions {
            storage: StorageMode::Generic,
            ..Default::default()
        },
    )
    .unwrap();
    let instance = String::from_utf8(model_workbench::encode_instance(&report).unwrap()).unwrap();
    let request=serde_json::json!({"operation":"check_pinned","source":source,"scenario":"Fair","property":"RunningDependencies","instance":instance}).to_string();
    let auto = wire::Session::default().execute_json(&request);
    let generic = wire::Session::with_storage(StorageMode::Generic).execute_json(&request);
    assert_eq!(auto, generic);
    assert!(
        serde_json::from_str::<serde_json::Value>(&auto).unwrap()["ok"]
            .as_bool()
            .unwrap()
    );
}

#[test]
fn storage_is_selected_during_all_checked_constructor_paths() {
    use model_workbench_core as c;
    for mode in [StorageMode::Auto, StorageMode::Generic] {
        let init = c::Expr::Literal(c::Sort::Bool, c::Value::Bool(true));
        assert_eq!(
            c::Model {
                constants: vec![],
                variables: vec![],
                facts: vec![],
                init: init.clone(),
                actions: vec![]
            }
            .check_with_storage(mode)
            .unwrap()
            .storage_mode(),
            mode
        );
        assert_eq!(
            c::Template {
                constants: vec![],
                variables: vec![],
                facts: vec![],
                init,
                actions: vec![]
            }
            .check_with_storage(mode)
            .unwrap()
            .storage_mode(),
            mode
        );
        assert_eq!(
            c::StaticTemplate {
                constants: vec![],
                facts: vec![]
            }
            .check_with_storage(mode)
            .unwrap()
            .storage_mode(),
            mode
        );
    }
}
