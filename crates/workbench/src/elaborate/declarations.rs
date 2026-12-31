mod locations;
pub(crate) use locations::locations;
use std::collections::{BTreeMap, BTreeSet};

use super::{AssumptionSource, input, kids, list, name, portable_nat, unsupported, word};
use crate::{Diagnostic, DiagnosticKind};
use model_workbench_syntax::Node;

pub(super) enum Nominal<'a> {
    Signature,
    Enumeration(Node<'a>),
    Record(Node<'a>),
}

#[derive(Clone, Copy)]
pub(super) enum QueryKind {
    Structural,
    StructuralInvariant,
    Reachable,
    Invariant,
    TransitionInvariant,
    Temporal,
}

impl QueryKind {
    pub(super) fn public(self) -> crate::QueryKind {
        match self {
            Self::Structural => crate::QueryKind::Structural,
            Self::StructuralInvariant => crate::QueryKind::StructuralInvariant,
            Self::Reachable => crate::QueryKind::Reachable,
            Self::Invariant => crate::QueryKind::Invariant,
            Self::TransitionInvariant => crate::QueryKind::TransitionInvariant,
            Self::Temporal => crate::QueryKind::Temporal,
        }
    }
}

pub(super) struct SelectedScenario<'a> {
    pub atoms: BTreeMap<String, Vec<String>>,
    pub binds: BTreeMap<&'a str, Node<'a>>,
    pub property_body: Node<'a>,
    pub assumptions: Vec<Node<'a>>,
    pub query_kind: QueryKind,
    pub expectation: Option<crate::Expectation>,
}

#[derive(Default)]
pub(super) struct Declarations<'a> {
    pub types: BTreeMap<&'a str, Nominal<'a>>,
    pub constants: Vec<(Node<'a>, Node<'a>)>,
    pub variables: Vec<(Node<'a>, Node<'a>)>,
    pub helpers: BTreeMap<&'a str, Node<'a>>,
    pub facts: Vec<Node<'a>>,
    pub actions: Vec<Node<'a>>,
    pub init: Option<Node<'a>>,
    /// Every enum's flattened domain and variants.
    pub enums: BTreeMap<&'a str, super::enums::EnumShape<'a>>,
    properties: BTreeMap<&'a str, Node<'a>>,
    scenarios: BTreeMap<&'a str, Node<'a>>,
    queries: Vec<Node<'a>>,
}

impl<'a> Declarations<'a> {
    pub(super) fn describe(&self, root: Node<'_>) -> Result<crate::ModelDescription, Diagnostic> {
        self.describe_bindings(root, |_, _| {})
    }

