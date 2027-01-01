use std::{collections::BTreeSet, fmt::Write};

use model_workbench::{DiagnosticKind, inspect_property, prepare};
use model_workbench_protocol::property_observations::{
    Access, ExpressionRole, Observation, Origin, Section, Type, TypeInventory,
};
use proptest::prelude::*;

const SOURCE: &str = r"
model Inventory {
    enum Actor { Alice, Bob }
    const gate: Bool
    var applied: Bool
    var ready: Bool
    var spare: Bool
    var guardOnly: Bool
    var waiting: Seq<Bool, 2>
    var seen: TotalMap<Actor, Set<Actor>>

    fn remembered(applied: Bool): Bool = applied and ready
    fn ignore(p: Bool): Bool = false
    predicate prior = ready
    init {
        not applied and not ready and not spare and not guardOnly
        and waiting == []
        and (all actor in Actor: seen[actor] == {})
    }
    action mark(enabled: Bool) when enabled and guardOnly { ready := true }
    action change() when spare { ready := false }
    action copy() where { ready' == ready }
    invariant Bound = all applied in Bool: gate and (remembered(applied) or ignore(spare))
    invariant Quiet = false implies (head(waiting) and gate)
    action invariant Stable = ready == ready' and prior
    temporal Progress = always(remembered(ready) implies eventually(remembered(false)))
    temporal Unsupported = always(ready)
    predicate Candidate = gate

    scenario Base { bind gate = true }
    scenario S extends Base { assume weak_fair(mark(gate)) }
    check Bound in S
    check Quiet in S
    check Stable in S
    check Progress in S
    check Unsupported in S
    find instance Candidate in S
}
";

fn reads(section: &Section) -> BTreeSet<(&str, Access, Origin)> {
    let Observation::Known { reads } = &section.observation else {
        panic!("expected typed read set, saw {:?}", section.observation);
    };
    reads
        .iter()
        .map(|read| (read.name.as_str(), read.access, read.origin))
        .collect()
}

#[test]
fn preserves_types_shadowing_eager_arguments_and_read_origins() {
    use Access::*;
    use Origin::*;
    let document = prepare(SOURCE).unwrap();
    let report = inspect_property(&document, "S", "Bound", 100_000).unwrap();
    assert_eq!(
        reads(&report.sections[0]),
        BTreeSet::from([
            ("gate", Constant, Direct),
            ("ready", Current, Helper),
            ("spare", Current, Direct),
        ])
    );
    let TypeInventory::Known { constants, state } = &report.types else {
        panic!("expected type inventory");
    };
    assert!(
        matches!(constants.as_slice(), [gate] if gate.name == "gate" && matches!(gate.ty, Type::Bool))
    );
    let map = &state.iter().find(|entry| entry.name == "seen").unwrap().ty;
    assert!(matches!(map, Type::TotalMap { key, value }
        if matches!(key.as_ref(), Type::Atom { name } if name == "Actor")
            && matches!(value.as_ref(), Type::Set { item }
                if matches!(item.as_ref(), Type::Atom { name } if name == "Actor"))));
    let quiet = inspect_property(&document, "S", "Quiet", 100_000).unwrap();
    assert_eq!(
        reads(&quiet.sections[0]),
        BTreeSet::from([("gate", Constant, Direct), ("waiting", Current, Direct),])
    );
}

#[test]
fn separates_next_state_temporal_sections_and_structural_scope() {
    use Access::*;
    use Origin::*;
    let document = prepare(SOURCE).unwrap();
    let stable = inspect_property(&document, "S", "Stable", 100_000).unwrap();
    assert_eq!(
        reads(&stable.sections[0]),
        BTreeSet::from([
            ("ready", Current, Direct),
            ("ready", Current, Helper),
            ("ready", Next, Direct),
        ])
    );
    let progress = inspect_property(&document, "S", "Progress", 100_000).unwrap();
    let [trigger, response] = progress.sections.as_slice() else {
        panic!("missing response sections")
    };
    assert_eq!(trigger.role, ExpressionRole::Trigger);
    assert_eq!(
        reads(trigger),
        BTreeSet::from([("ready", Current, Direct), ("ready", Current, Helper)])
    );
    assert_eq!(response.role, ExpressionRole::Response);
    assert_eq!(
        reads(response),
        BTreeSet::from([("ready", Current, Helper)])
    );
    let stopped =
        inspect_property(&document, "S", "Progress", progress.expression_work.0 - 1).unwrap();
    assert_eq!(reads(&stopped.sections[0]), reads(trigger));
    assert_eq!(stopped.sections[1].role, ExpressionRole::Response);
    assert!(matches!(
        stopped.sections[1].observation,
        Observation::Unknown {
            diagnostic: DiagnosticKind::Cutoff,
            ..
        }
    ));
    let instance = inspect_property(&document, "S", "Candidate", 100_000).unwrap();
    assert_eq!(
        reads(&instance.sections[0]),
        BTreeSet::from([("gate", Constant, Direct)])
    );
    assert!(matches!(instance.types, TypeInventory::Known { state, .. } if state.is_empty()));
}

#[test]
fn cutoff_and_unsupported_are_unknown_without_partial_evidence() {
    let document = prepare(SOURCE).unwrap();
    let full = inspect_property(&document, "S", "Stable", 100_000).unwrap();
    let work = full.expression_work.0;
    for limit in [0, work - 1] {
        let stopped = inspect_property(&document, "S", "Stable", limit).unwrap();
        assert!(matches!(
            stopped.sections[0].observation,
            Observation::Unknown {
                diagnostic: DiagnosticKind::Cutoff,
                ..
            }
        ));
        assert_eq!(stopped.expression_work.0, limit);
    }
    let exact = inspect_property(&document, "S", "Stable", work).unwrap();
    assert_eq!(reads(&full.sections[0]), reads(&exact.sections[0]));
    let unsupported = inspect_property(&document, "S", "Unsupported", 100_000).unwrap();
    assert!(matches!(
        unsupported.sections[0].observation,
        Observation::Unknown {
            diagnostic: DiagnosticKind::Unsupported,
            ..
        }
    ));
}

#[test]
fn caps_expanded_type_nodes_and_repeated_names_before_inspecting_the_property() {
    let model = |depth: usize, count, field_len| {
        let long_name = "f".repeat(field_len);
        let mut source = format!("model Inventory {{ record R0 {{ {long_name}: Bool b: Bool }}");
        for level in 1..=depth {
            let child = level - 1;
            writeln!(source, "record R{level} {{ l: R{child} r: R{child} }}").unwrap();
        }
        for field in 0..count {
            writeln!(source, "const c{field}: R{depth}").unwrap();
        }
        source.push_str("predicate Candidate = true scenario S {} find instance Candidate in S }");
        prepare(&source).unwrap()
    };

    let small = inspect_property(&model(5, 2, 100), "S", "Candidate", 100_000).unwrap();
    assert!(matches!(small.types, TypeInventory::Known { .. }));
    assert!(reads(&small.sections[0]).is_empty());
    for (document, expected) in [
        (model(9, 33, 1), "expanded nodes"),
        (model(9, 1, 600), "expanded name bytes"),
    ] {
        let stopped = inspect_property(&document, "S", "Candidate", 100_000).unwrap();
        assert!(
            matches!(stopped.types, TypeInventory::Unknown { reason } if reason.contains(expected))
        );
        assert!(matches!(
            stopped.sections[0].observation,
            Observation::Unknown {
                diagnostic: DiagnosticKind::Cutoff,
                ..
            }
        ));
        assert_eq!(stopped.expression_work.0, 0);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn typed_reads_match_a_generated_source_inventory(
        helper in prop::collection::vec(0u8..4, 0..6),
        direct in prop::collection::vec((0u8..4, any::<bool>()), 0..10),
        arguments in prop::collection::vec((0u8..4, any::<bool>()), 0..8),
    ) {
        use Access::*;
        use Origin::*;
        let model = format!(r"
model Generated {{
    var b0: Bool
    var b1: Bool
    var b2: Bool
    var b3: Bool
    init {{ not b0 and not b1 and not b2 and not b3 }}
    fn helper(b0: Bool): Bool = true {helper_reads}
    action update() when true {{ b0 := not b0 }}
    action invariant Target = true {direct_reads} {calls}
    scenario S {{}}
    check Target in S
}}",
            helper_reads = helper.iter().map(|i| format!(" and b{i}")).collect::<String>(),
            direct_reads = direct.iter().map(|(i, next)| format!(" and b{i}{}", if *next { "'" } else { "" })).collect::<String>(),
            calls = arguments.iter().map(|(i, next)| format!(" and helper(b{i}{})", if *next { "'" } else { "" })).collect::<String>(),
        );
        let document = prepare(&model).unwrap();
        let report = inspect_property(&document, "S", "Target", 100_000).unwrap();
        let expected_direct = direct.iter().chain(&arguments).map(|(i, next)| {
            (format!("b{i}"), if *next { Next } else { Current }, Direct)
        });
        let expected_helper = helper.iter().filter(|&&i| i != 0 && !arguments.is_empty()).map(|i| {
            (format!("b{i}"), Current, Helper)
        });
        let expected: BTreeSet<_> = expected_direct.chain(expected_helper).collect();
        let actual: BTreeSet<_> = reads(&report.sections[0]).into_iter().map(|(name, access, origin)| {
            (name.to_owned(), access, origin)
        }).collect();
        prop_assert_eq!(expected, actual);
        // The wire must preserve direct reads, helper reads and target ordinals.
        let native = model_workbench::inspect_property_influence(&document, "S", "Target", 100_000).unwrap();
        let wire = inspect_wire(&model, "Target", 100_000);
        prop_assert_eq!(&wire["report"], &serde_json::to_value(native).unwrap());
    }
}

#[test]
fn upstream_inspection_shares_the_allowance_and_distinguishes_relations() {
    use model_workbench::inspect_property_influence;
    use model_workbench_protocol::property_influence::{Action, Influence};
    let document = prepare(SOURCE).unwrap();
    let full = inspect_property_influence(&document, "S", "Stable", 100_000).unwrap();
    let Influence::Known {
        upstream_state,
        actions,
        ..
    } = full.influence
    else {
        panic!("expected behavioral influence");
    };
    assert_eq!(upstream_state, ["ready", "spare", "guardOnly"]);
    assert!(matches!(&actions[2], Action::Relation { name, predicate }
        if name == "copy" && predicate.current == ["ready"] && predicate.next == ["ready"]));
    let exact = full.observations.expression_work.0 + full.analysis_work.0;
    let stopped = inspect_property_influence(&document, "S", "Stable", exact - 1).unwrap();
    assert!(matches!(
        stopped.influence,
        Influence::Unknown {
            diagnostic: DiagnosticKind::Cutoff,
            ..
        }
    ));
    assert_eq!(
        stopped.observations.expression_work,
        full.observations.expression_work
    );

    for limit in [exact, exact + 1] {
        let complete = inspect_property_influence(&document, "S", "Stable", limit).unwrap();
        assert!(matches!(complete.influence, Influence::Known { .. }));
        assert_eq!(complete.analysis_work, full.analysis_work);
    }
    for property in ["Progress", "Candidate"] {
        let original = inspect_property(&document, "S", property, 100_000).unwrap();
        let report =
            inspect_property_influence(&document, "S", property, original.expression_work.0)
                .unwrap();
        assert!(matches!(
            report.influence,
            Influence::Unknown {
                diagnostic: DiagnosticKind::Unsupported,
                ..
            }
        ));
        assert_eq!(report.analysis_work.0, 0);
    }
}

#[test]
fn repeated_helper_names_cannot_exceed_the_influence_output_budget() {
    use model_workbench::inspect_property_influence;
    use model_workbench_protocol::property_influence::Influence;

    let guard = "g".repeat(4_096);
    let build = |actions| {
        let mut source = format!(
            "model Budget {{ var {guard}: Bool var x: Bool init {{ not x }} predicate Gate = {guard}
"
        );
        for action in 0..actions {
            writeln!(source, "action a{action}() when Gate {{ x := true }}").unwrap();
        }
        source.push_str("invariant Bound = not x scenario S {} check Bound in S }");
        prepare(&source).unwrap()
    };
    let small = inspect_property_influence(&build(3), "S", "Bound", 100_000).unwrap();
    assert!(matches!(small.influence, Influence::Known { .. }));
    let large = inspect_property_influence(&build(70), "S", "Bound", 100_000).unwrap();
    assert!(matches!(large.influence, Influence::Unknown {
        diagnostic: DiagnosticKind::Cutoff, message, ..
    } if message.contains("expanded name bytes")));
    assert!(large.analysis_work.0 > 0);
    assert!(matches!(
        large.observations.sections[0].observation,
        Observation::Known { .. }
    ));
}

fn inspect_wire(source: &str, property: &str, allowance: u64) -> serde_json::Value {
    let request = serde_json::json!({
        "operation":"inspect_property", "source":source, "scenario":"S",
        "property":property, "work_limit":allowance.to_string()
    });
    serde_json::from_str(&model_workbench::wire::execute_json(&request.to_string())).unwrap()
}

#[test]
fn wire_influence_preserves_the_exact_completion_boundary() {
    let report = model_workbench::inspect_property_influence(
        &prepare(SOURCE).unwrap(),
        "S",
        "Stable",
        100_000,
    )
    .unwrap();
    let exact = report.observations.expression_work.0 + report.analysis_work.0;
    for limit in [0, exact - 1, exact, exact + 1] {
        let reply = inspect_wire(SOURCE, "Stable", limit);
        assert_eq!(reply["ok"], true, "{reply}");
        let result = &reply["report"];
        let influence = &result["influence"];
        if limit < exact {
            assert_eq!(influence["status"], "unknown");
            assert_eq!(influence["diagnostic"], "cutoff");
        } else {
            assert_eq!(influence["status"], "known");
        }
        assert_eq!(
            result["observations"]["source_sha256"],
            report.observations.source_sha256
        );
        assert!(result.get("verdict").is_none());
    }
    assert_eq!(inspect_wire(SOURCE, "Missing", 100_000)["ok"], false);
}

#[test]
fn inspection_rejects_substitution_and_malformed_evidence() {
    use serde_json::json;
    let mut session = model_workbench::wire::Session::default();
    let request = json!({"operation":"inspect_property","source":SOURCE,"scenario":"S","property":"Stable","work_limit":"5000000"});
    let response: serde_json::Value =
        serde_json::from_str(&session.execute_json(&request.to_string())).unwrap();
    assert_eq!(response["ok"], true);
    assert_eq!(session.presentation_sha256(), None);
    let report = &response["report"];
    let accepts = |value: &serde_json::Value| {
        session.matches_inspection(SOURCE, "S", "Stable", 5_000_000, &value.to_string())
    };
    assert!(accepts(report));
    for limit in [0, 9_999] {
        assert!(!accepts(&inspect_wire(SOURCE, "Stable", limit)["report"]));
    }
    for (path, replacement) in [
        ("/observations/scenario", json!("Other")),
        ("/observations/property", json!("Other")),
        ("/observations/source_sha256", json!("stale")),
        ("/observations/query_kind", json!("temporal")),
        ("/observations/sections/0/role", json!("response")),
        ("/observations/sections", json!([])),
        (
            "/observations/sections/0/observation",
            json!({"status":"known"}),
        ),
        ("/observations/expression_work", json!("100001")),
        ("/analysis_work", json!("65537")),
        ("/analysis_work_limit", json!("1")),
        ("/influence/actions", json!([{"kind":"missing"}])),
    ] {
        let mut altered = report.clone();
        *altered.pointer_mut(path).unwrap() = replacement;
        assert!(!accepts(&altered), "{path}");
    }
}
