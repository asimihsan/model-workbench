#[cfg(feature = "branch-observation-study")]
mod branch_observation;
#[cfg(feature = "branch-observation-study")]
pub use branch_observation::BranchKind;
#[cfg(feature = "branch-observation-study")]
pub(crate) use branch_observation::{BranchSites, elaborate_invariant_branches};

mod declarations;
pub(crate) use declarations::locations;
mod inspection;
pub(crate) use inspection::{inspect, inspect_influence};
mod rule_sensitivity;

pub(crate) use rule_sensitivity::{parameter_values, rule_query_names};
#[cfg(feature = "behavioral-reduction-study")]
mod discovery;
mod enums;
#[cfg(feature = "behavioral-reduction-study")]
mod ordered_payload;
#[cfg(feature = "behavioral-reduction-study")]
pub(crate) use ordered_payload::{
    with_class_partitions, with_payload_classes, with_payload_transposition, with_trace_classes,
};
mod expressions;
#[cfg(feature = "model-session-study")]
mod session_predicates;
mod temporal;
mod types;

use std::collections::{BTreeMap, BTreeSet};
use std::{rc::Rc, sync::Arc};

use model_workbench_core as core;
use model_workbench_syntax::{Children, Node, SyntaxNode, production};

use crate::{Diagnostic, DiagnosticKind};
use declarations::{Declarations, QueryKind, SelectedScenario};
use expressions::{Lowerer, Phase};
use types::Ty;

pub(crate) struct Selection {
    #[cfg(feature = "behavioral-reduction-study")]
    pub partial_queue_query: bool,
    pub model_name: String,
    pub plan: SelectedQuery,
    pub atoms: BTreeMap<String, Vec<String>>,
    pub variables: Vec<String>,
    pub constants: Vec<(String, Option<core::Value>)>,
    pub actions: Vec<ActionNames>,
    pub expectation: Option<crate::Expectation>,
    pub transition_span: Option<std::ops::Range<usize>>,
}

pub(crate) enum SelectedQuery {
    Structural {
        model: Box<core::CheckedStaticTemplate>,
        predicate: core::Expr,
        universal: bool,
    },
    Behavior {
        model: Box<core::CheckedTemplate>,
        query: core::Query,
    },
    Temporal {
        model: Rc<core::CheckedTemplate>,
        query: core::TemporalQuery,
        response_binders: Vec<String>,
    },
}

pub(crate) struct AssumptionSource<'a> {
    pub scenario: &'a str,
    pub label: Option<&'a str>,
    pub body: Node<'a>,
    pub span: std::ops::Range<usize>,
}

impl AssumptionSource<'_> {
    pub(crate) fn strength_token(&self, scope: &crate::Scope) -> Result<Node<'_>, Diagnostic> {
        temporal::strength_token(self.body, scope)
    }
}

pub(crate) struct ActionNames {
    pub name: String,
    pub parameters: Vec<String>,
    #[cfg(feature = "behavioral-reduction-study")]
    pub is_relational: bool,
}

pub(crate) fn describe(root: Node<'_>) -> Result<crate::ModelDescription, Diagnostic> {
    Declarations::read(root)?.describe(root)
}

pub(crate) fn describe_batch(
    root: Node<'_>,
    fixed: &mut Vec<bool>,
) -> Result<crate::ModelDescription, Diagnostic> {
    Declarations::read(root)?.describe_bindings(root, |bound, _| fixed.push(bound))
}

