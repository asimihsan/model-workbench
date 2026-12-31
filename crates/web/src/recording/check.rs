//! Match raw observations in the Worker. Imports and runs share one evidence viewer.
use super::{FileSlot, LoadedPair, Origin, RecordingInvestigation, load};
use crate::{
    artifact_digest::sha256,
    bridge,
    runtime::{self, RecordingObservationAcceptance as Acceptance},
    state::AppState,
};
use leptos::prelude::*;
use model_workbench_protocol::recording::OBSERVATION_MAPPING_BYTE_LIMIT;
use serde_json::{Value, json};
use std::sync::Arc;

const INBOX: &str = include_str!("../../../../examples/durable-inbox/durable_inbox.model");
const MAPPING: &str = include_str!("../../../../site/docs/inbox-sample/mapping.json");
#[derive(Clone, Copy)]
struct Sample {
    label: &'static str,
    scenario: &'static str,
    recording: &'static str,
    reference: Option<(&'static str, &'static str)>,
}

const CASES: [Sample; 4] = [
    Sample {
        label: "Check A · Safe",
        scenario: "Safe",
        recording: include_str!("../../../../site/docs/inbox-sample/a.recording.json"),
        reference: Some((
            "A",
            include_str!("../../../../site/docs/inbox-sample/a.check.json"),
        )),
    },
    Sample {
        label: "Check B · Safe",
        scenario: "Safe",
        recording: include_str!("../../../../site/docs/inbox-sample/b.recording.json"),
        reference: Some((
            "B",
            include_str!("../../../../site/docs/inbox-sample/b.check.json"),
        )),
    },
    Sample {
        label: "Check C · Split",
        scenario: "Split",
        recording: include_str!("../../../../site/docs/inbox-sample/c.recording.json"),
        reference: Some((
            "C",
            include_str!("../../../../site/docs/inbox-sample/c.check.json"),
        )),
    },
    Sample {
        label: "Check interrupted capture",
        scenario: "Safe",
        recording: include_str!(
            "../../../../examples/durable-inbox/recordings/observation_timeout.recording.json"
        ),
        reference: None,
    },
];

// Compare the entire parsed report only after the ordinary recording and
// request checks. An uploaded report never establishes a fresh result.
fn compare(sample: Option<Sample>, report: &Value) -> Result<Origin, String> {
    let Some(Sample {
        recording,
        reference: Some((name, text)),
        ..
    }) = sample
    else {
        return Ok(Origin::Browser);
    };
    RecordingInvestigation::read(INBOX, recording, text)
        .map_err(|_| format!("Invalid saved report {name} for this recording."))?;
    let saved: Value =
        serde_json::from_str(text).map_err(|_| format!("Cannot read saved report {name}."))?;
    if saved["work_limit"] != report["work_limit"] {
        return Ok(Origin::OtherLimit);
    }
    if *report != saved {
        return Err(format!(
            "The browser result differs from saved report {name} at the same work limit."
        ));
    }
    Ok(Origin::Reproduced(name))
}

type Slot = RwSignal<FileSlot>;

fn content(slot: Slot) -> Option<Arc<str>> {
    slot.with_untracked(|s| s.content.clone().and_then(Result::ok))
}

pub(super) fn clear_report(slot: Slot) {
    replace(slot, None);
}

fn replace(slot: Slot, value: Option<&str>) {
    slot.update(|s| {
        s.ticket = s
            .ticket
            .checked_add(1)
            .expect("recording sequence exhausted");
        s.content = value.map(|text| Ok(Arc::from(text)));
        s.origin = Origin::Imported;
    });
}

#[derive(Clone, Copy)]
struct Panel {
    state: RwSignal<AppState>,
    recording: Slot,
    report: Slot,
    mapping: Slot,
    operation: RwSignal<bool>,
    wrong_scenario: Memo<Option<String>>,
}

impl Panel {
    fn run(self, sample: Option<Sample>) {
        let snapshot = self.state.get_untracked();
        if snapshot.busy
            || snapshot.description.is_none()
            || (sample.is_none() && self.wrong_scenario.get_untracked().is_some())
        {
            return;
        }
        let inputs = snapshot.inputs;
        let mut scenario = inputs.scenario;
        if let Some(case) = sample {
            if inputs.source != INBOX {
                return;
            }
            scenario = case.scenario.into();
            replace(self.recording, Some(case.recording));
            replace(self.mapping, Some(MAPPING));
            self.operation.set(false);
        }
        let (Some(recording), Some(mapping)) = (content(self.recording), content(self.mapping))
        else {
            return;
        };
        replace(self.report, None);
        let pair = LoadedPair {
            recording: self.recording,
            report: self.report,
            recording_ticket: self.recording.with_untracked(|s| s.ticket),
            report_ticket: self.report.with_untracked(|s| s.ticket),
        };
        let operation = self.operation.get_untracked();
        let kind = if operation {
            "operation"
        } else {
            "observation"
        };
        let source = inputs.source;
        let limit = inputs.work_limit;
        let request = json!({"operation":"check_recording","source":source,"scenario":scenario,
            "mapping_kind":kind,"recording":recording.as_ref(),"mapping":mapping.as_ref(),"work_limit":limit});
        runtime::investigate_recording(
            request,
            "check_recording",
            "Checking recorded commands…",
            move |result: Result<Value, String>| {
                if !pair.is_current() {
                    return Acceptance::Obsolete;
                }
                let checked = result.and_then(|report| {
                    let text = report.to_string();
                    let evidence = RecordingInvestigation::read(&source, &recording, &text)?;
                    if evidence.recording.scenario != scenario
                        || evidence.uses_operation_mapping != operation
                        || evidence.recording.mapping_sha256 != sha256(mapping.as_bytes())
                        || report["work_limit"] != limit
                    {
                        return Err(
                            "The result belongs to another scenario, mapping or work limit.".into(),
                        );
                    }
                    Ok((Arc::<str>::from(text), compare(sample, &report)?))
                });
                let acceptance = if checked.is_ok() {
                    Acceptance::Recording
                } else {
                    Acceptance::Invalid
                };
                self.report.update(|s| {
                    s.origin = checked
                        .as_ref()
                        .map_or(Origin::Browser, |(_, origin)| *origin);
                    s.content = Some(checked.map(|(text, _)| text));
                });
                acceptance
            },
        );
    }
}