    pub(super) fn describe_bindings(
        &self,
        root: Node<'_>,
        mut record_fixed: impl FnMut(bool, &SelectedScenario<'_>),
    ) -> Result<crate::ModelDescription, Diagnostic> {
        let queries = self
            .queries
            .iter()
            .map(|query| {
                let (property, scenario, _) = query_parts(*query);
                let (description, selected) =
                    self.query_bindings(word(scenario), word(property))?;
                record_fixed(selected.binds.len() == self.constants.len(), &selected);
                Ok(description)
            })
            .collect::<Result<_, Diagnostic>>()?;
        Ok(crate::ModelDescription {
            model: word(kids(root).at(1)).to_owned(),
            queries,
        })
    }

    pub(crate) fn describe_query(
        &self,
        scenario: &str,
        property: &str,
    ) -> Result<crate::QueryDescription, Diagnostic> {
        Ok(self.query_bindings(scenario, property)?.0)
    }

    fn query_bindings(
        &self,
        scenario: &str,
        property: &str,
    ) -> Result<(crate::QueryDescription, SelectedScenario<'a>), Diagnostic> {
        let selected = self.select(scenario, property, None)?;
        // select resolves inherited overrides and rejects unknown binding names.
        Ok((
            crate::QueryDescription {
                scenario: scenario.to_owned(),
                property: property.to_owned(),
                kind: selected.query_kind.public(),
                expectation: selected.expectation,
            },
            selected,
        ))
    }

    pub fn read(root: Node<'a>) -> Result<Self, Diagnostic> {
        let mut declarations = Self::default();
        let mut values = BTreeSet::new();
        let mut actions = BTreeSet::new();
        let mut queries = BTreeSet::new();
        for node in list(kids(root).at(2), "declarations") {
            let parts = kids(node);
            let keyword = declaration_kind(node);
            match keyword {
                "sig" | "enum" | "record" => {
                    let label = word(parts.at(1));
                    let kind = match keyword {
                        "sig" => Nominal::Signature,
                        "enum" => Nominal::Enumeration(parts.at(2)),
                        _ => Nominal::Record(parts.at(2)),
                    };
                    if matches!(label, "Bool" | "Nat" | "Set" | "Seq" | "TotalMap" | "Rel")
                        || declarations.types.insert(label, kind).is_some()
                    {
                        return Err(input(
                            parts.at(1),
                            format!("duplicate or reserved type {label}"),
                        ));
                    }
                }
                "const" | "var" => {
                    unique(&mut values, parts.at(1))?;
                    let target = if keyword == "const" {
                        &mut declarations.constants
                    } else {
                        &mut declarations.variables
                    };
                    target.push((parts.at(1), parts.at(2)));
                }
                "fn" | "predicate" => {
                    unique(&mut values, parts.at(1))?;
                    declarations.helpers.insert(word(parts.at(1)), node);
                    if keyword == "predicate" {
                        declarations.properties.insert(word(parts.at(1)), node);
                    }
                }
                "invariant" | "action invariant" | "temporal" | "fact" => {
                    unique(&mut values, parts.at(1))?;
                    declarations.properties.insert(word(parts.at(1)), node);
                    if keyword == "fact" {
                        declarations.facts.push(node);
                    }
                }
                "init" => {
                    if declarations.init.replace(node).is_some() {
                        return Err(input(node, "duplicate init declaration"));
                    }
                }
                "action" => {
                    unique(&mut actions, parts.at(1))?;
                    declarations.actions.push(node);
                }
                "scenario" => {
                    let label = word(parts.at(1));
                    if declarations.scenarios.insert(label, node).is_some() {
                        return Err(input(parts.at(1), format!("duplicate scenario {label}")));
                    }
                }
                "find" | "check" => {
                    let (property, scenario, _) = query_parts(node);
                    if !queries.insert((word(scenario), word(property))) {
                        return Err(input(
                            node,
                            "duplicate query for this scenario and property",
                        ));
                    }
                    declarations.queries.push(node);
                }
                _ => unreachable!("declaration grammar"),
            }
        }
        // Every query's expect clause must fit its kind, whichever query is selected.
        // A query that names no property of its kind is reported when it is selected.
        for query in &declarations.queries {
            let (property, _, clause) = query_parts(*query);
            let kind = declarations
                .properties
                .get(word(property))
                .and_then(|prop| query_kind(*query, *prop).ok());
            if let Some(kind) = kind {
                expectation(kind, clause)?;
            }
        }
        let declared: BTreeMap<&'a str, Node<'a>> = declarations
            .types
            .iter()
            .filter_map(|(name, ty)| match ty {
                Nominal::Enumeration(variants) => Some((*name, *variants)),
                _ => None,
            })
            .collect();
        declarations.enums = super::enums::flatten(&declared, |name| {
            matches!(declarations.types.get(name), Some(Nominal::Signature))
        })?;
        // A variant's name is a value: it may not also name a constant, variable,
        // function or property, which would otherwise shadow it.
        for shape in declarations.enums.values() {
            for variant in &shape.variants {
                if values.contains(variant.name)
                    || super::expressions::BUILTIN_FUNCTIONS.contains(&variant.name)
                {
                    return Err(input(
                        variant.node,
                        format!(
                            "variant {} has the name of a constant, variable, function, property or built-in",
                            variant.name
                        ),
                    ));
                }
            }
        }
        // Every scenario's ancestry must resolve, whether or not a query names it.
        for node in declarations.scenarios.values() {
            declarations.lineage(*node)?;
        }
        Ok(declarations)
    }

    /// The scenarios `node` extends, outermost ancestor first and `node` last.
    fn lineage(&self, node: Node<'a>) -> Result<Vec<Node<'a>>, Diagnostic> {
        let mut chain = vec![node];
        let mut current = node;
        while let Some(parent) = scenario_parent(current) {
            let label = word(parent);
            let next = self.scenarios.get(label).copied().ok_or_else(|| {
                input(
                    parent,
                    format!(
                        "scenario {} extends unknown scenario {label}",
                        scenario_name(current)
                    ),
                )
            })?;
            if let Some(start) = chain.iter().position(|seen| scenario_name(*seen) == label) {
                // Name only the cycle, not the scenarios that lead into it.
                let mut cycle: Vec<&str> = chain[start..]
                    .iter()
                    .map(|seen| scenario_name(*seen))
                    .collect();
                cycle.push(label);
                return Err(input(
                    parent,
                    format!(
                        "scenario {} extends itself: {}",
                        label,
                        cycle.join(" extends ")
                    ),
                ));
            }
            chain.push(next);
            current = next;
        }
        chain.reverse();
        Ok(chain)
    }

    pub fn select(
        &self,
        scenario: &str,
        property: &str,
        sources: Option<&mut Vec<AssumptionSource<'a>>>,
    ) -> Result<SelectedScenario<'a>, Diagnostic> {
        let scenario_node = self.scenario(scenario)?;
        let query = self
            .queries
            .iter()
            .copied()
            .find(|node| {
                let (p, s, _) = query_parts(*node);
                word(s) == scenario && word(p) == property
            })
            .ok_or_else(|| {
                input(
                    scenario_node,
                    format!("scenario {scenario} has no query for {property}"),
                )
            })?;
        let prop =
            self.properties.get(property).copied().ok_or_else(|| {
                input(query_parts(query).0, format!("unknown property {property}"))
            })?;
        let kind = match query_kind(query, prop)? {
            QueryKind::Invariant
                if self.init.is_none() && self.variables.is_empty() && self.actions.is_empty() =>
            {
                QueryKind::StructuralInvariant
            }
            kind => kind,
        };
        let expectation = expectation(kind, query_parts(query).2)?;
        self.select_resolved(scenario_node, prop, kind, expectation, sources)
    }

    pub(super) fn declared_query(&self, scenario: &str, property: &str) -> Option<Node<'a>> {
        self.queries.iter().copied().find(|&query| {
            let (p, s, _) = query_parts(query);
            word(p) == property && word(s) == scenario
        })
    }

