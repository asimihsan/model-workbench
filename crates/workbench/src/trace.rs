mod guard;
mod projected;
mod shorten;
pub(crate) use projected::{encode_projected_lasso, encode_projected_trace};
pub use shorten::{
    LoopShortening, LoopShorteningOutcome, LoopShorteningPhase, shorten_temporal_loop,
};
mod temporal;

pub use temporal::{
    CONTINUATION_CHOICE_LIMIT, ChoiceCompleteness, ContinuationOutcome, TemporalBranchPoint,
    TemporalChoicesReport, TemporalContinuationReport, TemporalContinuationRequest,
    TemporalContinuationSession, continuation_choices, continue_temporal,
};
pub(crate) use temporal::{assess_replayed_lasso, validate_temporal_trace_identity};

pub(crate) use guard::guard_excerpt;
pub use guard::{GuardEvidence, ReplayGuardEdge, ReplayGuardReport};

use std::io::{self, Write};

use model_workbench_core as core;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::bindings::{charge_decode, decode};
use crate::elaborate::{SelectedQuery, Selection, elaborate_with_storage};
use crate::report::selection;
use crate::{
    Binding, CheckReport, Diagnostic, DiagnosticKind, Document, Instance, ReplayReport, Witness,
};

pub use core::{FairnessKind, ReplayDisablingEdges, ReplayFairnessPosition};

/// A replay that may also explain a temporal counterexample's fairness.
#[derive(Debug)]
pub struct ObservedReplay {
    pub report: ReplayReport,
    /// Present for validated temporal traces, including those without rules.
    pub fairness: Option<ReplayFairness>,
}

/// A validated replay and disabling-edge evidence for each shown rule.
#[derive(Debug)]
pub struct ObservedReplayTransitions {
    pub replay: ObservedReplay,
    /// Rows correspond to those in the inner fairness report.
    /// Finite traces have no rows.
    pub disabling_edges: Vec<ReplayDisablingEdges>,
}

/// Replay with separately budgeted guard diagnostics.
#[derive(Debug)]
pub struct ObservedReplayGuards {
    pub transitions: ObservedReplayTransitions,
    pub guards: ReplayGuardReport,
}

#[derive(Default)]
pub(crate) struct ReplayDetails {
    pub disabling_edges: Vec<ReplayDisablingEdges>,
    pub guards: Option<(u64, ReplayGuardReport)>,
}

/// Bounded observations from the loop of a validated temporal trace.
#[derive(Debug, PartialEq, Eq)]
pub struct ReplayFairness {
    /// Zero-based index of the first loop source in the witness.
    pub loop_start: usize,
    pub loop_positions: usize,
    pub shown_positions: usize,
    pub grounded_rules: usize,
    pub rules: Vec<ReplayFairnessRule>,
}

/// One grounded obligation. The position prefix is bounded independently of
/// the rule count; enabled and satisfied counts cover the whole loop.
#[derive(Debug, PartialEq, Eq)]
pub struct ReplayFairnessRule {
    /// Zero-based ordinal in the validator's grounding order.
    pub rule: usize,
    pub action: String,
    pub arguments: Vec<Binding>,
    pub kind: FairnessKind,
    pub enabled_count: usize,
    pub satisfied_count: usize,
    pub reason: ReplayFairnessReason,
    /// Positions start at the loop source. To find a displayed edge, index
    /// into the ordinary witness steps at `loop_start + offset`.
    pub positions: Vec<ReplayFairnessPosition>,
}

/// Why this rule accepts a validated repeating loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayFairnessReason {
    SatisfyingStatePair,
    WeakNotContinuouslyEnabled,
    StrongNeverEnabledInLoop,
}

