use std::collections::{BTreeMap, BTreeSet};

use super::{
    Declarations, Lowerer, Node, Phase, Ty, core, input, kids, list, name, unsupported,
    unwrap_expression, word,
};
use crate::Diagnostic;

type Binders = Vec<(String, Ty)>;
type Atoms = BTreeMap<String, Vec<String>>;

pub(super) fn lower(
    lower: &mut Lowerer<'_, '_>,
    declarations: &Declarations<'_>,
    atoms: &Atoms,
    property: Node<'_>,
    assumptions: &[Node<'_>],
) -> Result<(core::TemporalQuery, Vec<String>), Diagnostic> {
    let (binders, trigger, response) = response_form(property, atoms)?;
    let trigger = lower.in_phase(Phase::State, &binders, trigger, &Ty::Bool)?;
    let response = lower.in_phase(Phase::State, &binders, response, &Ty::Bool)?;

    let fairness = assumptions
        .iter()
        .map(|&assumption| fairness(lower, declarations, atoms, assumption))
        .collect::<Result<_, _>>()?;
    let scopes = sorts(&binders, atoms);
    let names = binders.into_iter().map(|(name, _)| name).collect();
    let query = core::TemporalQuery {
        responses: vec![core::Response {
            binders: scopes,
            trigger,
            response,
        }],
        fairness,
    };
    Ok((query, names))
}

pub(super) fn response_form<'a>(
    property: Node<'a>,
    atoms: &Atoms,
) -> Result<(Binders, Node<'a>, Node<'a>), Diagnostic> {
    let (binders, body) = outer_all(property, atoms)?;
    let [implication] = application(body, "always", "expected always(P implies eventually(Q))")?
        .try_into()
        .map_err(|_| input(body, "always expects one response formula"))?;
    let implication = unwrap(implication);
    let Some([trigger, implies, response]) = kids(implication).exact() else {
        return Err(unsupported(implication, "expected P implies eventually(Q)"));
    };
    if name(implication) != "implies" || name(implies) != "implies" || word(implies) != "implies" {
        return Err(unsupported(implication, "expected P implies eventually(Q)"));
    }
    let [response] = application(response, "eventually", "expected eventually(Q)")?
        .try_into()
        .map_err(|_| input(response, "eventually expects one state predicate"))?;
    Ok((binders, trigger, response))
}

fn fairness(
    lower: &mut Lowerer<'_, '_>,
    declarations: &Declarations<'_>,
    atoms: &Atoms,
    assumption: Node<'_>,
) -> Result<core::Fairness, Diagnostic> {
    let (binders, body) = outer_all(assumption, atoms)?;
    let (callee, arguments) = fairness_call(body)?;
    let kind = match identifier(callee) {
        Some("weak_fair") => core::FairnessKind::Weak,
        Some("strong_fair") => core::FairnessKind::Strong,
        _ => {
            return Err(unsupported(
                callee,
                "unsupported scenario fairness assumption",
            ));
        }
    };
    let [action] = arguments
        .try_into()
        .map_err(|_| input(body, "fairness expects one action application"))?;
    let (label, arguments) = call_parts(action)
        .ok_or_else(|| input(action, "fairness expects a named action application"))?;
    let label = identifier(label).ok_or_else(|| input(label, "fairness expects a named action"))?;
    let (index, declaration) = declarations
        .actions
        .iter()
        .copied()
        .enumerate()
        .find(|(_, declaration)| word(kids(*declaration).at(1)) == label)
        .ok_or_else(|| input(action, format!("unknown fairness action {label}")))?;
    let parameters = lower.parameters(kids(declaration).at(2))?;
    if arguments.len() != parameters.len() {
        return Err(input(
            action,
            format!("action {label} expects {} arguments", parameters.len()),
        ));
    }
    let arguments = arguments
        .into_iter()
        .zip(parameters)
        .map(|(argument, (_, ty))| lower.in_phase(Phase::Static, &binders, argument, &ty))
        .collect::<Result<_, _>>()?;
    Ok(core::Fairness {
        kind,
        binders: sorts(&binders, atoms),
        action: index,
        arguments,
    })
}

pub(super) fn strength_token<'a>(
    assumption: Node<'a>,
    atoms: &Atoms,
) -> Result<Node<'a>, Diagnostic> {
    let (_, body) = outer_all(assumption, atoms)?;
    let (callee, _) = fairness_call(body)?;
    identifier_token(callee)
        .ok_or_else(|| unsupported(callee, "unsupported scenario fairness assumption"))
}

