use model_workbench::{
    DiagnosticKind, RefinementEvidence, RefinementMapping, RefinementObligation,
    RefinementSelection, check_refinement, prepare, prepare_ad_hoc, replay_refinement,
};

const DEVICE: &str = include_str!("fixtures/device_log.model");
const ABSTRACT: &str = include_str!("fixtures/log_in_short.model");

fn mapping() -> RefinementMapping {
    let source: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/log_refinement.json")).unwrap();
    serde_json::from_value(source["mapping"].clone()).unwrap()
}

#[test]
fn device_log_distinguishes_projection_failure_from_lost_safety_information() {
    let default = prepare(DEVICE).unwrap();
    let abstract_document = prepare(ABSTRACT).unwrap();
    let abstraction = RefinementSelection {
        document: &abstract_document,
        scenario: "Fair",
        property: "NeverAhead",
    };
    let mapping = mapping();
    for (scenario, graph, unmatched_edges, lost_bad_states) in [
        ("Proposed", (1_006, 3_126), 0, 0),
        ("NoBaseNotOnlyForward", (1_647, 4_960), 150, 0),
        ("PositionFirst", (955, 2_876), 0, 37),
    ] {
        let ad_hoc = (scenario == "NoBaseNotOnlyForward")
            .then(|| prepare_ad_hoc(DEVICE, scenario, "NothingSkipped").unwrap());
        let document = ad_hoc.as_ref().map_or(&default, |(_, document)| document);
        let concrete = RefinementSelection {
            document,
            scenario,
            property: "NothingSkipped",
        };
        let report = check_refinement(concrete, abstraction, &mapping, 100_000_000).unwrap();
        assert_eq!(report.initial.count.0, 0);
        assert_eq!(report.transitions.count.0, unmatched_edges);
        assert_eq!(report.safety.count.0, lost_bad_states);
        assert_eq!(report.transitions.first.is_some(), unmatched_edges != 0);
        assert_eq!(report.safety.first.is_some(), lost_bad_states != 0);
        assert_eq!(
            model_workbench::RefinementReport::rejects(&report),
            scenario != "Proposed"
        );
        assert_eq!((report.states.0, report.named_edges.0), graph);
        let raw = serde_json::to_vec(&report).unwrap();
        let portable = model_workbench_protocol::refinement::Report::decode(&raw).unwrap();
        assert_eq!(portable.rejects(), report.rejects());
        assert_eq!(serde_json::to_vec(&portable).unwrap(), raw);
        for (obligation, depth) in [
            (RefinementObligation::Transition, 10),
            (RefinementObligation::Safety, 5),
        ] {
            if let Some(mut evidence) = report.evidence(obligation) {
                assert_eq!(evidence.prefix.steps.len(), depth);
                replay_refinement(document, &abstract_document, &evidence, 100_000_000).unwrap();
                let encoded = evidence.encode().unwrap();
                let mut malformed: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
                malformed["mapping"]["actions"][3]["target"]["action"] = "catchesUp".into();
                assert!(serde_json::from_value::<RefinementEvidence>(malformed).is_err());

                for (concrete, abstraction) in [
                    (
                        &prepare(&format!("{DEVICE}\n")).unwrap(),
                        &abstract_document,
                    ),
                    (document, &prepare(&format!("{ABSTRACT}\n")).unwrap()),
                ] {
                    let error = replay_refinement(concrete, abstraction, &evidence, 100_000_000)
                        .unwrap_err();
                    assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
                    assert!(error.message.contains("source digest"));
                }
                evidence.prefix.steps.pop();
                assert_eq!(
                    replay_refinement(document, &abstract_document, &evidence, 100_000_000)
                        .unwrap_err()
                        .kind,
                    DiagnosticKind::InvalidReplay
                );
            }
        }
        let cutoff = check_refinement(concrete, abstraction, &mapping, 0)
            .err()
            .unwrap();
        assert_eq!(cutoff.kind, DiagnosticKind::Cutoff);
        assert_eq!(report.concrete.source_sha256, document.source_sha256());
        assert_eq!(
            report.abstraction.source_sha256,
            abstract_document.source_sha256()
        );
    }
}

#[test]
fn equal_width_enum_domains_with_different_atom_order_cannot_be_mapped() {
    let concrete = prepare(DEVICE).unwrap();
    let different_order = ABSTRACT.replace("N0, N1, N2", "N0, N2, N1");
    let abstraction = prepare(&different_order).unwrap();
    let error = check_refinement(
        RefinementSelection {
            document: &concrete,
            scenario: "Proposed",
            property: "NothingSkipped",
        },
        RefinementSelection {
            document: &abstraction,
            scenario: "Fair",
            property: "NeverAhead",
        },
        &mapping(),
        100_000_000,
    )
    .err()
    .unwrap();
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.message.contains("atom order for Num"));
}

#[test]
fn oversized_refinement_evidence_is_refused_during_encoding() {
    let mut evidence: RefinementEvidence = serde_json::from_value(serde_json::json!({
        "schema": "model-workbench/refinement-prefix/v1",
        "concrete": {"source_sha256": "concrete", "scenario": "S", "property": "P"},
        "abstraction": {"source_sha256": "abstract", "scenario": "S", "property": "P"},
        "mapping": {"fields": [], "actions": []},
        "obligation": "initial",
        "prefix": {"initial": [], "steps": []},
    }))
    .unwrap();
    evidence.concrete.scenario = "x".repeat(model_workbench::TRACE_BYTE_LIMIT);
    assert_eq!(evidence.encode().unwrap_err().kind, DiagnosticKind::Cutoff);
}

#[test]
fn stutter_mapping_rejects_fields_from_a_named_target() {
    let source: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/log_refinement.json")).unwrap();
    let mut mapping = source["mapping"].clone();
    mapping["actions"][3]["target"]["allow_stutter"] = false.into();
    assert!(serde_json::from_value::<RefinementMapping>(mapping).is_err());
}
