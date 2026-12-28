//! Dev-only Proptest controls for bounded command choices and concrete inputs.
use model_workbench::{SessionInstance, SessionModel, prepare};
use proptest::prelude::*;
use proptest::test_runner::{
    Config, MapFailurePersistence, RngAlgorithm, TestError, TestRng, TestRunner,
};

use super::{Stop, Walk, verify_walk, walk};
use crate::matcher::{Assessment, Field, Projection, Recording, execute, recheck};
use crate::receiver::{Command, Phase, Request, Variant};

const FAILURE: &str = "second request applied twice after restart";

fn replay_choices(
    instance: &SessionInstance<'_>,
    choices: &[u8],
    variant: Variant,
) -> Result<Walk, TestCaseError> {
    let case = walk(
        instance,
        variant,
        choices.len(),
        crate::LIMIT,
        |index, size| usize::from(choices[index]) % size,
    )
    .map_err(|error| TestCaseError::fail(error.to_string()))?;
    verify_walk(instance, &case).map_err(|error| TestCaseError::fail(error.to_string()))?;
    Ok(case)
}

fn is_target(assessment: &Assessment) -> bool {
    matches!(
        assessment,
        Assessment::Mismatch {
            command: Some(Command::Deliver(Request::Second)),
            field: Field::Applications,
            observed,
            ..
        } if observed.phase == Phase::Restarted && observed.applications[1] == 2
    )
}

#[test]
fn adaptive_choices_shrink_and_replay_the_same_fault() {
    let document = prepare(crate::SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Safe", crate::PROPERTY).unwrap();
    let instance = model.bind(None, crate::LIMIT).unwrap();
    let strategy = prop_oneof![
        8 => proptest::collection::vec(any::<u8>(), 5..=16),
        // The reference schedule exercises the fault even if the random
        // cases miss it. The arbitrary suffix may shrink away.
        1 => proptest::collection::vec(any::<u8>(), 1..=8).prop_map(|tail| {
            let mut choices = vec![1, 1, 2, 1, 1];
            choices.extend(tail);
            choices
        }),
    ];
    let config = Config {
        cases: 128,
        max_shrink_iters: 1024,
        source_file: Some(file!()),
        failure_persistence: Some(Box::new(MapFailurePersistence::default())),
        ..Config::default()
    };
    let check = |choices: Vec<u8>| {
        let atomic = replay_choices(&instance, &choices, Variant::Atomic)?;
        prop_assert_eq!(atomic.stop, Stop::CommandLimit);
        let damaged = replay_choices(&instance, &choices, Variant::Volatile)?;
        let observation = recheck(
            &instance,
            Projection::EffectsAndReplies,
            &damaged.recording,
            &damaged.commands,
            crate::LIMIT,
        )
        .map_err(|error| TestCaseError::fail(error.to_string()))?;
        if is_target(&observation) {
            return Err(TestCaseError::fail(FAILURE));
        }
        Ok(())
    };

    let mut first =
        TestRunner::new_with_rng(config, TestRng::from_seed(RngAlgorithm::ChaCha, &[7; 32]));
    let failure = first.run(&strategy, check).unwrap_err();
    let TestError::Fail(reason, reduced) = &failure else {
        panic!("expected a reproducible failure, got {failure}");
    };
    assert_eq!(reason.to_string(), FAILURE);

    let saved = replay_choices(&instance, reduced, Variant::Volatile).unwrap();
    let json = serde_json::to_vec(&(reduced, &saved.recording)).unwrap();
    let (restored, capture): (Vec<u8>, Recording) = serde_json::from_slice(&json).unwrap();
    let regenerated = replay_choices(&instance, &restored, Variant::Volatile).unwrap();
    assert_eq!(regenerated.recording, capture);

    let mut replay_config = first.config().clone();
    assert_eq!(
        replay_config
            .failure_persistence
            .as_ref()
            .unwrap()
            .load_persisted_failures2(replay_config.source_file)
            .len(),
        1
    );
    replay_config.cases = 0;
    let mut replay = TestRunner::new_with_rng(
        replay_config,
        TestRng::from_seed(RngAlgorithm::ChaCha, &[33; 32]),
    );
    assert_eq!(replay.run(&strategy, check), Err(failure));
}

proptest! {
    #![proptest_config(Config::with_cases(24))]
    #[test]
    fn generated_request_identity_and_retry_count(
        second in any::<bool>(),
        extra_retries in 0usize..4,
    ) {
        let document = prepare(crate::SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Safe", crate::PROPERTY).unwrap();
        let instance = model.bind(None, crate::LIMIT).unwrap();
        let request = if second { Request::Second } else { Request::First };
        // Fix the protocol order and let Proptest provide the concrete
        // request and the number of same-process retries.
        let mut commands = vec![Command::Submit(request), Command::Deliver(request)];
        commands.extend(std::iter::repeat_n(Command::Deliver(request), extra_retries));
        commands.extend([Command::Crash, Command::Recover, Command::Deliver(request)]);

        let projection = Projection::EffectsAndReplies;
        for receiver in [Variant::Atomic, Variant::Volatile] {
            let (recording, actual) = execute(&instance, projection, receiver, &commands, crate::LIMIT)
                .map_err(|error| TestCaseError::fail(error.to_string()))?;
            let offline = recheck(&instance, projection, &recording, &commands, crate::LIMIT)
                .map_err(|error| TestCaseError::fail(error.to_string()))?;
            prop_assert_eq!(&actual, &offline);
            if receiver == Variant::Atomic {
                prop_assert_eq!(actual, Assessment::Matched);
            } else {
                let Assessment::Mismatch {
                    step, field, command, observed, ..
                } = actual else {
                    return Err(TestCaseError::fail("expected a duplicate effect after crash and retry"));
                };
                prop_assert_eq!(command, Some(Command::Deliver(request)));
                prop_assert_eq!(step, commands.len());
                prop_assert_eq!(field, Field::Applications);
                prop_assert_eq!(observed.applications[request.index()], 2);
            }
        }
    }
}
