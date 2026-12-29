use super::*;
use crate::{Action, Read, Step, Template};
use proptest::prelude::*;

fn literal(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}

fn delivery(
    reset: bool,
    all_initial: bool,
    fairness: Option<FairnessKind>,
    unanswered_second: bool,
) -> (CheckedTemplate, TemporalQuery) {
    let done = Expr::Read(Read::Current(0));
    let not_done = Expr::Not(Box::new(done.clone()));
    let mut actions = vec![Action {
        name: "deliver".into(),
        parameters: vec![],
        step: Step::Update {
            guard: Expr::And(vec![Expr::Read(Read::Constant(0)), not_done.clone()]),
            writes: vec![(0, literal(true))],
        },
    }];
    if reset {
        actions.push(Action {
            name: "reset".into(),
            parameters: vec![],
            step: Step::Update {
                guard: done.clone(),
                writes: vec![(0, literal(false))],
            },
        });
    }
    let model = Template {
        constants: vec![(Sort::Bool, None)],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: if all_initial {
            literal(true)
        } else {
            not_done.clone()
        },
        actions,
    }
    .check()
    .unwrap();
    let query = TemporalQuery {
        responses: vec![Response {
            binders: vec![Sort::Bool],
            trigger: Expr::And(vec![Expr::Read(Read::Constant(0)), not_done]),
            response: if unanswered_second {
                Expr::And(vec![
                    done,
                    Expr::Not(Box::new(Expr::Read(Read::Binding(0)))),
                ])
            } else {
                done
            },
        }],
        fairness: fairness
            .map(|kind| Fairness {
                kind,
                binders: vec![],
                action: 0,
                arguments: vec![],
            })
            .into_iter()
            .collect(),
    };
    (model, query)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn named_trigger_absence_agrees_with_a_fixed_atom_mask(
        active in proptest::collection::vec(any::<bool>(), 1..=8),
    ) {
        let model = Template {
            constants: vec![],
            variables: vec![Sort::Bool],
            facts: vec![],
            init: Expr::Read(Read::Current(0)),
            actions: vec![],
        }.check().unwrap();
        let binder = Sort::Atom { name: "Entity".into(), size: active.len() };
        let atom = |index| Value::Atom("Entity".into(), index);
        let trigger = Expr::Or(active.iter().enumerate().filter(|&(_, active)| *active)
            .map(|(index, _)| Expr::Eq(
                Box::new(Expr::Read(Read::Binding(0))),
                Box::new(Expr::Literal(binder.clone(), atom(index))),
            )).collect());
        let query = TemporalQuery {
            responses: vec![Response {
                binders: vec![binder],
                trigger,
                response: literal(true),
            }],
            fairness: vec![],
        };
        let expected: Vec<_> = active.iter().enumerate().filter(|&(_, active)| !active)
            .map(|(index, _)| AtomTriggerAbsence { clause: 0, atom: atom(index) }).collect();
        let full = model.run_temporal(&query, &Meter::new(None));
        prop_assert_eq!(&full.verdict, &TemporalVerdict::Holds);
        prop_assert!(full.stats.work <= 1_000);
        for cap in 0..=full.stats.work {
            let (ordinary, coverage) =
                model.run_temporal_with_coverage(&query, None, &Meter::new(Some(cap)));
            let (observed, scans, examples) = model.run_temporal_with_atom_trigger_absences(
                &query, None, &Meter::new(Some(cap)),
            );
            prop_assert_eq!(&observed.verdict, &ordinary.verdict);
            prop_assert_eq!(&observed.stats, &ordinary.stats);
            prop_assert_eq!(&scans, &coverage);
            if cap == full.stats.work {
                prop_assert_eq!(&examples, &expected);
            } else {
                prop_assert!(examples.is_empty(), "cap {}", cap);
            }
        }
    }

    #[test]
    fn temporal_progress_preserves_verdict_and_work_at_every_small_budget(
        reset in any::<bool>(),
        all_initial in any::<bool>(),
        fairness in prop_oneof![
            Just(None),
            Just(Some(FairnessKind::Weak)),
            Just(Some(FairnessKind::Strong)),
        ],
        unanswered_second in any::<bool>(),
        pinned in proptest::option::of(any::<bool>()),
    ) {
        let (model, query) = delivery(reset, all_initial, fairness, unanswered_second);
        let pin = pinned.map(|enabled| [Value::Bool(enabled)]);
        let pin = pin.as_ref().map(|values| values.as_slice());
        let ordinary = |meter: &Meter| match pin {
            Some(values) => model.run_temporal_pinned(&query, values, meter),
            None => model.run_temporal(&query, meter),
        };
        let full = ordinary(&Meter::new(None));
        prop_assert!(full.stats.work <= 1_000);
        for cap in 0..=full.stats.work {
            let expected = ordinary(&Meter::new(Some(cap)));
            let (observed, phase) =
                model.run_temporal_with_progress(&query, pin, &Meter::new(Some(cap)));
            prop_assert_eq!(&observed.verdict, &expected.verdict, "cap {}", cap);
            prop_assert_eq!(observed.stats, expected.stats, "cap {}", cap);
            prop_assert_eq!(observed.instances, expected.instances, "cap {}", cap);
            prop_assert_eq!(observed.constants, expected.constants, "cap {}", cap);
            prop_assert_eq!(observed.fair_instances, expected.fair_instances, "cap {}", cap);
            prop_assert!(phase.is_none() || observed.verdict == TemporalVerdict::Cutoff);
        }
    }
}

