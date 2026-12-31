//! Observations on the repeating part of a strictly replayed execution.
//! Decoding checks accounting and fairness consistency. Only replay can
//! establish the actual enabled actions and state pairs for the model.
use crate::{Binding, contrast::v1::Strength};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Explanation {
    #[serde(rename = "replay_fairness_v1")]
    Loop {
        loop_start: usize,
        loop_positions: usize,
        grounded_rules: usize,
        rules: Vec<Rule>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub action: String,
    pub arguments: Vec<Binding>,
    pub strength: Strength,
    pub enabled_count: usize,
    pub satisfied_count: usize,
    /// Prefix in loop order. A satisfying pair need not bear this action's name.
    pub positions: Vec<Position>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Position {
    Disabled,
    Enabled,
    Satisfied,
}

impl Rule {
    fn consistent(&self, count: usize) -> bool {
        if self.action.is_empty()
            || self.positions.len() != count.min(128)
            || self.enabled_count > count
            || self.satisfied_count > self.enabled_count
        {
            return false;
        }
        let shown = |kind| self.positions.iter().filter(|&&p| p == kind).count();
        // Each omitted position can contribute to only one category.
        shown(Position::Disabled) <= count - self.enabled_count
            && shown(Position::Satisfied) <= self.satisfied_count
            && shown(Position::Enabled) <= self.enabled_count - self.satisfied_count
            && (self.satisfied_count > 0
                || match self.strength {
                    Strength::Weak => self.enabled_count < count,
                    Strength::Strong => self.enabled_count == 0,
                })
    }
}

impl Explanation {
    /// Require a named, canonical report for the exact loop in this witness.
    pub fn from_report(report: &serde_json::Value) -> Option<Self> {
        let start = report["lasso"]["loop_start"].as_u64()?;
        let steps = report["witness"]["steps"].as_array()?.len();
        let raw = report.get("fairness")?;
        let result = Self::deserialize(raw).ok()?;
        let Self::Loop {
            loop_start,
            loop_positions,
            grounded_rules,
            rules,
        } = &result;
        (u64::try_from(*loop_start).ok()? == start
            && *loop_positions > 0
            && loop_start.checked_add(*loop_positions) == Some(steps)
            && rules.len() == (*grounded_rules).min(32)
            && rules.iter().all(|rule| rule.consistent(*loop_positions))
            && &serde_json::to_value(&result).ok()? == raw)
            .then_some(result)
    }
}
