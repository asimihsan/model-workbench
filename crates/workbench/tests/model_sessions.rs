#![cfg(feature = "model-session-study")]

#[path = "model_sessions/history.rs"]
mod history;
#[path = "model_sessions/response.rs"]
mod response;
#[path = "model_sessions/safety.rs"]
mod safety;

use model_workbench::{
    Binding, DiagnosticKind, SessionCall, SessionError, SessionModel, SessionPrefix, Value, check,
    encode_trace, prepare, replay, state_field,
};
use proptest::prelude::*;

const LIMIT: u64 = 5_000_000;

const CHOICE: &str = r#"
model Choice {
  var x: Bool
  init { not x }
  action choose() where { true }
  action stay() when true { x := x }
  invariant Off = not x
  scenario S {}
  scenario Other {}
  check Off in S
  check Off in Other
}
"#;

fn state(x: bool) -> Vec<Binding> {
    vec![Binding::new("x", Value::Bool(x))]
}

#[test]
fn sequence_keeps_only_successfully_evaluated_steps() {
    let document = prepare(CHOICE).unwrap();
    let model = SessionModel::prepare(&document, "S", "Off").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let calls = [
        SessionCall::new("stay", []),
        SessionCall::new("choose", []).choosing(state(true)),
        SessionCall::new("choose", []),
    ];
    let run = instance.run(None, &calls, LIMIT).unwrap();
    let failure = run.failure.unwrap();
    assert_eq!(
        (failure.call, failure.error),
        (2, SessionError::AmbiguousDestination)
    );
    assert_eq!(run.prefix.initial, state(false));
    assert!(run.prefix.initial_invariant);
    assert_eq!(run.prefix.steps.len(), 2);
    assert!(run.prefix.steps[0].invariant);
    assert!(!run.prefix.steps[1].invariant);
    assert_eq!(run.prefix.steps[1].transition.destination, state(true));
    let encoded = serde_json::to_vec(&run.prefix).unwrap();
    let decoded: SessionPrefix = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(decoded, run.prefix);
    let work = instance.verify_prefix(&decoded, LIMIT).unwrap();
    assert!(matches!(instance.verify_prefix(&decoded, work - 1),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Cutoff));
    assert_eq!(instance.verify_prefix(&decoded, work).unwrap(), work);
}

#[test]
fn independent_validation_keeps_empty_prefix_and_strict_witness_semantics_distinct() {
    let document = prepare(CHOICE).unwrap();
    let model = SessionModel::prepare(&document, "S", "Off").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let run = instance.run(Some(&state(false)), &[], LIMIT).unwrap();
    assert!(run.prefix.steps.is_empty());
    assert!(run.failure.is_none());
    assert!(instance.verify_prefix(&run.prefix, LIMIT).is_ok());

    let mut violation = check(&document, "S", "Off", None).unwrap();
    violation.witness.as_mut().unwrap().steps.clear();
    let encoded = encode_trace(&violation).unwrap();
    let error = replay(&document, &encoded, None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::InvalidReplay);
    assert!(error.message.contains("endpoint"));
}

#[test]
fn verified_prefix_checks_identity_path_and_each_invariant_evaluation() {
    let document = prepare(CHOICE).unwrap();
    let model = SessionModel::prepare(&document, "S", "Off").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let run = instance
        .run(
            None,
            &[SessionCall::new("choose", []).choosing(state(false))],
            LIMIT,
        )
        .unwrap();
    let mut tampered = run.prefix.clone();
    tampered.steps[0].transition.destination = state(true);
    assert!(matches!(instance.verify_prefix(&tampered, LIMIT),
        Err(SessionError::Diagnostic(error)) if error.message.contains("invariant differs")));
    tampered.steps[0].invariant = false;
    assert!(instance.verify_prefix(&tampered, LIMIT).is_ok());
    tampered.steps[0].transition.action = "stay".to_owned();
    assert_eq!(
        instance.verify_prefix(&tampered, LIMIT),
        Err(SessionError::InvalidDestination)
    );
    for wrong in [
        SessionPrefix {
            version: 0,
            ..run.prefix.clone()
        },
        SessionPrefix {
            source_sha256: "wrong".to_owned(),
            ..run.prefix.clone()
        },
        SessionPrefix {
            scenario: "Other".to_owned(),
            ..run.prefix.clone()
        },
        SessionPrefix {
            property: "Other".to_owned(),
            ..run.prefix.clone()
        },
        SessionPrefix {
            instance: model_workbench::Instance {
                scope: Default::default(),
                bindings: vec![Binding::new("unknown", Value::Bool(true))],
            },
            ..run.prefix.clone()
        },
    ] {
        assert!(matches!(instance.verify_prefix(&wrong, LIMIT),
            Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::InvalidReplay));
    }
}