#[test]
fn atom_examples_skip_tuple_bindings_and_retain_clause_positions() {
    let model = Template {
        constants: vec![],
        variables: vec![Sort::Bool],
        facts: vec![],
        init: Expr::Read(Read::Current(0)),
        actions: vec![],
    }
    .check()
    .unwrap();
    let atom = Sort::Atom {
        name: "Entity".into(),
        size: 2,
    };
    let query = TemporalQuery {
        responses: [vec![atom.clone(), atom.clone()], vec![atom]]
            .into_iter()
            .map(|binders| Response {
                binders,
                trigger: literal(false),
                response: literal(true),
            })
            .collect(),
        fairness: vec![],
    };
    let (result, coverage, examples) =
        model.run_temporal_with_atom_trigger_absences(&query, None, &Meter::new(None));
    assert_eq!(result.verdict, TemporalVerdict::Holds);
    assert_eq!(coverage.responses[0].no_trigger, 4);
    assert_eq!(coverage.responses[1].no_trigger, 2);
    assert_eq!(
        examples,
        [0, 1].map(|index| AtomTriggerAbsence {
            clause: 1,
            atom: Value::Atom("Entity".into(), index),
        })
    );
    let (stopped, _, examples) = model.run_temporal_with_atom_trigger_absences(
        &query,
        None,
        &Meter::new(Some(result.stats.work - 1)),
    );
    assert_eq!(stopped.verdict, TemporalVerdict::Cutoff);
    assert!(examples.is_empty());
}

#[test]
fn observes_graph_fairness_and_second_response_grounding_without_stale_phases() {
    use TemporalCutoffPhase::{
        FairScc, Fairness as FairnessPhase, GraphConstruction, ResponseScan, SuffixReachability,
        Witness,
    };

    let (model, query) = delivery(false, false, Some(FairnessKind::Weak), true);
    let full = model.run_temporal(&query, &Meter::new(None));
    let TemporalVerdict::Violation(lasso) = &full.verdict else {
        panic!("expected the second grounding to fail");
    };
    assert_eq!(lasso.bindings, [Value::Bool(true)]);

    let mut first_graph = false;
    let mut between_instances = false;
    let mut second_phases = Vec::new();
    for cap in 0..full.stats.work {
        let (partial, phase) =
            model.run_temporal_with_progress(&query, None, &Meter::new(Some(cap)));
        assert_eq!(partial.verdict, TemporalVerdict::Cutoff, "cap {cap}");
        if partial.instances.admissible == 1 && phase == Some(GraphConstruction) {
            assert!(!phase.unwrap().graph_complete());
            first_graph = true;
        }
        if partial.instances.initialized == 1 && phase.is_none() {
            between_instances = true;
        }
        if partial.instances.admissible == 2 {
            let phase = phase.expect("known active phase in the second instance");
            if second_phases.last().copied() != Some(phase) {
                second_phases.push(phase);
            }
            if phase.graph_complete() {
                // One reachable state from the first instance, two from the second.
                assert_eq!(partial.stats.states, 3);
                assert_eq!(partial.stats.named_edges, 1);
            }
        }
    }
    assert!(first_graph);
    assert!(between_instances);
    assert_eq!(
        second_phases,
        [
            GraphConstruction,
            FairnessPhase,
            ResponseScan,
            SuffixReachability,
            FairScc,
            ResponseScan,
            SuffixReachability,
            FairScc,
            Witness,
        ]
    );

    let (exact, phase) =
        model.run_temporal_with_progress(&query, None, &Meter::new(Some(full.stats.work)));
    assert_eq!(exact.verdict, full.verdict);
    assert_eq!(phase, None);
}

#[test]
fn diagnosis_during_setup_has_no_progress_phase() {
    let (model, query) = delivery(false, false, Some(FairnessKind::Weak), true);
    let (report, phase) = model.run_temporal_with_progress(&query, Some(&[]), &Meter::new(None));
    assert_eq!(
        report.verdict,
        TemporalVerdict::Invalid(Diagnostic::InvalidPinnedConstants)
    );
    assert_eq!(phase, None);
}
