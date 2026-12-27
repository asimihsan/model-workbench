use super::{Runtime, with};
use leptos::prelude::{GetUntracked, Update};
use serde_json::{Value, json};

const LIST: &str = "continuation_choices";
const CHECK: &str = "continuation_check";
const REPLAY_ORIGINAL: &str = "continuation_replay_original";
const REPLAY_FAILURE: &str = "continuation_replay_failure";

pub(super) fn is_operation(operation: &str) -> bool {
    matches!(operation, LIST | CHECK | REPLAY_ORIGINAL | REPLAY_FAILURE)
}

pub(super) fn leave_step(runtime: &mut Runtime) {
    let pending = runtime
        .pending
        .as_ref()
        .is_some_and(|pending| is_operation(&pending.operation));
    if pending {
        runtime.stop_worker();
    }
    runtime.state.update(|state| {
        state.continuation = Default::default();
        if pending {
            state.busy = false;
            state.status = "Witness state changed. Choose an alternative at this state.".into();
        }
    });
}

pub fn list_continuations(limit: u32) {
    send(LIST, Some(json!({"kind":"choices", "limit": limit})));
}

pub fn check_continuation(selected: Value) {
    send(CHECK, Some(json!({"kind":"check", "selected": selected})));
}

pub fn replay_continuation(failure: bool) {
    send(
        if failure {
            REPLAY_FAILURE
        } else {
            REPLAY_ORIGINAL
        },
        None,
    );
}

fn send(operation: &'static str, command: Option<Value>) {
    with(|runtime| {
        let snapshot = runtime.state.get_untracked();
        if snapshot.busy {
            return;
        }
        runtime.debounce.take();
        let request = if let Some(command) = command {
            snapshot.continuation_request(command)
        } else {
            snapshot.continuation_replay_request(operation == REPLAY_FAILURE)
        };
        let result = request.and_then(|request| {
            runtime.dispatch(operation, request, snapshot, |state| {
                state.continuation.replay = None;
                state.status = match operation {
                    LIST => {
                        state.continuation = Default::default();
                        "Listing alternatives at the selected state…"
                    }
                    CHECK => {
                        state.continuation.checked = None;
                        "Checking the selected continuation…"
                    }
                    _ => "Replaying the selected trace…",
                }
                .into();
            })
        });
        if let Err(message) = result {
            runtime.fail(&message);
        }
    });
}

pub(super) fn accept(runtime: &mut Runtime, operation: &str, response: Value) {
    let report = &response["report"];
    let current = runtime.state.get_untracked();
    let expected_kind = match operation {
        LIST => LIST,
        CHECK => CHECK,
        _ => "replay",
    };
    if response["ok"] == true
        && (report["kind"] != expected_kind
            || (matches!(operation, LIST | CHECK)
                && report["through"].as_u64() != Some(current.selected_step as u64))
            || (operation == CHECK
                && current
                    .continuation
                    .choices
                    .as_ref()
                    .is_some_and(|choices| {
                        choices["report"]["trace_sha256"] != report["trace_sha256"]
                    })))
    {
        runtime.fail("The Worker returned continuation evidence for a different investigation.");
        return;
    }
    runtime.state.update(|state| {
        state.busy = false;
        state.status = if response["ok"] == false {
            "The checker could not complete the continuation request."
        } else {
            match operation {
                LIST => "Alternative list ready.",
                CHECK => "Continuation check complete.",
                REPLAY_FAILURE => "The continuation failure replayed successfully.",
                _ => "The original failure replayed successfully.",
            }
        }
        .into();
        match operation {
            LIST => state.continuation.choices = Some(response.into()),
            CHECK => state.continuation.checked = Some(response.into()),
            _ => state.continuation.replay = Some(response.into()),
        }
    });
}
