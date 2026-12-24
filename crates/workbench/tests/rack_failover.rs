use model_workbench::{
    Atom, Binding, CheckOptions, DiagnosticKind, GenerationEngine, GenerationMode, Instance,
    Outcome, Value, check, check_instance, check_with_options, encode_trace, prepare, replay,
};

#[path = "fixtures/rack_oracle.rs"]
mod oracle;
use oracle::{Placement, placements};

const MODEL: &str = include_str!("../../../examples/rack-failover/rack_failover.model");
const JOBS: [&str; 3] = ["j0", "j1", "j2"];
const HOSTS: [&str; 3] = ["h0", "h1", "h2"];
const RACKS: [&str; 2] = ["A", "B"];

fn atom(sort: &str, name: &str) -> Value {
    Value::Atom(Atom {
        sort: sort.into(),
        name: name.into(),
    })
}

fn binding(name: &str, value: Value) -> Binding {
    Binding {
        name: name.into(),
        value,
    }
}

fn instance(placement: Placement, guarded: bool) -> Instance {
    let map = |values: [usize; 3]| {
        Value::Map(
            JOBS.into_iter()
                .zip(values)
                .map(|(job, host)| (atom("Job", job), atom("Host", HOSTS[host])))
                .collect(),
        )
    };
    Instance {
        scope: [
            ("Job".into(), JOBS.into_iter().map(String::from).collect()),
            ("Host".into(), HOSTS.into_iter().map(String::from).collect()),
            ("Rack".into(), RACKS.into_iter().map(String::from).collect()),
        ]
        .into(),
        bindings: vec![
            binding("primary", map(placement.primary)),
            binding("standby", map(placement.standby)),
            binding(
                "rackOf",
                Value::Map(
                    HOSTS
                        .into_iter()
                        .zip(["A", "A", "B"])
                        .map(|(host, rack)| (atom("Host", host), atom("Rack", rack)))
                        .collect(),
                ),
            ),
            binding("guarded", Value::Bool(guarded)),
        ],
    }
}

