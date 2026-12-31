//! Exact canonical keys for fixed atom classes in ordered state data.
//!
//! A partition describes candidate atom permutations. Constructing a key
//! establishes orbit membership within that partition. A separate model
//! certificate is needed before admitting representatives during search.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::{CheckedTemplate, State};
use crate::{Diagnostic, Meter, Sort, Value, ValueRef};
mod certified;
mod coupled_certificate;
mod equivariance;
mod execution_plan;
mod projected_classes;
mod traversal;
pub use equivariance::{CoupledSafetyStudy, OrderedAtomSwap, OrderedEquivariance};

const MAX_AXIS: usize = 32;
const MAX_AXES: usize = 16;
const MAX_KEY_WORDS: usize = 16_384;
const MAX_DEPTH: usize = 32;

/// Atoms can be permuted only with atoms of the same sort and class.
/// Give a distinguished atom its own class.
pub struct OrderedAtomPartition<'a> {
    pub sort: &'a str,
    pub classes: &'a [u8],
}

pub struct OrderedOrbitPlan<'a> {
    fields: &'a [Sort],
    axes: BTreeMap<Arc<str>, Axis>,
}

#[derive(Debug, Eq, PartialEq, Hash)]
pub struct OrderedOrbitKey(Vec<u32>);

struct Axis {
    class: Vec<usize>,
    choices: Vec<Vec<u32>>,
}

struct Rename<'a> {
    axis: &'a Axis,
    image: Vec<Option<u32>>,
    next: Vec<usize>,
}

impl CheckedTemplate {
    /// Registration saw only field kinds supported by ordered keys. This
    /// cannot certify size, depth, a partition or any exchange of identities.
    pub fn has_ordered_field_kinds(&self) -> bool {
        self.ordered_field_kinds
    }

    /// Prepare an orbit key experiment for scalar, record and sequence state.
    /// The partition is a proposed symmetry, independent of the model's actions.
    pub fn ordered_orbit_plan(
        &self,
        partitions: &[OrderedAtomPartition<'_>],
        meter: &Meter,
    ) -> Result<OrderedOrbitPlan<'_>, Diagnostic> {
        if partitions.len() > MAX_AXES {
            return Err(Diagnostic::InvalidRead);
        }
        let mut axes = BTreeMap::new();
        for partition in partitions {
            meter.charge()?;
            let (name, &width) = self
                .scope
                .get_key_value(partition.sort)
                .ok_or(Diagnostic::InvalidRead)?;
            if width > MAX_AXIS || partition.classes.len() != width || axes.contains_key(name) {
                return Err(Diagnostic::InvalidRead);
            }
            axes.insert(Arc::clone(name), Axis::build(partition.classes, meter)?);
        }
        self.variables
            .iter()
            .try_fold(0, |size, sort| checked_size(size, words(sort, meter, 0)?))?;
        Ok(OrderedOrbitPlan {
            fields: &self.variables,
            axes,
        })
    }
}

impl Axis {
    fn build(classes: &[u8], meter: &Meter) -> Result<Self, Diagnostic> {
        let mut identifiers = BTreeMap::new();
        let mut class = Vec::new();
        let mut choices: Vec<Vec<u32>> = Vec::new();
        for (ordinal, label) in classes.iter().copied().enumerate() {
            meter.charge()?;
            let next = choices.len();
            let slot = *identifiers.entry(label).or_insert_with(|| {
                choices.push(Vec::new());
                next
            });
            choices[slot].push(ordinal as u32);
            class.push(slot);
        }
        Ok(Self { class, choices })
    }
}

impl Rename<'_> {
    fn ordinal(&mut self, original: usize) -> Result<u32, Diagnostic> {
        let class = *self
            .axis
            .class
            .get(original)
            .ok_or(Diagnostic::InvalidLiteral)?;
        let stored = &mut self.image[original];
        if let Some(image) = stored {
            return Ok(*image);
        }
        // Greedily choosing the least unused ordinal is canonical because
        // the ordering of records and sequences is fixed by the state.
        let next = &mut self.next[class];
        let image = self.axis.choices[class][*next];
        *next += 1;
        *stored = Some(image);
        Ok(image)
    }
}

#[derive(Clone, Copy)]
struct Swap<'a> {
    sort: &'a str,
    first: usize,
    second: usize,
}

