//! Choose from the currently enabled model commands under one campaign budget.
use model_workbench::{DiagnosticKind, FrontierStatus, SessionError, SessionInstance};

use super::{LIMIT, MAX_STEPS, MENU, call, choices, target, work_limit};

#[cfg(test)]
#[path = "generation/guidance.rs"]
mod guidance;

pub(super) fn generate(
    instance: &SessionInstance<'_>,
    seed: u64,
) -> Result<Vec<&'static str>, SessionError> {
    generate_with(instance, seed, seeded_choice)
}

fn seeded_choice(enabled: &[&'static str], random: &mut u64) -> &'static str {
    enabled[choices::position(
        random,
        enabled.len().try_into().expect("nonempty enabled menu"),
    )]
}

fn generate_with(
    instance: &SessionInstance<'_>,
    seed: u64,
    select: impl Fn(&[&'static str], &mut u64) -> &'static str,
) -> Result<Vec<&'static str>, SessionError> {
    let mut random = seed;
    let mut commands = Vec::new();
    let mut frontier = instance
        .observation_frontier(LIMIT, 8, |_| Ok(Some(())))
        .map_err(|failure| failure.error)?;
    for _ in 0..MAX_STEPS {
        let mut enabled = Vec::new();
        for command in MENU {
            if frontier.command_enabled(&[call(command)])? {
                enabled.push(*command);
            }
        }
        if enabled.is_empty() {
            break;
        }
        let selected = select(&enabled, &mut random);
        commands.push(selected);
        let status = frontier.advance(&[call(selected)], |_, _, _, _| Ok(Some(())))?;
        match status {
            FrontierStatus::Compatible { .. } => {}
            FrontierStatus::Mismatch { .. } => {
                return Err(SessionError::Diagnostic(model_workbench::Diagnostic {
                    kind: DiagnosticKind::InvalidReplay,
                    message: "An enabled Replay Identity command had no compatible transition"
                        .into(),
                    span: None,
                }));
            }
            FrontierStatus::Unresolved { .. } => return Err(work_limit()),
        }
        if frontier.example_path().as_ref().is_some_and(target) {
            return Ok(commands);
        }
    }
    Ok(Vec::new())
}
