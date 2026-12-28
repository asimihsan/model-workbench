//! Scoped model-quality observations backed by ordinary checks and strict replay.

use model_workbench_core as core;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{
    CheckOptions, Diagnostic, DiagnosticKind, Document, GroundedAction, Instance, ObservedCheck,
    Outcome, ReplayOptions, SelectionInfo, TriggerCoverage,
    elaborate::{Elaboration, SelectedQuery, Selection},
    lower_hex,
    queries::{evaluation, observe_selection},
    replay_with_options,
    report::selection,
    trace::{bad_trace, decode_call, decode_call_parts},
};

pub(crate) mod entities;
pub(crate) mod pending;

use entities::{EntityCoverageProjection, EntityProjectionReport};

pub const QUALITY_EVENT_LIMIT: usize = 64;

pub enum QualityProbe<'a> {
    Actions,
    Trigger,
    EntityTrigger(&'a EntityCoverageProjection),
    Fault,
    Witness {
        trace: &'a [u8],
        required: &'a [GroundedAction],
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityFinding {
    #[default]
    Unknown,
    TriggerPresent,
    TriggerAbsent,
    FaultReachable,
    FaultUnreachable,
    WitnessRequirementsMet,
    WitnessEventsMissing,
}

#[derive(Debug, Serialize)]
pub struct QualityEvent {
    pub required: GroundedAction,
    /// One-based position of the first matching named call.
    pub first_call: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct QualityWitness {
    pub trace_sha256: String,
    pub instance: Instance,
    pub calls: usize,
    /// If false, a missing first call is still unknown.
    pub complete: bool,
    pub events: Vec<QualityEvent>,
}

#[derive(Debug)]
pub struct QualityReport {
    pub selection: SelectionInfo,
    pub requested_instance: Option<Instance>,
    pub finding: QualityFinding,
    pub check: Option<ObservedCheck>,
    pub witness: Option<QualityWitness>,
    pub action_activity: Option<ActionActivityReport>,
    pub entity_projection: Option<EntityProjectionReport>,
    pub diagnostic: Option<Diagnostic>,
    pub work: u64,
    pub work_is_lower_bound: bool,
}

pub fn inspect_quality(
    document: &Document,
    scenario: &str,
    property: &str,
    instance: Option<&Instance>,
    probe: QualityProbe<'_>,
    work_limit: Option<u64>,
) -> Result<QualityReport, Diagnostic> {
    let elaboration = Elaboration::read(document.tree.root())?;
    let selected = elaboration.select(scenario, property, Default::default())?;
    match &probe {
        QualityProbe::Trigger if !matches!(&selected.plan, SelectedQuery::Temporal { .. }) => {
            return Err(input(
                "a trigger probe requires a declared temporal property",
            ));
        }
        QualityProbe::Fault
            if !matches!(
                &selected.plan,
                SelectedQuery::Behavior {
                    query: core::Query::Reachable(_),
                    ..
                }
            ) =>
        {
            return Err(input(
                "a fault probe requires a declared reachability target",
            ));
        }
        QualityProbe::Witness { required, .. }
            if required.is_empty() || required.len() > QUALITY_EVENT_LIMIT =>
        {
            return Err(input(format!(
                "a witness probe requires 1 to {QUALITY_EVENT_LIMIT} named events"
            )));
        }
        QualityProbe::Witness { .. }
            if matches!(&selected.plan, SelectedQuery::Structural { .. }) =>
        {
            return Err(input(
                "a witness probe requires a behavioral or temporal property",
            ));
        }
        _ => {}
    }
    let entity_projection = match &probe {
        QualityProbe::EntityTrigger(projection) => Some(entities::inspect(
            &selected,
            instance.is_some(),
            projection,
        )?),
        _ => None,
    };
    let mut report = QualityReport {
        selection: selection(&selected, scenario, property),
        requested_instance: instance.cloned(),
        finding: QualityFinding::Unknown,
        check: None,
        witness: None,
        action_activity: None,
        entity_projection,
        diagnostic: None,
        work: 0,
        work_is_lower_bound: false,
    };
    let limit = work_limit.unwrap_or(crate::DEFAULT_WORK_LIMIT);
    match probe {
        QualityProbe::Actions => {
            report.diagnostic = inspect_actions(&selected, instance, limit, &mut report).err();
        }
        QualityProbe::Witness { trace, required } => {
            report.diagnostic =
                inspect_witness(document, &selected, trace, required, limit, &mut report).err();
        }
        QualityProbe::Trigger | QualityProbe::EntityTrigger(_) | QualityProbe::Fault => {
            let options = CheckOptions {
                work_limit: Some(limit),
                ..Default::default()
            };
            let checked = observe_selection(
                document,
                scenario,
                property,
                instance,
                &options,
                Ok(selected),
                None,
            );
            report.work = checked.work;
            report.diagnostic = match &checked.result {
                Ok(result) if result.outcome == Outcome::Cutoff => Some(cutoff()),
                Ok(_) => None,
                Err(error) => Some(error.clone()),
            };
            report.finding = match probe {
                QualityProbe::Trigger | QualityProbe::EntityTrigger(_) => checked.trigger_finding(),
                QualityProbe::Fault => match checked.result.as_ref().map(|result| result.outcome) {
                    Ok(Outcome::Found) => QualityFinding::FaultReachable,
                    Ok(Outcome::Unreachable) => QualityFinding::FaultUnreachable,
                    _ => QualityFinding::Unknown,
                },
                QualityProbe::Actions | QualityProbe::Witness { .. } => unreachable!(),
            };
            report.check = Some(checked);
        }
    }
    Ok(report)
}

impl ObservedCheck {
    /// Summarize whether a temporal trigger was observed within the explored scope.
    pub fn trigger_finding(&self) -> QualityFinding {
        let TriggerCoverage::Observed {
            initialized_instances,
            scans,
            ..
        } = &self.trigger_coverage
        else {
            return QualityFinding::Unknown;
        };
        if scans
            .responses
            .iter()
            .any(|row| row.immediate != 0 || row.pending != 0)
        {
            return QualityFinding::TriggerPresent;
        }
        if *initialized_instances != 0
            && scans.exhaustive
            && scans.responses.iter().any(|row| row.no_trigger != 0)
            && self
                .result
                .as_ref()
                .is_ok_and(|result| result.outcome == Outcome::Holds)
        {
            return QualityFinding::TriggerAbsent;
        }
        QualityFinding::Unknown
    }
}

fn inspect_witness(
    document: &Document,
    selected: &Selection,
    bytes: &[u8],
    required: &[GroundedAction],
    limit: u64,
    report: &mut QualityReport,
) -> Result<(), Diagnostic> {
    let meter = core::Meter::new(Some(limit));
    let calls = typed_calls(selected, required, &meter);
    report.work = meter.work();
    let calls = calls?;
    let remaining = limit - report.work;
    if remaining == 0 {
        return Err(cutoff());
    }
    let replay = replay_with_options(
        document,
        bytes,
        &ReplayOptions {
            work_limit: Some(remaining),
            ..Default::default()
        },
    )
    .inspect_err(|_| report.work_is_lower_bound = true)?;
    report.work += replay.work;
    if replay.selection != report.selection
        || report
            .requested_instance
            .as_ref()
            .is_some_and(|pin| pin != &replay.instance)
    {
        return Err(bad_trace(
            "witness does not match the quality probe's selection or instance",
        ));
    }
    let mut witness = QualityWitness {
        trace_sha256: lower_hex(&Sha256::digest(bytes)),
        instance: replay.instance,
        calls: replay.witness.steps.len(),
        complete: false,
        events: required
            .iter()
            .cloned()
            .map(|required| QualityEvent {
                required,
                first_call: None,
            })
            .collect(),
    };
    let meter = core::Meter::new(Some(limit - report.work));
    let scanned = scan_events(
        selected,
        &replay.witness,
        &calls,
        &meter,
        &mut witness.events,
    );
    report.work += meter.work();
    if scanned.is_ok() {
        witness.complete = true;
        report.finding = if witness
            .events
            .iter()
            .all(|event| event.first_call.is_some())
        {
            QualityFinding::WitnessRequirementsMet
        } else {
            QualityFinding::WitnessEventsMissing
        };
    }
    report.witness = Some(witness);
    scanned
}

fn typed_calls(
    selected: &Selection,
    required: &[GroundedAction],
    meter: &core::Meter,
) -> Result<Vec<core::GroundedUpdate>, Diagnostic> {
    let model = match &selected.plan {
        SelectedQuery::Behavior { model, .. } => model.as_ref(),
        SelectedQuery::Temporal { model, .. } => model.as_ref(),
        SelectedQuery::Structural { .. } => {
            unreachable!("preflight rejects structural witness probes")
        }
    };
    required
        .iter()
        .map(|event| {
            let call = decode_call_parts(selected, &event.name, &event.arguments, meter).map_err(
                |error| {
                    if error.kind == DiagnosticKind::InvalidReplay {
                        input(error.message)
                    } else {
                        error
                    }
                },
            )?;
            if !model
                .accepts_call(&call, meter)
                .map_err(|error| probe_evaluation(error, meter))?
            {
                return Err(input(format!(
                    "invalid argument types for action {}",
                    event.name
                )));
            }
            Ok(call)
        })
        .collect()
}

fn scan_events(
    selected: &Selection,
    trace: &crate::Witness,
    required: &[core::GroundedUpdate],
    meter: &core::Meter,
    events: &mut [QualityEvent],
) -> Result<(), Diagnostic> {
    for (index, step) in trace.steps.iter().enumerate() {
        meter
            .charge()
            .map_err(|error| probe_evaluation(error, meter))?;
        if step.action == crate::STUTTER_ACTION {
            continue;
        }
        let actual = decode_call(selected, step, meter)?;
        for (expected, event) in required.iter().zip(&mut *events) {
            meter
                .charge()
                .map_err(|error| probe_evaluation(error, meter))?;
            if event.first_call.is_none() && expected == &actual {
                event.first_call = Some(index + 1);
            }
        }
        if events.iter().all(|event| event.first_call.is_some()) {
            break;
        }
    }
    Ok(())
}

fn probe_evaluation(error: core::Diagnostic, meter: &core::Meter) -> Diagnostic {
    if error == core::Diagnostic::WorkLimit {
        cutoff()
    } else {
        evaluation(error, meter.work())
    }
}

fn input(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}

fn cutoff() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Cutoff,
        "quality probe exhausted its work allowance",
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionActivityFinding {
    Disabled,
    EnabledNoChange,
    Changing,
    Unknown,
}

#[derive(Debug, Serialize)]
pub struct ActionActivityRow {
    pub action: String,
    pub named: u64,
    pub changing: u64,
    pub finding: ActionActivityFinding,
}

#[derive(Debug, Serialize)]
pub struct ActionActivityReport {
    pub exhaustive: bool,
    pub initialized_instances: u64,
    pub rows: Vec<ActionActivityRow>,
}

fn inspect_actions(
    selected: &Selection,
    pin: Option<&Instance>,
    limit: u64,
    report: &mut QualityReport,
) -> Result<(), Diagnostic> {
    let model = match &selected.plan {
        SelectedQuery::Behavior { model, .. } => model.as_ref(),
        SelectedQuery::Temporal { model, .. } => model.as_ref(),
        SelectedQuery::Structural { .. } => {
            return Err(input(
                "an action probe requires a behavioral or temporal property",
            ));
        }
    };
    let meter = core::Meter::new(Some(limit));
    let pinned = pin
        .map(|pin| {
            if pin.scope != selected.atoms {
                return Err(input("pinned scope does not match scenario"));
            }
            crate::queries::decode_constants(selected, &pin.bindings, &meter)
        })
        .transpose();
    report.work = meter.work();
    let (scan, activity) = model.scan_action_activity(pinned?.as_deref(), &meter);
    report.work = meter.work();
    let exhaustive =
        matches!(scan.verdict, core::Verdict::Holds) && scan.instances.initialized != 0;
    report.action_activity = Some(action_activity_report(
        selected.actions.iter().map(|action| action.name.clone()),
        activity,
        scan.instances.initialized,
        exhaustive,
    ));
    match scan.verdict {
        core::Verdict::Holds if exhaustive => Ok(()),
        core::Verdict::Cutoff => Err(cutoff()),
        core::Verdict::NoInstance => Err(crate::queries::no_instance()),
        core::Verdict::NoInitialState => Err(Diagnostic::new(
            DiagnosticKind::NoInitialState,
            "no initial state",
        )),
        core::Verdict::Invalid(error) => Err(crate::queries::invalid(error)),
        core::Verdict::EvaluationError(error) => Err(evaluation(error, report.work)),
        _ => Err(input("action scan returned an inconsistent verdict")),
    }
}

pub(crate) fn action_activity_report(
    actions: impl IntoIterator<Item = String>,
    counts: impl IntoIterator<Item = core::ActionActivity>,
    initialized_instances: u64,
    exhaustive: bool,
) -> ActionActivityReport {
    ActionActivityReport {
        exhaustive,
        initialized_instances,
        rows: actions
            .into_iter()
            .zip(counts)
            .map(|(name, count)| {
                let finding = if count.changing != 0 {
                    ActionActivityFinding::Changing
                } else if !exhaustive {
                    ActionActivityFinding::Unknown
                } else if count.named != 0 {
                    ActionActivityFinding::EnabledNoChange
                } else {
                    ActionActivityFinding::Disabled
                };
                ActionActivityRow {
                    action: name,
                    named: count.named,
                    changing: count.changing,
                    finding,
                }
            })
            .collect(),
    }
}