#[test]
fn start_failures_and_cutoff_during_post_step_evaluation_retain_work() {
    let document = prepare(CHOICE).unwrap();
    let model = SessionModel::prepare(&document, "S", "Off").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let calls = [
        SessionCall::new("stay", []),
        SessionCall::new("choose", []).choosing(state(true)),
    ];
    let full = instance.run(None, &calls, LIMIT).unwrap();
    let cutoff = instance.run(None, &calls, full.work - 1).unwrap();
    assert_eq!(cutoff.prefix.steps.len(), 1);
    assert_eq!(cutoff.work, full.work - 1);
    assert!(matches!(cutoff.failure.unwrap().error,
        SessionError::Diagnostic(error) if error.kind == DiagnosticKind::Cutoff));
    for limit in [0, 1] {
        let failure = instance.run(None, &[], limit).unwrap_err();
        assert_eq!(failure.work, limit);
        assert!(
            matches!(failure.error, SessionError::Diagnostic(error) if error.kind == DiagnosticKind::Cutoff)
        );
    }

    let source = CHOICE
        .replace("var x: Bool", "var x: Bool\nvar q: Seq<Bool, 1>")
        .replace("init { not x }", "init { not x and q == [] }")
        .replace("invariant Off = not x", "invariant Off = head(q)");
    let document = prepare(&source).unwrap();
    let model = SessionModel::prepare(&document, "S", "Off").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let failure = instance.run(None, &[], LIMIT).unwrap_err();
    assert!(failure.work > 0);
    assert!(
        matches!(failure.error, SessionError::Diagnostic(error) if error.message.contains("EmptyHead"))
    );
}

const TYPED: &str = r#"
model Typed {
  sig Device
  enum Shade { Warm, Cold }
  record Sample {
    enabled: Bool
    shade: Shade
    subset: Set<Device>
    queue: Seq<Shade, 2>
    flags: TotalMap<Device, Bool>
  }
  var sample: Sample
  init {
    sample == Sample { enabled: false, shade: Warm, subset: {}, queue: [],
      flags: (map d in Device: false) }
  }
  action replace(sampleValue: Sample) when true { sample := sampleValue }
  invariant Valid = true
  invariant NoPending = length(sample.queue) == 0
  predicate QueueHead = sample.enabled and (head(sample.queue) == Warm)
  scenario S { scope Device = {first, second} }
  check Valid in S
}
"#;

fn shade(warm: bool) -> Value {
    Value::atom("Shade", if warm { "Warm" } else { "Cold" })
}

fn sample(on: bool, warm: bool, devices: [bool; 2], queued: Vec<bool>, flags: [bool; 2]) -> Value {
    let keys = [
        Value::atom("Device", "first"),
        Value::atom("Device", "second"),
    ];
    Value::Record(vec![
        Value::Bool(on),
        shade(warm),
        Value::Set(
            keys.iter()
                .zip(devices)
                .filter_map(|(key, selected)| selected.then_some(key.clone()))
                .collect(),
        ),
        Value::Seq(queued.into_iter().map(shade).collect()),
        Value::Map(keys.into_iter().zip(flags.map(Value::Bool)).collect()),
    ])
}

proptest! {
    #[test]
    fn typed_collection_values_survive_model_execution_and_independent_replay(
        on: bool, warm: bool, devices: [bool; 2],
        queued in prop::collection::vec(any::<bool>(), 0..=2), flags: [bool; 2],
    ) {
        let document = prepare(TYPED).unwrap();
        let model = SessionModel::prepare_with_predicates(
            &document, "S", "Valid", &["QueueHead", "NoPending"],
        ).unwrap();
        let instance = model.bind(None, LIMIT).unwrap();
        let expected_head = if on { queued.first().copied() } else { Some(false) };
        let expected_pending = queued.is_empty();
        let value = sample(on, warm, devices, queued, flags);
        let run = instance.run(None, &[SessionCall::new("replace", [Binding::new("sampleValue", value.clone())])], LIMIT).unwrap();
        prop_assert!(run.failure.is_none());
        let destination = &run.prefix.steps[0].transition.destination;
        prop_assert_eq!(state_field(destination, "sample"), Some(&value));
        prop_assert_eq!(state_field(destination, "missing"), None);
        let Value::Record(fields) = state_field(destination, "sample").unwrap() else { unreachable!() };
        prop_assert_eq!(fields[4].map_entry(&Value::atom("Device", "second")), Some(&Value::Bool(flags[1])));
        prop_assert_eq!(fields[4].map_entry(&Value::atom("Shade", "second")), None);
        prop_assert!(instance.verify_prefix(&run.prefix, LIMIT).is_ok());
        let mut session = instance.open(LIMIT).unwrap();
        session.select_initial(&run.prefix.initial).unwrap();
        prop_assert!(!session.evaluate_named("QueueHead").unwrap());
        session.apply_to("replace", &[Binding::new("sampleValue", value)], destination).unwrap();
        prop_assert_eq!(session.evaluate_named("NoPending").unwrap(), expected_pending);
        match expected_head {
            Some(expected) => prop_assert_eq!(session.evaluate_named("QueueHead").unwrap(), expected),
            None => {
                let error = session.evaluate_named("QueueHead").unwrap_err();
                let empty_head = matches!(
                    error,
                    SessionError::Diagnostic(error)
                        if error.kind == DiagnosticKind::Evaluation && error.message.contains("EmptyHead")
                );
                prop_assert!(empty_head);
            }
        }
        prop_assert_eq!(&session.state().unwrap(), destination);
        prop_assert!(session.evaluate_named("Valid").unwrap());
    }
}

