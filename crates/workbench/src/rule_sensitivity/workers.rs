//! Retire sensitivity cells in declaration order under a shared allowance.

use std::{num::NonZeroUsize, thread};

use crate::{Diagnostic, DiagnosticKind};

use super::{
    DerivedRuleSetting, RuleSensitivityCell, RuleSensitivityOptions, RuleSensitivityReport,
    RuleSensitivityRow, invalid,
    matrix::{run_cell, run_row},
    progress::Progress,
};

pub const MAX_SENSITIVITY_JOBS: usize = 8;

/// Work limits and the maximum number of simultaneously funded cells.
#[derive(Clone, Copy, Debug)]
pub struct RuleSensitivityExecution {
    pub limits: RuleSensitivityOptions,
    pub jobs: NonZeroUsize,
}

impl From<RuleSensitivityOptions> for RuleSensitivityExecution {
    fn from(limits: RuleSensitivityOptions) -> Self {
        Self {
            limits,
            jobs: NonZeroUsize::MIN,
        }
    }
}

impl RuleSensitivityExecution {
    pub(super) fn validate(self) -> Result<(), Diagnostic> {
        if self.jobs.get() > MAX_SENSITIVITY_JOBS {
            return Err(invalid(format!(
                "sensitivity supports at most {MAX_SENSITIVITY_JOBS} jobs"
            )));
        }
        if self.jobs.get() > 1 && cfg!(target_family = "wasm") {
            return Err(Diagnostic::new(
                DiagnosticKind::Unsupported,
                "sensitivity workers require a native build",
            ));
        }
        Ok(())
    }
}

pub(super) fn run_rows(
    mut settings: impl ExactSizeIterator<Item = Result<DerivedRuleSetting, Diagnostic>>,
    properties_per_row: usize,
    activations: &[&str],
    execution: RuleSensitivityExecution,
) -> Result<RuleSensitivityReport, Diagnostic> {
    let limits = execution.limits;
    let jobs = execution.jobs.get();
    let mut rows = Vec::with_capacity(settings.len());
    let mut charged_work = 0;
    let mut progress = Progress::new(settings.len() * properties_per_row);
    if jobs == 1 || limits.total_work_limit <= limits.cell_work_limit || limits.cell_work_limit == 0
    {
        for setting in settings {
            rows.push(run_row(
                setting?,
                activations,
                limits,
                &mut charged_work,
                &mut progress,
            )?);
        }
        return Ok(RuleSensitivityReport { rows, charged_work });
    }

    let mut left = settings.len() * properties_per_row;
    let mut active: Option<PendingRow> = None;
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
                match settings
                    .next()
                    .expect("validated sensitivity cell inventory")
                {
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
            charged_work += charge;
            progress.retire(&cell, charged_work);
            ready[*row].cells.push(cell);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_cell_waits_until_the_full_allowance_is_available() {
        assert_eq!(reservation(10, 6, 4, 8), (1, 6));
        // An earlier cell used only one unit. Its unspent work remains available.
        assert_eq!(reservation(9, 6, 4, 7), (1, 6));
        assert_eq!(reservation(12, 6, 4, 8), (2, 6));
        assert_eq!(reservation(5, 6, 4, 8), (1, 5));
        assert_eq!(reservation(u64::MAX, u64::MAX - 1, 4, 8), (1, u64::MAX - 1));
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn worker_failures_are_selected_in_cell_order() {
        let error = evaluate_wave::<()>(2, |cell| {
            if cell == 1 {
                panic!("later worker failed");
            }
            Err(invalid("earlier cell failed"))
        })
        .unwrap_err();
        assert_eq!(error.kind, DiagnosticKind::Input);
    }
}