impl Swap<'_> {
    fn value(self, value: &Value, meter: &Meter) -> Result<Value, Diagnostic> {
        rename_value(value, meter, &|sort, ordinal| {
            if sort == self.sort && ordinal == self.first {
                self.second
            } else if sort == self.sort && ordinal == self.second {
                self.first
            } else {
                ordinal
            }
        })
    }
}

fn rename_values(
    values: &[Value],
    meter: &Meter,
    image: &impl Fn(&str, usize) -> usize,
) -> Result<Vec<Value>, Diagnostic> {
    meter.charge()?;
    values
        .iter()
        .map(|value| rename_value(value, meter, image))
        .collect()
}

fn rename_value(
    value: &Value,
    meter: &Meter,
    image: &impl Fn(&str, usize) -> usize,
) -> Result<Value, Diagnostic> {
    meter.charge()?;
    match value.kind() {
        ValueRef::Atom(name, ordinal) => {
            let renamed = image(name.as_ref(), ordinal);
            Ok(Value::Atom(name.clone(), renamed))
        }
        ValueRef::Bool(_) => Ok(value.clone()),
        ValueRef::Record(values) => Ok(Value::Record(rename_values(values, meter, image)?)),
        ValueRef::Seq(values) => Ok(Value::Seq(rename_values(values, meter, image)?)),
        _ => Err(Diagnostic::InvalidRead),
    }
}

impl OrderedOrbitPlan<'_> {
    fn generators(&self) -> impl Iterator<Item = Swap<'_>> {
        self.axes.iter().flat_map(|(sort, axis)| {
            axis.choices.iter().flat_map(move |ordinals| {
                ordinals.windows(2).map(move |pair| Swap {
                    sort,
                    first: pair[0] as usize,
                    second: pair[1] as usize,
                })
            })
        })
    }

    /// Compute a key with one consistent renaming per sort across the whole
    /// state. Compare keys only from the same plan.
    pub fn key(&self, state: &[Value], meter: &Meter) -> Result<OrderedOrbitKey, Diagnostic> {
        if state.len() != self.fields.len() {
            return Err(Diagnostic::InvalidLiteral);
        }
        self.key_fields(self.fields.iter().zip(state), meter)
    }

    fn key_on_slots(
        &self,
        state: &State,
        slots: &BTreeSet<usize>,
        meter: &Meter,
    ) -> Result<OrderedOrbitKey, Diagnostic> {
        self.key_fields(
            slots.iter().map(|&slot| (&self.fields[slot], &state[slot])),
            meter,
        )
    }

    fn key_fields<'s>(
        &self,
        fields: impl Iterator<Item = (&'s Sort, &'s Value)>,
        meter: &Meter,
    ) -> Result<OrderedOrbitKey, Diagnostic> {
        let mut renames = BTreeMap::new();
        for (name, axis) in &self.axes {
            if !meter.try_charge((1 + axis.class.len() + axis.choices.len()) as u64) {
                return Err(Diagnostic::WorkLimit);
            }
            renames.insert(
                name.as_ref(),
                Rename {
                    axis,
                    image: vec![None; axis.class.len()],
                    next: vec![0; axis.choices.len()],
                },
            );
        }
        let mut key = Vec::new();
        for (field, value) in fields {
            encode(field, value, &mut renames, &mut key, meter)?;
        }
        Ok(OrderedOrbitKey(key))
    }
}

fn checked_size(left: usize, right: usize) -> Result<usize, Diagnostic> {
    left.checked_add(right)
        .filter(|size| *size <= MAX_KEY_WORDS)
        .ok_or(Diagnostic::StateLimit)
}

fn words(field: &Sort, meter: &Meter, depth: usize) -> Result<usize, Diagnostic> {
    meter.charge()?;
    if depth == MAX_DEPTH {
        return Err(Diagnostic::StateLimit);
    }
    match field {
        Sort::Bool | Sort::Atom { .. } => Ok(1),
        Sort::Record(fields) => fields.iter().try_fold(0, |sum, field| {
            checked_size(sum, words(field, meter, depth + 1)?)
        }),
        Sort::Seq(item, capacity) => {
            let item = words(item, meter, depth + 1)?;
            if *capacity > MAX_KEY_WORDS {
                return Err(Diagnostic::StateLimit);
            }
            checked_size(1, capacity.checked_mul(item).ok_or(Diagnostic::StateLimit)?)
        }
        Sort::Set(_) | Sort::Map(_, _) | Sort::Nat => Err(Diagnostic::InvalidRead),
    }
}

