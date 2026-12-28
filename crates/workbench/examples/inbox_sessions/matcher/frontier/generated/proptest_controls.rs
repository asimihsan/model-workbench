//! Dev-only Proptest controls for bounded command choices and concrete inputs.
use std::cell::RefCell;
use std::fs::OpenOptions;
use std::io::Write;

use model_workbench::{SessionInstance, SessionModel, prepare};
use proptest::num::usize::BinarySearch;
use proptest::prelude::*;
use proptest::strategy::{NewTree, ValueTree};
use proptest::test_runner::{
    Config, MapFailurePersistence, RngAlgorithm, TestError, TestRng, TestRunner,
};

use super::super::reference::{commands_for_choices, first_disagreement};
use super::replay::{ChoiceRegression, is_target, replay, run_choices};
use super::{Stop, Walk, verify_walk, walk};
use crate::matcher::{Assessment, Field, Projection, execute, recheck};
use crate::receiver::{Command, Request, Variant};

const FAILURE: &str = "second request applied twice after restart";

fn replay_choices(
    instance: &SessionInstance<'_>,
    choices: &[u8],
    variant: Variant,
) -> Result<Walk, TestCaseError> {
    run_choices(instance, choices, variant, crate::LIMIT)
        .map_err(|error| TestCaseError::fail(error.to_string()))
}

#[derive(Debug)]
struct ExtraRetries;

impl Strategy for ExtraRetries {
    type Value = usize;
    type Tree = BinarySearch;

    fn new_tree(&self, runner: &mut TestRunner) -> NewTree<Self> {
        let initial = (1usize..=6).new_tree(runner)?.current();
        Ok(BinarySearch::new(initial))
    }
}

#[test]
fn adaptive_choices_shrink_and_replay_the_same_fault() {
    let document = prepare(crate::SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Safe", crate::PROPERTY).unwrap();
    let instance = model.bind(None, crate::LIMIT).unwrap();
    let strategy = ExtraRetries.prop_map(|extra_retries| {
        // The ranks choose Submit(Second), Deliver(Second), zero or
        // more same-process retries, Crash, Recover, and Deliver(Second).
        let mut choices = vec![1, 1];
        choices.extend(std::iter::repeat_n(1, extra_retries));
        choices.extend([2, 1, 1]);
        choices
    });
    let first_failure = RefCell::new(None);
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
            first_failure.borrow_mut().get_or_insert(damaged.commands);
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
    assert_eq!(saved.commands.len(), 5);
    assert!(saved.commands.len() < first_failure.borrow().as_ref().unwrap().len());
    let reference_commands = commands_for_choices(reduced);
    assert_eq!(reference_commands, saved.commands);
    assert_eq!(
        first_disagreement(&reference_commands, Variant::Atomic),
        None
    );
    assert_eq!(
        first_disagreement(&reference_commands, Variant::Volatile),
        Some(5)
    );
    let json = serde_json::to_vec(&ChoiceRegression::from_shrink(reduced, &saved)).unwrap();
    let original_report = serde_json::to_value(replay(&instance, &json).unwrap()).unwrap();
    let mut altered: serde_json::Value = serde_json::from_slice(&json).unwrap();
    altered["recording"]["identity"]["source_sha256"] = serde_json::json!("older source");
    assert!(replay(&instance, &serde_json::to_vec(&altered).unwrap()).is_err());
    let mut altered: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert!(
        altered["recording"]["steps"]
            .as_array_mut()
            .unwrap()
            .pop()
            .is_some()
    );
    assert!(replay(&instance, &serde_json::to_vec(&altered).unwrap()).is_err());
    let mut changed_rank: serde_json::Value = serde_json::from_slice(&json).unwrap();
    changed_rank["choices"][0] = serde_json::json!(0);
    assert!(replay(&instance, &serde_json::to_vec(&changed_rank).unwrap()).is_err());

    // Both ranks select the same command among the three initial choices.
    // Their receipts still bind different original inputs.
    changed_rank["choices"][0] = serde_json::json!(4);
    let equivalent_bytes = serde_json::to_vec(&changed_rank).unwrap();
    let equivalent_report =
        serde_json::to_value(replay(&instance, &equivalent_bytes).unwrap()).unwrap();
    assert_eq!(equivalent_report["commands"], original_report["commands"]);
    assert_ne!(
        equivalent_report["input_sha256"],
        original_report["input_sha256"]
    );
    if let Some(path) = std::env::var_os("WORKBENCH_INBOX_CHOICE_REGRESSION") {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .unwrap()
            .write_all(&json)
            .unwrap();
    }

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
    fn adaptive_choices_agree_with_a_handwritten_reference_machine(
        choices in proptest::collection::vec(any::<u8>(), 0..=16),
    ) {
        let document = prepare(crate::SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Safe", crate::PROPERTY).unwrap();
        let instance = model.bind(None, crate::LIMIT).unwrap();
        let expected = commands_for_choices(&choices);
        prop_assert_eq!(expected.len(), choices.len());
        for variant in [Variant::Atomic, Variant::Volatile] {
            let first = first_disagreement(&expected, variant);
            let used = first.unwrap_or(expected.len());
            let case = replay_choices(&instance, &choices, variant)?;
            prop_assert_eq!(case.commands.as_slice(), &expected[..used]);
            prop_assert_eq!(
                case.stop,
                if first.is_some() { Stop::Mismatch } else { Stop::CommandLimit }
            );
        }
    }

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

#[test]
fn incomplete_walk_cannot_pass_the_proptest_recheck() {
    let document = prepare(crate::SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Safe", crate::PROPERTY).unwrap();
    let instance = model.bind(None, crate::LIMIT).unwrap();
    let incomplete = walk(&instance, Variant::Atomic, 1, 0, |_, _| {
        panic!("the work cutoff must occur before command selection")
    })
    .unwrap();
    assert_eq!(incomplete.stop, Stop::WorkLimit);
    assert!(verify_walk(&instance, &incomplete).is_err());
}
