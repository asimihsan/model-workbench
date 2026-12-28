//! Check argument reduction without changing the caller's command order.

use proptest::prelude::*;

use super::*;

fn check_reduction(late_time: u64) {
    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Early", "NoStaleWrites").unwrap();
    let instance = model.bind(None, WORK).unwrap();
    let reduced = schedules::for_policy(Policy::Early)
        .into_iter()
        .find(|commands| {
            schedules::post_ack_attempt(commands)
                && schedules::accepts_delayed_write(Policy::Early, commands)
        })
        .unwrap();
    let expiry = reduced
        .iter()
        .position(|command| *command == Command::Tick(DEADLINE))
        .unwrap();

    let mut original = reduced.clone();
    original[expiry] = Command::Tick(late_time);
    let original = compare(&instance, Policy::Early, original).unwrap();
    let reduced = compare(&instance, Policy::Early, reduced).unwrap();
    assert_eq!(original.replies[expiry], Reply::Expired);
    assert_eq!(original.first_stale, Some(original.commands.len()));
    assert_eq!(original.replies.last(), Some(&Reply::WriteAccepted(1)));
    assert_eq!(reduced.first_stale, original.first_stale);
    assert_eq!(reduced.replies, original.replies);
    assert_eq!(reduced.model, original.model);
    assert_eq!(reduced.model_work, original.model_work);
    assert_eq!(reduced.replay_work, original.replay_work);

    let mut before_expiry = Simulation::new(Policy::Early, DEADLINE);
    for &command in &reduced.commands[..expiry] {
        assert!(before_expiry.execute(command).is_some());
    }
    assert_eq!(
        before_expiry.execute(Command::Tick(DEADLINE - 1)),
        Some(Reply::ClockAdvanced),
    );
    assert_eq!(reduced.commands[expiry + 1], Command::Grant);
    assert_eq!(before_expiry.execute(Command::Grant), None);
}

#[test]
fn nearest_and_maximum_late_readings_reduce_to_expiry() {
    for late_time in [DEADLINE + 1, u64::MAX] {
        check_reduction(late_time);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    #[test]
    fn late_clock_readings_reduce_to_the_same_replayed_failure(late_time in DEADLINE + 1..=u64::MAX) {
        check_reduction(late_time);
    }
}
