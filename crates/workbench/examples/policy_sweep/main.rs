//! Evaluate an original nonmonotone policy sweep and keep strict replay evidence.

mod boundaries;
#[path = "../mutation_matrix/check.rs"]
mod check;

use std::{env, fs, path::Path, process::ExitCode};

use boundaries::{Boundaries, Verdict, summarize};
use check::{Budget, Observation};
use model_workbench::{DEFAULT_WORK_LIMIT, prepare};
use serde::Serialize;

const SOURCE: &str = include_str!("cutover.model");
const SWITCHES: [&str; 2] = ["pauseWriter", "freezeRouter"];
const PROPERTY: &str = "ConsistentEpoch";

#[derive(Serialize)]
struct Row {
    mask: usize,
    scenario: String,
    observation: Observation,
}

#[derive(Serialize)]
struct Environment {
    stale_cache: bool,
    rows: Vec<Row>,
    boundaries: Boundaries,
}

#[derive(Serialize)]
struct Report {
    source_sha256: String,
    switch_order: [&'static str; 2],
    property: &'static str,
    known_work: String,
    environments: Vec<Environment>,
}

fn scenario(stale_cache: bool, mask: usize) -> String {
    format!("Cache{}Mask{mask}", usize::from(stale_cache))
}

fn fixture() -> String {
    use std::fmt::Write;

    let mut source = SOURCE.trim_end().strip_suffix('}').unwrap().to_owned();
    for stale_cache in [false, true] {
        for mask in 0..1 << SWITCHES.len() {
            let scenario = scenario(stale_cache, mask);
            writeln!(source, "  scenario {scenario} extends Reference {{").unwrap();
            for (bit, name) in SWITCHES.iter().enumerate() {
                writeln!(source, "    bind {name} = {}", mask & (1 << bit) != 0).unwrap();
            }
            writeln!(
                source,
                "    bind staleCache = {stale_cache}\n  }}\n  check {PROPERTY} in {scenario}"
            )
            .unwrap();
        }
    }
    source.push_str("}\n");
    source
}

fn sweep(source: &str, allowance: u64) -> Result<Report, String> {
    let document = prepare(source).map_err(|error| error.to_string())?;
    let mut budget = Budget {
        remaining: allowance,
        known_work: 0,
        unknown_charge: false,
    };
    let mut environments = Vec::new();
    for stale_cache in [false, true] {
        let mut rows = Vec::new();
        let mut outcomes = Vec::new();
        for mask in 0..1 << SWITCHES.len() {
            let scenario = scenario(stale_cache, mask);
            let observation = budget.observe(&document, &scenario, PROPERTY);
            let verdict = match observation.outcome {
                "holds" => Verdict::Holds,
                "violation" if observation.trace.is_some() => Verdict::Violation,
                "cutoff" => Verdict::Unknown,
                other => {
                    return Err(format!(
                        "Unqualified result for {scenario}: {other} ({:?})",
                        observation.reason
                    ));
                }
            };
            rows.push(Row {
                mask,
                scenario,
                observation,
            });
            outcomes.push(verdict);
        }
        environments.push(Environment {
            stale_cache,
            rows,
            boundaries: summarize(&outcomes),
        });
    }
    Ok(Report {
        source_sha256: document.source_sha256().to_owned(),
        switch_order: SWITCHES,
        property: PROPERTY,
        known_work: budget.known_work.to_string(),
        environments,
    })
}

fn run() -> Result<bool, Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let output = args
        .next()
        .ok_or("usage: policy_sweep NEW_OUTPUT_DIRECTORY")?;
    if args.next().is_some() {
        return Err("usage: policy_sweep NEW_OUTPUT_DIRECTORY".into());
    }
    let output = Path::new(&output);
    let source = fixture();
    let report = sweep(&source, DEFAULT_WORK_LIMIT)?;
    fs::create_dir(output)?;
    fs::write(output.join("cutover.model"), source)?;
    for environment in &report.environments {
        for row in &environment.rows {
            if let Some(trace) = &row.observation.trace {
                fs::write(output.join(format!("{}.trace.json", row.scenario)), trace)?;
            }
        }
    }
    let complete = report
        .environments
        .iter()
        .all(|environment| environment.boundaries.unresolved.is_empty());
    fs::write(
        output.join("report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(complete)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(3),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutover_matches_the_independent_policy_table() {
        let report = sweep(&fixture(), DEFAULT_WORK_LIMIT).unwrap();
        for (environment, expected, maximal) in [
            (&report.environments[0], ["holds"; 4], &[][..]),
            (
                &report.environments[1],
                ["holds", "violation", "violation", "holds"],
                &[1, 2][..],
            ),
        ] {
            for (row, verdict) in environment.rows.iter().zip(expected) {
                assert_eq!(row.observation.outcome, verdict);
                assert_eq!(row.observation.trace.is_some(), verdict == "violation");
            }
            assert_eq!(environment.boundaries.minimal_holds, [0]);
            assert_eq!(environment.boundaries.maximal_violations, maximal);
            assert!(environment.boundaries.unresolved.is_empty());
        }
        let cutoff = sweep(&fixture(), 0).unwrap();
        for environment in cutoff.environments {
            assert_eq!(environment.boundaries.unresolved, [0, 1, 2, 3]);
            assert!(environment.boundaries.minimal_holds.is_empty());
            assert!(environment.boundaries.maximal_violations.is_empty());
        }
    }
}
