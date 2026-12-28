use std::{fs, io::Write, path::PathBuf};

use model_workbench_protocol::check::v2::{Envelope, Report};
use serde_json::{Value, json};

#[test]
#[ignore = "validates native CLI output retained by check:report-migration"]
fn validate_cli_reports() {
    let root = PathBuf::from(
        std::env::var_os("MODEL_WORKBENCH_REPORT_EVIDENCE").expect("report evidence directory"),
    );
    let mut checked_schemas = 0;
    for name in [
        "recording",
        "recording-mapping",
        "recording-report",
        "quality-manifest",
        "quality-action-activity",
        "quality-report",
    ] {
        let path = root.join("schema-evidence").join(format!("{name}.json"));
        let schema: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(
            schema["$schema"],
            "https://json-schema.org/draft/2020-12/schema"
        );
        jsonschema::draft202012::meta::validate(&schema)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        checked_schemas += 1;
    }
    let mut verified = 0;
    for (schema, reports) in [
        (
            "check-v2",
            [
                "typed.json",
                "pinned-typed.json",
                "owned.json",
                "cutoff.json",
            ]
            .as_slice(),
        ),
        ("check-all-v2", ["batch-json-v2.json"].as_slice()),
    ] {
        let schema_path = root
            .join("schema-evidence/reference")
            .join(format!("{schema}.json"));
        let schema: Value = serde_json::from_slice(&fs::read(schema_path).unwrap()).unwrap();
        jsonschema::draft202012::meta::validate(&schema).unwrap();
        let validator = jsonschema::draft202012::new(&schema).unwrap();
        checked_schemas += 1;
        for name in reports {
            let bytes = fs::read(root.join(name)).unwrap();
            let report: Value = serde_json::from_slice(&bytes).unwrap();
            let decoded = if *name == "batch-json-v2.json" {
                serde_json::to_value(Envelope::decode(&bytes).unwrap()).unwrap()
            } else {
                serde_json::to_value(Report::decode(&bytes).unwrap()).unwrap()
            };
            assert_eq!(decoded, report, "{name}");
            validator
                .validate(&report)
                .unwrap_or_else(|error| panic!("{name}: {error}"));

            let mut invalid = report.clone();
            invalid.as_object_mut().unwrap().remove("schema");
            assert!(
                !validator.is_valid(&invalid),
                "{name}: accepted missing schema"
            );

            let mut invalid = report;
            let result = if *name == "batch-json-v2.json" {
                &mut invalid["rows"][0]["result"]
            } else {
                &mut invalid["result"]
            };
            result["verdict"] = json!("unknown");
            assert!(
                !validator.is_valid(&invalid),
                "{name}: accepted unknown verdict"
            );
            verified += 1;
        }
    }
    let mut receipt = fs::File::create_new(root.join("schema-validation.txt")).unwrap();
    writeln!(
        receipt,
        "Validated {checked_schemas} schemas, {verified} native reports and {} malformed controls.",
        verified * 2
    )
    .unwrap();
}