#[test]
fn named_predicates_share_the_session_allowance_and_require_explicit_preparation() {
    let document = prepare(TYPED).unwrap();
    for names in [&["Missing"][..], &["QueueHead", "QueueHead"][..]] {
        let error = SessionModel::prepare_with_predicates(&document, "S", "Valid", names)
            .err()
            .expect("unknown or repeated predicate");
        assert_eq!(error.kind, DiagnosticKind::Input);
    }
    let model =
        SessionModel::prepare_with_predicates(&document, "S", "Valid", &["QueueHead"]).unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let start = |limit| {
        let mut session = instance.open(limit).unwrap();
        session.select_unique_initial().unwrap();
        session
    };
    let full = start(LIMIT);
    let unknown = full.evaluate_named("NoPending").unwrap_err();
    assert!(
        matches!(unknown, SessionError::Diagnostic(error) if error.kind == DiagnosticKind::Input)
    );
    assert!(!full.evaluate_named("QueueHead").unwrap());
    let exact = full.work();
    let limited = start(exact - 1);
    let initial = limited.state().unwrap();
    assert!(matches!(
        limited.evaluate_named("QueueHead"),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Cutoff
    ));
    assert_eq!(limited.work(), exact - 1);
    assert_eq!(limited.state().unwrap(), initial);
    assert!(!start(exact).evaluate_named("QueueHead").unwrap());
}

#[test]
fn malformed_typed_values_do_not_apply() {
    let document = prepare(TYPED).unwrap();
    let model = SessionModel::prepare(&document, "S", "Valid").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let first = Value::atom("Device", "first");
    let Value::Record(fields) = sample(false, true, [false; 2], Vec::new(), [false; 2]) else {
        unreachable!()
    };
    for (index, replacement) in [
        (0, Value::Nat(0)),
        (1, Value::atom("Device", "first")),
        (2, Value::Set(vec![first.clone(), first.clone()])),
        (3, Value::Seq(vec![shade(false); 3])),
        (4, Value::Map(vec![(first, Value::Bool(true))])),
    ] {
        let mut malformed = fields.clone();
        malformed[index] = replacement;
        let run = instance
            .run(
                None,
                &[SessionCall::new(
                    "replace",
                    [Binding::new("sampleValue", Value::Record(malformed))],
                )],
                LIMIT,
            )
            .unwrap();
        assert!(run.prefix.steps.is_empty());
        assert!(matches!(
            run.failure.unwrap().error,
            SessionError::InvalidCall(_)
        ));
    }
}

#[test]
fn prefix_limit_keeps_exactly_the_checked_steps() {
    let document = prepare(CHOICE).unwrap();
    let model = SessionModel::prepare(&document, "S", "Off").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let calls = vec![SessionCall::new("stay", []); 4097];
    let mut run = instance.run(None, &calls, LIMIT).unwrap();
    assert_eq!(run.prefix.steps.len(), 4096);
    let failure = run.failure.unwrap();
    assert_eq!(failure.call, 4096);
    assert!(matches!(failure.error, SessionError::Diagnostic(error)
        if error.kind == DiagnosticKind::Cutoff && error.message.contains("4096")));
    assert!(instance.verify_prefix(&run.prefix, LIMIT).is_ok());
    run.prefix.steps.push(run.prefix.steps[0].clone());
    assert!(matches!(instance.verify_prefix(&run.prefix, LIMIT),
        Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Cutoff));
}

#[test]
fn borrowed_lookup_does_not_select_a_duplicate_or_drop_an_empty_value() {
    let empty = Value::Set(Vec::new());
    let field = Binding::new("rows", empty.clone());
    assert_eq!(
        state_field(std::slice::from_ref(&field), "rows"),
        Some(&empty)
    );
    assert_eq!(state_field(&[field.clone(), field], "rows"), None);
    let key = Value::atom("Device", "first");
    let repeated = Value::Map(vec![
        (key.clone(), Value::Bool(true)),
        (key.clone(), Value::Bool(false)),
    ]);
    assert_eq!(repeated.map_entry(&key), None);
}

#[path = "model_sessions/parcel_signatures.rs"]
mod parcel_signatures;
