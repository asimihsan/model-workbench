//! Coverage observations from completed or partially completed temporal searches.

use super::{
    CheckedTemplate, GraphCache, Meter, TemporalCutoffPhase, TemporalObservation, TemporalQuery,
    TemporalReport, TemporalVerdict, Value,
};

/// An atom binding whose completed response scan found no trigger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtomTriggerAbsence {
    /// Zero-based position of the response clause.
    pub clause: usize,
    pub atom: Value,
}

/// Counts for one response clause across the instances and bindings visited.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResponseCoverage {
    /// Bindings with no trigger on any reachable state.
    pub no_trigger: u64,
    /// Bindings with a trigger, all of whose trigger states satisfy the response.
    pub immediate: u64,
    /// Bindings with at least one trigger state that does not satisfy the response.
    pub pending: u64,
    /// Pairs of one visited binding and one pending trigger state.
    pub pending_seeds: u64,
}

/// An edge is counted once per grounding where its source has a pending response.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PendingActionCount {
    pub named: u64,
    pub discharging: u64,
}

/// Counts indexed by response clause then action. An oversized table is unavailable.
#[derive(Debug, PartialEq, Eq)]
pub struct PendingActionCoverage(pub Option<Vec<Vec<PendingActionCount>>>);

/// Trigger observations from one exact temporal check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemporalCoverage {
    /// One entry per response clause in query order. An interrupted trigger
    /// scan contributes no counts. A finished scan counts even if its later
    /// suffix search is interrupted.
    pub responses: Vec<ResponseCoverage>,
    /// The check returned `Holds` after examining every response binding in
    /// every admissible instance with an initial state. For other verdicts,
    /// use the verdict and instance counts to identify why the check ended.
    pub exhaustive: bool,
}

/// Quality observations and the interrupted phase from one temporal check.
#[derive(Debug)]
pub struct TemporalQualityReport {
    pub report: TemporalReport,
    pub coverage: TemporalCoverage,
    pub atom_trigger_absences: Vec<AtomTriggerAbsence>,
    pub pending_actions: PendingActionCoverage,
    pub cutoff_phase: Option<TemporalCutoffPhase>,
}

impl CheckedTemplate {
    /// Run the exact check and count completed trigger scans without charging
    /// extra work or continuing past a verdict.
    pub fn run_temporal_with_coverage(
        &self,
        query: &TemporalQuery,
        pinned: Option<&[Value]>,
        meter: &Meter,
    ) -> (TemporalReport, TemporalCoverage) {
        let (report, coverage, _) =
            self.temporal_with_coverage(query, pinned, meter, None, |_, _| {}, |_, _, _| {});
        (report, coverage)
    }

    /// Retain up to 16 absent atom bindings from an exhaustive check of one
    /// admissible, initialized configuration. Collection adds no logical work.
    pub fn run_temporal_with_atom_trigger_absences(
        &self,
        query: &TemporalQuery,
        pinned: Option<&[Value]>,
        meter: &Meter,
    ) -> (TemporalReport, TemporalCoverage, Vec<AtomTriggerAbsence>) {
        let (report, coverage, examples, _) =
            self.temporal_with_examples(query, pinned, meter, |_, _, _| {});
        (report, coverage, examples)
    }

    pub fn run_temporal_with_quality_coverage(
        &self,
        query: &TemporalQuery,
        pinned: Option<&[Value]>,
        meter: &Meter,
    ) -> (
        TemporalReport,
        TemporalCoverage,
        Vec<AtomTriggerAbsence>,
        PendingActionCoverage,
    ) {
        let observed = self.run_temporal_with_quality_progress(query, pinned, meter);
        (
            observed.report,
            observed.coverage,
            observed.atom_trigger_absences,
            observed.pending_actions,
        )
    }

