use std::{ffi::OsStr, io::Write, time::Instant};

use model_workbench::{
    Document, prepare,
    satisfiability::{
        PhaseTimings, VerifiedStructuralCheck, check_owned_verified_profiled, compile,
    },
};
use serde_json::{Value, json};

use super::profile::outcome_name;

pub(super) fn run(
    source: &str,
    scenario: &str,
    property: &str,
    work: &OsStr,
    trials: &OsStr,
    mut output: impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let work = work
        .to_str()
        .ok_or("work allowance must be UTF-8")?
        .parse()?;
    let trials = trials
        .to_str()
        .ok_or("trial count must be UTF-8")?
        .parse()?;
    if !(1..=128).contains(&trials) {
        return Err("verified profiling requires 1 to 128 trials".into());
    }
    let started = Instant::now();
    let document = prepare(source)?;
    let parse_ns = started.elapsed().as_nanos().to_string();

    let (reference, first) = sample(&document, scenario, property, work, false)?;
    let mut samples = Vec::with_capacity(trials);
    samples.push(first);
    for _ in 1..trials {
        let (checked, timing) = sample(&document, scenario, property, work, false)?;
        if !same_evidence(&reference, &checked) {
            return Err("verified evidence changed between trials".into());
        }
        samples.push(timing);
    }
    let formula = compile(&document, scenario, property)?;
    serde_json::to_writer(
        &mut output,
        &json!({
            "schema": "model-workbench/verified-structural-phase-profile/v1",
            "revision": option_env!("MODEL_WORKBENCH_REVISION"),
            "source_sha256": document.source_sha256(),
            "scenario": scenario,
            "property": property,
            "work_limit": work.to_string(),
            "parse_ns": parse_ns,
            "facts_formula": {
                "variables": formula.variables,
                "clauses": formula.clauses.len(),
                "literal_occurrences": formula.literal_occurrences,
            },
            "evidence": evidence(&reference),
            "samples": samples,
        }),
    )?;
    writeln!(output)?;
    output.flush()?;
    Ok(())
}

#[derive(serde::Serialize)]
struct Sample {
    check_ns: String,
    phase_ns: PhaseTimings,
}

fn sample(
    document: &Document,
    scenario: &str,
    property: &str,
    work: u64,
    retain_proof: bool,
) -> Result<(VerifiedStructuralCheck, Sample), model_workbench::Diagnostic> {
    let started = Instant::now();
    let (report, phase_ns) =
        check_owned_verified_profiled(document, scenario, property, work, retain_proof)?;
    let check_ns = started.elapsed().as_nanos().to_string();
    Ok((report, Sample { check_ns, phase_ns }))
}

fn same_evidence(first: &VerifiedStructuralCheck, next: &VerifiedStructuralCheck) -> bool {
    first.answer == next.answer
        && first.instance == next.instance
        && first.cutoff == next.cutoff
        && first.work_limit == next.work_limit
        && first.target == next.target
        && first.facts == next.facts
        && first.verification == next.verification
        && first.proof_verification == next.proof_verification
        && first.contradiction.as_ref().map(|proof| proof.phase)
            == next.contradiction.as_ref().map(|proof| proof.phase)
}

fn evidence(report: &VerifiedStructuralCheck) -> Value {
    json!({
        "outcome": outcome_name(&report.answer),
        "cutoff": report.cutoff,
        "instance": report.instance,
        "contradiction": report.contradiction.as_ref().map(|proof| proof.phase),
        "retained_proof": report.contradiction.as_ref().and_then(|proof| proof.artifact.as_ref()).is_some(),
        "work": {
            "target": report.target,
            "facts": report.facts,
            "typed_verification": report.verification,
            "proof_verification": report.proof_verification,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use model_workbench::satisfiability::check_owned_verified;

    #[test]
    fn profile_preserves_the_verified_verdict_and_charges() {
        let source = "model Flags {
            const ready: Bool
            fact Legal = ready
            invariant Valid = ready
            predicate Available = ready
            scenario S {}
            check Valid in S
            find instance Available in S
        }";
        let admissible = prepare(source).unwrap();
        let inconsistent =
            prepare(&source.replace("fact Legal = ready", "fact Legal = false")).unwrap();
        let verified = check_owned_verified(&admissible, "S", "Valid", 10_000, false).unwrap();
        for (document, property, work, retain, verdict, checks_proof, encodes_proof) in [
            (
                &admissible,
                "Available",
                10_000,
                false,
                "instance_found",
                false,
                false,
            ),
            (&admissible, "Valid", 10_000, false, "holds", true, false),
            (&admissible, "Valid", 10_000, true, "holds", true, true),
            (
                &inconsistent,
                "Valid",
                10_000,
                false,
                "no_admissible_configuration",
                true,
                false,
            ),
            (
                &admissible,
                "Valid",
                verified.work_used() - 1,
                true,
                "cutoff",
                true,
                false,
            ),
            (&admissible, "Valid", 0, false, "cutoff", false, false),
        ] {
            let original = check_owned_verified(document, "S", property, work, retain).unwrap();
            let (checked, measured) = sample(document, "S", property, work, retain).unwrap();
            assert_eq!(outcome_name(&checked.answer), verdict);
            assert!(same_evidence(&checked, &original));
            assert_eq!(evidence(&checked), evidence(&original));
            let phases = serde_json::to_value(measured.phase_ns).unwrap();
            let outer: u64 = measured.check_ns.parse().unwrap();
            assert!(
                phases
                    .as_object()
                    .unwrap()
                    .values()
                    .filter_map(Value::as_u64)
                    .sum::<u64>()
                    <= outer
            );
            assert!(phases["elaborate_query"].as_u64().is_some());
            assert!(phases["compile"].as_u64().is_some());
            assert_eq!(
                phases["target_solve"].as_u64().is_some(),
                original.target.is_some()
            );
            assert_eq!(
                phases["facts_solve"].as_u64().is_some(),
                original.facts.is_some()
            );
            assert_eq!(
                phases["evaluate_typed_check"].as_u64().is_some(),
                original.verification.is_some()
            );
            assert_eq!(phases["proof_check"].as_u64().is_some(), checks_proof);
            assert_eq!(phases["proof_encode"].as_u64().is_some(), encodes_proof);
        }
    }
}
