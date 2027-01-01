use std::{fs, path::Path};

use model_workbench_protocol::{
    recording::operations::{OperationMapping, OperationRecordingCheck, OperationRecordingOutcome},
    review::{
        Inventory,
        comparison::ComparisonInventory,
        conformance::{ConformanceInventory, ConformanceOutcome},
        scoped::ScopedInventory,
        verification::{Disposition, ItemKind, Status, Verification},
    },
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) const SCHEMAS: usize = 7;
pub(super) const DOCUMENTS: usize = 7;
pub(super) const MALFORMED: usize = 15;

pub(super) fn validate(root: &Path) {
    let case = root.join("review-conformance");
    let reads = [
        ("review-inventory-v1", "inventory-v1.json"),
        ("review-inventory-v2", "inventory-v2.json"),
        ("operation-mapping-v1", "mapping.json"),
        ("operation-recording-check-v1", "check.json"),
    ];
    for (schema, artifact) in reads {
        let path = root.join("schema-evidence").join(format!("{schema}.json"));
        let schema: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        jsonschema::draft202012::meta::validate(&schema).unwrap();
        let validator = jsonschema::draft202012::new(&schema).unwrap();
        let native: Value =
            serde_json::from_slice(&fs::read(case.join(artifact)).unwrap()).unwrap();
        validator
            .validate(&native)
            .unwrap_or_else(|error| panic!("{artifact}: {error}"));
        if artifact == "mapping.json" {
            check_new_required_input(&schema, &native);
        }
        let mut invalid = native.clone();
        if artifact.starts_with("inventory-") {
            invalid["header"]["schema"] = json!("model-workbench/review-inventory/v9");
        } else {
            invalid["schema"] = json!("model-workbench/protocol/v9");
        }
        assert!(
            !validator.is_valid(&invalid),
            "{artifact}: accepted unknown schema"
        );
        if artifact == "inventory-v1.json" {
            let other: Value =
                serde_json::from_slice(&fs::read(case.join("inventory-v2.json")).unwrap()).unwrap();
            assert!(!validator.is_valid(&other), "v1 accepted the v2 inventory");
        }
        if artifact == "inventory-v2.json" {
            let other: Value =
                serde_json::from_slice(&fs::read(case.join("inventory-v1.json")).unwrap()).unwrap();
            assert!(!validator.is_valid(&other), "v2 accepted the v1 inventory");
            invalid = native.clone();
            invalid["recordings"][0]["outcome"]["status"] = json!("unknown");
            assert!(
                !validator.is_valid(&invalid),
                "v2 accepted an unknown conformance outcome"
            );
            let mut wide = native;
            wide["header"]["work_limit_per_phase"] = json!(u64::MAX.to_string());
            wide["recordings"][0]["work"] = json!(u64::MAX.to_string());
            assert!(
                validator.is_valid(&wide),
                "v2 lost the full-width work string"
            );
            wide["recordings"][0]["work"] = json!(u64::MAX);
            assert!(!validator.is_valid(&wide), "v2 accepted JSON numeric work");
        }
    }

    let source = hash(&fs::read(case.join("inbox.model")).unwrap());
    let mapping = fs::read(case.join("mapping.json")).unwrap();
    let report = fs::read(case.join("check.json")).unwrap();
    let recording = fs::read(case.join("recording.json")).unwrap();
    let v1 = Inventory::decode(&fs::read(case.join("inventory-v1.json")).unwrap()).unwrap();
    let v2 =
        ConformanceInventory::decode(&fs::read(case.join("inventory-v2.json")).unwrap()).unwrap();
    assert_eq!(v1.header.source_sha256, source);
    assert_eq!(v2.header.source_sha256, source);
    assert_eq!(v1.header.executable_sha256, v2.header.executable_sha256);
    assert_eq!(v1.header.engine.version, v2.header.engine.version);
    assert_eq!(v1.header.engine.revision, v2.header.engine.revision);
    assert_eq!(
        serde_json::to_value(&v1.entries).unwrap(),
        serde_json::to_value(&v2.entries).unwrap()
    );
    assert_eq!(v1.entries.len(), 11);
    let [receipt] = v2.recordings.as_slice() else {
        panic!("expected one recording")
    };
    assert_eq!(receipt.id, 12);
    assert!(matches!(
        receipt.outcome,
        ConformanceOutcome::Mismatch { step: 2 }
    ));
    let document = OperationRecordingCheck::decode(&report).unwrap();
    assert!(matches!(
        document.result,
        OperationRecordingOutcome::Mismatch { step: 2, .. }
    ));
    assert_eq!(document.source_sha256, source);
    assert_eq!(document.mapping_sha256, hash(&mapping));
    assert_eq!(document.recording_sha256, hash(&recording));
    assert_eq!(receipt.report_sha256, hash(&report));
    assert_eq!(receipt.mapping_sha256, document.mapping_sha256);
    assert_eq!(receipt.recording_sha256, document.recording_sha256);
    assert_eq!(receipt.instance, document.instance);
    OperationMapping::decode(&mapping).unwrap();
    validate_comparison(root);
    validate_scoped(root);
}