fn fairness_call(body: Node<'_>) -> Result<(Node<'_>, Vec<Node<'_>>), Diagnostic> {
    call_parts(body).ok_or_else(|| {
        unsupported(
            body,
            "assumptions must call weak_fair or strong_fair on an action",
        )
    })
}

fn outer_all<'a>(node: Node<'a>, atoms: &Atoms) -> Result<(Binders, Node<'a>), Diagnostic> {
    let mut body = unwrap(node);
    let mut binders = Vec::new();
    let mut names = BTreeSet::new();
    while let ("expr", Some([quantifier, name, _, domain, next])) = (name(body), kids(body).exact())
    {
        if word(quantifier) != "all" {
            return Err(unsupported(
                quantifier,
                "only outer all quantifiers are supported here",
            ));
        }
        let sort = identifier(domain)
            .filter(|sort| atoms.contains_key(*sort))
            .ok_or_else(|| {
                unsupported(domain, "outer binders require a declared signature or enum")
            })?;
        let label = word(name);
        if !names.insert(label) {
            return Err(input(name, format!("duplicate outer binder {label}")));
        }
        binders.push((label.to_owned(), Ty::Atom(sort.to_owned())));
        body = unwrap(next);
    }
    Ok((binders, body))
}

fn sorts(binders: &Binders, atoms: &Atoms) -> Vec<core::Sort> {
    binders.iter().map(|(_, ty)| ty.sort(atoms)).collect()
}

fn application<'a>(
    node: Node<'a>,
    operator: &str,
    missing: &str,
) -> Result<Vec<Node<'a>>, Diagnostic> {
    let (callee, arguments) = call_parts(node).ok_or_else(|| unsupported(node, missing))?;
    if identifier(callee) != Some(operator) {
        return Err(unsupported(node, missing));
    }
    Ok(arguments)
}

fn call_parts(node: Node<'_>) -> Option<(Node<'_>, Vec<Node<'_>>)> {
    let node = unwrap(node);
    let ("postfix", Some([target, arguments])) = (name(node), kids(node).exact()) else {
        return None;
    };
    if name(arguments) != "arguments" {
        return None;
    }
    let arguments = kids(arguments)
        .first()
        .map(|node| list(node, "expressions"))
        .unwrap_or_default();
    Some((target, arguments))
}

fn identifier(node: Node<'_>) -> Option<&str> {
    identifier_token(node).map(word)
}

fn identifier_token(node: Node<'_>) -> Option<Node<'_>> {
    let node = unwrap(node);
    match (name(node), kids(node).is_empty(), kids(node).exact()) {
        ("atom", _, Some([token])) if name(token) == "id" => Some(token),
        ("id", true, _) => Some(node),
        _ => None,
    }
}

fn unwrap(mut node: Node<'_>) -> Node<'_> {
    while let Some(inner) = unwrap_expression(node) {
        node = inner;
    }
    node
}

#[cfg(test)]
mod response_cost_tests {
    use crate::elaborate::{SelectedQuery, elaborate};
    use model_workbench_core::{MaximumResponseCost, Meter, ResponseOperationCost, Value};

    #[test]
    fn fair_lock_guarantees_progress_but_has_no_finite_acquisition_bound() {
        let source = include_str!("../../../../examples/fair-lock/fair_lock.model");
        let document = crate::prepare(source).unwrap();
        for (scenario, outcome) in [
            ("Weak", crate::Outcome::Violation),
            ("Strong", crate::Outcome::Holds),
        ] {
            let checked = crate::check(&document, scenario, "NoStarvation", None).unwrap();
            assert_eq!(checked.outcome, outcome);
            assert_eq!((checked.stats.states, checked.stats.named_edges), (8, 14));

            let selected = elaborate(document.tree.root(), scenario, "NoStarvation").unwrap();
            let SelectedQuery::Temporal { model, query, .. } = selected.plan else {
                panic!("expected the lock response");
            };
            let action = selected
                .actions
                .iter()
                .position(|action| action.name == "acquire")
                .unwrap();
            let client = selected.atoms["Client"]
                .iter()
                .position(|name| name == "alice")
                .unwrap();
            let alice = [Value::Atom("Client".into(), client)];
            let meter = Meter::new(Some(50_000));
            let grounded = model.pinned_response(&query, &[], &alice, &meter).unwrap();
            assert_eq!(
                grounded.operation_cost(&[action], &meter),
                Ok(ResponseOperationCost::Discharges {
                    minimum: 1,
                    maximum: MaximumResponseCost::Unbounded,
                })
            );
        }
    }
}
