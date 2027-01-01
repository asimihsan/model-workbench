//! Explicit solver selection with the portable v2 result contract.

use model_workbench_protocol::{
    check::v2::{CheckResultV2, SolverMode as RequestedSolver},
    wire::check::{VerifiedCheckKind, VerifiedCheckReport},
};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};

use crate::{
    CheckOptions, Diagnostic, Document, SolverCheckReport, SolverEvidence, SolverMode,
    check_pinned_with_solver, check_with_verified_solver, decode_instance, encode_solver_instance,
    encode_trace,
};

pub(super) struct VerifiedResult {
    report: SolverCheckReport,
    instance_artifact: Option<String>,
    trace: Option<String>,
    pin_sha256: Option<String>,
    canonical_keys: Option<Vec<String>>,
}

impl VerifiedResult {
    pub(super) fn canonical(self) -> Result<Json, Diagnostic> {
        super::response::canonical_report(VerifiedCheckReport {
            kind: VerifiedCheckKind::VerifiedCheck,
            result: CheckResultV2::from(&self.report),
            instance_artifact: self.instance_artifact,
            trace: self.trace,
            pin_sha256: self.pin_sha256,
            canonical_keys: self.canonical_keys.as_deref(),
        })
    }
}

pub(super) fn execute(
    document: &Document,
    scenario: &str,
    property: &str,
    requested: RequestedSolver,
    instance: Option<&str>,
    options: CheckOptions,
) -> Result<VerifiedResult, Diagnostic> {
    let solver = Some(match requested {
        RequestedSolver::Auto => SolverMode::Auto,
        RequestedSolver::Exhaustive => SolverMode::Exhaustive,
        RequestedSolver::Owned => SolverMode::Owned,
    });
    let report = if let Some(instance) = instance {
        check_pinned_with_solver(
            document,
            scenario,
            property,
            &decode_instance(document, instance.as_bytes())?,
            &options,
            solver,
        )?
    } else {
        check_with_verified_solver(document, scenario, property, &options, solver)?
    };
    let instance_artifact = report
        .instance()
        .map(|_| encode_solver_instance(&report).map(json_text))
        .transpose()?;
    let trace = match &report.evidence {
        SolverEvidence::Exhaustive(check) if check.witness.is_some() => {
            Some(json_text(encode_trace(check)?))
        }
        _ => None,
    };
    Ok(VerifiedResult {
        report,
        instance_artifact,
        trace,
        // A successful pinned safety check may carry no witness or assignment.
        pin_sha256: instance.map(|text| crate::lower_hex(&Sha256::digest(text.as_bytes()))),
        // User order affects the first witness and cutoffs even before certification.
        canonical_keys: options.symmetry.map(|rows| rows.keys),
    })
}

fn json_text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).expect("JSON UTF-8")
}

impl super::Session {
    /// Validate the reporting contract for an agent's verified check against
    /// this exact source and optional configuration. This is a consistency
    /// check only. It cannot authenticate evidence or establish reachability.
    pub fn matches_verified_evidence(
        &mut self,
        source: &str,
        report: &str,
        pin: Option<&str>,
    ) -> bool {
        use model_workbench_protocol::check::v2::{
            Budget, Evidence, SolverSelectionReason, Verdict,
        };
        if report.len() > super::WIRE_BYTE_LIMIT {
            return false;
        }
        let Ok(crate::strict_json::Strict(report)) = serde_json::from_str(report) else {
            return false;
        };
        let identity = pin.map(|text| json!(crate::lower_hex(&Sha256::digest(text.as_bytes()))));
        if report["kind"] != "verified_check" || report.get("pin_sha256") != identity.as_ref() {
            return false;
        }
        let artifact = match report.get("instance_artifact") {
            Some(Json::Null) => None,
            Some(Json::String(text)) => Some(text.as_str()),
            _ => return false,
        };
        let Ok(result) = CheckResultV2::decode(report["result"].to_string().as_bytes()) else {
            return false;
        };
        let Ok(document) = self.document(source) else {
            return false;
        };
        if result.source_sha256 != document.source_sha256()
            || result.selection.model != crate::elaborate::model_name(document.tree.root())
            || result.verdict == Verdict::Unsupported
            || result.solver.requested.is_none()
            || (result.solver.reason == SolverSelectionReason::PinnedConfiguration) != pin.is_some()
        {
            return false;
        }
        if let Evidence::StructuralSat(sat) = &result.evidence
            && !matches!(sat.work.budget, Budget::Verified { .. })
        {
            return false;
        }
        if let Some(pin) = pin
            && !decode_instance(document, pin.as_bytes())
                .is_ok_and(|value| result.matches_pin(&value))
        {
            return false;
        }
        match (&result.evidence, report.get("trace")) {
            (
                Evidence::Exhaustive {
                    witness: Some(witness),
                    lasso,
                    ..
                },
                Some(Json::String(text)),
            ) => {
                let Some(instance) = result.instance.as_deref() else {
                    return false;
                };
                if !crate::trace::encode_witness(
                    &result.source_sha256,
                    &result.selection,
                    instance,
                    witness,
                    lasso.as_deref(),
                )
                .is_ok_and(|canonical| canonical == text.as_bytes())
                {
                    return false;
                }
            }
            (
                Evidence::Exhaustive {
                    witness: Some(_), ..
                },
                _,
            ) => return false,
            (_, Some(Json::Null)) => {}
            _ => return false,
        }
        match (result.instance.as_deref(), artifact) {
            (None, None) => true,
            (Some(instance), Some(text)) => crate::configuration::encode_configuration(
                document.source_sha256(),
                &result.selection.model,
                &result.selection.scenario,
                instance.clone(),
            )
            .is_ok_and(|canonical| canonical == text.as_bytes()),
            _ => false,
        }
    }
}
