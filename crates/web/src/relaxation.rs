//! Read single scheduling changes alongside the original witness.
use crate::{artifact_digest::sha256, state::Inputs};
use model_workbench_protocol::fairness::{
    relaxation::{Artifact, Edit, Replay, Report, ResultRow, SelectedEvidence, Verdict},
    v1::Completion,
};
use serde_json::Value;

#[derive(Debug, Default)]
pub struct Results {
    pub identity: String,
    pub lines: Vec<String>,
    pub choices: Vec<(u8, String)>,
    pub pair: Option<Pair>,
}

#[derive(Debug)]
pub struct Pair {
    pub name: String,
    pub source: String,
    pub trace: String,
    pub steps: String,
}

pub fn read(
    response: &Value,
    inputs: &Inputs,
    receipt: bool,
    requested: Option<(u8, String)>,
) -> Result<Results, String> {
    let invalid = "The scheduling report did not match this query. Run it again.";
    if response["ok"] == false && response.get("report").is_none() {
        return Err(response["error"]["message"]
            .as_str()
            .unwrap_or(invalid)
            .into());
    }
    let outer = &response["report"];
    if !receipt
        || response["ok"] != true
        || response.get("error").is_some()
        || outer["kind"] != "fairness_relaxation_v1"
    {
        return Err(invalid.into());
    }
    let encoded = outer["relaxation"].to_string();
    let identity = sha256(encoded.as_bytes());
    let report = Report::decode(encoded.as_bytes()).map_err(|_| invalid)?;
    let mut results = Results {
        identity,
        ..Default::default()
    };
    let selected = match (requested, outer.get("selected_evidence")) {
        (None, None) => None,
        (Some((index, expected)), Some(value)) if expected == results.identity => {
            let selection =
                SelectedEvidence::decode(value.to_string().as_bytes()).map_err(|_| invalid)?;
            if index != selection.ordinal.get() {
                return Err(invalid.into());
            }
            Some(selection)
        }
        _ => return Err(invalid.into()),
    };
    if report.source_sha256 != sha256(inputs.source.as_bytes())
        || report.scenario != inputs.scenario
        || report.property != inputs.property
        || report.work_limit.0.to_string() != inputs.work_limit
        || report.inspection_limit.0 != 5_000_000
        || report.pin_sha256 != inputs.pin.as_ref().map(|p| sha256(p.text.as_bytes()))
    {
        return Err(invalid.into());
    }
    if let Some(pin) = &inputs.pin {
        let payload =
            crate::verified_report::configuration_payload(&pin.text, &report.source_sha256)
                .ok_or(invalid)?;
        if payload.instance != report.instance {
            return Err(invalid.into());
        }
    }
    let status = |phase| {
        if phase == Completion::Complete {
            "complete"
        } else {
            "incomplete"
        }
    };
    let replay_status =
        if report.evidence == Completion::Complete && report.verified_replay_work.0 == 0 {
            "none requested"
        } else {
            status(report.evidence)
        };
    let mut lines = vec![format!(
        "{} in {} · checks {} · replay {}",
        report.property,
        report.scenario,
        status(report.comparison),
        replay_status
    )];
    if report.rules.is_empty() {
        lines.push("No labeled assumptions. Only the baseline was requested. Add a label such as ‘assume Deliver: weak_fair(deliver())’ to test a change.".into());
    }
    if report.unlabeled_untested > 0 {
        lines.push(format!(
            "Unlabeled assumptions left in place: {}.",
            report.unlabeled_untested
        ));
    }
    let bindings = serde_json::to_value(&report.instance.bindings).map_err(|_| invalid)?;
    let mut baseline_holds = false;
    for row in report.rows {
        let (name, unchanged) = match row.edit {
            Edit::Baseline {} => ("Baseline".to_owned(), false),
            Edit::Weaken {
                label,
                unchanged_grounded_obligations,
            } => (
                format!("Weaken {label} to weak fairness"),
                unchanged_grounded_obligations,
            ),
            Edit::Drop {
                label,
                unchanged_grounded_obligations,
            } => (format!("Drop {label}"), unchanged_grounded_obligations),
        };
        if let ResultRow::Checked {
            source_sha256,
            result:
                Verdict::Violation {
                    replay: Replay::Verified { trace_sha256, .. },
                },
            ..
        } = &row.assessment
        {
            let ordinal = u8::try_from(row.ordinal).map_err(|_| invalid)?;
            results.choices.push((ordinal, name.clone()));
            if let Some(selection) = &selected
                && selection.ordinal.get() == ordinal
            {
                match &selection.artifact {
                    Artifact::SizeLimit {} => lines.push(format!(
                        "{name} · pair exceeds 2 MiB. Use the CLI with --trace-dir."
                    )),
                    Artifact::Pair { source, trace }
                        if sha256(source.as_bytes()) == *source_sha256
                            && sha256(trace.as_bytes()) == *trace_sha256 =>
                    {
                        results.pair = Some(Pair {
                            name: name.clone(),
                            source: source.clone(),
                            trace: trace.clone(),
                            steps: steps(trace, source_sha256, inputs, &bindings).ok_or(invalid)?,
                        });
                    }
                    _ => return Err(invalid.into()),
                }
            }
        }
        let trigger_note = match &row.assessment {
            ResultRow::Checked {
                result: Verdict::Holds {},
                trigger_coverage:
                    model_workbench_protocol::quality::v3::TriggerCoverage::Observed {
                        responses, ..
                    },
                ..
            } if responses
                .iter()
                .all(|scan| scan.immediate.0 == 0 && scan.pending.0 == 0) =>
            {
                " · no trigger observed, so this guarantee was never exercised"
            }
            _ => "",
        };
        let outcome = match row.assessment {
            ResultRow::Failed { diagnostic } => format!("unresolved · {}", diagnostic.message),
            ResultRow::Unstarted {} => "not started".into(),
            ResultRow::Checked { result, .. } => match result {
                Verdict::Cutoff {} => "inconclusive · work limit reached".into(),
                Verdict::Holds {} => {
                    if row.ordinal == 0 {
                        baseline_holds = true
                    }
                    "holds in this scope".into()
                }
                Verdict::Violation { replay } => {
                    let detail = match replay {
                        Replay::Verified { .. } => "replay verified".to_string(),
                        Replay::Failed { diagnostic } => {
                            format!("replay incomplete · {}", diagnostic.message)
                        }
                        Replay::Unstarted {} => "replay not started".into(),
                    };
                    let difference = if baseline_holds {
                        " · this change breaks progress"
                    } else {
                        ""
                    };
                    format!("violation · {detail}{difference}")
                }
            },
        };
        let same = if unchanged {
            " · same grounded obligations"
        } else {
            ""
        };
        lines.push(format!("{name} · {outcome}{same}{trigger_note}"));
    }
    lines.push(format!("Inspection used {} of {} units separately. Checks used {} and verified replays used {} of {} shared units.",report.inspection_work.0,report.inspection_limit.0,report.check_work.0,report.verified_replay_work.0,report.work_limit.0));
    if let Some(selection) = selected
        && !results
            .choices
            .iter()
            .any(|(i, _)| *i == selection.ordinal.get())
    {
        return Err(invalid.into());
    }
    results.lines = lines;
    Ok(results)
}

