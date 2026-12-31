//! Observations on the repeating part of a strictly replayed execution.
//! Decoding checks accounting and fairness consistency. Only replay can
//! establish the actual enabled actions and state pairs for the model.
use crate::{Binding, WorkUnits, contrast::v1::Strength};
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
        let steps = report["witness"]["steps"].as_array()?;
        let work = WorkUnits::deserialize(&report["work"]).ok()?.0;
        let raw = report.get("fairness")?;
        let result = Self::deserialize(raw).ok()?;
        let Self::Loop {
            loop_start,
            loop_positions,
            grounded_rules,
            rules,
        } = &result;
        if u64::try_from(*loop_start).ok()? != start
            || *loop_positions == 0
            || loop_start.checked_add(*loop_positions)? != steps.len()
            || rules.len() != (*grounded_rules).min(32)
            || (*grounded_rules as u64).checked_mul(*loop_positions as u64)? > work
            || !rules.iter().all(|rule| rule.consistent(*loop_positions))
            || &serde_json::to_value(&result).ok()? != raw
        {
            return None;
        }
        let entry = if *loop_start == 0 {
            &report["witness"]["initial"]
        } else {
            &steps[loop_start - 1]["destination"]
        };
        if !entry.is_array() || steps.last()?["destination"] != *entry {
            return None;
        }
        // Retain only references into the sampled prefix, never another graph.
        let mut known = std::collections::HashMap::new();
        let mut pairs = std::collections::HashMap::new();
        let mut source = entry;
        let mut changing_tail = 0;
        for (offset, step) in steps[*loop_start..].iter().enumerate() {
            let destination = &step["destination"];
            let changing = source != destination;
            if !destination.is_array() || (changing && step["action"] == crate::STUTTER_ACTION) {
                return None;
            }
            if offset < 128 {
                let prior = known.insert(source, offset);
                let pair = pairs.insert((source, destination), offset);
                for (i, rule) in rules.iter().enumerate() {
                    let status = rule.positions[offset];
                    if prior.is_some_and(|i| {
                        (rule.positions[i] == Position::Disabled) != (status == Position::Disabled)
                    }) || pair.is_some_and(|i| rule.positions[i] != status)
                        || (!changing && status == Position::Satisfied)
                        || (changing
                            && step["action"] == rule.action
                            && status != Position::Satisfied
                            && step["arguments"] == raw["rules"][i]["arguments"])
                    {
                        return None;
                    }
                }
            } else {
                changing_tail += usize::from(changing);
            }
            source = destination;
        }
        for rule in rules {
            let shown = rule
                .positions
                .iter()
                .filter(|&&p| p == Position::Satisfied)
                .count();
            if rule.satisfied_count - shown > changing_tail {
                return None;
            }
        }
        Some(result)
    }
}

/// Absolute zero-based sources. The corresponding step number is source + 1.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DisablingRow {
    pub count: usize,
    pub sources: Vec<usize>,
}

/// One row per shown fairness rule in the original grounding order.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum Disabling {
    #[serde(rename = "replay_disabling_v1")]
    Loop { rules: Vec<DisablingRow> },
}

impl DisablingRow {
    // A loop's enabled bit falls from one to zero exactly at a disabling
    // source. Between consecutive falls it can rise at most once. Compute
    // the range of enabled totals without expanding the unobserved suffix.
    fn compatible_tail(
        &self,
        rule: &Rule,
        start: usize,
        end: usize,
        changing: impl Fn(usize) -> bool,
    ) -> bool {
        let enabled = |p: &Position| usize::from(*p != Position::Disabled);
        let Some((last, prefix)) = rule.positions.split_last() else {
            return false;
        };
        let mut cursor = start + prefix.len();
        let mut first = enabled(last);
        let mut low: usize = prefix.iter().map(enabled).sum();
        let mut high = low;
        for &source in self.sources.iter().filter(|&&i| i >= start + prefix.len()) {
            // This segment ends enabled. If it starts enabled, every bit
            // must be one. Otherwise it has a nonempty run of each bit.
            let length = source + 1 - cursor;
            if first == 0 && !(cursor..source).any(&changing) {
                return false;
            }
            low += if first == 1 { length } else { 1 };
            high += length - (1 - first);
            cursor = source + 1;
            first = 0;
        }

        // Include a copy of the loop entry as the final endpoint. Each
        // unlisted fall needs a run of ones followed by a run of zeros.
        let last = enabled(&rule.positions[0]);
        let length = end + 1 - cursor;
        let remaining = self.count - self.sources.len();
        let ones = remaining + last;
        let zeros = remaining + 1 - first;
        if ones + zeros > length || ones + zeros == 0 {
            return false;
        }
        // Each switch between enabled and disabled needs a changing
        // witness pair. Stuttering cannot create a missing opportunity.
        let switches = ones + zeros - 1;
        if (cursor..end)
            .filter(|&i| changing(i))
            .take(switches)
            .count()
            < switches
        {
            return false;
        }
        low += if zeros == 0 { length } else { ones };
        high += if ones == 0 { 0 } else { length - zeros };
        (low..=high).contains(&(rule.enabled_count + last))
    }
}

impl Disabling {
    /// Check all observable transitions, including the closing pair. Beyond
    /// the position sample, only replay can certify the remaining sources.
    pub fn from_report(report: &serde_json::Value, explanation: &Explanation) -> Option<Self> {
        let raw = report.get("disabling_edges")?;
        let result = Self::deserialize(raw).ok()?;
        let Self::Loop { rules: rows } = &result;
        let Explanation::Loop {
            loop_start,
            loop_positions,
            rules,
            ..
        } = explanation;
        let steps = report["witness"]["steps"].as_array()?;
        if rows.len() != rules.len()
            || *loop_positions == 0
            || loop_start.checked_add(*loop_positions)? != steps.len()
            || serde_json::to_value(&result).ok()? != *raw
        {
            return None;
        }
        let changing = |source: usize| {
            let before = if source == 0 {
                &report["witness"]["initial"]
            } else {
                &steps[source - 1]["destination"]
            };
            *before != steps[source]["destination"]
        };
        for (row, rule) in rows.iter().zip(rules) {
            let disabled = loop_positions.checked_sub(rule.enabled_count)?;
            if !rule.consistent(*loop_positions)
                || row.count > disabled.min(rule.enabled_count)
                || (row.count == 0 && disabled != 0 && rule.enabled_count != 0)
                || row.sources.len() != row.count.min(128)
                || row
                    .sources
                    .windows(2)
                    .any(|p| p[1] <= p[0].saturating_add(1))
                || (row.sources.first() == Some(loop_start)
                    && row.sources.last() == Some(&(steps.len() - 1)))
            {
                return None;
            }
            let position = |offset: usize| rule.positions.get(offset).copied();
            for &source in &row.sources {
                let offset = source.checked_sub(*loop_start)?;
                if source >= steps.len()
                    || position(offset) == Some(Position::Disabled)
                    || position((offset + 1) % loop_positions)
                        .is_some_and(|p| p != Position::Disabled)
                {
                    return None;
                }
                if !changing(source) {
                    return None;
                }
            }
            if !row.compatible_tail(rule, *loop_start, steps.len(), changing) {
                return None;
            }
            for (offset, current) in rule.positions.iter().enumerate() {
                if *current != Position::Disabled
                    && position((offset + 1) % loop_positions) == Some(Position::Disabled)
                    && row.sources.binary_search(&(loop_start + offset)).is_err()
                {
                    return None;
                }
            }
        }
        Some(result)
    }
}
