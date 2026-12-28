use model_workbench::{
    DiagnosticKind, RefinementAction, RefinementArgument, RefinementField, RefinementMapping,
    RefinementSelection, RefinementTarget, check_refinement, prepare, prepare_ad_hoc,
};

const DEVICE: &str = include_str!("fixtures/device_log.model");
const ABSTRACT: &str = include_str!("fixtures/log_in_short.model");

fn mapping() -> RefinementMapping {
    let relocate = RefinementTarget::Named {
        action: "catchesUp".to_owned(),
        arguments: vec![RefinementArgument::TargetField("position".to_owned())],
        allow_stutter: true,
    };
    let action = |name: &str, target| RefinementAction {
        concrete: name.to_owned(),
        target,
    };
    let mut actions = vec![
        action(
            "append",
            RefinementTarget::Named {
                action: "append".to_owned(),
                arguments: vec![],
                allow_stutter: false,
            },
        ),
        action("firstWrite", relocate.clone()),
        action("secondWrite", relocate),
    ];
    actions.extend(
        [
            "losesNotice",
            "hears",
            "timerFires",
            "answers",
            "overtaken",
            "drops",
            "restarts",
            "starts",
        ]
        .map(|name| action(name, RefinementTarget::Stutter)),
    );
    RefinementMapping {
        fields: vec![
            RefinementField {
                concrete: "head".to_owned(),
                abstract_field: "head".to_owned(),
            },
            RefinementField {
                concrete: "position".to_owned(),
                abstract_field: "have".to_owned(),
            },
        ],
        actions,
    }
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
    for (scenario, unmatched_edges, lost_bad_states) in [
        ("Proposed", 0, 0),
        ("NoBaseNotOnlyForward", 150, 0),
        ("PositionFirst", 0, 37),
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
        assert_eq!(report.rejects(), scenario != "Proposed");
        if scenario == "Proposed" {
            assert_eq!((report.states.0, report.named_edges.0), (1_006, 3_126));
        }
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