pub const TRACE_BYTE_LIMIT: usize = 16 * 1024 * 1024;
const FINITE_VERSION: u32 = 1;
const TEMPORAL_VERSION: u32 = 2;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<T> {
    version: u32,
    sha256: String,
    payload: T,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trace {
    source_sha256: String,
    model: String,
    scenario: String,
    property: String,
    bindings: Vec<Binding>,
    witness: Witness,
}

#[derive(Serialize)]
struct Payload<'a> {
    source_sha256: &'a str,
    model: &'a str,
    scenario: &'a str,
    property: &'a str,
    bindings: &'a [Binding],
    witness: &'a Witness,
}

impl Trace {
    fn payload(&self) -> Payload<'_> {
        Payload {
            source_sha256: &self.source_sha256,
            model: &self.model,
            scenario: &self.scenario,
            property: &self.property,
            bindings: &self.bindings,
            witness: &self.witness,
        }
    }
}

/// Encode a check witness in the deterministic Workbench trace format.
pub fn encode_trace(report: &CheckReport) -> Result<Vec<u8>, Diagnostic> {
    let witness = report.witness.as_ref().ok_or_else(|| {
        Diagnostic::new(DiagnosticKind::Input, "check produced no witness to encode")
    })?;
    let instance = report
        .instance
        .as_ref()
        .ok_or_else(|| Diagnostic::new(DiagnosticKind::Input, "check witness has no instance"))?;
    let payload = Payload {
        source_sha256: &report.source_sha256,
        model: &report.selection.model,
        scenario: &report.selection.scenario,
        property: &report.selection.property,
        bindings: &instance.bindings,
        witness,
    };
    if let Some(lasso) = &report.lasso {
        encode(
            TEMPORAL_VERSION,
            temporal::TemporalPayload {
                base: payload,
                lasso,
            },
        )
    } else {
        encode(FINITE_VERSION, payload)
    }
}

fn encode(version: u32, payload: impl Serialize) -> Result<Vec<u8>, Diagnostic> {
    let envelope = Envelope {
        version,
        sha256: digest(&payload).map_err(encode_error)?,
        payload,
    };
    encode_bounded_json(&envelope)
}

pub(crate) fn encode_bounded_json(value: &impl Serialize) -> Result<Vec<u8>, Diagnostic> {
    let mut output = Capped::new(Vec::new());
    serde_json::to_writer(&mut output, value).map_err(encode_error)?;
    Ok(output.writer)
}

#[derive(Deserialize)]
struct Version {
    version: u32,
}

pub(crate) fn replay(
    document: &Document,
    bytes: &[u8],
    limit: u64,
    storage: core::StorageMode,
) -> Result<ReplayReport, Diagnostic> {
    replay_inner::<false>(document, bytes, limit, storage).map(|observed| observed.report)
}

pub(crate) fn replay_inner<const EXPLAIN: bool>(
    document: &Document,
    bytes: &[u8],
    limit: u64,
    storage: core::StorageMode,
) -> Result<ObservedReplay, Diagnostic> {
    replay_with_transitions_inner::<EXPLAIN>(document, bytes, limit, storage, None)
}

pub(crate) fn replay_with_transitions_inner<const EXPLAIN: bool>(
    document: &Document,
    bytes: &[u8],
    limit: u64,
    storage: core::StorageMode,
    details: Option<&mut ReplayDetails>,
) -> Result<ObservedReplay, Diagnostic> {
    let finite = || {
        replay_finite(document, bytes, limit, storage).map(|report| ObservedReplay {
            report,
            fairness: None,
        })
    };
    if bytes.len() > TRACE_BYTE_LIMIT {
        return Err(bad_trace(format!("trace exceeds {TRACE_BYTE_LIMIT} bytes")));
    }
    // Keep the legacy finite deserializer's positional input behavior.
    if bytes.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'[') {
        return finite();
    }
    let version = serde_json::from_slice::<Version>(bytes)
        .map_err(|error| bad_trace(format!("invalid trace JSON: {error}")))?
        .version;
    match version {
        FINITE_VERSION => finite(),
        TEMPORAL_VERSION => temporal::replay::<EXPLAIN>(document, bytes, limit, storage, details),
        _ => Err(bad_trace(format!("unsupported trace version {version}"))),
    }
}

