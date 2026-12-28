//! Emit canonical clauses from checked Workbench input for backend comparison.

use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::Path;

use model_workbench::{Outcome, SOURCE_BYTE_LIMIT, prepare, satisfiability};

#[cfg(all(
    feature = "owned-structural-solver",
    feature = "instrumentation",
    not(target_family = "wasm")
))]
#[path = "structural_clause_probe/profile.rs"]
mod profile;

#[cfg(all(
    feature = "owned-structural-solver",
    feature = "instrumentation",
    not(target_family = "wasm")
))]
#[path = "structural_clause_probe/enumeration.rs"]
mod enumeration;

#[cfg(all(
    feature = "owned-structural-solver",
    feature = "instrumentation",
    not(target_family = "wasm")
))]
#[path = "structural_clause_probe/verified_profile.rs"]
mod verified_profile;

fn target_fits(
    clauses: usize,
    occurrences: usize,
    clause_limit: usize,
    literal_limit: usize,
) -> bool {
    clauses < clause_limit && occurrences < literal_limit
}

fn export(
    source: &str,
    scenario: &str,
    property: &str,
    require_target: bool,
    mut output: impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let formula = satisfiability::compile(&prepare(source)?, scenario, property)?;
    if require_target
        && !target_fits(
            formula.clauses.len(),
            formula.literal_occurrences,
            satisfiability::CLAUSE_LIMIT,
            satisfiability::LITERAL_LIMIT,
        )
    {
        return Err("target unit would exceed the DIMACS clause or occurrence limit".into());
    }
    writeln!(
        output,
        "p cnf {} {}",
        formula.variables,
        formula.clauses.len() + usize::from(require_target)
    )?;
    for clause in &formula.clauses {
        for literal in clause {
            write!(output, "{literal} ")?;
        }
        writeln!(output, "0")?;
    }
    if require_target {
        writeln!(output, "{} 0", formula.target)?;
    }
    output.flush()?;
    Ok(())
}

