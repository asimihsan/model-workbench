use model_workbench::{
    DiagnosticKind, Outcome, Value, check, check_instance, decode_instance, encode_instance,
    prepare,
};

const SOURCE: &str = include_str!("../../../examples/flexible-paxos/quorums.model");

fn rows(value: &Value) -> [u8; 4] {
    let Value::Set(edges) = value else {
        panic!("membership relation")
    };
    let mut rows = [0; 4];
    for edge in edges {
        let Value::Record(endpoints) = edge else {
            panic!("tuple")
        };
        let [Value::Atom(quorum), Value::Atom(acceptor)] = endpoints.as_slice() else {
            panic!("edge")
        };
        let q = ["P1a", "P1b", "P2a", "P2b"]
            .iter()
            .position(|name| *name == quorum.name)
            .unwrap();
        let a = ["A", "B", "C", "D"]
            .iter()
            .position(|name| *name == acceptor.name)
            .unwrap();
        rows[q] |= 1 << a;
    }
    rows
}
fn cross_phase([a, b, c, d]: [u8; 4]) -> bool {
    [a & c, a & d, b & c, b & d].iter().all(|value| *value != 0)
}

#[test]
fn generated_designs_expose_intersection_and_failure_availability() {
    assert!(SOURCE.len() <= model_workbench::SOURCE_BYTE_LIMIT);
    let doc = prepare(SOURCE).unwrap();
    for (scenario, property) in [
        ("Permissive", "BadCrossPhase"),
        ("Safe", "SamePhaseDisjoint"),
        ("Safe", "SingleFailureAvailable"),
    ] {
        let limit = (property == "SingleFailureAvailable").then_some(20_000_000);
        let report = check(&doc, scenario, property, limit).unwrap();
        assert_eq!(
            report.outcome,
            Outcome::InstanceFound,
            "{scenario}/{property}"
        );
        let pin = decode_instance(&doc, &encode_instance(&report).unwrap()).unwrap();
        let row = rows(
            &pin.bindings
                .iter()
                .find(|b| b.name == "members")
                .unwrap()
                .value,
        );
        assert!(row.iter().all(|r| *r != 0));
        assert!(row[0] != row[1] && row[2] != row[3]);
        match property {
            "BadCrossPhase" => {
                assert!(!cross_phase(row));
                assert_eq!(
                    check_instance(&doc, "Safe", property, &pin, None)
                        .unwrap_err()
                        .kind,
                    DiagnosticKind::Input
                );
            }
            "SamePhaseDisjoint" => {
                assert!(cross_phase(row));
                assert!(row[0] & row[1] == 0 || row[2] & row[3] == 0);
            }
            _ => {
                assert!(cross_phase(row));
                assert!(
                    (0..4).all(|f| (row[0] & (1 << f) == 0 || row[1] & (1 << f) == 0)
                        && (row[2] & (1 << f) == 0 || row[3] & (1 << f) == 0))
                );
            }
        }
        assert_eq!(
            check_instance(&doc, scenario, property, &pin, None)
                .unwrap()
                .outcome,
            Outcome::InstanceFound
        );
    }
}

#[test]
fn finding_a_robust_design_distinguishes_cutoff_from_no_design() {
    let doc = prepare(SOURCE).unwrap();
    assert_eq!(
        check(&doc, "Safe", "SingleFailureAvailable", None)
            .unwrap()
            .outcome,
        Outcome::Cutoff
    );
}

#[test]
fn catalog_defaults_load_real_source_and_have_expected_outcomes() {
    let catalog: serde_json::Value =
        serde_json::from_str(include_str!("../../../examples/catalog.json")).unwrap();
    assert_eq!(catalog["version"], 1);
    let entries = catalog["examples"].as_array().unwrap();
    let mut expected = std::collections::BTreeMap::from([
        ("ben-or", Outcome::Violation),
        ("copied-logbook", Outcome::Violation),
        ("durable-inbox", Outcome::Holds),
        ("fair-lock", Outcome::Violation),
        ("fencing", Outcome::Holds),
        ("flexible-paxos", Outcome::InstanceFound),
        ("library-enrollment", Outcome::Found),
        ("museum-directory", Outcome::Violation),
        ("numbered-tickets", Outcome::Violation),
        ("order-delivery", Outcome::Violation),
        ("packages", Outcome::Holds),
        ("photo-submission", Outcome::Violation),
        ("print-shop", Outcome::Found),
        ("rack-failover", Outcome::Holds),
        ("recipe-labels", Outcome::Violation),
        ("replacement-binders", Outcome::Violation),
        ("retry-ack", Outcome::Holds),
        ("rollback", Outcome::Violation),
        ("room-four", Outcome::Violation),
        ("shortest-queue", Outcome::Violation),
        ("startup", Outcome::InstanceFound),
        ("transactional-outbox", Outcome::Violation),
        ("two-phase-commit", Outcome::Holds),
        ("weather-display", Outcome::Violation),
        ("workshop-claims", Outcome::Holds),
    ]);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for entry in entries {
        let id = entry["id"].as_str().unwrap();
        let outcome = expected
            .remove(id)
            .unwrap_or_else(|| panic!("unknown or duplicate catalog entry: {id}"));
        let source = std::fs::read_to_string(root.join(entry["source"].as_str().unwrap())).unwrap();
        assert!(source.len() <= model_workbench::SOURCE_BYTE_LIMIT);
        let document = prepare(&source).unwrap();
        let report = check(
            &document,
            entry["scenario"].as_str().unwrap(),
            entry["property"].as_str().unwrap(),
            None,
        )
        .unwrap();
        assert_eq!(report.outcome, outcome, "catalog default {id}");
    }
    assert!(expected.is_empty(), "missing catalog entries: {expected:?}");
}