fn read_finite_payload(document: &Document, bytes: &[u8]) -> Result<Trace, Diagnostic> {
    if bytes.len() > TRACE_BYTE_LIMIT {
        return Err(bad_trace(format!("trace exceeds {TRACE_BYTE_LIMIT} bytes")));
    }
    let Envelope {
        version,
        sha256,
        payload,
    } = serde_json::from_slice::<Envelope<Trace>>(bytes)
        .map_err(|error| bad_trace(format!("invalid trace JSON: {error}")))?;
    if version != FINITE_VERSION {
        return Err(bad_trace(format!("unsupported trace version {version}")));
    }
    if digest(&payload.payload()).map_err(|error| bad_trace(error.to_string()))? != sha256 {
        return Err(bad_trace("trace payload digest mismatch"));
    }
    if payload.source_sha256 != document.source_sha256 {
        return Err(bad_trace("trace source digest does not match this model"));
    }
    Ok(payload)
}

pub(crate) fn validate_finite_trace_identity(
    document: &Document,
    bytes: &[u8],
    selection: &crate::SelectionInfo,
) -> Result<(), Diagnostic> {
    let payload = read_finite_payload(document, bytes)?;
    if payload.model != selection.model
        || payload.scenario != selection.scenario
        || payload.property != selection.property
        || payload.bindings != selection.bindings
    {
        return Err(bad_trace(
            "baseline trace does not match the selected query and instance",
        ));
    }
    Ok(())
}

fn replay_finite(
    document: &Document,
    bytes: &[u8],
    limit: u64,
    storage: core::StorageMode,
) -> Result<ReplayReport, Diagnostic> {
    let payload = read_finite_payload(document, bytes)?;
    let selected = elaborate_with_storage(
        document.tree.root(),
        &payload.scenario,
        &payload.property,
        storage,
    )?;
    let info = selection(&selected, &payload.scenario, &payload.property);
    if payload.model != info.model {
        return Err(bad_trace("trace model does not match"));
    }
    let SelectedQuery::Behavior { model, query } = &selected.plan else {
        return Err(bad_trace("trace requires a behavioral query"));
    };
    let meter = core::Meter::new(Some(limit));
    let constants = if selected.constants.iter().all(|(_, fixed)| fixed.is_some()) {
        if payload.bindings != info.bindings {
            return Err(bad_trace("trace fixed bindings do not match"));
        }
        None
    } else {
        Some(
            crate::queries::decode_constants(&selected, &payload.bindings, &meter)
                .map_err(replay_input)?,
        )
    };
    let initial = decode(
        &selected.atoms,
        &selected.variables,
        &payload.witness.initial,
        &meter,
    )
    .map_err(replay_input)?;
    let edges = payload
        .witness
        .steps
        .iter()
        .map(|step| decode_edge(&selected, step, &meter).map_err(replay_input));
    let verified = if let Some(constants) = constants {
        model.validate_pinned_path(query, &constants, &initial, edges, &meter)
    } else {
        model.validate_fixed_path(query, &initial, edges, &meter)
    };
    verified.map_err(|error| match error {
        core::ReplayFailure::Decode(error) => error,
        core::ReplayFailure::Validation(error) => replay_error(error, meter.work()),
    })?;
    let work = meter.work();
    Ok(ReplayReport {
        selection: info,
        instance: Instance {
            scope: selected.atoms,
            bindings: payload.bindings,
        },
        witness: payload.witness,
        lasso: None,
        work,
    })
}

