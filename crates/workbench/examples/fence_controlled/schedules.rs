use super::{Command, DEADLINE, Policy};

pub fn for_policy(policy: Policy) -> Vec<Vec<Command>> {
    use Command::{Ack, Deliver, Grant, Pause, Persist, Publish, Restart, Resume, Stage, Tick};

    let mut prefix = vec![
        Publish,
        Deliver,
        Pause,
        Tick(DEADLINE - 1),
        Tick(DEADLINE),
        Grant,
    ];
    if policy != Policy::AtomicWrite {
        prefix.push(Stage);
    }
    let mut scheduled = vec![Resume, Publish, Deliver, Restart, ack_command(policy)];
    let mut cases = Vec::new();
    let mut visit = |order: &[Command]| {
        if !before(order, Resume, Publish) || !before(order, Publish, Deliver) {
            return;
        }
        let legal = match policy {
            Policy::Early if order.contains(&Persist) => before(order, Persist, Restart),
            Policy::Early => before(order, Ack, Restart),
            Policy::Durable => before(order, Persist, Restart) && before(order, Persist, Ack),
            Policy::AtomicWrite => true,
        };
        if legal {
            cases.push(prefix.iter().chain(order).copied().collect());
        }
    };
    if policy != Policy::Durable {
        permutations(&mut scheduled, 0, &mut visit);
    }
    if policy != Policy::AtomicWrite {
        scheduled.push(Persist);
        permutations(&mut scheduled, 0, &mut visit);
    }
    cases
}

pub fn post_ack_attempt(schedule: &[Command]) -> bool {
    let ack = if schedule.contains(&Command::AtomicFence) {
        Command::AtomicFence
    } else {
        Command::Ack
    };
    before(schedule, ack, Command::Deliver)
}

pub fn accepts_delayed_write(policy: Policy, schedule: &[Command]) -> bool {
    match policy {
        Policy::Early => {
            !schedule.contains(&Command::Persist)
                && before(schedule, Command::Restart, Command::Deliver)
        }
        Policy::Durable => false,
        Policy::AtomicWrite => !post_ack_attempt(schedule),
    }
}

fn ack_command(policy: Policy) -> Command {
    match policy {
        Policy::Early | Policy::Durable => Command::Ack,
        Policy::AtomicWrite => Command::AtomicFence,
    }
}

fn before(schedule: &[Command], left: Command, right: Command) -> bool {
    let position = |command| schedule.iter().rposition(|item| *item == command).unwrap();
    position(left) < position(right)
}

fn permutations(items: &mut [Command], index: usize, visit: &mut impl FnMut(&[Command])) {
    if index == items.len() {
        visit(items);
        return;
    }
    for next in index..items.len() {
        items.swap(index, next);
        permutations(items, index + 1, visit);
        items.swap(index, next);
    }
}
