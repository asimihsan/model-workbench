//! Compare a recorded pinned request with its checked configuration.

use model_workbench::Instance;
use serde::Deserialize;

use super::{EngineKind, ResultV2, Solver};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    pub(super) instance: Option<Instance>,
}

impl Request {
    pub(super) fn validate(
        &self,
        solver: Option<Solver>,
        has_proof: bool,
        result: Option<&ResultV2>,
    ) -> Result<(), &'static str> {
        if solver == Some(Solver::Owned) || has_proof {
            return Err("v2 pinned check disagrees with the solver or requests a proof");
        }
        let Some(result) = result else {
            return Ok(());
        };
        let instance = self
            .instance
            .as_ref()
            .ok_or("v2 pinned check lacks its input configuration")?;
        if result.solver.selected != EngineKind::Exhaustive
            || result.expectation.is_some()
            || result.judgement.is_some()
            || result.selection.scope != instance.scope
            || result
                .instance
                .as_ref()
                .is_some_and(|found| instance != found)
        {
            return Err(
                "v2 pinned result disagrees with the supplied configuration or check scope",
            );
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Reason {
    PinnedConfiguration,
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Generation {
    Pinned,
    #[serde(other)]
    Other,
}
