//! Opt-in certified reduction of a declared fixed-scenario state invariant.

use std::{io::Write, path::PathBuf};

use model_workbench::{
    BindingStrategy, DEFAULT_WORK_LIMIT, Diagnostic, EmptyGroupCacheLimits, ReducedCheckOptions,
    ReducedSafetyCheck, WorkUnits, check_reduced_safety_with_options,
    wire::ReducedEvidence as Checked,
};
use model_workbench_protocol::reduced_safety as wire;

use crate::{args::input, exit::Status, output_error, render, result_json};

use super::{trace_output, versioned};

pub(crate) mod batch;

pub(crate) struct Request {
    pub(crate) model: PathBuf,
    pub(crate) output: crate::check::Output,
    pub(crate) scenario: String,
    pub(crate) property: String,
    pub(crate) work_limit: Option<u64>,
    pub(crate) analysis_work_limit: Option<u64>,
    pub(crate) binding_strategy: Option<wire::BindingStrategy>,
    pub(crate) empty_cache_limits: Option<wire::EmptyCacheLimits>,
    pub(crate) classes: Vec<(String, Vec<String>)>,
    pub(crate) trace: Option<PathBuf>,
    pub(crate) replace_trace: bool,
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let mut source_sha256 = None;
    let limit = request.work_limit.unwrap_or(DEFAULT_WORK_LIMIT);
    let checked = result_json::source(&request.model, Some(&mut source_sha256))
        .and_then(|doc| search(&doc, &request, limit))
        .and_then(Checked::try_from);
    let mut publication = request.trace.as_ref().map(|_| Ok(None));
    if let Ok(checked) = &checked
        && let Some(path) = request.trace.as_deref()
    {
        publication = Some(match &checked.trace {
            Some(Ok(bytes)) => trace_output::publish(
                path,
                bytes,
                request.replace_trace,
                [request.model.as_path()],
            )
            .map(Some),
            Some(Err(error)) => Err(error.clone()),
            None => {
                if !request.output.is_json() {
                    trace_output::note_existing(path);
                }
                Ok(None)
            }
        });
    }
    let publication_failed = publication
        .as_ref()
        .and_then(|result| result.as_ref().err());
    let check = match &checked {
        Ok(checked) => wire::Check::Checked {
            result: checked.evidence.clone(),
        },
        Err(error) => wire::Check::Error {
            diagnostic: versioned::diagnostic(error),
        },
    };
    let report = wire::Report {
        schema: wire::Schema::V1,
        engine: versioned::engine(),
        source_sha256: source_sha256.as_deref().map(Into::into),
        request: wire::Request {
            scenario: request.scenario.as_str().into(),
            property: request.property.as_str().into(),
            work_limit: WorkUnits(limit),
            analysis_work_limit: request.analysis_work_limit.map(WorkUnits),
            classes: request
                .classes
                .iter()
                .map(|(sort, members)| wire::AtomClass {
                    sort: sort.as_str().into(),
                    members: members
                        .iter()
                        .map(|member| member.as_str().into())
                        .collect(),
                })
                .collect(),
            trace_requested: request.trace.is_some(),
            binding_strategy: request.binding_strategy,
            empty_cache_limits: request.empty_cache_limits,
        },
        check,
        binding_execution: checked
            .as_ref()
            .ok()
            .and_then(|check| check.binding_execution),
        empty_cache_execution: checked
            .as_ref()
            .ok()
            .and_then(|check| check.empty_cache_execution),
        trace: publication.as_ref().map(versioned::artifact::publication),
    };
    if request.output.is_json() {
        serde_json::to_writer(&mut *out, &report).map_err(|error| output_error(error.into()))?;
        writeln!(out).map_err(output_error)?;
    } else if let Ok(checked) = &checked {
        let display = DisplayQuery {
            scenario: &request.scenario,
            property: &request.property,
            limit,
            symmetry: !request.classes.is_empty(),
            binding_strategy: request.binding_strategy,
        };
        text(out, &display, checked).map_err(output_error)?;
    }
    if let Some(error) = publication_failed {
        if !request.output.is_json() {
            crate::note(&format!("trace publication failed: {error}"));
        }
        return Ok(2);
    }
    checked.map(|checked| Status::from_verdict(checked.outcome, checked.judgement).code())
}

fn search(
    doc: &model_workbench::Document,
    request: &Request,
    limit: u64,
) -> Result<ReducedSafetyCheck, Diagnostic> {
    if request.replace_trace
        && let Some(path) = request.trace.as_deref()
    {
        trace_output::check_aliases(path, [request.model.as_path()])?;
    }
    with_class_refs(&request.classes, |classes| {
        check_reduced_safety_with_options(
            doc,
            &request.scenario,
            &request.property,
            classes,
            ReducedCheckOptions {
                work_limit: limit,
                include_trace: request.trace.is_some(),
                analysis_work_limit: request.analysis_work_limit,
                bindings: core_binding_strategy(request.binding_strategy),
                empty_cache: request.empty_cache_limits.map(core_empty_cache),
            },
        )
    })
}

struct DisplayQuery<'a> {
    scenario: &'a str,
    property: &'a str,
    limit: u64,
    symmetry: bool,
    binding_strategy: Option<wire::BindingStrategy>,
}

