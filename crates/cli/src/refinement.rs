use std::{io::Write, path::PathBuf};

use clap::Parser;

use model_workbench::{
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, RefinementEvidence, RefinementObligation,
    RefinementSelection, check_refinement, replay_refinement,
};
use model_workbench_protocol::refinement::MappingDocument;

use crate::{args, files, output_error};

const MAPPING_BYTE_LIMIT: usize = 128 * 1024;

#[derive(Parser)]
#[command(
    name = "refine",
    bin_name = "model-workbench refine",
    about = "Check a refinement mapping",
    after_long_help = concat!(
        "Exit 1 means an obligation failed. Use the emitted evidence with ",
        "replay-refinement.\n\n",
        "Examples:\n  model-workbench refine \\\n",
        "    crates/workbench/tests/fixtures/device_log.model \\\n",
        "    crates/workbench/tests/fixtures/log_in_short.model \\\n",
        "    crates/workbench/tests/fixtures/log_refinement.json \\\n",
        "    --scenario PositionFirst --property NothingSkipped \\\n",
        "    --abstract-scenario Fair --abstract-property NeverAhead \\\n",
        "    --work-limit 100000000 --json --evidence-dir ."
    )
)]
pub(crate) struct Request {
    /// Concrete model file to check.
    #[arg(value_name = "CONCRETE")]
    concrete: PathBuf,
    /// Abstract model file the concrete model must refine.
    #[arg(value_name = "ABSTRACT")]
    abstraction: PathBuf,
    /// JSON mapping between concrete and abstract fields and actions.
    #[arg(value_name = "MAPPING")]
    mapping: PathBuf,
    /// Scenario in the concrete model.
    #[arg(long, value_name = "NAME")]
    scenario: String,
    /// Safety property in the concrete model.
    #[arg(long, value_name = "NAME")]
    property: String,
    /// Scenario in the abstract model.
    #[arg(long, value_name = "NAME")]
    abstract_scenario: String,
    /// Safety property in the abstract model.
    #[arg(long, value_name = "NAME")]
    abstract_property: String,
    /// Total work budget for checking refinement.
    #[arg(long, value_name = "N", default_value_t = DEFAULT_WORK_LIMIT)]
    work_limit: u64,
    /// Existing directory for evidence of failed obligations.
    #[arg(long, value_name = "DIR")]
    evidence_dir: Option<PathBuf>,
    /// Print the model-workbench/refinement/v1 report as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Parser)]
#[command(
    name = "replay-refinement",
    bin_name = "model-workbench replay-refinement",
    about = "Verify saved refinement evidence",
    after_long_help = concat!(
        "Run the refine example first to create the evidence file.\n\n",
        "Examples:\n  model-workbench replay-refinement \\\n",
        "    crates/workbench/tests/fixtures/device_log.model \\\n",
        "    crates/workbench/tests/fixtures/log_in_short.model \\\n",
        "    safety.refinement.json"
    )
)]
pub(crate) struct ReplayRequest {
    /// Concrete model used by refine.
    #[arg(value_name = "CONCRETE")]
    concrete: PathBuf,
    /// Abstract model used by refine.
    #[arg(value_name = "ABSTRACT")]
    abstraction: PathBuf,
    /// Saved JSON evidence for a failed refinement obligation.
    #[arg(value_name = "EVIDENCE")]
    evidence: PathBuf,
    /// Total work budget for verifying the evidence.
    #[arg(long, value_name = "N", default_value_t = DEFAULT_WORK_LIMIT)]
    work_limit: u64,
}

pub(crate) fn run(out: &mut impl Write, request: Request) -> Result<u8, Diagnostic> {
    let concrete = files::source(&request.concrete)?;
    let abstraction = files::source(&request.abstraction)?;
    let bytes = files::read(&request.mapping, MAPPING_BYTE_LIMIT, DiagnosticKind::Input)?;
    let mapping = MappingDocument::decode(&bytes)
        .map_err(|error| args::input(format!("invalid refinement mapping: {error}")))?;
    let result = check_refinement(
        RefinementSelection {
            document: &concrete,
            scenario: &request.scenario,
            property: &request.property,
        },
        RefinementSelection {
            document: &abstraction,
            scenario: &request.abstract_scenario,
            property: &request.abstract_property,
        },
        &mapping.mapping,
        request.work_limit,
    )?;
    if request.json {
        serde_json::to_writer(&mut *out, &result)
            .map_err(|error| args::input(format!("could not write refinement report: {error}")))?;
        writeln!(out).map_err(output_error)?;
    } else {
        let verdict = if result.rejects() {
            "Rejected"
        } else {
            "Obligations satisfied"
        };
        writeln!(
            out,
            "{verdict} across {} states and {} named edges",
            result.states.0, result.named_edges.0
        )
        .map_err(output_error)?;
        writeln!(
            out,
            "Initial failures {}\nUnmatched named edges {}\nSafety transfer failures {}\nWork {}",
            result.initial.count.0,
            result.transitions.count.0,
            result.safety.count.0,
            result.work.0,
        )
        .map_err(output_error)?;
    }
    if let Some(dir) = &request.evidence_dir {
        for (obligation, name) in [
            (RefinementObligation::Initial, "initial.refinement.json"),
            (
                RefinementObligation::Transition,
                "transition.refinement.json",
            ),
            (RefinementObligation::Safety, "safety.refinement.json"),
        ] {
            if let Some(evidence) = result.evidence(obligation) {
                let bytes = evidence.encode()?;
                files::publish(&dir.join(name), &bytes)?;
            }
        }
    }
    Ok(u8::from(result.rejects()))
}

