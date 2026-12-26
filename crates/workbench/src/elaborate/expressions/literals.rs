use std::collections::{BTreeMap, BTreeSet};

use super::super::types::{TYPE_EXPANSION_LIMIT, expansion_error};
use super::super::{list, portable_nat};
use super::*;

impl Lowerer<'_, '_> {
    pub(in crate::elaborate) fn literal(
        &mut self,
        node: Node<'_>,
        expected: &Ty,
    ) -> Result<core::Value, Diagnostic> {
        let expression = self.in_phase(Phase::Literal, &[], node, expected)?;
        literal_value(expression, node)
    }

    pub(super) fn atom(
        &mut self,
        node: Node<'_>,
        expected: Option<&Ty>,
        cx: &Context,
    ) -> Result<Typed, Diagnostic> {
        use model_workbench_core::{Expr as E, Value as V};
        let parts = kids(node);
        let production = rule(node);
        match (parts.exact(), parts.exact(), parts.exact()) {
            (Some([token]), _, _) if name(token) == "number" => {
                let n = portable_nat(token, "natural literal out of range")?;
                Ok((E::Literal(core::Sort::Nat, V::Nat(n)), Ty::Nat))
            }
            (Some([token]), _, _) if matches!(name(token), "true" | "false") => Ok((
                E::Literal(core::Sort::Bool, V::Bool(word(token) == "true")),
                Ty::Bool,
            )),
            (Some([token]), _, _) if matches!(name(token), "id" | "reachable") => {
                self.identifier(token, false, expected, cx)
            }
            (_, Some([token, prime]), _) if word(prime) == "'" => {
                self.identifier(token, true, expected, cx)
            }
            (Some([body]), _, _) if name(body) == "expr" => self.lower(body, expected, cx),
            _ if production.starts_with("atom -> \"match\"") => {
                let [scrutinee, arms] = [parts.at(1), parts.at(2)];
                self.match_variants(node, scrutinee, arms, expected, cx)
            }
            (Some([body]), _, _) if name(body) == "arguments" => {
                let items = kids(body)
                    .first()
                    .map(|node| list(node, "expressions"))
                    .unwrap_or_default();
                if production.starts_with("atom -> \"[\"") {
                    let Some(Ty::Seq(item, cap)) = expected else {
                        return Err(input(
                            node,
                            "sequence literal requires a bounded sequence type",
                        ));
                    };
                    if items.len() > *cap {
                        return Err(input(node, "sequence literal exceeds its capacity"));
                    }
                    let items = items
                        .into_iter()
                        .map(|node| self.lower(node, Some(item), cx).map(|(value, _)| value))
                        .collect::<Result<_, _>>()?;
                    Ok((
                        E::MakeSeq(item.sort(self.atoms), *cap, items),
                        Ty::Seq(item.clone(), *cap),
                    ))
                } else if let Some(Ty::Map(key, value)) = expected
                    && items.is_empty()
                {
                    Ok((
                        E::MakeMap(key.sort(self.atoms), value.sort(self.atoms), Vec::new()),
                        Ty::Map(key.clone(), value.clone()),
                    ))
                } else {
                    let item_hint = match expected {
                        Some(Ty::Set(item)) => Some(item.as_ref()),
                        _ => None,
                    };
                    let (items, ty) = self.homogeneous(node, &items, item_hint, cx)?;
                    Ok((
                        E::MakeSet(ty.sort(self.atoms), items),
                        Ty::Set(Box::new(ty)),
                    ))
                }
            }
            (Some([body]), _, _) if name(body) == "entries" => {
                self.map_literal(node, body, expected, cx)
            }
            (_, Some([label, entries]), _) if name(label) == "id" && name(entries) == "entries" => {
                let ty = self.declarations.record(label)?;
                let Ty::Record(_, field_types) = &ty else {
                    unreachable!("record type")
                };
                let fields = field_entries(entries)?;
                for (field, &(label, _)) in &fields {
                    if !field_types.iter().any(|(name, _)| name == field) {
                        return Err(input(label, format!("unknown record field {field}")));
                    }
                }
                let values = field_types
                    .iter()
                    .map(|(label, ty)| {
                        let (_, value) = fields
                            .get(label.as_str())
                            .copied()
                            .ok_or_else(|| input(node, format!("missing record field {label}")))?;
                        self.lower(value, Some(ty), cx).map(|(expr, _)| expr)
                    })
                    .collect::<Result<_, _>>()?;
                Ok((E::Record(values), ty))
            }
            (_, Some([first, rest]), _) if name(first) == "expr" && name(rest) == "expressions" => {
                let mut nodes = vec![first];
                nodes.extend(list(rest, "expressions"));
                let hints = match expected {
                    Some(Ty::Tuple(items)) => {
                        if items.len() != nodes.len() {
                            return Err(input(node, "tuple arity mismatch"));
                        }
                        Some(items)
                    }
                    _ => None,
                };
                let mut values = Vec::new();
                let mut types = Vec::new();
                let mut components = 1;
                for (index, field) in nodes.into_iter().enumerate() {
                    let (value, ty) = self.lower(field, hints.map(|items| &items[index]), cx)?;
                    components += ty.checked_nodes(field)?;
                    if components > TYPE_EXPANSION_LIMIT {
                        return Err(expansion_error(node));
                    }
                    values.push(value);
                    types.push(ty);
                }
                Ok((E::Record(values), Ty::Tuple(types)))
            }
            (_, _, Some([binder, _, domain, _, condition])) => {
                let (set, ty) = if let Some(item) = self.type_domain(domain, cx) {
                    self.whole_domain_set(domain, item)?
                } else {
                    self.lower(domain, expected, cx)?
                };
                let Ty::Set(item) = &ty else {
                    return Err(input(domain, "filter requires a set domain"));
                };
                let mut nested = cx.clone();
                nested
                    .bindings
                    .push((word(binder).to_owned(), *item.clone()));
                let condition = self.lower(condition, Some(&Ty::Bool), &nested)?.0;
                Ok((E::Filter(Box::new(set), Box::new(condition)), ty))
            }
            _ => Err(input(node, "unsupported literal syntax")),
        }
    }

