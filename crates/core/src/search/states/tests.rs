use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

use super::*;
use crate::search::{Action, CheckedTemplate, Query, Run, Step, Template, Verdict};
use crate::storage::LayoutRegistry;
use crate::{Expr, Meter, Read, Sort, ValueKind};
use proptest::prelude::*;

/// Gives every item the same hash, so only whole comparisons tell items apart.
#[derive(Default)]
pub(in crate::search) struct SameHash;
impl Hasher for SameHash {
    fn finish(&self) -> u64 {
        0
    }
    fn write(&mut self, _: &[u8]) {}
}
pub(in crate::search) type Colliding = BuildHasherDefault<SameHash>;

#[derive(Clone, Copy, Debug)]
enum Storage {
    Generic,
    /// The same logical value, with every tree filled from its last entry.
    GenericReversed,
    Production,
    Candidate,
}

fn key() -> Sort {
    Sort::Atom {
        name: "Key".into(),
        size: 3,
    }
}

fn map(key: Sort, item: Sort) -> Sort {
    Sort::Map(Box::new(key), Box::new(item))
}

fn set(item: Sort) -> Sort {
    Sort::Set(Box::new(item))
}

/// Sorts that reach each storage choice, alone and nested. The two maps of
/// sequences share some values, although their sorts differ.
fn sorts() -> Vec<Sort> {
    vec![
        Sort::Bool,
        key(),
        set(key()),
        map(key(), Sort::Bool),
        map(set(Sort::Bool), key()),
        map(key(), set(key())),
        map(key(), Sort::Seq(Box::new(Sort::Bool), 1)),
        map(key(), Sort::Seq(Box::new(Sort::Bool), 2)),
        Sort::Seq(Box::new(set(Sort::Bool)), 2),
        Sort::Record(vec![map(key(), map(key(), Sort::Bool)), set(key())]),
    ]
}

fn reversed(value: Value) -> Value {
    match value.into_kind() {
        ValueKind::Set(items) => {
            let items: Vec<_> = items.into_iter().map(reversed).collect();
            let mut tree = BTreeSet::new();
            for item in items.into_iter().rev() {
                tree.insert(item);
            }
            Value::Set(tree)
        }
        ValueKind::Map(entries) => {
            let entries: Vec<_> = entries.into_iter().collect();
            let mut tree = BTreeMap::new();
            for (key, item) in entries.into_iter().rev() {
                tree.insert(reversed(key), reversed(item));
            }
            Value::Map(tree)
        }
        ValueKind::Record(items) => Value::Record(items.into_iter().map(reversed).collect()),
        ValueKind::Seq(items) => Value::Seq(items.into_iter().map(reversed).collect()),
        kind => Value::from_kind(kind),
    }
}

fn decode(sort: &Sort, ordinal: usize, storage: Storage) -> Value {
    let value = sort.decode_generic(ordinal, None).unwrap();
    match storage {
        Storage::Generic => value,
        Storage::GenericReversed => reversed(value),
        Storage::Production => value.pack(sort, &mut LayoutRegistry::new()),
        Storage::Candidate => value.pack(sort, &mut LayoutRegistry::candidate()),
    }
}

fn storage() -> impl Strategy<Value = Storage> {
    prop_oneof![
        Just(Storage::Generic),
        Just(Storage::GenericReversed),
        Just(Storage::Production),
        Just(Storage::Candidate),
    ]
}

/// The sort of each variable, then for each state one ordinal and storage per variable.
type Visits = (Vec<Sort>, Vec<Vec<(usize, Storage)>>);

/// Few ordinals for each variable, so that both new and repeated states are common.
fn visits() -> impl Strategy<Value = Visits> {
    prop::collection::vec(prop::sample::select(sorts()), 0..4).prop_flat_map(|variables| {
        let state: Vec<_> = variables
            .iter()
            .map(|sort| {
                let width = sort.width().unwrap();
                let ordinal = prop_oneof![3 => 0..width.min(3), 1 => 0..width];
                (ordinal, storage())
            })
            .collect();
        (Just(variables), prop::collection::vec(state, 1..40))
    })
}

