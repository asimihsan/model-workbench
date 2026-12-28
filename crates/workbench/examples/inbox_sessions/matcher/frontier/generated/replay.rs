//! Replay a saved, model-bound command-choice regression in a fresh process.
use std::error::Error;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use model_workbench::{SessionInstance, SessionModel, prepare};
use serde::{Deserialize, Serialize};

use super::{Stop, Walk, verify_walk, walk};
use crate::matcher::{Assessment, Field, Identity, Policy, Projection, Recording, recheck};
use crate::receiver::{Command, Phase, Request, Variant};

const FORMAT: &str = "model-workbench/inbox-choice-regression/v1";
const PROJECTION: Projection = Projection::EffectsAndReplies;
const MAX_BYTES: u64 = 64 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChoiceRegression {
    format: String,
    choices: Vec<u8>,
    work_limit: u64,
    commands: Vec<Command>,
    recording: Recording,
}

impl ChoiceRegression {
    #[cfg(test)]
    pub(super) fn from_shrink(choices: &[u8], walk: &Walk) -> Self {
        Self {
            format: FORMAT.to_owned(),
            choices: choices.to_vec(),
            work_limit: walk.work_limit,
            commands: walk.commands.clone(),
            recording: walk.recording.clone(),
        }
    }
}

#[derive(Serialize)]
pub(crate) struct ChoiceReplay {
    format: &'static str,
    commands: Vec<Command>,
    failing: Assessment,
    repaired: Assessment,
}

pub(super) fn run_choices(
    instance: &SessionInstance<'_>,
    choices: &[u8],
    variant: Variant,
    limit: u64,
) -> Result<Walk, Box<dyn Error>> {
    let result = walk(instance, variant, choices.len(), limit, |index, size| {
        usize::from(choices[index]) % size
    })?;
    verify_walk(instance, &result)?;
    Ok(result)
}

pub(super) fn is_target(assessment: &Assessment) -> bool {
    matches!(
        assessment,
        Assessment::Mismatch {
            command: Some(Command::Deliver(Request::Second)),
            field: Field::Applications,
            observed,
            ..
        } if observed.phase == Phase::Restarted && observed.applications[1] == 2
    )
}

pub(crate) fn replay_choice_regression(path: &Path) -> Result<ChoiceReplay, Box<dyn Error>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("choice regression exceeds the input size limit".into());
    }
    let saved: ChoiceRegression = serde_json::from_slice(&bytes)?;
    let document = prepare(crate::SOURCE)?;
    let model = SessionModel::prepare(&document, Policy::Safe.scenario(), crate::PROPERTY)?;
    let instance = model.bind(None, crate::LIMIT)?;
    replay(&instance, &saved)
}

#[cfg(test)]
pub(super) fn recheck_saved(
    instance: &SessionInstance<'_>,
    bytes: &[u8],
) -> Result<ChoiceReplay, Box<dyn Error>> {
    replay(instance, &serde_json::from_slice(bytes)?)
}

fn replay(
    instance: &SessionInstance<'_>,
    saved: &ChoiceRegression,
) -> Result<ChoiceReplay, Box<dyn Error>> {
    if saved.format != FORMAT
        || !(1..=crate::LIMIT).contains(&saved.work_limit)
        || saved.recording.identity != Identity::for_session(instance, PROJECTION)?
        || saved.recording.receiver != Variant::Volatile
        || saved.commands.len() != saved.choices.len()
    {
        return Err("choice regression version, model identity or limits disagree".into());
    }
    let actual = run_choices(
        instance,
        &saved.choices,
        Variant::Volatile,
        saved.work_limit,
    )?;
    if actual.stop != Stop::Mismatch
        || actual.commands != saved.commands
        || actual.recording != saved.recording
    {
        return Err("the saved command choices did not reproduce the exact discrepancy".into());
    }
    let failing = recheck(
        instance,
        PROJECTION,
        &saved.recording,
        &saved.commands,
        saved.work_limit,
    )?;
    if !is_target(&failing) {
        return Err("the reproduced discrepancy does not match the selected fault".into());
    }

    let repaired = run_choices(instance, &saved.choices, Variant::Atomic, saved.work_limit)?;
    if repaired.stop != Stop::CommandLimit || repaired.commands != saved.commands {
        return Err("the repaired receiver did not execute the same caller inputs".into());
    }
    let repaired = recheck(
        instance,
        PROJECTION,
        &repaired.recording,
        &saved.commands,
        saved.work_limit,
    )?;
    if repaired != Assessment::Matched {
        return Err("the repaired receiver failed the retained regression".into());
    }
    Ok(ChoiceReplay {
        format: FORMAT,
        commands: saved.commands.clone(),
        failing,
        repaired,
    })
}
