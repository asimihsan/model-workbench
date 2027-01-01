use std::{num::NonZeroUsize, path::PathBuf};

use clap::{Parser, ValueEnum};
use model_workbench::{CanonicalRows, Diagnostic, ExecutionMode, GenerationMode, SolverMode};
#[cfg(feature = "behavioral-reduction-study")]
use model_workbench_protocol::reduced_safety::{BindingStrategy, EmptyCacheLimits};

use super::super::{diagram::DiagramArguments, input, versioned};

#[derive(Parser)]
#[command(
    name = "check",
    bin_name = "model-workbench check",
    about = "Check model properties and save witnesses",
    before_help = "Select one query with --scenario NAME and --property NAME, or use --all for a batch.",
    after_long_help = concat!(
        "From the repository root, choose a fresh trace destination.\n",
        "The second command shows a failed check (1). The third shows a cutoff (3).\n\n",
        "Examples:\n  model-workbench check examples/fair-lock/fair_lock.model \\\n",
        "    --scenario Weak --property BothWaiting --trace \"waiting trace.json\"\n",
        "  model-workbench check examples/rollback/rollback.model \\\n",
        "    --scenario reorderable --property ConvergedWhenQuiescent\n",
        "  model-workbench check examples/fair-lock/fair_lock.model \\\n",
        "    --scenario Weak --property BothWaiting --work-limit 0"
    )
)]
pub(crate) struct Arguments {
    /// Model file to check.
    #[arg(value_name = "MODEL")]
    pub(super) model: PathBuf,
    /// Scenario name. Repeat with --all to filter a batch.
    #[arg(long = "scenario", value_name = "NAME")]
    pub(super) scenarios: Vec<String>,
    /// Property name. Repeat with --all to filter a batch.
    #[arg(long = "property", value_name = "NAME")]
    pub(super) properties: Vec<String>,
    /// Evaluate selected declared queries in declaration order against their expectations.
    #[arg(long)]
    pub(super) all: bool,
    /// Share traversal for compatible batch queries.
    #[cfg(feature = "shared-safety-study")]
    #[arg(long)]
    pub(super) share_safety: bool,
    #[arg(
        long,
        value_name = "N",
        value_parser = versioned::batch_jobs,
        help = format!("Parallel jobs for supported batch modes. Accepts 1 to {}; defaults to 1.", crate::check::versioned::batch::MAX_JOBS)
    )]
    pub(super) jobs: Option<NonZeroUsize>,
    /// Interpret the property as an ad hoc query.
    #[arg(long)]
    pub(super) ad_hoc: bool,
    /// Use an exact declared query, or synthesize one without an expectation.
    #[arg(long)]
    pub(super) declared_or_ad_hoc: bool,
    /// Save the model established for the query.
    #[arg(long, value_name = "PATH")]
    pub(super) derived_model: Option<PathBuf>,
    #[command(flatten)]
    pub(super) search: Search,
    #[command(flatten)]
    pub(super) artifacts: Artifacts,
    #[command(flatten)]
    pub(super) report: Report,
    #[cfg(feature = "behavioral-reduction-study")]
    #[command(flatten)]
    pub(super) reduction: Reduction,
    #[command(flatten)]
    pub(super) drawing: DiagramArguments,
}

#[derive(clap::Args)]
#[command(next_help_heading = "Search options")]
pub(super) struct Search {
    /// Maximum work for a check.
    #[arg(long, value_name = "N")]
    pub(super) work_limit: Option<u64>,
    /// Choose the search backend. Declared text and v2 checks use auto by default.
    #[arg(long, value_enum)]
    pub(super) solver: Option<Solver>,
    /// Choose how to generate finite-check states.
    #[arg(long, value_enum)]
    pub(super) generation: Option<Generation>,
    /// Select the finite-check execution method.
    #[arg(long, value_enum)]
    pub(super) execution: Option<Execution>,
    /// Comma-separated keys for canonical rows.
    #[arg(long = "canonical-keys", value_name = "KEY,...", value_parser = canonical_rows)]
    pub(super) symmetry: Option<CanonicalRows>,
}

