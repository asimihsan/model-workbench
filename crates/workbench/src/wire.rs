//! Stable JSON gateway shared by native callers and thin WASM bindings.
//! All semantic `u64` quantities use decimal strings, including work limits.
use crate::{CheckOptions, Diagnostic, DiagnosticKind};
use model_workbench_protocol::wire::check::{
    CheckOptions as WireCheckOptions, OrdinaryCheckArguments, PINNED_CHECK_PRESENTATION,
    PinnedCheckArguments, VERIFIED_CHECK_PRESENTATION, VerifiedCheckArguments,
};
use model_workbench_protocol::wire::continuation::CONTINUATION_PRESENTATION;
use model_workbench_protocol::wire::fairness::{
    CompareFairnessArguments, FAIRNESS_PRESENTATION, InspectFairnessArguments,
    RelaxFairnessArguments,
};
#[cfg(feature = "branch-observation-study")]
use model_workbench_protocol::wire::observation::COVERAGE_PRESENTATION;
use model_workbench_protocol::wire::observation::{
    INSPECT_PROPERTY_PRESENTATION, ObservationArguments,
};
#[cfg(feature = "model-session-study")]
use model_workbench_protocol::wire::recording::{
    CheckRecordingArguments, RECORDING_CHECK_PRESENTATION, RECORDING_RESPONSE_PRESENTATION,
    RecordingContinuationArguments, RecordingResponseArguments,
};
#[cfg(feature = "behavioral-reduction-study")]
use model_workbench_protocol::wire::reduction::{REDUCTION_PRESENTATION, ReductionArguments};
use serde_json::{Value as Json, json};
use std::io::{self, Write};

mod comparison;
pub use comparison::trigger_coverage;
mod continuation;
mod contrast;
#[cfg(feature = "branch-observation-study")]
mod coverage;
mod describe;
mod legacy;
mod ordinary;
#[cfg(feature = "model-session-study")]
mod recording_check;
#[cfg(feature = "model-session-study")]
mod recording_response;
pub use legacy::{legacy_result, temporal_phase};
#[cfg(feature = "behavioral-reduction-study")]
mod reduced_evidence;
#[cfg(feature = "behavioral-reduction-study")]
mod reduced_run;
#[cfg(feature = "behavioral-reduction-study")]
pub use reduced_evidence::ReducedEvidence;
#[cfg(feature = "behavioral-reduction-study")]
mod reduction;
#[cfg(feature = "behavioral-reduction-study")]
pub use reduction::reduction_decision;
mod relaxation;
mod replay;
mod request;
pub use request::{OPERATIONS, Operation};
use request::{Request, decode_request};
mod response;
use response::{EngineReport, WireFailure};
mod session;
mod shortening;
#[cfg(feature = "shared-safety-study")]
mod study_batch;
mod verified_check;
pub use contrast::{
    assumptions, behavior_status, contrast_assessment, contrast_assumptions, contrast_evidence,
    incomplete_contrast_stage,
};
pub use model_workbench_protocol::fairness::relaxation::verification_issue as fairness_relaxation_issue;
pub use session::Session;

pub const WIRE_BYTE_LIMIT: usize = 64 * 1024 * 1024;

/// Execute a bounded JSON request. Failures are returned as JSON diagnostics.
pub fn execute_json(request: &str) -> String {
    Session::default().execute_json(request)
}