    pub(super) fn ad_hoc_names(
        &self,
        scenario: &str,
        property: &str,
    ) -> Result<(&'a str, &'a str), Diagnostic> {
        let scenario_node = self.scenario(scenario)?;
        let property_node = self
            .properties
            .get(property)
            .copied()
            .ok_or_else(|| input(scenario_node, format!("unknown property {property}")))?;
        if !matches!(
            declaration_kind(property_node),
            "invariant" | "action invariant" | "temporal"
        ) {
            return Err(input(
                property_node,
                "ad hoc checks require a state, transition, or temporal property",
            ));
        }
        if let Some(query) = self.declared_query(scenario, property) {
            return Err(input(
                query,
                "a query already exists for this scenario and property",
            ));
        }
        Ok((
            scenario_name(scenario_node),
            word(kids(property_node).at(1)),
        ))
    }

    #[cfg(feature = "model-session-study")]
    pub(super) fn state_predicate(&self, label: &str) -> Option<Node<'a>> {
        let property = *self.properties.get(label)?;
        matches!(word(kids(property).at(0)), "predicate" | "invariant")
            .then(|| kids(property).at(3))
    }

    pub(super) fn select_action_order(
        &self,
        scenario: &str,
        predicate: &str,
    ) -> Result<SelectedScenario<'a>, Diagnostic> {
        let scenario_node = self.scenario(scenario)?;
        let prop = self.properties.get(predicate).copied().ok_or_else(|| {
            input(
                scenario_node,
                format!("unknown trigger predicate {predicate}"),
            )
        })?;
        if word(kids(prop).at(0)) != "predicate" {
            return Err(input(prop, "action order requires a state predicate"));
        }
        self.select_resolved(scenario_node, prop, QueryKind::Invariant, None, None)
    }

    fn scenario(&self, name: &str) -> Result<Node<'a>, Diagnostic> {
        self.scenarios
            .get(name)
            .copied()
            .ok_or_else(|| crate::Diagnostic {
                kind: crate::DiagnosticKind::Input,
                message: format!("unknown scenario {name}"),
                span: None,
            })
    }

    fn select_resolved(
        &self,
        scenario_node: Node<'a>,
        prop: Node<'a>,
        kind: QueryKind,
        expectation: Option<crate::Expectation>,
        mut sources: Option<&mut Vec<AssumptionSource<'a>>>,
    ) -> Result<SelectedScenario<'a>, Diagnostic> {
        let mut scopes = BTreeMap::new();
        for (name, ty) in &self.types {
            if matches!(ty, Nominal::Enumeration(_)) {
                let atoms = self.enums[name].atoms.clone();
                scopes.insert(*name, (Scope::Listed(atoms), None));
            }
        }
        let mut binds = BTreeMap::new();
        let mut assumptions = Vec::new();
        let mut fairness_labels = BTreeSet::new();
        // Ancestors first: a scenario's scope or binding replaces an inherited one for
        // the same name, and assumptions accumulate. Within one scenario a name may be
        // scoped or bound once.
        for scenario in self.lineage(scenario_node)? {
            let mut scoped = BTreeSet::new();
            let mut bound = BTreeSet::new();
            for directive in list(scenario_directives(scenario), "directives") {
                let parts = kids(directive);
                match word(parts.at(0)) {
                    "assume" if matches!(kind, QueryKind::Temporal) => {
                        let (body, label) = if let Some(body) = parts.get(2) {
                            let label = parts.at(1);
                            let name = word(label);
                            if !fairness_labels.insert(name) {
                                return Err(input(
                                    label,
                                    format!("duplicate fairness assumption label {name}"),
                                ));
                            }
                            (body, Some(name))
                        } else {
                            (parts.at(1), None)
                        };
                        assumptions.push(body);
                        if let Some(sources) = sources.as_mut() {
                            sources.push(AssumptionSource {
                                scenario: scenario_name(scenario),
                                label,
                                body,
                                span: directive.span().expect("assume directive has source"),
                            });
                        }
                    }
                    "assume" => {}
                    "scope" => {
                        let label = word(parts.at(1));
                        if !matches!(self.types.get(label), Some(Nominal::Signature)) {
                            return Err(input(
                                parts.at(1),
                                format!("scope requires a signature, found {label}"),
                            ));
                        }
                        if !scoped.insert(label) {
                            return Err(input(parts.at(1), format!("duplicate scope for {label}")));
                        }
                        let scope = if parts.len() == 5 {
                            Scope::Anonymous(portable_nat(
                                parts.at(4),
                                "atom count is out of range",
                            )?)
                        } else {
                            Scope::Named(parts.at(3))
                        };
                        scopes.insert(label, (scope, Some(directive)));
                    }
                    "bind" => {
                        let label = word(parts.at(1));
                        if !self.constants.iter().any(|(name, _)| word(*name) == label) {
                            return Err(input(parts.at(1), format!("unknown constant {label}")));
                        }
                        if !bound.insert(label) {
                            return Err(input(
                                parts.at(1),
                                format!("duplicate binding for {label}"),
                            ));
                        }
                        binds.insert(label, parts.at(3));
                    }
                    _ => unreachable!("directive grammar"),
                }
            }
        }
        let mut atom_count = 0;
        for (scope, directive) in scopes.values() {
            if let Some(directive) = directive {
                scope.charge(&mut atom_count, *directive)?;
            }
        }
        for (label, ty) in &self.types {
            if matches!(ty, Nominal::Signature) && !scopes.contains_key(*label) {
                return Err(unsupported(
                    scenario_node,
                    format!("scenario must scope signature {label}"),
                ));
            }
        }
        // Validate the total before allocating names for any anonymous scope.
        let atoms = scopes
            .into_iter()
            .map(|(label, (scope, _))| Ok((label.to_owned(), scope.names(label)?)))
            .collect::<Result<_, Diagnostic>>()?;
        Ok(SelectedScenario {
            atoms,
            binds,
            property_body: kids(prop).at(3),
            assumptions,
            query_kind: kind,
            expectation,
        })
    }
}

