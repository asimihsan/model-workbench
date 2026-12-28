//! Human-readable output for the same checked result used by JSON v2.

use std::io::{self, Write};

#[cfg(feature = "owned-structural-solver")]
use model_workbench::satisfiability::{
    OwnedStructuralAnswer, StructuralProofPhase, VerifiedStructuralCutoff,
};
use model_workbench::{SolverCheckReport, SolverEvidence, SolverSelectionReason, SolverVerdict};

use super::{Report, artifact, proof};
use crate::render;

pub(super) fn check(
    out: &mut impl Write,
    report: &SolverCheckReport,
    explicit: bool,
) -> io::Result<()> {
    match &report.evidence {
        SolverEvidence::Exhaustive(exhaustive) => {
            if explicit {
                writeln!(out, "solver=exhaustive")?;
            }
            render::check(out, exhaustive)?;
        }
        SolverEvidence::ExhaustiveNoInstance(_) => {
            render::selection(out, report.selection())?;
            writeln!(out, "solver=exhaustive")?;
            writeln!(out, "verdict=no-admissible-configuration")?;
        }
        #[cfg(feature = "owned-structural-solver")]
        SolverEvidence::VerifiedOwned(owned) => {
            render::selection(out, report.selection())?;
            writeln!(out, "solver=owned")?;
            let evidence = &owned.evidence;
            let verdict = match report.verdict() {
                SolverVerdict::Query(outcome) => render::verdict(outcome),
                SolverVerdict::NoAdmissibleConfiguration => "no-admissible-configuration",
                _ => "unsupported",
            };
            writeln!(
                out,
                "verdict={verdict} work={} work_limit={}",
                evidence.work_used(),
                report.work_limit,
            )?;
            if let Some(cutoff) = evidence.cutoff {
                write_cutoff(out, cutoff, &evidence.answer)?;
            } else if let Some(proof) = &evidence.contradiction {
                let phase = phase_name(proof.phase);
                writeln!(out, "evidence=checked-contradiction phase={phase}")?;
            } else if report.instance().is_some() {
                writeln!(out, "evidence=typed-witness")?;
            }
            if let Some(instance) = report.instance() {
                writeln!(
                    out,
                    "instance {}",
                    render::bindings(instance.bindings.iter())
                )?;
            }
        }
        _ => return Err(io::Error::other("unrecognized automatic check evidence")),
    }
    if (explicit || !matches!(report.evidence, SolverEvidence::Exhaustive(_)))
        && let Some(reason) = selection_reason(report.solver.reason)
    {
        writeln!(out, "selection={reason}")?;
    }
    if let (Some(expectation), SolverVerdict::Query(verdict)) =
        (report.expectation(), report.verdict())
    {
        writeln!(
            out,
            "expect={} {}",
            render::verdict(expectation.outcome()),
            render::judgement(expectation.judge(verdict)),
        )?;
    }
    Ok(())
}

#[cfg(feature = "owned-structural-solver")]
fn phase_name(phase: StructuralProofPhase) -> &'static str {
    match phase {
        StructuralProofPhase::Target => "target",
        StructuralProofPhase::Facts => "facts",
    }
}

#[cfg(feature = "owned-structural-solver")]
fn write_cutoff(
    out: &mut impl Write,
    cutoff: VerifiedStructuralCutoff,
    answer: &OwnedStructuralAnswer,
) -> io::Result<()> {
    use VerifiedStructuralCutoff::*;
    let (stage, phase) = match cutoff {
        Search(phase) if *answer == OwnedStructuralAnswer::LearnedStorageCutoff => {
            ("learned-storage", Some(phase))
        }
        Search(phase) => ("search", Some(phase)),
        ProofRecording(phase) => ("proof-recording", Some(phase)),
        ProofChecking(phase) => ("proof-checking", Some(phase)),
        TypedVerification => ("typed-verification", None),
        _ => ("unspecified", None),
    };
    write!(out, "evidence=incomplete stage={stage}")?;
    if let Some(phase) = phase {
        write!(out, " phase={}", phase_name(phase))?;
    }
    writeln!(out)
}

fn selection_reason(reason: SolverSelectionReason) -> Option<&'static str> {
    use SolverSelectionReason::*;
    Some(match reason {
        Default => "default",
        Explicit => "explicit",
        ExistingCheckOptions => "requested check options",
        PinnedConfiguration => "pinned configuration",
        BehavioralQuery => "behavioral query",
        TemporalQuery => "temporal query",
        SolverUnavailable => "owned solver unavailable",
        SmallSearchSpace => "small search space",
        UnsupportedExpression => "expression outside the owned solver fragment",
        CompilationBounds => "owned solver compilation bounds",
        SupportedStructuralQuery => "supported structural query",
        _ => return None,
    })
}

pub(super) fn artifacts(out: &mut impl Write, report: &Report<'_>) -> io::Result<()> {
    if let Some(publication) = &report.proof {
        match publication {
            proof::Publication::Saved { sha256, .. } => {
                writeln!(out, "proof=saved sha256={sha256}")?
            }
            proof::Publication::Failed { diagnostic, .. } => {
                writeln!(out, "proof=failed {}", diagnostic.message)?;
            }
            proof::Publication::Unavailable => writeln!(out, "proof=unavailable")?,
        }
    }
    artifact(out, "trace", report.trace.as_ref())?;
    artifact(out, "instance", report.configuration.as_ref())
}

pub(super) fn artifact(
    out: &mut impl Write,
    name: &str,
    publication: Option<&artifact::Publication<'_>>,
) -> io::Result<()> {
    match publication {
        Some(artifact::Publication::Saved { sha256 }) => {
            writeln!(out, "{name}=saved sha256={sha256}")
        }
        Some(artifact::Publication::Failed { diagnostic }) => {
            writeln!(out, "{name}=failed {}", diagnostic.message)
        }
        Some(artifact::Publication::Unavailable) => writeln!(out, "{name}=unavailable"),
        None => Ok(()),
    }
}

#[cfg(all(test, feature = "owned-structural-solver"))]
mod tests {
    use super::*;

    #[test]
    fn text_distinguishes_learned_storage_from_search_work() {
        let cutoff = VerifiedStructuralCutoff::Search(StructuralProofPhase::Facts);
        for (answer, expected) in [
            (
                OwnedStructuralAnswer::Cutoff,
                "evidence=incomplete stage=search phase=facts\n",
            ),
            (
                OwnedStructuralAnswer::LearnedStorageCutoff,
                "evidence=incomplete stage=learned-storage phase=facts\n",
            ),
        ] {
            let mut text = Vec::new();
            write_cutoff(&mut text, cutoff, &answer).unwrap();
            assert_eq!(text, expected.as_bytes());
        }
    }
}