    /// Collect finite coverage and a cutoff phase from the same search.
    pub fn run_temporal_with_quality_progress(
        &self,
        query: &TemporalQuery,
        pinned: Option<&[Value]>,
        meter: &Meter,
    ) -> TemporalQualityReport {
        const MAX_ROWS: usize = 4096;
        let mut pending = query
            .responses
            .len()
            .checked_mul(self.actions.len().max(1))
            .filter(|&rows| rows <= MAX_ROWS)
            .map(|_| {
                vec![vec![PendingActionCount::default(); self.actions.len()]; query.responses.len()]
            });
        let (report, coverage, atom_trigger_absences, cutoff_phase) =
            self.temporal_with_examples(query, pinned, meter, |clause, action, discharges| {
                if let Some(rows) = &mut pending {
                    let count = &mut rows[clause][action];
                    count.named = count.named.saturating_add(1);
                    count.discharging = count.discharging.saturating_add(u64::from(discharges));
                }
            });
        TemporalQualityReport {
            report,
            coverage,
            atom_trigger_absences,
            pending_actions: PendingActionCoverage(pending),
            cutoff_phase,
        }
    }

    fn temporal_with_examples(
        &self,
        query: &TemporalQuery,
        pinned: Option<&[Value]>,
        meter: &Meter,
        observe_pending: impl FnMut(usize, usize, bool),
    ) -> (
        TemporalReport,
        TemporalCoverage,
        Vec<AtomTriggerAbsence>,
        Option<TemporalCutoffPhase>,
    ) {
        const MAX_EXAMPLES: usize = 16;
        let mut examples = Vec::new();
        let (report, scans, phase) = self.temporal_with_coverage(
            query,
            pinned,
            meter,
            None,
            |clause, bindings| {
                if examples.len() < MAX_EXAMPLES
                    && let [atom] = bindings
                    && matches!(atom.kind(), crate::value::ValueRef::Atom(..))
                {
                    examples.push(AtomTriggerAbsence {
                        clause,
                        atom: atom.clone(),
                    });
                }
            },
            observe_pending,
        );
        if !scans.exhaustive
            || report.instances.admissible != 1
            || report.instances.initialized != 1
        {
            examples.clear();
        }
        (report, scans, examples, phase)
    }

    pub(super) fn temporal_with_coverage(
        &self,
        query: &TemporalQuery,
        pinned: Option<&[Value]>,
        meter: &Meter,
        cache: Option<&mut GraphCache>,
        mut observe_absence: impl FnMut(usize, &[Value]),
        mut observe_pending: impl FnMut(usize, usize, bool),
    ) -> (
        TemporalReport,
        TemporalCoverage,
        Option<TemporalCutoffPhase>,
    ) {
        let mut phase = None;
        let mut responses = vec![ResponseCoverage::default(); query.responses.len()];
        let report = self.run_temporal_with(query, pinned, meter, cache, |observation| {
            if let TemporalObservation::Phase(active) = observation {
                phase = active;
            }
            if let TemporalObservation::PendingAction {
                clause,
                action,
                discharges,
            } = observation
            {
                observe_pending(clause, action, discharges);
            }
            if let TemporalObservation::CompletedScan {
                clause,
                triggered,
                seeds,
                bindings,
            } = observation
            {
                let coverage = &mut responses[clause];
                if seeds != 0 {
                    coverage.pending = coverage.pending.saturating_add(1);
                    coverage.pending_seeds = coverage.pending_seeds.saturating_add(seeds as u64);
                } else if triggered {
                    coverage.immediate = coverage.immediate.saturating_add(1);
                } else {
                    coverage.no_trigger = coverage.no_trigger.saturating_add(1);
                    observe_absence(clause, bindings);
                }
            }
        });
        let exhaustive = report.verdict == TemporalVerdict::Holds;
        if report.verdict != TemporalVerdict::Cutoff {
            phase = None;
        }
        (
            report,
            TemporalCoverage {
                responses,
                exhaustive,
            },
            phase,
        )
    }
}