pub(crate) fn run_replay(out: &mut impl Write, request: ReplayRequest) -> Result<u8, Diagnostic> {
    let concrete = files::source(&request.concrete)?;
    let abstraction = files::source(&request.abstraction)?;
    let bytes = files::trace(&request.evidence)?;
    let evidence: RefinementEvidence = serde_json::from_slice(&bytes)
        .map_err(|error| args::input(format!("invalid refinement evidence: {error}")))?;
    let work = replay_refinement(&concrete, &abstraction, &evidence, request.work_limit)?;
    writeln!(
        out,
        "Verified {:?} failure after {} steps, work {work}",
        evidence.obligation,
        evidence.prefix.steps.len()
    )
    .map_err(output_error)?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use clap::error::ErrorKind;

    use super::*;

    const REFINE: &[&str] = &[
        "refine",
        "concrete model",
        "abstract model",
        "mapping",
        "--scenario",
        "S",
        "--property",
        "P",
        "--abstract-scenario",
        "T",
        "--abstract-property",
        "Q",
    ];
    const REPLAY: &[&str] = &["replay-refinement", "concrete", "abstract", "evidence"];

    #[test]
    fn typed_refinement_arguments_keep_selections_paths_and_defaults() {
        let request = Request::try_parse_from(REFINE).unwrap();
        assert_eq!(request.concrete, PathBuf::from("concrete model"));
        assert_eq!(request.abstraction, PathBuf::from("abstract model"));
        assert_eq!(request.mapping, PathBuf::from("mapping"));
        assert_eq!((&*request.scenario, &*request.property), ("S", "P"));
        assert_eq!(
            (&*request.abstract_scenario, &*request.abstract_property),
            ("T", "Q")
        );
        assert_eq!(request.work_limit, DEFAULT_WORK_LIMIT);
        assert!(request.evidence_dir.is_none());
        assert!(!request.json);
        let replay = ReplayRequest::try_parse_from(REPLAY).unwrap();
        assert_eq!(replay.evidence, PathBuf::from("evidence"));
        assert_eq!(replay.work_limit, DEFAULT_WORK_LIMIT);
    }

    #[test]
    fn both_commands_allow_zero_work_and_reject_u64_overflow() {
        let zero = ["--work-limit", "0"];
        let refine = Request::try_parse_from([REFINE, &zero].concat()).unwrap();
        let replay = ReplayRequest::try_parse_from([REPLAY, &zero].concat()).unwrap();
        assert_eq!((refine.work_limit, replay.work_limit), (0, 0));

        let overflow = ["--work-limit", "18446744073709551616"];
        assert_eq!(
            Request::try_parse_from([REFINE, &overflow].concat())
                .err()
                .unwrap()
                .kind(),
            ErrorKind::ValueValidation,
        );
        assert_eq!(
            ReplayRequest::try_parse_from([REPLAY, &overflow].concat())
                .err()
                .unwrap()
                .kind(),
            ErrorKind::ValueValidation,
        );
    }

    #[test]
    fn missing_and_repeated_operands_and_retired_alias_are_rejected() {
        for extra in [&["--scenario", "again"][..], &["--json-v1"]] {
            assert!(Request::try_parse_from([REFINE, extra].concat()).is_err());
        }
        assert!(Request::try_parse_from(&REFINE[..REFINE.len() - 1]).is_err());
        assert!(ReplayRequest::try_parse_from(&REPLAY[..REPLAY.len() - 1]).is_err());
        assert!(
            ReplayRequest::try_parse_from(
                [REPLAY, &["--work-limit", "1", "--work-limit", "1"]].concat()
            )
            .is_err()
        );
    }
}
