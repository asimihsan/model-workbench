//! Produce one strictly replayed Durable Inbox case for the local receiver lab.

use std::{error::Error, fmt};

use model_workbench::{
    ActionOrderEvidence, ActionOrderSpec, ActionOrderVerdict, Atom, Binding, CheckOptions,
    DEFAULT_WORK_LIMIT, Diagnostic, DiagnosticKind, GroundedAction, Outcome, ReplayOptions, State,
    Value, check_action_order, check_with_options, prepare, replay_action_order,
};
use serde_json::{Value as Json, json};

#[path = "inbox_case/split.rs"]
mod split;

const MODEL: &str = include_str!("../../../examples/durable-inbox/durable_inbox.model");
const SOURCE_SHA256: &str = "322435f3139a7cce92df50af0a51e64f053eff2b1575e287827f0f0550783349";
const SCENARIO: &str = "Safe";
const EXPECTED: [&str; 5] = ["submit", "commit", "crash", "recover", "duplicate"];

#[derive(Debug)]
struct CaseCutoff;

impl fmt::Display for CaseCutoff {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Durable Inbox case work limit reached")
    }
}

impl Error for CaseCutoff {}

fn atom(sort: &str, name: &str) -> Value {
    Value::Atom(Atom {
        sort: sort.into(),
        name: name.into(),
    })
}

fn call(name: &str) -> GroundedAction {
    let arguments = if matches!(name, "crash" | "recover") {
        Vec::new()
    } else {
        vec![Binding {
            name: "r".into(),
            value: atom("Request", "First"),
        }]
    };
    GroundedAction {
        name: name.into(),
        arguments,
    }
}

fn order() -> ActionOrderSpec {
    ActionOrderSpec {
        trigger: "CrashBeforeAck".into(),
        signal: call("recover"),
        restart: call("ack"),
        timer: call("duplicate"),
    }
}

fn field<'a>(state: &'a State, name: &str) -> Option<&'a Value> {
    state
        .iter()
        .find(|binding| binding.name == name)
        .map(|binding| &binding.value)
}

fn verify_case(evidence: &ActionOrderEvidence) -> Result<(), Box<dyn Error>> {
    let witness = &evidence.witness;
    if witness.steps.len() != EXPECTED.len()
        || witness
            .steps
            .iter()
            .zip(EXPECTED)
            .any(|(step, name)| step.action != name || step.arguments != call(name).arguments)
        || (evidence.failure.signal, evidence.failure.timer) != (3, 4)
    {
        return Err(
            "safe witness does not exercise the exact first-request crash and retry".into(),
        );
    }

    let states =
        std::iter::once(&witness.initial).chain(witness.steps.iter().map(|step| &step.destination));
    for (index, state) in states.enumerate() {
        let phase = [
            "Running",
            "Running",
            "Running",
            "Down",
            "Restarted",
            "Restarted",
        ][index];
        let count = if index < 2 { "Never" } else { "Once" };
        let expected = Value::Map(vec![
            (atom("Request", "First"), atom("Count", count)),
            (atom("Request", "Second"), atom("Count", "Never")),
        ]);
        if field(state, "phase") != Some(&atom("Phase", phase))
            || field(state, "applications") != Some(&expected)
            || field(state, "acknowledged") != Some(&Value::Set(Vec::new()))
        {
            return Err(
                format!("safe witness has an unexpected projection at state {index}").into(),
            );
        }
    }
    Ok(())
}

fn checked_document() -> Result<model_workbench::Document, Box<dyn Error>> {
    let document = prepare(MODEL)?;
    if document.source_sha256() != SOURCE_SHA256 {
        return Err("Durable Inbox source differs from the reviewed test case".into());
    }
    Ok(document)
}