pub(crate) fn describe_with_variables(
    root: Node<'_>,
    mut groups: Option<&mut Vec<Option<usize>>>,
    choices: Option<&mut model_workbench_protocol::Scope>,
) -> Result<(crate::ModelDescription, Vec<String>), Diagnostic> {
    let declarations = Declarations::read(root)?;
    // Source-level choices for proposing one group per enum. Do not
    // enumerate flattened payloads or infer that any swap is valid.
    if let Some(choices) = choices {
        for (&sort, shape) in &declarations.enums {
            let members: Vec<_> = shape
                .variants
                .iter()
                .filter(|variant| variant.fields.is_empty())
                .map(|variant| variant.name.to_owned())
                .collect();
            if members.len() >= 2 {
                choices.insert(sort.to_owned(), members);
            }
        }
    }
    // Advisory only. Identical inherited scopes and binding expressions
    // suffice for suggesting a comparison. Equivalent spellings may miss
    // this shortcut. The actual comparison always runs typed preflight.
    let mut identities = BTreeMap::new();
    let description = declarations.describe_bindings(root, |fixed, selected| {
        if let Some(rows) = &mut groups {
            rows.push(
                (fixed && matches!(selected.query_kind, QueryKind::Temporal)).then(|| {
                    use sha2::{Digest, Sha256};
                    let bindings: Vec<_> = selected
                        .binds
                        .iter()
                        .map(|(name, value)| (name, value.source_text()))
                        .collect();
                    let key = Sha256::digest(
                        serde_json::to_vec(&(&selected.atoms, bindings))
                            .expect("scope and expression text serialize"),
                    );
                    let next = identities.len();
                    *identities.entry(key).or_insert(next)
                }),
            );
        }
    })?;
    let names = declarations
        .variables
        .iter()
        .map(|(name, _)| word(*name).to_owned())
        .collect();
    Ok((description, names))
}

pub(crate) fn describe_query(
    root: Node<'_>,
    scenario: &str,
    property: &str,
) -> Result<crate::QueryDescription, Diagnostic> {
    Declarations::read(root)?.describe_query(scenario, property)
}

pub(crate) fn ad_hoc_names<'a>(
    root: Node<'a>,
    scenario: &str,
    property: &str,
) -> Result<(&'a str, &'a str), Diagnostic> {
    Declarations::read(root)?.ad_hoc_names(scenario, property)
}

pub(crate) fn ad_hoc_contrast_names<'a>(
    root: Node<'a>,
    baseline: &str,
    alternatives: &[&str],
    property: &str,
) -> Result<Vec<(&'a str, &'a str)>, Diagnostic> {
    let declarations = Declarations::read(root)?;
    let mut seen = std::collections::BTreeSet::new();
    std::iter::once(baseline)
        .chain(alternatives.iter().copied())
        .filter(|scenario| seen.insert(*scenario))
        .filter(|scenario| declarations.declared_query(scenario, property).is_none())
        .map(|scenario| declarations.ad_hoc_names(scenario, property))
        .collect()
}

#[cfg(test)]
pub(crate) fn elaborate(
    root: Node<'_>,
    scenario: &str,
    property: &str,
) -> Result<Selection, Diagnostic> {
    elaborate_with_storage(root, scenario, property, core::StorageMode::Auto)
}

pub(crate) fn elaborate_with_storage(
    root: Node<'_>,
    scenario: &str,
    property: &str,
    storage: core::StorageMode,
) -> Result<Selection, Diagnostic> {
    let _phase = core::observe::span(core::observe::Phase::Elaborate);
    Elaboration::read(root)?.lower(scenario, property, storage)
}

/// Immutable declarations shared by selections from a single document.
pub(crate) struct Elaboration<'a> {
    root: Node<'a>,
    declarations: Declarations<'a>,
}

impl<'a> Elaboration<'a> {
    pub(crate) fn read(root: Node<'a>) -> Result<Self, Diagnostic> {
        #[cfg(feature = "instrumentation")]
        let _phase = core::observe::span(core::observe::Phase::Declarations);
        Ok(Self {
            root,
            declarations: Declarations::read(root)?,
        })
    }

    pub(crate) fn select(
        &self,
        scenario: &str,
        property: &str,
        storage: core::StorageMode,
    ) -> Result<Selection, Diagnostic> {
        let _phase = core::observe::span(core::observe::Phase::Elaborate);
        self.lower(scenario, property, storage)
    }

    pub(crate) fn select_with_fairness_sources(
        &self,
        scenario: &str,
        property: &str,
    ) -> Result<(Selection, Vec<AssumptionSource<'a>>), Diagnostic> {
        let _phase = core::observe::span(core::observe::Phase::Elaborate);
        let mut sources = Vec::new();
        let selected = self
            .declarations
            .select(scenario, property, Some(&mut sources))?;
        let selection = lower_selected(
            self.root,
            &self.declarations,
            selected,
            core::StorageMode::Auto,
        )?;
        Ok((selection, sources))
    }

