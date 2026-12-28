//! Constructors, variant tests and `match` over enums with payloads. Each lowers to
//! ordinary expressions over the enum's flattened atoms, so the core never sees a
//! payload.
//!
//! Choices among many atoms or payload values lower to a balanced tree of membership
//! tests against literal sets, ending in short chains of equality tests, so the
//! generated expression is logarithmic in depth and every literal set holds at most
//! half the domain.

use std::collections::BTreeSet;

/// Below this many cases, a choice is a chain of equality tests rather than halving.
const LINEAR_CASES: usize = 4;

use super::*;
use crate::elaborate::enums::{EnumShape, Field, digits, field_size, ordinal};

impl Lowerer<'_, '_> {
    /// The enum and variant a constructor names. Only variants that carry a payload
    /// are candidates, so a nullary label elsewhere does not make the call ambiguous;
    /// the expected type picks among several.
    fn find_constructor(
        &self,
        label: &str,
        node: Node<'_>,
        expected: Option<&Ty>,
    ) -> Result<Option<(String, usize)>, Diagnostic> {
        let declaring = |enum_name: &str, payload: bool| {
            self.declarations.enums[enum_name]
                .variants
                .iter()
                .position(|variant| variant.name == label && !variant.fields.is_empty() == payload)
        };
        if let Some(Ty::Atom(sort)) = expected
            && self.declarations.enums.contains_key(sort.as_str())
            && let Some(index) = declaring(sort, true)
        {
            return Ok(Some((sort.clone(), index)));
        }
        let mut found = self
            .declarations
            .enums
            .keys()
            .filter_map(|name| declaring(name, true).map(|index| ((*name).to_owned(), index)));
        let first = found.next();
        if first.is_some() && found.next().is_some() {
            return Err(input(
                node,
                format!("constructor {label} requires a type context"),
            ));
        }
        if first.is_none()
            && self
                .declarations
                .enums
                .keys()
                .any(|name| declaring(name, false).is_some())
        {
            return Err(input(
                node,
                format!("variant {label} carries no payload; write {label} without arguments"),
            ));
        }
        Ok(first)
    }

    /// Charge a generated choice's leaves, and the literal sets above them, against the
    /// elaboration work limit, so a large one cuts off instead of exhausting memory.
    fn charge(&mut self, leaves: usize, node: Node<'_>) -> Result<(), Diagnostic> {
        let cost =
            leaves.saturating_mul(usize::BITS as usize - leaves.leading_zeros() as usize + 1);
        match self.work_left.checked_sub(cost) {
            Some(left) => {
                self.work_left = left;
                Ok(())
            }
            None => Err(Diagnostic {
                kind: DiagnosticKind::Cutoff,
                message: "expression elaboration limit exceeded".to_owned(),
                span: node.span(),
            }),
        }
    }

