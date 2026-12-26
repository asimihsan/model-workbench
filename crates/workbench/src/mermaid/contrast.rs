//! Mermaid output for a verified baseline and its behavioral projection.

use crate::{
    BehaviorAssessment, BehaviorPath, ContrastAssessment, ContrastReport, Diagnostic,
    DiagnosticKind, STUTTER_ACTION,
};

use super::{
    Diagram, MermaidOptions, WitnessDiagramInput, WitnessEnding,
    text::{bounded_text, escape, note_text_with_width, yaml_quoted},
};

const STEP_LIMIT: usize = 512;
const PARTICIPANT_LIMIT: usize = 128;
const BYTE_LIMIT: usize = 512 * 1024;
const LINE_LIMIT: usize = 4096;
// Notes spanning participants can be narrower than ordinary witness notes.
const NOTE_COLUMNS: usize = 36;

/// Draw a verified baseline schedule once and annotate its alternative projection.
pub fn behavior_mermaid(
    report: &ContrastReport,
    options: &MermaidOptions,
) -> Result<String, Diagnostic> {
    let Some(ContrastAssessment::Behavior(assessment)) = &report.assessment else {
        return Err(unavailable());
    };
    let replay = report
        .baseline
        .trace
        .as_ref()
        .ok_or_else(unavailable)?
        .replay();
    if replay.witness.steps.len() > STEP_LIMIT {
        return Err(too_large());
    }
    let mut layout = Diagram {
        input: WitnessDiagramInput {
            selection: &replay.selection,
            instance: None,
            ending: WitnessEnding::Replayed,
            witness: &replay.witness,
            lasso: None,
        },
        options,
        participants: Vec::new(),
        out: String::new(),
    };
    let mut out = String::new();
    let title = options.caption.as_deref().unwrap_or("Behavior contrast");
    check_length(title)?;
    append(
        &mut out,
        &format!(
            "---\ntitle: \"{}\"\n---\nsequenceDiagram",
            yaml_quoted(title)
        ),
    )?;
    for name in &options.style.participants {
        register(&mut layout, &mut out, name)?;
    }
    for step in &replay.witness.steps {
        if step.action != STUTTER_ACTION {
            let (from, to) = layout.lane(&step.action);
            register(&mut layout, &mut out, &from)?;
            register(&mut layout, &mut out, &to)?;
        }
    }
    if layout.participants.is_empty() {
        register(&mut layout, &mut out, &replay.selection.model)?;
    }
    let everyone = layout.everyone();
    note(&mut out, &everyone, &[
        format!("Baseline {} and alternative {}", report.baseline.scenario, report.alternative.scenario),
        "This diagram shows one schedule. Consult the independent checks for property verdicts.".to_owned(),
    ])?;
    difference(&mut out, &everyone, report, assessment, 0, options)?;
    if matches!(assessment.path, BehaviorPath::InitialRejected) {
        note(
            &mut out,
            &everyone,
            &["Alternative initial state rejected".to_owned()],
        )?;
    }
    for (index, step) in replay.witness.steps.iter().enumerate() {
        let call = index + 1;
        if index == assessment.completed_steps {
            note(
                &mut out,
                &everyone,
                &["Remaining calls show the baseline only".to_owned()],
            )?;
        }
        if step.action == STUTTER_ACTION {
            note(&mut out, &everyone, &[format!("{call}. nothing happens")])?;
        } else {
            let label = if let Some(template) = options
                .style
                .actions
                .get(&step.action)
                .and_then(|style| style.label.as_deref())
            {
                styled_label(call, step, template, options)?
            } else {
                let mut label = format!("{call}. {}(", step.action);
                for (index, argument) in step.arguments.iter().enumerate() {
                    if index > 0 {
                        label.push_str(", ");
                    }
                    let available = LINE_LIMIT.checked_sub(label.len()).ok_or_else(too_large)?;
                    let binding = bounded_text(
                        format_args!("{}={}", argument.name, argument.value),
                        available,
                    )
                    .ok_or_else(too_large)?;
                    label.push_str(&binding);
                }
                label.push(')');
                label
            };
            check_length(&label)?;
            let (from, to) = layout.lane(&step.action);
            append(
                &mut out,
                &format!(
                    "    {}->>{}: {}",
                    layout.id(&from),
                    layout.id(&to),
                    escape(&label)
                ),
            )?;
        }
        if let BehaviorPath::Blocked(blocked) = &assessment.path
            && blocked.call == call
        {
            let mut lines = vec![format!(
                "{} cannot take this call",
                report.alternative.scenario
            )];
            if let Some(guard) = &assessment.blocked_guard_excerpt {
                lines.push(format!("False guard: {guard}"));
            }
            note(&mut out, &everyone, &lines)?;
        }
        difference(&mut out, &everyone, report, assessment, call, options)?;
    }
    if matches!(assessment.path, BehaviorPath::Unfinished) {
        note(
            &mut out,
            &everyone,
            &[format!(
                "Alternative projection incomplete after {} calls",
                assessment.completed_steps
            )],
        )?;
    } else if matches!(assessment.path, BehaviorPath::Completed)
        && assessment.first_difference.is_none()
    {
        note(
            &mut out,
            &everyone,
            &["No state difference on this schedule".to_owned()],
        )?;
    }
    Ok(out)
}

