//! Bound the complete JSON envelope before issuing presentation evidence.
use std::{borrow::Cow, io};

#[cfg(feature = "model-session-study")]
use super::recording_check::ValidatedRecordingCheck;
use model_workbench_protocol::wire::{
    OutputBytesCutoff, WireDiagnostic, WireError, WireReply, WireSpan,
    bundle::{BUNDLE_PRESENTATION, BundleReport},
    check::VERIFIED_CHECK_PRESENTATION,
    continuation::{CONTINUATION_PRESENTATION, ContinuationReport},
    contrast::CONTRAST_PRESENTATION,
    describe::DescribeReport,
    fairness::{FAIRNESS_PRESENTATION, Relaxation},
    observation::INSPECT_PROPERTY_PRESENTATION,
    replay::{REPLAY_DIAGRAM_PRESENTATION, ReplayReport, SHORTEN_LOOP_PRESENTATION},
};
use model_workbench_protocol::{
    WorkUnits, diagram::Diagram, fairness::v1::Inspection, property_influence, shortening,
};
#[cfg(feature = "branch-observation-study")]
use model_workbench_protocol::{quality::live, wire::observation::COVERAGE_PRESENTATION};
#[cfg(feature = "model-session-study")]
use model_workbench_protocol::{
    recording::{RecordingContinuation, RecordingResponse},
    wire::recording::{RECORDING_CHECK_PRESENTATION, RECORDING_RESPONSE_PRESENTATION},
};
#[cfg(feature = "behavioral-reduction-study")]
use model_workbench_protocol::{
    reduced_safety::portable::Run as ReducedSafetyRun, reduction_plan,
    wire::reduction::REDUCTION_PRESENTATION,
};
use serde::Serialize;

use super::{
    Capped, Diagnostic, DiagnosticKind, Json, Session, WIRE_BYTE_LIMIT,
    comparison::ComparisonResult, contrast::ContrastResult, execute, ordinary::OrdinaryResult,
    verified_check::VerifiedResult,
};

