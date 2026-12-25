use model_workbench::{
    ActionOrderEvidence, ActionOrderSpec, ActionOrderVerdict, Binding, CanonicalRows, CheckOptions,
    DiagnosticKind, Document, ExecutionMode, GenerationMode, GroundedAction, Instance,
    OrderFailureSteps, ReplayOptions, Value, check, check_action_order, prepare,
    replay_action_order,
};
use proptest::prelude::*;

fn action(name: &str) -> GroundedAction {
    GroundedAction {
        name: name.to_owned(),
        arguments: vec![],
    }
}

fn spec() -> ActionOrderSpec {
    ActionOrderSpec {
        trigger: "Qualifies".into(),
        signal: action("signal"),
        restart: action("restart"),
        timer: action("timer"),
    }
}

fn bool_instance() -> Instance {
    Instance {
        scope: Default::default(),
        bindings: vec![],
    }
}

fn violation(
    document: &Document,
    instance: &Instance,
    spec: &ActionOrderSpec,
) -> ActionOrderEvidence {
    let report =
        check_action_order(document, "S", instance, spec, &CheckOptions::default()).unwrap();
    match report.verdict {
        ActionOrderVerdict::Violation(evidence) => *evidence,
        verdict => panic!("expected a timer-first counterexample, found {verdict:?}"),
    }
}

const LOOPS: &str = "
model Loops {
  var bit: Bool
  init { not bit }
  action pulse(clear: Bool) when true { bit := bit }
  action timer() when true { bit := bit }
  predicate Qualifies = not bit
  predicate Equivalent = not bit
  invariant WrongKind = true
  scenario S {}
  scenario EquivalentScenario extends S {}
}
";

fn boolean_argument(value: bool) -> GroundedAction {
    GroundedAction {
        name: "pulse".into(),
        arguments: vec![Binding {
            name: "clear".into(),
            value: Value::Bool(value),
        }],
    }
}

fn loops_spec() -> ActionOrderSpec {
    ActionOrderSpec {
        signal: boolean_argument(false),
        restart: boolean_argument(true),
        ..spec()
    }
}

#[test]
fn named_self_loops_are_events_even_at_an_already_seen_model_state() {
    let document = prepare(LOOPS).unwrap();
    let instance = bool_instance();
    let spec = loops_spec();
    // No ordinary Reachable query was added to use this state predicate.
    let ordinary = check(&document, "S", "Qualifies", None).unwrap_err();
    assert_eq!(ordinary.kind, DiagnosticKind::Input);
    assert!(ordinary.message.contains("has no query"));

    let report =
        check_action_order(&document, "S", &instance, &spec, &CheckOptions::default()).unwrap();
    assert_eq!(report.product_states, 2);
    let ActionOrderVerdict::Violation(evidence) = report.verdict else {
        panic!("named signal and timer self-loops establish a violation");
    };
    assert_eq!(
        evidence.failure,
        OrderFailureSteps {
            signal: 0,
            timer: 1
        }
    );
    assert_eq!(evidence.witness.steps[0].arguments, spec.signal.arguments);
    assert_eq!(
        evidence.witness.steps[0].destination,
        evidence.witness.initial
    );
    assert_eq!(evidence.witness.steps[1].action, "timer");

    for limit in [0, report.work - 1] {
        let options = CheckOptions {
            work_limit: Some(limit),
            ..Default::default()
        };
        let cutoff = check_action_order(&document, "S", &instance, &spec, &options).unwrap();
        assert_eq!(cutoff.verdict, ActionOrderVerdict::Cutoff);
        assert_eq!(cutoff.work, limit);
    }
    let exact_options = CheckOptions {
        work_limit: Some(report.work),
        ..Default::default()
    };
    assert_eq!(
        check_action_order(&document, "S", &instance, &spec, &exact_options)
            .unwrap()
            .verdict,
        ActionOrderVerdict::Violation(evidence.clone())
    );

    let replay = |limit| {
        replay_action_order(
            &document,
            "S",
            &instance,
            &spec,
            &evidence,
            &ReplayOptions {
                work_limit: limit,
                ..Default::default()
            },
        )
    };
    let replay_work = replay(None).unwrap();
    assert_eq!(replay(Some(replay_work)).unwrap(), replay_work);
    assert_eq!(
        replay(Some(replay_work - 1)).unwrap_err().kind,
        DiagnosticKind::Cutoff
    );
}

#[test]
fn order_check_uses_the_ordinary_pinned_policy() {
    let document = prepare(LOOPS).unwrap();
    let instance = bool_instance();
    let spec = loops_spec();
    for options in [
        CheckOptions {
            generation: GenerationMode::Structured,
            ..Default::default()
        },
        CheckOptions {
            symmetry: Some(CanonicalRows { keys: vec![] }),
            ..Default::default()
        },
    ] {
        let error = check_action_order(&document, "S", &instance, &spec, &options).unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Unsupported);
    }
    let options = CheckOptions {
        generation: GenerationMode::Generic,
        execution: ExecutionMode::Enumerate,
        ..Default::default()
    };
    let ordinary = check_action_order(&document, "S", &instance, &spec, &options).unwrap();
    assert_eq!(
        ordinary.verdict,
        ActionOrderVerdict::Violation(Box::new(violation(&document, &instance, &spec)))
    );
}

