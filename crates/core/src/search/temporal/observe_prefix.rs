//! Evaluate the state predicates of one grounded response on a finite prefix.

use super::{Bound, CheckedTemplate, Meter, Response, State, TemporalQuery, Value};
use crate::search::replay::{ReplayError, typed};

/// A typed response and its configuration, checked before observing states.
pub struct PinnedResponse<'a> {
    pub(super) bound: Bound<'a>,
    pub(super) response: &'a Response,
    pub(super) grounding: &'a [Value],
}

impl CheckedTemplate {
    pub fn pinned_response<'a>(
        &'a self,
        query: &'a TemporalQuery,
        constants: &'a [Value],
        grounding: &'a [Value],
        meter: &Meter,
    ) -> Result<PinnedResponse<'a>, ReplayError> {
        self.validate_pinned_constants(constants, meter)
            .map_err(|error| {
                if error == crate::Diagnostic::InvalidPinnedConstants {
                    ReplayError::BadInstance
                } else {
                    error.into()
                }
            })?;
        self.check_temporal_metered(query, Some(meter))
            .map_err(ReplayError::invalid_query)?;
        let [response] = query.responses.as_slice() else {
            return Err(ReplayError::InvalidQuery(crate::Diagnostic::InvalidLiteral));
        };
        if !typed(&response.binders, grounding, Some(meter))? {
            return Err(ReplayError::InvalidQuery(crate::Diagnostic::TypeMismatch));
        }
        let bound = self.bind(constants);
        if !bound.admissible_instance(meter)? {
            return Err(ReplayError::NoInstance);
        }
        Ok(PinnedResponse {
            bound,
            response,
            grounding,
        })
    }
}

impl PinnedResponse<'_> {
    /// Returns the trigger and whether a new or outstanding obligation
    /// was discharged. Never reads the response before an obligation exists.
    pub fn observe(
        &self,
        state: &State,
        outstanding: bool,
        meter: &Meter,
    ) -> Result<(bool, bool), ReplayError> {
        if !typed(&self.bound.template.variables, state, Some(meter))? {
            return Err(ReplayError::InvalidQuery(crate::Diagnostic::TypeMismatch));
        }
        let mut context = self
            .bound
            .context(state, &[], self.grounding, Some(meter))
            .with_binding_sorts(&self.response.binders);
        let trigger = self.response.trigger.predicate(&mut context)?;
        let discharged =
            (trigger || outstanding) && self.response.response.predicate(&mut context)?;
        Ok((trigger, discharged))
    }
}
