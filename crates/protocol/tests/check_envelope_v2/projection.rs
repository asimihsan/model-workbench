use super::{batch, generated_batch, pinned_report, projection_case, single, streamed};
use model_workbench_protocol::check::v2::{Envelope, Report};
use serde_json::{Value, json};

#[test]
fn projection_controls_cover_check_branches_and_selected_filters() {
    let root = "check-all-v2";
    for (count, save_traces) in [(0, false), (24, true)] {
        let input = generated_batch(&vec![0; count], save_traces, "escaped \"line\n\\");
        let envelope = Envelope::decode(&serde_json::to_vec(&input).unwrap()).unwrap();
        projection_case(root, &streamed(&envelope), true, false);
        if save_traces {
            let mut missing_trace = input.clone();
            missing_trace["rows"][0]
                .as_object_mut()
                .unwrap()
                .remove("trace");
            projection_case(
                root,
                &serde_json::to_vec(&missing_trace).unwrap(),
                false,
                false,
            );
            let mut saved_without_witness = input.clone();
            saved_without_witness["rows"][0]["trace"] =
                json!({"status": "saved", "sha256": "a".repeat(64)});
            projection_case(
                root,
                &serde_json::to_vec(&saved_without_witness).unwrap(),
                false,
                false,
            );
            let mut conflicting = input;
            conflicting["rows"][0]["diagnostic"] = batch()["rows"][1]["diagnostic"].clone();
            projection_case(
                root,
                &serde_json::to_vec(&conflicting).unwrap(),
                false,
                false,
            );
        }
    }
    let mut selected = generated_batch(&[0], false, "selected");
    let query = selected["rows"][0]["query"].clone();
    selected["schema"] = json!("model-workbench/check-selection/v1");
    selected["request"]["selection"] = json!({
        "declared": [query.clone()],
        "filters": {"properties": [query["property"].clone()], "scenarios": []},
        "missing_combinations": "0"
    });
    let envelope = Envelope::decode(&serde_json::to_vec(&selected).unwrap()).unwrap();
    projection_case(root, &streamed(&envelope), true, false);
    let mut no_inventory = selected.clone();
    no_inventory["request"]
        .as_object_mut()
        .unwrap()
        .remove("selection");
    projection_case(
        root,
        &serde_json::to_vec(&no_inventory).unwrap(),
        false,
        false,
    );
    selected["request"]["selection"]["filters"]["properties"] = json!([0]);
    projection_case(root, &serde_json::to_vec(&selected).unwrap(), false, false);

    let mut unavailable = generated_batch(&[], false, "");
    unavailable["model"] = Value::Null;
    unavailable["source_sha256"] = Value::Null;
    unavailable["diagnostic"] = json!({"kind": "input", "message": "no model", "span": null});
    unavailable["totals"]["queries"] = Value::Null;
    let envelope = Envelope::decode(&serde_json::to_vec(&unavailable).unwrap()).unwrap();
    projection_case(root, &streamed(&envelope), true, false);
    unavailable["rows"] = batch()["rows"].clone();
    projection_case(
        root,
        &serde_json::to_vec(&unavailable).unwrap(),
        false,
        false,
    );

    projection_case(
        "check-v2",
        &serde_json::to_vec(&pinned_report()).unwrap(),
        true,
        false,
    );
    let mut unbound = single();
    unbound["result"]["solver"]["reason"] = json!("pinned_configuration");
    projection_case(
        "check-v2",
        &serde_json::to_vec(&unbound).unwrap(),
        false,
        false,
    );
    let single = single();
    projection_case(
        "check-v2",
        &serde_json::to_vec(&single).unwrap(),
        true,
        false,
    );
    for (field, artifact) in [
        ("trace", json!({"status":"saved","sha256":"a".repeat(64)})),
        (
            "configuration",
            json!({"status":"saved","sha256":"a".repeat(64)}),
        ),
        (
            "proof",
            json!({"status":"saved","phase":"target","sha256":"a".repeat(64)}),
        ),
    ] {
        let mut altered = single.clone();
        altered[field] = artifact;
        projection_case(
            "check-v2",
            &serde_json::to_vec(&altered).unwrap(),
            false,
            false,
        );
    }
    let mut missing = single.clone();
    missing.as_object_mut().unwrap().remove("result");
    projection_case(
        "check-v2",
        &serde_json::to_vec(&missing).unwrap(),
        false,
        false,
    );
    let mut conflicting = single;
    conflicting["diagnostic"] = unavailable["diagnostic"].clone();
    projection_case(
        "check-v2",
        &serde_json::to_vec(&conflicting).unwrap(),
        false,
        false,
    );

    check_streamed_work_boundaries();
    distinguish_schema_shape_from_import_consistency();
}

