//! Produce and reproduce the evidence for declared design-review checks.
use std::{
    ffi::OsString,
    fs::File,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
};
mod comparisons;
mod markers;
mod preflight;
mod recordings;

use model_workbench::{
    BatchCheckOptions, BatchCheckPlan, CheckOptions, DEFAULT_WORK_LIMIT, Diagnostic,
    DiagnosticKind, Document, Outcome, QueryKind, SolverCheckReport, SolverEvidence, SolverVerdict,
    WorkUnits, encode_trace, inspect_fairness_assumptions, replay, wire::contrast_assumptions,
};
use model_workbench_protocol::{
    check::v2::{BatchFilters, BatchSelection},
    review::{
        Entry, Fairness, Header, MAX_ENTRIES, MAX_INVENTORY_BYTES, Replay, Schema,
        comparison::{ComparisonSchema, MAX_TEMPORAL_COMPARISONS, TemporalEvidence},
        conformance::{
            ConformanceOutcome, ConformanceSchema, MAX_RECORDINGS, MappingKind, RecordingEvidence,
        },
        scoped::ScopedSchema,
    },
};
use preflight::{preflight_inventory, wire_query};
use sha2::{Digest, Sha256};

use crate::{
    args,
    check::versioned::{check, diagnostic, engine},
    files, output_error,
};

pub(crate) struct Request {
    model: PathBuf,
    work_limit: u64,
    filters: BatchFilters,
    action: Action,
    recordings: Vec<recordings::Request>,
    comparisons: Vec<PathBuf>,
}

enum Action {
    Inventory,
    Draft { inventory: PathBuf },
    Verify { inventory: PathBuf, prose: PathBuf },
}