#[cfg(feature = "owned-structural-solver")]
fn solve_owned(
    source: &str,
    scenario: &str,
    property: &str,
    work: &std::ffi::OsStr,
    mode: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::num::NonZeroU64;
    use std::time::Instant;

    use model_workbench::satisfiability::{OwnedLearningMode, OwnedStructuralAnswer};

    let learning_mode = match mode {
        "scan" => OwnedLearningMode::Scan,
        "indexed" => OwnedLearningMode::Indexed,
        "minimized-scan" => OwnedLearningMode::MinimizedScan,
        "minimized-indexed" => OwnedLearningMode::MinimizedIndexed,
        _ => return Err("expected scan, indexed, minimized-scan, or minimized-indexed".into()),
    };

    let budget = work
        .to_str()
        .ok_or("work allowance must be UTF-8")?
        .parse::<NonZeroU64>()?;
    let start = Instant::now();
    let document = prepare(source)?;
    let prepared = start.elapsed();
    let answer = satisfiability::solve_owned_with_mode(
        &document,
        scenario,
        property,
        budget,
        None,
        learning_mode,
    )?;
    let solved = start.elapsed() - prepared;
    let (verdict, assignment) = match answer {
        OwnedStructuralAnswer::Match { assignment } => ("match", Some(assignment)),
        OwnedStructuralAnswer::NoMatch => ("no_match", None),
        OwnedStructuralAnswer::Violation { assignment } => ("violation", Some(assignment)),
        OwnedStructuralAnswer::Holds => ("holds", None),
        OwnedStructuralAnswer::NoAdmissibleConfiguration => ("no_admissible_configuration", None),
        OwnedStructuralAnswer::Cutoff => ("cutoff", None),
        OwnedStructuralAnswer::LearnedStorageCutoff => ("learned_storage_cutoff", None),
        OwnedStructuralAnswer::Unsupported => ("unsupported", None),
    };
    let mut output = BufWriter::new(io::stdout().lock());
    serde_json::to_writer(
        &mut output,
        &serde_json::json!({
            "schema": "model-workbench/structural-solver-probe/v2",
            "source_sha256": document.source_sha256(),
            "scenario": scenario,
            "property": property,
            "solver_mode": mode,
            "verdict": verdict,
            "assignment": assignment,
            "search_work": budget.get().to_string(),
            "parse_us": prepared.as_micros().to_string(),
            "lower_solve_verify_us": solved.as_micros().to_string(),
        }),
    )?;
    writeln!(output)?;
    output.flush()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [path, scenario, property, mode, options @ ..] = args.as_slice() else {
        return Err(
            "usage: structural_clause_probe MODEL SCENARIO PROPERTY facts|target|verify|owned|profile-owned|profile-verified|enumerate-owned-study [OPTIONS]".into(),
        );
    };
    let scenario = scenario.to_str().ok_or("scenario must be UTF-8")?;
    let property = property.to_str().ok_or("property must be UTF-8")?;
    let mut source = String::new();
    File::open(Path::new(path))?
        .take((SOURCE_BYTE_LIMIT + 1) as u64)
        .read_to_string(&mut source)?;
    match (mode.to_str(), options) {
        (Some("facts" | "target"), []) => export(
            &source,
            scenario,
            property,
            mode == "target",
            BufWriter::new(io::stdout().lock()),
        ),
        (Some("verify"), []) => {
            // A complete assignment from the owned probe is a compact JSON Boolean array.
            const ASSIGNMENT_BYTE_LIMIT: u64 = 128 * 1024;
            let mut input = Vec::new();
            io::stdin()
                .lock()
                .take(ASSIGNMENT_BYTE_LIMIT + 1)
                .read_to_end(&mut input)?;
            if input.len() as u64 > ASSIGNMENT_BYTE_LIMIT {
                return Err("assignment exceeds its byte limit".into());
            }
            let assignment: Vec<bool> = serde_json::from_slice(&input)?;
            let document = prepare(&source)?;
            let formula = satisfiability::compile(&document, scenario, property)?;
            match formula.verify_match(&document, &assignment, None)? {
                Outcome::InstanceFound | Outcome::Violation => Ok(()),
                Outcome::Cutoff => Err("typed witness check exhausted its work budget".into()),
                _ => Err("typed witness check did not find an instance".into()),
            }
        }
        #[cfg(feature = "owned-structural-solver")]
        (Some("owned"), [work]) => solve_owned(&source, scenario, property, work, "scan"),
        #[cfg(feature = "owned-structural-solver")]
        (Some("owned"), [work, mode]) => solve_owned(
            &source,
            scenario,
            property,
            work,
            mode.to_str().ok_or("solver mode must be UTF-8")?,
        ),
        #[cfg(all(
            feature = "owned-structural-solver",
            feature = "instrumentation",
            not(target_family = "wasm")
        ))]
        (Some("profile-owned"), [work]) => profile::run(
            &source,
            scenario,
            property,
            work,
            BufWriter::new(io::stdout().lock()),
        ),
        #[cfg(all(
            feature = "owned-structural-solver",
            feature = "instrumentation",
            not(target_family = "wasm")
        ))]
        (Some("enumerate-owned-study"), [work, limit]) => enumeration::run(
            &source, scenario, property, work, limit, None, BufWriter::new(io::stdout().lock()),
        ),
        #[cfg(all(
            feature = "owned-structural-solver",
            feature = "instrumentation",
            not(target_family = "wasm")
        ))]
        (Some("enumerate-owned-study"), [work, limit, after]) => enumeration::run(
            &source, scenario, property, work, limit, Some(after), BufWriter::new(io::stdout().lock()),
        ),
        #[cfg(all(
            feature = "owned-structural-solver",
            feature = "instrumentation",
            not(target_family = "wasm")
        ))]
        (Some("profile-verified"), [work, trials]) => verified_profile::run(
            &source, scenario, property, work, trials, BufWriter::new(io::stdout().lock()),
        ),
        _ => Err("expected facts, target, verify, owned WORK [MODE], profile-owned WORK, profile-verified WORK TRIALS, or enumerate-owned-study WORK LIMIT [CURSOR|-]".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::{export, target_fits};

    #[test]
    fn target_export_adds_exactly_one_unit_clause() {
        let source = "model M {
            const flag: Bool
            predicate P = flag
            scenario S {}
            find instance P in S
        }";
        let mut facts = Vec::new();
        let mut target = Vec::new();
        export(source, "S", "P", false, &mut facts).unwrap();
        export(source, "S", "P", true, &mut target).unwrap();
        assert_eq!(facts, b"p cnf 2 1\n1 0\n");
        assert_eq!(target, b"p cnf 2 2\n1 0\n2 0\n");
    }

    #[test]
    fn preflight_reserves_one_clause_and_one_occurrence() {
        assert!(target_fits(3, 7, 4, 8));
        assert!(!target_fits(4, 7, 4, 8));
        assert!(!target_fits(3, 8, 4, 8));
    }
}
