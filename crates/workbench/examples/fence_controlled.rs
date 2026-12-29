//! Compare a virtual-clock and storage experiment with exact model paths.

use std::error::Error;

use device::{Command, Lease, Policy, Reply, Simulation};
use model_workbench::{
    Binding, DEFAULT_WORK_LIMIT, FencingOrder, SessionCall, SessionInstance, SessionModel,
    SessionPrefix, State, Value, prepare, state_field,
};
use serde::Serialize;

#[cfg(test)]
#[path = "fence_controlled/clock_reduction.rs"]
mod clock_reduction;
#[path = "fence_controlled/device.rs"]
mod device;
#[path = "fence_controlled/guidance.rs"]
mod guidance;
#[cfg(test)]
#[path = "fence_controlled/schedule_substitution.rs"]
mod schedule_substitution;
#[path = "fence_controlled/schedules.rs"]
mod schedules;

const SOURCE: &str = include_str!("../../../examples/fencing/fence_ack.model");
const DEADLINE: u64 = 7;
const WORK: u64 = DEFAULT_WORK_LIMIT;

fn call(command: Command) -> Option<SessionCall> {
    let action = match command {
        Command::Tick(time) if time < DEADLINE => return None,
        Command::Tick(_) => "expire",
        Command::Pause => "pause",
        Command::Resume => "resume",
        Command::Grant => "grant",
        Command::Stage => "stageFence",
        Command::Persist => "persistFence",
        Command::Ack => "acknowledgeFence",
        Command::AtomicFence => "fence",
        Command::Restart => "restart",
        Command::Publish => "publish",
        Command::Deliver => "deliver",
    };
    let client = matches!(command, Command::Publish | Command::Deliver)
        .then(|| Binding::new("c", Value::atom("Client", "Alice")));
    Some(SessionCall::new(action, client))
}

fn verify_state(sim: &Simulation, stale: bool, state: &State) {
    let lease = match sim.lease() {
        Lease::Old => "Old",
        Lease::Expired => "Expired",
        Lease::New => "New",
    };
    for (field, value) in [
        ("lease", Value::atom("Lease", lease)),
        ("paused", Value::Bool(sim.paused)),
        (
            "pending",
            Value::Set(
                sim.pending
                    .then(|| Value::atom("Client", "Alice"))
                    .into_iter()
                    .collect(),
            ),
        ),
        ("staged", Value::Bool(sim.staged())),
        ("stored", epoch(sim.stored())),
        ("applied", epoch(sim.applied())),
        ("acknowledged", epoch(sim.acknowledged)),
        ("restarted", Value::Bool(sim.restarted)),
        ("stale", Value::Bool(stale)),
    ] {
        assert_eq!(
            state_field(state, field),
            Some(&value),
            "state field {field}"
        );
    }
}

fn epoch(number: u64) -> Value {
    let name = match number {
        0 => "Zero",
        1 => "One",
        2 => "Two",
        _ => panic!("invalid epoch in bounded experiment"),
    };
    Value::atom("Epoch", name)
}

#[derive(Serialize)]
struct Evidence {
    policy: Policy,
    commands: Vec<Command>,
    replies: Vec<Reply>,
    /// One-based index in commands, including the clock-only step.
    first_stale: Option<usize>,
    model: SessionPrefix,
    model_work: u64,
    replay_work: u64,
}

