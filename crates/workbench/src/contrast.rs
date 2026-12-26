use model_workbench_core as core;

use crate::{
    CheckOptions, CheckReport, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document,
    FairnessAssumptions, ObservedCheck, Outcome, ReplayOptions, ReplayReport,
    comparison::preflight, elaborate::Elaboration, encode_trace, inspect_fairness_assumptions,
    queries::observe_selection, replay_with_options, report, trace::assess_replayed_lasso,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContrastStage {
    BaselineCheck,
    BaselineReplay,
    BaselineAssumptions,
    AlternativeAssumptions,
    Assessment,
    AlternativeCheck,
    AlternativeReplay,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ContrastWork {
    pub stage: ContrastStage,
    /// None means a failed stage did not expose its charge.
    pub charged: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ContrastStatus {
    Complete,
    Cutoff(Option<Diagnostic>),
    Error(Diagnostic),
}

#[derive(Debug)]
pub struct VerifiedContrastTrace {
    bytes: Vec<u8>,
    replay: ReplayReport,
}

impl VerifiedContrastTrace {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn replay(&self) -> &ReplayReport {
        &self.replay
    }
}

#[derive(Debug)]
pub struct ContrastSide {
    pub scenario: String,
    pub check: Option<ObservedCheck>,
    pub trace: Option<VerifiedContrastTrace>,
    pub assumptions: Option<FairnessAssumptions>,
}

#[derive(Debug)]
pub enum ContrastAssessment {
    NoBaselineViolation,
    /// Rows follow the alternative's raw grounding order. The same distinct
    /// obligation can appear more than once.
    Lasso(core::LassoAssessment),
}

#[derive(Debug)]
pub struct ContrastReport {
    pub source_sha256: String,
    pub property: String,
    pub baseline: ContrastSide,
    pub alternative: ContrastSide,
    pub assessment: Option<ContrastAssessment>,
    pub status: ContrastStatus,
    pub work_limit: u64,
    /// Sum of the known stage charges. A stage with an unknown charge makes
    /// this a lower bound. Stages absent from the list were not attempted.
    pub work: u64,
    pub stages: Vec<ContrastWork>,
}

/// Compare two declared temporal checks with the same fixed scope and bindings.
/// The alternative search is independent of the result for the baseline loop.
/// Invalid request identities fail before search. A partial execution retains
/// completed work and evidence in its report.
pub fn assess_fairness_contrast(
    document: &Document,
    property: &str,
    baseline: &str,
    alternative: &str,
    work_limit: Option<u64>,
) -> Result<ContrastReport, Diagnostic> {
    let elaboration = preflight(
        document,
        property,
        &[baseline, alternative],
        None,
        &CheckOptions::default(),
    )?;
    let side = |scenario: &str| ContrastSide {
        scenario: scenario.to_owned(),
        check: None,
        trace: None,
        assumptions: None,
    };
    let mut result = ContrastReport {
        source_sha256: document.source_sha256().to_owned(),
        property: property.to_owned(),
        baseline: side(baseline),
        alternative: side(alternative),
        assessment: None,
        status: ContrastStatus::Complete,
        work_limit: work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
        work: 0,
        stages: Vec::new(),
    };
    if let Err(status) = execute(document, &elaboration, &mut result) {
        result.status = status;
    }
    Ok(result)
}

impl From<Diagnostic> for ContrastStatus {
    fn from(error: Diagnostic) -> Self {
        if error.kind == DiagnosticKind::Cutoff {
            Self::Cutoff(Some(error))
        } else {
            Self::Error(error)
        }
    }
}

struct Budget<'a> {
    limit: u64,
    work: &'a mut u64,
    stages: &'a mut Vec<ContrastWork>,
}

impl Budget<'_> {
    fn remaining(&self) -> Result<u64, ContrastStatus> {
        let remaining = self.limit - *self.work;
        if remaining == 0 {
            Err(ContrastStatus::Cutoff(None))
        } else {
            Ok(remaining)
        }
    }

    fn record(&mut self, stage: ContrastStage, charged: Option<u64>) {
        self.stages.push(ContrastWork { stage, charged });
        *self.work += charged.unwrap_or(0);
    }
}

fn execute(
    document: &Document,
    elaboration: &Elaboration<'_>,
    report: &mut ContrastReport,
) -> Result<(), ContrastStatus> {
    use ContrastStage::*;

    let mut budget = Budget {
        limit: report.work_limit,
        work: &mut report.work,
        stages: &mut report.stages,
    };
    let property = &report.property;
    let baseline = &mut report.baseline;
    let alternative = &mut report.alternative;
    let outcome = check_side(
        document,
        elaboration,
        property,
        baseline,
        &mut budget,
        BaselineCheck,
    )?;
    if outcome == Outcome::Violation {
        verify_side(document, baseline, &mut budget, BaselineReplay)?;
    } else {
        report.assessment = Some(ContrastAssessment::NoBaselineViolation);
    }

    inspect_side(
        document,
        property,
        baseline,
        &mut budget,
        BaselineAssumptions,
    )?;
    inspect_side(
        document,
        property,
        alternative,
        &mut budget,
        AlternativeAssumptions,
    )?;
    if let Some(trace) = baseline.trace.as_ref() {
        let limit = budget.remaining()?;
        let meter = core::Meter::new(Some(limit));
        let assessed = (|| {
            let selected =
                elaboration.select(&alternative.scenario, property, Default::default())?;
            let assessment = assess_replayed_lasso(&selected, trace.replay(), &meter)?;
            let assumptions = alternative.assumptions.as_ref().expect("inspected");
            let mut raw = assumptions
                .groups
                .iter()
                .flat_map(|group| &group.obligation_indices);
            for row in &assessment.rules {
                let matched = raw.next().is_some_and(|&index| {
                    let obligation = &assumptions.obligations[index];
                    let action = &selected.actions[row.action];
                    obligation.kind == row.kind
                        && obligation.action == action.name
                        && obligation.arguments
                            == report::bindings(
                                &selected.atoms,
                                &action.parameters,
                                row.arguments.clone(),
                            )
                });
                if !matched {
                    return Err(inconsistent(
                        "alternative grounding order differs from inspection",
                    ));
                }
            }
            if raw.next().is_some() {
                return Err(inconsistent(
                    "alternative grounding count differs from inspection",
                ));
            }
            Ok(assessment)
        })();
        budget.record(Assessment, Some(meter.work()));
        report.assessment = Some(ContrastAssessment::Lasso(assessed?));
    }

    let outcome = check_side(
        document,
        elaboration,
        property,
        alternative,
        &mut budget,
        AlternativeCheck,
    )?;
    check_consistency(report.assessment.as_ref(), outcome)?;
    if outcome == Outcome::Violation {
        verify_side(document, alternative, &mut budget, AlternativeReplay)?;
    }
    Ok(())
}

fn check_consistency(
    assessment: Option<&ContrastAssessment>,
    outcome: Outcome,
) -> Result<(), Diagnostic> {
    if outcome == Outcome::Holds
        && let Some(ContrastAssessment::Lasso(assessment)) = assessment
        && assessment.rules.iter().all(|rule| !rule.rejects)
    {
        return Err(inconsistent(
            "validated baseline failure survives a holding alternative",
        ));
    }
    Ok(())
}

fn check_side(
    document: &Document,
    elaboration: &Elaboration<'_>,
    property: &str,
    side: &mut ContrastSide,
    budget: &mut Budget<'_>,
    stage: ContrastStage,
) -> Result<Outcome, ContrastStatus> {
    let options = CheckOptions {
        work_limit: Some(budget.remaining()?),
        ..Default::default()
    };
    let check = observe_selection(
        document,
        &side.scenario,
        property,
        None,
        &options,
        elaboration.select(&side.scenario, property, options.storage),
        None,
    );
    budget.record(stage, Some(check.work));
    let outcome = check
        .result
        .as_ref()
        .map(|report| report.outcome)
        .map_err(Clone::clone);
    side.check = Some(check);
    match outcome? {
        Outcome::Cutoff => Err(ContrastStatus::Cutoff(None)),
        outcome @ (Outcome::Holds | Outcome::Violation) => Ok(outcome),
        _ => Err(inconsistent("temporal check produced an unexpected outcome").into()),
    }
}

fn inspect_side(
    document: &Document,
    property: &str,
    side: &mut ContrastSide,
    budget: &mut Budget<'_>,
    stage: ContrastStage,
) -> Result<(), ContrastStatus> {
    let limit = budget.remaining()?;
    let inspected =
        inspect_fairness_assumptions(document, &side.scenario, property, None, Some(limit));
    budget.record(
        stage,
        inspected.as_ref().ok().map(|inspection| inspection.work),
    );
    side.assumptions = Some(inspected?);
    Ok(())
}

fn verify_side(
    document: &Document,
    side: &mut ContrastSide,
    budget: &mut Budget<'_>,
    stage: ContrastStage,
) -> Result<(), ContrastStatus> {
    let remaining = budget.remaining()?;
    let checked = side
        .check
        .as_ref()
        .expect("checked")
        .result
        .as_ref()
        .expect("violation");
    let bytes = match encode_trace(checked) {
        Ok(bytes) => bytes,
        Err(error) => {
            budget.record(stage, Some(0));
            return Err(error.into());
        }
    };
    let replayed = replay_with_options(
        document,
        &bytes,
        &ReplayOptions {
            work_limit: Some(remaining),
            ..Default::default()
        },
    );
    budget.record(stage, replayed.as_ref().ok().map(|replay| replay.work));
    side.trace = Some(verify_identity(checked, bytes, replayed?)?);
    Ok(())
}

fn verify_identity(
    checked: &CheckReport,
    bytes: Vec<u8>,
    replay: ReplayReport,
) -> Result<VerifiedContrastTrace, Diagnostic> {
    if checked.selection != replay.selection
        || checked.instance.as_ref() != Some(&replay.instance)
        || checked.witness.as_ref() != Some(&replay.witness)
        || replay.lasso.is_none()
        || checked.lasso != replay.lasso
    {
        return Err(inconsistent(
            "strict replay did not reproduce the selected failure",
        ));
    }
    Ok(VerifiedContrastTrace { bytes, replay })
}

fn inconsistent(message: &str) -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Evaluation,
        format!("contrast consistency error: {message}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_independent_hold_cannot_override_a_surviving_validated_failure() {
        let survives = ContrastAssessment::Lasso(core::LassoAssessment {
            loop_positions: 1,
            ..Default::default()
        });
        assert_eq!(
            check_consistency(Some(&survives), Outcome::Holds)
                .unwrap_err()
                .kind,
            DiagnosticKind::Evaluation
        );
        assert!(check_consistency(Some(&survives), Outcome::Violation).is_ok());
        assert!(check_consistency(Some(&survives), Outcome::Cutoff).is_ok());
    }
}
