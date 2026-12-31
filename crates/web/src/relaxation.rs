//! Read single scheduling changes alongside the original witness.
use crate::{artifact_digest::sha256, state::Inputs};
use model_workbench_protocol::fairness::{
    relaxation::{Edit, Replay, Report, ResultRow, Verdict},
    v1::Completion,
};
use serde_json::Value;

pub fn read(response: &Value, inputs: &Inputs, receipt: bool) -> Result<Vec<String>, String> {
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
    let report = Report::decode(outer["relaxation"].to_string().as_bytes()).map_err(|_| invalid)?;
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
    Ok(lines)
}
