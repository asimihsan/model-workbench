use std::sync::Arc;

use model_workbench_protocol::configuration::{
    ConfigurationArtifact, ConfigurationPayload, INSTANCE_BYTE_LIMIT,
};

use super::RecordingInvestigation;
use crate::{
    artifact_digest::sha256,
    state::{AppState, Artifact},
};

impl RecordingInvestigation {
    pub(crate) fn can_pin(&self, state: &AppState) -> bool {
        !state.busy
            && self.matches_source(&state.inputs.source)
            && state.description.as_ref().is_some_and(|description| {
                description.queries.iter().any(|query| {
                    query.scenario == self.recording.scenario
                        && query.property == self.recording.property
                        && query.kind == "invariant"
                })
            })
    }

    /// Prepare a source-bound pin for the normal engine path. The engine still
    /// validates the typed constants and scenario facts when the user runs it.
    pub(crate) fn configuration_for(&self, state: &AppState) -> Result<Artifact, String> {
        if !self.can_pin(state) {
            return Err("The recording's query is unavailable for this editor source.".into());
        }
        let description = state
            .description
            .as_ref()
            .ok_or("The editor has no model description.")?;
        let payload = ConfigurationPayload {
            model: description.model.clone(),
            source_sha256: self.recording.source_sha256.clone(),
            origin_scenario: self.recording.scenario.clone(),
            instance: self.recording.instance.clone(),
        };
        let payload_bytes = serde_json::to_vec(&payload).map_err(|error| error.to_string())?;
        let envelope = ConfigurationArtifact {
            version: 1,
            sha256: sha256(&payload_bytes),
            payload,
        };
        let text = serde_json::to_string(&envelope).map_err(|error| error.to_string())?;
        if text.len() > INSTANCE_BYTE_LIMIT {
            return Err("The recorded configuration exceeds the configuration size limit.".into());
        }
        Ok(Artifact {
            text: Arc::new(text),
            source_at_load: state.inputs.source.clone(),
        })
    }
}
