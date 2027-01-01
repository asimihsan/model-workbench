//! Source-ordered query selection shared by command producers and report readers.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::QueryDescription;
use crate::{WorkUnits, strict_json::Strict};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BatchFilters {
    pub scenarios: Vec<String>,
    pub properties: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BatchSelection<'a> {
    pub filters: BatchFilters,
    pub declared: Vec<QueryDescription<'a>>,
    pub missing_combinations: WorkUnits,
}

/// Positions in the original declaration list, in source order.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SelectedQueries {
    pub indices: Vec<usize>,
    pub missing_combinations: WorkUnits,
    pub missing_examples: Vec<String>,
}

impl BatchFilters {
    pub(crate) fn deserialize_record<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        let Strict(filters) = Strict::deserialize(deserializer)?;
        if !filters.is_object() {
            return Err(D::Error::custom("batch filters must be a JSON record"));
        }
        Self::deserialize(&filters).map_err(D::Error::custom)
    }

    pub fn is_empty(&self) -> bool {
        self.scenarios.is_empty() && self.properties.is_empty()
    }

    pub fn select(&self, declared: &[QueryDescription<'_>]) -> Result<SelectedQueries, String> {
        let scenarios = names(&self.scenarios, "scenario")?;
        let properties = names(&self.properties, "property")?;
        let mut known = BTreeSet::new();
        let mut selected = BTreeSet::new();
        let mut selected_scenarios = BTreeSet::new();
        let mut selected_properties = BTreeSet::new();
        let mut indices = Vec::new();
        for (index, query) in declared.iter().enumerate() {
            let scenario = query.scenario.as_ref();
            let property = query.property.as_ref();
            if !known.insert((scenario, property)) {
                return Err(format!("duplicate declared query {property} in {scenario}"));
            }
            if (scenarios.is_empty() || scenarios.contains(scenario))
                && (properties.is_empty() || properties.contains(property))
            {
                indices.push(index);
                selected.insert((scenario, property));
                selected_scenarios.insert(scenario);
                selected_properties.insert(property);
            }
        }
        if let Some(name) = scenarios.difference(&selected_scenarios).next() {
            return Err(format!(
                "scenario filter {name:?} matches no selected declared query"
            ));
        }
        if let Some(name) = properties.difference(&selected_properties).next() {
            return Err(format!(
                "property filter {name:?} matches no selected declared query"
            ));
        }
        let mut missing_examples = Vec::new();
        let missing = if !scenarios.is_empty() && !properties.is_empty() {
            let combinations = (scenarios.len() as u64)
                .checked_mul(properties.len() as u64)
                .ok_or("too many scenario and property combinations")?;
            if combinations > indices.len() as u64 {
                // Each visited pair produces an example or accounts for one selected row.
                'examples: for scenario in &self.scenarios {
                    for property in &self.properties {
                        if !selected.contains(&(scenario.as_str(), property.as_str())) {
                            missing_examples.push(format!("{property} in {scenario}"));
                            if missing_examples.len() == 8 {
                                break 'examples;
                            }
                        }
                    }
                }
            }
            combinations - indices.len() as u64
        } else {
            0
        };
        Ok(SelectedQueries {
            indices,
            missing_combinations: WorkUnits(missing),
            missing_examples,
        })
    }
}

fn names<'a>(filters: &'a [String], kind: &str) -> Result<BTreeSet<&'a str>, String> {
    let mut names = BTreeSet::new();
    for name in filters {
        if name.is_empty() || !names.insert(name.as_str()) {
            return Err(format!("empty or duplicate {kind} filter {name:?}"));
        }
    }
    Ok(names)
}
