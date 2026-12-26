//! Run named protocol mutations against declared behavioral properties.
mod check;
mod score;

use std::{
    collections::BTreeSet,
    env,
    fs::{self, File},
    io::Write,
    path::Path,
    process::ExitCode,
};

use model_workbench::{
    ContrastAssessment, ContrastOptions, ContrastStatus, DEFAULT_WORK_LIMIT, Diagnostic,
    DiagnosticKind, Document, QueryKind, SelectionInfo, assess_behavior_contrast, describe,
    inspect_fairness_assumptions, prepare, select_query_inputs,
};
use serde::{Deserialize, Serialize};

use check::{Budget, Observation};
use score::{Activation, Score, Verdict, classify};

const SOURCE: &str = include_str!("../../../../examples/durable-inbox/durable_inbox.model");
const DECLARATIONS: &str = include_str!("durable_inbox/declarations.model");
const MANIFEST: &str = include_str!("durable_inbox/mutations.json");
type Result<T> = std::result::Result<T, String>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    reference: String,
    changed_binding: String,
    properties: Vec<String>,
    mutations: Vec<Mutation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mutation {
    id: String,
    scenario: String,
    activation: String,
}

#[derive(Serialize)]
struct Matrix {
    source_sha256: String,
    reference: String,
    changed_binding: String,
    work_limit: String,
    known_work: String,
    unknown_charge: bool,
    mutations: Vec<MutationReport>,
}

impl Matrix {
    fn complete(&self) -> bool {
        self.mutations.iter().all(|mutation| {
            mutation.properties.iter().all(|cell| {
                cell.score != Score::Inconclusive
                    && cell
                        .contrast
                        .as_deref()
                        .is_none_or(|status| status != "cutoff" && !status.starts_with("error:"))
            })
        })
    }
}

#[derive(Serialize)]
struct MutationReport {
    id: String,
    scenario: String,
    reference_instance: Option<model_workbench::Instance>,
    mutant_instance: Option<model_workbench::Instance>,
    activation_property: String,
    reference_activation: Observation,
    mutant_activation: Observation,
    properties: Vec<Cell>,
}

#[derive(Serialize)]
struct Cell {
    property: String,
    reference: Observation,
    mutant: Observation,
    score: Score,
    contrast: Option<String>,
    reason: Option<String>,
}

