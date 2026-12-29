//! Compare equal-sized campaigns against an observable fencing obligation.

use std::collections::BTreeSet;

use model_workbench_conformance::choices;
use serde::Serialize;

use super::{Command, Evidence, Policy, SOURCE, SessionModel, WORK, compare, prepare, schedules};

const SEEDS: u64 = 8;
const CASE_LIMIT: usize = 4;
const COMMAND_LIMIT: usize = 13;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
enum Window {
    BeforeAcknowledgement,
    AcknowledgedBeforeRestart,
    RestartedAfterDurableFence,
    FencedAfterRestart,
    RestartedWithoutDurableFence,
}

fn window(commands: &[Command]) -> Window {
    use Command::{Ack, AtomicFence, Deliver, Persist, Restart};
    let delivery = commands
        .iter()
        .rposition(|&command| command == Deliver)
        .unwrap();
    let prefix = &commands[..delivery];
    if !prefix.contains(&Ack) && !prefix.contains(&AtomicFence) {
        Window::BeforeAcknowledgement
    } else if let Some(restart) = prefix.iter().position(|&command| command == Restart) {
        match prefix
            .iter()
            .position(|&command| matches!(command, Persist | AtomicFence))
        {
            Some(fence) if fence < restart => Window::RestartedAfterDurableFence,
            Some(_) => Window::FencedAfterRestart,
            None => Window::RestartedWithoutDurableFence,
        }
    } else {
        Window::AcknowledgedBeforeRestart
    }
}

fn selected(windows: &[Window], mut seed: u64, guided: bool) -> Vec<usize> {
    let mut uncovered = windows.iter().copied().collect::<BTreeSet<_>>();
    let mut remaining = (0..windows.len()).collect::<Vec<_>>();
    let mut selection = Vec::with_capacity(CASE_LIMIT);
    for _ in 0..CASE_LIMIT {
        // Window membership comes from caller command order alone.
        // Both campaigns sample distinct schedules using the same seeded selector.
        let candidates = remaining
            .iter()
            .enumerate()
            .filter(|&(_, index)| {
                !guided || uncovered.is_empty() || uncovered.contains(&windows[*index])
            })
            .map(|(position, _)| position)
            .collect::<Vec<_>>();
        let rank = choices::position(
            &mut seed,
            candidates.len().try_into().expect("bounded schedules"),
        );
        let index = remaining.remove(candidates[rank]);
        uncovered.remove(&windows[index]);
        selection.push(index);
    }
    selection
}

#[derive(Serialize)]
struct Trial {
    seed: u64,
    policy: Policy,
    guided: bool,
    windows: BTreeSet<Window>,
    commands: Vec<Vec<Command>>,
    violations: usize,
    model_work: u64,
    replay_work: u64,
}

#[derive(Serialize)]
pub(super) struct Campaign {
    cases_per_trial: usize,
    command_limit_per_case: usize,
    model_work_limit_per_case: u64,
    replay_work_limit_per_case: u64,
    trials: Vec<Trial>,
    first_failure: Option<Evidence>,
}