#[test]
fn replay_checks_independent_identity_and_the_exact_terminal_edge() {
    let document = prepare(LOOPS).unwrap();
    let instance = bool_instance();
    let spec = loops_spec();
    let evidence = violation(&document, &instance, &spec);
    let options = ReplayOptions::default();

    let alternate = prepare(&format!("{LOOPS}\n")).unwrap();
    assert_eq!(
        replay_action_order(&alternate, "S", &instance, &spec, &evidence, &options)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay
    );
    let legal_elsewhere = check_action_order(
        &document,
        "EquivalentScenario",
        &instance,
        &spec,
        &CheckOptions::default(),
    )
    .unwrap();
    let ActionOrderVerdict::Violation(other) = legal_elsewhere.verdict else {
        panic!("the same legal trace is available in the equivalent scenario");
    };
    assert_eq!(other.witness, evidence.witness);
    assert_eq!(
        replay_action_order(&document, "S", &instance, &spec, &other, &options)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay
    );
    let equivalent_spec = ActionOrderSpec {
        trigger: "Equivalent".into(),
        ..spec.clone()
    };
    let other = violation(&document, &instance, &equivalent_spec);
    assert_eq!(other.witness, evidence.witness);
    assert_eq!(
        replay_action_order(&document, "S", &instance, &spec, &other, &options)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay
    );

    let reject = |evidence| {
        assert_eq!(
            replay_action_order(&document, "S", &instance, &spec, &evidence, &options)
                .unwrap_err()
                .kind,
            DiagnosticKind::InvalidReplay
        );
    };
    let mut changed = evidence.clone();
    changed.failure.signal = 1;
    reject(changed);
    let mut trailing = evidence.clone();
    trailing
        .witness
        .steps
        .push(evidence.witness.steps[1].clone());
    reject(trailing);
    let mut other_binding = evidence.clone();
    other_binding.witness.steps[0].arguments = spec.restart.arguments.clone();
    reject(other_binding);
    let mut stutter = evidence.clone();
    stutter.witness.steps[0].action = "@stutter".into();
    reject(stutter);
    let mut other_instance = evidence;
    other_instance.instance.bindings.push(Binding {
        name: "unexpected".into(),
        value: Value::Bool(false),
    });
    reject(other_instance);
}

