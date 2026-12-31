//! Route modeled recording evidence independently of the ordinary check result.

use super::{Runtime, with};
use leptos::prelude::{GetUntracked, Update};
use serde::de::DeserializeOwned;
use serde_json::Value;

pub(crate) type Receiver = Box<dyn FnOnce(Result<Value, String>) -> Acceptance>;

pub(crate) enum Acceptance {
    Recording,
    Complete,
    Cutoff,
    Invalid,
    Obsolete,
}

pub(crate) fn investigate_recording<T: DeserializeOwned>(
    request: Value,
    operation: &'static str,
    status: &'static str,
    receive: impl FnOnce(Result<T, String>) -> Acceptance + 'static,
) {
    let receiver: Receiver = Box::new(move |response| {
        receive(response.and_then(|report| {
            serde_json::from_value(report)
                .map_err(|_| "The Worker returned invalid model path evidence.".into())
        }))
    });
    with(|runtime| {
        let snapshot = runtime.state.get_untracked();
        if snapshot.busy {
            return;
        }
        runtime.debounce.take();
        match runtime.dispatch(operation, request, snapshot, |state| {
            state.status = status.into();
        }) {
            Ok(()) => {
                if let Some(pending) = &mut runtime.pending {
                    pending.recording_receiver = Some(receiver);
                }
            }
            Err(message) => runtime.fail(&message),
        }
    });
}

pub(super) fn accept(
    runtime: &mut Runtime,
    receiver: Receiver,
    operation: &str,
    mut response: Value,
    intact: bool,
) {
    let result = if response["ok"] == true && !intact {
        Err("The recording response changed in transit. Run the check again.".into())
    } else if response["ok"] == true {
        Ok(response["report"].take())
    } else if response["error"]["kind"] == "cutoff" && operation != "check_recording" {
        Err("Work limit reached before the model path investigation could complete.".into())
    } else {
        Err(response["error"]["message"]
            .as_str()
            .unwrap_or("The Worker could not investigate the recorded model path.")
            .to_owned())
    };
    let acceptance = receiver(result);
    runtime.state.update(|state| {
        state.busy = false;
        state.status = match acceptance {
            Acceptance::Recording => "Recording result available.",
            Acceptance::Complete => "Model path observation complete.",
            Acceptance::Cutoff => "Response observation reached its work limit.",
            Acceptance::Invalid => "Model path observation could not complete.",
            Acceptance::Obsolete => "The selected recording observation changed.",
        }
        .into();
    });
}
