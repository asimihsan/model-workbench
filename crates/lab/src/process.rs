//! Fresh children isolate RSS lifetime high-water marks from other workloads.
use crate::Args;
use serde_json::{Value, json};
use std::{fs, io::Write, process::Command, time::Instant};

fn child(args: &Args, repeat: usize) -> Result<Value, String> {
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = Command::new("/usr/bin/time");
    if cfg!(target_os = "macos") {
        command.arg("-l");
    } else if cfg!(target_os = "linux") {
        command.args(["-f", "WORKBENCH_RSS_KIB=%M"]);
    } else {
        return Err("peak RSS adapter supports macOS and Linux".into());
    }
    command
        .arg(executable)
        .arg("sample")
        .arg(args.workload.as_deref().ok_or("missing workload")?)
        .arg("--repeat")
        .arg(repeat.to_string());
    command.arg("--execution").arg(match args.execution {
        model_workbench::ExecutionMode::Auto => "auto",
        model_workbench::ExecutionMode::Enumerate => "enumerate",
    });
    command.arg("--generation").arg(match args.generation {
        model_workbench::GenerationMode::Auto => "auto",
        model_workbench::GenerationMode::Generic => "generic",
        model_workbench::GenerationMode::Structured => "structured",
        model_workbench::GenerationMode::Projected => "projected",
    });
    command.arg("--storage").arg(match args.storage {
        model_workbench::StorageMode::Auto => "auto",
        model_workbench::StorageMode::Generic => "generic",
    });
    if let Some(limit) = args.work_limit {
        command.arg("--work-limit").arg(limit.to_string());
    }
    if args.prepare_each {
        command.arg("--prepare-each");
    }
    if args.replay {
        command.arg("--replay");
    }
    let start = Instant::now();
    let output = command.output().map_err(|e| e.to_string())?;
    let process_ms = start.elapsed().as_secs_f64() * 1000.0;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(format!(
            "sample process failed {:?}: {stderr}",
            output.status.code()
        ));
    }
    let mut report: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("sample did not emit JSON: {e}"))?;
    let rss = parse_rss(&stderr, std::env::consts::OS)?;
    report["peak_rss_bytes"] = json!(rss.to_string());
    report["peak_rss_scope"] = json!("fresh_child_process_including_preparation");
    report["process_wall_ms"] = json!(process_ms);
    Ok(report)
}
pub fn benchmark(args: &Args) -> Result<Value, String> {
    let mut fresh = Vec::new();
    for _ in 0..args.rss_samples {
        fresh.push(child(args, 1)?);
    }
    let warm = child(args, args.repeat)?;
    let report = json!({"schema_version":1,"measurement":"native_release_benchmark","controller_pid":std::process::id().to_string(),
        "identity":crate::identity::capture()?,"fresh_process_samples":fresh,
        "prepared_document_sample":warm,"os_cold_cache_claim":false});
    if let Some(out) = &args.out {
        if out.exists() {
            return Err(format!("output already exists: {}", out.display()));
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(out)
            .map_err(|e| e.to_string())?;
        file.write_all(&serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    Ok(report)
}
fn parse_rss(stderr: &str, os: &str) -> Result<u64, String> {
    for line in stderr.lines() {
        if os == "macos" && line.contains("maximum resident set size") {
            return line
                .split_whitespace()
                .next()
                .ok_or("missing RSS")?
                .parse()
                .map_err(|_| "invalid RSS bytes".into());
        }
        if os == "linux"
            && let Some(value) = line.strip_prefix("WORKBENCH_RSS_KIB=")
        {
            return value
                .parse::<u64>()
                .map_err(|_| "invalid RSS KiB")?
                .checked_mul(1024)
                .ok_or("RSS overflow".into());
        }
    }
    Err("time did not report peak RSS; evidence incomplete".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rss_units_are_platform_specific_and_missing_data_is_an_error() {
        assert_eq!(
            parse_rss(" 12345 maximum resident set size", "macos").unwrap(),
            12345
        );
        assert_eq!(
            parse_rss("noise\nWORKBENCH_RSS_KIB=12", "linux").unwrap(),
            12288
        );
        assert!(parse_rss("", "linux").is_err());
        assert!(parse_rss("WORKBENCH_RSS_KIB=18446744073709551615", "linux").is_err());
    }
}
