use std::path::PathBuf;

use clap::{ArgGroup, Parser};
use model_workbench::Diagnostic;

use super::{
    Command,
    diagram::{DiagramArguments, DiagramFlags},
    input,
};
use crate::replay::{Mode, Request};

#[derive(Parser)]
#[command(
    name = "replay",
    bin_name = "model-workbench replay",
    about = "Verify a saved execution",
    before_help = "Replay requires the exact model source and verifies the saved execution.",
    group(ArgGroup::new("mode").args(["explain_fairness", "guard_work", "shorten_loop"])),
    after_long_help = concat!(
        "Run the first example in check --help to create the trace.\n\n",
        "Examples:\n  model-workbench replay examples/fair-lock/fair_lock.model \\\n",
        "    \"waiting trace.json\""
    )
)]
pub(crate) struct Arguments {
    /// The exact model source used to produce the trace.
    #[arg(value_name = "MODEL")]
    model: PathBuf,
    /// The saved trace to verify.
    #[arg(value_name = "TRACE")]
    trace: PathBuf,
    /// Maximum replay work.
    #[arg(long, value_name = "N")]
    work_limit: Option<u64>,
    /// Explain fairness and show transitions that disable actions.
    #[arg(long)]
    explain_fairness: bool,
    /// Explain fairness and evaluate destination guards with a separate work allowance.
    #[arg(long = "explain-guards", value_name = "WORK")]
    guard_work: Option<u64>,
    /// Save a shorter loop to a new trace path. Incompatible with diagram options.
    #[arg(long, value_name = "NEW_TRACE")]
    shorten_loop: Option<PathBuf>,
    #[command(flatten)]
    drawing: DiagramArguments,
}

impl TryFrom<Arguments> for Command {
    type Error = Diagnostic;

    fn try_from(arguments: Arguments) -> Result<Self, Diagnostic> {
        let Arguments {
            model,
            trace,
            work_limit,
            explain_fairness,
            guard_work,
            shorten_loop,
            drawing,
        } = arguments;
        let diagram = DiagramFlags::try_from(drawing)?.finish()?;
        let mode = if let Some(path) = shorten_loop {
            if path.as_os_str().is_empty() {
                return Err(input("--shorten-loop requires an output path"));
            }
            if diagram.is_some() {
                return Err(input(
                    "--shorten-loop cannot be combined with diagram options",
                ));
            }
            Mode::Shorten(path)
        } else if let Some(work) = guard_work {
            Mode::ExplainGuards(work)
        } else if explain_fairness {
            Mode::ExplainFairness
        } else {
            Mode::Plain
        };
        Ok(Command::Replay(Request {
            model,
            trace,
            work_limit,
            mode,
            diagram,
        }))
    }
}
