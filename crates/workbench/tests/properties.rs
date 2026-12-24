//! Source-level model checks against a small independent graph oracle.

use std::collections::BTreeSet;

use model_workbench::{
    DiagnosticKind, Outcome, State, Value, Witness, check, encode_trace, prepare, replay,
};
use proptest::prelude::*;
use proptest::test_runner::{FileFailurePersistence, TestCaseError, TestCaseResult};

#[derive(Clone, Debug)]
struct Graph {
    vertices: usize,
    starts: Vec<usize>,
    edges: Vec<(usize, usize)>,
    goal: usize,
}

fn graphs() -> impl Strategy<Value = Graph> {
    (1usize..=6).prop_flat_map(|vertices| {
        let arbitrary = (
            prop::collection::vec(0..vertices, 1..=vertices),
            prop::collection::vec((0..vertices, 0..vertices), 0..=2 * vertices),
            0..vertices,
        )
            .prop_map(move |(starts, edges, goal)| Graph {
                vertices,
                starts,
                edges,
                goal,
            });

        // Guarantee that the campaign sometimes exercises long, nonzero
        // witnesses instead of mostly dense graphs with immediate solutions.
        let corridor = Just(Graph {
            vertices,
            starts: vec![0],
            edges: (0..vertices - 1).map(|i| (i, i + 1)).collect(),
            goal: vertices - 1,
        });
        prop_oneof![4 => arbitrary, 1 => corridor]
    })
}

impl Graph {
    fn source(&self, relational: bool) -> String {
        let atoms = (0..self.vertices)
            .map(|i| format!("n{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let starts = self
            .starts
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|i| format!("n{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        let edges = self
            .edges
            .iter()
            .map(|&(a, b)| format!("(n{a}, n{b})"))
            .collect::<Vec<_>>()
            .join(", ");
        let action = if relational {
            "action hop(to: Node) where { (at, to) in edges and at' == to }"
        } else {
            "action hop(to: Node) when (at, to) in edges { at := to }"
        };
        format!(
            "model Generated {{
                sig Node
                const starts: Set<Node>
                const edges: Rel<Node, Node>
                const goal: Node
                var at: Node
                init {{ at in starts }}
                {action}
                predicate Goal = at == goal
                invariant Safe = at != goal
                scenario Fixed {{
                    scope Node = {{{atoms}}}
                    bind starts = {{{starts}}}
                    bind edges = {{{edges}}}
                    bind goal = n{}
                }}
                find reachable Goal in Fixed
                check Safe in Fixed
            }}",
            self.goal
        )
    }

    // Floyd–Warshall computes shortest paths via a growing set of permitted
    // intermediate vertices. The oracle has no queue, transition evaluator,
    // visited set, or predecessor map in common with the checker.
    fn distances_from_starts(&self) -> Vec<Option<usize>> {
        const INF: usize = usize::MAX / 2;
        let mut distances = vec![vec![INF; self.vertices]; self.vertices];
        for (i, row) in distances.iter_mut().enumerate() {
            row[i] = 0;
        }
        for &(from, to) in &self.edges {
            distances[from][to] = distances[from][to].min(1);
        }
        for intermediate in 0..self.vertices {
            for from in 0..self.vertices {
                for to in 0..self.vertices {
                    let via = distances[from][intermediate] + distances[intermediate][to];
                    distances[from][to] = distances[from][to].min(via);
                }
            }
        }
        (0..self.vertices)
            .map(|to| {
                let distance = self
                    .starts
                    .iter()
                    .map(|&start| distances[start][to])
                    .min()
                    .unwrap();
                (distance < INF).then_some(distance)
            })
            .collect()
    }

    fn validate_path(&self, path: &Witness, distance: usize) -> TestCaseResult {
        prop_assert_eq!(path.steps.len(), distance);
        let mut previous = ordinal(&path.initial, "at")?;
        prop_assert!(self.starts.contains(&previous));
        for step in &path.steps {
            prop_assert_eq!(step.action.as_str(), "hop");
            let next = ordinal(&step.destination, "at")?;
            prop_assert_eq!(ordinal(&step.arguments, "to")?, next);
            prop_assert!(
                self.edges.contains(&(previous, next)),
                "missing edge {previous}->{next}"
            );
            previous = next;
        }
        prop_assert_eq!(previous, self.goal);
        Ok(())
    }
}

fn ordinal(state: &State, field: &str) -> Result<usize, TestCaseError> {
    let atom = match state.as_slice() {
        [binding] if binding.name == field => match &binding.value {
            Value::Atom(atom) if atom.sort == "Node" => atom,
            value => {
                return Err(TestCaseError::fail(format!(
                    "invalid {field} atom: {value:?}"
                )));
            }
        },
        _ => {
            return Err(TestCaseError::fail(format!(
                "invalid {field} bindings: {state:?}"
            )));
        }
    };
    atom.name
        .strip_prefix('n')
        .and_then(|name| name.parse().ok())
        .ok_or_else(|| TestCaseError::fail(format!("invalid atom name: {}", atom.name)))
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn generated_models_match_shortest_paths_and_replay(
        graph in graphs(),
        relational in any::<bool>(),
        trivia in prop::collection::vec(prop::sample::select(vec!["λ", "🧪", "é", " "]), 0..4),
    ) {
        let source = graph.source(relational);
        let doc = prepare(&source).unwrap();
        let trivia = trivia.concat();
        let decorated = format!(" // {trivia}\n{}\n// trailing {trivia}\n",
            source.replacen('{', &format!("{{ // inner {trivia}\n"), 1));
        let decorated = prepare(&decorated).unwrap();
        let distances = graph.distances_from_starts();
        let reachable = distances.iter().filter(|distance| distance.is_some()).count() as u64;

        for (property, reached, exhausted) in [
            ("Goal", Outcome::Found, Outcome::Unreachable),
            ("Safe", Outcome::Violation, Outcome::Holds),
        ] {
            let report = check(&doc, "Fixed", property, None).unwrap();
            let same_model = check(&decorated, "Fixed", property, None).unwrap();
            prop_assert_eq!(&same_model.selection, &report.selection);
            prop_assert_eq!(same_model.outcome, report.outcome);
            prop_assert_eq!(same_model.stats, report.stats);
            prop_assert_eq!(&same_model.witness, &report.witness);
            if let Some(distance) = distances[graph.goal] {
                prop_assert_eq!(report.outcome, reached);
                let witness = report.witness.as_ref().ok_or_else(|| TestCaseError::fail("missing witness"))?;
                graph.validate_path(witness, distance)?;
                let bytes = encode_trace(&report).unwrap();
                prop_assert_eq!(&replay(&doc, &bytes, None).unwrap().witness, witness);
                // Identical semantics do not make the two byte-distinct
                // inputs interchangeable as the source of a witness.
                prop_assert_eq!(
                    replay(&decorated, &bytes, None).unwrap_err().kind,
                    DiagnosticKind::InvalidReplay
                );
            } else {
                prop_assert_eq!(report.outcome, exhausted);
                prop_assert!(report.witness.is_none());
                prop_assert_eq!(report.stats.states, reachable);
            }
        }
    }
}
