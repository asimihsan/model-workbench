use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::sync::Arc;

use constraint_solver_finite_search::{
    PrunedVisitError, VisitDecision, VisitOutcome, visit_assignments_with_pruning,
};

use super::{CheckedTemplate, Stats, Verdict};
use crate::budget::{Meter, StaticTypeBudget};
use crate::expression::{Context, require};
use crate::{Diagnostic, DomainError, Expr, Sort, Value};

mod admission;
mod behavior;
mod generation;
mod symmetry;
pub use generation::GenerationMode;
use generation::{GenerationPlan, generation_widths};
mod memo;
mod pruning;

use memo::FactMemo;
use pruning::FactPlan;

/// A structural model has declarations and facts, with no transition machinery.
#[derive(Clone, Debug)]
pub struct StaticTemplate {
    pub constants: Vec<(Sort, Option<Value>)>,
    pub facts: Vec<Expr>,
}

#[derive(Debug)]
pub struct CheckedStaticTemplate {
    storage: crate::StorageMode,
    pub(super) sorts: Vec<Sort>,
    pub(super) fixed: Vec<Option<Value>>,
    widths: Result<Vec<usize>, DomainError>,
    facts: Vec<Expr>,
    fact_plan: Option<FactPlan>,
    generation: GenerationMode,
    rows: Option<symmetry::RowPlan>,
    pub(super) scope: BTreeMap<Arc<str>, usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstanceStats {
    /// Candidates entered, including one that was interrupted after charging.
    pub candidates: u64,
    pub admissible: u64,
    /// Admissible instances with an initial state found by the behavioral search.
    pub initialized: u64,
    pub structural_work: u64,
    pub transition_work: u64,
}

#[derive(Debug)]
pub struct InstanceReport {
    pub verdict: Verdict,
    pub stats: Stats,
    pub constants: Option<Vec<Value>>,
    pub instances: InstanceStats,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StaticVerdict {
    Found(Vec<Value>),
    NoInstance,
    Unreachable,
    Invalid(Diagnostic),
    EvaluationError(Diagnostic),
    Cutoff,
}

#[derive(Debug)]
pub struct StaticReport {
    pub verdict: StaticVerdict,
    pub work: u64,
    pub instances: InstanceStats,
}

impl StaticTemplate {
    pub fn check(self) -> Result<CheckedStaticTemplate, Diagnostic> {
        self.check_with_storage(crate::StorageMode::Auto)
    }

    pub fn check_with_storage(
        self,
        storage: crate::StorageMode,
    ) -> Result<CheckedStaticTemplate, Diagnostic> {
        self.check_with(&StaticTypeBudget::new(), storage)
    }

    pub(super) fn check_with(
        self,
        typing: &StaticTypeBudget,
        storage: crate::StorageMode,
    ) -> Result<CheckedStaticTemplate, Diagnostic> {
        let (sorts, fixed): (Vec<_>, Vec<_>) = self.constants.into_iter().unzip();
        let mut scope = BTreeMap::new();
        for (sort, fixed) in sorts.iter().zip(&fixed) {
            sort.register(&mut scope)?;
            if let Some(value) = fixed {
                typing.account_value(value)?;
                if !sort.accepts(value) {
                    return Err(Diagnostic::InvalidLiteral);
                }
            }
        }
        let widths = generation_widths(
            sorts
                .iter()
                .zip(&fixed)
                .filter_map(|(sort, value)| value.is_none().then_some(sort)),
        );
        let mut context = Context {
            constants: &sorts,
            current: crate::expression::Current::Slice(&[]),
            next: &[],
            bindings: vec![],
            scope,
            meter: None,
            typing: Some(typing),
            runtime: Default::default(),
            storage: None,
        };
        for fact in &self.facts {
            require(fact.sort(&mut context)?, &Sort::Bool)?;
        }
        let scope = context.scope;
        let fact_plan = widths
            .as_ref()
            .ok()
            .and_then(|widths| FactPlan::for_checked_domains(&self.facts, &fixed, widths));
        Ok(CheckedStaticTemplate {
            storage,
            sorts,
            fixed,
            widths,
            facts: self.facts,
            fact_plan,
            generation: GenerationMode::Auto,
            rows: None,
            scope,
        })
    }
}

impl CheckedStaticTemplate {
    pub fn storage_mode(&self) -> crate::StorageMode {
        self.storage
    }

