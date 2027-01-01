//! Arguments shared by the lab's feature-gated model studies.
use clap::{Args, ValueEnum};
use std::path::PathBuf;

#[derive(Args, Debug)]
pub(crate) struct Query {
    /// Model source file.
    pub model: PathBuf,
    /// Scenario to check.
    pub scenario: String,
    /// Declared property to study.
    pub property: String,
}

#[derive(Args, Debug)]
pub(crate) struct GroupedQuery {
    #[command(flatten)]
    pub query: Query,
    /// Maximum work charged to the study.
    pub limit: u64,
    /// Optional symmetry class as SORT:MEMBER,MEMBER.
    #[arg(value_name = "CLASS")]
    pub groups: Vec<String>,
}

#[derive(Args, Debug)]
pub(crate) struct ClassDiscovery {
    /// Discover, supply, or select the safety checking representation.
    /// Explicit mode requires at least one CLASS. Other modes reject CLASS operands.
    #[arg(value_enum)]
    pub mode: ClassMode,
    #[command(flatten)]
    pub grouped: GroupedQuery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum ClassMode {
    Discover,
    Explicit,
    Select,
    Labeled,
    Project,
}

#[derive(Args, Debug)]
#[command(group(clap::ArgGroup::new("method").multiple(false)))]
pub(crate) struct PayloadAudit {
    #[command(flatten)]
    pub query: Query,
    /// Enum containing the swapped values.
    pub sort: String,
    /// First member of the transposition.
    pub first: String,
    /// Second member of the transposition.
    pub second: String,
    /// Maximum work charged to the audit.
    pub limit: u64,
    /// Measure reduced search after auditing the labelled graph.
    #[arg(long, group = "method")]
    pub reduce: bool,
    /// Use a certificate for the transition symmetry.
    #[arg(long, group = "method")]
    pub certified: bool,
    /// Combine the symmetry certificate with state projection.
    #[arg(long, group = "method")]
    pub projected: bool,
}

#[cfg(feature = "checked-induction-study")]
#[derive(Args, Debug)]
pub(crate) struct Induction {
    #[command(flatten)]
    pub query: Query,
    /// Maximum work charged to induction search.
    pub search_limit: u64,
    /// Maximum work charged to verifying the proof.
    pub verify_limit: u64,
}

#[cfg(test)]
mod tests {
    use crate::cli::Cli;
    #[cfg(feature = "checked-induction-study")]
    use crate::cli::Command;
    use clap::{Parser, error::ErrorKind};

    #[test]
    fn payload_methods_are_mutually_exclusive() {
        let base = [
            "lab",
            "payload-audit",
            "m.model",
            "S",
            "P",
            "Role",
            "First",
            "Second",
            "0",
        ];
        for flags in [
            ["--reduce", "--certified"],
            ["--reduce", "--projected"],
            ["--certified", "--projected"],
        ] {
            let result = Cli::try_parse_from(base.into_iter().chain(flags));
            assert_eq!(result.unwrap_err().kind(), ErrorKind::ArgumentConflict);
        }
    }

    #[cfg(feature = "checked-induction-study")]
    #[test]
    fn induction_keeps_search_and_verification_limits_distinct() {
        for (search, verify) in [("0", "19"), ("29", "0")] {
            let parsed =
                Cli::try_parse_from(["lab", "induction", "m.model", "S", "P", search, verify])
                    .unwrap();
            let Some(Command::Induction(args)) = parsed.command else {
                panic!("missing induction");
            };
            assert_eq!(args.search_limit.to_string(), search);
            assert_eq!(args.verify_limit.to_string(), verify);
        }
    }
}
