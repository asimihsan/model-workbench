use std::process::Command;

use model_workbench_protocol::{
    property_influence,
    property_observations::{Observation, Report, TypeInventory},
};
use schemars::generate::SchemaSettings;
use serde_json::Value;

#[test]
fn inspection_handles_nested_types_and_work_limits() {
    let directory = tempfile::tempdir().unwrap();
    let model = directory.path().join("observation.model");
    std::fs::write(
        &model,
        r"
model Sample {
    enum Person { First, Second }
    var viewed: TotalMap<Person, Set<Person>>
    var guardOnly: Bool
    init { not guardOnly and (all p in Person: viewed[p] == {}) }
    action reset() when guardOnly { viewed := put(viewed, First, {}) }
    invariant Empty = viewed[First] == {}
    scenario S {}
    check Empty in S
}",
    )
    .unwrap();
    let run = |options: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_model-workbench"))
            .arg("inspect-property")
            .arg(&model)
            .args(["--scenario", "S", "--property", "Empty"])
            .args(options)
            .output()
            .unwrap()
    };
    let text = run(&[]);
    assert!(text.status.success(), "{text:?}");
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("direct current state: viewed"));
    assert!(text.contains("viewed: TotalMap<Person, Set<Person>>"));
    assert!(text.contains("Upstream influence: unknown"));
    assert!(!text.contains("current state: guardOnly"));

    let schema = SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<Report>();
    let schema = serde_json::to_value(schema).unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();

    let complete = run(&["--json"]);
    assert!(complete.status.success(), "{complete:?}");
    let mut complete: Value = serde_json::from_slice(&complete.stdout).unwrap();
    validator.validate(&complete).unwrap();
    let observation = &mut complete["sections"][0]["observation"];
    assert_eq!(observation["reads"][0]["name"], "viewed");
    observation
        .as_object_mut()
        .unwrap()
        .remove("reads")
        .unwrap();
    assert!(!validator.is_valid(&complete));

    let upstream = run(&["--influence", "--json"]);
    assert!(upstream.status.success(), "{upstream:?}");
    let upstream: Value = serde_json::from_slice(&upstream.stdout).unwrap();
    let influence_schema = SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<property_influence::Report>();
    let influence_schema = serde_json::to_value(influence_schema).unwrap();
    let influence_validator = jsonschema::draft202012::new(&influence_schema).unwrap();
    influence_validator.validate(&upstream).unwrap();
    assert_eq!(upstream["schema"], "model-workbench/property-influence/v1");
    assert_eq!(
        upstream["observations"]["sections"][0]["observation"]["reads"][0]["name"],
        "viewed",
    );
    assert_eq!(
        upstream["influence"]["upstream_state"],
        serde_json::json!(["viewed", "guardOnly"]),
    );
    assert_eq!(upstream["influence"]["actions"][0]["name"], "reset");
    assert_eq!(
        upstream["influence"]["actions"][0]["guard"]["current"],
        serde_json::json!(["guardOnly"])
    );
    assert_eq!(
        upstream["influence"]["actions"][0]["writes"][0]["target"],
        "viewed"
    );

    let cutoff = run(&["--influence", "--work-limit", "0", "--json"]);
    assert_eq!(cutoff.status.code(), Some(3), "{cutoff:?}");
    let cutoff: Value = serde_json::from_slice(&cutoff.stdout).unwrap();
    influence_validator.validate(&cutoff).unwrap();
    assert_eq!(cutoff["influence"]["status"], "unknown");
    assert_eq!(cutoff["influence"]["diagnostic"], "cutoff");
    assert_eq!(cutoff["analysis_work"], "0");

    let stopped = run(&["--work-limit", "0", "--json"]);
    assert_eq!(stopped.status.code(), Some(3), "{stopped:?}");
    let stopped: Value = serde_json::from_slice(&stopped.stdout).unwrap();
    validator.validate(&stopped).unwrap();
    let report: Report = serde_json::from_value(stopped).unwrap();
    assert_eq!(report.expression_work.0, 0);
    assert!(matches!(report.types, TypeInventory::Known { .. }));
    assert!(matches!(
        report.sections[0].observation,
        Observation::Unknown { .. }
    ));
}
