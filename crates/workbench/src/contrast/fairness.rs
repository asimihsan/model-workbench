use std::collections::BTreeSet;

use model_workbench_core as core;

use super::inconsistent;
use crate::{Diagnostic, FairnessAssumptions, FairnessObligation, elaborate::Selection, report};

/// Indices into the baseline and alternative inspections' distinct obligations.
/// Changes use typed action arguments and strength, independent of source labels.
#[derive(Debug, PartialEq, Eq)]
pub struct ContrastFairnessChanges {
    pub added: Vec<usize>,
    pub removed: Vec<usize>,
}

pub(super) fn changes(a: &FairnessAssumptions, b: &FairnessAssumptions) -> ContrastFairnessChanges {
    ContrastFairnessChanges {
        added: difference(b, a),
        removed: difference(a, b),
    }
}

fn difference(from: &FairnessAssumptions, against: &FairnessAssumptions) -> Vec<usize> {
    fn key(rule: &FairnessObligation) -> (core::FairnessKind, &str, Vec<&crate::Value>) {
        (
            rule.kind,
            &rule.action,
            rule.arguments.iter().map(|arg| &arg.value).collect(),
        )
    }
    let other: BTreeSet<_> = against.obligations.iter().map(key).collect();
    from.obligations
        .iter()
        .enumerate()
        .filter_map(|(index, rule)| (!other.contains(&key(rule))).then_some(index))
        .collect()
}

/// One source group and its number of raw occurrences of this obligation.
/// Look up the declaration, label and span in the alternative's inspection.
#[derive(Debug, PartialEq, Eq)]
pub struct ContrastRuleOrigin {
    pub group: usize,
    pub occurrences: usize,
}

/// A distinct obligation and its corresponding assessed evidence.
#[derive(Debug, PartialEq, Eq)]
pub struct ContrastRuleEvidence {
    /// Index in the alternative's distinct obligation list.
    pub obligation: usize,
    /// Index in the lasso's raw assessed rows.
    pub first_raw: usize,
    pub origins: Vec<ContrastRuleOrigin>,
}

pub(super) fn join(
    selected: &Selection,
    inspection: &FairnessAssumptions,
    assessment: &core::LassoAssessment,
) -> Result<Vec<ContrastRuleEvidence>, Diagnostic> {
    let mut entries: Vec<ContrastRuleEvidence> = Vec::with_capacity(inspection.obligations.len());
    let mut raw = assessment.rules.iter().enumerate();
    for (group_index, group) in inspection.groups.iter().enumerate() {
        for &index in &group.obligation_indices {
            let Some((ordinal, row)) = raw.next() else {
                return Err(inconsistent(
                    "alternative grounding count differs from inspection",
                ));
            };
            let identity_matches = inspection
                .obligations
                .get(index)
                .zip(selected.actions.get(row.action))
                .is_some_and(|(obligation, action)| {
                    obligation.kind == group.kind
                        && obligation.kind == row.kind
                        && obligation.action == action.name
                        && row.arguments.len() == action.parameters.len()
                        && obligation.arguments
                            == report::bindings(
                                &selected.atoms,
                                &action.parameters,
                                row.arguments.clone(),
                            )
                });
            if !identity_matches {
                return Err(inconsistent(
                    "alternative grounding order differs from inspection",
                ));
            }
            let origin = ContrastRuleOrigin {
                group: group_index,
                occurrences: 1,
            };
            if index == entries.len() {
                entries.push(ContrastRuleEvidence {
                    obligation: index,
                    first_raw: ordinal,
                    origins: vec![origin],
                });
            } else {
                let Some(entry) = entries.get_mut(index) else {
                    return Err(inconsistent(
                        "alternative obligation order differs from inspection",
                    ));
                };
                if !same_evidence(&assessment.rules[entry.first_raw], row) {
                    return Err(inconsistent("duplicate alternative obligations disagree"));
                }
                if let Some(previous) = entry.origins.last_mut()
                    && previous.group == group_index
                {
                    previous.occurrences += 1;
                } else {
                    entry.origins.push(origin);
                }
            }
        }
    }
    if raw.next().is_some() || entries.len() != inspection.obligations.len() {
        return Err(inconsistent(
            "alternative grounding count differs from inspection",
        ));
    }
    Ok(entries)
}

fn same_evidence(a: &core::AssessedFairnessRule, b: &core::AssessedFairnessRule) -> bool {
    a.enabled_count == b.enabled_count
        && a.satisfied_count == b.satisfied_count
        && a.first_enabled == b.first_enabled
        && a.first_disabled == b.first_disabled
        && a.first_satisfied == b.first_satisfied
        && a.rejects == b.rejects
        && a.positions.iter().zip(&b.positions).all(|(a, b)| a == b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ContrastAssessment, assess_fairness_contrast, elaborate::Elaboration, prepare};

    #[test]
    fn duplicate_rows_may_omit_samples_but_must_agree_on_exact_evidence() {
        let document = prepare(
            r"
model Delivery {
  var done: Bool
  init { not done }
  action send() when not done { done := true }
  temporal Progress = always(true implies eventually(done))
  scenario A {}
  scenario B extends A {
    assume First: weak_fair(send())
    assume Second: weak_fair(send())
  }
  check Progress in A
  check Progress in B
}
",
        )
        .unwrap();
        let mut report = assess_fairness_contrast(&document, "Progress", "A", "B", None).unwrap();
        let Some(ContrastAssessment::Lasso(mut assessment)) = report.assessment.take() else {
            panic!("expected lasso assessment");
        };
        let selected = Elaboration::read(document.tree.root())
            .unwrap()
            .select("B", "Progress", Default::default())
            .unwrap();
        let inspection = report.alternative.assumptions.as_ref().unwrap();
        assessment.rules[1].positions.clear();
        assert_eq!(join(&selected, inspection, &assessment).unwrap().len(), 1);
        assessment.rules[1].enabled_count = 0;
        let error = join(&selected, inspection, &assessment).unwrap_err();
        assert!(
            error
                .message
                .contains("duplicate alternative obligations disagree")
        );
    }
}
