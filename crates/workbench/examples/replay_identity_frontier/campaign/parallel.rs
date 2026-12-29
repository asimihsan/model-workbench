//! Compare bounded process-backed captures across worker counts.
use std::{
    error::Error,
    io::{self, Write},
    thread,
    time::Instant,
};

use serde::Serialize;

use super::{
    Json, LIMIT, READ, SEED_LIMIT, SOURCE, SessionInstance, SessionModel, UnresolvedCampaign,
    capture, generate, matches_capture, prepare, rebuild, schedule, without_pids,
};

const CASES: usize = 4;

#[derive(Serialize)]
struct Case {
    seed: u64,
    schedule: Json,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Captured {
    seed: u64,
    faulty: Json,
    repaired: Json,
}

#[derive(Serialize)]
struct Arm {
    workers: usize,
    elapsed_us: u128,
    captures: Vec<Captured>,
}

#[derive(Serialize)]
struct Evidence<'a> {
    schema: &'static str,
    revision: &'a str,
    model_source_sha256: &'a str,
    cases: Vec<Case>,
    arms: Vec<Arm>,
}

enum CaptureFailure {
    Unresolved(UnresolvedCampaign),
    Error(String),
}

impl CaptureFailure {
    fn from_capture(error: Box<dyn Error>) -> Self {
        match error.downcast::<UnresolvedCampaign>() {
            Ok(reason) => Self::Unresolved(*reason),
            Err(error) => Self::Error(error.to_string()),
        }
    }

    fn into_error(self) -> Box<dyn Error> {
        match self {
            Self::Unresolved(reason) => Box::new(reason),
            Self::Error(message) => message.into(),
        }
    }
}

fn get_captures(cases: &[Case]) -> Result<Vec<Captured>, CaptureFailure> {
    cases
        .iter()
        .map(|case| {
            let faulty =
                capture(&case.schedule, "unbound").map_err(CaptureFailure::from_capture)?;
            let repaired =
                capture(&case.schedule, "bound").map_err(CaptureFailure::from_capture)?;
            if !matches_capture(&faulty, &case.schedule, true)
                || !matches_capture(&repaired, &case.schedule, false)
            {
                return Err(CaptureFailure::Error(format!(
                    "process-backed observations disagreed with seed {}",
                    case.seed
                )));
            }
            Ok(Captured {
                seed: case.seed,
                faulty,
                repaired,
            })
        })
        .collect()
}

fn capture_with_workers(cases: &[Case], workers: usize) -> Result<Vec<Captured>, CaptureFailure> {
    if workers == 1 {
        return get_captures(cases);
    }
    thread::scope(|scope| {
        let handles: Vec<_> = cases
            .chunks(cases.len().div_ceil(workers))
            .map(|chunk| thread::Builder::new().spawn_scoped(scope, move || get_captures(chunk)))
            .collect();
        let chunks: Vec<_> = handles
            .into_iter()
            .map(|handle| {
                let handle = handle.map_err(|error| {
                    CaptureFailure::Error(format!("could not start capture worker: {error}"))
                })?;
                handle.join().map_err(|_| {
                    CaptureFailure::Error("process-backed capture worker panicked".into())
                })?
            })
            .collect();
        let mut captures = Vec::with_capacity(cases.len());
        for chunk in chunks {
            captures.extend(chunk?);
        }
        Ok(captures)
    })
}

fn select_cases(instance: &SessionInstance<'_>) -> Result<Vec<Case>, Box<dyn Error>> {
    let mut cases = Vec::with_capacity(CASES);
    for seed in 0..SEED_LIMIT {
        let commands = generate(instance, seed)?;
        if !commands.contains(&READ) {
            continue;
        }
        let path = rebuild(instance, &commands)?.ok_or("generated schedule failed replay")?;
        cases.push(Case {
            seed,
            schedule: schedule(&path)?,
        });
        if cases.len() == CASES {
            return Ok(cases);
        }
    }
    Err("not enough replayable process-backed schedules".into())
}

fn normalized(captures: &[Captured]) -> Vec<Captured> {
    captures
        .iter()
        .cloned()
        .map(|capture| Captured {
            seed: capture.seed,
            faulty: without_pids(capture.faulty),
            repaired: without_pids(capture.repaired),
        })
        .collect()
}

pub(crate) fn qualify_workers(revision: &str) -> Result<(), Box<dyn Error>> {
    let document = prepare(SOURCE)?;
    let model = SessionModel::prepare(&document, "Bound", "CursorWithinReplay")?;
    let instance = model.bind(None, LIMIT)?;
    let cases = select_cases(&instance)?;
    let mut arms = Vec::<Arm>::new();
    for workers in [1, 2, 4] {
        let start = Instant::now();
        let captures = capture_with_workers(&cases, workers).map_err(CaptureFailure::into_error)?;
        let elapsed_us = start.elapsed().as_micros();
        if let Some(baseline) = arms.first()
            && normalized(&captures) != normalized(&baseline.captures)
        {
            return Err(
                format!("saved process observations changed with {workers} workers").into(),
            );
        }
        arms.push(Arm {
            workers,
            elapsed_us,
            captures,
        });
    }
    let mut out = io::stdout().lock();
    serde_json::to_writer(
        &mut out,
        &Evidence {
            schema: "model-workbench/replay-identity-campaign-workers/v1",
            revision,
            model_source_sha256: document.source_sha256(),
            cases,
            arms,
        },
    )?;
    writeln!(out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_campaign_keeps_the_replayed_seed_inventory() {
        let document = prepare(SOURCE).unwrap();
        let model = SessionModel::prepare(&document, "Bound", "CursorWithinReplay").unwrap();
        let instance = model.bind(None, LIMIT).unwrap();
        let cases = select_cases(&instance).unwrap();
        let inventory: Vec<_> = cases
            .iter()
            .map(|case| (case.seed, case.schedule["steps"].as_array().unwrap().len()))
            .collect();
        assert_eq!(inventory, [(3, 12), (7, 13), (14, 13), (17, 11)]);
    }
}
