//! Independent ordered-enumeration and orbit oracles for production generation.
use model_workbench_core::{
    CheckedStaticTemplate, Expr, GenerationMode, Meter, Read, Sort, StaticTemplate, StaticVerdict,
    Value,
};
use proptest::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::ControlFlow,
};

fn node(n: usize) -> Sort {
    Sort::Atom {
        name: "Node".into(),
        size: n,
    }
}
fn atom(i: usize) -> Value {
    Value::Atom("Node".into(), i)
}
fn relation(n: usize) -> Sort {
    Sort::Set(Box::new(Sort::Record(vec![node(n), node(n)])))
}
fn constant(i: usize) -> Expr {
    Expr::Read(Read::Constant(i))
}
fn bound(i: usize) -> Expr {
    Expr::Read(Read::Binding(i))
}
fn boolean(value: bool) -> Expr {
    Expr::Literal(Sort::Bool, Value::Bool(value))
}
fn edge_value(n: usize, bits: u16) -> Value {
    Value::Set(
        (0..n * n)
            .filter(|&bit| bits & (1 << bit) != 0)
            .map(|bit| Value::Record(vec![atom(bit / n), atom(bit % n)]))
            .collect(),
    )
}
// Deliberately use a dense Vec closure rather than the solver graph helper.
fn dag(n: usize, bits: u16) -> bool {
    let mut reach = vec![vec![false; n]; n];
    for (from, row) in reach.iter_mut().enumerate() {
        for (to, value) in row.iter_mut().enumerate() {
            *value = bits & (1 << (from * n + to)) != 0;
        }
    }
    for via in 0..n {
        for from in 0..n {
            for to in 0..n {
                reach[from][to] |= reach[from][via] && reach[via][to];
            }
        }
    }
    (0..n).all(|i| !reach[i][i])
}
fn collect(model: &CheckedStaticTemplate) -> Vec<Vec<Value>> {
    let meter = Meter::new(Some(20_000_000));
    let mut found = Vec::new();
    assert_eq!(
        model
            .visit_admissible(&meter, |values| {
                found.push(values.to_vec());
                Ok(ControlFlow::<()>::Continue(()))
            })
            .unwrap(),
        ControlFlow::Continue(())
    );
    found
}
fn configured(
    template: StaticTemplate,
    mode: GenerationMode,
    keys: Option<&[usize]>,
    query: &Expr,
) -> CheckedStaticTemplate {
    let mut checked = template.check().unwrap();
    checked.check_query(query).unwrap();
    checked
        .set_generation(mode, &Meter::new(Some(1_000_000)))
        .unwrap();
    if let Some(keys) = keys {
        checked
            .set_canonical_rows(keys, query, &Meter::new(Some(1_000_000)))
            .unwrap();
    }
    checked
}
fn graph_template(allowed: u16, selected: bool) -> StaticTemplate {
    StaticTemplate {
        // A nonbinary suffix axis catches accidental re-encoding of plain axes.
        constants: vec![
            (Sort::Bool, None),
            (relation(3), None),
            (
                Sort::Atom {
                    name: "Tag".into(),
                    size: 3,
                },
                None,
            ),
        ],
        facts: vec![
            Expr::Acyclic(Box::new(constant(1))),
            Expr::Subset(
                Box::new(constant(1)),
                Box::new(Expr::Literal(relation(3), edge_value(3, allowed))),
            ),
            Expr::Eq(Box::new(constant(0)), Box::new(boolean(selected))),
        ],
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Catalog {
    a: Vec<bool>,
    b: Vec<bool>,
    edges: u16,
}
impl Catalog {
    fn rows(&self) -> Vec<u8> {
        self.a
            .iter()
            .zip(&self.b)
            .map(|(&a, &b)| u8::from(a) * 2 + u8::from(b))
            .collect()
    }
    fn canonical(&self) -> bool {
        self.rows().windows(2).all(|pair| pair[0] < pair[1])
    }
    fn values(&self) -> Vec<Value> {
        let map = |values: &[bool]| {
            Value::Map(
                values
                    .iter()
                    .enumerate()
                    .map(|(i, &value)| (atom(i), Value::Bool(value)))
                    .collect(),
            )
        };
        vec![
            map(&self.a),
            map(&self.b),
            edge_value(self.a.len(), self.edges),
        ]
    }
    fn permute(&self, permutation: &[usize]) -> Self {
        let n = self.a.len();
        let mut moved = Self {
            a: vec![false; n],
            b: vec![false; n],
            edges: 0,
        };
        for from in 0..n {
            moved.a[permutation[from]] = self.a[from];
            moved.b[permutation[from]] = self.b[from];
            for to in 0..n {
                if self.edges & (1 << (from * n + to)) != 0 {
                    moved.edges |= 1 << (permutation[from] * n + permutation[to]);
                }
            }
        }
        moved
    }
    fn query(&self, color: bool) -> bool {
        let n = self.a.len();
        (0..n).any(|from| {
            self.a[from] == color && (0..n).any(|to| self.edges & (1 << (from * n + to)) != 0)
        })
    }
}
fn decode_catalog(values: &[Value], n: usize) -> Catalog {
    let map = |value: &Value| {
        let model_workbench_core::ValueRef::Map(entries) = value.kind() else {
            panic!("expected map");
        };
        (0..n)
            .map(|i| match entries.get(&atom(i)).unwrap().kind() {
                model_workbench_core::ValueRef::Bool(value) => value,
                _ => panic!("expected bool"),
            })
            .collect()
    };
    let model_workbench_core::ValueRef::Set(edges) = values[2].kind() else {
        panic!("expected relation");
    };
    let mut bits = 0;
    for edge in edges {
        let model_workbench_core::ValueRef::Record(fields) = edge.kind() else {
            panic!("expected pair");
        };
        let endpoints = fields.iter().map(Value::kind).collect::<Vec<_>>();
        let [
            model_workbench_core::ValueRef::Atom(_, from),
            model_workbench_core::ValueRef::Atom(_, to),
        ] = endpoints.as_slice()
        else {
            panic!("expected endpoints");
        };
        bits |= 1 << (from * n + to);
    }
    Catalog {
        a: map(&values[0]),
        b: map(&values[1]),
        edges: bits,
    }
}
fn bit_map(n: usize, ordinal: usize) -> Vec<bool> {
    (0..n).map(|i| ordinal & (1 << (n - 1 - i)) != 0).collect()
}
fn oracle(n: usize, allowed_rows: u8, require_edge: bool) -> Vec<Catalog> {
    let mut catalogs = Vec::new();
    // This explicit nested loop fixes declaration-axis and numeric rank order.
    for a in 0..1 << n {
        for b in 0..1 << n {
            for edges in 0..1 << (n * n) {
                let catalog = Catalog {
                    a: bit_map(n, a),
                    b: bit_map(n, b),
                    edges,
                };
                let rows = catalog.rows();
                if rows.iter().collect::<BTreeSet<_>>().len() == n
                    && rows.iter().all(|row| allowed_rows & (1 << row) != 0)
                    && (!require_edge || edges != 0)
                    && dag(n, edges)
                {
                    catalogs.push(catalog);
                }
            }
        }
    }
    catalogs
}
fn label_template(n: usize, allowed: u8, require_edge: bool) -> StaticTemplate {
    let map = Sort::Map(Box::new(node(n)), Box::new(Sort::Bool));
    let allowed = Expr::Or(
        (0..4)
            .filter(|row| allowed & (1 << row) != 0)
            .map(|row| {
                Expr::And(vec![
                    Expr::Eq(
                        Box::new(Expr::Get(Box::new(constant(0)), Box::new(bound(0)))),
                        Box::new(boolean(row & 2 != 0)),
                    ),
                    Expr::Eq(
                        Box::new(Expr::Get(Box::new(constant(1)), Box::new(bound(0)))),
                        Box::new(boolean(row & 1 != 0)),
                    ),
                ])
            })
            .collect(),
    );
    StaticTemplate {
        constants: vec![(map.clone(), None), (map, None), (relation(n), None)],
        facts: vec![
            Expr::AllDistinct(vec![constant(0), constant(1)]),
            Expr::Acyclic(Box::new(constant(2))),
            Expr::All(node(n), Box::new(allowed)),
            if require_edge {
                Expr::Not(Box::new(Expr::Eq(
                    Box::new(constant(2)),
                    Box::new(Expr::Literal(relation(n), edge_value(n, 0))),
                )))
            } else {
                boolean(true)
            },
        ],
    }
}
fn query(n: usize, color: bool) -> Expr {
    Expr::Any(
        node(n),
        Box::new(Expr::And(vec![
            Expr::Eq(
                Box::new(Expr::Get(Box::new(constant(0)), Box::new(bound(0)))),
                Box::new(boolean(color)),
            ),
            Expr::Any(
                node(n),
                Box::new(Expr::Contains(
                    Box::new(constant(2)),
                    Box::new(Expr::Record(vec![bound(0), bound(1)])),
                )),
            ),
        ])),
    )
}
fn permutations(n: usize) -> Vec<Vec<usize>> {
    if n == 2 {
        vec![vec![0, 1], vec![1, 0]]
    } else {
        vec![
            vec![0, 1, 2],
            vec![0, 2, 1],
            vec![1, 0, 2],
            vec![1, 2, 0],
            vec![2, 0, 1],
            vec![2, 1, 0],
        ]
    }
}
fn verify_orbits(n: usize, allowed: u8, require_edge: bool, color: bool) {
    let template = label_template(n, allowed, require_edge);
    let query = query(n, color);
    let generic = configured(template.clone(), GenerationMode::Generic, None, &query);
    let structured = configured(template.clone(), GenerationMode::Structured, None, &query);
    let canonical = configured(template, GenerationMode::Structured, Some(&[0, 1]), &query);
    let expected = oracle(n, allowed, require_edge);
    let decode = |values: Vec<Vec<Value>>| {
        values
            .iter()
            .map(|values| decode_catalog(values, n))
            .collect::<Vec<_>>()
    };
    assert_eq!(decode(collect(&generic)), expected);
    assert_eq!(decode(collect(&structured)), expected);
    let representatives = decode(collect(&canonical));
    assert_eq!(
        representatives,
        expected
            .iter()
            .filter(|c| c.canonical())
            .cloned()
            .collect::<Vec<_>>()
    );
    let mut orbit_count = BTreeMap::new();
    let mut expanded = BTreeSet::new();
    for representative in &representatives {
        for permutation in permutations(n) {
            let moved = representative.permute(&permutation);
            assert!(dag(n, moved.edges));
            assert_eq!(moved.query(color), representative.query(color));
            let checked = generic.run_pinned(&query, &moved.values(), &Meter::new(Some(1_000_000)));
            assert_eq!(
                matches!(checked.verdict, StaticVerdict::Found(_)),
                moved.query(color)
            );
            assert!(matches!(
                checked.verdict,
                StaticVerdict::Found(_) | StaticVerdict::Unreachable
            ));
            *orbit_count.entry(moved.clone()).or_insert(0usize) += 1;
            expanded.insert(moved);
        }
    }
    assert_eq!(expanded, expected.into_iter().collect());
    assert!(
        orbit_count.values().all(|&count| count == 1),
        "each labeled assignment has exactly one representative"
    );
}
proptest! {
    #![proptest_config(ProptestConfig {failure_persistence:None,..ProptestConfig::default()})]
    #[test]
    fn random_three_node_filters_preserve_exact_order(allowed in 0u16..512,selected in any::<bool>()) {
        let template=graph_template(allowed,selected);
        let query=boolean(false);
        let generic=configured(template.clone(),GenerationMode::Generic,None,&query);
        let structured=configured(template,GenerationMode::Structured,None,&query);
        let mut expected=Vec::new();
        for choice in [false,true] { for edges in 0..512 { for tag in 0..3 {
            if choice==selected && edges & !allowed==0 && dag(3,edges) {
                expected.push(vec![Value::Bool(choice),edge_value(3,edges),Value::Atom("Tag".into(),tag)]);
            }
        } } }
        prop_assert_eq!(collect(&generic),expected.clone());
        prop_assert_eq!(collect(&structured),expected);
    }
    #[test]
    fn random_label_filters_have_one_representative_per_orbit(allowed in 0u8..16,require_edge in any::<bool>(),color in any::<bool>()) {
        verify_orbits(2,allowed,require_edge,color);
    }
}
#[test]
fn all_three_node_label_orbits_expand_with_both_endpoints_and_map_keys() {
    verify_orbits(3, 15, false, false);
    assert_eq!(oracle(3, 15, false).len(), 600);
    assert_eq!(
        oracle(3, 15, false)
            .iter()
            .filter(|c| c.canonical())
            .count(),
        100
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn unread_axes_preserve_structural_search_and_complete_witnesses(
        required in any::<bool>(),
        selected in any::<bool>(),
        admit in any::<bool>(),
        select in any::<bool>(),
    ) {
        let model = StaticTemplate {
            constants: vec![
                (relation(2), None),
                (Sort::Bool, None),
                (Sort::Bool, Some(Value::Bool(false))),
                (relation(2), None),
            ],
            facts: vec![
                Expr::Eq(Box::new(constant(1)), Box::new(boolean(required))),
                boolean(admit),
            ],
        }.check().unwrap();
        let query = Expr::And(vec![
            Expr::Eq(Box::new(constant(1)), Box::new(boolean(selected))),
            if select { Expr::Not(Box::new(constant(2))) } else { boolean(false) },
        ]);
        let original = model.run(&query, &Meter::new(None));
        let projected = model.run_projecting_unused(&query, &Meter::new(None));
        prop_assert_eq!(&projected.verdict, &original.verdict);
        prop_assert!(projected.instances.candidates <= original.instances.candidates);
        if let StaticVerdict::Found(values) = projected.verdict {
            prop_assert_eq!(&values, &vec![
                Value::Set(BTreeSet::new()),
                Value::Bool(selected),
                Value::Bool(false),
                Value::Set(BTreeSet::new()),
            ]);
            let pinned = model.run_pinned(&query, &values, &Meter::new(None));
            prop_assert_eq!(pinned.verdict, StaticVerdict::Found(values));
        }
    }
}

#[test]
fn unread_projection_keeps_certified_dag_generation() {
    let query = boolean(false);
    let model = || graph_template(511, true);
    let original =
        configured(model(), GenerationMode::Auto, None, &query).run(&query, &Meter::new(None));
    assert_eq!(original.instances.admissible, 75);

    let projected = |mode| {
        configured(model(), mode, None, &query).run_projecting_unused(&query, &Meter::new(None))
    };
    let generic = projected(GenerationMode::Generic);
    for mode in [GenerationMode::Auto, GenerationMode::Structured] {
        let report = projected(mode);
        assert_eq!(report.projected_axes, 1);
        assert_eq!(report.verdict, StaticVerdict::Unreachable);
        assert_eq!(report.instances.admissible, 25);
        assert!(report.instances.candidates < generic.instances.candidates);
    }

    let witness = boolean(true);
    let checked = configured(model(), GenerationMode::Auto, None, &witness);
    let original = checked.run(&witness, &Meter::new(None));
    let projected = checked.run_projecting_unused(&witness, &Meter::new(None));
    assert_eq!(projected.verdict, original.verdict);
    assert_eq!(
        projected.verdict,
        StaticVerdict::Found(vec![
            Value::Bool(true),
            Value::Set(BTreeSet::new()),
            Value::Atom("Tag".into(), 0),
        ])
    );
}
