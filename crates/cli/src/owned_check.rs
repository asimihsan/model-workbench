use std::{io::Write, path::PathBuf};

use model_workbench::{DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind};

use crate::result_json;

mod report;
use report::Report;

#[cfg(feature = "owned-structural-solver")]
mod proof;

pub(crate) struct Request {
    pub model: PathBuf,
    pub scenario: String,
    pub property: String,
    pub work_limit: Option<u64>,
    pub(crate) output: crate::check::Output,
    pub proof_out: Option<PathBuf>,
    pub proof_work_limit: Option<u64>,
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let limit = request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let mut report = Report::new(&request, limit);
    let result = check(&request, limit, &mut report);
    if request.output.is_json()
        && let Err(error) = &result
    {
        report.diagnostic = Some(result_json::diagnostic(error));
    }
    report.write(out, request.output.is_json())?;
    result
}

#[cfg(not(feature = "owned-structural-solver"))]
fn check(request: &Request, _limit: u64, _report: &mut Report<'_>) -> Result<u8, Diagnostic> {
    let _ = &request.model;
    Err(unsupported(
        "--solver owned requires a CLI build with the owned-structural-solver feature",
    ))
}

#[cfg(feature = "owned-structural-solver")]
fn check(request: &Request, limit: u64, report: &mut Report<'_>) -> Result<u8, Diagnostic> {
    use model_workbench::{Outcome, describe, satisfiability};
    use report::{Basis, Verdict};
    use satisfiability::OwnedStructuralAnswer;

    let mut digest = None;
    let document = result_json::source(&request.model, Some(&mut digest));
    report.source_sha256 = digest;
    let document = document?;
    let model = describe(&document)?;
    let expectation = model
        .queries
        .iter()
        .find(|query| query.scenario == request.scenario && query.property == request.property)
        .and_then(|query| query.expectation);
    report.model = Some(model.model);
    report.expected = expectation.map(|expected| expected.word());
    let (answer, evidence) =
        satisfiability::check_owned(&document, &request.scenario, &request.property, limit)?;
    let (verdict, basis, outcome) = match answer {
        OwnedStructuralAnswer::Match { .. } => (
            Verdict::InstanceFound,
            Basis::TypedTargetWitness,
            Some(Outcome::InstanceFound),
        ),
        OwnedStructuralAnswer::Violation { .. } => (
            Verdict::Violation,
            Basis::TypedTargetWitness,
            Some(Outcome::Violation),
        ),
        OwnedStructuralAnswer::Holds => (
            Verdict::Holds,
            Basis::SolverUnsatAndTypedFactsWitness,
            Some(Outcome::Holds),
        ),
        OwnedStructuralAnswer::NoMatch => (
            Verdict::InstanceNotFound,
            Basis::SolverUnsatAndTypedFactsWitness,
            Some(Outcome::InstanceNotFound),
        ),
        OwnedStructuralAnswer::NoAdmissibleConfiguration => (
            Verdict::NoAdmissibleConfiguration,
            Basis::SolverFactsUnsat,
            None,
        ),
        OwnedStructuralAnswer::Cutoff => {
            (Verdict::Cutoff, Basis::Incomplete, Some(Outcome::Cutoff))
        }
        OwnedStructuralAnswer::LearnedStorageCutoff => (
            Verdict::LearnedStorageCutoff,
            Basis::Incomplete,
            Some(Outcome::Cutoff),
        ),
        OwnedStructuralAnswer::Unsupported => {
            return Err(unsupported(
                "owned solver does not support this structural query",
            ));
        }
    };
    let judgement = outcome.and_then(|outcome| expectation.map(|expected| expected.judge(outcome)));
    report.outcome = Some(verdict);
    report.evidence_basis = Some(basis);
    report.judgement = judgement.map(crate::render::judgement);
    report.target = evidence.target.map(Into::into);
    report.facts = evidence.facts.map(Into::into);
    report.verification = evidence.verification.map(Into::into);
    report.instance = evidence.instance;
    if let Some(path) = &request.proof_out {
        proof::publish(&document, request, path, &answer, report)?;
    }
    Ok(outcome.map_or(2, |outcome| {
        crate::exit::Status::from_verdict(outcome, judgement).code()
    }))
}

fn unsupported(message: &str) -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::Unsupported,
        message: message.into(),
        span: None,
    }
}