#[test]
fn rack_placements_match_the_729_candidate_oracle_and_replay() {
    let document = prepare(MODEL).unwrap();
    let mut admitted = Vec::new();
    let mut failures = Vec::new();
    let mut safe = Vec::new();
    let mut guarded = Vec::new();
    let expected: Vec<_> = placements()
        .filter(|candidate| candidate.admitted())
        .collect();
    let expected_safe: Vec<_> = expected
        .iter()
        .copied()
        .filter(|candidate| candidate.survives_rack_a())
        .collect();
    let expected_failures: Vec<_> = expected
        .iter()
        .copied()
        .filter(|candidate| !candidate.survives_rack_a())
        .collect();
    assert_eq!(placements().count(), 729);
    assert_eq!(
        (expected.len(), expected_failures.len(), expected_safe.len()),
        (48, 36, 12)
    );

    for candidate in placements() {
        let pin = instance(candidate, false);
        match check_instance(&document, "permissive", "Available", &pin, None) {
            Err(error) => {
                assert_eq!(
                    error.kind,
                    DiagnosticKind::NoInstance,
                    "{candidate:?}: {error}"
                );
            }
            Ok(report) => {
                admitted.push(candidate);
                match report.outcome {
                    Outcome::Violation => {
                        failures.push(candidate);
                        assert_eq!(report.instance.as_ref(), Some(&pin));
                        let witness = report.witness.as_ref().unwrap();
                        assert_eq!(witness.initial, [binding("failed", Value::Set(Vec::new()))]);
                        let [step] = witness.steps.as_slice() else {
                            panic!("{candidate:?} needs a one-step rack outage");
                        };
                        assert_eq!(step.action, "outage");
                        assert_eq!(step.arguments, [binding("r", atom("Rack", "A"))]);
                        assert_eq!(
                            step.destination,
                            [binding("failed", Value::Set(vec![atom("Rack", "A")]))]
                        );
                        let replayed =
                            replay(&document, &encode_trace(&report).unwrap(), None).unwrap();
                        assert_eq!(&replayed.witness, witness);
                        assert_eq!(replayed.instance, pin);
                    }
                    Outcome::Holds => {
                        safe.push(candidate);
                        assert_eq!(report.stats.states, 3);
                    }
                    other => panic!("{candidate:?}: unexpected verdict {other:?}"),
                }
            }
        }
        let pin = instance(candidate, true);
        match check_instance(&document, "guarded", "Available", &pin, None) {
            Err(error) => assert_eq!(
                error.kind,
                DiagnosticKind::NoInstance,
                "{candidate:?}: {error}"
            ),
            Ok(report) => {
                assert_eq!(report.outcome, Outcome::Holds, "{candidate:?}");
                assert_eq!(report.stats.states, 3);
                guarded.push(candidate);
            }
        }
    }
    assert_eq!(admitted, expected);
    assert_eq!(failures, expected_failures);
    assert_eq!(safe, expected_safe);
    assert_eq!(guarded, expected_safe);

    let mut traces = Vec::new();
    let expected_instance = instance(expected_failures[0], false);
    for generation in [GenerationMode::Generic, GenerationMode::Auto] {
        let first = check_with_options(
            &document,
            "permissive",
            "Available",
            &CheckOptions {
                generation,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(first.outcome, Outcome::Violation);
        assert_eq!(first.instance.as_ref(), Some(&expected_instance));
        let trace = encode_trace(&first).unwrap();
        let replayed = replay(&document, &trace, None).unwrap();
        assert_eq!(replayed.instance, expected_instance);
        assert_eq!(Some(&replayed.witness), first.witness.as_ref());
        traces.push(trace);
    }
    assert_eq!(traces[0], traces[1]);
}

#[test]
fn names_distinguish_same_rack_hosts_even_when_both_placements_survive() {
    let document = prepare(MODEL).unwrap();
    let original = Placement {
        primary: [0, 1, 2],
        standby: [2, 2, 0],
    };
    let swap = |host| match host {
        0 => 1,
        1 => 0,
        host => host,
    };
    let swapped = Placement {
        primary: original.primary.map(swap),
        standby: original.standby.map(swap),
    };
    for (placement, outcome) in [
        (original, Outcome::InstanceFound),
        (swapped, Outcome::InstanceNotFound),
    ] {
        let pin = instance(placement, false);
        assert_eq!(
            check_instance(&document, "permissive", "Available", &pin, None)
                .unwrap()
                .outcome,
            Outcome::Holds
        );
        assert_eq!(
            check_instance(&document, "permissive", "FirstPrimaryOnH0", &pin, None)
                .unwrap()
                .outcome,
            outcome
        );
    }

    let guarded = check(&document, "guarded", "Available", None).unwrap();
    assert_eq!(guarded.outcome, Outcome::Holds);
    assert_eq!(guarded.stats.admissible_instances, 12);
}

#[test]
fn static_rack_late_match_and_exhaustion_respect_generation_budget() {
    let declarations = r#"
  predicate LatePlacement = primary[j0] == h2 and standby[j0] == h1
  predicate SameHost = primary[j0] == standby[j0]

  find instance LatePlacement in permissive
  find instance LatePlacement in guarded
  find instance SameHost in permissive
  find instance SameHost in guarded
"#;
    let (model, trailing) = MODEL.rsplit_once('}').unwrap();
    assert!(trailing.trim().is_empty());
    let document = prepare(&format!("{model}{declarations}}}")).unwrap();

    for (scenario, guarded) in [("permissive", false), ("guarded", true)] {
        let expected: Vec<_> = placements()
            .filter(|candidate| candidate.admitted() && (!guarded || candidate.survives_rack_a()))
            .collect();
        let later = expected
            .iter()
            .position(|candidate| candidate.primary[0] == 2 && candidate.standby[0] == 1)
            .unwrap();
        assert!(later > 0);
        let late_instance = instance(expected[later], guarded);

        for generation in [GenerationMode::Generic, GenerationMode::Auto] {
            for (property, outcome, instance, admitted) in [
                (
                    "LatePlacement",
                    Outcome::InstanceFound,
                    Some(&late_instance),
                    later + 1,
                ),
                ("SameHost", Outcome::InstanceNotFound, None, expected.len()),
            ] {
                let check = |work_limit| {
                    check_with_options(
                        &document,
                        scenario,
                        property,
                        &CheckOptions {
                            generation,
                            work_limit,
                            ..Default::default()
                        },
                    )
                    .unwrap()
                };
                let report = check(None);
                assert_eq!(report.engine, GenerationEngine::Generic);
                assert_eq!(report.outcome, outcome);
                assert_eq!(report.instance.as_ref(), instance);
                assert_eq!(report.stats.admissible_instances, admitted as u64);
                assert_eq!(report.stats.transition_work, 0);

                let limit = report.stats.work.checked_sub(1).unwrap();
                let cutoff = check(Some(limit));
                assert_eq!(cutoff.outcome, Outcome::Cutoff);
                assert!(cutoff.instance.is_none());
                assert_eq!(cutoff.stats.work, limit);
                assert_eq!(cutoff.stats.structural_work, limit);
                assert_eq!(check(Some(report.stats.work)).outcome, outcome);
            }
        }
    }
}