    fn shape(&self, enum_name: &str) -> &EnumShape<'_> {
        &self.declarations.enums[enum_name]
    }

    fn field_ty(field: &Field) -> Ty {
        match field {
            Field::Bool => Ty::Bool,
            Field::Enum(name) => Ty::Atom(name.clone()),
        }
    }

    fn field_value(field: &Field, digit: usize) -> core::Value {
        match field {
            Field::Bool => core::Value::Bool(digit == 1),
            Field::Enum(name) => core::Value::Atom(Arc::from(name.as_str()), digit),
        }
    }

    fn field_literal(&self, field: &Field, digit: usize) -> core::Expr {
        core::Expr::Literal(
            Self::field_ty(field).sort(self.atoms),
            Self::field_value(field, digit),
        )
    }

    fn atom_literal(&self, enum_name: &str, index: usize) -> core::Expr {
        self.field_literal(&Field::Enum(enum_name.to_owned()), index)
    }

    fn domain_size(&self, field: &Field) -> usize {
        field_size(field, &self.declarations.enums)
    }

    /// Whether `value` is one of the `members` of `field`'s domain: an equality for one
    /// member, otherwise membership in the smaller of the set and its complement.
    fn member(&self, value: &core::Expr, field: &Field, members: &[usize]) -> core::Expr {
        use model_workbench_core::Expr as E;
        let size = self.domain_size(field);
        if let [single] = members {
            return E::Eq(
                Box::new(value.clone()),
                Box::new(self.field_literal(field, *single)),
            );
        }
        let chosen: BTreeSet<usize> = members.iter().copied().collect();
        // A full-domain test uses the empty complement, still evaluating
        // the operand so a partial expression can report its error.
        let complement = chosen.len() * 2 > size;
        let listed: BTreeSet<core::Value> = (0..size)
            .filter(|digit| chosen.contains(digit) != complement)
            .map(|digit| Self::field_value(field, digit))
            .collect();
        let item = Self::field_ty(field).sort(self.atoms);
        let test = E::Contains(
            Box::new(E::Literal(
                core::Sort::Set(Box::new(item)),
                core::Value::Set(listed),
            )),
            Box::new(value.clone()),
        );
        if complement {
            E::Not(Box::new(test))
        } else {
            test
        }
    }

    /// Choose among `cases`, one per value of `field` that `value` can take, by halving.
    fn split(
        &self,
        value: &core::Expr,
        field: &Field,
        mut cases: Vec<(usize, core::Expr)>,
    ) -> core::Expr {
        if cases.len() <= LINEAR_CASES {
            // A few cases are cheaper as equality tests than as set membership.
            let (_, last) = cases.pop().expect("at least one case");
            if cases.is_empty() && Self::literal_digit(value).is_none() {
                // Both arguments evaluate in the enclosing frame. The call
                // then returns only the second argument.
                return core::Expr::Call(
                    vec![value.clone(), last],
                    Arc::new(core::Expr::Read(core::Read::Binding(1))),
                );
            }
            return cases
                .into_iter()
                .rev()
                .fold(last, |otherwise, (digit, body)| {
                    core::Expr::If(
                        Box::new(self.member(value, field, &[digit])),
                        Box::new(body),
                        Box::new(otherwise),
                    )
                });
        }
        let right = cases.split_off(cases.len() / 2);
        let left: Vec<usize> = cases.iter().map(|(digit, _)| *digit).collect();
        core::Expr::If(
            Box::new(self.member(value, field, &left)),
            Box::new(self.split(value, field, cases)),
            Box::new(self.split(value, field, right)),
        )
    }

    /// The ordinal of a literal field value.
    fn literal_digit(expr: &core::Expr) -> Option<usize> {
        match expr {
            core::Expr::Literal(_, value) => match value.clone().into_kind() {
                core::ValueKind::Bool(value) => Some(usize::from(value)),
                core::ValueKind::Atom(_, index) => Some(index),
                _ => None,
            },
            _ => None,
        }
    }

    /// `At(e)`: the atom of variant `At` whose payload is `e`. Literal payloads fold to
    /// the atom, so a constructor is also a literal in a scenario binding.
    pub(super) fn construct(
        &mut self,
        label: &str,
        target: Node<'_>,
        args: &[Node<'_>],
        expected: Option<&Ty>,
        cx: &Context,
    ) -> Result<Option<Typed>, Diagnostic> {
        let Some((enum_name, index)) = self.find_constructor(label, target, expected)? else {
            return Ok(None);
        };
        let variant = &self.shape(&enum_name).variants[index];
        let (fields, first) = (variant.fields.clone(), variant.first);
        if fields.len() != args.len() {
            return Err(input(
                target,
                format!("variant {label} expects {}", fields_count(fields.len())),
            ));
        }
        let arguments = fields
            .iter()
            .zip(args)
            .map(|(field, arg)| {
                self.lower(*arg, Some(&Self::field_ty(field)), cx)
                    .map(|(expr, _)| expr)
            })
            .collect::<Result<Vec<_>, _>>()?;
        #[cfg(feature = "branch-observation-study")]
        super::super::branch_observation::reject_observed_literal_fold(&arguments, target)?;
        let ty = Ty::Atom(enum_name.clone());
        let literal_digits: Option<Vec<usize>> =
            arguments.iter().map(Self::literal_digit).collect();
        if let Some(digits) = literal_digits {
            let atom = first + ordinal(&fields, &digits, &self.declarations.enums);
            return Ok(Some((self.atom_literal(&enum_name, atom), ty)));
        }
        if cx.phase == Phase::Literal {
            return Err(input(target, "scenario bindings require literal values"));
        }
        let count = self.shape(&enum_name).variants[index].count;
        self.charge(count, target)?;
        let tree = if fields.iter().any(|field| self.domain_size(field) == 1) {
            // Evaluate even the singleton arguments, without adding a layer
            // of expression nesting for each one.
            let bindings: Vec<_> = (0..arguments.len())
                .map(|index| core::Expr::Read(core::Read::Binding(index)))
                .collect();
            let body = self.choose_atom(&enum_name, first, &fields, &bindings, &mut Vec::new());
            core::Expr::Call(arguments, Arc::new(body))
        } else {
            self.choose_atom(&enum_name, first, &fields, &arguments, &mut Vec::new())
        };
        Ok(Some((tree, ty)))
    }

    /// Branch on each argument in turn; a leaf is the atom with the chosen fields.
    fn choose_atom(
        &self,
        enum_name: &str,
        first: usize,
        fields: &[Field],
        arguments: &[core::Expr],
        chosen: &mut Vec<usize>,
    ) -> core::Expr {
        let position = chosen.len();
        if position == fields.len() {
            let atom = first + ordinal(fields, chosen, &self.declarations.enums);
            return self.atom_literal(enum_name, atom);
        }
        let field = &fields[position];
        if self.domain_size(field) == 1 {
            chosen.push(0);
            let body = self.choose_atom(enum_name, first, fields, arguments, chosen);
            chosen.pop();
            return body;
        }
        let cases = (0..self.domain_size(field))
            .map(|digit| {
                chosen.push(digit);
                let branch = self.choose_atom(enum_name, first, fields, arguments, chosen);
                chosen.pop();
                (digit, branch)
            })
            .collect();
        self.split(&arguments[position], field, cases)
    }

    /// `c is At`: whether `c` is one of variant `At`'s atoms.
    pub(super) fn is_variant(
        &mut self,
        value: Node<'_>,
        variant: Node<'_>,
        cx: &Context,
    ) -> Result<Typed, Diagnostic> {
        let (value_expr, ty) = self.lower(value, None, cx)?;
        let enum_name = self.enum_of(&ty, value)?;
        let label = word(variant);
        let Some(found) = self.shape(&enum_name).variant(label) else {
            return Err(input(
                variant,
                format!("enum {enum_name} has no variant {label}"),
            ));
        };
        let atoms: Vec<usize> = (found.first..found.first + found.count).collect();
        let test = self.member(&value_expr, &Field::Enum(enum_name), &atoms);
        Ok((test, Ty::Bool))
    }

    fn enum_of(&self, ty: &Ty, node: Node<'_>) -> Result<String, Diagnostic> {
        match ty {
            Ty::Atom(name) if self.declarations.enums.contains_key(name.as_str()) => {
                Ok(name.clone())
            }
            _ => Err(input(node, format!("expected an enum, found {ty:?}"))),
        }
    }

    /// `match c { NoCursor => e1, At(p) => e2 }`: a balanced choice over `c`'s atoms. A
    /// payload arm is elaborated once per payload value, with its names fixed to that
    /// value's fields, so no expression can read a payload that is absent.
    pub(super) fn match_variants(
        &mut self,
        node: Node<'_>,
        scrutinee: Node<'_>,
        arms: Node<'_>,
        expected: Option<&Ty>,
        cx: &Context,
    ) -> Result<Typed, Diagnostic> {
        if cx.phase == Phase::Literal {
            return Err(input(node, "scenario bindings require literal values"));
        }
        let (value, ty) = self.lower(scrutinee, None, cx)?;
        let enum_name = self.enum_of(&ty, scrutinee)?;
        let arms = super::super::list(arms, "arms");
        // Check every arm's shape before elaborating any body.
        let mut covered = vec![false; self.shape(&enum_name).variants.len()];
        let mut plans = Vec::new();
        for arm in &arms {
            let parts = kids(*arm);
            let label_node = parts.at(0);
            let label = word(label_node);
            let shape = self.shape(&enum_name);
            let Some(index) = shape.variants.iter().position(|v| v.name == label) else {
                return Err(input(
                    label_node,
                    format!("enum {enum_name} has no variant {label}"),
                ));
            };
            if std::mem::replace(&mut covered[index], true) {
                return Err(input(
                    label_node,
                    format!("variant {label} is matched twice"),
                ));
            }
            let fields = shape.variants[index].fields.clone();
            let (first, count) = (shape.variants[index].first, shape.variants[index].count);
            let binders: Vec<Node<'_>> = if parts.len() == 4 {
                super::super::list(parts.at(1), "names")
            } else {
                Vec::new()
            };
            if binders.len() != fields.len() {
                return Err(input(
                    label_node,
                    format!(
                        "variant {label} carries {}, the arm names {}",
                        fields_count(fields.len()),
                        binders.len()
                    ),
                ));
            }
            let mut seen = BTreeSet::new();
            for binder in &binders {
                let name = word(*binder);
                if !seen.insert(name) {
                    return Err(input(*binder, format!("duplicate name {name}")));
                }
                // A state variable keeps its primed form, which the arm name could
                // not hide, so neither it nor a constant may be reused here.
                if self
                    .variables
                    .iter()
                    .chain(&self.constants)
                    .any(|(n, _)| n == name)
                    || self
                        .declarations
                        .variables
                        .iter()
                        .any(|(n, _)| word(*n) == name)
                {
                    return Err(input(
                        *binder,
                        format!("match name {name} hides a constant or state variable"),
                    ));
                }
            }
            plans.push((parts.at(parts.len() - 1), binders, fields, first, count));
        }
        let missing: Vec<&str> = self
            .shape(&enum_name)
            .variants
            .iter()
            .zip(&covered)
            .filter(|(_, covered)| !**covered)
            .map(|(variant, _)| variant.name)
            .collect();
        if !missing.is_empty() {
            return Err(input(
                node,
                format!("match on {enum_name} does not cover {}", missing.join(", ")),
            ));
        }
        let arm_context = |lowerer: &Self, binders: &[Node<'_>], fields: &[Field], atom: usize| {
            let mut nested = cx.clone();
            for ((binder, field), digit) in
                binders
                    .iter()
                    .zip(fields)
                    .zip(digits(fields, atom, &lowerer.declarations.enums))
            {
                nested.fixed.push(Fixed {
                    name: word(*binder).to_owned(),
                    value: lowerer.field_literal(field, digit),
                    ty: Self::field_ty(field),
                    depth: cx.bindings.len(),
                });
            }
            nested
        };
        // Without an expected type, the first arm that types on its own sets it, as an
        // `if` takes its type from either branch.
        let mut result_ty = expected.cloned();
        if result_ty.is_none() {
            let mut first_error = None;
            for (body, binders, fields, _, _) in &plans {
                let nested = arm_context(self, binders, fields, 0);
                match self.lower(*body, None, &nested) {
                    Ok((_, ty)) => {
                        result_ty = Some(ty);
                        break;
                    }
                    Err(error) if error.kind == DiagnosticKind::Cutoff => return Err(error),
                    Err(error) => {
                        first_error.get_or_insert(error);
                    }
                }
            }
            if result_ty.is_none() {
                return Err(first_error.expect("an enum has at least one variant"));
            }
        }
        let result_ty = result_ty.expect("set above");
        let domain = self.shape(&enum_name).atoms.len();
        self.charge(domain, node)?;
        let mut cases = Vec::new();
        #[cfg(feature = "branch-observation-study")]
        let observe =
            self.select_branch_arms(node, super::super::BranchKind::Match, plans.len())?;
        for (arm, (body, binders, fields, first, count)) in (0..).zip(&plans) {
            #[cfg(not(feature = "branch-observation-study"))]
            let _: usize = arm;
            for atom in 0..*count {
                let nested = arm_context(self, binders, fields, atom);
                let (lowered, _) = self.lower(*body, Some(&result_ty), &nested)?;
                #[cfg(feature = "branch-observation-study")]
                let lowered = if let Some(site) = observe {
                    core::Expr::ObserveBranch(site, arm as u8, Box::new(lowered))
                } else {
                    lowered
                };
                cases.push((first + atom, lowered));
            }
        }
        cases.sort_by_key(|(atom, _)| *atom);
        #[cfg(feature = "branch-observation-study")]
        if domain == 1 {
            super::super::branch_observation::reject_observed_literal_fold(
                std::slice::from_ref(&value),
                scrutinee,
            )?;
        }
        Ok((
            self.split(&value, &Field::Enum(enum_name), cases),
            result_ty,
        ))
    }
}

fn fields_count(count: usize) -> String {
    if count == 1 {
        "1 payload field".to_owned()
    } else {
        format!("{count} payload fields")
    }
}
