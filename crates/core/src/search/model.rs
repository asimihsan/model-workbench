use super::{
    Bound, CheckedModel, CheckedTemplate, Model, Query, Report, State, StaticTemplate, Step,
    Successors, Template, Verdict,
};
use crate::budget::{Meter, StaticTypeBudget};
use crate::domain::axis_widths;
use crate::expression::{Context, require};
use crate::{Diagnostic, Sort};
use std::collections::BTreeSet;

impl Model {
    pub fn check(self) -> Result<CheckedModel, Diagnostic> {
        self.check_with_storage(crate::StorageMode::Auto)
    }
    pub fn check_with_storage(
        self,
        storage: crate::StorageMode,
    ) -> Result<CheckedModel, Diagnostic> {
        let template = Template {
            constants: self
                .constants
                .into_iter()
                .map(|(sort, value)| (sort, Some(value)))
                .collect(),
            variables: self.variables,
            facts: self.facts,
            init: self.init,
            actions: self.actions,
        }
        .check_with_storage(storage)?;
        let constants = template
            .static_part
            .fixed
            .iter()
            .flatten()
            .cloned()
            .collect();
        Ok(CheckedModel {
            template,
            constants,
        })
    }
}

impl Template {
    pub fn check(self) -> Result<CheckedTemplate, Diagnostic> {
        self.check_with_storage(crate::StorageMode::Auto)
    }
    pub fn check_with_storage(
        self,
        storage: crate::StorageMode,
    ) -> Result<CheckedTemplate, Diagnostic> {
        let typing = StaticTypeBudget::new();
        let widths = axis_widths(&self.variables)?;
        let static_part = StaticTemplate {
            constants: self.constants,
            facts: self.facts,
        }
        .check_with(&typing, storage)?;
        let mut context = Context {
            constants: &static_part.sorts,
            current: crate::expression::Current::Slice(&self.variables),
            next: &[],
            bindings: vec![],
            scope: static_part.scope.clone(),
            meter: None,
            typing: Some(&typing),
            runtime: Default::default(),
            storage: None,
        };
        #[cfg(feature = "behavioral-reduction-study")]
        let mut ordered_field_kinds = true;
        for sort in &self.variables {
            #[cfg(feature = "behavioral-reduction-study")]
            sort.register_with(&mut context.scope, &mut |field| {
                ordered_field_kinds &= matches!(
                    field,
                    Sort::Bool | Sort::Atom { .. } | Sort::Record(_) | Sort::Seq(..)
                );
            })?;
            #[cfg(not(feature = "behavioral-reduction-study"))]
            sort.register(&mut context.scope)?;
        }
        for sort in self.actions.iter().flat_map(|action| &action.parameters) {
            sort.register(&mut context.scope)?;
        }
        require(self.init.sort(&mut context)?, &Sort::Bool)?;
        let mut parameter_widths = Vec::new();
        let mut successor_writes = Vec::with_capacity(self.actions.len());
        for action in &self.actions {
            parameter_widths.push(axis_widths(&action.parameters)?);
            context.bindings.clone_from(&action.parameters);
            match &action.step {
                Step::Update { guard, writes } => {
                    require(guard.sort(&mut context)?, &Sort::Bool)?;
                    let mut assigned = BTreeSet::new();
                    for (index, value) in writes {
                        let sort = self.variables.get(*index).ok_or(Diagnostic::InvalidRead)?;
                        if !assigned.insert(*index) {
                            return Err(Diagnostic::DuplicateWrite);
                        }
                        require(value.sort(&mut context)?, sort)?;
                    }
                    // Keep the same slot order as full-row numbering, without
                    // changing evaluation order in the action itself.
                    successor_writes.push(
                        (assigned.len() < self.variables.len())
                            .then(|| assigned.into_iter().collect()),
                    );
                }
                Step::Relation(predicate) => {
                    successor_writes.push(None);
                    context.next = &self.variables;
                    require(predicate.sort(&mut context)?, &Sort::Bool)?;
                    context.next = &[];
                }
            }
        }
        let scope = context.scope;
        let execution = super::execution::Plans::compile(
            &static_part.sorts,
            &self.variables,
            &self.init,
            &self.actions,
        );
        #[cfg(feature = "behavioral-reduction-study")]
        let varying_layout = self
            .actions
            .iter()
            .all(|action| matches!(action.step, Step::Update { .. }))
            .then(|| {
                varying_layout(
                    &widths,
                    &successor_writes,
                    matches!(
                        execution.initial(),
                        Some(super::execution::Candidates::Unique(_))
                    ),
                )
            });
        Ok(CheckedTemplate {
            execution,
            #[cfg(all(
                feature = "branch-observation-study",
                feature = "behavioral-reduction-study"
            ))]
            has_observation_markers: typing.has_observation_markers(),
            static_part,
            variables: self.variables,
            init: self.init,
            actions: self.actions,
            #[cfg(feature = "behavioral-reduction-study")]
            varying_layout,
            #[cfg(feature = "behavioral-reduction-study")]
            ordered_field_kinds,
            widths,
            parameter_widths,
            successor_writes,
            scope,
        })
    }
}

