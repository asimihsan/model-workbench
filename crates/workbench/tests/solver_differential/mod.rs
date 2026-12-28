//! Compare declared solver selection with a two-worker finite oracle.

mod evidence;
mod join_paths;
mod partial;
mod set_literals;
use std::fmt::Write as _;

use model_workbench::{
    CheckOptions, Instance, Outcome, SolverEngine, SolverEvidence, SolverMode, SolverVerdict,
    Value, check_instance, check_with_verified_solver, prepare,
    satisfiability::StructuralProofPhase,
};
use proptest::{prelude::*, test_runner::TestCaseResult};

const WORKERS: [&str; 2] = ["a", "b"];

#[derive(Clone, Copy, Debug)]
enum Fact {
    Any,
    Active,
    Inactive,
    Impossible,
}

impl Fact {
    fn model(self) -> &'static str {
        match self {
            Self::Any => "true",
            Self::Active => "active[selected]",
            Self::Inactive => "not active[selected]",
            Self::Impossible => "active[selected] and not active[selected]",
        }
    }

    fn admits(self, active: bool) -> bool {
        match self {
            Self::Any => true,
            Self::Active => active,
            Self::Inactive => !active,
            Self::Impossible => false,
        }
    }
}

#[derive(Debug)]
struct Model {
    entry: u8,
    selected: Option<usize>,
    strict: bool,
    fact: Fact,
}

#[derive(Clone, Copy, Debug)]
struct Choices {
    selected: usize,
    active: u8,
    members: u8,
    routes: u8,
}

impl Model {
    fn source(&self, widened: bool) -> String {
        let mut extra = String::new();
        if widened {
            // Distinct total Boolean axes enlarge the selector's upper
            // bound while leaving the facts and question unchanged.
            for index in 0..13 {
                writeln!(extra, "const unused{index}: Bool").unwrap();
            }
        }
        let entry = (0..4)
            .filter(|index| contains(self.entry, *index))
            .map(|index| format!("({}, {})", WORKERS[index / 2], WORKERS[index % 2]))
            .collect::<Vec<_>>()
            .join(", ");
        let pin = self
            .selected
            .map(|index| format!("bind selected = {}", WORKERS[index]))
            .unwrap_or_default();
        let policy = if self.strict { "Strict" } else { "Lenient" };
        let fact = self.fact.model();
        format!(
            "model Routing {{
                sig Worker
                enum Policy {{ Strict, Lenient }}
                const policy: Policy
                const entry: Rel<Worker, Worker>
                const routes: Rel<Worker, Worker>
                const active: TotalMap<Worker, Bool>
                const members: Set<Worker>
                const selected: Worker
                {extra}
                fact Legal = all w in Worker: active[w] implies w in members
                fact Setting = {fact}
                predicate Goal =
                    if policy == Strict
                    then active[selected] and (selected, b) in entry.routes
                    else selected in members
                invariant Safe = not Goal
                scenario S {{
                    scope Worker = {{a, b}}
                    bind policy = {policy}
                    bind entry = {{{entry}}}
                    {pin}
                }}
                find instance Goal in S
                check Safe in S
            }}"
        )
    }

    fn legal(&self, choices: Choices) -> bool {
        self.selected.is_none_or(|index| index == choices.selected)
            && choices.active & !choices.members == 0
            && self.fact.admits(contains(choices.active, choices.selected))
    }

    fn target(&self, choices: Choices) -> bool {
        if self.strict {
            let selected = choices.selected;
            contains(choices.active, selected)
                && (0..2).any(|middle| {
                    contains(self.entry, selected * 2 + middle)
                        && contains(choices.routes, middle * 2 + 1)
                })
        } else {
            contains(choices.members, choices.selected)
        }
    }

    fn oracle(&self) -> (bool, bool) {
        let mut legal = false;
        for selected in 0..2 {
            for active in 0..4 {
                for members in 0..4 {
                    for routes in 0..16 {
                        let choices = Choices {
                            selected,
                            active,
                            members,
                            routes,
                        };
                        if self.legal(choices) {
                            legal = true;
                            if self.target(choices) {
                                return (true, true);
                            }
                        }
                    }
                }
            }
        }
        (legal, false)
    }

    fn verify_instance(&self, instance: &Instance, target: bool) -> TestCaseResult {
        prop_assert!(
            instance.scope["Worker"]
                .iter()
                .map(String::as_str)
                .eq(WORKERS)
        );
        let value = |name| {
            &instance
                .bindings
                .iter()
                .find(|binding| binding.name == name)
                .unwrap_or_else(|| panic!("missing binding {name}"))
                .value
        };
        let entry = relation(value("entry"));
        prop_assert_eq!(entry, self.entry);
        let Value::Atom(policy) = value("policy") else {
            panic!("expected an enum atom");
        };
        prop_assert_eq!(policy.sort.as_str(), "Policy");
        prop_assert_eq!(
            policy.name.as_str(),
            if self.strict { "Strict" } else { "Lenient" }
        );
        let choices = Choices {
            selected: worker(value("selected")),
            active: active(value("active")),
            members: members(value("members")),
            routes: relation(value("routes")),
        };
        prop_assert!(
            self.legal(choices),
            "illegal choices {choices:?} in {self:?}"
        );
        prop_assert_eq!(
            self.target(choices),
            target,
            "choices {:?} in {:?}",
            choices,
            self
        );
        Ok(())
    }
}

