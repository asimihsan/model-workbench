//! Deterministic source workloads run through the production facade.
use model_workbench::{CanonicalRows, CheckOptions, Outcome};

mod authorization;

pub const IDS: &[&str] = &[
    "map-record-toggle4",
    "map-set-toggle4",
    "set-toggle4",
    "set-toggle8",
    "packages3",
    "packages3-structural",
    "packages3-inferred-structural",
    "packages3-representatives",
    "packages4-structural",
    "packages4-representatives",
    "rollback-fifo",
    "rollback-reordered",
    "lock2-relational",
    "lock4-relational",
    "lock6-relational",
    "lock8-relational",
    "lock2-update",
    "lock4-update",
    "lock6-update",
    "lock8-update",
    "lock-weak-progress",
    "lock-strong-progress",
    "retry-strong",
    "rack-guarded",
    "startup-dags",
    "startup-live",
    "fencing-safe",
    "fencing-lease-only",
    "fencing-volatile",
    "quorums-disjoint",
    "quorums-robust",
    "quorums-permissive",
    "quorums-safe",
    "two-phase-commit2",
    "two-phase-commit4",
    "workshop-claims-safe",
    "durable-inbox-safe",
    "roles-baseline",
    "roles-sparse-admission",
    "roles-dense-admission",
    "roles-pinned",
    "roles-admission-only",
    "roles-dense-admission-only",
    "roles-joinable",
    "roles-early",
    "roles-late",
];

pub struct Workload {
    pub id: String,
    pub source: String,
    pub scenario: &'static str,
    pub property: &'static str,
    pub options: CheckOptions,
    pub pin_property: Option<&'static str>,
    expected: Vec<Outcome>,
    complete_counts: Option<(u64, u64)>,
    instances: Option<u64>,
}