/// A domain has one ordinal for each logical value. Maps keyed by ordinals are
/// therefore a reference that uses neither the equality nor the hash of values.
fn agrees_with_plain_maps<S: BuildHasher + Default>(
    (variables, visits): &Visits,
) -> Result<(), TestCaseError> {
    let mut states = States::<S>::numbered_to(u32::MAX);
    let mut reference = HashMap::<Vec<usize>, usize>::new();
    let mut order = Vec::new();
    let mut visited = Vec::new();
    for visit in visits {
        let ordinals: Vec<_> = visit.iter().map(|(ordinal, _)| *ordinal).collect();
        let state: State = variables
            .iter()
            .zip(visit)
            .map(|(sort, &(ordinal, storage))| decode(sort, ordinal, storage))
            .collect();
        prop_assert_eq!(states.index_of(&state), reference.get(&ordinals).copied());
        let row = states.row(&state).unwrap();
        prop_assert_eq!(states.contains(&row), reference.contains_key(&ordinals));
        let next = reference.len();
        let expected = *reference.entry(ordinals).or_insert_with(|| {
            order.push(format!("{state:?}"));
            next
        });
        prop_assert_eq!(states.insert(row).unwrap(), expected);
        prop_assert_eq!(states.index_of(&state), Some(expected));
        visited.push(expected);
        prop_assert_eq!(states.len(), reference.len());
        prop_assert_eq!(states.is_empty(), false);
    }
    // Printed states show logical contents, whichever storage arrived first.
    prop_assert_eq!(states.iter().count(), order.len());
    for (state, expected) in states.iter().zip(&order) {
        prop_assert_eq!(&format!("{state:?}"), expected);
    }
    for index in visited {
        let state = states.get(index);
        let view = states.view(index);
        for (slot, value) in state.iter().enumerate() {
            prop_assert_eq!(view.get(slot), Some(value));
        }
        prop_assert_eq!(view.get(state.len()), None);
        prop_assert_eq!(view.is_empty(), state.is_empty());
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn states_agree_with_plain_maps_across_storage(visits in visits()) {
        agrees_with_plain_maps::<RandomState>(&visits)?;
    }
    #[test]
    fn states_agree_with_plain_maps_when_every_hash_collides(visits in visits()) {
        agrees_with_plain_maps::<Colliding>(&visits)?;
    }
    #[test]
    fn values_share_a_number_exactly_when_their_ordinals_match(
        (sort, a, b) in prop::sample::select(sorts()).prop_flat_map(|sort| {
            let width = sort.width().unwrap();
            (Just(sort), 0..width, 0..width)
        }),
        same in any::<bool>(),
        left in storage(),
        right in storage(),
    ) {
        let b = if same { a } else { b };
        let mut states = States::new();
        let left = states.row(&[decode(&sort, a, left)]).unwrap();
        let right = states.row(&[decode(&sort, b, right)]).unwrap();
        prop_assert_eq!(left.0 == right.0, a == b);
    }
}

#[test]
fn colliding_hashes_keep_every_state_of_a_domain() {
    let variables = [Sort::Bool, set(key()), map(key(), Sort::Bool)];
    let widths = variables.each_ref().map(|sort| sort.width().unwrap());
    let all: Vec<State> = (0..widths.iter().product())
        .map(|mut index: usize| {
            let digit = |(sort, width): (&Sort, &usize)| {
                let ordinal = index % width;
                index /= width;
                decode(sort, ordinal, Storage::Production)
            };
            variables.iter().zip(&widths).map(digit).collect()
        })
        .collect();
    assert_eq!(all.len(), 128);
    let mut states = States::<Colliding>::numbered_to(u32::MAX);
    for _ in 0..2 {
        for (index, state) in all.iter().enumerate() {
            let row = states.row(state).unwrap();
            assert_eq!(states.insert(row), Ok(index));
        }
    }
    assert_eq!(states.iter().collect::<Vec<_>>(), all);
}

#[test]
fn a_number_after_the_last_is_an_error_and_keeps_earlier_states() {
    let state = |ordinal| vec![decode(&key(), ordinal, Storage::Generic)];
    let mut states = States::<RandomState>::numbered_to(1);
    for ordinal in [0, 1, 0, 1] {
        let row = states.row(&state(ordinal)).unwrap();
        assert_eq!(states.insert(row), Ok(ordinal));
    }
    assert_eq!(states.row(&state(2)).err(), Some(Diagnostic::StateLimit));
    assert_eq!(states.iter().collect::<Vec<_>>(), [state(0), state(1)]);
    let row = states.row(&state(1)).unwrap();
    assert_eq!(states.insert(row), Ok(1));
}

#[cfg(target_pointer_width = "64")]
#[test]
fn numbers_reach_the_32_bit_boundary_without_wrapping() {
    let last = u32::MAX as usize;
    assert_eq!(number(last, u32::MAX), Ok(u32::MAX));
    assert_eq!(number(last + 1, u32::MAX), Err(Diagnostic::StateLimit));
    assert_eq!(number(last + 2, u32::MAX), Err(Diagnostic::StateLimit));
}

/// Three latches: eight states, two distinct values. Either every state is
/// initial and nothing moves, or actions reach the others from the first.
pub(in crate::search) fn latches(all_initial: bool) -> CheckedTemplate {
    let read = |index| Expr::Read(Read::Current(index));
    let truth = Expr::Literal(Sort::Bool, Value::Bool(true));
    let switch = |index| Action {
        name: "switch".into(),
        parameters: vec![],
        step: Step::Update {
            guard: truth.clone(),
            writes: vec![(index, Expr::Not(Box::new(read(index))))],
        },
    };
    let (init, actions) = if all_initial {
        (truth.clone(), vec![])
    } else {
        let off = |index| Expr::Not(Box::new(read(index)));
        (
            Expr::And((0..3).map(off).collect()),
            (0..3).map(switch).collect(),
        )
    };
    Template {
        constants: vec![],
        variables: vec![Sort::Bool; 3],
        facts: vec![],
        init,
        actions,
    }
    .check()
    .unwrap()
}

#[test]
fn a_search_that_runs_out_of_numbers_never_finishes() {
    let holds = Query::Invariant(Expr::Literal(Sort::Bool, Value::Bool(true)));
    let meter = Meter::new(None);
    for all_initial in [true, false] {
        let model = latches(all_initial);
        for last in 0..=8 {
            let mut run = Run {
                states: States::numbered_to(last),
                ..Run::new(&meter)
            };
            let expected = if last < 7 {
                Err(Verdict::EvaluationError(Diagnostic::StateLimit))
            } else {
                Ok(Verdict::Holds)
            };
            assert_eq!(model.bind(&[]).search(&holds, &mut run), expected);
        }
    }
}

#[test]
fn sparse_successor_interns_novel_values_in_slot_order_at_the_limit() {
    let source = vec![Value::Bool(false); 3];
    let target = vec![Value::Bool(true), Value::Bool(false), Value::Seq(vec![])];
    let mut reference = States::<RandomState>::numbered_to(1);
    let mut sparse = States::<RandomState>::numbered_to(1);
    let reference_row = reference.row(&source).unwrap();
    reference.insert(reference_row).unwrap();
    let sparse_row = sparse.row(&source).unwrap();
    let parent = sparse.insert(sparse_row).unwrap();

    assert!(matches!(
        reference.row(&target),
        Err(Diagnostic::StateLimit)
    ));
    assert!(matches!(
        sparse.row_after_update(parent, &target, &[0, 2]),
        Err(Diagnostic::StateLimit)
    ));
    assert_eq!(sparse.values.items, reference.values.items);
    assert_eq!(sparse.values.get(&Value::Bool(true)), Some(1));
    assert_eq!(sparse.get(parent), source);
}

proptest! {
    #[test]
    fn sparse_successor_matches_full_rows_with_collisions_and_mixed_storage(
        seed in any::<u64>(),
        updates in prop::collection::vec(any::<(bool, u64)>(), 10),
        source_storage in storage(),
        target_storage in storage(),
    ) {
        let sorts = sorts();
        let mut reference = States::<Colliding>::numbered_to(u32::MAX);
        let mut sparse = States::<Colliding>::numbered_to(u32::MAX);
        let source: Vec<_> = sorts.iter().map(|sort| {
            decode(sort, (seed % sort.width().unwrap() as u64) as usize, source_storage)
        }).collect();
        let mut target = source.clone();
        let mut writes = Vec::new();
        for (index, (written, ordinal)) in updates.into_iter().enumerate() {
            if written {
                let sort = &sorts[index];
                target[index] = decode(
                    sort,
                    (ordinal % sort.width().unwrap() as u64) as usize,
                    target_storage,
                );
                writes.push(index);
            }
        }
        let full_seed = reference.row(&source).unwrap();
        let sparse_seed = sparse.row(&source).unwrap();
        let full_parent = reference.insert(full_seed).unwrap();
        let parent = sparse.insert(sparse_seed).unwrap();
        prop_assert_eq!(full_parent, parent);
        let full = reference.row(&target).unwrap();
        let partial = sparse.row_after_update(parent, &target, &writes).unwrap();
        prop_assert_eq!(&full.0, &partial.0);
        prop_assert_eq!(&reference.values.items, &sparse.values.items);
        let full_id = reference.insert(full).unwrap();
        let partial_id = sparse.insert(partial).unwrap();
        prop_assert_eq!(full_id, partial_id);
        prop_assert_eq!(sparse.get(parent), source);
        prop_assert_eq!(sparse.get(partial_id), target);
    }
}

#[test]
fn reusing_ordinals_keeps_work_and_replay_after_a_relational_step() {
    let literal = |value| Expr::Literal(Sort::Bool, Value::Bool(value));
    let read = |slot| Expr::Read(Read::Current(slot));
    let next = |slot| Expr::Read(Read::Next(slot));
    let negated = |expression| Expr::Not(Box::new(expression));
    let equal = |left, right| Expr::Eq(Box::new(left), Box::new(right));
    let model = crate::Model {
        constants: vec![],
        variables: vec![Sort::Bool; 3],
        facts: vec![],
        init: Expr::And(vec![negated(read(0)), negated(read(1)), read(2)]),
        actions: vec![
            Action {
                name: "prepare".into(),
                parameters: vec![],
                step: Step::Relation(Expr::And(vec![
                    negated(read(0)),
                    next(0),
                    equal(read(1), next(1)),
                    equal(read(2), next(2)),
                ])),
            },
            Action {
                name: "finish".into(),
                parameters: vec![],
                step: Step::Update {
                    guard: Expr::And(vec![read(0), negated(read(1))]),
                    writes: vec![(1, literal(true))],
                },
            },
        ],
    };
    let sparse = model.clone().check().unwrap();
    let mut reference = model.check().unwrap();
    reference.template.successor_writes.fill(None);
    let query = Query::Invariant(negated(read(1)));
    let report = sparse.run(&query, None);
    let Verdict::Violation(witness) = &report.verdict else {
        panic!("{report:?}");
    };
    assert_eq!(witness.edges.len(), 2);
    assert_eq!(witness.edges[0].name.as_ref(), "prepare");
    assert_eq!(witness.edges[1].name.as_ref(), "finish");
    assert_eq!(sparse.validate_witness(&query, witness, None).0, Ok(()));
    for limit in [
        report.stats.work - 1,
        report.stats.work,
        report.stats.work + 1,
    ] {
        let actual = sparse.run(&query, Some(limit));
        let full = reference.run(&query, Some(limit));
        assert_eq!(actual.verdict, full.verdict);
        assert_eq!(actual.stats, full.stats);
        assert_eq!(actual.states, full.states);
        if limit < report.stats.work {
            assert_eq!(actual.verdict, Verdict::Cutoff);
        } else {
            assert_eq!(actual.verdict, report.verdict);
        }
    }
}
