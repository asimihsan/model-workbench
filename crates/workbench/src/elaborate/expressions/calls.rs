use super::*;

impl Lowerer<'_, '_> {
    pub(super) fn helper(
        &mut self,
        label: &str,
        node: Node<'_>,
        phase: Phase,
    ) -> Result<(Arc<core::Expr>, Ty), Diagnostic> {
        let key = (label.to_owned(), phase);
        if let Some(compiled) = self.helpers.get(&key) {
            return Ok(compiled.clone());
        }
        if self.visiting.iter().any(|name| name == label) {
            return Err(input(node, format!("recursive helper {label}")));
        }
        let parts = kids(node);
        let (parameters, ty, body) = if word(parts.at(0)) == "fn" {
            (
                self.parameters(parts.at(2))?,
                self.declarations.ty(parts.at(3))?,
                parts.at(5),
            )
        } else {
            (Vec::new(), Ty::Bool, parts.at(3))
        };
        self.visiting.push(label.to_owned());
        let compiled = self.in_phase(phase, &parameters, body, &ty);
        self.visiting.pop();
        let result = (Arc::new(compiled?), ty);
        self.helpers.insert(key, result.clone());
        Ok(result)
    }

    pub(super) fn call(
        &mut self,
        target: Node<'_>,
        args: Node<'_>,
        expected: Option<&Ty>,
        cx: &Context,
    ) -> Result<Typed, Diagnostic> {
        let label =
            bare_word(target).ok_or_else(|| input(target, "call requires a function name"))?;
        let args = kids(args)
            .first()
            .map(|node| super::super::list(node, "expressions"))
            .unwrap_or_default();
        if let Some(constructed) = self.construct(label, target, &args, expected, cx)? {
            return Ok(constructed);
        }
        if cx.phase == Phase::Literal {
            return Err(input(target, "scenario bindings require literal values"));
        }
        if let Some(helper) = self.declarations.helpers.get(label).copied() {
            if word(kids(helper).at(0)) != "fn" {
                return Err(input(
                    target,
                    format!("{label} is a predicate, not a function"),
                ));
            }
            let parameters = self.parameters(kids(helper).at(2))?;
            if parameters.len() != args.len() {
                return Err(input(
                    target,
                    format!("{label} expects {} arguments", parameters.len()),
                ));
            }
            let arguments = parameters
                .iter()
                .zip(args)
                .map(|((_, ty), arg)| self.lower(arg, Some(ty), cx).map(|(expr, _)| expr))
                .collect::<Result<Vec<_>, _>>()?;
            let (body, ty) = self.helper(label, helper, cx.phase)?;
            return Ok((core::Expr::Call(arguments, body), ty));
        }
        self.builtin(label, target, &args, expected, cx)
    }