const SCENARIO_ATOM_LIMIT: usize = 4_096;

enum Scope<'a> {
    Named(Node<'a>),
    Anonymous(usize),
    /// An enum's flattened domain.
    Listed(Vec<String>),
}

impl Scope<'_> {
    fn charge(&self, total: &mut usize, node: Node<'_>) -> Result<(), Diagnostic> {
        let Self::Anonymous(count) = self else {
            return Ok(());
        };
        let next = total
            .checked_add(*count)
            .filter(|n| *n <= SCENARIO_ATOM_LIMIT);
        let Some(next) = next else {
            return Err(Diagnostic {
                kind: DiagnosticKind::Cutoff,
                message: format!("scenario generated atom limit of {SCENARIO_ATOM_LIMIT} exceeded"),
                span: node.span(),
            });
        };
        *total = next;
        Ok(())
    }

    fn names(self, sort: &str) -> Result<Vec<String>, Diagnostic> {
        match self {
            Self::Named(labels) => names(labels),
            Self::Listed(atoms) => Ok(atoms),
            Self::Anonymous(count) => Ok((0..count)
                .map(|ordinal| format!("@{sort}#{ordinal}"))
                .collect()),
        }
    }
}

fn declaration_kind(declaration: Node<'_>) -> &str {
    let head = kids(declaration).at(0);
    let keyword = word(head);
    if name(head) == "property" && keyword == "action" {
        "action invariant"
    } else {
        keyword
    }
}

