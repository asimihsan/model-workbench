//! Stable JSON gateway shared by native callers and thin WASM bindings.
//! All semantic `u64` quantities use decimal strings, including work limits.
use crate::{CanonicalRows, CheckOptions, Diagnostic, DiagnosticKind, GenerationMode};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use std::io::{self, Write};

mod comparison;
pub use comparison::trigger_coverage;
mod continuation;
mod contrast;
#[cfg(feature = "branch-observation-study")]
mod coverage;
mod legacy;
mod ordinary;
#[cfg(feature = "model-session-study")]
mod recording_check;
#[cfg(feature = "model-session-study")]
mod recording_response;
pub use legacy::{legacy_result, temporal_phase};
#[cfg(feature = "behavioral-reduction-study")]
mod reduced_evidence;
#[cfg(feature = "behavioral-reduction-study")]
mod reduced_run;
#[cfg(feature = "behavioral-reduction-study")]
pub use reduced_evidence::ReducedEvidence;
#[cfg(feature = "behavioral-reduction-study")]
mod reduction;
#[cfg(feature = "behavioral-reduction-study")]
pub use reduction::reduction_decision;
mod relaxation;
mod replay;
mod session;
mod shortening;
#[cfg(feature = "shared-safety-study")]
mod study_batch;
mod verified_check;
pub use contrast::{
    assumptions, behavior_status, contrast_assessment, contrast_assumptions, contrast_evidence,
    incomplete_contrast_stage,
};
pub use session::Session;