pub(super) enum EngineReport {
    CompareFairness(ComparisonResult),
    Contrast(ContrastResult),
    ResolveBundle(BundleReport),
    Describe {
        report: DescribeReport<'static>,
        receipt: bool,
    },
    InspectProperty(property_influence::Report),
    Continuation(ContinuationReport),
    #[cfg(feature = "branch-observation-study")]
    InvariantCoverage(live::Report),
    #[cfg(feature = "branch-observation-study")]
    PendingCoverage(live::PendingReport),
    #[cfg(feature = "model-session-study")]
    CheckRecording(ValidatedRecordingCheck),
    #[cfg(feature = "model-session-study")]
    RecordingResponse(RecordingResponse),
    #[cfg(feature = "model-session-study")]
    RecordingContinuation(RecordingContinuation),
    #[cfg(feature = "behavioral-reduction-study")]
    InspectReduction(reduction_plan::Report<'static>),
    #[cfg(feature = "behavioral-reduction-study")]
    CheckReducedSafety(ReducedSafetyRun<'static>),
    InspectFairness {
        inspection: crate::FairnessAssumptions,
        pin_sha256: Option<String>,
        scenario: Cow<'static, str>,
        property: Cow<'static, str>,
        work_limit: WorkUnits,
    },
    RelaxFairness(Relaxation),
    OrdinaryCheck {
        report: OrdinaryResult,
        receipt: bool,
    },
    VerifiedCheck(VerifiedResult),
    Replay(ReplayReport),
    ReplayDiagram(Diagram),
    ShortenLoop(shortening::Report),
    #[cfg(feature = "shared-safety-study")]
    StudySafetyBatch(model_workbench_protocol::check::v2::StudyBatchReport<'static, Json>),
}

impl Session {
    /// Execute a request, reusing at most one successfully prepared source document.
    pub fn execute_json(&mut self, request: &str) -> String {
        match execute(request, self) {
            Ok(EngineReport::CompareFairness(report)) => self.encode_response::<WIRE_BYTE_LIMIT>(
                &WireReply::success(report),
                FAIRNESS_PRESENTATION,
            ),
            Ok(EngineReport::Contrast(report)) => self.encode_response::<WIRE_BYTE_LIMIT>(
                &WireReply::success(report),
                CONTRAST_PRESENTATION,
            ),
            Ok(EngineReport::ResolveBundle(report)) => {
                self.encode_canonical_report(report, BUNDLE_PRESENTATION)
            }
            Ok(EngineReport::Describe { report, receipt }) => {
                self.encode_canonical_report(report, receipt)
            }
            Ok(EngineReport::InspectProperty(report)) => {
                self.encode_canonical_report(report, INSPECT_PROPERTY_PRESENTATION)
            }
            Ok(EngineReport::Continuation(report)) => {
                self.encode_canonical_report(report, CONTINUATION_PRESENTATION)
            }
            #[cfg(feature = "branch-observation-study")]
            Ok(EngineReport::InvariantCoverage(report)) => {
                self.encode_canonical_report(report, COVERAGE_PRESENTATION)
            }
            #[cfg(feature = "branch-observation-study")]
            Ok(EngineReport::PendingCoverage(report)) => {
                self.encode_canonical_report(report, COVERAGE_PRESENTATION)
            }
            #[cfg(feature = "model-session-study")]
            Ok(EngineReport::CheckRecording(report)) => self.encode_response::<WIRE_BYTE_LIMIT>(
                &WireReply::success(report),
                RECORDING_CHECK_PRESENTATION,
            ),
            #[cfg(feature = "model-session-study")]
            Ok(EngineReport::RecordingResponse(report)) => {
                self.encode_canonical_report(report, RECORDING_RESPONSE_PRESENTATION)
            }
            #[cfg(feature = "model-session-study")]
            Ok(EngineReport::RecordingContinuation(report)) => {
                self.encode_canonical_report(report, RECORDING_RESPONSE_PRESENTATION)
            }
            #[cfg(feature = "behavioral-reduction-study")]
            Ok(EngineReport::InspectReduction(report)) => {
                self.encode_canonical_report(report, REDUCTION_PRESENTATION)
            }
            #[cfg(feature = "behavioral-reduction-study")]
            Ok(EngineReport::CheckReducedSafety(report)) => {
                self.encode_canonical_report(report, REDUCTION_PRESENTATION)
            }
            Ok(EngineReport::InspectFairness {
                inspection,
                pin_sha256,
                scenario,
                property,
                work_limit,
            }) => {
                let report = canonical_report(Inspection::Assumptions {
                    source_sha256: inspection.source_sha256.as_str().into(),
                    pin_sha256,
                    scenario,
                    property,
                    work_limit,
                    assumptions: super::contrast_assumptions(&inspection),
                });
                drop(inspection);
                self.encode_canonical_result(report, FAIRNESS_PRESENTATION)
            }
            Ok(EngineReport::RelaxFairness(report)) => {
                self.encode_canonical_report(report, FAIRNESS_PRESENTATION)
            }
            Ok(EngineReport::OrdinaryCheck { report, receipt }) => {
                self.encode_canonical_result(report.canonical(), receipt)
            }
            Ok(EngineReport::VerifiedCheck(report)) => {
                self.encode_canonical_result(report.canonical(), VERIFIED_CHECK_PRESENTATION)
            }
            Ok(EngineReport::Replay(report)) => {
                let receipt = report.requires_presentation();
                self.encode_canonical_report(report, receipt)
            }
            Ok(EngineReport::ReplayDiagram(report)) => {
                self.encode_canonical_report(report, REPLAY_DIAGRAM_PRESENTATION)
            }
            Ok(EngineReport::ShortenLoop(report)) => {
                self.encode_canonical_report(report, SHORTEN_LOOP_PRESENTATION)
            }
            #[cfg(feature = "shared-safety-study")]
            Ok(EngineReport::StudySafetyBatch(report)) => {
                self.encode_response::<WIRE_BYTE_LIMIT>(&WireReply::success(report), true)
            }
            Err(failure) => self.encode_response::<WIRE_BYTE_LIMIT>(
                &WireReply::<Json>::failure(failure.into_wire_error()),
                false,
            ),
        }
    }
}

// Keep transport failures separate from query diagnostics. Callers can
// distinguish a missing report from a report containing incomplete checks.
pub(super) enum WireFailure {
    Diagnostic(Diagnostic),
    OutputBytes(&'static str),
}

impl From<Diagnostic> for WireFailure {
    fn from(value: Diagnostic) -> Self {
        Self::Diagnostic(value)
    }
}

impl From<Diagnostic> for WireDiagnostic {
    fn from(diagnostic: Diagnostic) -> Self {
        Self {
            kind: diagnostic.kind,
            message: diagnostic.message,
            span: diagnostic.span.map(|span| WireSpan {
                start: span.start,
                end: span.end,
            }),
        }
    }
}

impl WireFailure {
    pub(super) fn into_wire_error(self) -> WireError {
        match self {
            Self::Diagnostic(diagnostic) => WireError::Diagnostic(diagnostic.into()),
            Self::OutputBytes(message) => WireError::OutputBytes(OutputBytesCutoff::new(message)),
        }
    }
}

pub(super) fn canonical_report(report: impl Serialize) -> Result<Json, Diagnostic> {
    // Existing consumers bind presentation receipts to the sorted report keys.
    serde_json::to_value(report).map_err(|error| {
        Diagnostic::new(
            DiagnosticKind::Evaluation,
            format!("encode wire report: {error}"),
        )
    })
}

impl Session {
    fn encode_canonical_report(&mut self, report: impl Serialize, receipt: bool) -> String {
        // Presentation verification observes sorted report keys. Keep that
        // encoding at the boundary while the producer carries the typed report.
        self.encode_canonical_result(canonical_report(report), receipt)
    }

    fn encode_canonical_result(
        &mut self,
        report: Result<Json, Diagnostic>,
        receipt: bool,
    ) -> String {
        match report {
            Ok(report) => {
                self.encode_response::<WIRE_BYTE_LIMIT>(&WireReply::success(report), receipt)
            }
            Err(error) => self.encode_response::<WIRE_BYTE_LIMIT>(
                &WireReply::<Json>::failure(WireFailure::from(error).into_wire_error()),
                false,
            ),
        }
    }

    pub(super) fn encode_response<const LIMIT: usize>(
        &mut self,
        result: &WireReply<impl Serialize>,
        receipt: bool,
    ) -> String {
        self.presentation_digest = None;
        let mut output = Capped::<LIMIT>(Vec::new());
        match serde_json::to_writer(&mut output, result) {
            Ok(()) => {
                if receipt {
                    use sha2::{Digest, Sha256};
                    self.presentation_digest = Some(Sha256::digest(&output.0).into());
                }
                String::from_utf8(output.0).expect("JSON is UTF-8")
            }
            Err(error) => {
                let failure = if error.io_error_kind() == Some(io::ErrorKind::FileTooLarge) {
                    WireFailure::OutputBytes("wire response exceeds size limit")
                } else {
                    Diagnostic::new(
                        DiagnosticKind::Evaluation,
                        format!("encode wire response: {error}"),
                    )
                    .into()
                };
                serde_json::to_string(&WireReply::<Json>::failure(failure.into_wire_error()))
                    .expect("diagnostic JSON")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;
    use sha2::{Digest, Sha256};

    #[test]
    fn encoder_errors_are_diagnostics_without_partial_output_or_a_receipt() {
        struct InvalidReport;

        impl Serialize for InvalidReport {
            fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
                Err(serde::ser::Error::custom("deliberate encoder failure"))
            }
        }

        let mut session = Session::default();
        let report = WireReply::success(json!({"kind": "verified_check"}));
        let expected = session.encode_response::<1024>(&report, true);
        assert!(session.presentation_sha256().is_some());
        let error = session.encode_response::<1024>(&WireReply::success(InvalidReport), true);
        assert_eq!(
            serde_json::from_str::<Json>(&error).unwrap(),
            json!({
                "ok": false,
                "error": {"kind": "evaluation", "message": "encode wire response: deliberate encoder failure", "span": null}
            })
        );
        assert!(session.presentation_sha256().is_none());
        assert_eq!(session.encode_response::<1024>(&report, true), expected);
        assert!(session.presentation_sha256().is_some());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]
        #[test]
        fn exact_encoded_boundary_issues_a_receipt_only_for_complete_bytes(
            chars in prop::collection::vec(prop_oneof![Just('é'), Just('"'), Just('\n'), Just('🦀'), Just('\\')], 0..32)
        ){
            let mut session=Session::default();
            let mut value=chars.into_iter().collect::<String>();
            let payload=|s:&str|json!({"ok":true,"report":{"kind":"verified_check","text":s}});
            let used=serde_json::to_vec(&payload(&value)).unwrap().len();
            value.push_str(&"x".repeat(256-used));
            let old_envelope=payload(&value);
            let expected=serde_json::to_string(&old_envelope).unwrap();
            let report=WireReply::success(old_envelope["report"].clone());
            prop_assert_eq!(expected.len(),256);
            let bytes=session.encode_response::<256>(&report, true);
            prop_assert_eq!(&bytes,&expected);
            prop_assert_eq!(session.presentation_digest,Some(Sha256::digest(bytes.as_bytes()).into()));
            let overflow=session.encode_response::<255>(&report, true);
            let reply:Json=serde_json::from_str(&overflow).unwrap();
            prop_assert_eq!(&reply["ok"],false);
            prop_assert_eq!(&reply["error"]["limit"],"output_bytes");
            prop_assert!(reply.get("report").is_none());
            prop_assert!(session.presentation_sha256().is_none());
            prop_assert_eq!(session.encode_response::<256>(&report, true),expected);
        }
    }
}
