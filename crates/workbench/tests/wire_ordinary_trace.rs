use model_workbench::wire::Session;
use proptest::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn hash(input: &str) -> String {
    use std::fmt::Write as _;
    let mut result = String::with_capacity(64);
    for byte in Sha256::digest(input) {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}

fn receipt(
    session: &mut Session,
    source: &str,
    scenario: &str,
    property: &str,
    budget: u64,
) -> Value {
    let mut query = json!({
        "operation":"check", "source":source, "scenario":scenario, "property":property,
        "options":{"work_limit":budget.to_string()}
    });
    let full: Value = serde_json::from_str(&session.execute_json(&query.to_string())).unwrap();
    assert_eq!(full["ok"], true, "{full}");
    assert!(session.presentation_sha256().is_none());
    query["include_trace"] = json!(true);
    let raw = session.execute_json(&query.to_string());
    let digest = hash(&raw);
    assert_eq!(session.presentation_sha256(), Some(digest));
    let compact: Value = serde_json::from_str(&raw).unwrap();
    let row = &compact["report"];
    assert_eq!(row["kind"], "check_trace_v1");
    assert_eq!(row["source_sha256"], hash(source));
    assert_eq!(row["work_limit"], budget.to_string());
    for key in ["selection", "outcome", "stats", "execution", "trace"] {
        assert_eq!(row.get(key).unwrap(), &full["report"][key]);
    }
    for key in ["instance", "instance_artifact", "witness", "lasso"] {
        assert!(row.get(key).is_none());
    }
    assert_eq!(row["trace_sha256"], json!(row["trace"].as_str().map(hash)));
    if let Some(trace) = row["trace"].as_str() {
        let replay =
            json!({"operation":"replay","source":source,"trace":trace,"work_limit":"5000000"});
        let answer: Value =
            serde_json::from_str(&session.execute_json(&replay.to_string())).unwrap();
        assert_eq!(answer["ok"], true, "{answer}");
        for key in ["selection", "witness", "lasso"] {
            assert_eq!(answer["report"][key], full["report"][key]);
        }
    }
    session.execute_json("{}");
    assert!(session.presentation_sha256().is_none());
    compact
}

#[test]
fn exact_rollback_boundary_and_temporal_loop() {
    let mut session = Session::default();
    let source = include_str!("../../../examples/rollback/rollback.model");
    for (limit, expected) in [(1443, "cutoff"), (1444, "violation")] {
        let answer = receipt(
            &mut session,
            source,
            "reorderable",
            "ConvergedWhenQuiescent",
            limit,
        );
        assert_eq!(answer["report"]["outcome"], expected);
    }
    let lock = include_str!("../../../examples/fair-lock/fair_lock.model");
    let answer = receipt(&mut session, lock, "Weak", "NoStarvation", 5000000);
    assert_eq!(answer["report"]["outcome"], "violation");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn trace_export_preserves_work_and_replays_each_generated_failure(
        enabled in any::<bool>(), initial in any::<bool>(), budget in 0u64..300,
    ) {
        let source = format!("model Switch {{
            var on: Bool
            init {{ on == {initial} }}
            action flip() when {enabled} {{ on := not on }}
            invariant Stable = on == {initial}
            scenario S {{}}
            check Stable in S
        }}");
        let result = receipt(&mut Session::default(), &source, "S", "Stable", budget);
        let row = &result["report"];
        if row["outcome"] != "cutoff" {
            prop_assert_eq!(&row["outcome"], if enabled { "violation" } else { "holds" });
            prop_assert_eq!(row["trace"].is_string(), enabled);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn exported_configuration_can_be_consumed_without_changing_search(
        wanted in any::<bool>(), extra in 0usize..4, with_trace in any::<bool>(), budget in 0u64..100
    ) {
        let unused=(0..extra).map(|i|format!("const unused{i}: Bool ")).collect::<String>();
        let source=format!("model Choice {{ const key: Bool {unused} predicate Pick = key == {wanted} scenario S {{}} find instance Pick in S }}");
        let mut session=Session::default();
        let mut request=json!({"operation":"check","source":source,"property":"Pick","scenario":"S","options":{"work_limit":budget.to_string()}});
        let full:Value=serde_json::from_str(&session.execute_json(&request.to_string())).unwrap();
        assert_eq!(full["ok"],true,"{full}");
        request["include_instance"]=json!(true);
        request["include_trace"]=json!(with_trace);
        let raw=session.execute_json(&request.to_string());
        let answer:Value=serde_json::from_str(&raw).unwrap();
        assert_eq!(answer["ok"],true,"{answer}");
        assert_eq!(session.presentation_sha256(),Some(hash(&raw)));
        let row=&answer["report"];
        assert_eq!(row["kind"],"check_artifacts_v1");
        for field in ["stats","selection","outcome","instance_artifact"] {
            assert_eq!(row.get(field).unwrap(),&full["report"][field]);
        }
        assert_eq!(row.get("trace").is_some(),with_trace);
        assert!(row.get("instance").is_none());
        if let Some(bytes)=row["instance_artifact"].as_str(){
            let doc=model_workbench::prepare(&source).unwrap();
            let instance=model_workbench::decode_instance(&doc,bytes.as_bytes()).unwrap();
            let portable=model_workbench_protocol::configuration::ConfigurationArtifact::read_canonical(bytes.as_bytes()).unwrap();
            assert_eq!(portable.payload.instance,instance);
            assert_eq!(instance.bindings.len(),extra+1);
            let pinned=model_workbench::check_instance(&doc,"S","Pick",&instance,Some(5000)).unwrap();
            assert_eq!(pinned.outcome,model_workbench::Outcome::InstanceFound);
            assert_eq!(row["instance_sha256"],hash(bytes));
            let request = json!({
                "operation":"check_pinned", "source":source, "scenario":"S", "property":"Pick",
                "instance":bytes, "options":{"work_limit":"5000"}
            });
            let raw = session.execute_json(&request.to_string());
            let pinned_reply: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(raw, pinned_reply.to_string());
            assert_eq!(pinned_reply["ok"], true);
            assert_eq!(pinned_reply["report"]["kind"], "check");
            assert_eq!(pinned_reply["report"]["outcome"], "instance_found");
            assert_eq!(session.presentation_sha256(), None);
        }else{
            assert_eq!(row["outcome"],"cutoff");
            assert_eq!(row.get("instance_sha256"),Some(&Value::Null));
        }
    }
}

#[test]
fn attachment_modes_keep_named_fields_and_sorted_reply_bytes() {
    let source = include_str!("../../../examples/fair-lock/fair_lock.model");
    let mut session = Session::default();
    for (trace, instance, kind) in [
        (false, false, "check"),
        (true, false, "check_trace_v1"),
        (false, true, "check_artifacts_v1"),
        (true, true, "check_artifacts_v1"),
    ] {
        let request = json!({
            "operation": "check",
            "source": source,
            "scenario": "Weak",
            "property": "NoStarvation",
            "include_trace": trace,
            "include_instance": instance,
            "options": {"work_limit": "0"},
        });
        let raw = session.execute_json(&request.to_string());
        let reply: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(raw, reply.to_string());
        assert_eq!(reply["ok"], true);
        let report = &reply["report"];
        assert_eq!(report["kind"], kind);
        assert_eq!(report["outcome"], "cutoff");
        assert_eq!(
            report.get("instance"),
            (!(trace || instance)).then_some(&Value::Null)
        );
        assert_eq!(
            report.get("trace"),
            (trace || !instance).then_some(&Value::Null)
        );
        assert_eq!(report.get("trace_sha256"), trace.then_some(&Value::Null));
        assert_eq!(
            report.get("instance_sha256"),
            instance.then_some(&Value::Null)
        );
        assert_eq!(
            session.presentation_sha256(),
            (trace || instance).then(|| hash(&raw))
        );
    }
}
