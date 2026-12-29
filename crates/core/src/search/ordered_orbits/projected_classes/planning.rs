//! Shared admission and diagnostics for projected ordered classes.

use std::collections::BTreeSet;

use crate::search::{
    Bound, CheckedTemplate, ProjectionOutcome, ProjectionReport, Query, ReductionDecline,
    ReductionPlan, Verdict, invalid,
    reduction::{ANALYSIS_WORK_LIMIT, DependencyPlan, certified_slots_with_limit},
};
use crate::{Diagnostic, Meter, Sort};

use super::super::{
    OrderedAtomPartition, OrderedAtomSwap, OrderedOrbitPlan, Swap,
    coupled_certificate::{Certificate, dependency_analysis_cutoff, planning_report},
    equivariance::{Image, bounded_arguments, coupled_image, fixed_constants},
};

const MAX_GENERATORS: usize = 16;

pub(super) enum ClassPlanningFailure {
    Declined(ReductionDecline),
    Finished(Verdict),
    DependencyLimit,
}

impl ClassPlanningFailure {
    pub(super) fn at(reason: ReductionDecline, error: Diagnostic) -> Self {
        if error == Diagnostic::WorkLimit {
            Self::Finished(Verdict::Cutoff)
        } else {
            Self::Declined(reason)
        }
    }

    pub(super) fn report(self, meter: &Meter) -> ProjectionReport {
        match self {
            Self::Declined(_) => planning_report(meter, ProjectionOutcome::Unsupported),
            Self::Finished(verdict) => planning_report(meter, ProjectionOutcome::Checked(verdict)),
            Self::DependencyLimit => dependency_analysis_cutoff(meter),
        }
    }

    fn inspection(self, meter: &Meter) -> ReductionPlan {
        let reason = match &self {
            Self::Declined(reason) => *reason,
            _ => ReductionDecline::SymmetryClass,
        };
        ReductionPlan::stopped(self.report(meter), reason)
    }
}

impl CheckedTemplate {
    /// Inspect class lifting, quotient admission, and equivariance without
    /// searching states. This shares the production path through planning.
    pub fn inspect_fixed_projected_ordered_classes(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
    ) -> ReductionPlan {
        self.inspect_fixed_projected_ordered_classes_with_analysis_limit(
            query,
            partitions,
            lifts,
            meter,
            ANALYSIS_WORK_LIMIT,
        )
    }

    /// Inspect class planning with an explicit dependency-analysis ceiling.
    pub fn inspect_fixed_projected_ordered_classes_with_analysis_limit(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
        analysis_work_limit: u64,
    ) -> ReductionPlan {
        self.with_projected_class_plan(
            query,
            partitions,
            lifts,
            meter,
            analysis_work_limit,
            |_, _, slots, _| Ok(ReductionPlan::ready(meter, slots.iter().copied())),
        )
        .unwrap_or_else(|failure| failure.inspection(meter))
    }

    pub(super) fn with_projected_class_plan<R>(
        &self,
        query: &Query,
        partitions: &[OrderedAtomPartition<'_>],
        lifts: &[&[OrderedAtomSwap<'_>]],
        meter: &Meter,
        analysis_work_limit: u64,
        ready: impl FnOnce(
            &Bound<'_>,
            &OrderedOrbitPlan<'_>,
            &BTreeSet<usize>,
            usize,
        ) -> Result<R, ClassPlanningFailure>,
    ) -> Result<R, ClassPlanningFailure> {
        use ClassPlanningFailure::{Declined, DependencyLimit, Finished};
        let at = ClassPlanningFailure::at;
        use ReductionDecline::{
            ArgumentLayout, DependencyFootprint, FixedConfiguration, QueryKind,
            SymmetryCertificate, SymmetryClass, SymmetryLayout, SymmetryLift, TransitionForm,
        };

        let Query::Invariant(property) = query else {
            return Err(Declined(QueryKind));
        };
        #[cfg(feature = "branch-observation-study")]
        if self.projection_conflicts_with_observation(query, meter) {
            return Err(Declined(ReductionDecline::ObservationMode));
        }
        if lifts.is_empty() || lifts.len() > MAX_GENERATORS {
            return Err(Declined(SymmetryClass));
        }
        let constants =
            fixed_constants(self, meter).map_err(|error| at(FixedConfiguration, error))?;
        let bound = self.bind(&constants);
        match self.check_projection_query(query, meter) {
            Ok(true) => {}
            Ok(false) => return Err(Declined(ReductionDecline::ObservationMode)),
            Err(error) => return Err(Finished(invalid(error))),
        }
        match bound.preflight_checked_fixed(meter) {
            Ok(true) => {}
            Ok(false) => return Err(Finished(Verdict::NoInstance)),
            Err(verdict) => return Err(Finished(verdict)),
        }
        let slots = match certified_slots_with_limit(
            self,
            property,
            &constants,
            meter,
            analysis_work_limit,
        )
        .map_err(|error| at(DependencyFootprint, error))?
        {
            DependencyPlan::Certified(slots) => slots,
            DependencyPlan::Unsupported => return Err(Declined(TransitionForm)),
            DependencyPlan::AnalysisLimit => return Err(DependencyLimit),
        };
        let plan = self
            .ordered_orbit_plan(partitions, meter)
            .map_err(|error| at(SymmetryLayout, error))?;
        let mut retained_sorts = BTreeSet::new();
        for &slot in &slots {
            collect_atom_sorts(&self.variables[slot], &mut retained_sorts, meter)
                .map_err(|error| at(SymmetryLayout, error))?;
        }
        let mut generators = plan.generators();
        for &lift in lifts {
            let swap = generators.next().ok_or(Declined(SymmetryClass))?;
            let image =
                coupled_image(self, lift, meter).map_err(|error| at(SymmetryLift, error))?;
            check_restriction(swap, &image, &retained_sorts, meter)
                .map_err(|error| at(SymmetryLift, error))?;
            Certificate {
                bound: &bound,
                image: &image,
                meter,
            }
            .prove(property)
            .map_err(|error| at(SymmetryCertificate, error))?;
        }
        if generators.next().is_some() {
            return Err(Declined(SymmetryClass));
        }
        let argument_nodes =
            bounded_arguments(self, meter).map_err(|error| at(ArgumentLayout, error))?;
        ready(&bound, &plan, &slots, argument_nodes)
    }
}

// The orbit planner bounds nesting and rejects unordered state before this walk.
fn collect_atom_sorts<'a>(
    sort: &'a Sort,
    names: &mut BTreeSet<&'a str>,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    meter.charge()?;
    match sort {
        Sort::Atom { name, .. } => {
            names.insert(name);
        }
        Sort::Record(fields) => {
            for field in fields {
                collect_atom_sorts(field, names, meter)?;
            }
        }
        Sort::Seq(item, _) => collect_atom_sorts(item, names, meter)?,
        _ => {}
    }
    Ok(())
}

fn check_restriction(
    swap: Swap<'_>,
    image: &Image<'_>,
    retained_sorts: &BTreeSet<&str>,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    if !retained_sorts.contains(swap.sort)
        || image.get(&(swap.sort, swap.first)) != Some(&swap.second)
        || image.get(&(swap.sort, swap.second)) != Some(&swap.first)
    {
        return Err(Diagnostic::InvalidRead);
    }
    for &(sort, from) in image.keys() {
        meter.charge()?;
        if retained_sorts.contains(sort)
            && (sort != swap.sort || (from != swap.first && from != swap.second))
        {
            return Err(Diagnostic::InvalidRead);
        }
    }
    Ok(())
}
