//! Select and strictly replay the effect-before-marker case.

use super::{CaseCutoff, atom, checked_document, field};
use model_workbench::{Binding, Outcome, Value, Witness, check, encode_trace, replay};
use serde_json::{Value as Json, json};
use std::error::Error;

const PROPERTY: &str = "AtMostOnce";
const SCENARIO: &str = "Split";
const ACTIONS: [&str; 5] = ["submit", "apply", "crash", "recover", "apply"];
const REQUESTS: [&str; 2] = ["First", "Second"];

pub(super) fn produce(limit: u64) -> Result<Json, Box<dyn Error>> {
    let document = checked_document()?;
    let atomic = check(&document, "Safe", PROPERTY, Some(limit))?;
    if atomic.outcome == Outcome::Cutoff {
        return Err(CaseCutoff.into());
    }
    if atomic.outcome != Outcome::Holds {
        return Err("Atomic policy did not establish AtMostOnce".into());
    }
    let remaining = limit - atomic.stats.work;
    let split = check(&document, SCENARIO, PROPERTY, Some(remaining))?;
    if split.outcome == Outcome::Cutoff {
        return Err(CaseCutoff.into());
    }
    if split.outcome != Outcome::Violation {
        return Err("Split policy did not violate AtMostOnce".into());
    }
    let artifact = encode_trace(&split)?;
    let validated = replay(&document, &artifact, Some(remaining - split.stats.work))?;
    if validated.instance.bindings
        != [Binding {
            name: "policy".into(),
            value: atom("Policy", "EffectFirst"),
        }]
    {
        return Err("Split check did not replay the EffectFirst instance".into());
    }
    let request = verify_case(&validated.witness)?;
    Ok(json!({
        "source_sha256": document.source_sha256(),
        "scenario": SCENARIO,
        "property": PROPERTY,
        "instance": validated.instance,
        "request": request,
        "trace_json": std::str::from_utf8(&artifact)?,
        "work": {
            "atomic_check": atomic.stats.work.to_string(),
            "search": split.stats.work.to_string(),
            "replay": validated.work.to_string(),
        },
    }))
}

fn verify_case(witness: &Witness) -> Result<&str, Box<dyn Error>> {
    if witness.steps.len() != ACTIONS.len() {
        return Err("Split witness has the wrong schedule length".into());
    }
    let [argument] = witness.steps[0].arguments.as_slice() else {
        return Err("Split witness has no submitted request identity".into());
    };
    let Value::Atom(request) = &argument.value else {
        return Err("Split witness has an untyped request identity".into());
    };
    if argument.name != "r"
        || request.sort != "Request"
        || !REQUESTS.contains(&request.name.as_str())
    {
        return Err("Split witness has an unexpected request identity".into());
    }
    for (step, name) in witness.steps.iter().zip(ACTIONS) {
        let arguments = if matches!(name, "crash" | "recover") {
            &[][..]
        } else {
            std::slice::from_ref(argument)
        };
        if step.action != name || step.arguments != arguments {
            return Err(
                "Split witness misses the same-request effect-before-marker schedule".into(),
            );
        }
    }

    let states =
        std::iter::once(&witness.initial).chain(witness.steps.iter().map(|step| &step.destination));
    let submitted = Value::Set(vec![argument.value.clone()]);
    let empty = Value::Set(Vec::new());
    let awaiting = atom("Write", &format!("AwaitingMarker({})", request.name));
    let idle = atom("Write", "Idle");
    for (index, state) in states.enumerate() {
        let phase = [
            "Running",
            "Running",
            "Running",
            "Down",
            "Restarted",
            "Restarted",
        ][index];
        let count = ["Never", "Never", "Once", "Once", "Once", "Repeated"][index];
        let counts = Value::Map(
            REQUESTS
                .iter()
                .map(|&name| {
                    let count = if name == request.name { count } else { "Never" };
                    (atom("Request", name), atom("Count", count))
                })
                .collect(),
        );
        let requests = if index == 0 { &empty } else { &submitted };
        let effects = if index < 2 { &empty } else { &submitted };
        let pending = if matches!(index, 2 | 5) {
            &awaiting
        } else {
            &idle
        };
        if field(state, "phase") != Some(&atom("Phase", phase))
            || field(state, "requests") != Some(requests)
            || field(state, "effects") != Some(effects)
            || field(state, "inbox") != Some(&empty)
            || field(state, "pending") != Some(pending)
            || field(state, "applications") != Some(&counts)
            || field(state, "acknowledged") != Some(&empty)
        {
            return Err(
                format!("Split witness has an unexpected checkpoint at state {index}").into(),
            );
        }
    }
    Ok(&request.name)
}

#[cfg(test)]
#[path = "split_tests.rs"]
mod tests;
