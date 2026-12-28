use std::{ffi::OsStr, io::Write, time::Instant};

use model_workbench::{
    prepare,
    satisfiability::{OwnedStructuralAnswer, check_owned_profiled},
};
use serde_json::{Value, json};

pub(super) fn run(
    source: &str,
    scenario: &str,
    property: &str,
    work: &OsStr,
    mut output: impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let work = work
        .to_str()
        .ok_or("work allowance must be UTF-8")?
        .parse()?;
    let report = measure(source, scenario, property, work)?;
    serde_json::to_writer(&mut output, &report)?;
    writeln!(output)?;
    output.flush()?;
    Ok(())
}

fn measure(
    source: &str,
    scenario: &str,
    property: &str,
    work: u64,
) -> Result<Value, Box<dyn std::error::Error>> {
    let start = Instant::now();
    let document = prepare(source)?;
    let parse = start.elapsed();
    let checked = Instant::now();
    let (answer, evidence, timings) = check_owned_profiled(&document, scenario, property, work)?;
    let check = checked.elapsed();
    Ok(json!({
        "schema": "model-workbench/owned-structural-phase-profile/v1",
        "revision": option_env!("MODEL_WORKBENCH_REVISION"),
        "source_sha256": document.source_sha256(),
        "scenario": scenario,
        "property": property,
        "work_limit": work.to_string(),
        "outcome": outcome_name(&answer),
        "instance": evidence.instance,
        "work": {
            "target": evidence.target,
            "facts": evidence.facts,
            "verification": evidence.verification,
        },
        "parse_ns": parse.as_nanos().to_string(),
        "check_ns": check.as_nanos().to_string(),
        "phase_ns": timings,
    }))
}

pub(super) fn outcome_name(answer: &OwnedStructuralAnswer) -> &'static str {
    match answer {
        OwnedStructuralAnswer::Match { .. } => "instance_found",
        OwnedStructuralAnswer::NoMatch => "instance_not_found",
        OwnedStructuralAnswer::Violation { .. } => "violation",
        OwnedStructuralAnswer::Holds => "holds",
        OwnedStructuralAnswer::NoAdmissibleConfiguration => "no_admissible_configuration",
        OwnedStructuralAnswer::Cutoff => "cutoff",
        OwnedStructuralAnswer::LearnedStorageCutoff => "learned_storage_cutoff",
        OwnedStructuralAnswer::Unsupported => "unsupported",
    }
}

#[cfg(test)]
mod tests {
    use model_workbench::satisfiability::check_owned;

    use super::*;

    #[test]
    fn timings_preserve_work_and_witnesses_and_only_include_attempted_phases() {
        let source = "model M {
            const flag: Bool
            predicate Match = flag
            predicate NoMatch = flag and not flag
            scenario S {}
            find instance Match in S
            find instance NoMatch in S
        }";
        let doc = prepare(source).unwrap();
        for (property, work, verdict, target, facts, typed) in [
            ("Match", 10_000, "instance_found", true, false, true),
            ("NoMatch", 10_000, "instance_not_found", true, true, true),
            ("Match", 2, "cutoff", true, false, false),
            ("Match", 0, "cutoff", false, false, false),
        ] {
            let (_, reference) = check_owned(&doc, "S", property, work).unwrap();
            let measured = measure(source, "S", property, work).unwrap();
            assert_eq!(measured["outcome"], verdict);
            assert_eq!(measured["instance"], json!(reference.instance));
            assert_eq!(measured["work"]["target"], json!(reference.target));
            assert_eq!(measured["work"]["facts"], json!(reference.facts));
            assert_eq!(
                measured["work"]["verification"],
                json!(reference.verification)
            );
            let phases = &measured["phase_ns"];
            for (phase, ran) in [
                ("compile", true),
                ("target_prepare", target),
                ("target_solve", target),
                ("facts_prepare", facts),
                ("facts_solve", facts),
                ("decode_assignment", typed),
                ("elaborate_typed_check", typed),
                ("evaluate_typed_check", typed),
                ("materialize_instance", typed),
            ] {
                assert_eq!(
                    phases[phase].as_u64().is_some(),
                    ran,
                    "{property}/{work}/{phase}"
                );
            }
        }
    }
}
