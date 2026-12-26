use std::io::{self, Write};

use serde::Serialize;
use serde_json::{Value, json};

use crate::{BehaviorPath, ContrastAssessment, ContrastReport};

const STATE_BYTE_LIMIT: usize = 64 * 1024;

pub(super) fn encode(report: &ContrastReport, index: usize) -> Value {
    let witness = report
        .baseline
        .trace
        .as_ref()
        .map(|trace| &trace.replay().witness);
    let incoming = index
        .checked_sub(1)
        .and_then(|index| witness?.steps.get(index));
    let baseline = if index == 0 {
        witness.map(|witness| &witness.initial)
    } else {
        incoming.map(|step| &step.destination)
    };
    let baseline_json = baseline.filter(fits_display);
    let call = incoming
        .map(|step| IncomingCall {
            action: &step.action,
            arguments: &step.arguments,
        })
        .filter(fits_display);
    let (reached, difference) = match &report.assessment {
        Some(ContrastAssessment::Behavior(assessment)) if baseline.is_some() => {
            if let Some(selected) = assessment
                .selected_state
                .as_ref()
                .filter(|selected| selected.index == index)
            {
                (Some(true), selected.difference.as_ref())
            } else {
                let rejected = match &assessment.path {
                    BehaviorPath::InitialRejected => true,
                    BehaviorPath::Blocked(call) => index >= call.call,
                    BehaviorPath::Unfinished | BehaviorPath::Completed => false,
                };
                (rejected.then_some(false), None)
            }
        }
        Some(ContrastAssessment::Lasso(_)) if baseline.is_some() => (Some(true), None),
        _ => (None, None),
    };
    json!({
        "state": index,
        "baseline": baseline_json,
        "incoming_call": call,
        "incoming_call_omitted": incoming.is_some() && call.is_none(),
        "baseline_omitted": baseline.is_some() && baseline_json.is_none(),
        "alternative_reached": reached,
        "difference": difference,
    })
}

#[derive(Serialize)]
struct IncomingCall<'a> {
    action: &'a str,
    arguments: &'a [crate::Binding],
}

fn fits_display(value: &impl serde::Serialize) -> bool {
    serde_json::to_writer(StateAllowance(STATE_BYTE_LIMIT), value).is_ok()
}

struct StateAllowance(usize);

impl Write for StateAllowance {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(buffer.len())
            .ok_or(io::ErrorKind::FileTooLarge)?;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_byte_allowance_covers_exact_output_shape() {
        let overhead = serde_json::to_vec(&IncomingCall {
            action: "",
            arguments: &[],
        })
        .unwrap()
        .len();
        let action = "a".repeat(STATE_BYTE_LIMIT - overhead);
        assert!(fits_display(&IncomingCall {
            action: &action,
            arguments: &[]
        }));
        let over_limit = format!("{action}a");
        assert!(!fits_display(&IncomingCall {
            action: &over_limit,
            arguments: &[]
        }));
    }
}
