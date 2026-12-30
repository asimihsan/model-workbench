mod batch;
pub use batch::{
    BehaviorContrastBatch, BehaviorContrastRow, MAX_CONTRAST_ALTERNATIVES,
    assess_behavior_contrast_batch,
};

mod behavior;
pub use behavior::distinguish::{
    DistinguishingOptions, DistinguishingReport, ScheduleFinding, SchedulePhase,
    find_distinguishing_schedule,
};
pub use behavior::distinguish_temporal::{
    TemporalDistinguishingOptions, TemporalDistinguishingReport, TemporalScheduleFinding,
    find_distinguishing_lasso,
};
mod fairness;

pub use behavior::{
    BehaviorAssessment, BehaviorBlockedCall, BehaviorDifference, BehaviorLoop, BehaviorObservable,
    BehaviorObservations, BehaviorPath, BehaviorTruthDifference, BehaviorValueDifference,
};
pub use fairness::{ContrastFairnessChanges, ContrastRuleEvidence, ContrastRuleOrigin};

use model_workbench_core as core;

use crate::{
    CheckOptions, CheckReport, DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, Document,
    FairnessAssumptions, Instance, ObservedCheck, Outcome, ReplayOptions, ReplayReport,
    comparison::preflight,
    elaborate::{Elaboration, SelectedQuery},
    encode_trace, inspect_fairness_assumptions,
    queries::{decode_constants, invalid, observe_selection},
    replay_with_options,
    trace::{assess_replayed_lasso, validate_temporal_trace_identity},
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
    pub origin: ContrastOrigin,
    pub check: Option<ObservedCheck>,
    pub trace: Option<VerifiedContrastTrace>,
    pub assumptions: Option<FairnessAssumptions>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContrastOrigin {
    Generated,
    Supplied,
}

#[derive(Debug)]
pub enum ContrastAssessment {
    NoBaselineViolation,
    /// Rows follow the alternative's raw grounding order. The same distinct
    /// obligation can appear more than once.
    Lasso(core::LassoAssessment),
    Behavior(BehaviorAssessment),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContrastMode {
    Fairness,
    Behavior,
}

impl ContrastMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fairness => "fairness",
            Self::Behavior => "behavior",
        }
    }
}

#[derive(Debug)]
pub struct ContrastReport {
    pub mode: ContrastMode,
    pub temporal: bool,
    pub source_sha256: String,
    pub property: String,
    pub instance: Option<Instance>,
    pub baseline: ContrastSide,
    pub alternative: ContrastSide,
    pub assessment: Option<ContrastAssessment>,
    pub binding_changes: Vec<BehaviorValueDifference>,
    pub fairness_changes: Option<ContrastFairnessChanges>,
    /// Checked distinct-obligation evidence, available after lasso assessment.
    pub rule_evidence: Option<Vec<ContrastRuleEvidence>>,
    pub status: ContrastStatus,
    pub work_limit: u64,
    /// Sum of the known stage charges. A stage with an unknown charge makes
    /// this a lower bound. Stages absent from the list were not attempted.
    pub work: u64,
    pub stages: Vec<ContrastWork>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ContrastOptions<'a> {
    pub work_limit: Option<u64>,
    pub instance: Option<&'a Instance>,
    /// Original trace bytes to replay in place of baseline search.
    pub baseline_trace: Option<&'a [u8]>,
    /// Variables to compare over the aligned part of a selected behavior path.
    pub observables: &'a [String],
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
    assess_fairness_contrast_with_options(
        document,
        property,
        baseline,
        alternative,
        &ContrastOptions {
            work_limit,
            ..Default::default()
        },
    )
}

/// Compare one exact common configuration. An explicit instance must agree
/// with both scenarios, including their individual fixed bindings. Facts
/// and initialization are checked under the ordinary metered search.
pub fn assess_fairness_contrast_with_options(
    document: &Document,
    property: &str,
    baseline: &str,
    alternative: &str,
    options: &ContrastOptions<'_>,
) -> Result<ContrastReport, Diagnostic> {
    if !options.observables.is_empty() {
        return Err(Diagnostic::new(
            DiagnosticKind::Input,
            "observables require behavior contrast",
        ));
    }
    let elaboration = preflight(
        document,
        property,
        &[baseline, alternative],
        options.instance,
        &CheckOptions::default(),
    )?;
    if options.instance.is_some() || options.baseline_trace.is_some() {
        let selected = elaboration.select(baseline, property, Default::default())?;
        if let Some(instance) = options.instance {
            // Scope, names and fixed values were checked for each side above.
            // Sort declarations are shared by both scenarios in this document.
            let SelectedQuery::Temporal { model, .. } = &selected.plan else {
                unreachable!("preflight selects temporal queries")
            };
            let meter = core::Meter::new(None);
            let constants = decode_constants(&selected, &instance.bindings, &meter)?;
            model
                .validate_pinned_constants(&constants, &meter)
                .map_err(invalid)?;
        }
        if let Some(bytes) = options.baseline_trace {
            let selection = crate::report::selection(&selected, baseline, property);
            validate_temporal_trace_identity(document, bytes, &selection, options.instance)?;
        }
    }
    Ok(run_contrast(
        document,
        &elaboration,
        property,
        (baseline, alternative),
        options,
        (ContrastMode::Fairness, true, None),
        None,
    ))
}

