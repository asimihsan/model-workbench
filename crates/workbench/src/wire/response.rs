//! Bound the complete JSON envelope before issuing presentation evidence.
use std::io;

use model_workbench_protocol::wire::{
    OutputBytesCutoff, WireDiagnostic, WireError, WireReply, WireSpan,
    replay::{REPLAY_DIAGRAM_PRESENTATION, ReplayReport, SHORTEN_LOOP_PRESENTATION},
};
use model_workbench_protocol::{diagram::Diagram, shortening};
use serde::Serialize;

use super::{Capped, Diagnostic, DiagnosticKind, Json, Session, WIRE_BYTE_LIMIT, execute};

pub(super) enum EngineReport {
    Json {
        report: Json,
        receipt: bool,
    },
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
            Ok(EngineReport::Json { report, receipt }) => {
                self.encode_response::<WIRE_BYTE_LIMIT>(&WireReply::success(report), receipt)
            }
            Ok(EngineReport::Replay(report)) => {
                let receipt = report.requires_presentation();
                self.encode_canonical_replay(report, receipt)
            }
            Ok(EngineReport::ReplayDiagram(report)) => {
                self.encode_canonical_replay(report, REPLAY_DIAGRAM_PRESENTATION)
            }
            Ok(EngineReport::ShortenLoop(report)) => {
                self.encode_canonical_replay(report, SHORTEN_LOOP_PRESENTATION)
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

pub(super) fn requires_presentation(report: &Json) -> bool {
    matches!(
        report["kind"].as_str(),
        Some(
            "fairness_assumptions_v1"
                | "fairness_comparison_v1"
                | "fairness_relaxation_v1"
                | "invariant_coverage_v1"
                | "pending_coverage_v1"
                | "reduced_safety_v1"
        )
    ) || matches!(
        report["schema"].as_str(),
        Some(
            "model-workbench/reduction-plan/v1"
                | "model-workbench/recording-check/v1"
                | "model-workbench/operation-recording-check/v1"
        )
    ) || report["kind"] == "contrast"
}

impl Session {
    fn encode_canonical_replay(&mut self, report: impl Serialize, receipt: bool) -> String {
        // Existing native replay verification reconstructs the digest from sorted
        // JSON report keys. Preserve that encoding as producers become typed.
        match serde_json::to_value(report) {
            Ok(report) => {
                self.encode_response::<WIRE_BYTE_LIMIT>(&WireReply::success(report), receipt)
            }
            Err(error) => self.encode_response::<WIRE_BYTE_LIMIT>(
                &WireReply::<Json>::failure(
                    WireFailure::from(Diagnostic::new(
                        DiagnosticKind::Evaluation,
                        format!("encode replay report: {error}"),
                    ))
                    .into_wire_error(),
                ),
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
