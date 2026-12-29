//! Reclaim funded parameter sweep cells in the same order as serial checking.

use std::{num::NonZeroUsize, thread};

use crate::{Diagnostic, DiagnosticKind, Document};

use super::{
    DerivedRuleSetting, RuleSensitivityCell, RuleSensitivityOptions, RuleSensitivityReport,
    RuleSensitivityRow, invalid,
    matrix::{run_cell, sweep_identities},
    recreate_rule_setting, sweep_rule_parameter,
};

pub const MAX_SWEEP_JOBS: usize = 8;

#[derive(Clone, Copy, Debug)]
pub struct ParameterSweepOptions {
    pub limits: RuleSensitivityOptions,
    pub jobs: NonZeroUsize,
}

/// Check a parameter sweep with bounded workers and deterministic work allowances.
pub fn sweep_rule_parameter_with_jobs(
    document: &Document,
    scenarios: &[&str],
    properties: &[&str],
    activations: &[&str],
    constant: &str,
    labels: &[&str],
    options: ParameterSweepOptions,
) -> Result<RuleSensitivityReport, Diagnostic> {
    let jobs = options.jobs.get();
    if jobs > MAX_SWEEP_JOBS {
        return Err(invalid(format!(
            "sensitivity supports at most {MAX_SWEEP_JOBS} jobs"
        )));
    }
    if jobs > 1 && cfg!(target_family = "wasm") {
        return Err(Diagnostic::new(
            DiagnosticKind::Unsupported,
            "parameter sweep workers require a native build",
        ));
    }
    let limits = options.limits;
    if jobs == 1 || limits.total_work_limit <= limits.cell_work_limit {
        return sweep_rule_parameter(
            document,
            scenarios,
            properties,
            activations,
            constant,
            labels,
            limits,
        );
    }
    let identities = sweep_identities(
        document,
        scenarios,
        properties,
        activations,
        constant,
        labels,
        limits,
    )?;
    let mut left = identities
        .iter()
        .map(|identity| identity.properties.len())
        .sum();
    let mut rows = Vec::with_capacity(identities.len());
    let mut identities = identities.into_iter();
    let mut active: Option<PendingRow> = None;
    let mut charged_work = 0;
    while left != 0 {
        let remaining = limits.total_work_limit - charged_work;
        let (width, allowance) = reservation(remaining, limits.cell_work_limit, jobs, left);
        let mut ready = Vec::with_capacity(width);
        if let Some(row) = active.take() {
            ready.push(row);
        }
        let mut offset = ready.last().map_or(0, |row| row.cells.len());
        let mut cells = Vec::with_capacity(width);
        let mut preparation_error = None;
        for _ in 0..width {
            if ready
                .last()
                .is_none_or(|row| offset == row.setting.identity.properties.len())
            {
                let identity = identities.next().expect("validated sweep cell inventory");
                match recreate_rule_setting(document, &identity) {
                    Ok(setting) => ready.push(PendingRow {
                        setting,
                        cells: Vec::new(),
                    }),
                    Err(error) => {
                        preparation_error = Some(error);
                        break;
                    }
                }
                offset = 0;
            }
            cells.push((ready.len() - 1, offset));
            offset += 1;
        }
        let evaluate = |index: usize| {
            let (row, cell) = cells[index];
            let setting = &ready[row].setting;
            run_cell(
                setting,
                &setting.identity.properties[cell],
                activations,
                allowance,
            )
        };
        for ((row, _), (cell, charge)) in cells.iter().zip(evaluate_wave(cells.len(), evaluate)?) {
            ready[*row].cells.push(cell);
            charged_work += charge;
            left -= 1;
        }
        if let Some(error) = preparation_error {
            return Err(error);
        }
        for PendingRow { setting, cells } in ready {
            if cells.len() == setting.identity.properties.len() {
                rows.push(RuleSensitivityRow {
                    identity: setting.identity,
                    effective: setting.effective,
                    cells,
                });
            } else {
                active = Some(PendingRow { setting, cells });
            }
        }
    }
    Ok(RuleSensitivityReport { rows, charged_work })
}

struct PendingRow {
    setting: DerivedRuleSetting,
    cells: Vec<RuleSensitivityCell>,
}

fn reservation(remaining: u64, cap: u64, jobs: usize, left: usize) -> (usize, u64) {
    let width = remaining.checked_div(cap).unwrap_or(0).min(jobs as u64) as usize;
    (width.max(1).min(left), remaining.min(cap))
}

fn evaluate_wave<T: Send>(
    width: usize,
    check: impl Fn(usize) -> Result<T, Diagnostic> + Sync,
) -> Result<Vec<T>, Diagnostic> {
    if width <= 1 {
        return (0..width).map(check).collect();
    }
    let check = &check;
    thread::scope(|scope| {
        let mut handles = Vec::with_capacity(width);
        let mut start_error = None;
        for index in 0..width {
            match thread::Builder::new().spawn_scoped(scope, move || check(index)) {
                Ok(handle) => handles.push(handle),
                Err(error) => {
                    start_error = Some(worker_error(format!(
                        "cannot start sensitivity worker: {error}"
                    )));
                    break;
                }
            }
        }
        let results: Vec<_> = handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|_| Err(worker_error("sensitivity worker panicked")))
            })
            .collect();
        let checked = results.into_iter().collect::<Result<Vec<_>, _>>()?;
        match start_error {
            Some(error) => Err(error),
            None => Ok(checked),
        }
    })
}

fn worker_error(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Evaluation, message)
}
