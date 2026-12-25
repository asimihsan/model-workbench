use model_workbench::{CheckOptions, Diagnostic, compare_fairness_reusing_graph, prepare};

fn main() -> Result<(), Diagnostic> {
    let source = include_str!("../../../examples/fair-lock/fair_lock.model");
    let document = prepare(source)?;
    let (comparison, reuse) = compare_fairness_reusing_graph(
        &document,
        "NoStarvation",
        &["Weak", "Strong"],
        None,
        &CheckOptions::default(),
    )?;
    for probe in comparison.probes {
        let report = probe.check.result?;
        println!("{}: {:?}", probe.scenario, report.outcome);
    }
    println!("Graphs built: {}, reused: {}", reuse.builds, reuse.hits);
    Ok(())
}
