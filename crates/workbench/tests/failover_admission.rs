#![cfg(feature = "owned-structural-solver")]

use model_workbench::{
    Instance, Outcome, Value, check_instance, prepare,
    satisfiability::{
        OwnedStructuralAnswer as Answer, StructuralProofPhase as Phase, check_owned_verified,
        compile,
    },
};
use model_workbench_protocol::state_field;

const SOURCE: &str = include_str!("../../../examples/failover-admission/failover_admission.model");
const SERVICES: [&str; 10] = ["a0", "a1", "a2", "a3", "a4", "b0", "b1", "b2", "b3", "b4"];
const WORKERS: [&str; 14] = [
    "e0", "e1", "e2", "e3", "e4", "w0", "w1", "w2", "w3", "w4", "w5", "r0", "r1", "r2",
];
const RESERVES: usize = 0b111 << 11;
const EAST: usize = 0b1_1111;
const WEST: usize = 0b11_1111 << 5;
const WORK_LIMIT: u64 = 50_000_000;

#[derive(Clone, Copy)]
struct Capacity {
    healthy: usize,
    standby: bool,
    rezone: bool,
}

impl Capacity {
    fn allowed(self, service: usize) -> usize {
        let local = if service < 4 || (service == 4 && !self.rezone) {
            EAST
        } else {
            WEST
        };
        (local | if self.standby { RESERVES } else { 0 }) & self.healthy
    }

    // Count distinct assignments with a used-slot mask. This oracle models
    // the two eligibility pools directly, without Workbench's relations.
    fn plans(self) -> usize {
        let mut counts = vec![0; 1 << WORKERS.len()];
        counts[0] = 1;
        for service in 0..SERVICES.len() {
            let mut next = vec![0; counts.len()];
            for (used, count) in counts.into_iter().enumerate().filter(|(_, n)| *n > 0) {
                let free = self.allowed(service) & !used;
                for worker in 0..WORKERS.len() {
                    let slot = 1 << worker;
                    if free & slot != 0 {
                        next[used | slot] += count;
                    }
                }
            }
            counts = next;
        }
        counts.into_iter().sum()
    }

    fn inspect(self, instance: &Instance) -> bool {
        assert_eq!(instance.scope["Service"], SERVICES);
        // Named scope lists are canonicalized by the engine.
        let mut workers = instance.scope["Worker"].clone();
        workers.sort();
        let mut expected = WORKERS;
        expected.sort();
        assert_eq!(workers, expected);
        let Value::Set(pairs) = state_field(&instance.bindings, "assignment").unwrap() else {
            panic!("expected assignment relation");
        };
        let mut occupied = 0;
        let mut assigned = 0;
        for pair in pairs {
            let Value::Record(fields) = pair else {
                panic!("expected service and worker")
            };
            let [Value::Atom(service), Value::Atom(worker)] = fields.as_slice() else {
                panic!("expected typed worker assignment");
            };
            assert_eq!((&*service.sort, &*worker.sort), ("Service", "Worker"));
            let s = SERVICES
                .iter()
                .position(|name| *name == service.name)
                .unwrap();
            let w = WORKERS
                .iter()
                .position(|name| *name == worker.name)
                .unwrap();
            assert_eq!(assigned & (1 << s), 0, "service assigned twice");
            assert_eq!(occupied & (1 << w), 0, "worker assigned twice");
            assert_ne!(
                self.allowed(s) & (1 << w),
                0,
                "worker unavailable to service"
            );
            assigned |= 1 << s;
            occupied |= 1 << w;
        }
        assert_eq!(assigned, (1 << SERVICES.len()) - 1);
        occupied & RESERVES != 0
    }
}

#[test]
fn zone_eligibility_can_exhaust_local_capacity_despite_a_spare_worker() {
    let document = prepare(SOURCE).unwrap();
    let normal = Capacity {
        healthy: EAST | (WEST & !(1 << 10)),
        standby: true,
        rezone: false,
    };
    let outage = Capacity {
        healthy: (EAST & !(1 << 4)) | WEST | RESERVES,
        ..normal
    };
    let local = Capacity {
        standby: false,
        ..outage
    };
    let rezone = Capacity {
        rezone: true,
        ..local
    };
    assert_eq!(
        (local.healthy & !RESERVES).count_ones() as usize,
        SERVICES.len()
    );
    assert_eq!(normal.plans(), 14_400);
    assert_eq!(local.plans(), 0);
    assert_eq!(rezone.plans(), 17_280);
    assert_eq!(outage.plans(), 6_566_400);

    for (scenario, property, capacity, outcome, contradiction) in [
        (
            "Normal",
            "Feasible",
            normal,
            Some(Outcome::InstanceFound),
            None,
        ),
        (
            "Normal",
            "NoStandby",
            normal,
            Some(Outcome::Holds),
            Some(Phase::Target),
        ),
        (
            "Outage",
            "Feasible",
            outage,
            Some(Outcome::InstanceFound),
            None,
        ),
        (
            "Outage",
            "LocalPlan",
            outage,
            Some(Outcome::InstanceNotFound),
            Some(Phase::Target),
        ),
        (
            "Outage",
            "NoStandby",
            outage,
            Some(Outcome::Violation),
            None,
        ),
        ("LocalOnly", "Feasible", local, None, Some(Phase::Facts)),
        (
            "Rezone",
            "Feasible",
            rezone,
            Some(Outcome::InstanceFound),
            None,
        ),
        (
            "Rezone",
            "NoStandby",
            rezone,
            Some(Outcome::Holds),
            Some(Phase::Target),
        ),
    ] {
        let report = check_owned_verified(&document, scenario, property, WORK_LIMIT, true).unwrap();
        assert!(
            report.cutoff.is_none(),
            "{scenario}/{property}: {:?}",
            report.cutoff
        );
        let observed = match report.answer {
            Answer::Match { .. } => Some(Outcome::InstanceFound),
            Answer::NoMatch => Some(Outcome::InstanceNotFound),
            Answer::Violation { .. } => Some(Outcome::Violation),
            Answer::Holds => Some(Outcome::Holds),
            Answer::NoAdmissibleConfiguration => None,
            answer => panic!("unexpected outcome {scenario}/{property}: {answer:?}"),
        };
        assert_eq!(observed, outcome, "{scenario}/{property}");
        assert_eq!(
            report.contradiction.as_ref().map(|proof| proof.phase),
            contradiction
        );
        assert_eq!(
            report.instance.is_some(),
            outcome.is_some(),
            "{scenario}/{property}"
        );
        if let Some(instance) = &report.instance {
            let uses_standby = capacity.inspect(instance);
            let check = check_instance(&document, scenario, property, instance, None).unwrap();
            assert_eq!(Some(check.outcome), outcome);
            assert_eq!(uses_standby, scenario == "Outage");
        }
        if let Some(proof) = &report.contradiction {
            let limited =
                check_owned_verified(&document, scenario, property, report.work_used() - 1, true)
                    .unwrap();
            assert_eq!(limited.answer, Answer::Cutoff);
            assert!(limited.contradiction.is_none());
            let formula = compile(&document, scenario, property).unwrap();
            formula
                .replay_proof(proof.artifact.as_deref().unwrap(), proof.phase, WORK_LIMIT)
                .unwrap();
        }
    }
}
