use super::*;
use model_workbench::{HistoryStatus, HistoryUpdate, state_field};

const GALLERY: &str = include_str!("../../../../examples/event-recovery/page_recovery.model");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    Lose,
    Ask,
    OtherRequest,
    Restore,
    OtherPhoto,
    Snapshot,
    Close,
}

use Call::*;

impl Call {
    fn input(self) -> SessionCall {
        match self {
            Lose => SessionCall::new("losePreview", []),
            Close => SessionCall::new("closePage", []),
            Snapshot => SessionCall::new("snapshot", []),
            _ => {
                let name = if matches!(self, Ask | OtherRequest) {
                    "request"
                } else {
                    "restore"
                };
                let photo = if matches!(self, Ask | Restore) {
                    "Lake"
                } else {
                    "Pine"
                };
                SessionCall::new(name, [Binding::new("photo", Value::atom("Photo", photo))])
            }
        }
    }
}

// Independent oracle over calls alone. Locate the first display and search
// backward only as far as the latest page boundary and the loss.
fn first_recovery(calls: &[Call]) -> Option<usize> {
    let display = calls.iter().position(|c| matches!(c, Restore | Snapshot))?;
    let before = &calls[..display];
    let loss = before.iter().position(|c| *c == Lose)?;
    let page = before[loss + 1..].rsplit(|c| *c == Close).next().unwrap();
    (calls[display] == Restore && page.contains(&Ask)).then_some(display + 1)
}

fn compare(calls: &[Call], allowance: usize) {
    let document = prepare(GALLERY).unwrap();
    let model = SessionModel::prepare(&document, "Working", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let inputs = calls.iter().copied().map(Call::input).collect::<Vec<_>>();
    let run = bound.run(None, &inputs, LIMIT).unwrap();
    assert!(run.failure.is_none(), "{calls:?}");
    let observation = bound
        .observe_history(
            &run.prefix,
            LIMIT,
            allowance,
            |_| false,
            |previous, _, step| {
                let current =
                    state_field(&step.destination, "restored") == Some(&Value::Bool(true));
                HistoryUpdate {
                    history: current,
                    alarm: current && !previous,
                }
            },
        )
        .unwrap();
    let observed = calls.len().min(allowance);
    assert_eq!(
        observation.first_alarm,
        first_recovery(&calls[..observed]),
        "{calls:?}"
    );
    assert_eq!(
        observation.status,
        if observed < calls.len() {
            HistoryStatus::StepLimit
        } else {
            HistoryStatus::Complete
        }
    );
    for (index, step) in run.prefix.steps.iter().enumerate() {
        assert_eq!(
            state_field(&step.transition.destination, "restored"),
            Some(&Value::Bool(first_recovery(&calls[..=index]).is_some())),
            "{calls:?}"
        );
    }
}

#[test]
fn a_named_self_loop_and_an_identical_application_state_can_have_different_histories() {
    let doc = prepare(GALLERY).unwrap();
    let model = SessionModel::prepare(&doc, "Working", "Defined").unwrap();
    let bound = model.bind(None, LIMIT).unwrap();
    let run = bound
        .run(None, &[Lose.input(), Ask.input(), Ask.input()], LIMIT)
        .unwrap();
    assert!(run.failure.is_none());
    let state = |i: usize| &run.prefix.steps[i].transition.destination;
    for field in ["missing", "visible", "advanced"] {
        assert_eq!(state_field(state(0), field), state_field(state(1), field));
    }
    assert_ne!(
        state_field(state(0), "requested"),
        state_field(state(1), "requested")
    );
    assert_eq!(state(1), state(2));
    for calls in [
        &[Lose, Ask, Ask, Restore][..],
        &[Lose, Ask, Close, Restore],
        &[Lose, Ask, Close, Ask, Restore],
        &[Lose, OtherRequest, Restore],
        &[Ask, Lose, Restore],
        &[Lose, Ask, Snapshot, Restore],
    ] {
        for allowance in [calls.len() - 1, calls.len()] {
            compare(calls, allowance);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn first_display_requires_a_request_in_its_own_page(
        before in prop::collection::vec(prop::sample::select(vec![Ask,OtherRequest,OtherPhoto,Close]),0..4),
        after in prop::collection::vec(prop::sample::select(vec![Ask,OtherRequest,Restore,OtherPhoto,Snapshot,Close]),0..10),
        allowance in 0usize..15,
    ){
        let mut calls=before;
        calls.push(Lose);
        calls.extend(after);
        compare(&calls,allowance);
    }
}
