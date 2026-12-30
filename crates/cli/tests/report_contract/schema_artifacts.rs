use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use model_workbench_protocol::{
    WorkUnits,
    check::v2::{Envelope, Report},
    owned_enumeration::{self, Completion, Cutoff},
    proof_replay::{self, Status},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[path = "schema_artifacts/reviews.rs"]
mod reviews;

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
        "fairness-v1",
        "contrast-v1",
        "contrast-batch-v1",
        "enumeration-v1",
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
    validate_owned_enumeration(&root);
    checked_schemas += 1;
    verified += 3;
    let (replay_reports, replay_mutations) = validate_proof_replays(&root);
    checked_schemas += 1;
    validate_refinement(&root);
    checked_schemas += 2;
    reviews::validate(&root);
    checked_schemas += reviews::SCHEMAS;
    let mut receipt = fs::File::create_new(root.join("schema-validation.txt")).unwrap();
    writeln!(
        receipt,
        "Validated {checked_schemas} schemas, {} native reports and {} malformed controls.",
        verified + replay_reports + 1 + reviews::DOCUMENTS,
        verified * 2 + 2 + replay_mutations + 2 + reviews::MALFORMED
    )
    .unwrap();
}

#[test]
#[ignore = "validates native review artifacts retained by check:report-migration"]
fn validate_review_contracts() {
    let root = PathBuf::from(
        std::env::var_os("MODEL_WORKBENCH_REPORT_EVIDENCE").expect("report evidence directory"),
    );
    reviews::validate(&root);
}