fn compare(
    model: &SessionInstance<'_>,
    policy: Policy,
    commands: Vec<Command>,
) -> Result<Evidence, Box<dyn Error>> {
    let mut sim = Simulation::new(policy, DEADLINE);
    let mut replies = Vec::new();
    // The simulation runs from caller commands alone, before accessing model output.
    for &command in &commands {
        let reply = sim
            .execute(command)
            .ok_or_else(|| format!("unexpected disabled command {command:?} in {policy:?}"))?;
        match command {
            Command::Tick(DEADLINE) => assert_eq!(reply, Reply::Expired),
            Command::Ack | Command::AtomicFence => {
                assert_eq!(reply, Reply::FenceAcknowledged(2));
            }
            _ => {}
        }
        replies.push(reply);
    }
    // The old value is already present, so a second accepted old write
    // need not change the application state.
    assert_eq!(replies.get(1), Some(&Reply::WriteAccepted(1)));
    let calls = commands
        .iter()
        .copied()
        .filter_map(call)
        .collect::<Vec<_>>();
    let execution = model
        .run(None, &calls, WORK)
        .map_err(|error| format!("could not initialize fencing session: {error:?}"))?;
    assert!(
        execution.failure.is_none(),
        "{policy:?}: {:?}",
        execution.failure
    );
    assert_eq!(execution.prefix.steps.len(), calls.len());
    let replay_work = model.verify_prefix(&execution.prefix, WORK)?;
    let mut model_step = 0;
    let mut current = &execution.prefix.initial;
    let mut monitor = FencingOrder::default();
    let mut first_stale = None;
    let mut replay_sim = Simulation::new(policy, DEADLINE);
    verify_state(&replay_sim, false, current);
    for (index, (&command, &reply)) in commands.iter().zip(&replies).enumerate() {
        assert_eq!(replay_sim.execute(command), Some(reply));
        let accepted = match reply {
            Reply::FenceAcknowledged(epoch) | Reply::WriteAccepted(epoch) => Some(epoch),
            _ => None,
        };
        if let Some(epoch) = accepted {
            let update = monitor.accepted(epoch);
            let prior_newer = replies[..index].iter().any(|earlier| {
                matches!(earlier, Reply::FenceAcknowledged(previous) | Reply::WriteAccepted(previous)
                    if *previous > epoch)
            });
            assert_eq!(update.alarm, prior_newer, "receipt prefix {index}");
            if update.alarm {
                first_stale.get_or_insert(index + 1);
            }
            monitor = update.history;
        }
        if call(command).is_some() {
            let checkpoint = &execution.prefix.steps[model_step];
            current = &checkpoint.transition.destination;
            assert_eq!(checkpoint.invariant, first_stale.is_none());
            model_step += 1;
        } else {
            assert_eq!(reply, Reply::ClockAdvanced);
        }
        verify_state(&replay_sim, first_stale.is_some(), current);
    }
    Ok(Evidence {
        policy,
        commands,
        replies,
        first_stale,
        model: execution.prefix,
        model_work: execution.work,
        replay_work,
    })
}

fn experiment() -> Result<Vec<Evidence>, Box<dyn Error>> {
    let document = prepare(SOURCE)?;
    let mut evidence = Vec::new();
    for (policy, expected) in [
        (Policy::Early, (70, 54, 6)),
        (Policy::Durable, (40, 26, 0)),
        (Policy::AtomicWrite, (20, 15, 0)),
    ] {
        let model = SessionModel::prepare(&document, policy.scenario(), "NoStaleWrites")?;
        let bound = model.bind(None, WORK)?;
        let cases = schedules::for_policy(policy)
            .into_iter()
            .map(|commands| compare(&bound, policy, commands))
            .collect::<Result<Vec<_>, _>>()?;
        let post_ack = cases
            .iter()
            .filter(|case| schedules::post_ack_attempt(&case.commands))
            .count();
        let stale = cases
            .iter()
            .filter(|case| case.first_stale.is_some())
            .count();
        assert_eq!((cases.len(), post_ack, stale), expected);
        for case in &cases {
            let position = case
                .commands
                .iter()
                .rposition(|&command| command == Command::Deliver)
                .unwrap();
            let expected = if schedules::accepts_delayed_write(policy, &case.commands) {
                Reply::WriteAccepted(1)
            } else {
                Reply::WriteRejected(1)
            };
            assert_eq!(case.replies[position], expected, "{:?}", case.commands);
        }
        evidence.extend(cases);
    }
    Ok(evidence)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    match (arguments.next().as_deref(), arguments.next()) {
        (None, None) => println!("{}", serde_json::to_string(&experiment()?)?),
        (Some("--guidance"), None) => {
            println!("{}", serde_json::to_string(&guidance::experiment()?)?)
        }
        _ => return Err("expected --guidance or no arguments".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use model_workbench::SessionError;

    #[test]
    fn repaired_policies_reject_stale_writes_across_all_scheduled_crashes() {
        assert_eq!(experiment().unwrap().len(), 130);
    }

    #[test]
    fn before_expiry_and_before_durable_acknowledgement_the_commands_are_disabled() {
        let mut sim = Simulation::new(Policy::Durable, DEADLINE);
        assert_eq!(
            sim.execute(Command::Tick(DEADLINE - 1)),
            Some(Reply::ClockAdvanced)
        );
        assert_eq!(sim.execute(Command::Grant), None);
        let document = prepare(SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Durable", "NoStaleWrites").unwrap();
        let bound = model.bind(None, WORK).unwrap();
        let mut session = bound.open(WORK).unwrap();
        session.select_unique_initial().unwrap();
        assert_eq!(session.apply("grant", &[]), Err(SessionError::Disabled));
        for command in [Command::Tick(DEADLINE), Command::Grant, Command::Stage] {
            assert!(sim.execute(command).is_some());
            let command = call(command).unwrap();
            session.apply(&command.action, &command.arguments).unwrap();
        }
        assert_eq!(sim.execute(Command::Ack), None);
        assert_eq!(
            session.apply("acknowledgeFence", &[]),
            Err(SessionError::Disabled)
        );
        verify_state(&sim, false, &session.state().unwrap());
    }
}
