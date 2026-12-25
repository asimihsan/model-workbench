//! Certified joint participant rows for the experimental safety traversal.
use std::collections::HashSet;

use super::{CheckedTemplate, Query, State, Step};
use crate::{Diagnostic, Expr, Meter, Sort, Value, ValueRef};

#[derive(Clone, Copy)]
enum Field {
    Global(u64),
    Map(u64),
    Set,
}

pub(super) struct Plan {
    size: usize,
    fields: Vec<Field>,
}

#[derive(PartialEq, Eq, Hash)]
struct Key {
    global: u64,
    rows: Box<[u64]>,
}

impl Plan {
    pub(super) fn certify(
        template: &CheckedTemplate,
        query: &Query,
        sort: &str,
        meter: &Meter,
    ) -> Result<Self, Diagnostic> {
        let Query::Invariant(invariant) = query else {
            return unsupported();
        };
        let Some(&size @ 2..=32) = template.scope.get(sort) else {
            return unsupported();
        };
        let mut fields = Vec::with_capacity(template.variables.len());
        let (mut global_width, mut local_width) = (1_u64, 1_u64);
        for variable in &template.variables {
            meter.charge()?;
            let field = match variable {
                Sort::Map(key, value) if participant(key, sort) => Field::Map(width(value, sort)?),
                Sort::Set(item) if participant(item, sort) => Field::Set,
                global => Field::Global(width(global, sort)?),
            };
            let (product, radix) = match field {
                Field::Global(radix) => (&mut global_width, radix),
                Field::Map(radix) => (&mut local_width, radix),
                Field::Set => (&mut local_width, 2),
            };
            *product = product.checked_mul(radix).ok_or(Diagnostic::InvalidRead)?;
            fields.push(field);
        }
        if !fields
            .iter()
            .any(|field| matches!(field, Field::Map(_) | Field::Set))
        {
            return unsupported();
        }

        for (kind, value) in template
            .static_part
            .sorts
            .iter()
            .zip(&template.static_part.fixed)
        {
            meter.charge()?;
            if value.is_none() {
                return unsupported();
            }
            width(kind, sort)?;
        }
        certify_expr(&template.init, sort, meter, 0)?;
        certify_expr(invariant, sort, meter, 0)?;
        for action in &template.actions {
            meter.charge()?;
            for parameter in &action.parameters {
                meter.charge()?;
                if !scalar(parameter) {
                    return unsupported();
                }
            }
            match &action.step {
                Step::Update { guard, writes } => {
                    certify_expr(guard, sort, meter, 0)?;
                    for (_, value) in writes {
                        certify_expr(value, sort, meter, 0)?;
                    }
                }
                Step::Relation(relation) => certify_expr(relation, sort, meter, 0)?,
            }
        }
        Ok(Self { size, fields })
    }

    pub(super) fn membership(&self) -> impl FnMut(&State, &Meter) -> Result<bool, Diagnostic> {
        let mut seen = HashSet::new();
        move |state, meter| Ok(seen.insert(self.key(state, meter)?))
    }

    fn key(&self, state: &State, meter: &Meter) -> Result<Key, Diagnostic> {
        let mut rows = vec![0; self.size];
        let mut global = 0;
        for (field, value) in self.fields.iter().zip(state) {
            meter.charge()?;
            match (field, value.kind()) {
                (Field::Global(radix), _) => {
                    global = global * radix + scalar_value(value)?;
                }
                (Field::Map(radix), ValueRef::Map(map)) => {
                    for (key, value) in map.iter() {
                        meter.charge()?;
                        let row = &mut rows[atom_index(key)?];
                        *row = *row * radix + scalar_value(value)?;
                    }
                }
                (Field::Set, ValueRef::Set(set)) => {
                    for row in &mut rows {
                        meter.charge()?;
                        *row *= 2;
                    }
                    for atom in set.iter() {
                        meter.charge()?;
                        rows[atom_index(atom)?] += 1;
                    }
                }
                _ => return Err(Diagnostic::TypeMismatch),
            }
        }
        // Prepay deterministic sort and key hashing work for the bounded row.
        let sort_work = (self.size * (1 + self.size.ilog2() as usize)) as u64;
        if !meter.try_charge(sort_work) {
            return Err(Diagnostic::WorkLimit);
        }
        rows.sort_unstable();
        Ok(Key {
            global,
            rows: rows.into_boxed_slice(),
        })
    }
}

fn unsupported<T>() -> Result<T, Diagnostic> {
    Err(Diagnostic::InvalidRead)
}

fn participant(sort: &Sort, name: &str) -> bool {
    matches!(sort, Sort::Atom { name: domain, .. } if domain.as_ref() == name)
}

fn scalar(sort: &Sort) -> bool {
    matches!(sort, Sort::Bool | Sort::Atom { .. })
}

fn width(sort: &Sort, name: &str) -> Result<u64, Diagnostic> {
    if !scalar(sort) || participant(sort, name) {
        return unsupported();
    }
    Ok(sort.width()? as u64)
}

fn atom_index(value: &Value) -> Result<usize, Diagnostic> {
    match value.kind() {
        ValueRef::Atom(_, index) => Ok(index),
        _ => Err(Diagnostic::TypeMismatch),
    }
}

