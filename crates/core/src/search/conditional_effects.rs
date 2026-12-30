use std::collections::BTreeMap;

use super::{CheckedTemplate, Step};
use crate::{Expr, Read, Sort, Value};

/// Boolean writes sharing a supported typed condition in one action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConditionalEffectGroup {
    pub action: usize,
    pub targets: Vec<usize>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Condition<'a> {
    Literal(&'a Value),
    Constant(usize),
    Current(usize),
    Binding(usize),
    Equal(Box<Self>, Box<Self>),
    Not(Box<Self>),
    And(Vec<Self>),
    Or(Vec<Self>),
}

impl<'a> Condition<'a> {
    fn read(expression: &'a Expr, depth: usize, remaining: &mut usize) -> Option<Self> {
        if depth == 0 {
            return None;
        }
        *remaining = remaining.checked_sub(1)?;
        let mut child = |expression: &'a Expr| Self::read(expression, depth - 1, remaining);
        Some(match expression {
            Expr::Literal(Sort::Bool | Sort::Nat | Sort::Atom { .. }, value) => {
                Self::Literal(value)
            }
            Expr::Read(Read::Constant(slot)) => Self::Constant(*slot),
            Expr::Read(Read::Current(slot)) => Self::Current(*slot),
            Expr::Read(Read::Binding(slot)) => Self::Binding(*slot),
            Expr::Eq(left, right) => Self::Equal(Box::new(child(left)?), Box::new(child(right)?)),
            Expr::Not(inner) => Self::Not(Box::new(child(inner)?)),
            Expr::And(items) => Self::And(items.iter().map(child).collect::<Option<_>>()?),
            Expr::Or(items) => Self::Or(items.iter().map(child).collect::<Option<_>>()?),
            _ => return None,
        })
    }
}

impl CheckedTemplate {
    /// Find conditional Boolean writes with an exact current-value fallback.
    ///
    /// Only groups with two or more targets are returned. Conditions must
    /// match structurally in the same typed frame, in evaluation order.
    /// Other conditions and relation actions are outside this analysis.
    pub fn conditional_effect_groups(&self) -> Vec<ConditionalEffectGroup> {
        let mut groups = Vec::new();
        for (action, declaration) in self.actions.iter().enumerate() {
            let Step::Update { writes, .. } = &declaration.step else {
                continue;
            };
            let mut matching = BTreeMap::<_, Vec<_>>::new();
            for (target, expression) in writes {
                let Expr::If(condition, _, fallback) = expression else {
                    continue;
                };
                if self.variables[*target] != Sort::Bool
                    || !matches!(fallback.as_ref(), Expr::Read(Read::Current(slot)) if slot == target)
                {
                    continue;
                }
                if let Some(condition) = Condition::read(condition, 32, &mut 256) {
                    matching.entry(condition).or_default().push(*target);
                }
            }
            let groups_start = groups.len();
            groups.extend(matching.into_values().filter_map(|mut targets| {
                targets.sort_unstable();
                (targets.len() > 1).then_some(ConditionalEffectGroup { action, targets })
            }));
            groups[groups_start..].sort_unstable_by(|left, right| left.targets.cmp(&right.targets));
        }
        groups
    }
}