fn query_kind(query: Node<'_>, prop: Node<'_>) -> Result<QueryKind, Diagnostic> {
    match (
        word(kids(query).at(0)),
        word(kids(query).at(1)),
        declaration_kind(prop),
    ) {
        ("find", "instance", "predicate") => Ok(QueryKind::Structural),
        ("find", "reachable", "predicate") => Ok(QueryKind::Reachable),
        ("check", _, "invariant") => Ok(QueryKind::Invariant),
        ("check", _, "action invariant") => Ok(QueryKind::TransitionInvariant),
        ("check", _, "temporal") => Ok(QueryKind::Temporal),
        _ => Err(input(
            query,
            "query kind does not match the property declaration",
        )),
    }
}

fn scenario_name(node: Node<'_>) -> &str {
    word(kids(node).at(1))
}

/// The scenario named after `extends`, if any.
fn scenario_parent(node: Node<'_>) -> Option<Node<'_>> {
    kids(kids(node).at(2)).get(1)
}

fn scenario_directives(node: Node<'_>) -> Node<'_> {
    kids(node).at(3)
}

/// A query's property, scenario and `expectation` production, which is empty when the
/// query declares no expected outcome.
fn query_parts(node: Node<'_>) -> (Node<'_>, Node<'_>, Node<'_>) {
    let parts = kids(node);
    let count = parts.len();
    (
        parts.at(count - 4),
        parts.at(count - 2),
        parts.at(count - 1),
    )
}

fn expectation(
    kind: QueryKind,
    clause: Node<'_>,
) -> Result<Option<crate::Expectation>, Diagnostic> {
    let Some(outcome) = kids(clause).get(1) else {
        return Ok(None);
    };
    let kind = kind.public();
    crate::Expectation::read(kind, word(outcome))
        .map(Some)
        .ok_or_else(|| {
            let [a, b] = crate::Expectation::for_kind(kind).map(crate::Expectation::word);
            let query = kind.keyword();
            input(
                outcome,
                format!("{query} can expect {a} or {b}, not {}", word(outcome)),
            )
        })
}

pub(super) fn unique<'a>(seen: &mut BTreeSet<&'a str>, node: Node<'a>) -> Result<(), Diagnostic> {
    let label = word(node);
    if !seen.insert(label) {
        return Err(input(node, format!("duplicate name {label}")));
    }
    Ok(())
}

fn names(node: Node<'_>) -> Result<Vec<String>, Diagnostic> {
    let mut seen = BTreeSet::new();
    list(node, "names")
        .into_iter()
        .map(|node| {
            unique(&mut seen, node)?;
            Ok(word(node).to_owned())
        })
        .collect()
}
