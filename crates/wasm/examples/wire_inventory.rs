use std::io::{self, Write};

fn main() -> Result<(), serde_json::Error> {
    let mut out = io::stdout().lock();
    serde_json::to_writer_pretty(&mut out, model_workbench::wire::OPERATIONS)?;
    writeln!(out).map_err(serde_json::Error::io)
}