// The digest binds these labels to the exact engine-generated trace.
fn steps(trace: &str, source_sha256: &str, inputs: &Inputs, bindings: &Value) -> Option<String> {
    let raw: Value = serde_json::from_str(trace).ok()?;
    let payload = &raw["payload"];
    if &payload["bindings"] != bindings
        || payload["source_sha256"] != source_sha256
        || payload["scenario"] != inputs.scenario
        || payload["property"] != inputs.property
    {
        return None;
    }
    let steps = payload["witness"]["steps"].as_array()?;
    let start = usize::try_from(payload["lasso"]["loop_start"].as_u64()?).ok()?;
    if start >= steps.len() {
        return None;
    }
    let mut parts = Vec::new();
    for (index, step) in steps.iter().take(32).enumerate() {
        if index == start {
            parts.push("loop starts");
        }
        let action = step["action"].as_str()?;
        parts.push(if action == "@stutter" {
            "stay in this state"
        } else {
            action
        });
    }
    if steps.len() > 32 {
        parts.push("… see the saved trace for the rest");
    } else {
        parts.push("repeat the loop");
    }
    Some(parts.join(" → "))
}

pub fn panel(results: std::sync::Arc<Results>, busy: bool) -> impl leptos::IntoView {
    use leptos::prelude::*;
    let failure = RwSignal::new(false);
    let choices=results.choices.iter().map(|(ordinal,name)|{
        let index=*ordinal;
        view!{<button disabled=busy on:click=move |_| crate::runtime::collect_edit(index)>{format!("Show failure · {name}")}</button>}
    }).collect_view();
    let pair=results.pair.as_ref().map(|pair|{
        let source=results.clone();
        let trace=results.clone();
        let prefix=format!("scheduling-{}",&sha256(pair.trace.as_bytes())[..12]);
        let model_file=format!("{prefix}.model");
        let trace_file=format!("{prefix}.trace.json");
        view!{
            <div id="scheduling-pair" tabindex="-1">
                <h4>{format!("Replayed failure · {}",pair.name)}</h4>
                <p>{pair.steps.clone()}</p>
                <p>"Save both files. Replay this trace against the matching source. Your editor and current witness stay unchanged."</p>
                <div class="button-row">
                    <button on:click=move |_| if let Some(pair)=&source.pair {
                        failure.set(crate::bridge::download(&model_file,&pair.source).is_err());
                    }>"Save matching source"</button>
                    <button on:click=move |_| if let Some(pair)=&trace.pair {
                        failure.set(crate::bridge::download(&trace_file,&pair.trace).is_err());
                    }>"Save matching trace"</button>
                </div>
                {move ||failure.get().then_some("Could not start the download. Try again.")}
            </div>
        }
    });
    view! {
        <ul id="relaxation-results" tabindex="-1" aria-labelledby="relaxation-heading">{results.lines.iter().map(|line|view!{<li>{line.clone()}</li>}).collect_view()}</ul>
        {(!results.choices.is_empty()).then_some("Showing a failure reruns the comparison with the same work limit.")}
        <div class="button-row" id="scheduling-choices">{choices}</div>
        {pair}
    }
}