pub const WIRE_BYTE_LIMIT: usize = 64 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    ResolveBundle {
        entry: String,
        bundle: Json,
    },
    CompareFairness {
        source: String,
        scenarios: Vec<String>,
        #[serde(default, deserialize_with = "supplied_coordinates")]
        coordinates: Option<Vec<Vec<u8>>>,
        property: String,
        instance: Option<String>,
        work_limit: crate::WorkUnits,
        #[serde(default = "reuse_by_default")]
        reuse_graph: bool,
    },
    RelaxFairness {
        #[serde(default, deserialize_with = "supplied_row")]
        evidence_row: Option<u8>,
        source: String,
        scenario: String,
        property: String,
        instance: Option<String>,
        work_limit: crate::WorkUnits,
    },
    InspectFairness {
        source: String,
        scenario: String,
        property: String,
        instance: Option<String>,
        work_limit: crate::WorkUnits,
    },
    #[cfg(feature = "behavioral-reduction-study")]
    CheckReducedSafety {
        source: String,
        request: model_workbench_protocol::reduction_plan::Request<'static>,
    },
    #[cfg(feature = "behavioral-reduction-study")]
    InspectReduction {
        source: String,
        request: model_workbench_protocol::reduction_plan::Request<'static>,
    },
    InspectProperty {
        source: String,
        scenario: String,
        property: String,
        work_limit: crate::WorkUnits,
    },
    Describe {
        source: String,
        #[serde(default)]
        include_variables: bool,
        #[serde(default)]
        include_fairness_groups: bool,
        #[serde(default)]
        include_reduction_choices: bool,
        #[serde(default)]
        include_locations: bool,
        #[serde(default)]
        include_action_locations: bool,
        #[serde(default)]
        filters: model_workbench_protocol::check::v2::BatchFilters,
    },
    #[cfg(feature = "branch-observation-study")]
    InvariantCoverage {
        source: String,
        scenario: String,
        property: String,
        work_limit: crate::WorkUnits,
    },
    #[cfg(feature = "branch-observation-study")]
    PendingCoverage {
        source: String,
        scenario: String,
        property: String,
        work_limit: crate::WorkUnits,
    },
    Check {
        #[serde(default)]
        include_trace: bool,
        #[serde(default)]
        include_instance: bool,
        source: String,
        scenario: String,
        property: String,
        #[serde(default)]
        options: Options,
    },
    #[cfg(feature = "shared-safety-study")]
    StudySafetyBatch {
        source: String,
        filters: model_workbench_protocol::check::v2::BatchFilters,
        share_safety: bool,
        #[serde(default)]
        include_instances: bool,
        #[serde(default = "study_batch::default_solver")]
        solver: model_workbench_protocol::check::v2::SolverMode,
        work_limit: Option<String>,
    },
    CheckPinned {
        source: String,
        scenario: String,
        property: String,
        instance: String,
        #[serde(default)]
        options: Options,
    },
    CheckVerified {
        source: String,
        scenario: String,
        property: String,
        solver: model_workbench_protocol::check::v2::SolverMode,
        instance: Option<String>,
        #[serde(default)]
        options: Options,
    },
    Contrast {
        source: String,
        mode: contrast::Mode,
        baseline: String,
        alternative: String,
        property: String,
        instance: Option<String>,
        baseline_trace: Option<String>,
        #[serde(default)]
        observables: Vec<String>,
        state: Option<u32>,
        work_limit: Option<String>,
    },
    Continuation {
        source: String,
        scenario: String,
        property: String,
        instance: String,
        trace: String,
        through: u32,
        command: continuation::Command,
        work_limit: Option<String>,
    },
    #[cfg(feature = "model-session-study")]
    CheckRecording {
        source: String,
        scenario: String,
        mapping_kind: recording_check::MappingKind,
        mapping: String,
        recording: String,
        work_limit: Option<String>,
    },
    #[cfg(feature = "model-session-study")]
    RecordingResponse {
        source: String,
        recording_report: String,
        property: String,
        grounding: Json,
        work_limit: Option<String>,
    },
    #[cfg(feature = "model-session-study")]
    RecordingContinuation {
        source: String,
        recording_report: String,
        property: String,
        grounding: Json,
        trigger: u32,
        work_limit: Option<String>,
    },
    ShortenLoop {
        source: String,
        trace: String,
        work_limit: crate::WorkUnits,
    },
    ReplayDiagram {
        #[serde(default)]
        detail: crate::DiagramDetail,
        source: String,
        trace: String,
        work_limit: Option<String>,
    },
    Replay {
        #[serde(default)]
        explain_fairness: bool,
        guard_work_limit: Option<crate::WorkUnits>,
        source: String,
        trace: String,
        work_limit: Option<String>,
    },
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    work_limit: Option<String>,
    #[serde(default)]
    generation: GenerationMode,
    symmetry: Option<CanonicalRows>,
    #[serde(default)]
    execution: crate::ExecutionMode,
}
impl Options {
    fn decode(self, storage: crate::StorageMode) -> Result<CheckOptions, Diagnostic> {
        Ok(CheckOptions {
            storage,
            work_limit: limit(self.work_limit)?,
            generation: self.generation,
            symmetry: self.symmetry,
            execution: self.execution,
        })
    }
}
fn limit(value: Option<String>) -> Result<Option<u64>, Diagnostic> {
    value
        .map(|value| {
            let parsed = value
                .parse::<u64>()
                .map_err(|_| bad("work_limit requires a decimal u64 string"))?;
            if parsed.to_string() != value {
                return Err(bad("work_limit requires a canonical decimal u64 string"));
            }
            Ok(parsed)
        })
        .transpose()
}

/// Execute a bounded JSON request. Failures are returned as JSON diagnostics.
pub fn execute_json(request: &str) -> String {
    Session::default().execute_json(request)
}