fn encode(
    field: &Sort,
    value: &Value,
    renames: &mut BTreeMap<&str, Rename<'_>>,
    output: &mut Vec<u32>,
    meter: &Meter,
) -> Result<(), Diagnostic> {
    meter.charge()?;
    match (field, value.kind()) {
        (Sort::Bool, ValueRef::Bool(value)) => output.push(u32::from(value)),
        (Sort::Atom { name: domain, size }, ValueRef::Atom(name, ordinal))
            if domain == name && ordinal < *size =>
        {
            let canonical = if let Some(rename) = renames.get_mut(domain.as_ref()) {
                rename.ordinal(ordinal)?
            } else {
                u32::try_from(ordinal).map_err(|_| Diagnostic::StateLimit)?
            };
            output.push(canonical);
        }
        (Sort::Record(fields), ValueRef::Record(entries)) if fields.len() == entries.len() => {
            for (field, value) in fields.iter().zip(entries) {
                encode(field, value, renames, output, meter)?;
            }
        }
        (Sort::Seq(item, capacity), ValueRef::Seq(entries)) if entries.len() <= *capacity => {
            output.push(entries.len() as u32);
            for value in entries {
                encode(item, value, renames, output, meter)?;
            }
        }
        _ => return Err(Diagnostic::InvalidLiteral),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::{Expr, Template};

    type Tuple = (u8, u8);

    fn atom_sort(name: &str, size: usize) -> Sort {
        Sort::Atom {
            name: name.into(),
            size,
        }
    }

    fn template() -> CheckedTemplate {
        let pair = Sort::Record(vec![atom_sort("From", 4), atom_sort("To", 3)]);
        Template {
            constants: vec![],
            variables: vec![Sort::Seq(Box::new(pair.clone()), 3), pair],
            facts: vec![],
            init: Expr::Literal(Sort::Bool, Value::Bool(true)),
            actions: vec![],
        }
        .check()
        .unwrap()
    }

    fn state(queue: &[Tuple], marker: Tuple) -> Vec<Value> {
        let value = |(from, to)| {
            Value::Record(vec![
                Value::Atom("From".into(), from as usize),
                Value::Atom("To".into(), to as usize),
            ])
        };
        vec![
            Value::Seq(queue.iter().copied().map(value).collect()),
            value(marker),
        ]
    }

    fn plan(template: &CheckedTemplate) -> OrderedOrbitPlan<'_> {
        template
            .ordered_orbit_plan(
                &[
                    OrderedAtomPartition {
                        sort: "From",
                        classes: &[0, 1, 1, 1],
                    },
                    OrderedAtomPartition {
                        sort: "To",
                        classes: &[7, 7, 8],
                    },
                ],
                &Meter::new(None),
            )
            .unwrap()
    }

    fn independent_minimum(queue: &[Tuple], marker: Tuple) -> Vec<u32> {
        let mut best = None;
        // Enumerate the full direct product of the allowed permutations.
        // The oracle does not use first occurrence or the plan's classes.
        for first in 1..4 {
            for second in 1..4 {
                if first == second {
                    continue;
                }
                let from_map = [0, first, second, 6 - first - second];
                for to_map in [[0, 1, 2], [1, 0, 2]] {
                    let mut renamed = vec![queue.len() as u32];
                    for &(from, to) in queue.iter().chain(std::iter::once(&marker)) {
                        renamed.extend([from_map[from as usize], to_map[to as usize]]);
                    }
                    if best.as_ref().is_none_or(|current| renamed < *current) {
                        best = Some(renamed);
                    }
                }
            }
        }
        best.unwrap()
    }

    fn tuples() -> impl Strategy<Value = Tuple> {
        (0_u8..4, 0_u8..3)
    }

    proptest! {
        #[test]
        fn ordered_keys_match_every_allowed_two_sort_permutation(
            queue in prop::collection::vec(tuples(), 0..=3),
            marker in tuples(),
        ) {
            let template = template();
            let key_plan = plan(&template);
            let meter = Meter::new(None);
            let source = state(&queue, marker);
            let key = key_plan.key(&source, &meter).unwrap();
            prop_assert_eq!(&key.0, &independent_minimum(&queue, marker));

            // The omitted queue may contain earlier occurrences of either
            // atom. They must have no effect on the retained marker's key.
            let retained = key_plan
                .key_on_slots(&source, &BTreeSet::from([1]), &Meter::new(None))
                .unwrap();
            prop_assert_eq!(&retained.0, &independent_minimum(&[], marker)[1..]);

            let work = meter.work();
            let exact = key_plan.key(&source, &Meter::new(Some(work))).unwrap();
            prop_assert_eq!(key, exact);
            let before = key_plan.key(&source, &Meter::new(Some(work - 1))).unwrap_err();
            prop_assert_eq!(before, Diagnostic::WorkLimit);
        }
    }

    #[test]
    fn ordered_keys_preserve_fixed_atoms_queue_order_and_cross_field_aliases() {
        let template = template();
        let plan = plan(&template);
        let meter = Meter::new(None);
        let left = state(&[(0, 0), (1, 2)], (1, 0));
        let renamed = state(&[(0, 1), (3, 2)], (3, 1));
        assert_eq!(plan.key(&left, &meter), plan.key(&renamed, &meter));
        for different in [
            state(&[(1, 2), (0, 0)], (1, 0)),
            state(&[(0, 0), (1, 2)], (2, 0)),
            state(&[(0, 0), (1, 2)], (1, 2)),
        ] {
            assert_ne!(plan.key(&left, &meter), plan.key(&different, &meter));
        }
        assert!(matches!(
            plan.key(&state(&[(4, 0)], (0, 0)), &meter),
            Err(Diagnostic::InvalidLiteral),
        ));
    }

    #[test]
    fn registration_hint_neither_prunes_scope_checks_nor_certifies_a_key() {
        use crate::{Action, Step};
        let predicate = Expr::Literal(Sort::Bool, Value::Bool(true));
        let model = Template {
            constants: vec![],
            variables: vec![atom_sort("User", 2)],
            facts: vec![],
            init: predicate.clone(),
            actions: vec![Action {
                name: "stay".into(),
                parameters: vec![Sort::Set(Box::new(atom_sort("User", 2)))],
                step: Step::Update {
                    guard: predicate,
                    writes: vec![],
                },
            }],
        };
        assert!(model.clone().check().unwrap().has_ordered_field_kinds());
        let mut conflicting = model.clone();
        let set = Sort::Set(Box::new(atom_sort("User", 3)));
        conflicting.variables.push(Sort::Seq(Box::new(set), 0));
        assert!(matches!(
            conflicting.check(),
            Err(Diagnostic::ConflictingScope)
        ));

        let mut deep = model;
        deep.variables
            .push((0..MAX_DEPTH).fold(Sort::Bool, |sort, _| Sort::Seq(Box::new(sort), 0)));
        let checked = deep.check().unwrap();
        assert!(checked.has_ordered_field_kinds());
        assert!(matches!(
            checked.ordered_orbit_plan(&[], &Meter::new(None)),
            Err(Diagnostic::StateLimit)
        ));
    }

    #[test]
    fn ordered_key_planning_rejects_wrong_partitions_and_unordered_state() {
        let template = template();
        let meter = Meter::new(None);
        for partitions in [
            vec![OrderedAtomPartition {
                sort: "Unknown",
                classes: &[0],
            }],
            vec![OrderedAtomPartition {
                sort: "From",
                classes: &[0, 1, 1],
            }],
            vec![
                OrderedAtomPartition {
                    sort: "To",
                    classes: &[0, 1, 1],
                },
                OrderedAtomPartition {
                    sort: "To",
                    classes: &[0, 0, 1],
                },
            ],
        ] {
            assert!(matches!(
                template.ordered_orbit_plan(&partitions, &meter),
                Err(Diagnostic::InvalidRead),
            ));
        }
        let set_model = Template {
            constants: vec![],
            variables: vec![Sort::Set(Box::new(atom_sort("Node", 3)))],
            facts: vec![],
            init: Expr::Literal(Sort::Bool, Value::Bool(true)),
            actions: vec![],
        }
        .check()
        .unwrap();
        assert!(!set_model.has_ordered_field_kinds());
        assert!(matches!(
            set_model.ordered_orbit_plan(&[], &meter),
            Err(Diagnostic::InvalidRead),
        ));
    }
}
