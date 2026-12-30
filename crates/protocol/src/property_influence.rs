//! Potential typed dependencies, without a reachability or causality claim.

use serde::{Deserialize, Serialize};

use crate::{WorkUnits, property_observations, quality::v3::DiagnosticKind};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub schema: Schema,
    pub observations: property_observations::Report,
    pub influence: Influence,
    pub analysis_work: WorkUnits,
    pub analysis_work_limit: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Schema {
    #[serde(rename = "model-workbench/property-influence/v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Influence {
    Known {
        upstream_state: Vec<String>,
        initializer: Reads,
        facts: Vec<Reads>,
        actions: Vec<Action>,
    },
    Unknown {
        diagnostic: DiagnosticKind,
        message: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Reads {
    pub constants: Vec<String>,
    pub current: Vec<String>,
    pub next: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Update {
        name: String,
        guard: Reads,
        writes: Vec<Write>,
    },
    Relation {
        name: String,
        predicate: Reads,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Write {
    pub target: String,
    pub reads: Reads,
}

impl Report {
    /// Bind an inspection to its inputs and v1 phase caps. This validates
    /// report consistency, not the truth of the underlying dependency graph.
    pub fn matches_request(
        &self,
        digest: &str,
        scenario: &str,
        property: &str,
        limit: u64,
    ) -> bool {
        use crate::check::v2::QueryKind;
        use property_observations::{ExpressionRole as Role, Observation, TypeInventory};
        let o = &self.observations;
        if o.source_sha256 != digest
            || o.scenario != scenario
            || o.property != property
            || o.expression_work_limit.0 != limit.min(100_000)
            || o.expression_work.0 > o.expression_work_limit.0
            || self.analysis_work_limit.0 != (limit - o.expression_work.0).min(65_536)
            || self.analysis_work.0 > self.analysis_work_limit.0
        {
            return false;
        }
        let temporal = o.query_kind == QueryKind::Temporal;
        let roles_match = match o.sections.as_slice() {
            [only] => {
                only.role == Role::Property
                    && (!temporal || matches!(only.observation, Observation::Unknown { .. }))
            }
            [first, last] => temporal && first.role == Role::Trigger && last.role == Role::Response,
            _ => false,
        };
        if !roles_match {
            return false;
        }
        if let Some(reason) = o
            .sections
            .iter()
            .find_map(|section| match &section.observation {
                Observation::Unknown { diagnostic, .. } => Some(diagnostic),
                Observation::Known { .. } => None,
            })
        {
            return self.analysis_work.0 == 0
                && matches!(&self.influence, Influence::Unknown {diagnostic,..} if diagnostic == reason);
        }
        matches!(o.types, TypeInventory::Known { .. })
            && (matches!(self.influence, Influence::Unknown { .. })
                || (self.analysis_work_limit.0 > 0
                    && matches!(
                        o.query_kind,
                        QueryKind::Reachable
                            | QueryKind::Invariant
                            | QueryKind::TransitionInvariant
                    )))
    }
}
