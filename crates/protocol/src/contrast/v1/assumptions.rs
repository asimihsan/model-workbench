//! Grounded fairness obligations and the source directives that produced them.

use std::{borrow::Cow, collections::BTreeSet};

use serde::{Deserialize, Serialize};

use super::{Stage, StageStatus};
use crate::{Binding, Instance, Value, WorkUnits, check::v2::Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Strength {
    Weak,
    Strong,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Obligation<'a> {
    pub strength: Strength,
    pub action: Cow<'a, str>,
    pub arguments: Cow<'a, [Binding]>,
}

impl Obligation<'_> {
    pub(super) fn key(&self) -> (Strength, &str, Vec<&Value>) {
        (
            self.strength,
            &self.action,
            self.arguments
                .iter()
                .map(|argument| &argument.value)
                .collect(),
        )
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct AssumptionGroup<'a> {
    pub declaring_scenario: Cow<'a, str>,
    pub label: Option<Cow<'a, str>>,
    pub strength: Strength,
    pub span: Span,
    /// Repeated indices preserve multiple groundings from one directive.
    pub obligation_indices: Cow<'a, [usize]>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Assumptions<'a> {
    pub instance: Cow<'a, Instance>,
    pub work: WorkUnits,
    pub obligations: Vec<Obligation<'a>>,
    pub groups: Vec<AssumptionGroup<'a>>,
}

pub(super) fn coherent(assumptions: Option<&Assumptions<'_>>, stage: &Stage) -> bool {
    let Some(assumptions) = assumptions else {
        return stage.work.is_none()
            && matches!(
                stage.status,
                StageStatus::Unstarted
                    | StageStatus::Cutoff
                    | StageStatus::Error
                    | StageStatus::NotApplicable
            );
    };
    if stage.status != StageStatus::Complete || stage.work != Some(assumptions.work) {
        return false;
    }
    assumptions.has_consistent_grounding()
}

impl Assumptions<'_> {
    /// Check references, strengths and distinct obligations. This cannot
    /// establish correspondence to the model or its transition graph.
    pub fn has_consistent_grounding(&self) -> bool {
        let mut identities = BTreeSet::new();
        if self
            .obligations
            .iter()
            .any(|rule| !identities.insert(rule.key()))
        {
            return false;
        }
        let mut grounded = vec![false; self.obligations.len()];
        for group in &self.groups {
            if group.span.start.0 >= group.span.end.0 {
                return false;
            }
            for &index in group.obligation_indices.iter() {
                let Some(obligation) = self.obligations.get(index) else {
                    return false;
                };
                if obligation.strength != group.strength {
                    return false;
                }
                grounded[index] = true;
            }
        }
        grounded.into_iter().all(|present| present)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contrast::v1::StageName;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn every_obligation_has_an_origin_with_matching_strength(
            groundings in prop::collection::vec((any::<bool>(), 1usize..4), 0..12),
        ) {
            let mut weak = Vec::new();
            let mut strong = Vec::new();
            let obligations = groundings.iter().enumerate().map(|(index, (is_strong, repeats))| {
                let (strength, group) = if *is_strong {
                    (Strength::Strong, &mut strong)
                } else {
                    (Strength::Weak, &mut weak)
                };
                group.extend(std::iter::repeat_n(index, *repeats));
                Obligation {
                    strength,
                    action: format!("action{index}").into(),
                    arguments: Cow::Borrowed(&[]),
                }
            }).collect();
            let mut assumptions = Assumptions {
                instance: Cow::Owned(Instance { scope: Default::default(), bindings: Vec::new() }),
                work: WorkUnits(17),
                obligations,
                groups: [(Strength::Weak, weak), (Strength::Strong, strong)]
                    .into_iter()
                    .enumerate()
                    .map(|(index, (strength, obligation_indices))| AssumptionGroup {
                        declaring_scenario: "S".into(),
                        label: None,
                        strength,
                        span: Span { start: WorkUnits(index as u64), end: WorkUnits(index as u64 + 1) },
                        obligation_indices: Cow::Owned(obligation_indices),
                    })
                    .collect(),
            };
            let stage = Stage {
                name: StageName::BaselineAssumptions,
                status: StageStatus::Complete,
                work: Some(assumptions.work),
            };
            prop_assert!(coherent(Some(&assumptions), &stage));
            assumptions.groups[0].obligation_indices.to_mut().push(groundings.len());
            prop_assert!(!coherent(Some(&assumptions), &stage));
        }
    }
}
