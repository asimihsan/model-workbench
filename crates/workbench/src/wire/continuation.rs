use model_workbench_protocol::{
    WorkUnits,
    wire::continuation::{
        CheckOutcome, Completeness, ContinuationArguments, ContinuationCommand, ContinuationReport,
    },
};
use sha2::{Digest, Sha256};

use crate::{
    ChoiceCompleteness, ContinuationOutcome, Diagnostic, ReplayOptions, TemporalBranchPoint,
    TemporalContinuationRequest, continuation_choices, continue_temporal,
};

pub(super) fn execute(
    session: &mut super::Session,
    request: ContinuationArguments<'_>,
) -> Result<ContinuationReport, Diagnostic> {
    let ContinuationArguments {
        source,
        scenario,
        property,
        instance,
        trace,
        through,
        command,
        work_limit,
    } = request;
    let options = ReplayOptions {
        work_limit: work_limit.map(|limit| limit.0),
        storage: session.storage,
    };
    let document = session.document(&source)?;
    let instance = crate::decode_instance(document, instance.as_bytes())
        .map_err(crate::trace::replay_input)?;
    let point = TemporalBranchPoint {
        trace: trace.as_bytes(),
        scenario: &scenario,
        property: &property,
        instance: &instance,
        through: through as usize,
    };
    match command {
        ContinuationCommand::Choices { limit } => {
            let report = continuation_choices(document, &point, limit as usize, &options)?;
            let completeness = match report.completeness {
                ChoiceCompleteness::Complete => Completeness::Complete,
                ChoiceCompleteness::Truncated => Completeness::Truncated,
                ChoiceCompleteness::Cutoff => Completeness::Cutoff,
            };
            Ok(ContinuationReport::Choices {
                trace_sha256: report.trace_sha256,
                through,
                choices: report.choices,
                completeness,
                work: WorkUnits(report.work),
            })
        }
        ContinuationCommand::Check { selected } => {
            let request = TemporalContinuationRequest {
                trace: point.trace,
                scenario: point.scenario,
                property: point.property,
                instance: point.instance,
                through: point.through,
                selected: &selected,
            };
            let report = continue_temporal(document, &request, &options)?;
            let result = match report.outcome {
                ContinuationOutcome::Disabled => CheckOutcome::Disabled { failure_trace: () },
                ContinuationOutcome::NotYetTriggered => {
                    CheckOutcome::NotYetTriggered { failure_trace: () }
                }
                ContinuationOutcome::Discharged => CheckOutcome::Discharged { failure_trace: () },
                ContinuationOutcome::NoFairFailure => {
                    CheckOutcome::NoFairFailure { failure_trace: () }
                }
                ContinuationOutcome::FairFailure { trace } => CheckOutcome::FairFailure {
                    failure_trace: String::from_utf8(trace).expect("trace is UTF-8"),
                },
                ContinuationOutcome::Cutoff => CheckOutcome::Cutoff { failure_trace: () },
            };
            Ok(ContinuationReport::Check {
                trace_sha256: crate::lower_hex(&Sha256::digest(point.trace)),
                through,
                selected,
                result,
                work: WorkUnits(report.work),
            })
        }
    }
}
