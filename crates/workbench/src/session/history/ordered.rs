//! Match an ordered chain of grounded actions in one verified execution.

use model_workbench_core::Sort;

use crate::{
    Atom, Diagnostic, DiagnosticKind, State, Step, Value, elaborate::SelectedQuery, state_field,
};

use super::{HistoryStatus, HistoryUpdate, SessionError, SessionInstance, SessionPrefix};

/// Maximum number of events in an ordered history pattern.
pub const ACTION_HISTORY_STAGE_LIMIT: usize = 16;

/// One action and the parameter identifying the event it acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryStage {
    pub action: String,
    pub identity_parameter: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionHistoryPattern {
    pub identity: Atom,
    pub stages: Vec<HistoryStage>,
}

/// How the selected identity's membership changes across a matched transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MembershipDirection {
    Added,
    Removed,
}

/// Require an observed change in a set of the pattern's identity sort.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryMembershipChange {
    /// One-based stage of the pattern, independent of transition positions.
    pub stage: usize,
    pub variable: String,
    pub direction: MembershipDirection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionHistoryFinding {
    /// One-based transition positions of the earliest complete match.
    Matched { steps: Vec<usize> },
    /// The complete supplied prefix has no match.
    AbsentInPrefix,
    /// The observation allowance ended before the pattern was matched.
    ObservationLimit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionHistoryReport {
    pub finding: ActionHistoryFinding,
    pub model_work: u64,
    pub observed_steps: usize,
    pub prefix_steps: usize,
}

#[derive(Clone, Copy, Default)]
struct Match {
    next: usize,
    steps: [usize; ACTION_HISTORY_STAGE_LIMIT],
}

struct CheckedStage<'a> {
    selector: &'a HistoryStage,
    position: usize,
    change: Option<&'a HistoryMembershipChange>,
}

impl Match {
    fn observe(
        mut self,
        stages: &[CheckedStage<'_>],
        identity: &Atom,
        source: &State,
        step: &Step,
        number: usize,
    ) -> Self {
        if let Some(stage) = stages.get(self.next)
            && stage.selector.action == step.action
            && matches!(&step.arguments[stage.position].value, Value::Atom(value) if value == identity)
            && stage
                .change
                .is_none_or(|change| change.matches(identity, source, &step.destination))
        {
            self.steps[self.next] = number;
            self.next += 1;
        }
        self
    }
}

impl HistoryMembershipChange {
    fn matches(&self, identity: &Atom, source: &State, destination: &State) -> bool {
        let contains = |state: &State| {
            let Some(Value::Set(values)) = state_field(state, &self.variable) else {
                unreachable!("verified state contains the checked set variable");
            };
            values
                .iter()
                .any(|value| matches!(value, Value::Atom(atom) if atom == identity))
        };
        let after = self.direction == MembershipDirection::Added;
        contains(source) != after && contains(destination) == after
    }
}

impl SessionInstance<'_> {
    /// Verify the entire supplied execution, then find an ordered subsequence.
    ///
    /// Each stage must use the same scoped atom at the specified parameter.
    /// Other parameters and intervening transitions may vary. A named self-loop
    /// is a transition and can satisfy one stage. One transition cannot satisfy
    /// two stages. The earliest matching positions need not be adjacent.
    ///
    /// Absence is scoped to this supplied execution. It does not establish
    /// unreachability, and the pattern does not infer a causal relation between
    /// actions beyond their occurrence and ordering in the model.
    pub fn match_action_history(
        &self,
        prefix: &SessionPrefix,
        pattern: &ActionHistoryPattern,
        model_work_limit: u64,
        observation_step_limit: usize,
    ) -> Result<ActionHistoryReport, SessionError> {
        self.match_action_history_with_membership(
            prefix,
            pattern,
            &[],
            model_work_limit,
            observation_step_limit,
        )
    }

