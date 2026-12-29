use super::{
    Action, Bound, CheckedModel, CheckedTemplate, Model, Query, Report, State, StaticTemplate,
    Step, Successors, Template, Verdict,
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
        for sort in self.variables.iter().chain(
            self.actions
                .iter()
                .flat_map(|action: &Action| &action.parameters),
        ) {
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
