//! Read one browser wire request in a fresh native process and report its resource use.
use std::{error::Error, io::Read, time::Instant};

fn main() -> Result<(), Box<dyn Error>> {
    let mut request = String::new();
    std::io::stdin().read_to_string(&mut request)?;
    let started = Instant::now();
    let response = model_workbench::wire::execute_json(&request);
    let elapsed_ms = started.elapsed().as_secs_f64() * 1_000.0;
    let status = std::fs::read_to_string("/proc/self/status")?;
    let peak_rss_kib: u64 = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .and_then(|value| value.split_whitespace().next())
        .ok_or("native peak RSS missing")?
        .parse()?;
    println!(
        "{}",
        serde_json::json!({
            "response": serde_json::from_str::<serde_json::Value>(&response)?,
            "elapsedMs": elapsed_ms,
            "peakRssKiB": peak_rss_kib,
        })
    );
    Ok(())
}