pub(crate) fn replay_error(error: core::ReplayError, work: u64) -> Diagnostic {
    use core::ReplayError as Error;
    let (kind, message) = match error {
        Error::Cutoff => (
            DiagnosticKind::Cutoff,
            format!("replay work cutoff after {work}"),
        ),
        Error::BadInstance => (
            DiagnosticKind::InvalidReplay,
            "trace constants do not match the declared types or fixed bindings".into(),
        ),
        Error::NoInstance => (
            DiagnosticKind::InvalidReplay,
            "trace instance violates a model fact".into(),
        ),
        Error::NoInitialState => (DiagnosticKind::NoInitialState, "no initial state".into()),
        Error::BadInitial => (
            DiagnosticKind::InvalidReplay,
            "invalid initial state".into(),
        ),
        Error::BadEdge(index) => (
            DiagnosticKind::InvalidReplay,
            format!("invalid witness edge {}", index + 1),
        ),
        Error::BadLasso => (
            DiagnosticKind::InvalidReplay,
            "invalid lasso trigger, closure, response, or fairness".into(),
        ),
        Error::BadEndpoint => (
            DiagnosticKind::InvalidReplay,
            "witness endpoint does not establish the selected outcome".into(),
        ),
        Error::InvalidQuery(error) => (DiagnosticKind::Input, format!("invalid query: {error:?}")),
        Error::Evaluation(error) => (
            crate::evaluation_kind(error),
            format!("replay evaluation failed: {error:?} (work {work})"),
        ),
    };
    Diagnostic::new(kind, message)
}

pub(crate) fn decode_edge(
    selected: &Selection,
    step: &crate::Step,
    meter: &core::Meter,
) -> Result<core::Edge, Diagnostic> {
    let call = decode_call(selected, step, meter)?;
    Ok(core::Edge {
        action: call.action,
        name: step.action.as_str().into(),
        bindings: call.bindings,
        target: decode(
            &selected.atoms,
            &selected.variables,
            &step.destination,
            meter,
        )?,
    })
}

pub(crate) fn decode_call(
    selected: &Selection,
    step: &crate::Step,
    meter: &core::Meter,
) -> Result<core::GroundedUpdate, Diagnostic> {
    decode_call_parts(selected, &step.action, &step.arguments, meter)
}

pub(crate) fn decode_call_parts(
    selected: &Selection,
    name: &str,
    arguments: &[Binding],
    meter: &core::Meter,
) -> Result<core::GroundedUpdate, Diagnostic> {
    charge_decode(meter)?;
    let (index, action) = selected
        .actions
        .iter()
        .enumerate()
        .find(|(_, action)| action.name == name)
        .ok_or_else(|| bad_trace(format!("unknown action {name}")))?;
    Ok(core::GroundedUpdate {
        action: index,
        bindings: decode(&selected.atoms, &action.parameters, arguments, meter)?,
    })
}

pub(crate) fn replay_input(mut error: Diagnostic) -> Diagnostic {
    if error.kind == DiagnosticKind::Input {
        error.kind = DiagnosticKind::InvalidReplay;
    }
    error
}

pub(crate) fn bad_trace(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::InvalidReplay, message)
}

fn encode_error(error: serde_json::Error) -> Diagnostic {
    if error.io_error_kind() == Some(io::ErrorKind::FileTooLarge) {
        return Diagnostic::new(
            DiagnosticKind::Cutoff,
            format!("trace exceeds {TRACE_BYTE_LIMIT} bytes"),
        );
    }
    Diagnostic::new(
        DiagnosticKind::Evaluation,
        format!("trace encoding failed: {error}"),
    )
}

fn digest(value: &impl Serialize) -> Result<String, serde_json::Error> {
    let mut writer = Capped::new(HashWriter(Sha256::new()));
    serde_json::to_writer(&mut writer, value)?;
    Ok(crate::lower_hex(&writer.writer.0.finalize()))
}

struct HashWriter(Sha256);

impl Write for HashWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Capped<W> {
    writer: W,
    written: usize,
}

impl<W: Write> Capped<W> {
    fn new(writer: W) -> Self {
        Self { writer, written: 0 }
    }
}

impl<W: Write> Write for Capped<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > TRACE_BYTE_LIMIT - self.written {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let written = self.writer.write(bytes)?;
        self.written += written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

#[cfg(test)]
mod tests;