pub(crate) fn parse(mut arguments: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let action = args::text(&mut arguments, "inventory, draft or verify")?;
    let model = args::required(&mut arguments, "MODEL")?.into();
    let action = match action.as_str() {
        "inventory" => Action::Inventory,
        "draft" => Action::Draft {
            inventory: args::required(&mut arguments, "INVENTORY")?.into(),
        },
        "verify" => Action::Verify {
            inventory: args::required(&mut arguments, "INVENTORY")?.into(),
            prose: args::required(&mut arguments, "REVIEW")?.into(),
        },
        _ => return Err(args::input("review requires inventory, draft or verify")),
    };
    let mut work_limit = None;
    let mut filters = BatchFilters::default();
    let mut recordings = Vec::new();
    let mut comparisons = Vec::new();
    while let Some(flag) = arguments.next() {
        match flag.to_str() {
            Some("--work-limit") if work_limit.is_none() => {
                work_limit = Some(
                    args::text(&mut arguments, "--work-limit")?
                        .parse()
                        .map_err(|_| args::input("--work-limit requires an unsigned integer"))?,
                );
            }
            Some("--scenario") => filters
                .scenarios
                .push(args::text(&mut arguments, "--scenario")?),
            Some("--property") => filters
                .properties
                .push(args::text(&mut arguments, "--property")?),
            Some("--recording" | "--operation-recording") => {
                if recordings.len() == MAX_RECORDINGS {
                    return Err(args::input(format!(
                        "review supports at most {MAX_RECORDINGS} recordings"
                    )));
                }
                let kind = if flag == "--recording" {
                    MappingKind::Observation
                } else {
                    MappingKind::Operation
                };
                recordings.push(recordings::Request::parse(kind, &mut arguments)?);
            }
            Some("--temporal-comparison") => {
                if comparisons.len() == MAX_TEMPORAL_COMPARISONS {
                    return Err(args::input(format!(
                        "review supports at most {MAX_TEMPORAL_COMPARISONS} temporal comparisons"
                    )));
                }
                comparisons.push(args::required(&mut arguments, "REPORT")?.into());
            }
            _ => return Err(args::input(format!("unknown review option {flag:?}"))),
        }
    }
    Ok(Request {
        model,
        work_limit: work_limit.unwrap_or(DEFAULT_WORK_LIMIT),
        filters,
        action,
        recordings,
        comparisons,
    })
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let (saved, prose) = match &request.action {
        Action::Inventory => (None, None),
        Action::Draft { inventory } => (Some(read_bounded(inventory)?), None),
        Action::Verify { inventory, prose } => {
            let saved = read_bounded(inventory)?;
            let text = read_bounded(prose)?;
            files::source_text(prose, &text)?;
            (Some(saved), Some(text))
        }
    };
    let document = files::source(&request.model)?;
    let limit = request.work_limit;
    let options = BatchCheckOptions {
        check: CheckOptions {
            work_limit: Some(limit),
            ..CheckOptions::default()
        },
        ..BatchCheckOptions::default()
    };
    let plan = BatchCheckPlan::prepare(&document, request.filters, options)?;
    let count = plan.selection().indices.len();
    if count == 0 || count > MAX_ENTRIES {
        return Err(args::input(format!(
            "review inventory requires 1–{MAX_ENTRIES} declared checks"
        )));
    }
    let header = Header {
        schema: Schema::V1,
        model: plan.model().into(),
        source_sha256: plan.source_sha256().into(),
        engine: engine(),
        executable_sha256: executable_digest()?.into(),
        work_limit_per_phase: WorkUnits(limit),
    };
    let captures = request
        .recordings
        .into_iter()
        .map(recordings::Request::load)
        .collect::<Result<Vec<_>, _>>()?;
    let comparisons = request
        .comparisons
        .iter()
        .map(|path| comparisons::Capture::load(path))
        .collect::<Result<Vec<_>, _>>()?;
    let covered = if let Some(saved) = &saved {
        preflight_inventory(saved, &header, &plan, &captures, &comparisons)?;
        prose
            .as_deref()
            .map(|prose| {
                let text = std::str::from_utf8(prose).expect("prose was validated");
                markers::coverage(
                    text,
                    &hex(Sha256::digest(saved)),
                    count + captures.len() + comparisons.len(),
                )
            })
            .transpose()?
    } else {
        None
    };
    let recordings = captures
        .iter()
        .enumerate()
        .map(|(index, capture)| capture.reproduce(&document, count + index + 1, limit))
        .collect::<Result<Vec<_>, _>>()?;
    let comparisons = comparisons
        .into_iter()
        .enumerate()
        .map(|(index, capture)| {
            capture.reproduce(&document, count + recordings.len() + index + 1, limit)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let (bytes, unresolved) = inventory(&document, &plan, &header, &recordings, &comparisons)?;
    if saved.as_ref().is_some_and(|saved| saved != &bytes) {
        return Err(args::input(
            "saved inventory differs from the independently reproduced evidence",
        ));
    }
    match request.action {
        Action::Inventory => out.write_all(&bytes).map_err(output_error)?,
        Action::Draft { .. } => {
            write_draft(out, &bytes, &plan, &recordings, unresolved)?;
            comparisons::write_draft(out, &comparisons)?;
        }
        Action::Verify { .. } => {
            // The saved bytes whose citations were checked equal the reproduced inventory.
            let covered = covered.expect("verify checked review coverage");
            if let Some(selection) = &plan.selection().selection {
                write_scope(out, count, selection)?;
            }
            if !comparisons.is_empty() {
                let comparisons_count = comparisons.len();
                let suffix = if comparisons_count == 1 { "" } else { "s" };
                let checks = if count == 1 { "check" } else { "checks" };
                write!(out, "Review accounts for {count} declared {checks}")
                    .map_err(output_error)?;
                if !recordings.is_empty() {
                    let label = if recordings.len() == 1 {
                        "recording"
                    } else {
                        "recordings"
                    };
                    write!(out, ", {} {label}", recordings.len()).map_err(output_error)?;
                }
                writeln!(
                    out,
                    " and {comparisons_count} temporal comparison{suffix} ({covered} cited)."
                )
                .map_err(output_error)?;
            } else if recordings.is_empty() {
                writeln!(
                    out,
                    "Review accounts for {count} declared checks ({covered} cited)."
                )
                .map_err(output_error)?;
            } else {
                let checks = if count == 1 { "check" } else { "checks" };
                let recording = if recordings.len() == 1 {
                    "recording"
                } else {
                    "recordings"
                };
                writeln!(out, "Review accounts for {count} declared {checks} and {} {recording} ({covered} cited).", recordings.len())
                    .map_err(output_error)?;
            }
            if unresolved {
                writeln!(out, "Some evidence remains unresolved.").map_err(output_error)?;
            }
        }
    }
    Ok(if unresolved { 3 } else { 0 })
}

fn write_scope(
    out: &mut impl Write,
    count: usize,
    selection: &BatchSelection<'_>,
) -> Result<(), Diagnostic> {
    writeln!(
        out,
        "Selected {count} of {} declared checks.",
        selection.declared.len(),
    )
    .map_err(output_error)?;
    if selection.missing_combinations.0 != 0 {
        writeln!(
            out,
            "{} requested scenario/property combinations have no declared check.",
            selection.missing_combinations.0,
        )
        .map_err(output_error)?;
    }
    Ok(())
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, Diagnostic> {
    files::read(path, MAX_INVENTORY_BYTES, DiagnosticKind::Cutoff)
}

fn write_draft(
    out: &mut impl Write,
    bytes: &[u8],
    plan: &BatchCheckPlan,
    recordings: &[RecordingEvidence],
    unresolved: bool,
) -> Result<(), Diagnostic> {
    writeln!(out, "# Design review").map_err(output_error)?;
    writeln!(
        out,
        "\n<!-- workbench-inventory: {} -->",
        hex(Sha256::digest(bytes))
    )
    .map_err(output_error)?;
    if unresolved {
        writeln!(out, "\nSome evidence remains unresolved.").map_err(output_error)?;
    }
    let count = plan.selection().indices.len();
    if let Some(selection) = &plan.selection().selection {
        writeln!(out).map_err(output_error)?;
        write_scope(out, count, selection)?;
    }
    for position in 0..count {
        let query = plan.query(position).expect("position is in the selection");
        let id = position + 1;
        writeln!(
            out,
            "\n## Check {id}\n\nScenario `{}`, property `{}`.\n\nTODO: Explain the finding or give a reason for omitting this check.",
            query.scenario, query.property,
        )
        .map_err(output_error)?;
        writeln!(out, "\n<!-- workbench-pending: {id} -->").map_err(output_error)?;
    }
    for receipt in recordings {
        writeln!(out,
            "\n## Recording {}\n\nScenario `{}`, property `{}`.\n\nTODO: Explain the conformance finding or give a reason for omitting it.\n\n<!-- workbench-pending: {} -->",
            receipt.id, receipt.scenario, receipt.property, receipt.id)
            .map_err(output_error)?;
    }
    Ok(())
}

fn executable_digest() -> Result<String, Diagnostic> {
    let executable = std::env::current_exe().map_err(output_error)?;
    let mut executable = BufReader::new(File::open(executable).map_err(output_error)?);
    let mut hash = Sha256::new();
    loop {
        let chunk = executable.fill_buf().map_err(output_error)?;
        let size = chunk.len();
        if size == 0 {
            break;
        }
        hash.update(chunk);
        executable.consume(size);
    }
    Ok(hex(hash.finalize()))
}

fn inventory(
    document: &Document,
    plan: &BatchCheckPlan,
    header: &Header<'_>,
    recordings: &[RecordingEvidence],
    comparisons: &[TemporalEvidence],
) -> Result<(Vec<u8>, bool), Diagnostic> {
    let limit = header.work_limit_per_phase.0;
    let mut out = Bounded(Vec::new());
    out.write_all(b"{\"header\":").map_err(cutoff)?;
    if let Some(selection) = &plan.selection().selection {
        write_json(&mut out, &header_with_schema(header, ScopedSchema::V4))?;
        out.write_all(b",\"selection\":").map_err(cutoff)?;
        write_json(&mut out, selection)?;
    } else if !comparisons.is_empty() {
        write_json(&mut out, &header_with_schema(header, ComparisonSchema::V3))?;
    } else if recordings.is_empty() {
        write_json(&mut out, header)?;
    } else {
        write_json(&mut out, &header_with_schema(header, ConformanceSchema::V2))?;
    }
    out.write_all(b",\"entries\":[").map_err(cutoff)?;
    let mut unresolved = false;
    for (index, (declared, result)) in plan.sequential(document)?.enumerate() {
        let replay = replay_evidence(document, &result, limit);
        let assumptions = (declared.kind == QueryKind::Temporal).then(|| {
            inspect_fairness_assumptions(
                document,
                &declared.scenario,
                &declared.property,
                result.as_ref().ok().and_then(|report| report.instance()),
                Some(limit),
            )
        });
        unresolved |= replay.as_ref().is_some_and(Result::is_err)
            || assumptions.as_ref().is_some_and(Result::is_err)
            || !result.as_ref().is_ok_and(|report| {
                !matches!(
                    report.verdict(),
                    SolverVerdict::Query(Outcome::Cutoff) | SolverVerdict::Unsupported
                )
            });
        let entry = Entry {
            id: index + 1,
            query: wire_query(declared),
            check: check(&result),
            replay: replay_receipt(replay.as_ref()),
            assumptions: match assumptions.as_ref() {
                Some(Ok(report)) => Fairness::Inspected {
                    report: contrast_assumptions(report),
                },
                Some(Err(error)) => Fairness::Unresolved {
                    diagnostic: diagnostic(error),
                },
                None => Fairness::NotApplicable {},
            },
        };
        if index != 0 {
            out.write_all(b",").map_err(cutoff)?;
        }
        write_json(&mut out, &entry)?;
    }
    out.write_all(b"]").map_err(cutoff)?;
    let scoped = plan.selection().selection.is_some();
    if scoped || !recordings.is_empty() || !comparisons.is_empty() {
        unresolved |= recordings
            .iter()
            .any(|receipt| matches!(receipt.outcome, ConformanceOutcome::Unresolved { .. }));
        out.write_all(b",\"recordings\":").map_err(cutoff)?;
        write_json(&mut out, &recordings)?;
    }
    if scoped || !comparisons.is_empty() {
        unresolved |= comparisons
            .iter()
            .any(|comparison| comparison.outcome.is_unresolved());
        out.write_all(b",\"temporal_comparisons\":")
            .map_err(cutoff)?;
        write_json(&mut out, &comparisons)?;
    }
    out.write_all(b"}\n").map_err(cutoff)?;
    Ok((out.0, unresolved))
}

fn header_with_schema<'a, V>(header: &'a Header<'_>, schema: V) -> Header<'a, V> {
    Header {
        schema,
        model: header.model.clone(),
        source_sha256: header.source_sha256.clone(),
        engine: model_workbench_protocol::check::v2::Engine {
            version: header.engine.version.clone(),
            revision: header.engine.revision.clone(),
        },
        executable_sha256: header.executable_sha256.clone(),
        work_limit_per_phase: header.work_limit_per_phase,
    }
}

struct ReplayedTrace {
    sha256: String,
    trace: String,
    work: u64,
}

fn replay_evidence(
    document: &Document,
    result: &Result<SolverCheckReport, Diagnostic>,
    limit: u64,
) -> Option<Result<ReplayedTrace, Diagnostic>> {
    let SolverEvidence::Exhaustive(report) = &result.as_ref().ok()?.evidence else {
        return None;
    };
    report.witness.as_ref()?;
    Some((|| {
        let bytes = encode_trace(report)?;
        let verified = replay(document, &bytes, Some(limit))?;
        if verified.selection != report.selection
            || Some(&verified.instance) != report.instance.as_ref()
            || Some(&verified.witness) != report.witness.as_ref()
            || verified.lasso != report.lasso
        {
            return Err(args::input(
                "replayed trace differs from the checked evidence",
            ));
        }
        Ok(ReplayedTrace {
            sha256: hex(Sha256::digest(&bytes)),
            trace: String::from_utf8(bytes).expect("trace serialization writes UTF-8"),
            work: verified.work,
        })
    })())
}

fn replay_receipt(trace: Option<&Result<ReplayedTrace, Diagnostic>>) -> Replay<'_> {
    match trace {
        Some(Ok(trace)) => Replay::Verified {
            sha256: trace.sha256.as_str().into(),
            trace: trace.trace.as_str().into(),
            work: WorkUnits(trace.work),
        },
        Some(Err(error)) => Replay::Unresolved {
            diagnostic: diagnostic(error),
        },
        None => Replay::NotApplicable {},
    }
}

fn hex(bytes: impl AsRef<[u8]>) -> String {
    use std::fmt::Write as _;
    bytes
        .as_ref()
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            write!(out, "{byte:02x}").expect("string formatting succeeds");
            out
        })
}

struct Bounded(Vec<u8>);

impl Write for Bounded {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_INVENTORY_BYTES - self.0.len() {
            return Err(io::Error::other("review inventory exceeds its byte limit"));
        }
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn write_json(out: &mut Bounded, value: &impl serde::Serialize) -> Result<(), Diagnostic> {
    serde_json::to_writer(out, value).map_err(cutoff)
}

fn cutoff(error: impl ToString) -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::Cutoff,
        message: error.to_string(),
        span: None,
    }
}