pub(super) fn experiment() -> Result<Campaign, Box<dyn std::error::Error>> {
    let document = prepare(SOURCE)?;
    let mut campaign = Campaign {
        cases_per_trial: CASE_LIMIT,
        command_limit_per_case: COMMAND_LIMIT,
        model_work_limit_per_case: WORK,
        replay_work_limit_per_case: WORK,
        trials: Vec::new(),
        first_failure: None,
    };
    for policy in [Policy::Early, Policy::Durable, Policy::AtomicWrite] {
        let model = SessionModel::prepare(&document, policy.scenario(), "NoStaleWrites")?;
        let instance = model.bind(None, WORK)?;
        let schedules = schedules::for_policy(policy);
        let windows = schedules
            .iter()
            .map(|commands| window(commands))
            .collect::<Vec<_>>();
        for seed in 0..SEEDS {
            for guided in [false, true] {
                let mut trial = Trial {
                    seed,
                    policy,
                    guided,
                    windows: BTreeSet::new(),
                    commands: Vec::new(),
                    violations: 0,
                    model_work: 0,
                    replay_work: 0,
                };
                for index in selected(&windows, seed, guided) {
                    let commands = schedules[index].clone();
                    if commands.len() > COMMAND_LIMIT {
                        return Err("fencing guidance exceeded its command cap".into());
                    }
                    let observed = compare(&instance, policy, commands.clone())?;
                    let stale = observed.first_stale.is_some();
                    if stale
                        && (policy != Policy::Early
                            || windows[index] != Window::RestartedWithoutDurableFence)
                    {
                        return Err(
                            "observed a fencing violation outside the isolated fault window".into(),
                        );
                    }
                    trial.windows.insert(windows[index]);
                    trial.commands.push(commands);
                    trial.violations += usize::from(stale);
                    trial.model_work += observed.model_work;
                    trial.replay_work += observed.replay_work;
                    if stale {
                        campaign.first_failure.get_or_insert(observed);
                    }
                }
                campaign.trials.push(trial);
            }
        }
    }
    Ok(campaign)
}

#[cfg(test)]
mod tests {
    use super::*;

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn selection_is_distinct_repeatable_and_covers_each_window(seed in any::<u64>()) {
            for policy in [Policy::Early, Policy::Durable, Policy::AtomicWrite] {
                let windows: Vec<_> = schedules::for_policy(policy)
                    .iter().map(|commands| window(commands)).collect();
                let expected: BTreeSet<_> = windows.iter().copied().collect();
                for guided in [false, true] {
                    let indices = selected(&windows, seed, guided);
                    prop_assert_eq!(&indices, &selected(&windows, seed, guided));
                    prop_assert_eq!(indices.iter().copied().collect::<BTreeSet<_>>().len(), CASE_LIMIT);
                    if guided {
                        let actual: BTreeSet<_> = indices.into_iter().map(|index| windows[index]).collect();
                        prop_assert_eq!(&actual, &expected);
                    }
                }
            }
        }
    }

    #[test]
    fn atomic_fence_order_at_restart_remains_visible() {
        use Command::{AtomicFence, Deliver, Restart};
        assert_eq!(
            window(&[Deliver, AtomicFence, Restart, Deliver]),
            Window::RestartedAfterDurableFence,
        );
        assert_eq!(
            window(&[Deliver, Restart, AtomicFence, Deliver]),
            Window::FencedAfterRestart,
        );
    }

    #[test]
    fn equal_budget_guidance_exercises_acknowledged_restart_for_each_seed() {
        let campaign = experiment().unwrap();
        assert_eq!(campaign.trials.len(), SEEDS as usize * 6);
        for pair in campaign.trials.chunks_exact(2) {
            let [seeded, guided] = pair else {
                unreachable!("paired trials")
            };
            assert!(!seeded.guided && guided.guided);
            assert_eq!((seeded.seed, seeded.policy), (guided.seed, guided.policy));
            for trial in pair {
                assert_eq!(trial.commands.len(), CASE_LIMIT);
                for (index, commands) in trial.commands.iter().enumerate() {
                    assert!(!trial.commands[..index].contains(commands));
                    assert!(commands.len() <= COMMAND_LIMIT);
                }
            }
            let has_fault_window = guided
                .windows
                .contains(&Window::RestartedWithoutDurableFence);
            assert_eq!(has_fault_window, guided.policy == Policy::Early);
            assert_eq!(guided.violations > 0, has_fault_window);
            assert!(guided.windows.is_superset(&seeded.windows));
        }
        let failures = |guided| {
            campaign
                .trials
                .iter()
                .filter(|trial| trial.guided == guided && trial.violations > 0)
                .count()
        };
        assert_eq!(failures(true), SEEDS as usize);
        assert_eq!(failures(false), 2);
        let failure = campaign.first_failure.unwrap();
        assert_eq!(
            failure.replies[failure.first_stale.unwrap() - 1],
            super::super::Reply::WriteAccepted(1)
        );
    }
}
