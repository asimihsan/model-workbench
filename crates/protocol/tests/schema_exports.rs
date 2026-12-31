#![cfg(feature = "report-schema")]

use std::{io::Write, path::Path};

use model_workbench_protocol::{
    check::v2::{batch_schema, single_schema},
    contrast, fairness, owned_enumeration,
    quality::{
        manifest::Manifest,
        v3::{ActionActivity, QualityReport},
    },
    recording::{
        ExternalRecording, ObservationMapping, RecordingCheck,
        operations::{OperationMapping, OperationRecordingCheck},
    },
    review::{
        Inventory, comparison::ComparisonInventory, conformance::ConformanceInventory,
        scoped::ScopedInventory, verification::Verification,
    },
};
use schemars::{JsonSchema, Schema, generate::SchemaSettings};

fn reference_schema<T: JsonSchema>() -> Schema {
    SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<T>()
}

fn schema_bytes(schema: &Schema, check_format: bool) -> Vec<u8> {
    if check_format {
        // Check exports have historically sorted keys and ended with a newline.
        let mut bytes = serde_json::to_vec_pretty(&serde_json::to_value(schema).unwrap()).unwrap();
        bytes.push(b'\n');
        bytes
    } else {
        serde_json::to_vec_pretty(schema).unwrap()
    }
}

fn export(schema: Schema, check_format: bool) {
    let path = std::env::var_os("MODEL_WORKBENCH_SCHEMA_OUT").expect("schema export path");
    let bytes = schema_bytes(&schema, check_format);
    let output = Path::new(&path);
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent).unwrap();
    file.write_all(&bytes).unwrap();
    file.as_file().sync_all().unwrap();
    file.persist_noclobber(output).unwrap();
}