#[test]
fn replay_bounds_the_request_before_comparing_nested_monitor_bindings() {
    let document = prepare(LOOPS).unwrap();
    let instance = bool_instance();
    let mut request = loops_spec();
    let evidence = violation(&document, &instance, &request);
    request.signal.arguments[0].value =
        (0..128).fold(Value::Bool(false), |item, _| Value::Seq(vec![item]));
    let error = replay_action_order(
        &document,
        "S",
        &instance,
        &request,
        &evidence,
        &ReplayOptions {
            work_limit: Some(0),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Cutoff);
    let error = replay_action_order(
        &document,
        "S",
        &instance,
        &request,
        &evidence,
        &ReplayOptions::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
    assert!(error.message.contains("nesting limit"));
}

#[test]
fn invalid_triggers_and_groundings_get_diagnostics() {
    let document = prepare(LOOPS).unwrap();
    let instance = bool_instance();
    let baseline = loops_spec();
    let check = |spec| {
        check_action_order(&document, "S", &instance, &spec, &CheckOptions::default()).unwrap_err()
    };
    for trigger in ["Missing", "WrongKind"] {
        assert_eq!(
            check(ActionOrderSpec {
                trigger: trigger.into(),
                ..baseline.clone()
            })
            .kind,
            DiagnosticKind::Input
        );
    }
    assert_eq!(
        check(ActionOrderSpec {
            restart: baseline.signal.clone(),
            ..baseline.clone()
        })
        .kind,
        DiagnosticKind::Input
    );
    assert_eq!(
        check(ActionOrderSpec {
            signal: action("pulse"),
            ..baseline.clone()
        })
        .kind,
        DiagnosticKind::Input
    );
    let mut wrong_type = baseline;
    wrong_type.signal.arguments[0].value = Value::Nat(0);
    assert_eq!(check(wrong_type).kind, DiagnosticKind::Input);
}

#[test]
fn repeated_signals_do_not_replace_the_original_demand() {
    let document = prepare(
        "
        model Coalescing {
          enum Pos { A, B, C }
          var p: Pos
          init { p == A }
          action signal() when p != C { p := if p == A then B else C }
          action restart() when false { p := A }
          action timer() when p == C { p := p }
          predicate Qualifies = true
          scenario S {}
        }
    ",
    )
    .unwrap();
    let instance = Instance {
        scope: [("Pos".into(), vec!["A".into(), "B".into(), "C".into()])].into(),
        bindings: vec![],
    };
    let spec = spec();
    let evidence = violation(&document, &instance, &spec);
    assert_eq!(
        evidence
            .witness
            .steps
            .iter()
            .map(|step| step.action.as_str())
            .collect::<Vec<_>>(),
        ["signal", "signal", "timer"]
    );
    assert_eq!(
        evidence.failure,
        OrderFailureSteps {
            signal: 0,
            timer: 2
        }
    );
    replay_action_order(
        &document,
        "S",
        &instance,
        &spec,
        &evidence,
        &ReplayOptions::default(),
    )
    .unwrap();
}

#[test]
fn a_restart_discharges_a_demand_armed_in_the_signals_source_state() {
    let document = prepare(
        "
        model Timer {
          enum Pos { A, B, C }
          const ready: Bool
          var p: Pos
          init { p == A }
          action signal() when p == A { p := B }
          action restart() when ready and p == B { p := C }
          action timer() when p == C or (p == B and not ready) { p := p }
          predicate Qualifies = p == A
          scenario S {}
        }
    ",
    )
    .unwrap();
    let instance = |ready| Instance {
        scope: [("Pos".into(), vec!["A".into(), "B".into(), "C".into()])].into(),
        bindings: vec![Binding {
            name: "ready".into(),
            value: Value::Bool(ready),
        }],
    };
    let spec = spec();
    let report = check_action_order(
        &document,
        "S",
        &instance(true),
        &spec,
        &CheckOptions::default(),
    )
    .unwrap();
    assert_eq!(report.verdict, ActionOrderVerdict::Holds);
    let evidence = violation(&document, &instance(false), &spec);
    assert_eq!(
        evidence.failure,
        OrderFailureSteps {
            signal: 0,
            timer: 1
        }
    );
    replay_action_order(
        &document,
        "S",
        &instance(false),
        &spec,
        &evidence,
        &ReplayOptions::default(),
    )
    .unwrap();
}

const NAMES: [&str; 4] = ["signal", "restart", "timer", "step"];

fn product_oracle(edges: &[(u8, u8); 4], seeds: u8, triggers: u8) -> Option<usize> {
    // A fixed-point BFS over eight bits, with no checker traversal or witness code.
    let mut layer = seeds;
    let mut reached = seeds;
    for depth in 1..=8 {
        let mut next = 0;
        for (label, &(from, to)) in edges.iter().enumerate() {
            if label == 2 && layer & (1 << (from + 4)) != 0 {
                return Some(depth);
            }
            if layer & (1 << from) != 0 {
                let pending = label == 0 && triggers & (1 << from) != 0;
                next |= 1 << (to + if pending { 4 } else { 0 });
            }
            if layer & (1 << (from + 4)) != 0 {
                next |= 1 << (to + if label == 1 { 0 } else { 4 });
            }
        }
        layer = next & !reached;
        if layer == 0 {
            return None;
        }
        reached |= layer;
    }
    None
}

fn state_mask(mask: u8) -> String {
    let terms: Vec<_> = (0..4)
        .filter(|v| mask & (1 << v) != 0)
        .map(|v| format!("p == P{v}"))
        .collect();
    if terms.is_empty() {
        "false".into()
    } else {
        terms.join(" or ")
    }
}

proptest! {
    #[test]
    fn agrees_with_independent_product_oracle(
        edges in proptest::array::uniform4((0u8..4, 0u8..4)),
        seeds in 1u8..16,
        triggers in 0u8..16,
    ) {
        let actions: String = edges.iter().zip(NAMES).map(|(&(from,to), name)| {
            format!("action {name}() when p == P{from} {{ p := P{to} }}\n")
        }).collect();
        let source = format!(
            "model Graph {{ enum Pos {{ P0,P1,P2,P3 }} var p: Pos init {{ {} }}\n
             {actions} predicate Qualifies = {} scenario S {{}} }}",
            state_mask(seeds), state_mask(triggers),
        );
        let document = prepare(&source).unwrap();
        let instance = Instance {
            scope: [("Pos".into(), (0..4).map(|index| format!("P{index}")).collect())].into(),
            bindings: vec![],
        };
        let spec = spec();
        let report =
            check_action_order(&document, "S", &instance, &spec, &CheckOptions::default()).unwrap();
        match (product_oracle(&edges, seeds, triggers), report.verdict) {
            (None, ActionOrderVerdict::Holds) => {}
            (Some(length), ActionOrderVerdict::Violation(evidence)) => {
                prop_assert_eq!(evidence.witness.steps.len(), length);
                replay_action_order(&document, "S", &instance, &spec, &evidence, &ReplayOptions::default()).unwrap();
            }
            (expected, verdict) => prop_assert!(false, "expected {expected:?}, found {verdict:?}"),
        }
    }
}
