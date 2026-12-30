//! Produce and reproduce the evidence for declared design-review checks.
use std::{
    ffi::OsString,
    fs::File,
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
};
mod markers;

use model_workbench::{
    BatchCheckOptions, BatchCheckPlan, CheckOptions, DEFAULT_WORK_LIMIT, Diagnostic,
    DiagnosticKind, Document, Outcome, QueryKind, SolverCheckReport, SolverEvidence, SolverVerdict,
    WorkUnits, encode_trace, inspect_fairness_assumptions, replay, wire::contrast_assumptions,
};
use model_workbench_protocol::{
    check::v2::{BatchFilters, QueryDescription},
    review::{Entry, Fairness, Header, Replay, Schema},
};
use sha2::{Digest, Sha256};

use crate::{
    args,
    check::versioned::{check, diagnostic, engine},
    files, output_error,
};

const BYTE_LIMIT: usize = 16 * 1024 * 1024;
const DECLARATION_LIMIT: usize = 256;

pub(crate) struct Request {
    model: PathBuf,
    work_limit: u64,
    verify: Option<Verification>,
}

struct Verification {
    inventory: PathBuf,
    prose: PathBuf,
}

pub(crate) fn parse(mut arguments: impl Iterator<Item = OsString>) -> Result<Request, Diagnostic> {
    let action = args::text(&mut arguments, "inventory or verify")?;
    let model = args::required(&mut arguments, "MODEL")?.into();
    let verify = match action.as_str() {
        "inventory" => None,
        "verify" => Some(Verification {
            inventory: args::required(&mut arguments, "INVENTORY")?.into(),
            prose: args::required(&mut arguments, "REVIEW")?.into(),
        }),
        _ => return Err(args::input("review requires inventory or verify")),
    };
    let work_limit = match arguments.next() {
        Some(flag) if flag == "--work-limit" => args::text(&mut arguments, "--work-limit")?
            .parse()
            .map_err(|_| args::input("--work-limit requires an unsigned integer"))?,
        None => DEFAULT_WORK_LIMIT,
        Some(flag) => return Err(args::input(format!("unknown review option {flag:?}"))),
    };
    if let Some(flag) = arguments.next() {
        return Err(args::input(format!("unexpected review option {flag:?}")));
    }
    Ok(Request {
        model,
        work_limit,
        verify,
    })
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let verification = request
        .verify
        .as_ref()
        .map(|paths| {
            let saved = files::read(&paths.inventory, BYTE_LIMIT, DiagnosticKind::Cutoff)?;
            let prose = files::read(&paths.prose, BYTE_LIMIT, DiagnosticKind::Cutoff)?;
            files::source_text(&paths.prose, &prose)?;
            Ok::<_, Diagnostic>((saved, prose))
        })
        .transpose()?;
    let document = files::source(&request.model)?;
    let (bytes, count, unresolved) = inventory(&document, request.work_limit)?;
    if let Some((saved, prose)) = verification {
        if saved != bytes {
            return Err(args::input(
                "saved inventory differs from the independently reproduced evidence",
            ));
        }
        let text = std::str::from_utf8(&prose).expect("prose was validated");
        let covered = markers::coverage(text, &hex(Sha256::digest(&bytes)), count)?;
        writeln!(
            out,
            "Review accounts for {count} declared checks ({covered} cited)."
        )
        .map_err(output_error)?;
        if unresolved {
            writeln!(out, "Some evidence remains unresolved.").map_err(output_error)?;
        }
    } else {
        out.write_all(&bytes).map_err(output_error)?;
    }
    Ok(if unresolved { 3 } else { 0 })
}

fn inventory(document: &Document, limit: u64) -> Result<(Vec<u8>, usize, bool), Diagnostic> {
    let options = BatchCheckOptions {
        check: CheckOptions {
            work_limit: Some(limit),
            ..CheckOptions::default()
        },
        ..BatchCheckOptions::default()
    };
    let plan = BatchCheckPlan::prepare(document, BatchFilters::default(), options)?;
    let count = plan.selection().indices.len();
    if count == 0 || count > DECLARATION_LIMIT {
        return Err(args::input(format!(
            "review inventory requires 1–{DECLARATION_LIMIT} declared checks"
        )));
    }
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
    let sha256 = hex(hash.finalize());
    let header = Header {
        schema: Schema::V1,
        model: plan.model().into(),
        source_sha256: plan.source_sha256().into(),
        engine: engine(),
        executable_sha256: sha256.into(),
        work_limit_per_phase: WorkUnits(limit),
    };
    let mut out = Bounded(Vec::new());
    out.write_all(b"{\"header\":").map_err(cutoff)?;
    write_json(&mut out, &header)?;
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
            query: QueryDescription {
                scenario: declared.scenario.as_str().into(),
                property: declared.property.as_str().into(),
                kind: declared.kind,
                expectation: declared.expectation.map(Into::into),
            },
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
    out.write_all(b"]}\n").map_err(cutoff)?;
    Ok((out.0, count, unresolved))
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
        if bytes.len() > BYTE_LIMIT - self.0.len() {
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