fn validate_owned_enumeration(root: &Path) {
    let schema: Value = serde_json::from_slice(
        &fs::read(root.join("schema-evidence/owned-enumeration-v1.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let source = include_bytes!("../../../../examples/flexible-paxos/quorums.model");
    let source_sha256: String = Sha256::digest(source)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let directory = root.join("owned-enumeration-page");
    let saved_cursor = fs::read(directory.join("cursor.json")).unwrap();
    let cursor = owned_enumeration::Cursor::decode(&saved_cursor).unwrap();
    for (name, outcome, rows, start, has_cursor) in [
        ("first", Completion::More, 12, 0, true),
        ("last", Completion::Exhausted, 12, 12, false),
        (
            "cutoff",
            Completion::Cutoff {
                reason: Cutoff::Work,
            },
            0,
            12,
            true,
        ),
    ] {
        let bytes = fs::read(root.join(format!("owned-enumeration-{name}.json"))).unwrap();
        let report: Value = serde_json::from_slice(&bytes).unwrap();
        let decoded = owned_enumeration::Report::decode(&bytes).unwrap();
        assert_eq!(decoded.source_sha256, source_sha256);
        assert_eq!(decoded.scenario, "Safe");
        assert_eq!(decoded.property, "SingleFailureAvailable");
        assert_eq!(decoded.completion, outcome);
        assert_eq!(decoded.configurations.len(), rows);
        assert_eq!(decoded.start_position, start);
        assert_eq!(decoded.next_cursor.as_ref(), has_cursor.then_some(&cursor));
        if name == "first" {
            for (index, configuration) in decoded.configurations.iter().enumerate() {
                let expected = format!("instance-{:03}.json", index + 1);
                assert_eq!(configuration.file.as_deref(), Some(expected.as_str()));
                let saved: Value =
                    serde_json::from_slice(&fs::read(directory.join(expected)).unwrap()).unwrap();
                assert_eq!(
                    saved,
                    serde_json::to_value(&configuration.artifact).unwrap()
                );
            }
            let mut different_source = report.clone();
            different_source["configurations"][0]["artifact"]["payload"]["source_sha256"] =
                json!("a".repeat(64));
            assert!(
                owned_enumeration::Report::decode(&serde_json::to_vec(&different_source).unwrap())
                    .is_err()
            );
        }
        if name == "cutoff" {
            let mut false_exhaustion = report.clone();
            false_exhaustion["completion"] = json!({"status": "exhausted"});
            false_exhaustion["next_cursor"] = Value::Null;
            assert!(
                owned_enumeration::Report::decode(&serde_json::to_vec(&false_exhaustion).unwrap())
                    .is_err()
            );
        }
        assert_eq!(serde_json::to_value(decoded).unwrap(), report, "{name}");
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
        invalid["completion"]["status"] = json!("unknown");
        assert!(
            !validator.is_valid(&invalid),
            "{name}: accepted unknown status"
        );
    }
}

fn validate_proof_replays(root: &Path) -> (usize, usize) {
    use model_workbench_protocol::check::v2::StructuralProofPhase::{Facts, Target};
    let schema: Value = serde_json::from_slice(
        &fs::read(root.join("schema-evidence/proof-replay-v1.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let folder = root.join("proof-replays");
    let case_report: Value =
        serde_json::from_slice(&fs::read(root.join("owned.json")).unwrap()).unwrap();
    let cases = [
        (
            "publishing.replay.json",
            "publishing",
            Target,
            Status::Verified,
        ),
        (
            "inconsistent.replay.json",
            "inconsistent",
            Facts,
            Status::Verified,
        ),
        (
            "publishing.cutoff.json",
            "publishing",
            Target,
            Status::Unverified,
        ),
    ];
    for (name, case, phase, status) in cases {
        let bytes = fs::read(folder.join(name)).unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        let decoded = proof_replay::Report::decode(&bytes).unwrap();
        validator
            .validate(&value)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(decoded.phase, phase, "{name}");
        assert_eq!(decoded.status, status, "{name}");
        assert_eq!(value["engine"], case_report["engine"], "{name}");
        assert_eq!(decoded.scenario, "S", "{name}");
        assert_eq!(decoded.property, "Valid", "{name}");
        for (field, suffix) in [("source_sha256", "model"), ("proof_sha256", "proof.json")] {
            let data = fs::read(folder.join(format!("{case}.{suffix}"))).unwrap();
            let expected: String = Sha256::digest(data)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            assert_eq!(value[field], expected, "{name}");
        }
        let mut invalid = serde_json::to_value(decoded).unwrap();
        assert_eq!(invalid, value, "{name}");
        match status {
            Status::Verified => invalid["proof_sha256"] = Value::Null,
            Status::Unverified => {
                assert_eq!(invalid["diagnostic"]["kind"], "cutoff", "{name}");
                assert_eq!(invalid["work_limit"], json!(WorkUnits(0)), "{name}");
                invalid["work"] = json!(WorkUnits(1));
            }
        }
        assert!(!validator.is_valid(&invalid), "{name}");
        assert!(proof_replay::Report::decode(&serde_json::to_vec(&invalid).unwrap()).is_err());
    }
    (cases.len(), cases.len())
}

fn validate_refinement(root: &Path) {
    use model_workbench_protocol::refinement::{MappingDocument, Report};

    let report_bytes = fs::read(root.join("refinement-report.json")).unwrap();
    let mapping_bytes = fs::read(root.join("refinement-mapping.json")).unwrap();
    let report = Report::decode(&report_bytes).unwrap();
    let mapping = MappingDocument::decode(&mapping_bytes).unwrap();
    assert_eq!(report.mapping.as_ref(), &mapping.mapping);
    assert!(report.rejects());
    assert_eq!((report.states.0, report.named_edges.0), (955, 2876));
    assert_eq!(
        (
            report.concrete.selection.scenario.as_str(),
            report.concrete.selection.property.as_str()
        ),
        ("PositionFirst", "NothingSkipped")
    );
    assert_eq!(
        (
            report.abstraction.selection.scenario.as_str(),
            report.abstraction.selection.property.as_str()
        ),
        ("Fair", "NeverAhead")
    );
    assert_eq!(report.work_limit, WorkUnits(100_000_000));
    assert_eq!(
        (
            report.initial.count.0,
            report.transitions.count.0,
            report.safety.count.0
        ),
        (0, 0, 37)
    );
    for (file, actual, source) in [
        (
            "refinement-concrete.model",
            &report.concrete.source_sha256,
            include_bytes!("../../../../crates/workbench/tests/fixtures/device_log.model")
                .as_slice(),
        ),
        (
            "refinement-abstract.model",
            &report.abstraction.source_sha256,
            include_bytes!("../../../../crates/workbench/tests/fixtures/log_in_short.model")
                .as_slice(),
        ),
    ] {
        let retained = fs::read(root.join(file)).unwrap();
        assert_eq!(retained, source, "{file}");
        let expected: String = Sha256::digest(retained)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(*actual, expected);
    }

    for (name, raw, decoded) in [
        (
            "refinement-v1",
            report_bytes,
            serde_json::to_value(report).unwrap(),
        ),
        (
            "refinement-mapping-v1",
            mapping_bytes,
            serde_json::to_value(mapping).unwrap(),
        ),
    ] {
        let schema: Value = serde_json::from_slice(
            &fs::read(root.join("schema-evidence").join(format!("{name}.json"))).unwrap(),
        )
        .unwrap();
        assert_eq!(
            schema["$schema"],
            "https://json-schema.org/draft/2020-12/schema"
        );
        jsonschema::draft202012::meta::validate(&schema).unwrap();
        let validator = jsonschema::draft202012::new(&schema).unwrap();
        let value: Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(decoded, value, "{name}");
        validator
            .validate(&value)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let mut invalid = value;
        invalid.as_object_mut().unwrap().remove("schema");
        assert!(
            !validator.is_valid(&invalid),
            "{name}: accepted missing schema"
        );
    }
}