impl Workload {
    pub fn load(id: &str, work_limit: Option<u64>) -> Result<Self, String> {
        let mut item = Self {
            id: id.to_owned(),
            source: String::new(),
            scenario: "",
            property: "",
            options: CheckOptions::default(),
            pin_property: None,
            expected: vec![],
            complete_counts: None,
            instances: None,
        };
        match id {
            "map-record-toggle4" | "map-set-toggle4" | "set-toggle4" | "set-toggle8" => {
                item.source = match id {
                    "map-record-toggle4" => {
                        include_str!("../models/map_record_toggle.model").into()
                    }
                    "map-set-toggle4" => include_str!("../models/map_set_toggle.model").into(),
                    _ => include_str!("../models/set_toggle.model").into(),
                };
                if id == "set-toggle8" {
                    item.source = item.source.replace("A, B, C, D", "A, B, C, D, E, F, G, H");
                }
                item.scenario = "S";
                item.property = "TypedState";
                item.expected = vec![Outcome::Holds];
                item.complete_counts = Some(if id == "set-toggle8" {
                    (256, 2048)
                } else {
                    (16, 64)
                });
            }
            "two-phase-commit2" | "two-phase-commit4" => {
                item.source =
                    include_str!("../../../examples/two-phase-commit/two_phase_commit.model")
                        .into();
                if id.ends_with('4') {
                    item.source = item.source.replace("exactly 2", "exactly 4");
                }
                item.scenario = "Safe";
                item.property = "Consistent";
                item.expected = vec![Outcome::Holds];
                item.complete_counts = Some(if id.ends_with('4') {
                    (1568, 7393)
                } else {
                    (56, 141)
                });
            }
            "workshop-claims-safe" => {
                item.source =
                    include_str!("../../../examples/workshop-claims/workshop_claims.model").into();
                item.scenario = "SafeDesk";
                item.property = "OneVisitPerClaim";
                item.expected = vec![Outcome::Holds];
                item.complete_counts = Some((34, 51));
            }
            "durable-inbox-safe" => {
                item.source =
                    include_str!("../../../examples/durable-inbox/durable_inbox.model").into();
                item.scenario = "Safe";
                item.property = "AtMostOnce";
                item.expected = vec![Outcome::Holds];
                item.complete_counts = Some((60, 176));
            }
            "packages3" => {
                item.source = include_str!("../../../examples/pip/packages.model").into();
                item.scenario = "guarded";
                item.property = "InstalledDependencies";
                item.expected = vec![Outcome::Holds];
                item.complete_counts = Some((672, 1200));
                item.instances = Some(144);
            }
            "packages3-structural"
            | "packages3-inferred-structural"
            | "packages3-representatives"
            | "packages4-structural"
            | "packages4-representatives" => {
                item.scenario = if id == "packages3-inferred-structural" {
                    "inferred"
                } else {
                    "guarded"
                };
                item.source = package_source(
                    if id.starts_with("packages4") { 4 } else { 3 },
                    item.scenario,
                );
                item.property = "NoCatalog";
                item.options.work_limit = Some(1_000_000_000);
                item.expected = vec![Outcome::InstanceNotFound];
                let representatives = id.ends_with("representatives");
                if representatives {
                    item.options.symmetry = Some(CanonicalRows {
                        keys: vec!["name".into(), "version".into()],
                    });
                }
                item.instances = Some(match (id.starts_with("packages4"), representatives) {
                    (false, false) => 144,
                    (false, true) => 24,
                    (true, false) => 28_008,
                    (true, true) => 1_167,
                });
            }
            "rollback-fifo" | "rollback-reordered" => {
                item.source = include_str!("../../../examples/rollback/rollback.model").into();
                item.property = "ConvergedWhenQuiescent";
                item.scenario = if id.ends_with("fifo") {
                    "fifo"
                } else {
                    "reorderable"
                };
                item.expected = vec![if id.ends_with("fifo") {
                    Outcome::Holds
                } else {
                    Outcome::Violation
                }];
            }
            "lock-weak-progress" | "lock-strong-progress" => {
                item.source = include_str!("../../../examples/fair-lock/fair_lock.model").into();
                item.property = "NoStarvation";
                item.scenario = if id == "lock-weak-progress" {
                    "Weak"
                } else {
                    "Strong"
                };
                item.expected = vec![if item.scenario == "Weak" {
                    Outcome::Violation
                } else {
                    Outcome::Holds
                }];
                item.complete_counts = Some((8, 14));
            }
            "retry-strong" => {
                item.source = include_str!("../../../examples/retry-ack/retry_ack.model").into();
                item.scenario = "Strong";
                item.property = "EventuallyAcked";
                item.expected = vec![Outcome::Holds];
                item.complete_counts = Some((15, 22));
            }
            "rack-guarded" => {
                item.source =
                    include_str!("../../../examples/rack-failover/rack_failover.model").into();
                item.scenario = "guarded";
                item.property = "Available";
                item.expected = vec![Outcome::Holds];
                item.instances = Some(12);
            }
            "startup-dags" | "startup-live" => {
                item.source = include_str!("../../../examples/startup/startup.model").into();
                item.scenario = "Fair";
                if id == "startup-dags" {
                    item.property = "NoGraph";
                    item.expected = vec![Outcome::InstanceNotFound];
                    item.instances = Some(543);
                } else {
                    item.property = "EventuallyStarted";
                    item.pin_property = Some("HasDependency");
                    item.expected = vec![Outcome::Holds];
                    item.complete_counts = Some((192, 704));
                }
            }
            "fencing-safe" | "fencing-lease-only" | "fencing-volatile" => {
                item.source = include_str!("../../../examples/fencing/fencing.model").into();
                item.scenario = match id {
                    "fencing-safe" => "Safe",
                    "fencing-lease-only" => "LeaseOnly",
                    _ => "VolatileFence",
                };
                item.property = "NoStaleWrites";
                item.expected = vec![if id == "fencing-safe" {
                    Outcome::Holds
                } else {
                    Outcome::Violation
                }];
                if id == "fencing-safe" {
                    item.complete_counts = Some((128, 512));
                }
            }
            "quorums-disjoint" | "quorums-robust" | "quorums-permissive" | "quorums-safe" => {
                item.source = include_str!("../../../examples/flexible-paxos/quorums.model").into();
                item.scenario = if id == "quorums-permissive" {
                    "Permissive"
                } else {
                    "Safe"
                };
                item.property = match id {
                    "quorums-disjoint" => "SamePhaseDisjoint",
                    "quorums-robust" => "SingleFailureAvailable",
                    _ => "NoDesign",
                };
                item.options.work_limit = Some(if id == "quorums-robust" {
                    20_000_000
                } else {
                    500_000_000
                });
                item.expected = vec![if matches!(id, "quorums-disjoint" | "quorums-robust") {
                    Outcome::InstanceFound
                } else {
                    Outcome::InstanceNotFound
                }];
                item.instances = match id {
                    "quorums-permissive" => Some(44_100),
                    "quorums-safe" => Some(17_648),
                    _ => None,
                };
            }
            _ if id.starts_with("roles-") => authorization::configure(&mut item, id)?,
            _ if id.starts_with("lock") => {
                let (count, kind) = id
                    .strip_prefix("lock")
                    .unwrap()
                    .split_once('-')
                    .ok_or("invalid lock workload")?;
                let count: u32 = count.parse().map_err(|_| "invalid lock scope")?;
                if !matches!(count, 2 | 4 | 6 | 8) || !matches!(kind, "relational" | "update") {
                    return Err(format!("unknown workload {id}"));
                }
                item.source = lock_source(count, kind == "update")?;
                item.scenario = "Weak";
                item.property = "MutualExclusion";
                item.expected = if count >= 6 {
                    vec![Outcome::Holds, Outcome::Cutoff]
                } else {
                    vec![Outcome::Holds]
                };
                item.complete_counts = Some((
                    (u64::from(count) + 2) * 2u64.pow(count - 1),
                    u64::from(count * (count + 5)) * 2u64.pow(count - 2),
                ));
            }
            _ => return Err(format!("unknown workload {id}; use list")),
        }
        if let Some(limit) = work_limit {
            item.options.work_limit = Some(limit);
            if !item.expected.contains(&Outcome::Cutoff) {
                item.expected.push(Outcome::Cutoff);
            }
        }
        Ok(item)
    }

