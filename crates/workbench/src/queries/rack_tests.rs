use std::ops::ControlFlow;

use model_workbench_core as core;

use crate::{
    DEFAULT_WORK_LIMIT,
    elaborate::{SelectedQuery, elaborate},
    prepare,
};

#[path = "../../tests/fixtures/rack_oracle.rs"]
mod oracle;
use oracle::{Placement, placements};

const MODEL: &str = include_str!("../../../../examples/rack-failover/rack_failover.model");

fn placement(values: &[core::Value]) -> Placement {
    let map = |value: &core::Value| {
        let core::ValueRef::Map(entries) = value.kind() else {
            panic!("expected placement map")
        };
        let mut hosts = [usize::MAX; 3];
        for (job, host) in entries {
            let (core::ValueRef::Atom(job_sort, job), core::ValueRef::Atom(host_sort, host)) =
                (job.kind(), host.kind())
            else {
                panic!("expected placement atoms")
            };
            assert_eq!(job_sort.as_ref(), "Job");
            assert_eq!(host_sort.as_ref(), "Host");
            hosts[job] = host;
        }
        hosts
    };
    Placement {
        primary: map(&values[0]),
        standby: map(&values[1]),
    }
}

#[test]
fn generated_rack_instances_preserve_exact_order_and_named_placements() {
    let document = prepare(MODEL).unwrap();
    for (scenario, guarded) in [("permissive", false), ("guarded", true)] {
        let expected: Vec<_> = placements()
            .filter(|p| p.admitted() && (!guarded || p.survives_rack_a()))
            .collect();
        assert_eq!(expected.len(), if guarded { 12 } else { 48 });
        for mode in [core::GenerationMode::Generic, core::GenerationMode::Auto] {
            let mut selected = elaborate(document.tree.root(), scenario, "Available").unwrap();
            let SelectedQuery::Behavior { model, .. } = &mut selected.plan else {
                panic!("expected a behavior query")
            };
            let meter = core::Meter::new(Some(DEFAULT_WORK_LIMIT));
            // Rack has no unfixed acyclic relation for Auto to specialize.
            assert!(!model.set_generation(mode, &meter).unwrap());
            let mut generated = Vec::new();
            let flow = model
                .visit_admissible(&meter, |values| {
                    generated.push(placement(values));
                    Ok(ControlFlow::<()>::Continue(()))
                })
                .unwrap();
            assert_eq!(flow, ControlFlow::Continue(()), "{scenario} {mode:?}");
            assert_eq!(generated, expected, "{scenario} {mode:?}");
        }
    }
}