/// Follow a verified counterexample under a second fixed scenario.
pub fn assess_behavior_contrast(
    document: &Document,
    property: &str,
    baseline: &str,
    alternative: &str,
    options: &ContrastOptions<'_>,
) -> Result<ContrastReport, Diagnostic> {
    assess_behavior_contrast_at(document, property, baseline, alternative, options, None)
}

pub(crate) fn assess_behavior_contrast_at(
    document: &Document,
    property: &str,
    baseline: &str,
    alternative: &str,
    options: &ContrastOptions<'_>,
    selected_state: Option<usize>,
) -> Result<ContrastReport, Diagnostic> {
    let request = behavior::preflight(document, property, baseline, alternative, options)?;
    let mut report = run_contrast(
        document,
        &request.elaboration,
        property,
        (baseline, alternative),
        options,
        (ContrastMode::Behavior, request.temporal, selected_state),
        request.observations,
    );
    report.binding_changes = request.binding_changes;
    Ok(report)
}

fn run_contrast(
    document: &Document,
    elaboration: &Elaboration<'_>,
    property: &str,
    (baseline, alternative): (&str, &str),
    options: &ContrastOptions<'_>,
    (mode, temporal, selected_state): (ContrastMode, bool, Option<usize>),
    observations: Option<BehaviorObservations>,
) -> ContrastReport {
    let side = |scenario: &str| ContrastSide {
        scenario: scenario.to_owned(),
        origin: ContrastOrigin::Generated,
        check: None,
        trace: None,
        assumptions: None,
    };
    let mut result = ContrastReport {
        mode,
        temporal,
        source_sha256: document.source_sha256().to_owned(),
        property: property.to_owned(),
        instance: options.instance.cloned(),
        baseline: side(baseline),
        alternative: side(alternative),
        assessment: None,
        binding_changes: Vec::new(),
        fairness_changes: None,
        rule_evidence: None,
        status: ContrastStatus::Complete,
        work_limit: options.work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
        work: 0,
        stages: Vec::new(),
    };
    if options.baseline_trace.is_some() {
        result.baseline.origin = ContrastOrigin::Supplied;
    }
    if let Err(status) = execute(
        document,
        elaboration,
        options.baseline_trace,
        observations,
        &mut result,
        selected_state,
    ) {
        result.status = status;
    }
    result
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
    baseline_trace: Option<&[u8]>,
    observations: Option<BehaviorObservations>,
    report: &mut ContrastReport,
    selected_state: Option<usize>,
) -> Result<(), ContrastStatus> {
    use ContrastStage::*;

    let mut budget = Budget {
        limit: report.work_limit,
        work: &mut report.work,
        stages: &mut report.stages,
    };
    let property = &report.property;
    let pin = report.instance.as_ref();
    let baseline = &mut report.baseline;
    let alternative = &mut report.alternative;
    if let Some(bytes) = baseline_trace {
        let replay = replay_side(document, bytes, &mut budget, BaselineReplay)?;
        baseline.trace = Some(VerifiedContrastTrace {
            bytes: bytes.to_vec(),
            replay,
        });
    } else if check_side(
        document,
        elaboration,
        property,
        baseline,
        pin,
        &mut budget,
        BaselineCheck,
    )? == Outcome::Violation
    {
        verify_side(document, baseline, &mut budget, BaselineReplay)?;
    } else {
        report.assessment = Some(ContrastAssessment::NoBaselineViolation);
    }

    if report.temporal {
        inspect_side(
            document,
            property,
            baseline,
            pin,
            &mut budget,
            BaselineAssumptions,
        )?;
        inspect_side(
            document,
            property,
            alternative,
            pin,
            &mut budget,
            AlternativeAssumptions,
        )?;
        let inspected_a = baseline.assumptions.as_ref().expect("inspected baseline");
        let inspected_b = alternative
            .assumptions
            .as_ref()
            .expect("inspected alternative");
        report.fairness_changes = Some(fairness::changes(inspected_a, inspected_b));
    }
    if report.mode == ContrastMode::Fairness {
        let inspected_b = alternative
            .assumptions
            .as_ref()
            .expect("inspected alternative");
        if let Some(trace) = baseline.trace.as_ref() {
            let limit = budget.remaining()?;
            let meter = core::Meter::new(Some(limit));
            let assessed = (|| {
                let selected =
                    elaboration.select(&alternative.scenario, property, Default::default())?;
                let assessment = assess_replayed_lasso(&selected, trace.replay(), &meter)?;
                let evidence = fairness::join(&selected, inspected_b, &assessment)?;
                Ok::<_, Diagnostic>((assessment, evidence))
            })();
            budget.record(Assessment, Some(meter.work()));
            let (assessment, evidence) = assessed?;
            report.assessment = Some(ContrastAssessment::Lasso(assessment));
            report.rule_evidence = Some(evidence);
        }
    } else if let Some(trace) = baseline.trace.as_ref() {
        let meter = core::Meter::new(Some(budget.remaining()?));
        let mut assessment = BehaviorAssessment {
            observations: observations.map(Box::new),
            ..Default::default()
        };
        let result = (|| {
            behavior::assess(
                elaboration,
                property,
                trace.replay(),
                &alternative.scenario,
                &meter,
                &mut assessment,
                selected_state,
            )?;
            if let Some(fairness) = assessment
                .temporal
                .as_ref()
                .and_then(|loop_| loop_.fairness.as_ref())
            {
                let selected =
                    elaboration.select(&alternative.scenario, property, Default::default())?;
                let inspected_b = alternative
                    .assumptions
                    .as_ref()
                    .expect("inspected temporal alternative");
                report.rule_evidence = Some(fairness::join(&selected, inspected_b, fairness)?);
            }
            Ok::<_, Diagnostic>(())
        })();
        budget.record(Assessment, Some(meter.work()));
        if result.is_err()
            && let Some(loop_) = &mut assessment.temporal
        {
            loop_.fairness = None;
        }
        report.assessment = Some(ContrastAssessment::Behavior(assessment));
        result?;
    }

    let outcome = check_side(
        document,
        elaboration,
        property,
        alternative,
        pin,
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
    let survives = match assessment {
        Some(ContrastAssessment::Lasso(assessment)) => {
            assessment.rules.iter().all(|rule| !rule.rejects)
        }
        Some(ContrastAssessment::Behavior(assessment)) => {
            assessment.disposition() == Some("survives")
        }
        _ => false,
    };
    if outcome == Outcome::Holds && survives {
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
    pin: Option<&Instance>,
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
        pin,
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
        _ => Err(inconsistent("contrast check produced an unexpected outcome").into()),
    }
}

fn inspect_side(
    document: &Document,
    property: &str,
    side: &mut ContrastSide,
    pin: Option<&Instance>,
    budget: &mut Budget<'_>,
    stage: ContrastStage,
) -> Result<(), ContrastStatus> {
    let limit = budget.remaining()?;
    let inspected =
        inspect_fairness_assumptions(document, &side.scenario, property, pin, Some(limit));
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
    budget.remaining()?;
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
    let replay = replay_side(document, &bytes, budget, stage)?;
    side.trace = Some(verify_identity(checked, bytes, replay)?);
    Ok(())
}

fn replay_side(
    document: &Document,
    bytes: &[u8],
    budget: &mut Budget<'_>,
    stage: ContrastStage,
) -> Result<ReplayReport, ContrastStatus> {
    let remaining = budget.remaining()?;
    let replayed = replay_with_options(
        document,
        bytes,
        &ReplayOptions {
            work_limit: Some(remaining),
            ..Default::default()
        },
    );
    budget.record(stage, replayed.as_ref().ok().map(|replay| replay.work));
    replayed.map_err(ContrastStatus::from)
}

fn verify_identity(
    checked: &CheckReport,
    bytes: Vec<u8>,
    replay: ReplayReport,
) -> Result<VerifiedContrastTrace, Diagnostic> {
    if checked.selection != replay.selection
        || checked.instance.as_ref() != Some(&replay.instance)
        || checked.witness.as_ref() != Some(&replay.witness)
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
mod tests;