    /// Match an ordered history and require a set membership change at selected stages.
    ///
    /// Each listed stage must change membership of the pattern's scoped identity
    /// on that transition. For example, a replay that leaves an already-visible
    /// event visible does not satisfy an `Added` requirement. The complete
    /// prefix must replay even when the earliest match is near its start.
    pub fn match_action_history_with_membership(
        &self,
        prefix: &SessionPrefix,
        pattern: &ActionHistoryPattern,
        changes: &[HistoryMembershipChange],
        model_work_limit: u64,
        observation_step_limit: usize,
    ) -> Result<ActionHistoryReport, SessionError> {
        let stages = self.history_stages(pattern, changes)?;
        let mut number = 0;
        let result = self.observe_history(
            prefix,
            model_work_limit,
            observation_step_limit,
            |_| Match::default(),
            |history, source, step| {
                number += 1;
                HistoryUpdate {
                    history: history.observe(&stages, &pattern.identity, source, step, number),
                    alarm: false,
                }
            },
        )?;
        let history = result
            .history
            .expect("fixed matching state fits the observer limit");
        let finding = if history.next == pattern.stages.len() {
            ActionHistoryFinding::Matched {
                steps: history.steps[..history.next].to_vec(),
            }
        } else if result.status == HistoryStatus::Complete {
            ActionHistoryFinding::AbsentInPrefix
        } else {
            ActionHistoryFinding::ObservationLimit
        };
        Ok(ActionHistoryReport {
            finding,
            model_work: result.model_work,
            observed_steps: result.observed_steps,
            prefix_steps: prefix.steps.len(),
        })
    }

    fn history_stages<'a>(
        &self,
        pattern: &'a ActionHistoryPattern,
        changes: &'a [HistoryMembershipChange],
    ) -> Result<Vec<CheckedStage<'a>>, Diagnostic> {
        if pattern.stages.is_empty() || pattern.stages.len() > ACTION_HISTORY_STAGE_LIMIT {
            return Err(input(format!(
                "action history requires 1 to {ACTION_HISTORY_STAGE_LIMIT} stages"
            )));
        }
        let selected = &self.model.selected;
        if !selected
            .atoms
            .get(&pattern.identity.sort)
            .is_some_and(|atoms| atoms.contains(&pattern.identity.name))
        {
            return Err(input(
                "action history identity is outside the selected scope",
            ));
        }
        let SelectedQuery::Behavior { model, .. } = &selected.plan else {
            unreachable!("session preparation selects only behavioral queries");
        };
        let mut by_stage = [None; ACTION_HISTORY_STAGE_LIMIT];
        if changes.len() > pattern.stages.len() {
            return Err(input(
                "action history permits one membership change per stage",
            ));
        }
        for change in changes {
            let Some(index) = change
                .stage
                .checked_sub(1)
                .filter(|&index| index < pattern.stages.len())
            else {
                return Err(input(
                    "membership change refers to an unknown history stage",
                ));
            };
            if by_stage[index].replace(change).is_some() {
                return Err(input(
                    "action history permits one membership change per stage",
                ));
            }
            let position = selected
                .variables
                .iter()
                .position(|name| name == &change.variable)
                .ok_or_else(|| input(format!("unknown history set {}", change.variable)))?;
            if !matches!(&model.variable_sorts()[position], Sort::Set(item)
                if matches!(item.as_ref(), Sort::Atom { name, .. } if name.as_ref() == pattern.identity.sort.as_str()))
            {
                return Err(input(format!(
                    "history variable {} must be a set of {}",
                    change.variable, pattern.identity.sort
                )));
            }
        }
        pattern.stages.iter().zip(by_stage).map(|(stage, change)| {
            let (index, action) = selected.actions.iter().enumerate()
                .find(|(_, action)| action.name == stage.action)
                .ok_or_else(|| input(format!("unknown history action {}", stage.action)))?;
            let position = action.parameters.iter().position(|parameter| parameter == &stage.identity_parameter)
                .ok_or_else(|| input(format!("history action {} has no parameter {}", stage.action, stage.identity_parameter)))?;
            let sorts = model.action_parameter_sorts(index).expect("declared action sorts");
            if !matches!(&sorts[position], Sort::Atom { name, .. } if name.as_ref() == pattern.identity.sort.as_str()) {
                return Err(input(format!(
                    "history action {} parameter {} does not have sort {}",
                    stage.action, stage.identity_parameter, pattern.identity.sort
                )));
            }
            Ok(CheckedStage { selector: stage, position, change })
        }).collect()
    }
}

fn input(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}
