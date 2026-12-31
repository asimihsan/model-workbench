//! Native benchmark and profiler driver for production Workbench APIs.
#[cfg(target_arch = "wasm32")]
compile_error!("model-workbench-lab is a native diagnostic tool");
mod batch_baseline;
#[cfg(feature = "shared-safety-study")]
mod batch_fixed;
mod buffers;
#[cfg(feature = "behavioral-reduction-study")]
mod class_discovery;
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

use serde_json::json;
use std::{path::PathBuf, process::ExitCode};

struct Args {
    command: String,
    workload: Option<String>,
    repeat: usize,
    duration: f64,
    rss_samples: usize,
    work_limit: Option<u64>,
    out: Option<PathBuf>,
    prepare_each: bool,
    replay: bool,
    execution: model_workbench::ExecutionMode,
    generation: model_workbench::GenerationMode,
    storage: model_workbench::StorageMode,
    buffer_storage: Option<String>,
    buffer_width: Option<usize>,
    buffer_pattern: Option<String>,
}
fn args(command: String, mut arguments: impl Iterator<Item = String>) -> Result<Args, String> {
    if !matches!(
        command.as_str(),
        "list" | "identity" | "run" | "sample" | "heap-control" | "buffer-experiment"
    ) {
        return Err("usage: model-workbench-lab list | run WORKLOAD [--repeat N --rss-samples N --out FILE] [--generation auto|generic|structured|projected] | sample WORKLOAD [--duration SECONDS --prepare-each --replay]".into());
    }
    let mut args = Args {
        command,
        workload: None,
        repeat: 10,
        duration: 0.0,
        rss_samples: 1,
        work_limit: None,
        out: None,
        prepare_each: false,
        replay: false,
        execution: model_workbench::ExecutionMode::Auto,
        generation: model_workbench::GenerationMode::Auto,
        storage: model_workbench::StorageMode::Auto,
        buffer_storage: None,
        buffer_width: None,
        buffer_pattern: None,
    };
    if !matches!(
        args.command.as_str(),
        "list" | "identity" | "heap-control" | "buffer-experiment"
    ) {
        args.workload = Some(arguments.next().ok_or("missing workload")?);
    }
    while let Some(flag) = arguments.next() {
        match flag.as_str() {
            "--buffer-storage" => {
                args.buffer_storage = Some(arguments.next().ok_or("missing buffer storage")?)
            }
            "--buffer-width" => {
                args.buffer_width = Some(
                    arguments
                        .next()
                        .ok_or("missing buffer width")?
                        .parse()
                        .map_err(|_| "invalid buffer width")?,
                )
            }
            "--buffer-pattern" => {
                args.buffer_pattern = Some(arguments.next().ok_or("missing buffer pattern")?)
            }
            "--storage" => {
                args.storage = match arguments.next().as_deref() {
                    Some("auto") => model_workbench::StorageMode::Auto,
                    Some("generic") => model_workbench::StorageMode::Generic,
                    _ => return Err("storage must be auto or generic".into()),
                };
            }
            "--repeat" => {
                args.repeat = arguments
                    .next()
                    .ok_or("missing repeat")?
                    .parse()
                    .map_err(|_| "invalid repeat")?
            }
            "--duration" => {
                args.duration = arguments
                    .next()
                    .ok_or("missing duration")?
                    .parse()
                    .map_err(|_| "invalid duration")?
            }
            "--rss-samples" => {
                args.rss_samples = arguments
                    .next()
                    .ok_or("missing rss-samples")?
                    .parse()
                    .map_err(|_| "invalid rss-samples")?
            }
            "--work-limit" => {
                args.work_limit = Some(
                    arguments
                        .next()
                        .ok_or("missing work-limit")?
                        .parse()
                        .map_err(|_| "invalid work-limit")?,
                )
            }
            "--out" => args.out = Some(arguments.next().ok_or("missing output")?.into()),
            "--generation" => {
                args.generation = match arguments.next().as_deref() {
                    Some("auto") => model_workbench::GenerationMode::Auto,
                    Some("generic") => model_workbench::GenerationMode::Generic,
                    Some("structured") => model_workbench::GenerationMode::Structured,
                    Some("projected") => model_workbench::GenerationMode::Projected,
                    _ => {
                        return Err(
                            "generation must be auto, generic, structured, or projected".into()
                        );
                    }
                };
            }
            "--execution" => {
                args.execution = match arguments.next().ok_or("missing execution mode")?.as_str() {
                    "auto" => model_workbench::ExecutionMode::Auto,
                    "enumerate" => model_workbench::ExecutionMode::Enumerate,
                    _ => return Err("execution must be auto or enumerate".into()),
                }
            }
            "--prepare-each" => args.prepare_each = true,
            "--replay" => args.replay = true,
            _ => return Err(format!("unknown argument {flag}")),
        }
    }
    if args.repeat == 0
        || args.repeat > 1000
        || args.rss_samples == 0
        || args.rss_samples > 100
        || !args.duration.is_finite()
        || !(0.0..=300.0).contains(&args.duration)
    {
        return Err("repeat must be 1..1000, rss-samples 1..100, duration 0..300 seconds".into());
    }
    if args.command == "run" && args.duration != 0.0 {
        return Err("duration is only supported by sample profiling loops".into());
    }
    Ok(args)
}
fn run() -> Result<(), String> {
    let mut arguments = std::env::args().skip(1);
    let command = arguments.next().unwrap_or_else(|| "list".into());
    #[cfg(feature = "shared-safety-study")]
    if command == "batch-fixed" {
        println!("{}", batch_fixed::run(arguments)?);
        return Ok(());
    }
    #[cfg(feature = "behavioral-reduction-study")]
    if command == "class-discovery" {
        println!("{}", class_discovery::run(arguments)?);
        return Ok(());
    }
    #[cfg(feature = "behavioral-reduction-study")]
    if command == "projection" {
        println!("{}", projection::run(arguments)?);
        return Ok(());
    }
    #[cfg(feature = "behavioral-reduction-study")]
    if command == "projection-trace" {
        use std::io::Write;

        let bytes = projection::counterexample_trace(arguments)?;
        let mut output = std::io::stdout().lock();
        output
            .write_all(&bytes)
            .and_then(|()| output.flush())
            .map_err(|error| error.to_string())?;
        return Ok(());
    }
    #[cfg(feature = "behavioral-reduction-study")]
    if command == "payload-audit" {
        println!("{}", payload_audit::run(arguments)?);
        return Ok(());
    }
    #[cfg(feature = "behavioral-reduction-study")]
    if command == "transition-reuse" {
        println!("{}", transition_reuse::run(arguments)?);
        return Ok(());
    }
    #[cfg(feature = "checked-induction-study")]
    if command == "induction" {
        let observation = induction::run(arguments)?;
        println!(
            "{}",
            serde_json::to_string(&observation).map_err(|error| error.to_string())?
        );
        return Ok(());
    }
    if command == "batch-baseline" {
        let value = batch_baseline::run(arguments)
            .map_err(|error| format!("{error} (usage: {})", batch_baseline::USAGE))?;
        println!("{value}");
        return Ok(());
    }
    let args = args(command, arguments)?;
    if args.command == "buffer-experiment" {
        println!(
            "{}",
            buffers::run(
                args.repeat,
                args.buffer_storage.as_deref(),
                args.buffer_width,
                args.buffer_pattern.as_deref()
            )?
        );
        return Ok(());
    }
    if args.command == "heap-control" {
        println!("{}", heap::isolation_control()?);
        return Ok(());
    }
    if args.command == "identity" {
        println!("{}", identity::capture()?);
        return Ok(());
    }
    if args.command == "list" {
        println!("{}", json!({"workloads":workloads::IDS}));
        return Ok(());
    }
    if args.command == "run" && heap::allocator() != "system" {
        return Err("heap profiling builds support sample only; use a separate system-allocator binary for benchmark orchestration".into());
    }
    #[cfg(feature = "dhat-heap-profiler")]
    let profiler = dhat::Profiler::builder()
        .file_name(
            std::env::var("WORKBENCH_DHAT_PATH")
                .map_err(|_| "WORKBENCH_DHAT_PATH is required for heap capture")?,
        )
        .build();
    let result = if args.command == "run" {
        process::benchmark(&args)
    } else {
        sample::run(&args)
    };
    #[cfg(feature = "dhat-heap-profiler")]
    drop(profiler);
    println!(
        "{}",
        serde_json::to_string(&result?).map_err(|e| e.to_string())?
    );
    Ok(())
}
fn main() -> ExitCode {
    let result = run();
    let code = if result.is_ok() { 0 } else { 2 };
    if let Some(path) = std::env::var_os("WORKBENCH_TARGET_STATUS")
        && let Err(error) = std::fs::write(path, code.to_string())
    {
        eprintln!("cannot retain target status: {error}");
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("model-workbench-lab: {error}");
            ExitCode::from(2)
        }
    }
}
