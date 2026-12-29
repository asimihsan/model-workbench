//! Replace valuation enumeration only after certifying a complete candidate family.
pub(super) mod total;

use super::{Action, Bound, State, Step};
use crate::expression::Context;
use crate::{Diagnostic, Expr, Meter, Read, Sort, Value};
use total::Analysis;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExecutionMode {
    #[default]
    Auto,
    Enumerate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitializationFallback {
    RequestedEnumeration,
    UnprovenTotality,
    UncertifiedDefinitions,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExecutionInfo {
    pub mode: ExecutionMode,
    pub direct_initialization: bool,
    pub direct_actions: u32,
    pub initialization_fallback: Option<InitializationFallback>,
}

#[derive(Debug)]
pub(super) struct Candidate(Vec<Expr>);

#[derive(Debug)]
pub(super) enum Candidates {
    Unique(Candidate),
    Choices(Vec<InitialField>),
}

#[derive(Debug)]
pub(super) enum InitialField {
    Fixed(Expr),
    Choice(Expr),
}

#[derive(Debug)]
pub(super) struct Plans {
    mode: ExecutionMode,
    initial: Result<Candidates, InitializationFallback>,
    actions: Vec<Option<Candidate>>,
    work: u64,
}

impl Plans {
    pub fn compile(
        constants: &[Sort],
        variables: &[Sort],
        init: &Expr,
        actions: &[Action],
    ) -> Self {
        let meter = Meter::new(Some(65_536));
        let mut analysis = Analysis::new(&meter);
        let mut cx = Context {
            constants,
            current: crate::expression::Current::Slice(variables),
            next: variables,
            bindings: vec![],
            scope: Default::default(),
            meter: None,
            typing: None,
            runtime: Default::default(),
            storage: None,
        };
        let initial = candidate(init, variables, true, &mut cx, &mut analysis);
        analysis.begin_action_analysis();
        let actions = actions
            .iter()
            .map(|action| {
                cx.bindings.clone_from(&action.parameters);
                match &action.step {
                    Step::Relation(predicate) => {
                        match candidate(predicate, variables, false, &mut cx, &mut analysis) {
                            Ok(Candidates::Unique(candidate)) => Some(candidate),
                            _ => None,
                        }
                    }
                    Step::Update { .. } => None,
                }
            })
            .collect();
        Self {
            mode: ExecutionMode::Auto,
            initial,
            actions,
            work: analysis.work(),
        }
    }

    pub fn set(&mut self, mode: ExecutionMode) {
        self.mode = mode;
    }
    pub fn info(&self) -> ExecutionInfo {
        let enabled = self.mode == ExecutionMode::Auto;
        ExecutionInfo {
            mode: self.mode,
            direct_initialization: enabled && self.initial.is_ok(),
            initialization_fallback: if enabled {
                self.initial.as_ref().err().copied()
            } else {
                Some(InitializationFallback::RequestedEnumeration)
            },
            direct_actions: if enabled {
                self.actions.iter().filter(|a| a.is_some()).count() as u32
            } else {
                0
            },
        }
    }
    pub fn initial(&self) -> Option<&Candidates> {
        (self.mode == ExecutionMode::Auto)
            .then_some(self.initial.as_ref().ok())
            .flatten()
    }
    pub fn action(&self, id: usize) -> Option<&Candidate> {
        (self.mode == ExecutionMode::Auto)
            .then_some(self.actions[id].as_ref())
            .flatten()
    }
    pub fn charge(&self, meter: &Meter) -> Result<(), Diagnostic> {
        if self.mode == ExecutionMode::Auto {
            for _ in 0..self.work {
                meter.charge()?;
            }
        }
        Ok(())
    }
}

fn parts<'a>(expr: &'a Expr, output: &mut Vec<&'a Expr>) {
    if let Expr::And(children) = expr {
        for child in children {
            parts(child, output);
        }
    } else {
        output.push(expr);
    }
}

fn candidate(
    expr: &Expr,
    variables: &[Sort],
    initial: bool,
    cx: &mut Context<'_, Sort>,
    analysis: &mut Analysis<'_>,
) -> Result<Candidates, InitializationFallback> {
    use InitializationFallback::{UncertifiedDefinitions, UnprovenTotality};

    // Speculative evaluation can observe a skipped branch or omit an
    // observation made on a rejected valuation. Preserve predicate order.
    if analysis.prove(expr, cx).ok_or(UnprovenTotality)?.observed {
        return Err(UncertifiedDefinitions);
    }
    let mut conjuncts = Vec::new();
    parts(expr, &mut conjuncts);
    let mut writes: Vec<Option<Expr>> = vec![None; variables.len()];
    for &part in &conjuncts {
        if let Some((index, rhs)) = definition(part, initial) {
            let reads = analysis.prove(rhs, cx).ok_or(UnprovenTotality)?;
            if reads.next {
                return Err(UncertifiedDefinitions);
            }
            // A relation between initial fields constrains a candidate. It cannot
            // supply an independent value for either field.
            if initial && reads.current {
                continue;
            }
            let slot = writes.get_mut(index).ok_or(UncertifiedDefinitions)?;
            if slot.replace(rhs.clone()).is_some() {
                return Err(UncertifiedDefinitions);
            }
        } else if initial {
            if let Expr::All(keys, body) = part {
                collect_map_writes(keys, body, variables, cx, analysis, &mut writes)
                    .ok_or(UncertifiedDefinitions)?;
            } else if let Expr::Read(Read::Current(index)) = part {
                let slot = writes.get_mut(*index).ok_or(UncertifiedDefinitions)?;
                if slot
                    .replace(Expr::Literal(Sort::Bool, Value::Bool(true)))
                    .is_some()
                {
                    return Err(UncertifiedDefinitions);
                }
            } else if let Expr::Not(value) = part
                && let Expr::Read(Read::Current(index)) = value.as_ref()
            {
                let slot = writes.get_mut(*index).ok_or(UncertifiedDefinitions)?;
                if slot
                    .replace(Expr::Literal(Sort::Bool, Value::Bool(false)))
                    .is_some()
                {
                    return Err(UncertifiedDefinitions);
                }
            }
        }
    }
    if !initial || writes.iter().all(Option::is_some) {
        return writes
            .into_iter()
            .collect::<Option<_>>()
            .map(Candidate)
            .map(Candidates::Unique)
            .ok_or(UncertifiedDefinitions);
    }

    let mut fields: Vec<_> = writes
        .into_iter()
        .map(|write| write.map(InitialField::Fixed))
        .collect();
    let mut missing = fields.iter().filter(|field| field.is_none()).count();
    for part in conjuncts {
        if let Expr::Contains(set, member) = part
            && let Expr::Read(Read::Current(index)) = member.as_ref()
            && fields[*index].is_none()
            && matches!(
                set.as_ref(),
                Expr::MakeSet(Sort::Bool | Sort::Atom { .. }, _)
            )
        {
            let reads = analysis.prove(set, cx).ok_or(UnprovenTotality)?;
            if !reads.current && !reads.next {
                fields[*index] = Some(InitialField::Choice(set.as_ref().clone()));
                missing -= 1;
                if missing == 0 {
                    break;
                }
            }
        }
    }
    fields
        .into_iter()
        .collect::<Option<_>>()
        .map(Candidates::Choices)
        .ok_or(UncertifiedDefinitions)
}

fn definition(expr: &Expr, initial: bool) -> Option<(usize, &Expr)> {
    let Expr::Eq(left, right) = expr else {
        return None;
    };
    let target = |expr: &Expr| match (expr, initial) {
        (Expr::Read(Read::Current(i)), true) | (Expr::Read(Read::Next(i)), false) => Some(*i),
        _ => None,
    };
    target(left)
        .map(|i| (i, right.as_ref()))
        .or_else(|| target(right).map(|i| (i, left.as_ref())))
}

// A universal conjunction still specifies every key of each selected map.
// The original initializer remains the final check for residual constraints.
fn collect_map_writes(
    keys: &Sort,
    expression: &Expr,
    variables: &[Sort],
    cx: &mut Context<'_, Sort>,
    analysis: &mut Analysis<'_>,
    writes: &mut [Option<Expr>],
) -> Option<()> {
    if let Expr::And(children) = expression {
        for child in children {
            collect_map_writes(keys, child, variables, cx, analysis, writes)?;
        }
    } else if let Some((index, rhs)) = map_definition(keys, expression, variables, cx, analysis) {
        let slot = writes.get_mut(index)?;
        if slot.replace(rhs).is_some() {
            return None;
        }
    }
    Some(())
}

fn map_definition(
    keys: &Sort,
    body: &Expr,
    variables: &[Sort],
    cx: &mut Context<'_, Sort>,
    analysis: &mut Analysis<'_>,
) -> Option<(usize, Expr)> {
    let Expr::Eq(left, right) = body else {
        return None;
    };
    let target = |expr: &Expr| {
        let Expr::Get(map, key) = expr else {
            return None;
        };
        let (Expr::Read(Read::Current(index)), Expr::Read(Read::Binding(0))) =
            (map.as_ref(), key.as_ref())
        else {
            return None;
        };
        let Sort::Map(expected, _) = variables.get(*index)? else {
            return None;
        };
        (expected.as_ref() == keys).then_some(*index)
    };
    let (index, rhs) = target(left)
        .map(|i| (i, right.as_ref()))
        .or_else(|| target(right).map(|i| (i, left.as_ref())))?;
    cx.bindings.push(keys.clone());
    let reads = analysis.prove(rhs, cx);
    cx.bindings.pop();
    let reads = reads?;
    if reads.current || reads.next {
        return None;
    }
    Some((index, Expr::Tabulate(keys.clone(), Box::new(rhs.clone()))))
}

impl Candidate {
    pub fn evaluate(
        &self,
        bound: &Bound<'_>,
        current: &[Value],
        bindings: &[Value],
        binding_sorts: &[Sort],
        meter: &Meter,
    ) -> Result<State, Diagnostic> {
        meter.charge()?;
        let mut cx = bound
            .context(current, &[], bindings, Some(meter))
            .with_binding_sorts(binding_sorts);
        self.0.iter().map(|rhs| rhs.eval(&mut cx)).collect()
    }
}
