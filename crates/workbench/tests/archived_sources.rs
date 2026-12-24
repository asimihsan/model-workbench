//! Historical source bytes remain replayable after primitive migration.
use model_workbench::{DiagnosticKind, check, prepare, replay};
const OLD: &str = include_str!("../../../examples/archive/legacy/packages.model");
const NEW: &str = include_str!("../../../examples/pip/packages.model");
const TRACE: &[u8] = include_bytes!("../../../examples/archive/legacy/packages.trace.json");
#[test]
fn original_trace_replays_at_its_recorded_budget_and_rejects_migrated_source() {
    let old = prepare(OLD).unwrap();
    let replayed = replay(&old, TRACE, Some(1_398)).unwrap();
    assert_eq!(replayed.work, 1_398);
    eprintln!("archived package replay work={}", replayed.work);
    assert_eq!(
        replay(&old, TRACE, Some(replayed.work)).unwrap().witness,
        replayed.witness
    );
    assert_eq!(
        replay(&old, TRACE, Some(1_397)).unwrap_err().kind,
        DiagnosticKind::Cutoff
    );
    assert_eq!(
        replay(&prepare(NEW).unwrap(), TRACE, None)
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay
    );
    for (old, new, scenario, property) in [
        (OLD, NEW, "guarded", "InstalledDependencies"),
        (
            include_str!("../../../examples/archive/legacy/rack_failover.model"),
            include_str!("../../../examples/rack-failover/rack_failover.model"),
            "guarded",
            "Available",
        ),
        (
            include_str!("../../../examples/archive/legacy/rack_failover.model"),
            include_str!("../../../examples/rack-failover/rack_failover.model"),
            "permissive",
            "Available",
        ),
    ] {
        let before = check(&prepare(old).unwrap(), scenario, property, None).unwrap();
        let after = check(&prepare(new).unwrap(), scenario, property, None).unwrap();
        assert_eq!(before.outcome, after.outcome);
        assert_eq!(before.stats.states, after.stats.states);
        assert_eq!(before.stats.named_edges, after.stats.named_edges);
        assert_eq!(
            before.stats.admissible_instances,
            after.stats.admissible_instances
        );
    }
}
