//! Guide a same-process retry without consuming the recovery fault window.

use std::error::Error;

use model_workbench::{SessionModel, prepare};
use serde::Serialize;

use super::{
    Command, Phase, Policy, Recording, Reply, Request, Stop, Target, Variant, guided_index,
    verify_walk, walk,
};

const LIVE_SEEDS: u64 = 8;
const LIVE_COMMAND_LIMIT: usize = 3;

#[derive(Serialize)]
struct LiveCase {
    seed: u64,
    receiver: Variant,
    request: Option<Request>,
    commands: Vec<Command>,
    work: u64,
    outcome: Stop,
}

#[derive(Serialize)]
pub(crate) struct LiveCampaign {
    case_limit_per_policy: u64,
    command_limit: usize,
    work_limit_per_case: u64,
    seeded_failures: usize,
    guided_failures: usize,
    seeded: Vec<LiveCase>,
    guided: Vec<LiveCase>,
    first_failure_by_request: [Option<Recording>; 2],
}

pub(crate) fn run_live_retry_controls() -> Result<LiveCampaign, Box<dyn Error>> {
    let document = prepare(crate::SOURCE)?;
    let model = SessionModel::prepare(&document, Policy::Safe.scenario(), crate::PROPERTY)?;
    let instance = model.bind(None, crate::LIMIT)?;
    let mut campaign = LiveCampaign {
        case_limit_per_policy: LIVE_SEEDS,
        command_limit: LIVE_COMMAND_LIMIT,
        work_limit_per_case: crate::LIMIT,
        seeded_failures: 0,
        guided_failures: 0,
        seeded: Vec::new(),
        guided: Vec::new(),
        first_failure_by_request: [None, None],
    };
    // Compare identical budgets on the same receiver for each seed.
    for seed in 0..LIVE_SEEDS {
        let mut random = seed;
        let receiver = Variant::DuplicateEffect;
        let case = walk(
            &instance,
            receiver,
            LIVE_COMMAND_LIMIT,
            crate::LIMIT,
            |_, menu| {
                crate::choices::position(&mut random, menu.len().try_into().expect("nonempty menu"))
            },
        )?;
        verify_walk(&instance, &case)?;
        campaign.seeded_failures += usize::from(case.stop == Stop::Mismatch);
        campaign.seeded.push(LiveCase {
            seed,
            receiver,
            request: None,
            commands: case.commands,
            work: case.work,
            outcome: case.stop,
        });
    }

    for request in Request::ALL {
        let expected = [
            Command::Submit(request),
            Command::Deliver(request),
            Command::Deliver(request),
        ];
        for receiver in [Variant::Atomic, Variant::Volatile, Variant::DuplicateEffect] {
            for seed in 0..LIVE_SEEDS {
                let mut random = seed;
                let case = walk(
                    &instance,
                    receiver,
                    LIVE_COMMAND_LIMIT,
                    crate::LIMIT,
                    |history, menu| {
                        guided_index(
                            history,
                            menu,
                            crate::choices::word(&mut random),
                            Target::LiveDuplicate(request),
                        )
                    },
                )?;
                verify_walk(&instance, &case)?;
                let last = case.recording.steps.last().ok_or("missing live retry")?;
                let faulty = receiver == Variant::DuplicateEffect;
                let expected_outcome = if faulty {
                    Stop::Mismatch
                } else {
                    Stop::CommandLimit
                };
                let expected_count = if faulty { 2 } else { 1 };
                if case.commands != expected
                    || case.stop != expected_outcome
                    || last.observed.phase != Phase::Running
                    || last.reply != Reply::Duplicate(request)
                    || last.observed.applications[request.index()] != expected_count
                    || last.observed.applications[1 - request.index()] != 0
                {
                    return Err(
                        "live retry guidance did not isolate the selected effect and reply".into(),
                    );
                }
                if faulty {
                    campaign.guided_failures += 1;
                    campaign.first_failure_by_request[request.index()]
                        .get_or_insert(case.recording);
                }
                campaign.guided.push(LiveCase {
                    seed,
                    receiver,
                    request: Some(request),
                    commands: case.commands,
                    work: case.work,
                    outcome: case.stop,
                });
            }
        }
    }
    if campaign.seeded_failures != 0 {
        return Err("seeded live retry control changed".into());
    }
    Ok(campaign)
}

#[cfg(test)]
mod tests {
    use super::{LIVE_SEEDS, run_live_retry_controls};

    #[test]
    fn live_retry_guidance_distinguishes_reply_and_effect_for_each_request() {
        let campaign = run_live_retry_controls().unwrap();
        assert_eq!(campaign.seeded.len(), LIVE_SEEDS as usize);
        assert_eq!(campaign.guided.len(), (6 * LIVE_SEEDS) as usize);
        assert_eq!(campaign.guided_failures, (2 * LIVE_SEEDS) as usize);
        assert!(
            campaign
                .first_failure_by_request
                .iter()
                .all(Option::is_some)
        );
    }
}
