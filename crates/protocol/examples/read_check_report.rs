//! Read complete v2 reports with the protocol crate alone.

use std::{env, error::Error, fs::File, io::Read, path::PathBuf};

use model_workbench_protocol::check::v2::{Check, Envelope, Report};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let kind = args.next();
    let path = args.next().map(PathBuf::from);
    let (Some(kind), Some(path), None) = (kind, path, args.next()) else {
        return Err("usage: read_check_report single|batch REPORT.json".into());
    };

    let limit = match kind.to_str() {
        Some("single") => 16 * 1024 * 1024,
        Some("batch") => 64 * 1024 * 1024,
        _ => return Err("choose single or batch to match the report's schema".into()),
    };
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;

    if kind == "single" {
        let report = Report::decode(&bytes)?;
        print_check(
            &report.request.scenario,
            &report.request.property,
            &report.check,
            report.request.pinned.is_some(),
        );
    } else {
        let report = Envelope::decode(&bytes)?;
        if let Some(error) = &report.header.diagnostic {
            println!("Batch preparation failed: {}", error.message);
        }
        for row in &report.rows {
            print_check(&row.query.scenario, &row.query.property, &row.check, false);
        }
        println!("Completed {} checks.", report.totals.completed.0);
    }
    Ok(())
}

fn print_check(scenario: &str, property: &str, check: &Check<'_>, pinned: bool) {
    let scope = if pinned {
        " [pinned configuration]"
    } else {
        ""
    };
    match check {
        Check::Checked { result } => {
            println!("{scenario} / {property}: {:?}{scope}", result.verdict);
        }
        Check::Error { diagnostic } => {
            println!("{scenario} / {property}: {}{scope}", diagnostic.message);
        }
    }
}