fn text(
    out: &mut impl Write,
    request: &DisplayQuery<'_>,
    checked: &Checked,
) -> std::io::Result<()> {
    let evidence = &checked.evidence;
    writeln!(
        out,
        "{} in {}: {}",
        request.property,
        request.scenario,
        render::verdict(checked.outcome)
    )?;
    let method = if !request.symmetry {
        "dependency projection"
    } else {
        "dependency projection and ordered symmetry"
    };
    writeln!(out, "Reduced safety search ({method})")?;
    if let Some(strategy) = request.binding_strategy {
        let mode = match strategy {
            wire::BindingStrategy::Prefix => "prefix",
            wire::BindingStrategy::Membership => "membership",
        };
        writeln!(out, "Binding strategy: {mode}.")?;
        if let Some(execution) = checked.binding_execution {
            writeln!(
                out,
                "Started binding groups: {} enumerated, {} prefix, {} membership.",
                execution.started_groups.enumerate.0,
                execution.started_groups.prefix.0,
                execution.started_groups.membership.0
            )?;
        }
    } else if request.symmetry {
        writeln!(out, "Binding strategy: enumerate.")?;
    }
    match checked.empty_cache_execution {
        Some(wire::EmptyCacheExecution::Ready {
            hits,
            retained_keys,
            retention_limited_groups,
            ..
        }) => {
            writeln!(
                out,
                "Empty-group cache: {} hits, {} retained keys, {} retention-limited groups.",
                hits.0, retained_keys.0, retention_limited_groups.0
            )?;
        }
        Some(wire::EmptyCacheExecution::NotPlanned) => {
            writeln!(out, "Empty-group cache was not planned.")?
        }
        Some(wire::EmptyCacheExecution::AnalysisLimit) => {
            writeln!(out, "Empty-group cache analysis reached its limit.")?
        }
        None => {}
    }
    writeln!(
        out,
        "Representatives: {}. Generated named edges: {}.",
        evidence.representatives.0, evidence.generated_named_edges.0
    )?;
    writeln!(
        out,
        "Work: {} of {} (analysis {}, concrete replay {}).",
        evidence.work.used.0, request.limit, evidence.work.analysis.0, evidence.work.replay.0,
    )?;
    if let wire::Verdict::Cutoff { reason } = evidence.verdict {
        let reason = match reason {
            wire::Cutoff::Planning => "resource limit during planning",
            wire::Cutoff::DependencyAnalysis => "dependency analysis limit",
            wire::Cutoff::Traversal => "work limit during traversal",
            wire::Cutoff::Retention => "representative retention limit",
            wire::Cutoff::Replay => "work limit during concrete replay",
        };
        writeln!(out, "Stopped at {reason}.")?;
    }
    if let (Some(expected), Some(judgement)) = (evidence.expectation, checked.judgement) {
        let expected = match expected {
            model_workbench_protocol::check::v2::Expectation::Holds => "holds",
            model_workbench_protocol::check::v2::Expectation::Violation => "violation",
            _ => {
                return Err(std::io::Error::other(
                    "unexpected reduced safety expectation",
                ));
            }
        };
        writeln!(
            out,
            "Expected {expected} ({}).",
            render::judgement(judgement)
        )?;
    }
    Ok(())
}

pub(crate) fn with_class_refs<R>(
    classes: &[(String, Vec<String>)],
    use_classes: impl FnOnce(&[(&str, &[&str])]) -> R,
) -> R {
    let members = classes
        .iter()
        .map(|(sort, members)| {
            (
                sort.as_str(),
                members.iter().map(String::as_str).collect::<Vec<_>>(),
            )
        })
        .collect::<Vec<_>>();
    let classes = members
        .iter()
        .map(|(sort, members)| (*sort, members.as_slice()))
        .collect::<Vec<_>>();
    use_classes(&classes)
}

pub(crate) fn class(value: &str) -> Result<(String, Vec<String>), Diagnostic> {
    let (sort, names) = value
        .split_once('=')
        .ok_or_else(|| input("--symmetry-class requires SORT=MEMBER,MEMBER"))?;
    let members = names.split(',').map(str::to_owned).collect::<Vec<_>>();
    if sort.is_empty() || members.len() < 2 || members.iter().any(String::is_empty) {
        return Err(input(
            "--symmetry-class requires SORT and at least two nonempty members",
        ));
    }
    Ok((sort.to_owned(), members))
}

pub(crate) fn empty_cache_limits(value: &str) -> Result<wire::EmptyCacheLimits, Diagnostic> {
    let parse = || {
        let (keys, ordinals) = value.split_once(',')?;
        let keys = keys.parse().ok()?;
        let ordinals = ordinals.parse().ok()?;
        EmptyGroupCacheLimits::new(keys, ordinals)?;
        Some(wire::EmptyCacheLimits {
            keys: u32::try_from(keys).ok()?,
            ordinals: u32::try_from(ordinals).ok()?,
        })
    };
    parse()
        .ok_or_else(|| input("--empty-cache-limits requires KEYS,ORDINALS within the cache bounds"))
}

fn core_empty_cache(limits: wire::EmptyCacheLimits) -> EmptyGroupCacheLimits {
    EmptyGroupCacheLimits::new(limits.keys as usize, limits.ordinals as usize)
        .expect("parsed empty-cache limits")
}

pub(crate) fn binding_strategy(value: &str) -> Result<Option<wire::BindingStrategy>, Diagnostic> {
    match value {
        "enumerate" => Ok(None),
        "prefix" => Ok(Some(wire::BindingStrategy::Prefix)),
        "membership" => Ok(Some(wire::BindingStrategy::Membership)),
        _ => Err(input(
            "--binding-strategy requires enumerate, prefix or membership",
        )),
    }
}

fn core_binding_strategy(strategy: Option<wire::BindingStrategy>) -> BindingStrategy {
    match strategy {
        None => BindingStrategy::Enumerate,
        Some(wire::BindingStrategy::Prefix) => BindingStrategy::Prefix,
        Some(wire::BindingStrategy::Membership) => BindingStrategy::Membership,
    }
}