    pub(crate) fn replay_guard(&self, action: usize) -> Option<Node<'a>> {
        let parts = kids(*self.declarations.actions.get(action)?);
        (word(parts.at(3)) == "when").then(|| parts.at(4))
    }

    pub(crate) fn action_write_spans(
        &self,
        action: &str,
    ) -> Option<impl Iterator<Item = (&'a str, std::ops::Range<usize>)>> {
        let parts = self
            .declarations
            .actions
            .iter()
            .copied()
            .map(kids)
            .find(|parts| word(parts.at(1)) == action)?;
        (word(parts.at(3)) == "when").then(|| {
            update_writes(parts.at(5))
                .filter_map(|(target, value)| Some((word(target), value.span()?)))
        })
    }

    fn lower(
        &self,
        scenario: &str,
        property: &str,
        storage: core::StorageMode,
    ) -> Result<Selection, Diagnostic> {
        lower_with_declarations(self.root, &self.declarations, scenario, property, storage)
    }
}

fn lower_with_declarations(
    root: Node<'_>,
    declarations: &Declarations<'_>,
    scenario: &str,
    property: &str,
    storage: core::StorageMode,
) -> Result<Selection, Diagnostic> {
    lower_selected(
        root,
        declarations,
        declarations.select(scenario, property, None)?,
        storage,
    )
}

pub(crate) fn elaborate_action_order(
    root: Node<'_>,
    scenario: &str,
    predicate: &str,
    storage: core::StorageMode,
) -> Result<Selection, Diagnostic> {
    let _phase = core::observe::span(core::observe::Phase::Elaborate);
    let declarations = Declarations::read(root)?;
    let selected = declarations.select_action_order(scenario, predicate)?;
    lower_selected(root, &declarations, selected, storage)
}

fn lower_selected(
    root: Node<'_>,
    declarations: &Declarations<'_>,
    selected: SelectedScenario<'_>,
    storage: core::StorageMode,
) -> Result<Selection, Diagnostic> {
    lower_selected_inner(
        root,
        declarations,
        selected,
        storage,
        #[cfg(feature = "branch-observation-study")]
        None,
    )
}