    fn whole_domain_set(&mut self, source: Node<'_>, item: Ty) -> Result<Typed, Diagnostic> {
        let count = match &item {
            Ty::Atom(name) => self.atoms[name].len(),
            Ty::Bool => 2,
            _ => unreachable!("named filter domains are atoms or Bool"),
        };
        self.work_left = self
            .work_left
            .checked_sub(count)
            .ok_or_else(|| Diagnostic {
                kind: DiagnosticKind::Cutoff,
                message: "set filter domain exceeds the expression elaboration limit".into(),
                span: source.span(),
            })?;
        let values = match &item {
            Ty::Atom(name) => {
                let name: Arc<str> = Arc::from(name.as_str());
                (0..count)
                    .map(|index| core::Value::Atom(Arc::clone(&name), index))
                    .collect()
            }
            Ty::Bool => [core::Value::Bool(false), core::Value::Bool(true)]
                .into_iter()
                .collect(),
            _ => unreachable!("named filter domains are atoms or Bool"),
        };
        let ty = Ty::Set(Box::new(item));
        Ok((
            core::Expr::Literal(ty.sort(self.atoms), core::Value::Set(values)),
            ty,
        ))
    }

    pub(super) fn atom_value(
        &self,
        node: Node<'_>,
        expected: Option<&Ty>,
    ) -> Result<Typed, Diagnostic> {
        let label = word(node);
        let candidate = |(sort, atoms): (&String, &Vec<String>)| {
            atoms
                .iter()
                .position(|atom| atom == label)
                .map(|index| (sort.clone(), index))
        };
        let found = if let Some(Ty::Atom(sort)) = expected {
            self.atoms.get_key_value(sort).and_then(candidate)
        } else {
            let mut candidates = self.atoms.iter().filter_map(candidate);
            let first = candidates.next();
            if candidates.next().is_some() {
                return Err(input(node, format!("atom {label} requires a type context")));
            }
            first
        };
        let (sort, index) = found.ok_or_else(|| input(node, format!("unknown name {label}")))?;
        let ty = Ty::Atom(sort.clone());
        Ok((
            core::Expr::Literal(
                ty.sort(self.atoms),
                core::Value::Atom(Arc::from(sort.as_str()), index),
            ),
            ty,
        ))
    }

