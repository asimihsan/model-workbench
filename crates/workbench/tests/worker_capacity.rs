#![cfg(feature = "owned-structural-solver")]

use std::collections::BTreeSet;

use model_workbench::{
    Instance, Outcome, Value, check_instance, prepare,
    satisfiability::{
        OwnedStructuralAnswer as Answer, StructuralProofPhase as Phase, check_owned_verified,
        compile,
    },
};
use model_workbench_protocol::state_field;

const SOURCE: &str = include_str!("../../../examples/worker-capacity/worker_capacity.model");
const WORK_LIMIT: u64 = 50_000_000;

fn plan_counts(eligible: usize, local: usize) -> (usize, usize) {
    fn visit(eligible: usize, local: usize, used: u16, jobs_left: usize) -> (usize, usize) {
        if jobs_left == 0 {
            return (1, usize::from(used < (1 << local)));
        }
        let mut total = (0, 0);
        for worker in 0..eligible {
            let slot = 1 << worker;
            if used & slot == 0 {
                let (legal, local) = visit(eligible, local, used | slot, jobs_left - 1);
                total.0 += legal;
                total.1 += local;
            }
        }
        total
    }
    visit(eligible, local, 0, 7)
}

fn plan_is_local(instance: &Instance, eligible: usize, local: usize) -> bool {
    let set = |name| match state_field(&instance.bindings, name).unwrap() {
        Value::Set(items) => items,
        _ => panic!("expected {name} to be a set"),
    };
    let local_workers = set("local");
    let available = set("eligible");
    assert_eq!(local_workers.len(), local);
    assert_eq!(available.len(), eligible);

    let mut jobs = BTreeSet::new();
    let mut workers = BTreeSet::new();
    let mut entirely_local = true;
    for tuple in set("assignment") {
        let Value::Record(fields) = tuple else {
            panic!("assignment must contain pairs");
        };
        let [Value::Atom(job), worker @ Value::Atom(worker_atom)] = fields.as_slice() else {
            panic!("expected a job and worker");
        };
        assert_eq!(job.sort, "Job");
        assert_eq!(worker_atom.sort, "Worker");
        assert!(instance.scope["Job"].contains(&job.name));
        assert!(instance.scope["Worker"].contains(&worker_atom.name));
        assert!(jobs.insert(&job.name), "job assigned twice");
        assert!(workers.insert(&worker_atom.name), "worker slot used twice");
        assert!(available.contains(worker), "ineligible worker");
        entirely_local &= local_workers.contains(worker);
    }
    assert_eq!(jobs.len(), 7);
    entirely_local
}

#[test]
fn verified_capacity_check_distinguishes_borrowing_and_inconsistent_facts() {
    let document = prepare(SOURCE).unwrap();
    for (scenario, eligible, local, counts) in [
        ("BorrowAllowed", 8, 6, (40_320, 0)),
        ("LocalOnly", 6, 6, (0, 0)),
        ("EnoughCapacity", 8, 7, (40_320, 5_040)),
        ("AddCapacity", 7, 7, (5_040, 5_040)),
    ] {
        let property = "NoBorrowedWorker";
        assert_eq!(plan_counts(eligible, local), counts);
        let report = check_owned_verified(&document, scenario, property, WORK_LIMIT, true).unwrap();
        assert!(report.cutoff.is_none(), "incomplete result in {scenario}");
        let cutoff =
            check_owned_verified(&document, scenario, property, report.work_used() - 1, true)
                .unwrap();
        assert_eq!(cutoff.answer, Answer::Cutoff);
        assert!(cutoff.instance.is_none() && cutoff.contradiction.is_none());

        let phase = match report.answer {
            Answer::Violation { .. } if counts.0 > counts.1 => {
                let witness = report.instance.as_ref().unwrap();
                assert!(!plan_is_local(witness, eligible, local));
                assert_eq!(
                    check_instance(&document, scenario, property, witness, None)
                        .unwrap()
                        .outcome,
                    Outcome::Violation,
                );
                assert!(report.contradiction.is_none() && report.facts.is_none());
                continue;
            }
            Answer::NoAdmissibleConfiguration if counts.0 == 0 => {
                assert!(report.instance.is_none());
                Phase::Facts
            }
            Answer::Holds if counts.0 == counts.1 => {
                let witness = report.instance.as_ref().unwrap();
                assert!(plan_is_local(witness, eligible, local));
                assert_eq!(
                    check_instance(&document, scenario, property, witness, None)
                        .unwrap()
                        .outcome,
                    Outcome::Holds,
                );
                Phase::Target
            }
            ref answer => panic!("unexpected result in {scenario}: {answer:?}"),
        };

        let proof = report.contradiction.as_ref().unwrap();
        assert_eq!(proof.phase, phase);
        let formula = compile(&document, scenario, property).unwrap();
        let replay = formula
            .replay_proof(proof.artifact.as_deref().unwrap(), phase, WORK_LIMIT)
            .unwrap();
        assert_eq!(replay.used, report.proof_verification.unwrap().used);
    }
}

#[test]
fn adding_local_capacity_permits_a_local_plan_while_borrowing_remains_allowed() {
    let document = prepare(SOURCE).unwrap();
    let scenario = "EnoughCapacity";
    let property = "LocalPlan";
    let report = check_owned_verified(&document, scenario, property, WORK_LIMIT, true).unwrap();
    assert!(matches!(report.answer, Answer::Match { .. }));
    assert!(report.contradiction.is_none() && report.facts.is_none());
    let witness = report.instance.as_ref().unwrap();
    assert!(plan_is_local(witness, 8, 7));
    assert_eq!(
        check_instance(&document, scenario, property, witness, None)
            .unwrap()
            .outcome,
        Outcome::InstanceFound,
    );
    let cutoff =
        check_owned_verified(&document, scenario, property, report.work_used() - 1, true).unwrap();
    assert_eq!(cutoff.answer, Answer::Cutoff);
    assert!(cutoff.instance.is_none() && cutoff.contradiction.is_none());
}