fn lower_selected_inner(
    root: Node<'_>,
    declarations: &Declarations<'_>,
    selected: SelectedScenario<'_>,
    storage: core::StorageMode,
    #[cfg(feature = "branch-observation-study")] branch: Option<&mut BranchSites>,
) -> Result<Selection, Diagnostic> {
    let SelectedScenario {
        atoms,
        binds,
        property_body,
        assumptions,
        query_kind,
        expectation,
    } = selected;
    let universal = matches!(query_kind, QueryKind::StructuralInvariant);
    let structural = universal || matches!(query_kind, QueryKind::Structural);
    let mut lower = Lowerer::new(declarations, &atoms, !structural)?;
    let mut values = Vec::new();
    let mut constants = Vec::new();
    for (name, ty) in lower.constants.clone() {
        let value = binds
            .get(name.as_str())
            .copied()
            .map(|binding| lower.literal(binding, &ty))
            .transpose()?;
        constants.push((ty.sort(&atoms), value.clone()));
        values.push((name, value));
    }
    let mut facts = Vec::new();
    for &fact in &declarations.facts {
        facts.push(lower.in_phase(Phase::Static, &[], kids(fact).at(3), &Ty::Bool)?);
    }
    let model_name = word(kids(root).at(1)).to_owned();
    if structural {
        let predicate = lower.in_phase(Phase::Static, &[], property_body, &Ty::Bool)?;
        let predicate = if universal {
            core::Expr::Not(Box::new(predicate))
        } else {
            predicate
        };
        let model = core::StaticTemplate { constants, facts }
            .check_with_storage(storage)
            .map_err(|error| typing_error(root, "invalid structural model", error))?;
        model
            .check_query(&predicate)
            .map_err(|error| typing_error(property_body, "invalid structural query", error))?;
        return Ok(Selection {
            #[cfg(feature = "behavioral-reduction-study")]
            partial_queue_query: false,
            model_name,
            plan: SelectedQuery::Structural {
                model: Box::new(model),
                predicate,
                universal,
            },
            atoms,
            constants: values,
            variables: Vec::new(),
            actions: Vec::new(),
            expectation,
            transition_span: None,
        });
    }
    let variables = lower
        .variables
        .iter()
        .map(|(_, ty)| ty.sort(&atoms))
        .collect();
    let mut actions = Vec::new();
    let mut action_names = Vec::new();
    for &node in &declarations.actions {
        let parts = kids(node);
        let name = word(parts.at(1));
        let parameters = lower.parameters(parts.at(2))?;
        let step = match word(parts.at(3)) {
            "where" => core::Step::Relation(lower.in_phase(
                Phase::Relation,
                &parameters,
                parts.at(4),
                &Ty::Bool,
            )?),
            "when" => {
                let guard = lower.in_phase(Phase::State, &parameters, parts.at(4), &Ty::Bool)?;
                let mut writes = Vec::new();
                let mut assigned = BTreeSet::new();
                for (target, value) in update_writes(parts.at(5)) {
                    let name = word(target);
                    let Some((index, (_, ty))) = lower
                        .variables
                        .iter()
                        .enumerate()
                        .find(|(_, (candidate, _))| candidate == name)
                    else {
                        return Err(input(target, format!("unknown state variable {name}")));
                    };
                    if !assigned.insert(index) {
                        return Err(input(target, format!("duplicate assignment to {name}")));
                    }
                    let ty = ty.clone();
                    writes.push((
                        index,
                        lower.in_phase(Phase::State, &parameters, value, &ty)?,
                    ));
                }
                core::Step::Update { guard, writes }
            }
            _ => unreachable!("action grammar"),
        };
        #[cfg(feature = "behavioral-reduction-study")]
        let is_relational = matches!(&step, core::Step::Relation(_));
        actions.push(core::Action {
            name: Arc::from(name),
            parameters: parameters.iter().map(|(_, ty)| ty.sort(&atoms)).collect(),
            step,
        });
        action_names.push(ActionNames {
            name: name.to_owned(),
            parameters: parameters.into_iter().map(|(name, _)| name).collect(),
            #[cfg(feature = "behavioral-reduction-study")]
            is_relational,
        });
    }
    let init = declarations
        .init
        .ok_or_else(|| input(root, "missing init declaration"))?;
    let init_expr = lower.in_phase(Phase::State, &[], kids(init).at(1), &Ty::Bool)?;
    lower.validate_helpers()?;
    let model = core::Template {
        constants,
        variables,
        facts,
        init: init_expr,
        actions,
    }
    .check_with_storage(storage)
    .map_err(|error| typing_error(root, "invalid finite model", error))?;
    #[cfg(feature = "behavioral-reduction-study")]
    let mut partial_queue_query = false;
    let plan = match query_kind {
        QueryKind::Temporal => {
            let (query, response_binders) = temporal::lower(
                &mut lower,
                declarations,
                &atoms,
                property_body,
                &assumptions,
            )?;
            model
                .check_temporal(&query)
                .map_err(|error| typing_error(property_body, "invalid temporal query", error))?;
            SelectedQuery::Temporal {
                model: Rc::new(model),
                query,
                response_binders,
            }
        }
        QueryKind::Reachable | QueryKind::Invariant | QueryKind::TransitionInvariant => {
            #[cfg(feature = "branch-observation-study")]
            if let Some(sites) = branch.as_deref() {
                lower.branch_sites = Some(sites.clone());
            }
            let phase = if matches!(query_kind, QueryKind::TransitionInvariant) {
                Phase::Relation
            } else {
                Phase::State
            };
            let property_expr = lower.in_phase(phase, &[], property_body, &Ty::Bool)?;
            #[cfg(feature = "branch-observation-study")]
            if let Some(sites) = branch {
                *sites = lower
                    .branch_sites
                    .take()
                    .expect("branch sites were enabled");
                if sites.target.is_some() && sites.sites.is_empty() {
                    return Err(unsupported(
                        property_body,
                        "select an entire conditional, match, or implication",
                    ));
                }
            }
            let query = match query_kind {
                QueryKind::Reachable => core::Query::Reachable(property_expr),
                QueryKind::Invariant => core::Query::Invariant(property_expr),
                QueryKind::TransitionInvariant => core::Query::TransitionInvariant(property_expr),
                _ => unreachable!("selected behavioral query kind"),
            };
            #[cfg(feature = "behavioral-reduction-study")]
            {
                partial_queue_query = model
                    .check_query_for_partial_queue_ops(&query)
                    .map_err(|error| typing_error(property_body, "invalid query", error))?;
            }
            #[cfg(not(feature = "behavioral-reduction-study"))]
            model
                .check_query(&query)
                .map_err(|error| typing_error(property_body, "invalid query", error))?;
            SelectedQuery::Behavior {
                model: Box::new(model),
                query,
            }
        }
        QueryKind::Structural | QueryKind::StructuralInvariant => {
            unreachable!("structural queries return before behavior lowering")
        }
    };
    Ok(Selection {
        #[cfg(feature = "behavioral-reduction-study")]
        partial_queue_query,
        model_name,
        plan,
        variables: lower.variables.into_iter().map(|(name, _)| name).collect(),
        atoms,
        constants: values,
        actions: action_names,
        expectation,
        transition_span: if matches!(query_kind, QueryKind::TransitionInvariant) {
            property_body.span()
        } else {
            None
        },
    })
}

