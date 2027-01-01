//! Command grammar for native profiling and benchmark workloads.
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::{ffi::OsString, path::PathBuf};

#[cfg(feature = "behavioral-reduction-study")]
pub(crate) mod study;

#[derive(Debug, Parser)]
#[command(
    name = "model-workbench-lab",
    about = "Measure and profile native Model Workbench workloads",
    long_about = "Measure and profile native Model Workbench workloads. With no arguments, list the built-in workloads."
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// List built-in workload identifiers as JSON.
    List,
    /// Report the revision, allocator, and host used for measurements.
    Identity,
    /// Measure fresh-process peak RSS and repeat a prepared workload.
    Run(Benchmark),
    /// Run a workload directly in one process for profiling.
    Sample(Sample),
    /// Verify the heap profiler is isolated to its own build.
    HeapControl,
    /// Compare allocation traffic for owned and shared dense buffers.
    BufferExperiment(Buffers),
    /// Measure independent safety checks of one prepared model.
    BatchBaseline(Batch),
    /// Compare sharing and isolated searches for fixed safety checks.
    #[cfg(feature = "shared-safety-study")]
    BatchFixed(FixedBatch),
    /// Measure structural symmetry class discovery.
    #[cfg(feature = "behavioral-reduction-study")]
    ClassDiscovery(study::ClassDiscovery),
    /// Compare isolated, projected, or lifted safety searches.
    #[cfg(feature = "behavioral-reduction-study")]
    Projection(StudyOperands),
    /// Write a counterexample trace from projected safety search.
    #[cfg(feature = "behavioral-reduction-study")]
    ProjectionTrace(study::GroupedQuery),
    /// Audit an enum transposition or measure a reduced safety search.
    #[cfg(feature = "behavioral-reduction-study")]
    PayloadAudit(study::PayloadAudit),
    /// Measure reuse of fixed transition evaluation.
    #[cfg(feature = "behavioral-reduction-study")]
    TransitionReuse(study::GroupedQuery),
    /// Measure induction search and verification for a Boolean invariant.
    #[cfg(feature = "checked-induction-study")]
    Induction(study::Induction),
}

#[derive(Args, Clone, Debug, PartialEq)]
pub(crate) struct Workload {
    /// Built-in workload identifier from the list command.
    pub workload: String,
    /// Number of check repetitions. Fresh RSS samples always run one check.
    #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u16).range(1..=1000))]
    pub repeat: u16,
    /// Maximum work charged to each check.
    #[arg(long)]
    pub work_limit: Option<u64>,
    /// Prepare the source again before each check.
    #[arg(long)]
    pub prepare_each: bool,
    /// Replay the final witness after measuring the checks.
    #[arg(long)]
    pub replay: bool,
    /// Choose how the search executes.
    #[arg(long, value_enum, default_value = "auto")]
    pub execution: Execution,
    /// Choose how candidate states are generated.
    #[arg(long, value_enum, default_value = "auto")]
    pub generation: Generation,
    /// Select the storage representation.
    #[arg(long, value_enum, default_value = "auto")]
    pub storage: Storage,
}

#[derive(Args, Debug)]
pub(crate) struct Benchmark {
    #[command(flatten)]
    pub workload: Workload,
    /// Number of distinct child processes to measure for peak RSS.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=100))]
    pub rss_samples: u8,
    /// Also write the JSON report to a new file.
    #[arg(long)]
    pub out: Option<PathBuf>,
}

#[derive(Args, Debug, PartialEq)]
pub(crate) struct Sample {
    #[command(flatten)]
    pub workload: Workload,
    /// Minimum profiling duration in seconds, independent of repeat count.
    #[arg(long, default_value_t = 0.0, value_parser = duration)]
    pub duration: f64,
}

fn duration(value: &str) -> Result<f64, String> {
    let seconds = value.parse().map_err(|_| "expected numeric seconds")?;
    if !(0.0..=300.0).contains(&seconds) {
        return Err("duration must be between 0 and 300 seconds".into());
    }
    Ok(seconds)
}

impl Workload {
    pub fn sample_arguments(&self, repeat: u16) -> Vec<OsString> {
        fn value(option: impl ValueEnum) -> OsString {
            option
                .to_possible_value()
                .expect("visible lab option")
                .get_name()
                .into()
        }
        let mut args = vec![
            "sample".into(),
            self.workload.as_str().into(),
            "--repeat".into(),
            repeat.to_string().into(),
            "--execution".into(),
            value(self.execution),
            "--generation".into(),
            value(self.generation),
            "--storage".into(),
            value(self.storage),
        ];
        if let Some(limit) = self.work_limit {
            args.extend([OsString::from("--work-limit"), limit.to_string().into()]);
        }
        if self.prepare_each {
            args.push("--prepare-each".into());
        }
        if self.replay {
            args.push("--replay".into());
        }
        args
    }
}

#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
pub(crate) enum Execution {
    Auto,
    Enumerate,
}

