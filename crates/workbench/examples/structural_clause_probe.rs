//! Emit canonical clauses from checked Workbench input for backend comparison.

use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::Path;

use model_workbench::{SOURCE_BYTE_LIMIT, prepare, satisfiability};

fn export(
    source: &str,
    scenario: &str,
    property: &str,
    require_target: bool,
    mut output: impl Write,
) -> Result<(), Box<dyn std::error::Error>> {
    let formula = satisfiability::compile(&prepare(source)?, scenario, property)?;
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
        return Err("usage: structural_clause_probe MODEL SCENARIO PROPERTY facts|target".into());
    };
    let require_target = match mode.to_str() {
        Some("facts") => false,
        Some("target") => true,
        _ => return Err("mode must be facts or target".into()),
    };
    let scenario = scenario.to_str().ok_or("scenario must be UTF-8")?;
    let property = property.to_str().ok_or("property must be UTF-8")?;
    let mut source = String::new();
    File::open(Path::new(path))?
        .take((SOURCE_BYTE_LIMIT + 1) as u64)
        .read_to_string(&mut source)?;
    export(
        &source,
        scenario,
        property,
        require_target,
        BufWriter::new(io::stdout().lock()),
    )
}

#[cfg(test)]
mod tests {
    use super::export;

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
}