fn styled_label(
    call: usize,
    step: &crate::Step,
    mut template: &str,
    options: &MermaidOptions,
) -> Result<String, Diagnostic> {
    check_length(template)?;
    let mut label = format!("{call}. ");
    while let Some(open) = template.find('{') {
        label.push_str(&template[..open]);
        let after = &template[open + 1..];
        let argument = after.find('}').and_then(|close| {
            step.arguments
                .iter()
                .find(|binding| binding.name == after[..close])
                .map(|binding| (close, &binding.value))
        });
        if let Some((close, value)) = argument {
            let available = LINE_LIMIT.checked_sub(label.len()).ok_or_else(too_large)?;
            let text = match value {
                crate::Value::Atom(atom) if options.style.values.contains_key(&atom.name) => {
                    let alias = &options.style.values[&atom.name];
                    bounded_text(format_args!("{alias}"), available)
                }
                _ => bounded_text(format_args!("{value}"), available),
            }
            .ok_or_else(too_large)?;
            label.push_str(&text);
            template = &after[close + 1..];
        } else {
            label.push('{');
            template = after;
        }
        check_length(&label)?;
    }
    label.push_str(template);
    check_length(&label)?;
    Ok(label)
}

fn register(layout: &mut Diagram<'_>, out: &mut String, name: &str) -> Result<(), Diagnostic> {
    if !layout.participants.iter().any(|known| known == name) {
        if layout.participants.len() == PARTICIPANT_LIMIT {
            return Err(too_large());
        }
        check_length(name)?;
        append(
            out,
            &format!(
                "    participant p{} as {}",
                layout.participants.len(),
                escape(name)
            ),
        )?;
        layout.participants.push(name.to_owned());
    }
    Ok(())
}

fn difference(
    out: &mut String,
    over: &str,
    report: &ContrastReport,
    assessment: &BehaviorAssessment,
    state: usize,
    options: &MermaidOptions,
) -> Result<(), Diagnostic> {
    let Some(diff) = assessment
        .first_difference
        .as_ref()
        .filter(|diff| diff.state == state)
    else {
        return Ok(());
    };
    note(out, over, &[format!("First state difference at {state}")])?;
    for change in &diff.changes {
        let before = difference_value(
            &report.baseline.scenario,
            &change.name,
            &change.baseline,
            options,
        )?;
        let after = difference_value(
            &report.alternative.scenario,
            &change.name,
            &change.alternative,
            options,
        )?;
        note(out, over, &[before, after])?;
    }
    if diff.omitted != 0 {
        note(
            out,
            over,
            &[format!("{} more changed values omitted", diff.omitted)],
        )?;
    }
    Ok(())
}

fn difference_value(
    scenario: &str,
    name: &str,
    value: &crate::Value,
    options: &MermaidOptions,
) -> Result<String, Diagnostic> {
    let variable = options
        .style
        .variables
        .get(name)
        .filter(|alias| alias.as_str() != name);
    let atom = match value {
        crate::Value::Atom(atom) => options
            .style
            .values
            .get(&atom.name)
            .filter(|alias| alias.as_str() != atom.name),
        _ => None,
    };
    let mut text = bounded_text(format_args!("{scenario} {name}={value}"), LINE_LIMIT)
        .ok_or_else(too_large)?;
    if variable.is_some() || atom.is_some() {
        let words = variable.map_or(name, String::as_str);
        let suffix = match atom {
            Some(alias) => {
                bounded_text(format_args!(" ({words}: {alias})"), LINE_LIMIT - text.len())
            }
            None => bounded_text(format_args!(" ({words}: {value})"), LINE_LIMIT - text.len()),
        }
        .ok_or_else(too_large)?;
        text.push_str(&suffix);
    }
    Ok(text)
}

fn check_length(line: &str) -> Result<(), Diagnostic> {
    if line.len() > LINE_LIMIT {
        return Err(too_large());
    }
    Ok(())
}

fn note(out: &mut String, over: &str, lines: &[String]) -> Result<(), Diagnostic> {
    for line in lines {
        check_length(line)?;
    }
    append(
        out,
        &format!(
            "    Note over {over}: {}",
            note_text_with_width(lines, NOTE_COLUMNS)
        ),
    )
}

fn append(out: &mut String, line: &str) -> Result<(), Diagnostic> {
    if line.len() >= BYTE_LIMIT - out.len() {
        return Err(too_large());
    }
    out.push_str(line);
    out.push('\n');
    Ok(())
}

fn unavailable() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Unsupported,
        "contrast has no verified behavioral projection to draw",
    )
}

fn too_large() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Cutoff,
        "behavior contrast diagram exceeds its output limits",
    )
}