#[test]
#[ignore = "schema export via Mise"]
fn write_single_check_schema() {
    export(single_schema(), true);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_batch_check_schema() {
    export(batch_schema(), true);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_recording_schema() {
    export(reference_schema::<ExternalRecording>(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_mapping_schema() {
    export(reference_schema::<ObservationMapping>(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_recording_report_schema() {
    export(reference_schema::<RecordingCheck>(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_manifest_schema() {
    export(reference_schema::<Manifest>(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_action_activity_schema() {
    export(reference_schema::<ActionActivity>(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_quality_report_schema() {
    export(reference_schema::<QualityReport>(), false);
}

#[test]
fn published_schemas_match_the_checked_in_artifacts() {
    let schemas: [(&str, Schema, &[u8]); _] = [
        (
            "recording",
            reference_schema::<ExternalRecording>(),
            include_bytes!("../../../schemas/recording.json"),
        ),
        (
            "recording-mapping",
            reference_schema::<ObservationMapping>(),
            include_bytes!("../../../schemas/recording-mapping.json"),
        ),
        (
            "recording-report",
            reference_schema::<RecordingCheck>(),
            include_bytes!("../../../schemas/recording-report.json"),
        ),
        (
            "operation-mapping-v1",
            reference_schema::<OperationMapping>(),
            include_bytes!("../../../schemas/operation-mapping-v1.json"),
        ),
        (
            "operation-recording-check-v1",
            reference_schema::<OperationRecordingCheck>(),
            include_bytes!("../../../schemas/operation-recording-check-v1.json"),
        ),
        (
            "review-inventory-v1",
            reference_schema::<Inventory<'static>>(),
            include_bytes!("../../../schemas/review-inventory-v1.json"),
        ),
        (
            "review-inventory-v2",
            reference_schema::<ConformanceInventory<'static>>(),
            include_bytes!("../../../schemas/review-inventory-v2.json"),
        ),
        (
            "review-inventory-v3",
            reference_schema::<ComparisonInventory<'static>>(),
            include_bytes!("../../../schemas/review-inventory-v3.json"),
        ),
        (
            "review-inventory-v4",
            reference_schema::<ScopedInventory<'static>>(),
            include_bytes!("../../../schemas/review-inventory-v4.json"),
        ),
        (
            "review-verification-v1",
            reference_schema::<Verification>(),
            include_bytes!("../../../schemas/review-verification-v1.json"),
        ),
        (
            "quality-manifest",
            reference_schema::<Manifest>(),
            include_bytes!("../../../schemas/quality-manifest.json"),
        ),
        (
            "quality-action-activity",
            reference_schema::<ActionActivity>(),
            include_bytes!("../../../schemas/quality-action-activity.json"),
        ),
        (
            "quality-report",
            reference_schema::<QualityReport>(),
            include_bytes!("../../../schemas/quality-report.json"),
        ),
        (
            "contrast-v1",
            contrast::v1::schema(),
            include_bytes!("../../../schemas/contrast-v1.json"),
        ),
        (
            "contrast-batch-v1",
            contrast::v1::batch_schema(),
            include_bytes!("../../../schemas/contrast-batch-v1.json"),
        ),
        (
            "fairness-assumptions-v1",
            fairness::v1::inspection_schema(),
            include_bytes!("../../../schemas/fairness-assumptions-v1.json"),
        ),
        (
            "replay-fairness-v1",
            reference_schema::<model_workbench_protocol::replay_fairness::Explanation>(),
            include_bytes!("../../../schemas/replay-fairness-v1.json"),
        ),
        (
            "replay-disabling-v1",
            reference_schema::<model_workbench_protocol::replay_fairness::Disabling>(),
            include_bytes!("../../../schemas/replay-disabling-v1.json"),
        ),
        (
            "portable-reduced-safety-v1",
            reference_schema::<model_workbench_protocol::reduced_safety::portable::Run<'static>>(),
            include_bytes!("../../../schemas/portable-reduced-safety-v1.json"),
        ),
        (
            "loop-shortening-v1",
            reference_schema::<model_workbench_protocol::shortening::Report>(),
            include_bytes!("../../../schemas/loop-shortening-v1.json"),
        ),
        (
            "replay-guards-v1",
            model_workbench_protocol::replay_guards::schema(),
            include_bytes!("../../../schemas/replay-guards-v1.json"),
        ),
        (
            "fairness-evidence-v1",
            reference_schema::<fairness::relaxation::SelectedEvidence>(),
            include_bytes!("../../../schemas/fairness-evidence-v1.json"),
        ),
        (
            "fairness-relaxation-v1",
            fairness::relaxation::schema(),
            include_bytes!("../../../schemas/fairness-relaxation-v1.json"),
        ),
        (
            "fairness-v1",
            fairness::v1::schema(),
            include_bytes!("../../../schemas/fairness-v1.json"),
        ),
        (
            "enumeration-v1",
            model_workbench_protocol::enumeration::schema(),
            include_bytes!("../../../schemas/enumeration-v1.json"),
        ),
        (
            "owned-enumeration-v1",
            owned_enumeration::schema(),
            include_bytes!("../../../schemas/owned-enumeration-v1.json"),
        ),
    ];
    for (name, schema, expected) in schemas {
        assert!(
            schema_bytes(&schema, false) == expected,
            "checked-in {name} schema differs from the current protocol export",
        );
    }
}

#[test]
fn check_schemas_match_the_checked_in_artifacts() {
    assert!(
        schema_bytes(&single_schema(), true) == include_bytes!("../../../schemas/check-v2.json"),
        "checked-in check/v2 schema differs from the current protocol export",
    );
    assert!(
        schema_bytes(&batch_schema(), true) == include_bytes!("../../../schemas/check-all-v2.json"),
        "checked-in check-all/v2 schema differs from the current protocol export",
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_owned_enumeration_schema() {
    export(owned_enumeration::schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_fairness_schema() {
    export(fairness::v1::schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_contrast_schema() {
    export(contrast::v1::schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_contrast_batch_schema() {
    export(contrast::v1::batch_schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_exhaustive_enumeration_schema() {
    export(model_workbench_protocol::enumeration::schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_proof_replay_schema() {
    export(model_workbench_protocol::proof_replay::schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_refinement_schema() {
    export(model_workbench_protocol::refinement::schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_refinement_mapping_schema() {
    export(
        model_workbench_protocol::refinement::mapping_schema(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_property_observation_schema() {
    export(
        reference_schema::<model_workbench_protocol::property_observations::Report>(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_property_influence_schema() {
    export(
        reference_schema::<model_workbench_protocol::property_influence::Report>(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_reduced_safety_schema() {
    export(model_workbench_protocol::reduced_safety::schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_reduction_plan_schema() {
    export(model_workbench_protocol::reduction_plan::schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_reduced_safety_batch_schema() {
    export(
        model_workbench_protocol::reduced_safety_batch::schema(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_rule_subsets_schema() {
    export(model_workbench_protocol::rule_subsets::schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_event_subsets_schema() {
    export(model_workbench_protocol::event_subsets::schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_event_comparisons_schema() {
    export(
        model_workbench_protocol::event_subsets::comparisons_schema(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_event_parameter_schema() {
    export(
        model_workbench_protocol::event_subsets::parameter_schema(),
        false,
    );
}
#[test]
#[ignore = "schema export via Mise"]
fn write_effect_suppression_schema() {
    export(
        model_workbench_protocol::sensitivity::effect_suppression_schema(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_rule_removals_schema() {
    export(
        model_workbench_protocol::sensitivity::rule_removals_schema(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_distinguishing_schedule_schema() {
    export(
        reference_schema::<contrast::distinguish::Report<'static>>(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_skill_manifest_schema() {
    export(
        reference_schema::<model_workbench_protocol::skill::Manifest<'static>>(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_operation_mapping_schema() {
    export(
        reference_schema::<model_workbench_protocol::recording::operations::OperationMapping>(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_distinguishing_lasso_schema() {
    export(
        reference_schema::<contrast::distinguish_temporal::Report<'static>>(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_operation_recording_schema() {
    export(
        reference_schema::<model_workbench_protocol::recording::operations::OperationRecordingCheck>(
        ),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_review_inventory_schema() {
    export(
        reference_schema::<model_workbench_protocol::review::Inventory<'static>>(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_review_conformance_schema() {
    export(
        reference_schema::<
            model_workbench_protocol::review::conformance::ConformanceInventory<'static>,
        >(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_review_comparison_schema() {
    export(reference_schema::<ComparisonInventory<'static>>(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_review_scoped_schema() {
    export(reference_schema::<ScopedInventory<'static>>(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_review_verification_schema() {
    export(reference_schema::<Verification>(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_fairness_assumptions_schema() {
    export(fairness::v1::inspection_schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_replay_fairness_schema() {
    export(
        reference_schema::<model_workbench_protocol::replay_fairness::Explanation>(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_replay_disabling_schema() {
    export(
        reference_schema::<model_workbench_protocol::replay_fairness::Disabling>(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_replay_guards_schema() {
    export(model_workbench_protocol::replay_guards::schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_loop_shortening_schema() {
    export(
        reference_schema::<model_workbench_protocol::shortening::Report>(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_fairness_relaxation_schema() {
    export(fairness::relaxation::schema(), false);
}

#[test]
#[ignore = "schema export via Mise"]
fn write_fairness_evidence_schema() {
    export(
        reference_schema::<fairness::relaxation::SelectedEvidence>(),
        false,
    );
}

#[test]
#[ignore = "schema export via Mise"]
fn write_portable_reduced_safety_schema() {
    export(
        reference_schema::<model_workbench_protocol::reduced_safety::portable::Run<'static>>(),
        false,
    );
}
