use model_workbench::{
    CheckOptions, Diagnostic, FairnessSetting, compare_fairness_minimality, prepare,
};

fn main() -> Result<(), Diagnostic> {
    let source = include_str!("../../../examples/fair-lock/fair_lock.model");
    let document = prepare(source)?;
    let settings = [
        FairnessSetting {
            scenario: "Weak",
            coordinates: &[0],
        },
        FairnessSetting {
            scenario: "Strong",
            coordinates: &[1],
        },
    ];
    let report = compare_fairness_minimality(
        &document,
        "NoStarvation",
        &settings,
        None,
        &CheckOptions::default(),
    )?;
    for (setting, status) in settings.iter().zip(report.minimality) {
        println!("{}: {:?}", setting.scenario, status);
    }
    Ok(())
}
