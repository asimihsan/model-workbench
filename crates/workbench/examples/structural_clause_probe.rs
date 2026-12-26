//! Emit canonical clauses from checked Workbench input for backend comparison.

use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::Path;

use model_workbench::{Outcome, SOURCE_BYTE_LIMIT, prepare, satisfiability};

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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [path, scenario, property, mode] = args.as_slice() else {
        return Err(
            "usage: structural_clause_probe MODEL SCENARIO PROPERTY facts|target|verify".into(),
        );
    };
    let scenario = scenario.to_str().ok_or("scenario must be UTF-8")?;
    let property = property.to_str().ok_or("property must be UTF-8")?;
    let mut source = String::new();
    File::open(Path::new(path))?
        .take((SOURCE_BYTE_LIMIT + 1) as u64)
        .read_to_string(&mut source)?;
    match mode.to_str() {
        Some("facts" | "target") => export(
            &source,
            scenario,
            property,
            mode == "target",
            BufWriter::new(io::stdout().lock()),
        ),
        Some("verify") => {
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
                Outcome::InstanceFound => Ok(()),
                Outcome::Cutoff => Err("typed witness check exhausted its work budget".into()),
                _ => Err("typed witness check did not find an instance".into()),
            }
        }
        _ => Err("mode must be facts, target or verify".into()),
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
