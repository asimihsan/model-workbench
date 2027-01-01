//! Native benchmark and profiler driver for production Workbench APIs.
#[cfg(target_arch = "wasm32")]
compile_error!("model-workbench-lab is a native diagnostic tool");
mod batch_baseline;
#[cfg(feature = "shared-safety-study")]
mod batch_fixed;
mod buffers;
#[cfg(feature = "behavioral-reduction-study")]
mod class_discovery;
mod cli;
mod heap;
mod identity;
#[cfg(feature = "checked-induction-study")]
mod induction;
#[cfg(feature = "behavioral-reduction-study")]
mod payload_audit;
mod phases;
mod process;
#[cfg(feature = "behavioral-reduction-study")]
mod projection;
mod sample;
#[cfg(feature = "behavioral-reduction-study")]
mod transition_reuse;
mod workloads;

use clap::Parser;
use cli::Command;
use serde_json::json;
use std::process::ExitCode;

fn run(command: Command) -> Result<(), String> {
    let report = match command {
        Command::List => json!({"workloads": workloads::IDS}),
        Command::Identity => identity::capture()?,
        Command::HeapControl => heap::isolation_control()?,
        Command::BufferExperiment(args) => buffers::run(
            usize::from(args.repeat),
            args.buffer_storage.as_deref(),
            args.buffer_width.map(usize::from),
            args.buffer_pattern.as_deref(),
        )?,
        Command::BatchBaseline(args) => batch_baseline::run(args)?,
        #[cfg(feature = "shared-safety-study")]
        Command::BatchFixed(args) => batch_fixed::run(args)?,
        #[cfg(feature = "behavioral-reduction-study")]
        Command::ClassDiscovery(args) => {
            println!("{}", class_discovery::run(args.operands.into_iter())?);
            return Ok(());
        }
        #[cfg(feature = "behavioral-reduction-study")]
        Command::Projection(args) => projection::run(args.operands.into_iter())?,
        #[cfg(feature = "behavioral-reduction-study")]
        Command::ProjectionTrace(args) => {
            use std::io::Write;

            let bytes = projection::counterexample_trace(args.operands.into_iter())?;
            let mut output = std::io::stdout().lock();
            return output
                .write_all(&bytes)
                .and_then(|()| output.flush())
                .map_err(|error| error.to_string());
        }
        #[cfg(feature = "behavioral-reduction-study")]
        Command::PayloadAudit(args) => payload_audit::run(args.operands.into_iter())?,
        #[cfg(feature = "behavioral-reduction-study")]
        Command::TransitionReuse(args) => transition_reuse::run(args.operands.into_iter())?,
        #[cfg(feature = "checked-induction-study")]
        Command::Induction(args) => {
            let report = induction::run(args.operands.into_iter())?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|error| error.to_string())?
            );
            return Ok(());
        }
        Command::Run(args) => {
            if heap::allocator() != "system" {
                return Err("heap profiling builds support sample only; use a separate system-allocator binary for benchmark orchestration".into());
            }
            process::benchmark(&args)?
        }
        Command::Sample(args) => {
            #[cfg(feature = "dhat-heap-profiler")]
            let profiler = dhat::Profiler::builder()
                .file_name(
                    std::env::var("WORKBENCH_DHAT_PATH")
                        .map_err(|_| "WORKBENCH_DHAT_PATH is required for heap capture")?,
                )
                .build();
            let result = sample::run(&args);
            #[cfg(feature = "dhat-heap-profiler")]
            drop(profiler);
            result?
        }
    };
    println!("{report}");
    Ok(())
}

fn main() -> ExitCode {
    let code = match cli::Cli::try_parse() {
        Ok(cli) => match run(cli.command.unwrap_or(Command::List)) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("model-workbench-lab: {error}");
                2
            }
        },
        Err(error) => {
            let code = error.exit_code();
            let _ = error.print();
            code
        }
    };
    if let Some(path) = std::env::var_os("WORKBENCH_TARGET_STATUS")
        && let Err(error) = std::fs::write(path, code.to_string())
    {
        eprintln!("cannot retain target status: {error}");
    }
    ExitCode::from(code as u8)
}