fn kids(node: Node<'_>) -> Children<'_> {
    node.children()
}

fn update_writes(first: Node<'_>) -> impl Iterator<Item = (Node<'_>, Node<'_>)> {
    std::iter::successors(Some(kids(first)), |parts| parts.get(3).map(kids))
        .map(|parts| (parts.at(0), parts.at(2)))
}

fn name(node: Node<'_>) -> &'static str {
    match node.syntax() {
        SyntaxNode::Production { name, .. } => name,
        SyntaxNode::Token { kind, .. } => kind,
    }
}

pub(crate) fn replay_guard_conjunct<'a>(mut node: Node<'a>, path: &[usize]) -> Option<Node<'a>> {
    for &index in path {
        while let Some(inner) = unwrap_expression(node) {
            node = inner;
        }
        let parts = kids(node);
        if name(node) != "conjunction" || parts.len() != 3 || word(parts.at(1)) != "and" {
            return None;
        }
        node = parts.get(index.checked_mul(2)?)?;
    }
    Some(node)
}

fn unwrap_expression(node: Node<'_>) -> Option<Node<'_>> {
    let [inner] = kids(node).exact()?;
    let wrapper = matches!(
        name(node),
        "expr"
            | "implies"
            | "disjunction"
            | "conjunction"
            | "comparison"
            | "union"
            | "prefix"
            | "postfix"
    ) || (name(node) == "atom" && name(inner) == "expr");
    wrapper.then_some(inner)
}

fn word(mut node: Node<'_>) -> &str {
    loop {
        match node.syntax() {
            SyntaxNode::Token { text, .. } => return text,
            SyntaxNode::Production { children, .. } => node = children.at(0),
        }
    }
}

fn rule(node: Node<'_>) -> &'static str {
    match node.syntax() {
        SyntaxNode::Production { rule, .. } => production(rule).expect("parsed production ID"),
        SyntaxNode::Token { .. } => "",
    }
}

fn list<'a>(mut node: Node<'a>, list_name: &str) -> Vec<Node<'a>> {
    let mut elements = Vec::new();
    while let Some(item) = kids(node).first() {
        elements.push(item);
        match kids(node).last() {
            Some(rest) if name(rest) == list_name => node = rest,
            _ => break,
        }
    }
    elements
}

fn portable_nat(node: Node<'_>, range_error: &str) -> Result<usize, Diagnostic> {
    let value = word(node).parse::<u32>().map_err(|_| {
        input(
            node,
            format!("{range_error} for an unsigned 32-bit integer"),
        )
    })?;
    usize::try_from(value).map_err(|_| input(node, format!("{range_error} for a host index")))
}

fn input(node: Node<'_>, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::Input,
        message: message.into(),
        span: node.span(),
    }
}

fn unsupported(node: Node<'_>, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::Unsupported,
        message: message.into(),
        span: node.span(),
    }
}

fn typing_error(node: Node<'_>, context: &str, error: core::Diagnostic) -> Diagnostic {
    use core::{Diagnostic as CoreError, DomainError};
    let (kind, detail) = match error {
        CoreError::StaticTypingLimit => (DiagnosticKind::Cutoff, "static typing limit exceeded"),
        CoreError::Domain(DomainError::MaterializationLimit) => (
            DiagnosticKind::Cutoff,
            "value materialization limit exceeded",
        ),
        CoreError::Domain(DomainError::CardinalityOverflow) => (
            DiagnosticKind::Unsupported,
            "finite domain cardinality exceeds the portable range",
        ),
        _ => return input(node, format!("{context}: {error:?}")),
    };
    Diagnostic {
        kind,
        message: format!("{context}: {detail}"),
        span: node.span(),
    }
}

#[cfg(test)]
mod tests;

pub(crate) fn model_name(root: Node<'_>) -> &str {
    word(kids(root).at(1))
}