fn scalar_value(value: &Value) -> Result<u64, Diagnostic> {
    match value.kind() {
        ValueRef::Bool(value) => Ok(u64::from(value)),
        ValueRef::Atom(_, index) => Ok(index as u64),
        _ => Err(Diagnostic::TypeMismatch),
    }
}

/// Only allow operations that commute with one global rename. Empty set
/// literals contain no distinguished atoms. Set construction is restricted
/// to the bounded participant sort. Reject tabulation and other operations
/// that could fail in a short-circuited branch of a permuted valuation.
pub(super) fn certify_expr(
    expr: &Expr,
    sort: &str,
    meter: &Meter,
    depth: usize,
) -> Result<(), Diagnostic> {
    meter.charge()?;
    if depth >= 32 {
        return unsupported();
    }
    use Expr::*;
    let check = |expr: &Expr| certify_expr(expr, sort, meter, depth + 1);
    match expr {
        Literal(kind, _) if scalar(kind) && !participant(kind, sort) => Ok(()),
        Literal(Sort::Set(item), value)
            if participant(item, sort)
                && matches!(value.kind(), ValueRef::Set(set) if set.iter().next().is_none()) =>
        {
            Ok(())
        }
        Read(_) => Ok(()),
        Not(inner) => check(inner),
        All(kind, inner) | Any(kind, inner) if scalar(kind) => check(inner),
        And(args) | Or(args) => args.iter().try_for_each(check),
        MakeSet(item, args) if participant(item, sort) => args.iter().try_for_each(check),
        Eq(left, right)
        | Union(left, right)
        | Subset(left, right)
        | Get(left, right)
        | Contains(left, right)
        | Insert(left, right) => {
            check(left)?;
            check(right)
        }
        If(first, second, third) | Put(first, second, third) => {
            check(first)?;
            check(second)?;
            check(third)
        }
        Call(args, body) => {
            args.iter().try_for_each(check)?;
            check(body)
        }
        _ => unsupported(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use proptest::prelude::*;

    use super::*;

    type Local = (u8, bool);

    fn state(rows: &[Local], global: bool) -> State {
        let atom = |index| Value::Atom(Arc::from("Participant"), index);
        vec![
            Value::Map(
                rows.iter()
                    .enumerate()
                    .map(|(index, (phase, _))| {
                        (
                            atom(index),
                            Value::Atom(Arc::from("Phase"), usize::from(*phase)),
                        )
                    })
                    .collect(),
            ),
            Value::Bool(global),
            Value::Set(
                rows.iter()
                    .enumerate()
                    .filter(|(_, (_, set))| *set)
                    .map(|(index, _)| atom(index))
                    .collect(),
            ),
        ]
    }

    fn equivalent(left: &mut [Local], other: &[Local], offset: usize) -> bool {
        if offset == left.len() {
            return left == other;
        }
        (offset..left.len()).any(|index| {
            left.swap(offset, index);
            let equal = equivalent(left, other, offset + 1);
            left.swap(offset, index);
            equal
        })
    }

    proptest! {
        #[test]
        fn key_matches_every_bounded_joint_rename(
            (mut left, right, shift, left_global, right_global) in (2_usize..=4).prop_flat_map(|size| (
                prop::collection::vec((0_u8..3, any::<bool>()), size),
                prop::collection::vec((0_u8..3, any::<bool>()), size),
                0..size,
                any::<bool>(),
                any::<bool>(),
            )),
        ) {
            let plan = Plan { size: left.len(), fields: vec![Field::Map(3), Field::Global(2), Field::Set] };
            let meter = Meter::new(None);
            let reference = plan.key(&state(&left, left_global), &meter).unwrap();
            let other = plan.key(&state(&right, right_global), &meter).unwrap();
            let match_by_permutation = equivalent(&mut left, &right, 0);
            prop_assert_eq!(reference == other, left_global == right_global && match_by_permutation);

            left.rotate_left(shift);
            prop_assert!(reference == plan.key(&state(&left, left_global), &meter).unwrap());
        }
    }

    #[test]
    fn distinguished_atoms_are_refused_even_in_a_helper() {
        let value = Expr::Literal(
            Sort::Atom {
                name: Arc::from("Participant"),
                size: 2,
            },
            Value::Atom(Arc::from("Participant"), 0),
        );
        let expr = Expr::Call(Vec::new(), Arc::new(value));
        assert_eq!(
            certify_expr(&expr, "Participant", &Meter::new(None), 0),
            Err(Diagnostic::InvalidRead)
        );
    }

    #[test]
    fn a_cutoff_does_not_admit_a_partially_built_key() {
        let plan = Plan {
            size: 2,
            fields: vec![Field::Map(3), Field::Global(2), Field::Set],
        };
        let concrete = state(&[(1, true), (0, false)], true);
        let meter = Meter::new(None);
        let mut membership = plan.membership();
        assert!(membership(&concrete, &meter).unwrap());

        let mut membership = plan.membership();
        let insufficient = Meter::new(Some(meter.work() - 1));
        assert_eq!(
            membership(&concrete, &insufficient),
            Err(Diagnostic::WorkLimit)
        );
        let exact = Meter::new(Some(meter.work()));
        assert!(membership(&concrete, &exact).unwrap());
        assert!(!membership(&concrete, &Meter::new(None)).unwrap());
    }
}