impl CheckedModel {
    pub fn storage_mode(&self) -> crate::StorageMode {
        self.template.storage_mode()
    }

    pub fn set_execution(&mut self, mode: super::ExecutionMode) {
        self.template.set_execution(mode);
    }

    pub fn execution_info(&self) -> super::ExecutionInfo {
        self.template.execution_info()
    }

    pub(super) fn bound(&self) -> Bound<'_> {
        self.template.bind(&self.constants)
    }

    pub fn run(&self, query: &Query, limit: Option<u64>) -> Report {
        self.bound().run_fixed(query, &Meter::new(limit))
    }

    pub fn check_query(&self, query: &Query) -> Result<(), Diagnostic> {
        self.template.check_query(query)
    }

    pub fn successors(&self, source: &State, limit: Option<u64>) -> Result<Successors, Verdict> {
        self.bound().successors(source, limit)
    }
}

#[cfg(feature = "behavioral-reduction-study")]
impl CheckedTemplate {
    /// Count potentially varying fields and multiply their domain sizes,
    /// saturating at u64::MAX. A unique initializer permits ignoring fields
    /// with no writers. Other initializers count all fields. Return None
    /// for relational steps outside the guarded update fragment.
    /// This hint cannot establish reachability or certify a reduction.
    pub fn varying_layout(&self) -> Option<(usize, u64)> {
        self.varying_layout
    }
}

#[cfg(feature = "behavioral-reduction-study")]
fn varying_layout(widths: &[usize], writes: &[Option<Box<[usize]>>], unique: bool) -> (usize, u64) {
    // Reuse validated field ordinals. Relations were excluded, so None means a full write.
    let mut seen = vec![!unique; widths.len()];
    if unique {
        for action in writes {
            let Some(slots) = action else {
                seen.fill(true);
                break;
            };
            for &slot in slots {
                seen[slot] = true;
            }
        }
    }
    widths
        .iter()
        .zip(seen)
        .filter(|(_, written)| *written)
        .fold((0, 1), |(count, product), (&width, _)| {
            (count + 1, product.saturating_mul(width as u64))
        })
}

#[cfg(all(test, feature = "behavioral-reduction-study"))]
mod tests {
    use super::varying_layout;
    use proptest::prelude::*;

    #[test]
    fn varying_layout_handles_full_writes_overflow_and_empty_domains() {
        assert_eq!(varying_layout(&[2; 64], &[None], true), (64, u64::MAX));
        let mut widths = vec![2; 65];
        widths.push(0);
        assert_eq!(varying_layout(&widths, &[], false), (66, 0));
        assert_eq!(varying_layout(&widths, &[], true), (0, 1));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn varying_layout_counts_each_writable_slot_once(
            widths in prop::collection::vec(0usize..=32, 8),
            actions in prop::collection::vec(any::<u8>(),0..=12),
            unique in any::<bool>(),
        ) {
            let writes=actions.iter().map(|&mask|Some(
                (0..8).filter(|slot|mask & (1 << slot) != 0).collect::<Vec<_>>().into_boxed_slice()
            )).collect::<Vec<_>>();
            let union=if unique {actions.iter().fold(0u8,|a,b|a|b)}else{u8::MAX};
            let product=widths.iter().enumerate().filter(|(i,_)|union&(1<<i)!=0)
                .map(|(_,n)|*n as u64).product::<u64>();
            prop_assert_eq!(varying_layout(&widths,&writes,unique),(union.count_ones() as usize,product));
        }
    }
}
