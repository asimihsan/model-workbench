//! Optional diagnosis after strict replay. Structural consistency cannot
//! establish the truth of a guard. That requires the original model.
use crate::{WorkUnits, replay_fairness::Disabling};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Guards {
    pub kind: Version,
    pub work_limit: WorkUnits,
    pub work: WorkUnits,
    pub exhausted: bool,
    pub unstarted: usize,
    pub edges: Vec<Edge>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub enum Version {
    #[serde(rename = "replay_guards_v1")]
    V1,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub rule: usize,
    pub source: usize,
    pub evidence: Evidence,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Evidence {
    /// Half-open UTF-8 byte interval in the original model, when available.
    FalseGuard {
        #[serde(deserialize_with = "Deserialize::deserialize")]
        span: Option<std::ops::Range<usize>>,
    },
    UnchangedUpdate,
    RelationWithoutChangingSuccessor,
    Cutoff,
    Unavailable,
}

impl Guards {
    /// Match the exact prefix of retained disabling sources, in rule order.
    /// An exhausted diagnostic may still establish falsity of the whole guard
    /// before a more precise subexpression lookup runs out of work.
    pub fn read(
        raw: &serde_json::Value,
        disabling: &Disabling,
        source: &str,
        limit: u64,
    ) -> Option<Self> {
        let result = Self::deserialize(raw).ok()?;
        let Disabling::Loop { rules } = disabling;
        let mut expected = rules
            .iter()
            .enumerate()
            .flat_map(|(rule, row)| row.sources.iter().map(move |&position| (rule, position)));
        if result.work_limit.0 != limit
            || result.work.0 > limit
            || result.exhausted && (result.work.0 != limit || result.edges.is_empty())
            || !result.exhausted && result.unstarted != 0
            || serde_json::to_value(&result).ok()? != *raw
        {
            return None;
        }
        let mut minimum = 0;
        // Rows are contiguous. Keep the last established action category
        // across unavailable diagnoses without retaining a per-edge map.
        let mut previous = None;
        for (i, edge) in result.edges.iter().enumerate() {
            if expected.next()? != (edge.rule, edge.source) {
                return None;
            }
            let last_at_limit = result.exhausted && i + 1 == result.edges.len();
            match &edge.evidence {
                Evidence::Cutoff if !last_at_limit => return None,
                Evidence::Cutoff => continue,
                Evidence::FalseGuard { span } => {
                    if let Some(span) = span
                        && source.get(span.clone())?.is_empty()
                    {
                        return None;
                    }
                }
                _ if last_at_limit => return None,
                _ => {}
            }
            if !matches!(edge.evidence, Evidence::Unavailable) {
                let relation = matches!(edge.evidence, Evidence::RelationWithoutChangingSuccessor);
                if previous == Some((edge.rule, !relation)) {
                    return None;
                }
                previous = Some((edge.rule, relation));
            }
            // Every completed edge pays for dispatch and binding decode
            // before any additional value- or action-specific work.
            minimum += 2;
        }
        (result.unstarted == expected.count()
            && result.work.0 >= minimum
            && (!result.edges.is_empty() || result.work.0 == 0))
            .then_some(result)
    }
}

#[cfg(feature = "report-schema")]
pub fn schema() -> schemars::Schema {
    schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<Guards>()
}