fn produce(limit: u64) -> Result<Json, Box<dyn Error>> {
    let document = checked_document()?;
    let initial = check_with_options(
        &document,
        SCENARIO,
        "CrashBeforeAck",
        &CheckOptions {
            work_limit: Some(limit),
            ..Default::default()
        },
    )?;
    if initial.outcome == Outcome::Cutoff {
        return Err(CaseCutoff.into());
    }
    if initial.outcome != Outcome::Found {
        return Err("the Safe model has no pre-ACK crash witness".into());
    }
    let instance = initial
        .instance
        .ok_or("the Safe check returned no complete instance")?;
    if instance.bindings.as_slice()
        != [Binding {
            name: "policy".into(),
            value: atom("Policy", "Atomic"),
        }]
    {
        return Err("the Safe check returned an unexpected policy".into());
    }
    let spec = order();
    let remaining = limit - initial.stats.work;
    let checked = check_action_order(
        &document,
        SCENARIO,
        &instance,
        &spec,
        &CheckOptions {
            work_limit: Some(remaining),
            ..Default::default()
        },
    )?;
    let evidence = match checked.verdict {
        ActionOrderVerdict::Violation(evidence) => evidence,
        ActionOrderVerdict::Cutoff => return Err(CaseCutoff.into()),
        ActionOrderVerdict::Holds => {
            return Err("the Safe model has no matching retry schedule".into());
        }
    };
    let replay_work = replay_action_order(
        &document,
        SCENARIO,
        &instance,
        &spec,
        &evidence,
        &ReplayOptions {
            work_limit: Some(remaining - checked.work),
            ..Default::default()
        },
    )?;
    verify_case(&evidence)?;
    Ok(json!({
        "source_sha256": document.source_sha256(),
        "scenario": SCENARIO,
        "instance": instance,
        "monitor": {
            "trigger": spec.trigger,
            "signal": spec.signal,
            "clearing_call": spec.restart,
            "terminal_call": spec.timer,
        },
        "witness": evidence.witness,
        "indices": {"signal": evidence.failure.signal, "terminal": evidence.failure.timer},
        "work": {
            "pin": initial.stats.work.to_string(),
            "search": checked.work.to_string(),
            "replay": replay_work.to_string(),
        },
    }))
}

fn cutoff(error: &(dyn Error + 'static)) -> bool {
    error.is::<CaseCutoff>()
        || error
            .downcast_ref::<Diagnostic>()
            .is_some_and(|diagnostic| diagnostic.kind == DiagnosticKind::Cutoff)
}

fn main() {
    let result = (|| -> Result<_, Box<dyn Error>> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let (split, rest) = match args.as_slice() {
            [flag, rest @ ..] if flag == "--split" => (true, rest),
            rest => (false, rest),
        };
        let limit = match rest {
            [] => DEFAULT_WORK_LIMIT,
            [flag, limit] if flag == "--work-limit" => limit.parse()?,
            _ => return Err("usage: inbox_case [--split] [--work-limit N]".into()),
        };
        if split {
            split::produce(limit)
        } else {
            produce(limit)
        }
    })();
    match result {
        Ok(case) => println!("{case}"),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(if cutoff(error.as_ref()) { 3 } else { 2 });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn producer_charges_pin_search_and_strict_replay_to_one_budget() {
        let document = prepare(MODEL).unwrap();
        assert_eq!(
            model_workbench::describe(&document).unwrap().queries.len(),
            11
        );
        let report = produce(DEFAULT_WORK_LIMIT).unwrap();
        let work =
            |phase: &str| -> u64 { report["work"][phase].as_str().unwrap().parse().unwrap() };
        assert_eq!(report["source_sha256"], SOURCE_SHA256);
        assert_eq!(report["scenario"], "Safe");
        assert_eq!(
            report["monitor"],
            json!({
                "trigger": "CrashBeforeAck",
                "signal": call("recover"),
                "clearing_call": call("ack"),
                "terminal_call": call("duplicate"),
            })
        );
        assert_eq!(report["indices"], json!({"signal": 3, "terminal": 4}));
        let correct = work("pin") + work("search") + work("replay");
        for limit in [
            0,
            work("pin"),
            work("pin") + work("search") - 1,
            work("pin") + work("search"),
            correct - 1,
        ] {
            assert!(cutoff(produce(limit).unwrap_err().as_ref()), "{limit}");
        }
        assert_eq!(produce(correct).unwrap(), report);
    }
}

#[cfg(test)]
#[path = "inbox_case/controls.rs"]
mod controls;

#[cfg(test)]
#[path = "inbox_case/in_memory.rs"]
mod in_memory;