fn distinguish_schema_shape_from_import_consistency() {
    let mut mismatched = single();
    mismatched["result"]["source_sha256"] = json!("c".repeat(64));
    let bytes = serde_json::to_vec(&mismatched).unwrap();
    let error = Report::decode(&bytes).unwrap_err();
    assert!(error.to_string().contains("request or source identity"));
    projection_case("check-v2", &bytes, true, false);

    let mut mismatched = batch();
    mismatched["totals"]["completed"] = json!("2");
    let bytes = serde_json::to_vec(&mismatched).unwrap();
    let error = Envelope::decode(&bytes).unwrap_err();
    assert!(error.to_string().contains("batch totals disagree"));
    projection_case("check-all-v2", &bytes, true, false);
}

fn check_streamed_work_boundaries() {
    let root = "check-all-v2";
    for (work, save_traces) in [(0_u64, false), (u64::MAX, true)] {
        let work = json!(work.to_string());
        let mut input = generated_batch(&[0], save_traces, "quote \"\nbackslash \\ and 🦀");
        input["request"]["work_limit"] = work.clone();
        let result = &mut input["rows"][0]["result"];
        result["work_limit"] = work.clone();
        result["evidence"]["stats"]["work"] = work.clone();
        result["evidence"]["stats"]["structural_work"] = work;

        let bytes = serde_json::to_vec(&input).unwrap();
        let envelope = Envelope::decode(&bytes).unwrap();
        let streamed = streamed(&envelope);
        assert_eq!(streamed, serde_json::to_vec(&envelope).unwrap());
        assert_eq!(serde_json::from_slice::<Value>(&streamed).unwrap(), input);
        projection_case(root, &streamed, true, false);
    }

    let mut unknown = generated_batch(&[0], false, "unknown version");
    unknown["schema"] = json!("model-workbench/check-all/v3");
    let bytes = serde_json::to_vec(&unknown).unwrap();
    assert!(Envelope::decode(&bytes).is_err());
    projection_case(root, &bytes, false, false);

    let mut overflowing = generated_batch(&[0], false, "work overflow");
    let overflow = json!((u128::from(u64::MAX) + 1).to_string());
    overflowing["request"]["work_limit"] = overflow.clone();
    overflowing["rows"][0]["result"]["work_limit"] = overflow;
    let bytes = serde_json::to_vec(&overflowing).unwrap();
    assert!(Envelope::decode(&bytes).is_err());
    projection_case(root, &bytes, false, false);
}

#[test]
fn standalone_check_bindings_match_native_uint32_bounds() {
    for (actions, accepted) in [
        (json!(0), true),
        (json!(u32::MAX), true),
        (json!(u64::from(u32::MAX) + 1), false),
        (json!(1.5), false),
    ] {
        let mut single = single();
        single["result"]["evidence"]["execution"]["direct_actions"] = actions.clone();
        let bytes = serde_json::to_vec(&single).unwrap();
        assert_eq!(Report::decode(&bytes).is_ok(), accepted, "{actions}");
        projection_case("check-v2", &bytes, accepted, false);

        let mut batch = batch();
        batch["rows"][0]["result"]["evidence"]["execution"]["direct_actions"] = actions;
        let bytes = serde_json::to_vec(&batch).unwrap();
        assert_eq!(Envelope::decode(&bytes).is_ok(), accepted);
        projection_case("check-all-v2", &bytes, accepted, false);
    }
}
