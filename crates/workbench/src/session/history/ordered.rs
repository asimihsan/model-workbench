//! Match an ordered chain of grounded actions in one verified execution.

use model_workbench_core::Sort;

use crate::{Atom, Diagnostic, DiagnosticKind, Step, Value, elaborate::SelectedQuery};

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

impl Match {
    fn observe(
        mut self,
        stages: &[HistoryStage],
        positions: &[usize],
        identity: &Atom,
        step: &Step,
        number: usize,
    ) -> Self {
        if let Some(stage) = stages.get(self.next)
            && stage.action == step.action
            && matches!(&step.arguments[positions[self.next]].value, Value::Atom(value) if value == identity)
        {
            self.steps[self.next] = number;
            self.next += 1;
        }
        self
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
        let positions = self.history_positions(pattern)?;
        let mut number = 0;
        let result = self.observe_history(
            prefix,
            model_work_limit,
            observation_step_limit,
            |_| Match::default(),
            |history, _, step| {
                number += 1;
                HistoryUpdate {
                    history: history.observe(
                        &pattern.stages,
                        &positions,
                        &pattern.identity,
                        step,
                        number,
                    ),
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

    fn history_positions(&self, pattern: &ActionHistoryPattern) -> Result<Vec<usize>, Diagnostic> {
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
        pattern.stages.iter().map(|stage| {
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
            Ok(position)
        }).collect()
    }
}

fn input(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}