    fn homogeneous(
        &mut self,
        node: Node<'_>,
        items: &[Node<'_>],
        expected: Option<&Ty>,
        cx: &Context,
    ) -> Result<(Vec<core::Expr>, Ty), Diagnostic> {
        let ty = match expected {
            Some(ty) => ty.clone(),
            None => {
                let first = items
                    .first()
                    .ok_or_else(|| input(node, "empty set requires a type context"))?;
                let mut first_error = None;
                let mut inferred = None;
                for item in std::iter::once(first).chain(items.iter().skip(1)) {
                    match self.lower(*item, None, cx) {
                        Ok((_, ty)) => {
                            inferred = Some(ty);
                            break;
                        }
                        Err(error) if error.kind == DiagnosticKind::Cutoff => return Err(error),
                        Err(error) => {
                            first_error.get_or_insert(error);
                        }
                    }
                }
                inferred.ok_or_else(|| first_error.expect("nonempty literal"))?
            }
        };
        let expressions = items
            .iter()
            .map(|item| self.lower(*item, Some(&ty), cx).map(|(value, _)| value))
            .collect::<Result<_, _>>()?;
        Ok((expressions, ty))
    }

    fn map_literal(
        &mut self,
        node: Node<'_>,
        entries: Node<'_>,
        expected: Option<&Ty>,
        cx: &Context,
    ) -> Result<Typed, Diagnostic> {
        let Some(Ty::Map(key, value)) = expected else {
            return Err(input(node, "map literal requires a total map type"));
        };
        let entries = map_entries(entries);
        let values = entries
            .into_iter()
            .map(|(key_node, value_node)| {
                let key = self.lower(key_node, Some(key), cx)?.0;
                let value = self.lower(value_node, Some(value), cx)?.0;
                Ok((key, value))
            })
            .collect::<Result<_, _>>()?;
        Ok((
            core::Expr::MakeMap(key.sort(self.atoms), value.sort(self.atoms), values),
            Ty::Map(key.clone(), value.clone()),
        ))
    }
}

fn map_entries(mut node: Node<'_>) -> Vec<(Node<'_>, Node<'_>)> {
    let mut result = Vec::new();
    loop {
        let parts = kids(node);
        result.push((parts.at(0), parts.at(1)));
        match parts.get(2) {
            Some(rest) => node = rest,
            None => return result,
        }
    }
}

fn field_entries(node: Node<'_>) -> Result<BTreeMap<&str, (Node<'_>, Node<'_>)>, Diagnostic> {
    let mut result = BTreeMap::new();
    for (field, value) in map_entries(node) {
        let label = word(field);
        if result.insert(label, (field, value)).is_some() {
            return Err(input(field, format!("duplicate record field {label}")));
        }
    }
    Ok(result)
}

fn literal_value(expr: core::Expr, node: Node<'_>) -> Result<core::Value, Diagnostic> {
    use model_workbench_core::{Expr as E, Value as V};
    let values = |items: Vec<E>| {
        items
            .into_iter()
            .map(|item| literal_value(item, node))
            .collect::<Result<Vec<_>, _>>()
    };
    Ok(match expr {
        E::Literal(_, value) => value,
        E::Record(items) => V::Record(values(items)?),
        E::MakeSet(_, items) => V::Set(values(items)?.into_iter().collect::<BTreeSet<_>>()),
        E::MakeSeq(_, _, items) => V::Seq(values(items)?),
        E::MakeMap(key_type, _, items) => {
            let mut map = BTreeMap::new();
            for (key, value) in items {
                if map
                    .insert(literal_value(key, node)?, literal_value(value, node)?)
                    .is_some()
                {
                    return Err(input(node, "duplicate key in scenario binding"));
                }
            }
            if key_type.width() != Ok(map.len()) {
                return Err(input(
                    node,
                    "scenario binding must cover the total map key domain",
                ));
            }
            V::Map(map)
        }
        _ => return Err(input(node, "scenario bindings require literal values")),
    })
}
