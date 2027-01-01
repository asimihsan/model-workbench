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

#[derive(Args, Debug)]
pub(crate) struct Projection {
    /// Select the reference, projected, or symmetry-aware search.
    #[arg(value_enum)]
    pub mode: ProjectionMode,
    #[command(flatten)]
    pub query: Query,
    /// Maximum work charged to the study.
    pub limit: u64,
    /// Sorts, swap members, or SORT:MEMBER,MEMBER classes required by the chosen mode.
    #[arg(value_name = "MODE_OPERAND")]
    pub operands: Vec<String>,
    /// Bound the retained cache entries in either class empty-cache mode.
    #[arg(long, value_name = "KEYS,ORDINALS", value_parser = parse_empty_cache_limits)]
    pub empty_cache_limits: Option<CacheLimits>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum ProjectionMode {
    Ordinary,
    Prefix,
    Ordered,
    Projected,
    ProjectedPrefix,
    ProjectedSymmetry,
    ProjectedClasses,
    ProjectedEmptyCache,
    ProjectedDeltaCache,
    ProjectedClassesEmptyCache,
    ProjectedClassesIndexedEmptyCache,
    ProjectedClassesDeltaCache,
    ProjectedClassesPrefix,
    ProjectedClassesMembership,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CacheLimits {
    pub limits: model_workbench::EmptyGroupCacheLimits,
    pub keys: usize,
    pub ordinals: usize,
}

fn parse_empty_cache_limits(value: &str) -> Result<CacheLimits, String> {
    let (keys, ordinals) = value.split_once(',').ok_or("expected KEYS,ORDINALS")?;
    let keys = keys.parse().map_err(|_| "invalid empty-cache key limit")?;
    let ordinals = ordinals
        .parse()
        .map_err(|_| "invalid empty-cache ordinal limit")?;
    let limits = model_workbench::EmptyGroupCacheLimits::new(keys, ordinals)
        .ok_or("empty-cache limits exceed the study bounds")?;
    Ok(CacheLimits {
        limits,
        keys,
        ordinals,
    })
}

pub(crate) fn parse_classes(args: &[String]) -> Result<Vec<(&str, Vec<&str>)>, String> {
    args.iter()
        .map(|group| {
            let (sort, members) = group
                .split_once(':')
                .ok_or("expected an enum class as SORT:MEMBER,MEMBER")?;
            let members: Vec<_> = members.split(',').collect();
            if sort.is_empty() || members.len() < 2 || members.iter().any(|name| name.is_empty()) {
                return Err("expected an enum class as SORT:MEMBER,MEMBER");
            }
            Ok((sort, members))
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(str::to_owned)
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