impl From<Execution> for model_workbench::ExecutionMode {
    fn from(mode: Execution) -> Self {
        match mode {
            Execution::Auto => Self::Auto,
            Execution::Enumerate => Self::Enumerate,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
pub(crate) enum Generation {
    Auto,
    Generic,
    Structured,
    Projected,
}

impl From<Generation> for model_workbench::GenerationMode {
    fn from(mode: Generation) -> Self {
        match mode {
            Generation::Auto => Self::Auto,
            Generation::Generic => Self::Generic,
            Generation::Structured => Self::Structured,
            Generation::Projected => Self::Projected,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
pub(crate) enum Storage {
    Auto,
    Generic,
}

impl From<Storage> for model_workbench::StorageMode {
    fn from(mode: Storage) -> Self {
        match mode {
            Storage::Auto => Self::Auto,
            Storage::Generic => Self::Generic,
        }
    }
}

#[derive(Args, Debug)]
pub(crate) struct Buffers {
    /// Repetitions of each selected experiment.
    #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u16).range(1..=1000))]
    pub repeat: u16,
    /// Filter by buffer ownership mode.
    #[arg(long, value_parser = ["owned", "arc-cow"])]
    pub buffer_storage: Option<String>,
    /// Filter by number of words in each buffer.
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..=4096))]
    pub buffer_width: Option<u16>,
    /// Filter by access pattern.
    #[arg(long, value_parser = ["read_heavy", "update_heavy"])]
    pub buffer_pattern: Option<String>,
}

#[derive(Args, Debug)]
pub(crate) struct Batch {
    /// Model source file.
    pub model: PathBuf,
    /// Scenario shared by all selected safety checks.
    pub scenario: String,
    /// Maximum work charged to each check.
    pub work_limit: u64,
    /// One to three declared safety properties.
    #[arg(required = true, num_args = 1..=3)]
    pub properties: Vec<String>,
}

#[cfg(feature = "shared-safety-study")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum FixedMode {
    Isolated,
    Shared,
    #[cfg(feature = "behavioral-reduction-study")]
    ProjectedIsolated,
    #[cfg(feature = "behavioral-reduction-study")]
    ProjectedShared,
}

#[cfg(feature = "shared-safety-study")]
#[derive(Args, Debug)]
pub(crate) struct FixedBatch {
    /// Select whether the study shares searches.
    #[arg(value_enum)]
    pub mode: FixedMode,
    #[command(flatten)]
    pub batch: Batch,
}

#[cfg(feature = "behavioral-reduction-study")]
#[derive(Args, Debug)]
pub(crate) struct StudyOperands {
    #[arg(
        value_name = "OPERAND",
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    pub operands: Vec<String>,
}

#[cfg(all(test, feature = "behavioral-reduction-study"))]
pub(crate) fn study_command(
    name: &str,
    operands: impl Iterator<Item = String>,
) -> Result<Command, String> {
    let args = ["lab".to_owned(), name.to_owned()]
        .into_iter()
        .chain(operands);
    Cli::try_parse_from(args)
        .map_err(|error| error.to_string())?
        .command
        .ok_or_else(|| "missing study command".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn benchmark_arguments_reach_sample_with_only_the_requested_repeat_override() {
        let cli = Cli::try_parse_from([
            "lab",
            "run",
            "lock6-relational",
            "--repeat",
            "7",
            "--rss-samples",
            "2",
            "--work-limit",
            "0",
            "--execution",
            "enumerate",
            "--generation",
            "structured",
            "--storage",
            "generic",
            "--replay",
            "--prepare-each",
        ])
        .unwrap();
        let Some(Command::Run(benchmark)) = cli.command else {
            panic!("missing run");
        };
        for repeat in [1, benchmark.workload.repeat] {
            let arguments = [OsString::from("lab")]
                .into_iter()
                .chain(benchmark.workload.sample_arguments(repeat));
            let Some(Command::Sample(sample)) = Cli::try_parse_from(arguments).unwrap().command
            else {
                panic!("missing sample");
            };
            let mut expected = benchmark.workload.clone();
            expected.repeat = repeat;
            assert_eq!(
                sample,
                Sample {
                    workload: expected,
                    duration: 0.0
                }
            );
        }
    }

    #[test]
    fn batch_and_buffer_controls_use_the_published_spellings() {
        let operands = [
            "lab",
            "batch-baseline",
            "model.model",
            "MixedCase",
            "0",
            "SomeProperty",
        ];
        let Some(Command::BatchBaseline(batch)) = Cli::try_parse_from(operands).unwrap().command
        else {
            panic!("missing baseline batch");
        };
        assert_eq!(batch.scenario, "MixedCase");
        assert_eq!(batch.properties, ["SomeProperty"]);
        assert!(
            Cli::try_parse_from(operands.into_iter().chain(["Another", "Third", "Fourth"]))
                .is_err()
        );

        for pattern in ["read_heavy", "update_heavy"] {
            let cli = Cli::try_parse_from([
                "lab",
                "buffer-experiment",
                "--buffer-storage",
                "arc-cow",
                "--buffer-pattern",
                pattern,
            ])
            .unwrap();
            let Some(Command::BufferExperiment(options)) = cli.command else {
                panic!("missing buffer experiment");
            };
            assert_eq!(options.buffer_storage.as_deref(), Some("arc-cow"));
            assert_eq!(options.buffer_pattern.as_deref(), Some(pattern));
        }
        assert!(
            Cli::try_parse_from(["lab", "buffer-experiment", "--buffer-width", "4097"]).is_err()
        );
    }

    #[cfg(all(
        feature = "behavioral-reduction-study",
        feature = "shared-safety-study"
    ))]
    #[test]
    fn projected_batch_mode_names_parse_with_both_study_features() {
        for (name, expected) in [
            ("projected-isolated", FixedMode::ProjectedIsolated),
            ("projected-shared", FixedMode::ProjectedShared),
        ] {
            let cli = Cli::try_parse_from(["lab", "batch-fixed", name, "m.model", "S", "0", "P"])
                .unwrap();
            let Some(Command::BatchFixed(fixed)) = cli.command else {
                panic!("missing fixed batch");
            };
            assert_eq!(fixed.mode, expected);
        }
    }
}
