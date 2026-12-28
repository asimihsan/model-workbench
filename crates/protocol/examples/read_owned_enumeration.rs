//! Read a bounded SAT-order report without linking the model checker.

use std::{env, error::Error, fs::File, io::Read};

use model_workbench_protocol::owned_enumeration::{REPORT_BYTE_LIMIT, Report};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let (Some(path), None) = (args.next(), args.next()) else {
        return Err("usage: read_owned_enumeration REPORT.json".into());
    };
    let mut bytes = Vec::new();
    File::open(path)?
        .take(REPORT_BYTE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    let report = Report::decode(&bytes)?;
    println!(
        "{} / {}: {:?}, {} results after position {}",
        report.scenario,
        report.property,
        report.completion,
        report.configurations.len(),
        report.start_position,
    );
    if let Some(cursor) = report.next_cursor {
        println!("Continue after position {}.", cursor.position);
    }
    Ok(())
}