#[derive(clap::Args)]
#[command(next_help_heading = "Input and artifact options")]
pub(super) struct Artifacts {
    /// Pin the configuration to a saved instance.
    #[arg(long, value_name = "PATH")]
    pub(super) instance: Option<PathBuf>,
    /// Save the selected configuration.
    #[arg(long, value_name = "PATH")]
    pub(super) instance_out: Option<PathBuf>,
    /// Save a single witness to this path.
    #[arg(long, value_name = "PATH")]
    pub(super) trace: Option<PathBuf>,
    /// Replace an existing single witness.
    #[arg(long)]
    pub(super) replace_trace: bool,
    /// Save batch witnesses in this directory.
    #[arg(long, value_name = "DIR")]
    pub(super) trace_dir: Option<PathBuf>,
    /// Save a structural proof for a supported single check.
    #[arg(long, value_name = "PATH", hide = !cfg!(feature = "owned-structural-solver"))]
    pub(super) proof_out: Option<PathBuf>,
    /// Maximum additional proof work for a single owned text or v1 check.
    #[arg(long, value_name = "N", hide = !cfg!(feature = "owned-structural-solver"))]
    pub(super) proof_work_limit: Option<u64>,
}

#[derive(clap::Args)]
#[command(next_help_heading = "Report options")]
pub(super) struct Report {
    /// Print progress for an exhaustive single text or v1 check.
    #[arg(long)]
    pub(super) progress: bool,
    /// Use the latest JSON report for the selected check or batch.
    #[arg(long, conflicts_with = "json_v1")]
    pub(super) json: bool,
    /// Request the v1 JSON report. Pinned batch reports require an unfiltered batch.
    #[arg(long)]
    pub(super) json_v1: bool,
    /// Print verdict words in batch text output.
    #[arg(long)]
    pub(super) verdict_words: bool,
    /// Report exhaustive quality observations in text.
    #[arg(long)]
    pub(super) quality: bool,
}

#[cfg(feature = "behavioral-reduction-study")]
#[derive(clap::Args)]
#[command(next_help_heading = "Certified safety reduction options")]
pub(super) struct Reduction {
    /// Run certified safety reduction.
    #[arg(long)]
    pub(super) reduce_safety: bool,
    /// Declare a symmetry class. Repeat for multiple classes.
    #[arg(long = "symmetry-class", value_name = "SORT=MEMBER,MEMBER", value_parser = crate::check::reduced::class)]
    pub(super) classes: Vec<(String, Vec<String>)>,
    /// Limit work spent on reduction analysis.
    #[arg(long, value_name = "N")]
    pub(super) analysis_work_limit: Option<u64>,
    /// Select membership (default with symmetry classes), prefix or enumerate.
    #[arg(long, value_name = "METHOD", value_enum)]
    pub(super) binding_strategy: Option<Bindings>,
    /// Bound reuse when using the membership index.
    #[arg(long, value_name = "KEYS,ORDINALS", value_parser = crate::check::reduced::empty_cache_limits)]
    pub(super) empty_cache_limits: Option<EmptyCacheLimits>,
}

#[cfg(feature = "behavioral-reduction-study")]
#[derive(Clone, Copy, ValueEnum)]
pub(super) enum Bindings {
    Enumerate,
    Prefix,
    Membership,
}

#[cfg(feature = "behavioral-reduction-study")]
impl From<Bindings> for Option<BindingStrategy> {
    fn from(mode: Bindings) -> Self {
        match mode {
            Bindings::Enumerate => None,
            Bindings::Prefix => Some(BindingStrategy::Prefix),
            Bindings::Membership => Some(BindingStrategy::Membership),
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum Solver {
    Auto,
    Exhaustive,
    #[value(hide = !cfg!(feature = "owned-structural-solver"))]
    Owned,
}

impl From<Solver> for SolverMode {
    fn from(solver: Solver) -> Self {
        match solver {
            Solver::Auto => Self::Auto,
            Solver::Exhaustive => Self::Exhaustive,
            Solver::Owned => Self::Owned,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum Generation {
    Auto,
    Generic,
    Structured,
    Projected,
}

impl From<Generation> for GenerationMode {
    fn from(mode: Generation) -> Self {
        match mode {
            Generation::Auto => Self::Auto,
            Generation::Generic => Self::Generic,
            Generation::Structured => Self::Structured,
            Generation::Projected => Self::Projected,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum Execution {
    Auto,
    Enumerate,
}

impl From<Execution> for ExecutionMode {
    fn from(mode: Execution) -> Self {
        match mode {
            Execution::Auto => Self::Auto,
            Execution::Enumerate => Self::Enumerate,
        }
    }
}

fn canonical_rows(value: &str) -> Result<CanonicalRows, Diagnostic> {
    let keys: Vec<_> = value.split(',').map(str::to_owned).collect();
    if keys.iter().any(String::is_empty) {
        return Err(input("--canonical-keys requires nonempty names"));
    }
    Ok(CanonicalRows { keys })
}