    pub fn set_canonical_rows(
        &mut self,
        keys: &[usize],
        query: &Expr,
        meter: &Meter,
    ) -> Result<String, Diagnostic> {
        let plan =
            symmetry::RowPlan::certify(&self.sorts, &self.fixed, &self.facts, query, keys, meter)?;
        let Sort::Map(domain, _) = &self.sorts[keys[0]] else {
            return Err(Diagnostic::TypeMismatch);
        };
        let Sort::Atom { name, .. } = domain.as_ref() else {
            return Err(Diagnostic::TypeMismatch);
        };
        let name = name.to_string();
        self.rows = Some(plan);
        Ok(name)
    }
    /// Choose a generator; explicit structured mode requires a certified prefix.
    pub fn set_generation(
        &mut self,
        mode: GenerationMode,
        meter: &Meter,
    ) -> Result<bool, Diagnostic> {
        self.generation = mode;
        if mode == GenerationMode::Generic {
            return Ok(false);
        }
        let available = self
            .widths
            .as_ref()
            .ok()
            .map(|widths| {
                GenerationPlan::compile(&self.sorts, &self.fixed, &self.facts, widths, meter)
            })
            .transpose()?
            .flatten()
            .is_some();
        if mode == GenerationMode::Structured && !available {
            return Err(Diagnostic::InvalidRead);
        }
        Ok(mode != GenerationMode::Generic && available)
    }
    pub fn check_query(&self, query: &Expr) -> Result<(), Diagnostic> {
        self.check_query_metered(query, None)
    }

    fn check_query_metered(&self, query: &Expr, meter: Option<&Meter>) -> Result<(), Diagnostic> {
        let typing = StaticTypeBudget::new();
        let mut context = Context {
            constants: &self.sorts,
            current: crate::expression::Current::Slice(&[]),
            next: &[],
            bindings: vec![],
            scope: self.scope.clone(),
            meter,
            typing: Some(&typing),
            runtime: Default::default(),
            storage: None,
        };
        require(query.sort(&mut context)?, &Sort::Bool)
    }

    fn context<'a>(
        &'a self,
        constants: &'a [Value],
        meter: &'a Meter,
        storage: &'a crate::expression::StorageContext,
    ) -> Context<'a, Value> {
        Context {
            constants,
            current: crate::expression::Current::Slice(&[]),
            next: &[],
            bindings: vec![],
            scope: BTreeMap::new(),
            meter: Some(meter),
            typing: None,
            runtime: storage.runtime_types(&self.sorts, &[], &[]),
            storage: Some(storage),
        }
    }

    pub(super) fn admissible_with_storage(
        &self,
        constants: &[Value],
        meter: &Meter,
        storage: &crate::expression::StorageContext,
    ) -> Result<bool, Diagnostic> {
        self.first_rejected_fact(constants, meter, storage, |_, fact, context| {
            fact.predicate(context)
        })
        .map(|rejected| rejected.is_none())
    }