fn contains(mask: u8, index: usize) -> bool {
    mask & (1 << index) != 0
}

fn worker(value: &Value) -> usize {
    let Value::Atom(atom) = value else {
        panic!("expected a worker, got {value:?}");
    };
    assert_eq!(atom.sort, "Worker");
    WORKERS
        .iter()
        .position(|worker| *worker == atom.name)
        .unwrap()
}

fn relation(value: &Value) -> u8 {
    let Value::Set(tuples) = value else {
        panic!("expected a relation, got {value:?}");
    };
    tuples.iter().fold(0, |mask, tuple| {
        let Value::Record(fields) = tuple else {
            panic!("expected a tuple, got {tuple:?}");
        };
        let [left, right] = fields.as_slice() else {
            panic!("expected two columns, got {fields:?}");
        };
        mask | (1 << (worker(left) * 2 + worker(right)))
    })
}

fn members(value: &Value) -> u8 {
    let Value::Set(members) = value else {
        panic!("expected a member set, got {value:?}");
    };
    members
        .iter()
        .fold(0, |mask, member| mask | (1 << worker(member)))
}

fn active(value: &Value) -> u8 {
    let Value::Map(entries) = value else {
        panic!("expected a total map, got {value:?}");
    };
    assert_eq!(entries.len(), WORKERS.len());
    entries.iter().fold(0, |mask, (key, value)| {
        let Value::Bool(is_active) = value else {
            panic!("expected a Boolean, got {value:?}");
        };
        mask | (u8::from(*is_active) << worker(key))
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn selected_engines_match_a_typed_finite_oracle(
        entry in 0u8..16,
        selected in proptest::option::of(0usize..2),
        strict in any::<bool>(),
        fact in prop_oneof![Just(Fact::Any), Just(Fact::Active), Just(Fact::Inactive), Just(Fact::Impossible)],
    ) {
        let model = Model { entry, selected, strict, fact };
        let (legal, target) = model.oracle();
        let small = prepare(&model.source(false)).unwrap();
        let wide = prepare(&model.source(true)).unwrap();
        let options = CheckOptions { work_limit: Some(1_000_000), ..CheckOptions::default() };

        for (property, positive, negative) in [
            ("Goal", Outcome::InstanceFound, Outcome::InstanceNotFound),
            ("Safe", Outcome::Violation, Outcome::Holds),
        ] {
            let expected = if legal {
                SolverVerdict::Query(if target { positive } else { negative })
            } else {
                SolverVerdict::NoAdmissibleConfiguration
            };
            for (doc, mode, engine) in [
                (&small, SolverMode::Exhaustive, SolverEngine::Exhaustive),
                (&small, SolverMode::Owned, SolverEngine::Owned),
                (&small, SolverMode::Auto, SolverEngine::Exhaustive),
                (&wide, SolverMode::Auto, SolverEngine::Owned),
            ] {
                let check = |opts| check_with_verified_solver(doc, "S", property, opts, Some(mode)).unwrap();
                let report = check(&options);
                prop_assert_eq!(report.solver.selected, engine);
                prop_assert_eq!(report.verdict(), expected);
                if engine == SolverEngine::Owned {
                    prop_assert_eq!(report.instance().is_some(), legal);
                }
                if let Some(instance) = report.instance() {
                    model.verify_instance(instance, target)?;
                    let replay = check_instance(doc, "S", property, instance, options.work_limit).unwrap();
                    prop_assert_eq!(replay.outcome, if target { positive } else { negative });
                } else {
                    prop_assert!(!target);
                }
                if engine == SolverEngine::Owned {
                    let SolverEvidence::VerifiedOwned(report) = report.evidence else {
                        panic!("the verified owned path must return checked evidence");
                    };
                    let expected_phase = if !legal {
                        Some(StructuralProofPhase::Facts)
                    } else if !target {
                        Some(StructuralProofPhase::Target)
                    } else {
                        None
                    };
                    prop_assert_eq!(report.evidence.contradiction.as_ref().map(|proof| proof.phase), expected_phase);
                    prop_assert_eq!(report.evidence.proof_verification.is_some(), expected_phase.is_some());
                    let used = report.evidence.work_used();
                    prop_assert!(used > 0);
                    let exact = CheckOptions { work_limit: Some(used), ..CheckOptions::default() };
                    prop_assert_eq!(check(&exact).verdict(), expected);
                    let tight = CheckOptions { work_limit: Some(used - 1), ..CheckOptions::default() };
                    let cutoff = check(&tight);
                    prop_assert_eq!(cutoff.solver.selected, SolverEngine::Owned);
                    prop_assert_eq!(cutoff.verdict(), SolverVerdict::Query(Outcome::Cutoff));
                    prop_assert!(cutoff.instance().is_none());
                    let SolverEvidence::VerifiedOwned(cutoff) = cutoff.evidence else {
                        panic!("a cutoff must retain the verified engine's evidence");
                    };
                    prop_assert!(cutoff.evidence.work_used() < used);
                    prop_assert!(cutoff.evidence.contradiction.is_none());
                }
            }
        }
    }
}
