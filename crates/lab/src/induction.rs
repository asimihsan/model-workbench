//! Inspect an opt-in Boolean induction result after independent proof checking.
use std::fs;

use model_workbench::satisfiability::{
    InductionEvidence, InductionObligation, InductionOutcome, check_induction, verify_induction,
};
use model_workbench::{DiagnosticKind, Document, prepare};
use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct Report {
    schema: &'static str,
    revision: &'static str,
    source_sha256: String,
    scenario: String,
    property: String,
    search_limit: String,
    verification_limit: String,
    search_work: Option<String>,
    verification_work: Option<String>,
    #[serde(flatten)]
    outcome: Outcome,
}

#[derive(Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
enum Outcome {
    Holds {
        seed: Vec<bool>,
        obligations: Vec<Obligation>,
    },
    NoInstance,
    NoInitialState {
        obligations: Vec<Obligation>,
    },
    InitialViolation {
        state: Vec<bool>,
    },
    NonInductive {
        action_index: usize,
        source: Vec<bool>,
        arguments: Vec<bool>,
        target: Vec<bool>,
    },
    Cutoff {
        phase: Phase,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Search,
    Verification,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Obligation {
    Seed {
        formula_sha256: String,
    },
    Initial {
        formula_sha256: String,
    },
    Preserve {
        action_index: usize,
        formula_sha256: String,
    },
}

pub(crate) fn run(args: impl Iterator<Item = String>) -> Result<Report, String> {
    let [model, scenario, property, search, verify]: [String; 5] = args
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "usage: model-workbench-lab induction MODEL SCENARIO PROPERTY SEARCH_LIMIT VERIFY_LIMIT")?;
    let search = search
        .parse::<u64>()
        .map_err(|_| "invalid induction search limit")?;
    let verify = verify
        .parse::<u64>()
        .map_err(|_| "invalid induction verification limit")?;
    let source = fs::read_to_string(model).map_err(|error| error.to_string())?;
    let document = prepare(&source).map_err(|error| error.to_string())?;
    measure(&document, scenario, property, search, verify)
}

fn measure(
    document: &Document,
    scenario: String,
    property: String,
    search: u64,
    verify: u64,
) -> Result<Report, String> {
    let mut search_work = None;
    let mut verification_work = None;
    let outcome = match check_induction(document, &scenario, &property, search) {
        Err(error) if error.kind == DiagnosticKind::Cutoff => Outcome::Cutoff {
            phase: Phase::Search,
        },
        Err(error) => return Err(error.to_string()),
        Ok(checked) => {
            search_work = Some(checked.work.to_string());
            match checked.outcome {
                InductionOutcome::NoInstance => Outcome::NoInstance,
                InductionOutcome::InitialViolation(state) => Outcome::InitialViolation { state },
                InductionOutcome::NonInductive {
                    action,
                    source,
                    arguments,
                    target,
                } => Outcome::NonInductive {
                    action_index: action,
                    source,
                    arguments,
                    target,
                },
                InductionOutcome::Holds(evidence) | InductionOutcome::NoInitialState(evidence) => {
                    match verify_induction(document, &scenario, &property, &evidence, verify) {
                        Ok(work) => {
                            verification_work = Some(work.to_string());
                            proof_summary(evidence)
                        }
                        Err(error) if error.kind == DiagnosticKind::Cutoff => Outcome::Cutoff {
                            phase: Phase::Verification,
                        },
                        Err(error) => return Err(error.to_string()),
                    }
                }
            }
        }
    };
    Ok(Report {
        schema: "model-workbench-lab/boolean-induction/v1",
        revision: env!("WORKBENCH_BUILD_REVISION"),
        source_sha256: document.source_sha256().to_owned(),
        scenario,
        property,
        search_limit: search.to_string(),
        verification_limit: verify.to_string(),
        search_work,
        verification_work,
        outcome,
    })
}

fn proof_summary(evidence: InductionEvidence) -> Outcome {
    let obligations = evidence
        .proofs
        .into_iter()
        .map(|proof| {
            let formula_sha256 = proof.formula_sha256;
            match proof.obligation {
                InductionObligation::Seed => Obligation::Seed { formula_sha256 },
                InductionObligation::Initial => Obligation::Initial { formula_sha256 },
                InductionObligation::Preserve(action_index) => Obligation::Preserve {
                    action_index,
                    formula_sha256,
                },
            }
        })
        .collect();
    if let Some(seed) = evidence.seed {
        Outcome::Holds { seed, obligations }
    } else {
        Outcome::NoInitialState { obligations }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use model_workbench::{Outcome as ExhaustiveOutcome, check, encode_trace, replay};
    use serde_json::{Value, to_value};
    use std::fmt::Write as _;

    const OUTBOX: &str =
        include_str!("../../../examples/transactional-outbox/inductive_outbox.model");
    const LIMIT: u64 = 1_000_000;

    fn inspect(document: &Document, scenario: &str, property: &str, verify: u64) -> Value {
        to_value(
            measure(
                document,
                scenario.to_owned(),
                property.to_owned(),
                LIMIT,
                verify,
            )
            .unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn the_early_enqueue_fault_makes_the_non_inductive_step_reachable() {
        let document = prepare(OUTBOX).unwrap();
        let property = "DurablePublication";
        let reference = check(&document, "Atomic", property, Some(LIMIT)).unwrap();
        assert_eq!(reference.outcome, ExhaustiveOutcome::Holds);
        for scenario in ["Atomic", "Speculative"] {
            let report = inspect(&document, scenario, property, LIMIT);
            assert_eq!(report["outcome"], "non_inductive");
            assert_eq!(report["action_index"], 2);
            assert_eq!(report["source"], serde_json::json!([false, true, false]));
            assert_eq!(report["target"], serde_json::json!([false, false, true]));
            assert!(report["verification_work"].is_null());
        }

        let failing = check(&document, "Speculative", property, Some(LIMIT)).unwrap();
        assert_eq!(failing.outcome, ExhaustiveOutcome::Violation);
        let trace = encode_trace(&failing).unwrap();
        let replayed = replay(&document, &trace, Some(LIMIT)).unwrap();
        let actions: Vec<_> = replayed
            .witness
            .steps
            .iter()
            .map(|step| step.action.as_str())
            .collect();
        assert_eq!(actions, ["stage", "relay"]);

        let proof = inspect(&document, "Atomic", "DurableQueue", LIMIT);
        assert_eq!(proof["outcome"], "holds");
        assert_eq!(proof["seed"], serde_json::json!([false, false, false]));
        let obligations = proof["obligations"].as_array().unwrap();
        assert_eq!(obligations.len(), 4);
        assert_eq!(obligations[0]["kind"], "initial");
        for (index, entry) in obligations[1..].iter().enumerate() {
            assert_eq!(entry["kind"], "preserve");
            assert_eq!(entry["action_index"], index);
        }

        let exhausted_search =
            to_value(measure(&document, "Atomic".into(), "DurableQueue".into(), 0, LIMIT).unwrap())
                .unwrap();
        assert_eq!(exhausted_search["outcome"], "cutoff");
        assert_eq!(exhausted_search["phase"], "search");
        assert!(exhausted_search["search_work"].is_null());
        assert!(exhausted_search.get("obligations").is_none());

        let stopped = inspect(&document, "Atomic", "DurableQueue", 0);
        assert_eq!(stopped["outcome"], "cutoff");
        assert_eq!(stopped["phase"], "verification");
        assert!(stopped["search_work"].is_string());
        assert!(stopped["verification_work"].is_null());
        assert!(stopped.get("obligations").is_none());
    }

    #[test]
    fn independent_status_bits_outgrow_exhaustion_within_a_shared_budget() {
        let mut declarations = String::new();
        let mut initialization = String::new();
        let mut actions = String::new();
        for index in 0..16 {
            writeln!(declarations, "  var status{index}: Bool").unwrap();
            write!(initialization, " and not status{index}").unwrap();
            writeln!(
                actions,
                "  action mark{index}() when not status{index} {{ status{index} := true }}"
            )
            .unwrap();
        }
        let source = OUTBOX
            .replace("  init { not committed and not queued and not sent }",
                &format!("{declarations}  init {{ not committed and not queued and not sent{initialization} }}"))
            .replace("  invariant DurablePublication", &format!("{actions}  invariant DurablePublication"));
        let document = prepare(&source).unwrap();
        let ordinary = check(&document, "Atomic", "DurableQueue", Some(LIMIT)).unwrap();
        assert_eq!(ordinary.outcome, ExhaustiveOutcome::Cutoff);
        assert!(ordinary.stats.states > 0 && ordinary.stats.named_edges > 0);

        let report = inspect(&document, "Atomic", "DurableQueue", LIMIT);
        assert_eq!(report["outcome"], "holds");
        assert_eq!(report["obligations"].as_array().unwrap().len(), 20);
        let work = |field: &str| report[field].as_str().unwrap().parse::<u64>().unwrap();
        assert!(work("search_work") + work("verification_work") <= LIMIT);
    }
}