impl Session {
    /// Execute a request, reusing at most one successfully prepared source document.
    pub fn execute_json(&mut self, request: &str) -> String {
        self.presentation_digest = None;
        let result = execute(request, self)
            .map(|report| json!({"ok": true, "report": report}))
            .unwrap_or_else(WireFailure::response);
        let mut output = Capped::<WIRE_BYTE_LIMIT>(Vec::new());
        match serde_json::to_writer(&mut output, &result) {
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
fn reuse_by_default() -> bool {
    true
}

fn supplied_row<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
    model_workbench_protocol::fairness::relaxation::evidence_ordinal(d).map(Some)
}

fn supplied_coordinates<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<Vec<u8>>>, D::Error> {
    Vec::<Vec<u8>>::deserialize(d).map(Some)
}

// Keep transport failures separate from query diagnostics. Callers can
// distinguish a missing report from a report containing incomplete checks.
enum WireFailure {
    Diagnostic(Diagnostic),
    OutputBytes(&'static str),
}

impl From<Diagnostic> for WireFailure {
    fn from(value: Diagnostic) -> Self {
        Self::Diagnostic(value)
    }
}

impl WireFailure {
    fn response(self) -> Json {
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

fn decode_request(request: &str) -> Result<Request, Diagnostic> {
    if request.len() > WIRE_BYTE_LIMIT {
        return Err(Diagnostic::new(
            DiagnosticKind::Cutoff,
            "wire request exceeds size limit",
        ));
    }
    let crate::strict_json::Strict(json) =
        serde_json::from_str(request).map_err(|e| bad(format!("invalid request JSON: {e}")))?;
    if !json.is_object()
        || json
            .get("filters")
            .is_some_and(|filters| !filters.is_object())
        || json.get("options").is_some_and(|options| {
            !options.is_object()
                || options
                    .get("symmetry")
                    .is_some_and(|symmetry| !symmetry.is_null() && !symmetry.is_object())
        })
    {
        return Err(bad("request records must be JSON objects"));
    }
    if json["operation"] == "replay_diagram" && json.get("detail").is_some_and(|v| !v.is_string()) {
        return Err(bad("diagram detail must be the string explained or full"));
    }
    if json["operation"] == "continuation" && !continuation::command_shape(&json["command"]) {
        return Err(bad(
            "continuation command and selected step must use JSON records",
        ));
    }
    if matches!(
        json["operation"].as_str(),
        Some("inspect_fairness" | "compare_fairness" | "relax_fairness")
    ) && json.get("instance").is_some_and(|v| !v.is_string())
    {
        return Err(bad(
            "a supplied fairness instance must be an artifact string",
        ));
    }
    if json["operation"] == "check_verified"
        && json
            .get("instance")
            .is_some_and(|instance| !instance.is_string())
    {
        return Err(bad(
            "a supplied verified-check instance must be an artifact string",
        ));
    }
    #[cfg(feature = "shared-safety-study")]
    if json["operation"] == "study_safety_batch" {
        if !json["filters"].is_object() {
            return Err(bad("safety batch filters must be a JSON record"));
        }
        if json.get("solver").is_some_and(|solver| !solver.is_string()) {
            return Err(bad("safety batch solver must be a string"));
        }
    }
    #[cfg(feature = "behavioral-reduction-study")]
    if matches!(
        json["operation"].as_str(),
        Some("inspect_reduction" | "check_reduced_safety")
    ) && (!json["request"].is_object()
        || json["request"]["classes"]
            .as_array()
            .is_none_or(|items| items.iter().any(|item| !item.is_object()))
        || json["request"]
            .get("analysis_work_limit")
            .is_some_and(|limit| !limit.is_string()))
    {
        return Err(bad(
            "expected a reduction request with class records and decimal limits",
        ));
    }
    serde_json::from_value(json).map_err(|e| bad(format!("invalid request: {e}")))
}

fn execute(request: &str, session: &mut Session) -> Result<Json, WireFailure> {
    let storage = session.storage;
    match decode_request(request)? {
        Request::ResolveBundle { entry, bundle } => {
            let model = crate::BundleManifest::from_json(bundle)?.resolve(&entry)?;
            Ok(json!({"kind": "resolved_bundle", "source": model.source()}))
        }
        Request::CompareFairness {
            source,
            scenarios,
            coordinates,
            property,
            instance,
            work_limit,
            reuse_graph,
        } => comparison::execute(
            session.document(&source)?,
            &scenarios,
            coordinates.as_deref(),
            &property,
            instance.as_deref(),
            CheckOptions {
                work_limit: Some(work_limit.0),
                storage,
                ..Default::default()
            },
            reuse_graph,
        ),
        Request::RelaxFairness {
            evidence_row,
            source,
            scenario,
            property,
            instance,
            work_limit,
        } => relaxation::execute(
            session.document(&source)?,
            &scenario,
            &property,
            instance.as_deref(),
            work_limit.0,
            evidence_row,
        ),
        Request::InspectFairness {
            source,
            scenario,
            property,
            instance,
            work_limit,
        } => {
            let document = session.document(&source)?;
            use sha2::{Digest, Sha256};
            let pin = instance
                .as_deref()
                .map(|text| crate::decode_instance(document, text.as_bytes()))
                .transpose()?;
            let inspection = crate::inspect_fairness_assumptions(
                document,
                &scenario,
                &property,
                pin.as_ref(),
                Some(work_limit.0),
            )?;
            Ok(json!(
                model_workbench_protocol::fairness::v1::Inspection::Assumptions {
                    source_sha256: inspection.source_sha256.as_str().into(),
                    pin_sha256: instance
                        .as_ref()
                        .map(|text| crate::lower_hex(&Sha256::digest(text.as_bytes()))),
                    scenario: scenario.into(),
                    property: property.into(),
                    work_limit,
                    assumptions: contrast_assumptions(&inspection),
                }
            ))
        }
        #[cfg(feature = "behavioral-reduction-study")]
        Request::CheckReducedSafety { source, request } => {
            reduced_run::execute(session.document(&source)?, request)
        }
        #[cfg(feature = "behavioral-reduction-study")]
        Request::InspectReduction { source, request } => {
            reduction::inspect(session.document(&source)?, request)
        }
        Request::InspectProperty {
            source,
            scenario,
            property,
            work_limit,
        } => {
            let report = crate::inspect_property_influence(
                session.document(&source)?,
                &scenario,
                &property,
                work_limit.0,
            )?;
            Ok(json!(report))
        }
        Request::Describe {
            source,
            include_variables,
            include_fairness_groups,
            include_reduction_choices,
            include_locations,
            include_action_locations,
            filters,
        } => {
            let document = session.document(&source)?;
            let mut groups = include_fairness_groups.then(Vec::new);
            let mut choices = include_reduction_choices.then(model_workbench_protocol::Scope::new);
            let (description, variables) =
                if include_variables || include_fairness_groups || include_reduction_choices {
                    let (description, variables) = crate::elaborate::describe_with_variables(
                        document.tree.root(),
                        groups.as_mut(),
                        choices.as_mut(),
                    )?;
                    (description, include_variables.then_some(variables))
                } else {
                    (crate::describe(document)?, None)
                };
            let mut report = json!({"kind":"description","description":description});
            if let Some(choices) = choices {
                report["reduction_choices"] = json!(choices);
            }
            if let Some(groups) = groups {
                report["fairness_groups"] = json!(groups);
            }
            if let Some(variables) = variables {
                report["variables"] = json!(variables);
            }
            if !filters.is_empty() {
                let selected = crate::select_batch_queries(&description.queries, filters)?;
                if let Some(selection) = selected.selection {
                    report["selection"] =
                        json!(model_workbench_protocol::check::v2::SelectedQueries {
                            indices: selected.indices,
                            missing_combinations: selection.missing_combinations,
                            missing_examples: selected.missing_examples,
                        });
                }
            }
            if include_locations || include_action_locations {
                report["locations"] = json!(crate::elaborate::locations(
                    document.tree.root(),
                    document.source_sha256(),
                    &source,
                    include_action_locations
                )?);
            }
            Ok(report)
        }
        #[cfg(feature = "branch-observation-study")]
        Request::InvariantCoverage {
            source,
            scenario,
            property,
            work_limit,
        } => coverage::inspect(
            session.document(&source)?,
            &scenario,
            &property,
            work_limit,
            storage,
        ),
        #[cfg(feature = "branch-observation-study")]
        Request::PendingCoverage {
            source,
            scenario,
            property,
            work_limit,
        } => coverage::pending(
            session.document(&source)?,
            &scenario,
            &property,
            work_limit,
            storage,
        ),
        Request::Check {
            include_trace,
            include_instance,
            source,
            scenario,
            property,
            options,
        } => {
            let document = session.document(&source)?;
            let options = options.decode(storage)?;
            let report = crate::check_with_options(document, &scenario, &property, &options)?;
            let response = ordinary::present(report, &options, include_trace, include_instance)?;
            Ok(with_canonical_keys(response, &options))
        }
        #[cfg(feature = "shared-safety-study")]
        Request::StudySafetyBatch {
            source,
            filters,
            share_safety,
            include_instances,
            solver,
            work_limit,
        } => {
            let document = session.document(&source)?;
            let options = CheckOptions {
                storage,
                work_limit: limit(work_limit)?,
                ..CheckOptions::default()
            };
            return study_batch::execute(
                document,
                options,
                filters,
                share_safety,
                solver,
                include_instances,
            );
        }
        Request::CheckPinned {
            source,
            scenario,
            property,
            instance,
            options,
        } => {
            let document = session.document(&source)?;
            let instance = crate::decode_instance(document, instance.as_bytes())?;
            let report = crate::check_instance_with_options(
                document,
                &scenario,
                &property,
                &instance,
                &options.decode(storage)?,
            )?;
            checked(report)
        }
        Request::CheckVerified {
            source,
            scenario,
            property,
            solver,
            instance,
            options,
        } => {
            let document = session.document(&source)?;
            verified_check::execute(
                document,
                &scenario,
                &property,
                solver,
                instance.as_deref(),
                &options.decode(storage)?,
            )
        }
        Request::Contrast {
            source,
            mode,
            baseline,
            alternative,
            property,
            instance,
            baseline_trace,
            observables,
            state,
            work_limit,
        } => {
            let document = session.document(&source)?;
            let instance = instance
                .map(|json| crate::decode_instance(document, json.as_bytes()))
                .transpose()?;
            let options = crate::ContrastOptions {
                work_limit: limit(work_limit)?,
                instance: instance.as_ref(),
                baseline_trace: baseline_trace.as_deref().map(str::as_bytes),
                observables: &observables,
            };
            contrast::execute(
                document,
                mode,
                &property,
                (&baseline, &alternative),
                &options,
                state,
            )
        }
        Request::Continuation {
            source,
            scenario,
            property,
            instance,
            trace,
            through,
            command,
            work_limit,
        } => {
            let document = session.document(&source)?;
            let instance = crate::decode_instance(document, instance.as_bytes())
                .map_err(crate::trace::replay_input)?;
            continuation::execute(
                document,
                &crate::TemporalBranchPoint {
                    trace: trace.as_bytes(),
                    scenario: &scenario,
                    property: &property,
                    instance: &instance,
                    through: through as usize,
                },
                command,
                &crate::ReplayOptions {
                    work_limit: limit(work_limit)?,
                    storage,
                },
            )
        }
        #[cfg(feature = "model-session-study")]
        Request::CheckRecording {
            source,
            scenario,
            mapping_kind,
            mapping,
            recording,
            work_limit,
        } => recording_check::execute(
            session.document(&source)?,
            &scenario,
            mapping_kind,
            &mapping,
            &recording,
            limit(work_limit)?.unwrap_or(crate::DEFAULT_WORK_LIMIT),
        ),
        #[cfg(feature = "model-session-study")]
        Request::RecordingResponse {
            source,
            recording_report,
            property,
            grounding,
            work_limit,
        } => recording_response::execute(
            session.document(&source)?,
            &recording_report,
            &property,
            grounding,
            limit(work_limit)?.unwrap_or(crate::DEFAULT_WORK_LIMIT),
        ),
        #[cfg(feature = "model-session-study")]
        Request::RecordingContinuation {
            source,
            recording_report,
            property,
            grounding,
            trigger,
            work_limit,
        } => recording_response::continue_response(
            session.document(&source)?,
            &recording_report,
            &property,
            grounding,
            trigger,
            &crate::ReplayOptions {
                work_limit: limit(work_limit)?,
                storage,
            },
        ),
        Request::Replay {
            explain_fairness,
            guard_work_limit,
            source,
            trace,
            work_limit,
        } => replay::execute(
            session,
            &source,
            &trace,
            work_limit,
            replay::View::Steps {
                explain_fairness,
                guard_work_limit,
            },
        ),
        Request::ShortenLoop {
            source,
            trace,
            work_limit,
        } => shortening::execute(session, &source, &trace, work_limit),
        Request::ReplayDiagram {
            detail,
            source,
            trace,
            work_limit,
        } => replay::execute(
            session,
            &source,
            &trace,
            work_limit,
            replay::View::Diagram(detail),
        ),
    }
    .map_err(WireFailure::from)
}
// The order can affect the first witness and the exact cutoff. Preserve
// the request even if the search never reaches canonical certification.
fn with_canonical_keys(mut response: Json, options: &CheckOptions) -> Json {
    if let Some(rows) = &options.symmetry {
        response["canonical_keys"] = json!(rows.keys);
    }
    response
}

fn checked(report: crate::CheckReport) -> Result<Json, Diagnostic> {
    let instance_artifact = report
        .instance
        .as_ref()
        .map(|_| {
            crate::encode_instance(&report)
                .map(|bytes| String::from_utf8(bytes).expect("JSON UTF-8"))
        })
        .transpose()?;
    let trace = report
        .witness
        .as_ref()
        .map(|_| {
            crate::encode_trace(&report).map(|bytes| String::from_utf8(bytes).expect("JSON UTF-8"))
        })
        .transpose()?;
    Ok(
        json!({"kind": "check", "selection": selection(&report.selection), "outcome": outcome(report.outcome), "expectation": report.expectation,
        "engine": report.engine, "coverage": report.coverage, "execution": report.execution,
        "stats": stats(&report.stats), "instance": report.instance, "witness": report.witness, "lasso": report.lasso,
        "instance_artifact": instance_artifact, "trace": trace}),
    )
}
fn selection(info: &crate::SelectionInfo) -> Json {
    json!({"model": info.model, "scenario": info.scenario, "property": info.property, "scope": info.scope, "bindings": info.bindings})
}
fn outcome(outcome: crate::Outcome) -> &'static str {
    use crate::Outcome::*;
    match outcome {
        Holds => "holds",
        Found => "found",
        Violation => "violation",
        Unreachable => "unreachable",
        InstanceFound => "instance_found",
        InstanceNotFound => "instance_not_found",
        Cutoff => "cutoff",
    }
}
fn stats(stats: &crate::Stats) -> Json {
    json!({"work": stats.work.to_string(), "structural_work": stats.structural_work.to_string(),
        "transition_work": stats.transition_work.to_string(), "candidates_started": stats.candidates_started.to_string(),
        "admissible_instances": stats.admissible_instances.to_string(), "states": stats.states.to_string(), "named_edges": stats.named_edges.to_string()})
}
fn error(error: Diagnostic) -> Json {
    let kind = match error.kind {
        DiagnosticKind::Input => "input",
        DiagnosticKind::Unsupported => "unsupported",
        DiagnosticKind::Evaluation => "evaluation",
        DiagnosticKind::Cutoff => "cutoff",
        DiagnosticKind::NoInstance => "no_instance",
        DiagnosticKind::NoInitialState => "no_initial_state",
        DiagnosticKind::InvalidReplay => "invalid_replay",
    };
    json!({"ok": false, "error": {"kind": kind, "message": error.message, "span": error.span.map(|span| json!({"start": span.start, "end": span.end}))}})
}
fn bad(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}
struct Capped<const LIMIT: usize>(Vec<u8>);
impl<const LIMIT: usize> Write for Capped<LIMIT> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > LIMIT - self.0.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_preserves_all_u64_digits() {
        for value in [0, (1u64 << 53) - 1, 1u64 << 53, (1u64 << 53) + 1, u64::MAX] {
            assert_eq!(limit(Some(value.to_string())).unwrap(), Some(value));
            let stats = crate::Stats {
                work: value,
                structural_work: value,
                transition_work: value,
                candidates_started: value,
                admissible_instances: value,
                states: value,
                named_edges: value,
            };
            let json = super::stats(&stats);
            for value_json in json.as_object().unwrap().values() {
                assert_eq!(value_json.as_str().unwrap(), value.to_string());
            }
        }
        for invalid in ["-1", "+1", "01", "18446744073709551616", "", "1.0"] {
            assert!(limit(Some(invalid.into())).is_err());
        }
    }
}
