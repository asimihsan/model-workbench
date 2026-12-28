//! Observe a temporal response on a replayed finite prefix.

use model_workbench_core as core;

use crate::{
    Binding, Diagnostic, DiagnosticKind, Document, State,
    bindings::decode,
    elaborate::{SelectedQuery, elaborate_with_storage},
};

use super::{CompatiblePath, SessionError, SessionInstance, SessionPrefix, execution_error};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResponseObservationLimits {
    pub replay_work: u64,
    pub observation_work: u64,
}

pub use model_workbench_protocol::recording::ObservedObligation;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResponseObservation {
    pub source_sha256: String,
    pub scenario: String,
    pub property: String,
    /// Present after the grounding's names and types have been checked.
    pub grounding: Option<Vec<Binding>>,
    pub obligations: Vec<ObservedObligation>,
    pub observed_states: usize,
    pub cutoff: bool,
    pub replay_work: u64,
    pub observation_work: u64,
}

impl SessionInstance<'_> {
    /// Observe a single grounding of a declared temporal response. Rechecking
    /// this finite prefix does not assess the fairness of any continuation.
    pub fn observe_response(
        &self,
        document: &Document,
        prefix: &SessionPrefix,
        property: &str,
        grounding: &[Binding],
        limits: ResponseObservationLimits,
    ) -> Result<ResponseObservation, SessionError> {
        self.require_response_source(document)?;
        let replay_work = self.verify_prefix(prefix, limits.replay_work)?;
        let states = std::iter::once(&prefix.initial).chain(
            prefix
                .steps
                .iter()
                .map(|checkpoint| &checkpoint.transition.destination),
        );
        self.observe_verified_response(
            document,
            property,
            grounding,
            limits.observation_work,
            replay_work,
            states,
        )
    }

    /// Observe a response on one strictly replayed model path, including
    /// explicit stutter. For a path selected by a recording check, these
    /// obligations describe that modeled explanation. A partial observation
    /// mapping can admit different compatible paths.
    pub fn observe_compatible_response(
        &self,
        document: &Document,
        path: &CompatiblePath,
        property: &str,
        grounding: &[Binding],
        limits: ResponseObservationLimits,
    ) -> Result<ResponseObservation, SessionError> {
        self.observe_compatible(
            document,
            path,
            property,
            grounding,
            limits.replay_work,
            |_| limits.observation_work,
        )
    }

    pub(crate) fn observe_compatible_response_with_budget(
        &self,
        document: &Document,
        path: &CompatiblePath,
        property: &str,
        grounding: &[Binding],
        work_limit: u64,
    ) -> Result<ResponseObservation, SessionError> {
        self.observe_compatible(
            document,
            path,
            property,
            grounding,
            work_limit,
            |replay_work| work_limit - replay_work,
        )
    }

    fn observe_compatible(
        &self,
        document: &Document,
        path: &CompatiblePath,
        property: &str,
        grounding: &[Binding],
        replay_limit: u64,
        observation_limit: impl FnOnce(u64) -> u64,
    ) -> Result<ResponseObservation, SessionError> {
        self.require_response_source(document)?;
        let replay_work = self.verify_compatible_path(path, replay_limit)?;
        let states =
            std::iter::once(&path.initial).chain(path.steps.iter().map(|step| &step.destination));
        self.observe_verified_response(
            document,
            property,
            grounding,
            observation_limit(replay_work),
            replay_work,
            states,
        )
    }

    fn require_response_source(&self, document: &Document) -> Result<(), SessionError> {
        if document.source_sha256() != self.model.source_sha256() {
            return Err(Diagnostic::new(
                DiagnosticKind::InvalidReplay,
                "response property must come from the session's exact model source",
            )
            .into());
        }
        Ok(())
    }

    fn observe_verified_response<'a>(
        &self,
        document: &Document,
        property: &str,
        grounding: &[Binding],
        observation_work: u64,
        replay_work: u64,
        states: impl Iterator<Item = &'a State>,
    ) -> Result<ResponseObservation, SessionError> {
        let selected = elaborate_with_storage(
            document.tree.root(),
            self.model.scenario(),
            property,
            core::StorageMode::Auto,
        )?;
        let SelectedQuery::Temporal {
            model,
            query,
            response_binders,
        } = &selected.plan
        else {
            return Err(Diagnostic::new(
                DiagnosticKind::Unsupported,
                "expected a temporal response property",
            )
            .into());
        };
        if selected.atoms != self.model.selected.atoms
            || selected.variables != self.model.selected.variables
        {
            return Err(Diagnostic::new(
                DiagnosticKind::InvalidReplay,
                "response scope differs from the session",
            )
            .into());
        }

        let meter = core::Meter::new(Some(observation_work));
        let mut report = ResponseObservation {
            source_sha256: self.model.source_sha256().to_owned(),
            scenario: self.model.scenario().to_owned(),
            property: property.to_owned(),
            grounding: None,
            obligations: Vec::new(),
            observed_states: 0,
            cutoff: false,
            replay_work,
            observation_work: 0,
        };
        let evaluated = (|| {
            let values = decode(&selected.atoms, response_binders, grounding, &meter)?;
            let response = model
                .pinned_response(query, &self.constants, &values, &meter)
                .map_err(|error| execution_error(error, &meter))?;
            report.grounding = Some(grounding.to_vec());
            let mut first_pending = 0;
            for (index, named) in states.enumerate() {
                let state = decode(&selected.atoms, &selected.variables, named, &meter)?;
                let (trigger, discharged) = response
                    .observe(&state, first_pending < report.obligations.len(), &meter)
                    .map_err(|error| execution_error(error, &meter))?;
                if trigger {
                    report.obligations.push(ObservedObligation {
                        triggered_at: index,
                        responded_at: None,
                    });
                }
                if discharged {
                    for obligation in &mut report.obligations[first_pending..] {
                        obligation.responded_at = Some(index);
                    }
                    first_pending = report.obligations.len();
                }
                report.observed_states += 1;
            }
            Ok::<_, Diagnostic>(())
        })();
        if let Err(error) = evaluated {
            if error.kind != DiagnosticKind::Cutoff {
                return Err(error.into());
            }
            report.cutoff = true;
        }
        report.observation_work = meter.work();
        Ok(report)
    }
}