#[component]
pub(super) fn CheckRecording(
    state: RwSignal<AppState>,
    recording: Slot,
    report: Slot,
) -> impl IntoView {
    let mapping = RwSignal::new(FileSlot::default());
    let operation = RwSignal::new(false);
    let recorded = Memo::new(move |_| {
        recording.with(|slot| {
            let text = slot.content.as_ref()?.as_ref().ok()?;
            model_workbench_protocol::recording::decode_recording(text.as_bytes())
                .ok()
                .map(|value| value.scenario)
        })
    });
    let wrong_scenario = Memo::new(move |_| {
        recorded
            .get()
            .filter(|name| state.with(|s| s.inputs.scenario != *name))
    });
    let panel = Panel {
        state,
        recording,
        report,
        mapping,
        operation,
        wrong_scenario,
    };
    let inbox = Memo::new(move |_| state.with(|s| s.inputs.source == INBOX));
    let unavailable = move || state.with(|s| s.busy || s.description.is_none());
    view! {
        {move || if inbox.get(){
            view!{
                <p>"A charge and its marker should survive a restart together. Compare the recorded deliveries with each design."</p>
                <div class="button-row">{CASES.into_iter().map(|case|view!{
                    <button disabled=unavailable on:click=move |_|panel.run(Some(case))>{case.label}</button>
                }).collect_view()}</div>
                <a href="../docs/recording-tutorial/#inspect-the-commands-one-at-a-time">"Return to the recording lesson"</a>
            }.into_any()
        }else{
            view!{<a href="?example=durable-inbox#recording-heading" target="_blank" rel="noopener">"Try the recorded deliveries in Durable Inbox (new tab)"</a>}.into_any()
        }}
        <p>"For your own run, open a recording and its mapping. The recording supplies the configuration and property. You can also inspect a saved CLI report with its recording."</p>
        <div class="button-row">
            <label class="file-button">"Open mapping"
                <input id="recording-mapping-file" type="file" accept=".json,application/json" on:change=move |ev|{
                    let input=event_target::<web_sys::HtmlInputElement>(&ev);
                    if let Some(file)=input.files().and_then(|files|files.get(0)){
                        replace(report,None);
                        load(file,OBSERVATION_MAPPING_BYTE_LIMIT,mapping);
                    }
                    input.set_value("");
                }/>
            </label>
            <label>"Mapping type"
                <select id="recording-mapping-kind" prop:value=move || if operation.get(){"operation"}else{"observation"}
                    on:change=move |ev|{
                        replace(report,None);
                        operation.set(event_target_value(&ev)=="operation");
                    }>
                    <option value="observation">"Observation"</option>
                    <option value="operation">"Operation"</option>
                </select>
            </label>
            <button id="check-recording" disabled=move ||unavailable() || wrong_scenario.with(Option::is_some) || state.with(|s|s.inputs.scenario.is_empty())
                || !mapping.with(|s|matches!(s.content,Some(Ok(_)))) || !recording.with(|s|matches!(s.content,Some(Ok(_))))
                on:click=move |_|panel.run(None)>
                {move ||state.with(|s|format!("Check recording using selected scenario · {}",s.inputs.scenario))}
            </button>
        </div>
        {move ||wrong_scenario.get().map(|name|view!{
            <p id="recording-scenario-hint">{format!("For a manual check of this recording, select {name}.")}</p>
        })}
        {move ||mapping.with(|s|s.content.as_ref().and_then(|result|match result {
            Err(message)=>Some(message.clone()),
            Ok(_)=>None,
        })).map(|message|view!{<p role="status">{message}</p>})}
    }
}

pub(super) fn download(pair: LoadedPair, error: RwSignal<Option<String>>) {
    if pair.is_current()
        && let Some(text) = content(pair.report)
        && bridge::download("recording-check.json", &text).is_err()
    {
        error.set(Some("Could not save the recording check.".into()));
    }
}
