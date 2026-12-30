use model_workbench_core as core;

use crate::bindings::decode;
use crate::elaborate::SelectedQuery;
use crate::strict_json::unique;
use crate::{Binding, Diagnostic, STUTTER_ACTION, State, Value};

use super::super::{FrontierCall, SessionModel, state_field};
use super::{
    ArgumentMapping, ObservationCandidate, ObservationMapping, RecordedCommand, ReplyMapping,
    evaluation_error, input,
};

const MAX_FIELDS: usize = 64;
const MAX_COMMANDS: usize = 64;
const MAX_EXPANDED_CALL_UNITS: usize = 256 * 1024;

pub(super) fn validate_mapping(
    model: &SessionModel,
    mapping: &ObservationMapping,
    meter: &core::Meter,
) -> Result<(), Diagnostic> {
    if mapping.revision.is_empty()
        || mapping.fields.len() > MAX_FIELDS
        || mapping.commands.is_empty()
        || mapping.commands.len() > MAX_COMMANDS
        || !unique(mapping.fields.iter().map(|field| field.field.as_str()))
        || !unique(
            mapping
                .commands
                .iter()
                .map(|command| command.command.as_str()),
        )
    {
        return Err(input("invalid observation mapping inventory"));
    }
    for field in &mapping.fields {
        field_index(model, &field.field)?;
    }
    for entry in &mapping.commands {
        if entry.command.is_empty()
            || entry.parameters.len() > MAX_FIELDS
            || !unique(entry.parameters.iter().map(String::as_str))
            || entry.alternatives.is_empty()
            || entry.alternatives.len() > MAX_COMMANDS
        {
            return Err(input("invalid mapped command inventory"));
        }
        for alternative in &entry.alternatives {
            validate_action_arguments(
                model,
                &alternative.action,
                &alternative.arguments,
                &entry.parameters,
            )?;
            if !unique(
                alternative
                    .when
                    .iter()
                    .map(|condition| condition.name.as_str()),
            ) || !alternative
                .when
                .iter()
                .all(|condition| entry.parameters.contains(&condition.name))
            {
                return Err(input("mapped action parameters or command guards disagree"));
            }
            validate_arguments(model, &alternative.when, meter)?;
            if let ReplyMapping::Destination { field, cases } = &alternative.reply {
                field_index(model, field)?;
                if cases.is_empty() || cases.len() > MAX_FIELDS {
                    return Err(input("invalid destination reply mapping inventory"));
                }
                for (index, case) in cases.iter().enumerate() {
                    if cases[..index]
                        .iter()
                        .any(|earlier| earlier.value == case.value)
                    {
                        return Err(input("duplicate destination reply value"));
                    }
                    validate_field(model, &Binding::new(field, case.value.clone()), meter)?;
                }
            }
        }
    }
    Ok(())
}

pub(super) fn validate_action_arguments(
    model: &SessionModel,
    action: &str,
    arguments: &[ArgumentMapping],
    parameters: &[String],
) -> Result<(), Diagnostic> {
    let expected_parameters = if action == STUTTER_ACTION {
        &[][..]
    } else {
        model
            .selected
            .actions
            .iter()
            .find(|known| known.name == action)
            .ok_or_else(|| input(format!("unknown mapped action {action}")))?
            .parameters
            .as_slice()
    };
    if arguments.len() != expected_parameters.len()
        || !arguments
            .iter()
            .zip(expected_parameters)
            .all(|(mapped, expected)| {
                &mapped.parameter == expected && parameters.contains(&mapped.input)
            })
    {
        return Err(input("mapped action parameters or command guards disagree"));
    }
    Ok(())
}

pub(super) fn validate_arguments(
    model: &SessionModel,
    arguments: &[Binding],
    meter: &core::Meter,
) -> Result<(), Diagnostic> {
    if arguments.len() > MAX_FIELDS
        || !unique(arguments.iter().map(|argument| argument.name.as_str()))
    {
        return Err(input("invalid recorded argument inventory"));
    }
    let names = arguments
        .iter()
        .map(|argument| argument.name.clone())
        .collect::<Vec<_>>();
    let _ = decode(&model.selected.atoms, &names, arguments, meter)?;
    Ok(())
}

pub(super) fn validate_observation(
    model: &SessionModel,
    mapping: &ObservationMapping,
    fields: &[Binding],
    meter: &core::Meter,
) -> Result<(), Diagnostic> {
    if fields.len() > MAX_FIELDS || !unique(fields.iter().map(|field| field.name.as_str())) {
        return Err(input("invalid observation field inventory"));
    }
    for field in fields {
        if !mapping
            .fields
            .iter()
            .any(|mapped| mapped.field == field.name)
        {
            return Err(input(format!(
                "observation field {} is outside the mapping",
                field.name
            )));
        }
        validate_field(model, field, meter)?;
    }
    Ok(())
}

pub(super) fn validate_field(
    model: &SessionModel,
    field: &Binding,
    meter: &core::Meter,
) -> Result<(), Diagnostic> {
    let index = field_index(model, &field.name)?;
    let selected = &model.selected;
    let value = decode(
        &selected.atoms,
        std::slice::from_ref(&field.name),
        std::slice::from_ref(field),
        meter,
    )?;
    let SelectedQuery::Behavior { model, .. } = &selected.plan else {
        unreachable!("recording preparation requires a behavioral invariant");
    };
    if !model
        .accepts_state_field(index, &value[0], meter)
        .map_err(|error| evaluation_error(error, meter))?
    {
        return Err(input(format!(
            "value outside the domain of observation field {}",
            field.name
        )));
    }
    Ok(())
}