    fn first_rejected_fact(
        &self,
        constants: &[Value],
        meter: &Meter,
        storage: &crate::expression::StorageContext,
        mut evaluate: impl FnMut(usize, &Expr, &mut Context<'_, Value>) -> Result<bool, Diagnostic>,
    ) -> Result<Option<usize>, Diagnostic> {
        let mut context = self.context(constants, meter, storage);
        for (index, fact) in self.facts.iter().enumerate() {
            if !evaluate(index, fact, &mut context)? {
                return Ok(Some(index));
            }
        }
        Ok(None)
    }

    pub(super) fn validate_pin(
        &self,
        constants: &[Value],
        meter: &Meter,
    ) -> Result<(), Diagnostic> {
        if self.sorts.len() != constants.len() {
            return Err(Diagnostic::InvalidPinnedConstants);
        }
        for ((sort, fixed), value) in self.sorts.iter().zip(&self.fixed).zip(constants) {
            value
                .account_nodes(&mut 0, Some(meter))
                .map_err(|error| match error {
                    Diagnostic::Domain(_) => Diagnostic::InvalidPinnedConstants,
                    other => other,
                })?;
            if !sort.accepts(value) || fixed.as_ref().is_some_and(|fixed| fixed != value) {
                return Err(Diagnostic::InvalidPinnedConstants);
            }
        }
        Ok(())
    }

    pub(super) fn visit<B>(
        &self,
        pinned: Option<&[Value]>,
        meter: &Meter,
        stats: &mut InstanceStats,
        storage: &crate::expression::StorageContext,
        mut visit: impl FnMut(&[Value], &mut InstanceStats) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> Result<ControlFlow<B>, Diagnostic> {
        let _phase = crate::observe::span(crate::observe::Phase::Generation);
        let charge_candidate = |stats: &mut InstanceStats| {
            meter.charge()?;
            stats.candidates = stats.candidates.saturating_add(1);
            Ok::<(), Diagnostic>(())
        };
        let mut admit = |constants: &[Value], stats: &mut InstanceStats| {
            stats.admissible = stats.admissible.saturating_add(1);
            let _phase = crate::observe::span(crate::observe::Phase::Instance);
            visit(constants, stats)
        };
        if let Some(constants) = pinned {
            charge_candidate(stats)?;
            self.validate_pin(constants, meter)?;
            let constants = storage.bind_constants(constants, &self.sorts);
            return if self.admissible_with_storage(&constants, meter, storage)? {
                admit(&constants, stats)
            } else {
                Ok(ControlFlow::Continue(()))
            };
        }
        let widths = self.widths.as_ref().map_err(|error| *error)?;
        let mut generated = if self.generation == GenerationMode::Generic {
            None
        } else {
            GenerationPlan::compile(&self.sorts, &self.fixed, &self.facts, widths, meter)?
        };
        if self.generation == GenerationMode::Structured && generated.is_none() {
            return Err(Diagnostic::InvalidRead);
        }
        let visitor_widths = generated
            .as_ref()
            .map_or_else(|| widths.clone(), |plan| plan.widths.clone());
        let mut memo = self
            .fact_plan
            .as_ref()
            .and_then(|plan| FactMemo::new(plan.projections(), widths.len()));
        let result = visit_assignments_with_pruning(&visitor_widths, None, |digits, _| {
            charge_candidate(stats)?;
            if let Some(plan) = &mut generated
                && let Some(prefix) = plan.reject(digits, meter)?
            {
                return Ok(VisitDecision::SkipPrefix(prefix));
            }
            let decoded;
            let ordinals = if let Some(plan) = &generated {
                decoded = plan.ordinals(digits, meter)?;
                decoded.as_slice()
            } else {
                digits
            };
            let mut unbound = ordinals.iter().copied();
            let constants = self
                .sorts
                .iter()
                .zip(&self.fixed)
                .map(|(sort, fixed)| {
                    if let Some(value) = fixed {
                        value.account_nodes(&mut 0, Some(meter))?;
                        Ok(storage.constant_value(value.clone(), sort))
                    } else {
                        storage.decode_constant(
                            sort,
                            unbound.next().expect("checked constant axis"),
                            Some(meter),
                        )
                    }
                })
                .collect::<Result<Vec<_>, _>>()?;
            if let Some(rows) = &self.rows
                && !rows.accepts(&constants, meter)?
            {
                for _ in 0..=visitor_widths.len() {
                    meter.charge()?;
                }
                return Ok(VisitDecision::SkipPrefix(
                    generated
                        .as_ref()
                        .map_or(rows.prefix, |plan| plan.prefix(rows.prefix)),
                ));
            }
            let rejected =
                self.first_rejected_fact(&constants, meter, storage, |index, fact, context| {
                    if let Some(memo) = &mut memo {
                        memo.evaluate(index, ordinals, meter, || fact.predicate(context))
                    } else {
                        fact.predicate(context)
                    }
                })?;
            if let Some(index) = rejected {
                let prefix = match &self.fact_plan {
                    Some(plan) => plan.reject(index, meter)?,
                    None => None,
                };
                let prefix = prefix.map(|prefix| {
                    generated
                        .as_ref()
                        .map_or(prefix, |plan| plan.prefix(prefix))
                });
                return Ok(prefix.map_or(VisitDecision::Continue, VisitDecision::SkipPrefix));
            }
            Ok(match admit(&constants, stats)? {
                ControlFlow::Break(value) => VisitDecision::Stop(value),
                ControlFlow::Continue(()) => VisitDecision::Continue,
            })
        })
        .map_err(|error| match error {
            PrunedVisitError::Visitor(error) => error,
            PrunedVisitError::InvalidPrefix { .. } => Diagnostic::InvalidRead,
        })?;
        Ok(match result.outcome {
            VisitOutcome::Stopped(result) => ControlFlow::Break(result),
            VisitOutcome::Exhausted => ControlFlow::Continue(()),
            // Only the shared meter can interrupt traversal; the visitor's own
            // independent cutoff is disabled.
            VisitOutcome::Cutoff => return Err(Diagnostic::WorkLimit),
        })
    }

    /// Visit facts-admissible constants in enumeration order without retaining them.
    pub fn visit_admissible<B>(
        &self,
        meter: &Meter,
        mut visit: impl FnMut(&[Value]) -> Result<ControlFlow<B>, Diagnostic>,
    ) -> Result<ControlFlow<B>, Diagnostic> {
        let storage = crate::expression::StorageContext::new(self.storage_mode());
        self.visit(
            None,
            meter,
            &mut InstanceStats::default(),
            &storage,
            |values, _| visit(values),
        )
    }

    pub fn run(&self, query: &Expr, meter: &Meter) -> StaticReport {
        self.run_with(query, None, meter)
    }

    pub fn run_pinned(&self, query: &Expr, constants: &[Value], meter: &Meter) -> StaticReport {
        self.run_with(query, Some(constants), meter)
    }

    pub(super) fn check_generation(&self, generated: bool) -> Result<(), Diagnostic> {
        if generated && let Err(error) = self.widths {
            return Err(error.into());
        }
        Ok(())
    }

    fn run_with(&self, query: &Expr, pinned: Option<&[Value]>, meter: &Meter) -> StaticReport {
        let storage = crate::expression::StorageContext::new(self.storage_mode());
        let mut instances = InstanceStats::default();
        let verdict = match self
            .check_query_metered(query, Some(meter))
            .and_then(|()| self.check_generation(pinned.is_none()))
            .and_then(|()| {
                if pinned.is_none()
                    && let Some(rows) = &self.rows
                {
                    rows.certify_query(query, meter)?;
                }
                Ok(())
            }) {
            Err(Diagnostic::WorkLimit) => StaticVerdict::Cutoff,
            Err(error) => StaticVerdict::Invalid(error),
            Ok(()) => {
                let visit = self.visit(pinned, meter, &mut instances, &storage, |constants, _| {
                    if query.predicate(&mut self.context(constants, meter, &storage))? {
                        Ok(ControlFlow::Break(constants.to_vec()))
                    } else {
                        Ok(ControlFlow::Continue(()))
                    }
                });
                match visit {
                    Ok(ControlFlow::Break(constants)) => StaticVerdict::Found(constants),
                    Ok(ControlFlow::Continue(())) if instances.admissible == 0 => {
                        StaticVerdict::NoInstance
                    }
                    Ok(ControlFlow::Continue(())) => StaticVerdict::Unreachable,
                    Err(Diagnostic::WorkLimit) => StaticVerdict::Cutoff,
                    Err(Diagnostic::InvalidPinnedConstants) => {
                        StaticVerdict::Invalid(Diagnostic::InvalidPinnedConstants)
                    }
                    Err(error) => StaticVerdict::EvaluationError(error),
                }
            }
        };
        instances.structural_work = meter.work();
        StaticReport {
            verdict,
            work: meter.work(),
            instances,
        }
    }
}
