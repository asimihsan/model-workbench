//! Route modeled recording evidence independently of the ordinary check result.

use super::{Runtime, with};
use leptos::prelude::{GetUntracked, Update};
use model_workbench_protocol::recording::RecordingResponse;
use serde_json::Value;

pub(crate) type Receiver = Box<dyn FnOnce(Result<RecordingResponse, String>) -> Acceptance>;

pub(crate) enum Acceptance {
    Complete,
    Cutoff,
    Invalid,
    Obsolete,
}

pub(crate) fn observe_recording_response(request: Value, receive: Receiver) {
    with(|runtime| {
        let snapshot = runtime.state.get_untracked();
        if snapshot.busy {
            return;
        }
        runtime.debounce.take();
        match runtime.dispatch("recording_response", request, snapshot, |state| {
            state.status = "Replaying the model path and observing responses…".into();
        }) {
            Ok(()) => {
                if let Some(pending) = &mut runtime.pending {
                    pending.recording_receiver = Some(receive);
                }
            }
            Err(message) => runtime.fail(&message),
        }
    });
}

pub(super) fn accept(runtime: &mut Runtime, receiver: Receiver, mut response: Value) {
    let result = if response["ok"] == true {
        serde_json::from_value(response["report"].take())
            .map_err(|_| "The Worker returned an invalid response observation.".into())
    } else if response["error"]["kind"] == "cutoff" {
        Err("Work limit reached before the model path could be replayed.".into())
    } else {
        Err(response["error"]["message"]
            .as_str()
            .unwrap_or("The Worker could not observe the recorded model path.")
            .to_owned())
    };
    let acceptance = receiver(result);
    runtime.state.update(|state| {
        state.busy = false;
        state.status = match acceptance {
            Acceptance::Complete => "Model path observation complete.",
            Acceptance::Cutoff => "Response observation reached its work limit.",
            Acceptance::Invalid => "Model path observation could not complete.",
            Acceptance::Obsolete => "The selected recording observation changed.",
        }
        .into();
    });
}