    fn builtin(
        &mut self,
        label: &str,
        target: Node<'_>,
        args: &[Node<'_>],
        expected: Option<&Ty>,
        cx: &Context,
    ) -> Result<Typed, Diagnostic> {
        use model_workbench_core::Expr as E;
        match (label, args) {
            ("put", &[map, key, value]) => {
                let (map_expr, ty) = self.lower(map, expected, cx)?;
                let Ty::Map(key_ty, value_ty) = &ty else {
                    return Err(input(map, "put requires a total map"));
                };
                let key = self.lower(key, Some(key_ty), cx)?.0;
                let value = self.lower(value, Some(value_ty), cx)?.0;
                Ok((
                    E::Put(Box::new(map_expr), Box::new(key), Box::new(value)),
                    ty,
                ))
            }
            ("contains", &[collection, item]) => self.binary("in", item, collection, None, cx),
            ("subset", &[left, right]) => {
                let (a, b, ty) = self.pair(left, right, None, cx)?;
                if !matches!(ty, Ty::Set(_)) {
                    return Err(input(left, "subset requires sets"));
                }
                Ok((E::Subset(Box::new(a), Box::new(b)), Ty::Bool))
            }
            ("cardinality" | "exactlyOne" | "atMostOne", &[set]) => {
                let (value, ty) = self.lower(set, None, cx)?;
                if !matches!(ty, Ty::Set(_)) {
                    return Err(input(set, format!("{label} requires a set")));
                }
                let size = E::Length(Box::new(value));
                if label == "cardinality" {
                    return Ok((size, Ty::Nat));
                }
                let size = Box::new(size);
                let expr = if label == "exactlyOne" {
                    E::Eq(
                        size,
                        Box::new(E::Literal(core::Sort::Nat, core::Value::Nat(1))),
                    )
                } else {
                    E::Less(
                        size,
                        Box::new(E::Literal(core::Sort::Nat, core::Value::Nat(2))),
                    )
                };
                Ok((expr, Ty::Bool))
            }
            ("head" | "length", &[seq]) => {
                let (value, ty) = self.lower(seq, None, cx)?;
                let Ty::Seq(item, _) = ty else {
                    return Err(input(seq, "expected a sequence"));
                };
                if label == "head" {
                    Ok((E::Head(Box::new(value)), *item))
                } else {
                    Ok((E::Length(Box::new(value)), Ty::Nat))
                }
            }
            ("queueHasRoom", &[seq]) => {
                let (queue, ty) = self.lower(seq, None, cx)?;
                let Ty::Seq(_, cap) = ty else {
                    return Err(input(seq, "queueHasRoom requires a bounded sequence"));
                };
                Ok((E::QueueHasRoom(Box::new(queue), cap), Ty::Bool))
            }
            ("queueCanTake", &[seq, value, fifo]) => {
                let (queue, ty) = self.lower(seq, None, cx)?;
                let Ty::Seq(item, _) = ty else {
                    return Err(input(seq, "queueCanTake requires a bounded sequence"));
                };
                let value = self.lower(value, Some(&item), cx)?.0;
                let fifo = self.lower(fifo, Some(&Ty::Bool), cx)?.0;
                Ok((
                    E::QueueCanTake(Box::new(queue), Box::new(value), Box::new(fifo)),
                    Ty::Bool,
                ))
            }
            ("append" | "removeFirst", &[seq, value]) => {
                let (seq_expr, ty) = self.lower(seq, expected, cx)?;
                let Ty::Seq(item, bound) = &ty else {
                    return Err(input(seq, "expected a sequence"));
                };
                let value = self.lower(value, Some(item), cx)?.0;
                let result = if label == "append" {
                    E::Append(Box::new(seq_expr), Box::new(value), *bound)
                } else {
                    E::RemoveFirst(Box::new(seq_expr), Box::new(value))
                };
                Ok((result, ty))
            }
            ("acyclic", &[relation]) => {
                let (expr, ty) = self.lower(relation, None, cx)?;
                let valid = match ty {
                    Ty::Set(item) => match *item {
                        Ty::Tuple(fields) => {
                            matches!(fields.as_slice(), [a, b] if a == b && matches!(a, Ty::Atom(_)))
                        }
                        _ => false,
                    },
                    _ => false,
                };
                if !valid {
                    return Err(input(
                        relation,
                        "acyclic requires a homogeneous atom relation",
                    ));
                }
                Ok((E::Acyclic(Box::new(expr)), Ty::Bool))
            }
            ("allDistinct", maps) if !maps.is_empty() => {
                let mut domain = None;
                let mut expressions = Vec::with_capacity(maps.len());
                for &map in maps {
                    let (expr, ty) = self.lower(map, None, cx)?;
                    let Ty::Map(keys, _) = ty else {
                        return Err(input(map, "allDistinct requires total maps"));
                    };
                    if let Some(expected) = &domain {
                        if keys != *expected {
                            return Err(input(map, "allDistinct requires identical key domains"));
                        }
                    } else {
                        domain = Some(keys);
                    }
                    expressions.push(expr);
                }
                Ok((E::AllDistinct(expressions), Ty::Bool))
            }
            ("reachable", &[relation, vertex]) => {
                let (expr, ty) = self.lower(relation, None, cx)?;
                let Ty::Set(edges) = &ty else {
                    return Err(input(relation, "reachable requires a binary relation"));
                };
                let Ty::Tuple(fields) = edges.as_ref() else {
                    return Err(input(relation, "reachable requires a binary relation"));
                };
                let [a, b] = fields.as_slice() else {
                    return Err(input(relation, "reachable requires a binary relation"));
                };
                if a != b || !matches!(a, Ty::Atom(_)) {
                    return Err(input(
                        relation,
                        "reachable requires a homogeneous atom relation",
                    ));
                }
                let vertex = self.lower(vertex, Some(a), cx)?.0;
                Ok((
                    E::Reachable(Box::new(expr), Box::new(vertex)),
                    Ty::Set(Box::new(a.clone())),
                ))
            }
            ("always" | "eventually" | "strong_fair" | "weak_fair", _) => Err(unsupported(
                target,
                format!("{label} requires temporal checking"),
            )),
            // Every built-in is listed in BUILTIN_FUNCTIONS, which the variant-name rule
            // reads, so a name missing from it reports as unknown here and fails the
            // built-in test that calls each one.
            _ if BUILTIN_FUNCTIONS.contains(&label) => {
                Err(input(target, format!("wrong argument count for {label}")))
            }
            _ => Err(input(target, format!("unknown function {label}"))),
        }
    }
}

#[cfg(test)]
mod reference_tests {
    use super::BUILTIN_FUNCTIONS;

    const REFERENCE: &str = include_str!("../../../../../site/docs/built-in-functions.md");

    #[test]
    fn each_built_in_has_a_reference_entry_and_a_model_example() {
        for name in BUILTIN_FUNCTIONS {
            let call = format!("{name}(");
            let row = format!("| `{call}");
            let assumption = format!("| `assume {call}");
            assert!(
                REFERENCE.lines().any(|line| {
                    line.starts_with(row.as_str()) || line.starts_with(assumption.as_str())
                }),
                "{name} is missing from the built-in reference tables"
            );
            assert!(
                REFERENCE
                    .split("```text\n")
                    .skip(1)
                    .filter_map(|block| block.split_once("\n```").map(|(source, _)| source))
                    .any(|source| source.contains(&call)),
                "{name} is missing from the executable examples"
            );
        }
    }
}
