//! Retain exact obligations for the separate Z3 source-level controls.

use std::{env, fs, path::PathBuf};

use serde::Serialize;

use super::*;
use crate::prepare;

const INTERLOCK: &str = r#"
model InterlockOracle {
  var armed: Bool
  var bad: Bool
  init { not armed and not bad }
  action fire() when armed { bad := true }
  invariant Safe = not bad
  invariant Strengthened = not armed and not bad
  scenario Control {}
  check Safe in Control
  check Strengthened in Control
}
"#;

const FRAMES: &str = r#"
model FrameOracle {
  var left: Bool
  var right: Bool
  var frozen: Bool
  init { left and not right and frozen }
  action swap(flag: Bool) when not flag {
    left := right
    right := left
  }
  invariant Safe = ((left implies right) == frozen) and (any value in Bool: value)
  scenario Control {}
  check Safe in Control
}
"#;

const EMPTY: &str = r#"
model EmptyOracle {
  var flag: Bool
  init { false }
  invariant Safe = flag
  scenario Control {}
  check Safe in Control
}
"#;

#[derive(Serialize)]
struct Case {
    name: &'static str,
    obligations: Vec<Formula>,
}

#[derive(Serialize)]
struct Formula {
    phase: &'static str,
    action: Option<usize>,
    variables: u32,
    source: Vec<i32>,
    parameters: Vec<i32>,
    clauses: Vec<Vec<i32>>,
}

#[test]
#[ignore = "run through the pinned Z3 differential task"]
fn export_induction_oracle_inputs() {
    let path =
        PathBuf::from(env::var_os("WORKBENCH_INDUCTION_ORACLE").expect("oracle output path"));
    let mut cases = Vec::new();
    for (name, source, property) in [
        ("interlock", INTERLOCK, "Safe"),
        ("strengthened_interlock", INTERLOCK, "Strengthened"),
        ("simultaneous_swap", FRAMES, "Safe"),
        ("empty_seed", EMPTY, "Safe"),
    ] {
        let document = prepare(source).unwrap();
        let selection =
            elaborate_with_storage(document.tree.root(), "Control", property, StorageMode::Auto)
                .unwrap();
        let SelectedQuery::Behavior { model, query } = &selection.plan else {
            panic!("expected one state invariant");
        };
        let mut budget = Budget::new(1_000_000);
        let BooleanSafetyAdmission::Ready(problem) = budget
            .typed(|meter| model.admit_boolean_safety(query, meter))
            .unwrap()
        else {
            panic!("expected a fixed Boolean model");
        };
        let phases = std::iter::once(InductionObligation::Seed).chain(obligations(&problem));
        let formulas = phases
            .map(|obligation| {
                let input = compile(&problem, obligation, &mut budget).unwrap();
                let (phase, action) = match obligation {
                    InductionObligation::Seed => ("seed", None),
                    InductionObligation::Initial => ("initial", None),
                    InductionObligation::Preserve(action) => ("preserve", Some(action)),
                };
                Formula {
                    phase,
                    action,
                    variables: input.variables,
                    source: input.source.into_iter().map(Literal::signed).collect(),
                    parameters: input.parameters.into_iter().map(Literal::signed).collect(),
                    clauses: input.clauses,
                }
            })
            .collect();
        cases.push(Case {
            name,
            obligations: formulas,
        });
    }
    let destination = fs::File::options()
        .write(true)
        .create_new(true)
        .open(path)
        .unwrap();
    serde_json::to_writer(destination, &cases).unwrap();
}
