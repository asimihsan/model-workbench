//! Bound the complete JSON envelope before issuing presentation evidence.
use super::{Capped, Diagnostic, DiagnosticKind, Json, Session, error, json};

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

impl WireFailure {
    pub(super) fn response(self) -> Json {
        match self {
            Self::Diagnostic(diagnostic) => error(diagnostic),
            Self::OutputBytes(message) => {
                let mut reply = error(Diagnostic::new(DiagnosticKind::Cutoff, message));
                reply["error"]["limit"] = json!("output_bytes");
                reply
            }
        }
    }
}

impl Session {
    pub(super) fn encode_response<const LIMIT: usize>(&mut self, result: &Json) -> String {
        self.presentation_digest = None;
        let mut output = Capped::<LIMIT>(Vec::new());
        match serde_json::to_writer(&mut output, result) {
            Ok(()) => {
                if matches!(
                    result["report"]["kind"].as_str(),
                    Some(
                        "verified_check"
                            | "study_safety_batch_v1"
                            | "check_trace_v1"
                            | "check_artifacts_v1"
                            | "fairness_assumptions_v1"
                            | "fairness_comparison_v1"
                            | "fairness_relaxation_v1"
                            | "invariant_coverage_v1"
                            | "pending_coverage_v1"
                            | "replay_diagram_v1"
                            | "loop_shortening_v1"
                            | "reduced_safety_v1"
                    )
                ) || (result["report"]["kind"] == "description"
                    && (result["report"].get("fairness_groups").is_some()
                        || result["report"].get("reduction_choices").is_some()))
                    || matches!(
                        result["report"]["schema"].as_str(),
                        Some(
                            "model-workbench/reduction-plan/v1"
                                | "model-workbench/recording-check/v1"
                                | "model-workbench/operation-recording-check/v1"
                        )
                    )
                    || result["report"]["kind"] == "contrast"
                    || (result["report"]["kind"] == "replay"
                        && result["report"].get("fairness").is_some())
                {
                    use sha2::{Digest, Sha256};
                    self.presentation_digest = Some(Sha256::digest(&output.0).into());
                }
                String::from_utf8(output.0).expect("JSON is UTF-8")
            }
            Err(_) => serde_json::to_string(
                &WireFailure::OutputBytes("wire response exceeds size limit").response(),
            )
            .expect("diagnostic JSON"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use sha2::{Digest, Sha256};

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
            let report=payload(&value);
            let expected=serde_json::to_string(&report).unwrap();
            prop_assert_eq!(expected.len(),256);
            let bytes=session.encode_response::<256>(&report);
            prop_assert_eq!(&bytes,&expected);
            prop_assert_eq!(session.presentation_digest,Some(Sha256::digest(bytes.as_bytes()).into()));
            let overflow=session.encode_response::<255>(&report);
            let reply:Json=serde_json::from_str(&overflow).unwrap();
            prop_assert_eq!(&reply["ok"],false);
            prop_assert_eq!(&reply["error"]["limit"],"output_bytes");
            prop_assert!(reply.get("report").is_none());
            prop_assert!(session.presentation_sha256().is_none());
            prop_assert_eq!(session.encode_response::<256>(&report),expected);
        }
    }
}
