//! Check a schedule substitution while preserving the stale receipt identity.

use super::*;

fn receipt_pair(evidence: &Evidence) -> Option<(Reply, Reply)> {
    let stale = evidence.first_stale?.checked_sub(1)?;
    let later = evidence.replies[stale];
    let earlier = evidence.replies[..stale]
        .iter()
        .copied()
        .find(|reply| matches!(reply, Reply::FenceAcknowledged(2)))?;
    Some((earlier, later))
}

fn move_restart_before_network(commands: &[Command]) -> Vec<Command> {
    let stage = commands
        .iter()
        .position(|command| *command == Command::Stage)
        .expect("early fencing schedule stages a write");
    let (prefix, suffix) = commands.split_at(stage + 1);
    prefix
        .iter()
        .copied()
        .chain([Command::Ack, Command::Restart])
        .chain(
            suffix
                .iter()
                .copied()
                .filter(|command| !matches!(command, Command::Ack | Command::Restart)),
        )
        .collect()
}

#[test]
fn moving_restart_preserves_the_receipt_pair_only_for_original_failures() {
    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Early", "NoStaleWrites").unwrap();
    let instance = model.bind(None, WORK).unwrap();
    let mut preserved = 0;
    let mut rejected = 0;
    let mut changed = 0;
    for commands in schedules::for_policy(Policy::Early)
        .into_iter()
        .filter(|commands| !commands.contains(&Command::Persist))
    {
        let substituted = move_restart_before_network(&commands);
        let original = compare(&instance, Policy::Early, commands).unwrap();
        let alternative = compare(&instance, Policy::Early, substituted).unwrap();
        assert_eq!(
            receipt_pair(&alternative),
            Some((Reply::FenceAcknowledged(2), Reply::WriteAccepted(1)))
        );
        if receipt_pair(&original) != receipt_pair(&alternative) {
            assert!(original.first_stale.is_none());
            assert!(original.replies.contains(&Reply::WriteRejected(1)));
            rejected += 1;
            continue;
        }
        assert_eq!(original.first_stale, Some(original.commands.len()));
        assert_eq!(alternative.first_stale, Some(alternative.commands.len()));
        assert_eq!(
            original.model.steps.last().unwrap().transition.destination,
            alternative
                .model
                .steps
                .last()
                .unwrap()
                .transition
                .destination,
        );
        assert_eq!(
            alternative.commands,
            move_restart_before_network(&alternative.commands)
        );
        changed += usize::from(original.commands != alternative.commands);
        preserved += 1;
    }
    // Independent interleaving of resume → publish → deliver and ack →
    // restart gives ten orders. Six place restart before deliver.
    assert_eq!((preserved, rejected, changed), (6, 4, 5));
}
