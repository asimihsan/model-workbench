//! Lower the additional Boolean expressions requested by a model session.
use super::{Elaboration, Lowerer, Phase, SelectedQuery, Selection, Ty, core, input, typing_error};
use crate::Diagnostic;
use std::collections::BTreeMap;

impl Elaboration<'_> {
    pub(crate) fn session_predicates(
        &self,
        selection: &Selection,
        names: &[&str],
    ) -> Result<BTreeMap<String, core::Query>, Diagnostic> {
        let mut predicates = BTreeMap::new();
        if names.is_empty() {
            return Ok(predicates);
        }
        let SelectedQuery::Behavior { model, .. } = &selection.plan else {
            return Err(input(
                self.root,
                "named predicates require a behavioral session",
            ));
        };
        let mut lower = Lowerer::new(&self.declarations, &selection.atoms, true)?;
        for &name in names {
            let body = self.declarations.state_predicate(name).ok_or_else(|| {
                input(
                    self.root,
                    format!("unknown state predicate or invariant {name}"),
                )
            })?;
            if predicates.contains_key(name) {
                return Err(input(body, format!("repeated session predicate {name}")));
            }
            let query =
                core::Query::Invariant(lower.in_phase(Phase::State, &[], body, &Ty::Bool)?);
            model
                .check_query(&query)
                .map_err(|error| typing_error(body, "invalid session predicate", error))?;
            predicates.insert(name.to_owned(), query);
        }
        Ok(predicates)
    }
}