fn main() -> ExitCode {
    match run(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(complete) => ExitCode::from(if complete { 0 } else { 3 }),
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> Result<bool> {
    let (source, manifest, output, rest) = match args {
        [flag, output, rest @ ..] if flag == "--durable-inbox" => {
            let prefix = SOURCE.trim_end().strip_suffix('}').expect("model body");
            (
                format!("{prefix}{DECLARATIONS}}}\n"),
                MANIFEST.to_owned(),
                output,
                rest,
            )
        }
        [model, manifest, output, rest @ ..] => (
            fs::read_to_string(model).map_err(io_error)?,
            fs::read_to_string(manifest).map_err(io_error)?,
            output,
            rest,
        ),
        _ => return Err(usage()),
    };
    let limit = match rest {
        [] => DEFAULT_WORK_LIMIT,
        [limit] => limit.parse().map_err(|_| usage())?,
        _ => return Err(usage()),
    };
    let manifest: Manifest = serde_json::from_str(&manifest).map_err(|error| error.to_string())?;
    let document = prepare(&source).map_err(|error| error.message)?;
    let output = Path::new(output);
    fs::create_dir(output).map_err(io_error)?;
    fs::write(output.join("model.model"), &source).map_err(io_error)?;
    let matrix = measure(&document, manifest, output, limit)?;
    let complete = matrix.complete();
    println!(
        "{}",
        serde_json::to_string_pretty(&matrix).map_err(|error| error.to_string())?
    );
    Ok(complete)
}

fn usage() -> String {
    "usage: mutation_matrix (--durable-inbox | MODEL MANIFEST) NEW_OUTPUT_DIR [WORK_LIMIT]".into()
}

fn io_error(error: std::io::Error) -> String {
    error.to_string()
}

fn measure(document: &Document, manifest: Manifest, output: &Path, limit: u64) -> Result<Matrix> {
    if manifest.mutations.is_empty() || manifest.properties.is_empty() {
        return Err("declare at least one mutation and property".into());
    }
    let description = describe(document).map_err(|error| error.message)?;
    for name in manifest
        .properties
        .iter()
        .chain(manifest.mutations.iter().map(|m| &m.id))
    {
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(format!("invalid artifact name: {name}"));
        }
    }
    if manifest.properties.iter().collect::<BTreeSet<_>>().len() != manifest.properties.len()
        || manifest
            .mutations
            .iter()
            .map(|m| &m.id)
            .collect::<BTreeSet<_>>()
            .len()
            != manifest.mutations.len()
    {
        return Err("duplicate mutation id or property".into());
    }
    let mut budget = Budget {
        remaining: limit,
        known_work: 0,
        unknown_charge: false,
    };
    let mut mutations = Vec::new();
    for mutation in manifest.mutations {
        let reference = &manifest.reference;
        let mutant = &mutation.scenario;
        let activation = &mutation.activation;
        let inputs = |scenario: &str, name: &str, allowed: &[QueryKind]| {
            if !description
                .queries
                .iter()
                .any(|q| q.scenario == scenario && q.property == name && allowed.contains(&q.kind))
            {
                return Err(format!("missing or incompatible query {scenario}/{name}"));
            }
            let inputs = select_query_inputs(document, scenario, name).map_err(|e| e.message)?;
            if !inputs.unbound_constants.is_empty() {
                return Err(format!("unbound constants in {scenario}/{name}"));
            }
            Ok(inputs.selection)
        };
        let reference_activation_inputs = inputs(reference, activation, &[QueryKind::Reachable]);
        let mutant_activation_inputs = inputs(mutant, activation, &[QueryKind::Reachable]);
        let resolved = |scenario: &str, activation_inputs: &Result<SelectionInfo>| {
            activation_inputs.as_ref().ok().cloned().or_else(|| {
                manifest.properties.iter().find_map(|property| {
                    inputs(
                        scenario,
                        property,
                        &[QueryKind::Invariant, QueryKind::Temporal],
                    )
                    .ok()
                })
            })
        };
        let reference_selection = resolved(reference, &reference_activation_inputs);
        let mutant_selection = resolved(mutant, &mutant_activation_inputs);
        let change_error = match (&reference_selection, &mutant_selection) {
            (Some(left), Some(right)) => {
                validate_change(left, right, &manifest.changed_binding).err()
            }
            _ => Some("could not resolve both mutation configurations".into()),
        };
        let directory = output.join(&mutation.id);
        fs::create_dir(&directory).map_err(io_error)?;
        let mut observe =
            |scenario: &str, property: &str, inputs: Result<SelectionInfo>| match inputs {
                Ok(_) => budget.observe(document, scenario, property),
                Err(error) => Observation::unavailable("error", error),
            };
        let reference_activation = observe(reference, activation, reference_activation_inputs);
        let mutant_activation = observe(mutant, activation, mutant_activation_inputs);
        save_trace(
            &directory.join("reference-activation.json"),
            &reference_activation,
        )?;
        save_trace(
            &directory.join("mutant-activation.json"),
            &mutant_activation,
        )?;
        let exercised = match (reference_activation.outcome, mutant_activation.outcome) {
            ("unreachable", "found") => Activation::Exercised,
            ("unreachable", "unreachable") => Activation::Unreachable,
            _ => Activation::Unknown,
        };
        let mut properties = Vec::new();
        for property in &manifest.properties {
            let kinds = [QueryKind::Invariant, QueryKind::Temporal];
            let mut observe = |scenario: &str| match inputs(scenario, property, &kinds) {
                Ok(_) => budget.observe(document, scenario, property),
                Err(error) => Observation::unavailable("error", error),
            };
            let reference_result = observe(reference);
            let mutant_result = observe(mutant);
            let temporal = description.queries.iter().any(|query| {
                query.property == *property
                    && (query.scenario == *reference || query.scenario == *mutant)
                    && query.kind == QueryKind::Temporal
            });
            let reason = if change_error.is_some() {
                change_error.clone()
            } else if temporal
                && verdict(&reference_result) != Verdict::Unknown
                && verdict(&mutant_result) != Verdict::Unknown
            {
                compare_fairness(&mut budget, document, reference, mutant, property).err()
            } else {
                None
            };
            save_trace(
                &directory.join(format!("{property}-reference.json")),
                &reference_result,
            )?;
            save_trace(
                &directory.join(format!("{property}-mutant.json")),
                &mutant_result,
            )?;
            let score = if reason.is_some() {
                Score::Inconclusive
            } else {
                classify(
                    verdict(&reference_result),
                    verdict(&mutant_result),
                    exercised,
                )
            };
            let contrast = (score == Score::Detected).then(|| {
                explain(
                    document,
                    property,
                    mutant,
                    reference,
                    &mutant_result,
                    &mut budget,
                )
            });
            properties.push(Cell {
                property: property.clone(),
                reference: reference_result,
                mutant: mutant_result,
                score,
                contrast,
                reason,
            });
        }
        mutations.push(MutationReport {
            id: mutation.id,
            scenario: mutation.scenario,
            reference_instance: reference_selection.map(instance),
            mutant_instance: mutant_selection.map(instance),
            activation_property: mutation.activation,
            reference_activation,
            mutant_activation,
            properties,
        });
    }
    Ok(Matrix {
        source_sha256: document.source_sha256().to_owned(),
        reference: manifest.reference,
        changed_binding: manifest.changed_binding,
        work_limit: limit.to_string(),
        known_work: budget.known_work.to_string(),
        unknown_charge: budget.unknown_charge,
        mutations,
    })
}

fn compare_fairness(
    budget: &mut Budget,
    document: &Document,
    reference: &str,
    mutant: &str,
    property: &str,
) -> Result<()> {
    let mut inspect = |scenario: &str| {
        if budget.remaining == 0 || budget.unknown_charge {
            return Err("no accountable work remains for fairness comparison".into());
        }
        match inspect_fairness_assumptions(
            document,
            scenario,
            property,
            None,
            Some(budget.remaining),
        ) {
            Ok(assumptions) => {
                budget.charge(assumptions.work);
                Ok(assumptions.obligations)
            }
            Err(error) => {
                budget.unknown_charge = true;
                Err(error.message)
            }
        }
    };
    let left = inspect(reference)?;
    let right = inspect(mutant)?;
    if left.len() != right.len() || !left.iter().all(|rule| right.contains(rule)) {
        return Err("mutation also changes grounded fairness obligations".into());
    }
    Ok(())
}

fn instance(selection: SelectionInfo) -> model_workbench::Instance {
    model_workbench::Instance {
        scope: selection.scope,
        bindings: selection.bindings,
    }
}

fn validate_change(reference: &SelectionInfo, mutant: &SelectionInfo, name: &str) -> Result<()> {
    if reference.scope != mutant.scope || reference.bindings.len() != mutant.bindings.len() {
        return Err("mutation changes scope or binding names".into());
    }
    let mut changed = Vec::new();
    for (left, right) in reference.bindings.iter().zip(&mutant.bindings) {
        if left.name != right.name {
            return Err("mutation changes binding names".into());
        }
        if left.value != right.value {
            changed.push(left.name.as_str());
        }
    }
    if changed != [name] {
        return Err(format!(
            "expected only binding {name} to differ; observed {changed:?}"
        ));
    }
    Ok(())
}

fn verdict(check: &Observation) -> Verdict {
    match check.outcome {
        "holds" => Verdict::Holds,
        "violation" => Verdict::Violates,
        _ => Verdict::Unknown,
    }
}

fn save_trace(path: &Path, observation: &Observation) -> Result<()> {
    if let Some(bytes) = &observation.trace {
        File::create_new(path)
            .and_then(|mut file| file.write_all(bytes))
            .map_err(io_error)?;
    }
    Ok(())
}

fn explain(
    document: &Document,
    property: &str,
    mutant: &str,
    reference: &str,
    observation: &Observation,
    budget: &mut Budget,
) -> String {
    if budget.remaining == 0 || budget.unknown_charge {
        return "cutoff".into();
    }
    let options = ContrastOptions {
        baseline_trace: observation.trace.as_deref(),
        work_limit: Some(budget.remaining),
        ..Default::default()
    };
    match assess_behavior_contrast(document, property, mutant, reference, &options) {
        Ok(report) => {
            budget.charge(report.work);
            budget.unknown_charge = report.stages.iter().any(|stage| stage.charged.is_none());
            match report.status {
                ContrastStatus::Complete => match report.assessment {
                    Some(ContrastAssessment::Behavior(assessment)) => {
                        assessment.disposition().unwrap_or("unavailable").into()
                    }
                    _ => "unavailable".into(),
                },
                ContrastStatus::Cutoff(_) => "cutoff".into(),
                ContrastStatus::Error(error) => contrast_error(error),
            }
        }
        Err(error) => contrast_error(error),
    }
}

fn contrast_error(error: Diagnostic) -> String {
    match error.kind {
        DiagnosticKind::Unsupported => format!("unsupported: {}", error.message),
        DiagnosticKind::Cutoff => "cutoff".into(),
        _ => format!("error: {}", error.message),
    }
}

#[cfg(test)]
mod tests;
