use model_workbench::{CheckOptions, CheckResultV2, SolverMode, check_with_solver, prepare};
use serde_json::Value;

const SIMPLE: &str = "model Flags {
    const flag: Bool
    fact Legal = flag
    invariant Valid = flag
    scenario S {}
    check Valid in S expect holds
}";

fn report(source: &str, solver: SolverMode, work_limit: u64) -> Value {
    let document = prepare(source).unwrap();
    let options = CheckOptions {
        work_limit: Some(work_limit),
        ..CheckOptions::default()
    };
    let result = check_with_solver(&document, "S", "Valid", &options, Some(solver)).unwrap();
    let value = serde_json::to_value(CheckResultV2::from(&result)).unwrap();
    let decoded = CheckResultV2::decode(&serde_json::to_vec(&value).unwrap()).unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), value);
    assert_eq!(value["source_sha256"], document.source_sha256());
    assert_eq!(value["selection"]["scenario"], "S");
    assert_eq!(value["selection"]["property"], "Valid");
    assert_eq!(value["work_limit"], work_limit.to_string());
    value
}

#[test]
fn exhaustive_report_preserves_completion_and_cutoff() {
    let checked = report(SIMPLE, SolverMode::Exhaustive, u64::MAX);
    assert_eq!(checked["solver"]["selected"], "exhaustive");
    assert_eq!(checked["verdict"], "holds");
    assert_eq!(checked["expectation"], "holds");
    assert_eq!(checked["judgement"], "met");
    assert_eq!(checked["evidence"]["kind"], "exhaustive");
    assert!(checked["evidence"]["stats"]["admissible_instances"].is_string());
    assert!(checked["evidence"].get("basis").is_none());

    let cutoff = report(SIMPLE, SolverMode::Exhaustive, 0);
    assert_eq!(cutoff["verdict"], "cutoff");
    assert_eq!(cutoff["judgement"], "unresolved");
    assert_eq!(cutoff["evidence"]["stats"]["work"], "0");
}

#[test]
fn automatic_report_keeps_an_empty_exhaustive_scope_distinct() {
    let impossible = SIMPLE.replace("fact Legal = flag", "fact Legal = false");
    let checked = report(&impossible, SolverMode::Auto, 100_000);
    assert_eq!(checked["solver"]["selected"], "exhaustive");
    assert_eq!(checked["verdict"], "no_admissible_configuration");
    assert_eq!(checked["evidence"]["kind"], "exhaustive_no_instance");
    assert!(checked["instance"].is_null());
    assert!(checked["evidence"].get("stats").is_none());
    assert!(checked["judgement"].is_null());
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn structural_report_keeps_checked_target_facts_and_legacy_evidence_distinct() {
    let extra: String = (0..12)
        .map(|index| format!("const c{index}: Bool\n"))
        .collect();
    let large = SIMPLE.replace("fact Legal", &format!("{extra} fact Legal"));
    let checked = report(&large, SolverMode::Auto, 1_000_000);
    assert_eq!(checked["solver"]["selected"], "owned");
    assert_eq!(checked["verdict"], "holds");
    assert!(checked["instance"].is_object());
    let evidence = &checked["evidence"];
    assert_eq!(evidence["kind"], "structural_sat");
    assert_eq!(evidence["basis"]["kind"], "checked_contradiction");
    assert_eq!(evidence["basis"]["phase"], "target");
    assert_eq!(evidence["work"]["budget"]["version"], 1);
    assert!(evidence["work"]["proof_verification"]["used"].is_string());
    assert!(evidence.get("stats").is_none());

    let legacy = report(&large, SolverMode::Owned, 1_000_000);
    assert_eq!(legacy["verdict"], "holds");
    assert_eq!(
        legacy["evidence"]["basis"]["kind"],
        "reported_contradiction"
    );
    assert_eq!(legacy["evidence"]["basis"]["phase"], "target");
    assert!(legacy["evidence"]["work"]["proof_verification"].is_null());

    let inconsistent = report(
        &large.replace("fact Legal = flag", "fact Legal = false"),
        SolverMode::Auto,
        1_000_000,
    );
    assert_eq!(inconsistent["verdict"], "no_admissible_configuration");
    assert_eq!(
        inconsistent["evidence"]["basis"]["kind"],
        "checked_contradiction"
    );
    assert_eq!(inconsistent["evidence"]["basis"]["phase"], "facts");
    assert!(inconsistent["instance"].is_null());

    let cutoff = report(&large, SolverMode::Auto, 0);
    assert_eq!(cutoff["solver"]["selected"], "owned");
    assert_eq!(cutoff["verdict"], "cutoff");
    assert_eq!(cutoff["evidence"]["basis"]["kind"], "incomplete");
    assert_eq!(cutoff["evidence"]["basis"]["reason"]["stage"], "search");
    assert_eq!(cutoff["evidence"]["basis"]["reason"]["phase"], "target");
    assert_eq!(cutoff["evidence"]["work"]["budget"]["used"], "0");
    assert!(cutoff["evidence"]["work"]["proof_verification"].is_null());
}