    pub fn validate(&self, report: &model_workbench::CheckReport) -> Result<(), String> {
        if !self.expected.contains(&report.outcome) {
            return Err(format!(
                "{}: unexpected verdict {:?}, expected {:?}",
                self.id, report.outcome, self.expected
            ));
        }
        if report.outcome == Outcome::Cutoff {
            let limit = self
                .options
                .work_limit
                .unwrap_or(model_workbench::DEFAULT_WORK_LIMIT);
            if report.stats.work != limit {
                return Err("cutoff did not consume its semantic budget".into());
            }
            return Ok(());
        }
        if let Some((states, edges)) = self.complete_counts
            && (report.stats.states, report.stats.named_edges) != (states, edges)
        {
            return Err(format!(
                "{}: graph counts changed: {:?}",
                self.id, report.stats
            ));
        }
        if let Some(instances) = self.instances
            && report.stats.admissible_instances != instances
        {
            return Err(format!("{}: instance count changed", self.id));
        }
        if let Some(expected) = authorization::shortest(&self.id)
            && report.witness.as_ref().map(|witness| witness.steps.len()) != Some(expected)
        {
            return Err(format!("{}: shortest witness length changed", self.id));
        }
        Ok(())
    }
}

fn package_source(count: usize, scenario: &str) -> String {
    let source = include_str!("../../../examples/pip/packages.model");
    let mut source = source
        .trim_end()
        .strip_suffix('}')
        .expect("model closing brace")
        .to_owned();
    if count == 4 {
        source = source
            .replace("exactly 3", "exactly 4")
            .replace("enum Name { App, Lib }", "enum Name { App, Lib, Util }");
    }
    source.push_str(&format!(
        "\n predicate NoCatalog = false\n find instance NoCatalog in {scenario}\n}}\n"
    ));
    source
}

fn lock_source(count: u32, update: bool) -> Result<String, String> {
    let source = include_str!("../../../examples/fair-lock/fair_lock.model");
    let mut source = source.replace(
        "scope Client = {alice, bob}",
        &format!("scope Client = exactly {count}"),
    );
    if update {
        let old = "action acquire(c: Client) where {\n    phase[c] == Waiting and LockFree\n    and phase' == put(phase, c, Critical)\n  }";
        if !source.contains(old) {
            return Err("lock source no longer matches the controlled update transform".into());
        }
        source = source.replace(old, "action acquire(c: Client) when phase[c] == Waiting and LockFree {\n    phase := put(phase, c, Critical)\n  }");
    }
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registered_sources_are_bounded_and_have_selected_queries() {
        for id in IDS {
            let item = Workload::load(id, None).unwrap();
            assert!(
                item.source.len() <= model_workbench::SOURCE_BYTE_LIMIT,
                "{id}"
            );
            assert!(item.source.contains(item.property));
            model_workbench::prepare(&item.source).unwrap();
        }
    }
    #[test]
    fn package_structural_cohorts_exhaust_under_both_generators() {
        use model_workbench::{GenerationEngine, GenerationMode};

        for id in ["packages3-inferred-structural", "packages3-structural"] {
            let mut workload = Workload::load(id, None).unwrap();
            let document = model_workbench::prepare(&workload.source).unwrap();
            for (generation, engine) in [
                (GenerationMode::Generic, GenerationEngine::Generic),
                (GenerationMode::Structured, GenerationEngine::Structured),
            ] {
                workload.options.generation = generation;
                let report = model_workbench::check_with_options(
                    &document,
                    workload.scenario,
                    workload.property,
                    &workload.options,
                )
                .unwrap();
                workload.validate(&report).unwrap();
                assert_eq!(report.engine, engine, "{id}");
                assert_eq!(report.outcome, Outcome::InstanceNotFound, "{id}");
                assert_eq!(report.stats.admissible_instances, 144, "{id}");
                assert_eq!(report.stats.transition_work, 0, "{id}");
            }
        }
    }

    #[test]
    fn storage_cohorts_have_complete_expected_graphs_in_both_modes() {
        for id in [
            "map-record-toggle4",
            "map-set-toggle4",
            "set-toggle4",
            "set-toggle8",
        ] {
            let mut item = Workload::load(id, None).unwrap();
            let doc = model_workbench::prepare(&item.source).unwrap();
            let mut reference = None;
            for mode in [
                model_workbench::StorageMode::Generic,
                model_workbench::StorageMode::Auto,
            ] {
                item.options.storage = mode;
                let report = model_workbench::check_with_options(
                    &doc,
                    item.scenario,
                    item.property,
                    &item.options,
                )
                .unwrap();
                item.validate(&report).unwrap();
                if let Some(stats) = reference {
                    assert_eq!(report.stats, stats);
                } else {
                    reference = Some(report.stats);
                }
            }
        }
    }
    #[test]
    fn unknown_workloads_and_accidental_update_transforms_are_rejected() {
        assert!(Workload::load("lock5-update", None).is_err());
        assert!(Workload::load("missing", None).is_err());
        assert!(
            lock_source(2, true)
                .unwrap()
                .contains("action acquire(c: Client) when")
        );
    }
}
