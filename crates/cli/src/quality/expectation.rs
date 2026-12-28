use std::num::NonZeroU64;

use Expectation::{AllPending, EntityPending, VisitedArms};
use model_workbench::{
    Diagnostic, DiagnosticKind, EntityProjectionFinding, Judgement, PendingCoverageReason,
    judge_pending_coverage,
};
use model_workbench_protocol::quality::manifest::Expectation;

use super::{ProbeReport, branch};
use crate::args;

pub(super) fn judge(
    expectation: &Expectation,
    report: &Result<ProbeReport, Diagnostic>,
) -> Result<(Judgement, Option<&'static str>), Diagnostic> {
    if let VisitedArms { arms } = expectation {
        return match report {
            Ok(ProbeReport::Branch(report)) => report.judge(arms),
            Ok(ProbeReport::Standard(_)) => {
                Err(args::input("no branch observation for the expectation"))
            }
            Err(error) => Ok(branch::unresolved(error)),
        };
    }
    let report = match report {
        Err(error) => return Ok(unresolved(expectation, error)),
        Ok(ProbeReport::Standard(report)) => report,
        Ok(ProbeReport::Branch(_)) => {
            return Err(args::input("no temporal observation for the expectation"));
        }
    };
    if let Some(error) = &report.diagnostic {
        return Ok(unresolved(expectation, error));
    }
    let check = report
        .check
        .as_ref()
        .ok_or_else(|| args::input("pending coverage did not produce a temporal check"))?;
    let bindings = match expectation {
        AllPending { bindings } => *bindings,
        EntityPending { projection } => NonZeroU64::new(projection.entities.len() as u64)
            .ok_or_else(|| args::input("entity coverage has no expected entities"))?,
        VisitedArms { .. } => {
            unreachable!("branch expectations are handled separately")
        }
    };
    let judged = judge_pending_coverage(check, bindings)?;
    if expectation.projection().is_some() && judged.judgement == Judgement::Met {
        match report
            .entity_projection
            .as_ref()
            .map(|report| report.finding)
        {
            Some(EntityProjectionFinding::Matches) => {}
            Some(EntityProjectionFinding::Mismatch) => {
                return Ok((Judgement::Unmet, Some("entity_projection_mismatch")));
            }
            None => return Err(args::input("entity coverage has no projection observation")),
        }
    }
    let reason = judged.reason.map(|reason| match reason {
        PendingCoverageReason::BindingCoverageMismatch => "binding_coverage_mismatch",
        PendingCoverageReason::Violation => "violation",
        PendingCoverageReason::Cutoff => "cutoff",
        PendingCoverageReason::CheckDiagnostic => "error",
    });
    Ok((judged.judgement, reason))
}

fn unresolved(expectation: &Expectation, error: &Diagnostic) -> (Judgement, Option<&'static str>) {
    (
        Judgement::Unresolved,
        Some(match error.kind {
            DiagnosticKind::Cutoff => "cutoff",
            DiagnosticKind::Unsupported if expectation.projection().is_some() => {
                "unsupported_projection"
            }
            _ => "error",
        }),
    )
}
