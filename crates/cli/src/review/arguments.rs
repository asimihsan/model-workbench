//! CLI grammar and conversion for reproducible review actions.

use std::{ffi::OsString, path::PathBuf};

use clap::{ArgMatches, Args, FromArgMatches, Parser, Subcommand};
use model_workbench::{DEFAULT_WORK_LIMIT, Diagnostic};
use model_workbench_protocol::{
    check::v2::BatchFilters,
    review::{
        comparison::MAX_TEMPORAL_COMPARISONS,
        conformance::{MAX_RECORDINGS, MappingKind},
    },
};

use super::{Action, Request, recordings};
use crate::args;

#[derive(Parser)]
#[command(
    name = "review",
    bin_name = "model-workbench review",
    about = "Collect and verify review evidence",
    disable_help_subcommand = true
)]
pub(crate) struct Arguments {
    #[command(subcommand)]
    action: ReviewAction,
}

#[derive(Subcommand)]
enum ReviewAction {
    /// Collect declared checks and attached evidence as a JSON inventory.
    #[command(after_long_help = concat!(
        "Examples:\n",
        "  model-workbench review inventory \\\n",
        "    examples/fair-lock/fair_lock.model --scenario Weak \\\n",
        "    --property MutualExclusion > inventory.json"
    ))]
    Inventory(ReviewArguments),
    /// Reproduce the inventory and draft a review with pending references.
    #[command(after_long_help = concat!(
        "Examples:\n",
        "  model-workbench review draft \\\n",
        "    examples/fair-lock/fair_lock.model inventory.json \\\n",
        "    --scenario Weak --property MutualExclusion > draft.md"
    ))]
    Draft {
        #[command(flatten)]
        common: ReviewArguments,
        /// Saved JSON inventory from the inventory command.
        #[arg(value_name = "INVENTORY")]
        inventory: PathBuf,
    },
    /// Reproduce the inventory and verify citations and explained omissions.
    #[command(after_long_help = concat!(
        "Use the same filters, work limit and ordered attachments as the inventory.\n",
        "Resolve every pending reference from the draft before verification.\n\n",
        "Examples:\n",
        "  model-workbench review verify \\\n",
        "    examples/fair-lock/fair_lock.model inventory.json review.md \\\n",
        "    --scenario Weak --property MutualExclusion --json"
    ))]
    Verify {
        #[command(flatten)]
        common: ReviewArguments,
        /// Saved JSON inventory from the inventory command.
        #[arg(value_name = "INVENTORY")]
        inventory: PathBuf,
        /// Review prose with a citation or explained omission for each reference.
        #[arg(value_name = "REVIEW")]
        prose: PathBuf,
        /// Write a JSON verification receipt with digests and citation coverage.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Args)]
struct ReviewArguments {
    /// Model source used for the declared checks.
    #[arg(value_name = "MODEL")]
    model: PathBuf,
    /// Work limit per check phase.
    #[arg(long, value_name = "N", default_value_t = DEFAULT_WORK_LIMIT)]
    work_limit: u64,
    /// Include checks for a named scenario. Repeat to include more.
    #[arg(long, value_name = "NAME")]
    scenario: Vec<String>,
    /// Include checks for a named property. Repeat to include more.
    #[arg(long, value_name = "NAME")]
    property: Vec<String>,
    /// Attach an observation recording. Repeat in the order to review.
    #[arg(long, num_args = 3, value_names = ["SCENARIO", "MAPPING", "RECORDING"])]
    recording: Vec<OsString>,
    /// Attach an operation recording. Repeat in the order to review.
    #[arg(long, num_args = 3, value_names = ["SCENARIO", "MAPPING", "RECORDING"])]
    operation_recording: Vec<OsString>,
    /// Attach a bounded temporal-comparison report. Repeat to include more.
    #[arg(long, value_name = "REPORT")]
    temporal_comparison: Vec<PathBuf>,
}

pub(crate) fn request_from_matches(
    matches: &ArgMatches,
) -> Result<Result<Request, Diagnostic>, clap::Error> {
    let (_, leaf) = matches.subcommand().expect("review requires a subcommand");
    let parsed = Arguments::from_arg_matches(matches)?;
    let (common, action, json) = match parsed.action {
        ReviewAction::Inventory(common) => (common, Action::Inventory, false),
        ReviewAction::Draft { common, inventory } => (common, Action::Draft { inventory }, false),
        ReviewAction::Verify {
            common,
            inventory,
            prose,
            json,
        } => (common, Action::Verify { inventory, prose }, json),
    };
    Ok(common.into_request(leaf, action, json))
}

impl ReviewArguments {
    fn into_request(
        self,
        leaf: &ArgMatches,
        action: Action,
        json: bool,
    ) -> Result<Request, Diagnostic> {
        if (self.recording.len() + self.operation_recording.len()) / 3 > MAX_RECORDINGS {
            return Err(args::input(format!(
                "review supports at most {MAX_RECORDINGS} recordings"
            )));
        }
        if self.temporal_comparison.len() > MAX_TEMPORAL_COMPARISONS {
            return Err(args::input(format!(
                "review supports at most {MAX_TEMPORAL_COMPARISONS} temporal comparisons"
            )));
        }

        // Clap indexes values in input order. Use the first value of each triple
        // to merge the two recording options without reading argv again.
        let mut ordered = Vec::new();
        for (id, kind, values) in [
            ("recording", MappingKind::Observation, self.recording),
            (
                "operation_recording",
                MappingKind::Operation,
                self.operation_recording,
            ),
        ] {
            let positions = leaf.indices_of(id).into_iter().flatten().step_by(3);
            let (triples, remainder) = values.as_chunks::<3>();
            debug_assert!(
                remainder.is_empty(),
                "clap requires all three recording operands"
            );
            for (position, [scenario, mapping, recording]) in positions.zip(triples) {
                let scenario = scenario
                    .to_str()
                    .ok_or_else(|| args::input("SCENARIO requires UTF-8 text"))?;
                ordered.push((
                    position,
                    recordings::Request::new(
                        kind,
                        scenario.to_owned(),
                        mapping.into(),
                        recording.into(),
                    ),
                ));
            }
        }
        ordered.sort_unstable_by_key(|(position, _)| *position);

        Ok(Request {
            model: self.model,
            work_limit: self.work_limit,
            filters: BatchFilters {
                scenarios: self.scenario,
                properties: self.property,
            },
            action,
            json,
            recordings: ordered.into_iter().map(|(_, request)| request).collect(),
            comparisons: self.temporal_comparison,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use proptest::prelude::*;

    fn parse(argv: Vec<OsString>) -> Result<Result<Request, Diagnostic>, clap::Error> {
        let matches = Arguments::command().try_get_matches_from(argv)?;
        request_from_matches(&matches)
    }

    fn argv(action: &str) -> Vec<OsString> {
        let mut argv = vec!["review", action, "model"];
        if action != "inventory" {
            argv.push("inventory");
        }
        if action == "verify" {
            argv.push("review.md");
        }
        argv.into_iter().map(Into::into).collect()
    }

    fn attachments(argv: &mut Vec<OsString>, operations: &[bool]) -> Vec<recordings::Request> {
        operations
            .iter()
            .enumerate()
            .map(|(index, &operation)| {
                let (flag, kind) = if operation {
                    ("--operation-recording", MappingKind::Operation)
                } else {
                    ("--recording", MappingKind::Observation)
                };
                let scenario = format!("S{index}");
                let mapping = format!("mapping{index}.json");
                let recording = format!("recording{index}.json");
                argv.extend([
                    flag.into(),
                    (&scenario).into(),
                    (&mapping).into(),
                    (&recording).into(),
                ]);
                recordings::Request::new(kind, scenario, mapping.into(), recording.into())
            })
            .collect()
    }

    #[test]
    fn review_limits_are_independent() {
        let mut args = argv("inventory");
        let expected = attachments(
            &mut args,
            &[false, true, false, true, true, false, false, true],
        );
        for _ in 0..MAX_TEMPORAL_COMPARISONS {
            args.extend(["--temporal-comparison".into(), "report.json".into()]);
        }
        let request = parse(args.clone()).unwrap().unwrap();
        assert_eq!(request.recordings, expected);
        assert_eq!(request.comparisons.len(), MAX_TEMPORAL_COMPARISONS);

        let mut too_many_recordings = args.clone();
        attachments(&mut too_many_recordings, &[true]);
        assert!(
            matches!(parse(too_many_recordings), Ok(Err(error)) if error.to_string().contains("at most 8 recordings"))
        );
        args.extend(["--temporal-comparison".into(), "extra.json".into()]);
        assert!(
            matches!(parse(args), Ok(Err(error)) if error.to_string().contains("at most 8 temporal comparisons"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn recording_paths_keep_native_bytes_and_scenarios_require_utf8() {
        use std::os::unix::ffi::OsStringExt;

        let native_path = OsString::from_vec(b"mapping-\xff.json".to_vec());
        let mut args = argv("inventory");
        args.extend([
            "--recording".into(),
            "Scenario".into(),
            native_path.clone(),
            "recording.json".into(),
        ]);
        let request = parse(args.clone()).unwrap().unwrap();
        assert_eq!(
            request.recordings,
            [recordings::Request::new(
                MappingKind::Observation,
                "Scenario".into(),
                native_path.clone().into(),
                "recording.json".into(),
            )]
        );
        args[4] = native_path;
        assert!(
            matches!(parse(args), Ok(Err(error)) if error.to_string().contains("SCENARIO requires UTF-8"))
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]
        #[test]
        fn all_actions_preserve_mixed_attachment_and_filter_order(
            operations in prop::collection::vec(any::<bool>(), 0..=MAX_RECORDINGS)
        ) {
            for action in ["inventory", "draft", "verify"] {
                let mut args = argv(action);
                args.extend(["--scenario", "S1", "--property", "P2"].into_iter().map(OsString::from));
                let expected = attachments(&mut args, &operations);
                args.extend(["--property", "P1", "--scenario", "S0"].into_iter().map(OsString::from));
                let request = parse(args).unwrap().unwrap();
                prop_assert_eq!(request.recordings, expected);
                prop_assert_eq!(request.filters.scenarios, ["S1", "S0"]);
                prop_assert_eq!(request.filters.properties, ["P2", "P1"]);
            }
        }
    }
}