fn execute(request: &str, session: &mut Session) -> Result<EngineReport, WireFailure> {
    let storage = session.storage;
    let report: Result<Json, Diagnostic> = match decode_request(request)? {
        Request::ResolveBundle { entry, bundle } => {
            let model = crate::BundleManifest::from_json(bundle)?.resolve(&entry)?;
            Ok(json!({"kind": "resolved_bundle", "source": model.source()}))
        }
        Request::CompareFairness(CompareFairnessArguments {
            source,
            scenarios,
            coordinates,
            property,
            instance,
            work_limit,
            reuse_graph,
        }) => {
            let report = comparison::execute(
                session.document(&source)?,
                &scenarios,
                coordinates.as_deref(),
                &property,
                instance.as_deref(),
                CheckOptions {
                    work_limit: Some(work_limit.0),
                    storage,
                    ..Default::default()
                },
                reuse_graph,
            )?;
            return Ok(EngineReport::Json {
                report,
                receipt: FAIRNESS_PRESENTATION,
            });
        }
        Request::RelaxFairness(RelaxFairnessArguments {
            evidence_row,
            source,
            scenario,
            property,
            instance,
            work_limit,
        }) => {
            let report = relaxation::execute(
                session.document(&source)?,
                &scenario,
                &property,
                instance.as_deref(),
                work_limit.0,
                evidence_row,
            )?;
            return Ok(EngineReport::Json {
                report,
                receipt: FAIRNESS_PRESENTATION,
            });
        }
        Request::InspectFairness(InspectFairnessArguments {
            source,
            scenario,
            property,
            instance,
            work_limit,
        }) => {
            let document = session.document(&source)?;
            use sha2::{Digest, Sha256};
            let pin = instance
                .as_deref()
                .map(|text| crate::decode_instance(document, text.as_bytes()))
                .transpose()?;
            let inspection = crate::inspect_fairness_assumptions(
                document,
                &scenario,
                &property,
                pin.as_ref(),
                Some(work_limit.0),
            )?;
            let report = response::canonical_report(
                model_workbench_protocol::fairness::v1::Inspection::Assumptions {
                    source_sha256: inspection.source_sha256.as_str().into(),
                    pin_sha256: instance
                        .as_ref()
                        .map(|text| crate::lower_hex(&Sha256::digest(text.as_bytes()))),
                    scenario,
                    property,
                    work_limit,
                    assumptions: contrast_assumptions(&inspection),
                },
            )?;
            return Ok(EngineReport::Json {
                report,
                receipt: FAIRNESS_PRESENTATION,
            });
        }
        #[cfg(feature = "behavioral-reduction-study")]
        Request::CheckReducedSafety(ReductionArguments { source, request }) => {
            let report = reduced_run::execute(session.document(&source)?, request)?;
            return Ok(EngineReport::Json {
                report,
                receipt: REDUCTION_PRESENTATION,
            });
        }
        #[cfg(feature = "behavioral-reduction-study")]
        Request::InspectReduction(ReductionArguments { source, request }) => {
            let report = reduction::inspect(session.document(&source)?, request)?;
            return Ok(EngineReport::Json {
                report,
                receipt: REDUCTION_PRESENTATION,
            });
        }
        Request::InspectProperty(ObservationArguments {
            source,
            scenario,
            property,
            work_limit,
        }) => {
            let report = crate::inspect_property_influence(
                session.document(&source)?,
                &scenario,
                &property,
                work_limit.0,
            )?;
            return Ok(EngineReport::Json {
                report: response::canonical_report(report)?,
                receipt: INSPECT_PROPERTY_PRESENTATION,
            });
        }
        Request::Describe(request) => {
            let receipt = request.requires_presentation();
            let report = describe::execute(session, request)?;
            // Preserve the established sorted JSON representation and presentation digest.
            return Ok(EngineReport::Json {
                report: json!(report),
                receipt,
            });
        }
        #[cfg(feature = "branch-observation-study")]
        Request::InvariantCoverage(ObservationArguments {
            source,
            scenario,
            property,
            work_limit,
        }) => {
            let report = coverage::inspect(
                session.document(&source)?,
                &scenario,
                &property,
                work_limit,
                storage,
            )?;
            return Ok(EngineReport::Json {
                report: response::canonical_report(report)?,
                receipt: COVERAGE_PRESENTATION,
            });
        }
        #[cfg(feature = "branch-observation-study")]
        Request::PendingCoverage(ObservationArguments {
            source,
            scenario,
            property,
            work_limit,
        }) => {
            let report = coverage::pending(
                session.document(&source)?,
                &scenario,
                &property,
                work_limit,
                storage,
            )?;
            return Ok(EngineReport::Json {
                report: response::canonical_report(report)?,
                receipt: COVERAGE_PRESENTATION,
            });
        }
        Request::Check(request) => {
            let receipt = request.requires_presentation();
            let OrdinaryCheckArguments {
                include_trace,
                include_instance,
                source,
                scenario,
                property,
                options,
            } = request;
            let document = session.document(&source)?;
            let options = check_options(options, storage);
            let report = crate::check_with_options(document, &scenario, &property, &options)?;
            let report =
                ordinary::present(report, Some(&options), include_trace, include_instance)?;
            return Ok(EngineReport::Json { report, receipt });
        }
        #[cfg(feature = "shared-safety-study")]
        Request::StudySafetyBatch(batch) => {
            let document = session.document(&batch.source)?;
            let options = CheckOptions {
                storage,
                work_limit: batch.work_limit.map(|limit| limit.0),
                ..CheckOptions::default()
            };
            return study_batch::execute(
                document,
                options,
                batch.filters,
                batch.share_safety,
                batch.solver,
                batch.include_instances,
            )
            .map(EngineReport::StudySafetyBatch);
        }
        Request::CheckPinned(PinnedCheckArguments {
            source,
            scenario,
            property,
            instance,
            options,
        }) => {
            let document = session.document(&source)?;
            let instance = crate::decode_instance(document, instance.as_bytes())?;
            let report = crate::check_instance_with_options(
                document,
                &scenario,
                &property,
                &instance,
                &check_options(options, storage),
            )?;
            let report = ordinary::present(report, None, false, false)?;
            return Ok(EngineReport::Json {
                report,
                receipt: PINNED_CHECK_PRESENTATION,
            });
        }
        Request::CheckVerified(VerifiedCheckArguments {
            source,
            scenario,
            property,
            solver,
            instance,
            options,
        }) => {
            let document = session.document(&source)?;
            let report = verified_check::execute(
                document,
                &scenario,
                &property,
                solver,
                instance.as_deref(),
                &check_options(options, storage),
            )?;
            return Ok(EngineReport::Json {
                report,
                receipt: VERIFIED_CHECK_PRESENTATION,
            });
        }
        Request::Contrast(request) => {
            let report = contrast::execute(session, request)?;
            return Ok(EngineReport::Json {
                report,
                receipt: model_workbench_protocol::wire::contrast::CONTRAST_PRESENTATION,
            });
        }
        Request::Continuation(request) => {
            let report = continuation::execute(session, request)?;
            return Ok(EngineReport::Json {
                report: response::canonical_report(report)?,
                receipt: CONTINUATION_PRESENTATION,
            });
        }
        #[cfg(feature = "model-session-study")]
        Request::CheckRecording(CheckRecordingArguments {
            source,
            scenario,
            mapping_kind,
            mapping,
            recording,
            work_limit,
        }) => {
            let report = recording_check::execute(
                session.document(&source)?,
                &scenario,
                mapping_kind,
                &mapping,
                &recording,
                work_limit.map_or(crate::DEFAULT_WORK_LIMIT, |units| units.0),
            )?;
            return Ok(EngineReport::Json {
                report,
                receipt: RECORDING_CHECK_PRESENTATION,
            });
        }
        #[cfg(feature = "model-session-study")]
        Request::RecordingResponse(RecordingResponseArguments {
            source,
            recording_report,
            property,
            grounding,
            work_limit,
        }) => {
            let report = recording_response::execute(
                session.document(&source)?,
                &recording_report,
                &property,
                grounding,
                work_limit.map_or(crate::DEFAULT_WORK_LIMIT, |units| units.0),
            )?;
            return Ok(EngineReport::Json {
                report: response::canonical_report(report)?,
                receipt: RECORDING_RESPONSE_PRESENTATION,
            });
        }
        #[cfg(feature = "model-session-study")]
        Request::RecordingContinuation(RecordingContinuationArguments {
            response:
                RecordingResponseArguments {
                    source,
                    recording_report,
                    property,
                    grounding,
                    work_limit,
                },
            trigger,
        }) => {
            let report = recording_response::continue_response(
                session.document(&source)?,
                &recording_report,
                &property,
                grounding,
                trigger,
                &crate::ReplayOptions {
                    work_limit: work_limit.map(|units| units.0),
                    storage,
                },
            )?;
            return Ok(EngineReport::Json {
                report: response::canonical_report(report)?,
                receipt: RECORDING_RESPONSE_PRESENTATION,
            });
        }
        Request::Replay(request) => {
            let report = replay::execute(session, request)?;
            return Ok(EngineReport::Replay(report));
        }
        Request::ShortenLoop(request) => {
            let report =
                shortening::execute(session, &request.source, &request.trace, request.work_limit)?;
            return Ok(EngineReport::ShortenLoop(report));
        }
        Request::ReplayDiagram(request) => {
            let report = replay::diagram(session, request)?;
            return Ok(EngineReport::ReplayDiagram(report));
        }
    };
    report
        .map(|report| EngineReport::Json {
            report,
            receipt: false,
        })
        .map_err(WireFailure::from)
}
fn check_options(options: WireCheckOptions, storage: crate::StorageMode) -> CheckOptions {
    use model_workbench_protocol::check::v2::ExecutionMode;
    CheckOptions {
        storage,
        work_limit: options.work_limit.map(|limit| limit.0),
        generation: options.generation,
        symmetry: options.symmetry,
        execution: match options.execution {
            ExecutionMode::Auto => crate::ExecutionMode::Auto,
            ExecutionMode::Enumerate => crate::ExecutionMode::Enumerate,
        },
    }
}

fn bad(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}
struct Capped<const LIMIT: usize>(Vec<u8>);
impl<const LIMIT: usize> Write for Capped<LIMIT> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > LIMIT - self.0.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_preserves_all_u64_digits() {
        for value in [0, (1u64 << 53) - 1, 1u64 << 53, (1u64 << 53) + 1, u64::MAX] {
            assert_eq!(
                serde_json::from_value::<crate::WorkUnits>(json!(value.to_string()))
                    .unwrap()
                    .0,
                value
            );
            let stats = crate::Stats {
                work: value,
                structural_work: value,
                transition_work: value,
                candidates_started: value,
                admissible_instances: value,
                states: value,
                named_edges: value,
            };
            let json = serde_json::to_value(
                model_workbench_protocol::check::v2::CheckStatistics::from(stats),
            )
            .unwrap();
            for value_json in json.as_object().unwrap().values() {
                assert_eq!(value_json.as_str().unwrap(), value.to_string());
            }
        }
        for invalid in ["-1", "+1", "01", "18446744073709551616", "", "1.0"] {
            assert!(serde_json::from_value::<crate::WorkUnits>(json!(invalid)).is_err());
        }
    }
}