fn check_new_required_input(published: &Value, fixture: &Value) {
    let mut tightened = published.clone();
    tightened["properties"]["origin_revision"] = json!({"type": "string"});
    tightened["required"]
        .as_array_mut()
        .unwrap()
        .push(json!("origin_revision"));
    let validator = jsonschema::draft202012::new(&tightened).unwrap();
    let error = validator.validate(fixture).unwrap_err();
    assert!(error.to_string().contains("origin_revision"));
    let mut filled = fixture.clone();
    filled["origin_revision"] = json!("example");
    validator.validate(&filled).unwrap();
}

fn validate_comparison(root: &Path) {
    let case = root.join("review-temporal");
    let bytes = fs::read(case.join("inventory-v3.json")).unwrap();
    let schema: Value = serde_json::from_slice(
        &fs::read(root.join("schema-evidence/review-inventory-v3.json")).unwrap(),
    )
    .unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let mut report: Value = serde_json::from_slice(&bytes).unwrap();
    validator.validate(&report).unwrap();
    report["temporal_comparisons"][0]["outcome"]["status"] = json!("unrecognized");
    assert!(!validator.is_valid(&report));
    let v2: Value = serde_json::from_slice(
        &fs::read(root.join("review-conformance/inventory-v2.json")).unwrap(),
    )
    .unwrap();
    assert!(!validator.is_valid(&v2));
    let inventory = ComparisonInventory::decode(&bytes).unwrap();
    assert_eq!(
        inventory.header.source_sha256,
        hash(&fs::read(case.join("desk.model")).unwrap())
    );
    let [evidence] = inventory.temporal_comparisons.as_slice() else {
        panic!("expected one comparison")
    };
    assert_eq!(
        evidence.report_sha256,
        hash(&fs::read(case.join("contrast.json")).unwrap())
    );
}

fn validate_scoped(root: &Path) {
    let case = root.join("review-temporal");
    let bytes = fs::read(case.join("inventory-v4.json")).unwrap();
    let schema: Value = serde_json::from_slice(
        &fs::read(root.join("schema-evidence/review-inventory-v4.json")).unwrap(),
    )
    .unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    validator.validate(&report).unwrap();
    let old: Value =
        serde_json::from_slice(&fs::read(case.join("inventory-v3.json")).unwrap()).unwrap();
    assert!(!validator.is_valid(&old), "v4 accepted an unscoped report");
    let inventory = ScopedInventory::decode(&bytes).unwrap();
    assert_eq!(
        inventory.header.source_sha256,
        hash(&fs::read(case.join("desk.model")).unwrap())
    );
    assert_eq!(inventory.selection.filters.scenarios, ["TryFirst"]);
    assert_eq!(inventory.selection.declared.len(), 2);
    assert_eq!(inventory.entries.len(), 1);
    assert_eq!(report["entries"][0], old["entries"][0]);
    assert_eq!(inventory.temporal_comparisons[0].id, 2);
    assert_eq!(
        inventory.temporal_comparisons[0].report_sha256,
        hash(&fs::read(case.join("contrast.json")).unwrap())
    );
    let verification = fs::read(case.join("verification.json")).unwrap();
    let schema: Value = serde_json::from_slice(
        &fs::read(root.join("schema-evidence/review-verification-v1.json")).unwrap(),
    )
    .unwrap();
    jsonschema::draft202012::meta::validate(&schema).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let receipt_json: Value = serde_json::from_slice(&verification).unwrap();
    validator.validate(&receipt_json).unwrap();
    for (path, value) in [
        ("/source_sha256", json!("bad digest")),
        ("/items/0/id", json!(0)),
        ("/items", json!([])),
    ] {
        let mut invalid = receipt_json.clone();
        *invalid.pointer_mut(path).unwrap() = value;
        assert!(!validator.is_valid(&invalid), "{path}");
    }
    let receipt = Verification::decode(&verification).unwrap();
    assert_eq!(receipt.inventory_sha256, hash(&bytes));
    assert_eq!(receipt.source_sha256, inventory.header.source_sha256);
    assert_eq!(
        receipt.review_sha256,
        hash(&fs::read(case.join("review.md")).unwrap())
    );
    assert_eq!(receipt.status, Status::Complete);
    assert_eq!(receipt.items[0].kind, ItemKind::Check);
    assert_eq!(receipt.items[0].disposition, Disposition::Omitted);
    assert_eq!(receipt.items[1].kind, ItemKind::TemporalComparison);
    assert_eq!(receipt.items[1].disposition, Disposition::Cited);
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