fn field_index(model: &SessionModel, field: &str) -> Result<usize, Diagnostic> {
    model
        .selected
        .variables
        .iter()
        .position(|name| name == field)
        .ok_or_else(|| input(format!("unknown mapped model field {field}")))
}

pub(super) fn calls<'a>(
    mapping: &'a ObservationMapping,
    step: &RecordedCommand,
) -> Result<(Vec<FrontierCall>, Vec<Vec<&'a ReplyMapping>>), Diagnostic> {
    let command = mapping
        .commands
        .iter()
        .find(|entry| entry.command == step.command)
        .ok_or_else(|| input(format!("unmapped recorded command {}", step.command)))?;
    if step.arguments.len() != command.parameters.len()
        || !unique(step.arguments.iter().map(|binding| binding.name.as_str()))
        || !command
            .parameters
            .iter()
            .all(|name| state_field(&step.arguments, name).is_some())
    {
        return Err(input(format!(
            "recorded arguments do not match command {}",
            step.command
        )));
    }
    let alternatives = command
        .alternatives
        .iter()
        .filter(|alternative| fields_match(&step.arguments, &alternative.when))
        .collect::<Vec<_>>();
    if alternatives.is_empty() {
        return Err(input(format!(
            "no mapping handles arguments to {}",
            step.command
        )));
    }
    check_expanded_size(step, alternatives.iter().flat_map(|entry| &entry.arguments))?;
    let mut calls = Vec::new();
    let mut replies: Vec<Vec<_>> = Vec::new();
    for alternative in alternatives {
        let call = ground_call(&alternative.action, &alternative.arguments, step);
        if let Some(index) = calls.iter().position(|existing| existing == &call) {
            replies[index].push(&alternative.reply);
        } else {
            calls.push(call);
            replies.push(vec![&alternative.reply]);
        }
    }
    Ok((calls, replies))
}

pub(super) fn ground_call(
    action: &str,
    arguments: &[ArgumentMapping],
    step: &RecordedCommand,
) -> FrontierCall {
    if action == STUTTER_ACTION {
        FrontierCall::Stutter
    } else {
        FrontierCall::named(
            action,
            arguments.iter().map(|argument| {
                Binding::new(
                    &argument.parameter,
                    state_field(&step.arguments, &argument.input)
                        .expect("validated command parameter")
                        .clone(),
                )
            }),
        )
    }
}

pub(super) fn check_expanded_size<'a>(
    step: &RecordedCommand,
    arguments: impl Iterator<Item = &'a ArgumentMapping>,
) -> Result<(), Diagnostic> {
    let weights = step
        .arguments
        .iter()
        .map(|arg| (arg.name.as_str(), value_units(&arg.value)))
        .collect::<std::collections::BTreeMap<_, _>>();
    let expansion = arguments
        .map(|argument| weights[argument.input.as_str()] + argument.parameter.len())
        .sum::<usize>();
    if expansion > MAX_EXPANDED_CALL_UNITS {
        return Err(Diagnostic::new(
            crate::DiagnosticKind::Cutoff,
            "expanded recording calls exceed the size limit",
        ));
    }
    Ok(())
}

fn value_units(value: &Value) -> usize {
    1 + match value {
        Value::Bool(_) | Value::Nat(_) => 0,
        Value::Atom(atom) => atom.sort.len() + atom.name.len(),
        Value::Record(values) | Value::Seq(values) | Value::Set(values) => {
            values.iter().map(value_units).sum()
        }
        Value::Map(entries) => entries
            .iter()
            .map(|(key, value)| value_units(key) + value_units(value))
            .sum(),
    }
}

pub(super) fn has_required(mapping: &ObservationMapping, observed: &[Binding]) -> bool {
    mapping
        .fields
        .iter()
        .all(|field| !field.required || state_field(observed, &field.field).is_some())
}

pub(super) fn fields_match(state: &[Binding], observed: &[Binding]) -> bool {
    observed
        .iter()
        .all(|observation| state_field(state, &observation.name) == Some(&observation.value))
}

pub(super) fn reply_in<'a>(
    mapping: &'a ReplyMapping,
    state: &State,
) -> Result<&'a str, Diagnostic> {
    match mapping {
        ReplyMapping::Literal { value } => Ok(value),
        ReplyMapping::Destination { field, cases } => {
            let value: &Value =
                state_field(state, field).ok_or_else(|| input("reply mapping field is absent"))?;
            cases
                .iter()
                .find(|case| &case.value == value)
                .map(|case| case.reply.as_str())
                .ok_or_else(|| input(format!("reply mapping has no value for {field}")))
        }
    }
}

pub(super) fn candidate(
    expected: &State,
    mapping: &ObservationMapping,
    action: Option<&str>,
    reply: Option<&str>,
) -> ObservationCandidate {
    ObservationCandidate {
        action: action.map(str::to_owned),
        reply: reply.map(str::to_owned),
        fields: expected
            .iter()
            .filter(|b| mapping.fields.iter().any(|field| field.field == b.name))
            .cloned()
            .collect(),
    }
}
