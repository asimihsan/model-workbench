use model_workbench::{
    DiagnosticKind, LoopShorteningOutcome as Outcome, LoopShorteningPhase as Phase, ReplayOptions,
    Step, check, encode_trace, prepare, replay, shorten_temporal_loop,
};

const SOURCE: &str = r"
model IdleWorker {
    enum Request { Parcel }
    var accepted: Bool
    var turn: Bool
    init { not accepted and not turn }
    action accept() when not accepted { accepted := true }
    action ping() when accepted and not turn { turn := true }
    action pong() when accepted and turn { turn := false }
    action idle() when accepted { turn := turn }
    temporal Processed = all request in Request: always(accepted implies eventually(not accepted))
    scenario Pending {
        assume weak_fair(ping())
        assume weak_fair(pong())
    }
    check Processed in Pending expect violation
}";

#[test]
fn repeated_fair_work_replays_after_shortening_and_at_exact_budgets() {
    let document = prepare(SOURCE).unwrap();
    let mut checked = check(&document, "Pending", "Processed", None).unwrap();
    let generated = replay(&document, &encode_trace(&checked).unwrap(), None).unwrap();
    let lasso = generated.lasso.as_ref().unwrap();
    assert_eq!(lasso.grounding.len(), 1);
    let start = lasso.loop_start as usize;
    let loop_state = if start == 0 {
        &generated.witness.initial
    } else {
        &generated.witness.steps[start - 1].destination
    };
    let turn = model_workbench_protocol::state_field(loop_state, "turn").unwrap();
    let names = if *turn == model_workbench::Value::Bool(true) {
        ["pong", "ping"]
    } else {
        ["ping", "pong"]
    };
    let cycle = names.map(|name| {
        generated.witness.steps[start..]
            .iter()
            .find(|step| step.action == name)
            .unwrap()
            .clone()
    });
    let witness = checked.witness.as_mut().unwrap();
    witness.steps.truncate(start);
    witness.steps.extend(cycle.iter().cloned());
    let single = encode_trace(&checked).unwrap();
    let original = replay(&document, &single, None).unwrap();
    let run = |bytes: &[u8], limit| {
        shorten_temporal_loop(
            &document,
            bytes,
            &ReplayOptions {
                work_limit: limit,
                ..Default::default()
            },
        )
        .unwrap()
    };
    assert!(matches!(
        run(&single, None).outcome,
        Outcome::Unchanged { .. }
    ));
    checked
        .witness
        .as_mut()
        .unwrap()
        .steps
        .extend(cycle.iter().cloned());
    checked
        .witness
        .as_mut()
        .unwrap()
        .steps
        .extend(cycle.iter().cloned());
    let repeated = encode_trace(&checked).unwrap();
    let full = replay(&document, &repeated, None).unwrap();
    let started = std::time::Instant::now();
    let shortened = run(&repeated, None);
    let elapsed = started.elapsed();
    let Outcome::Shortened {
        original_steps,
        trace,
        replay: retained,
    } = shortened.outcome
    else {
        panic!()
    };
    assert_eq!(trace, single);
    assert_eq!(original_steps, full.witness.steps.len());
    assert_eq!(retained.witness, original.witness);
    assert_eq!(retained.lasso, original.lasso);
    let exact = shortened.work;
    let wire = |trace: &[u8], limit: u64| {
        use model_workbench_protocol::shortening::Report;
        use serde_json::{Value, json};
        use sha2::{Digest, Sha256};
        use std::fmt::Write;
        let hash = |bytes: &[u8]| {
            let mut result = String::new();
            for byte in Sha256::digest(bytes) {
                write!(result, "{byte:02x}").unwrap();
            }
            result
        };
        let mut session = model_workbench::wire::Session::default();
        let input = json!({"operation":"shorten_loop","source":SOURCE,"trace":std::str::from_utf8(trace).unwrap(),"work_limit":limit.to_string()});
        let raw = session.execute_json(&input.to_string());
        assert_eq!(session.presentation_sha256(), Some(hash(raw.as_bytes())));
        let response: Value = serde_json::from_str(&raw).unwrap();
        let report = &response["report"];

        let read = |r: &Value| {
            Report::read(
                r,
                &hash(SOURCE.as_bytes()),
                &hash(trace),
                std::str::from_utf8(trace).unwrap(),
                limit,
            )
        };
        assert!(read(report).is_some(), "{report}");
        for field in ["source_sha256", "trace_sha256", "work_limit"] {
            let mut bad = report.clone();
            bad[field] = json!("0");
            if bad != *report {
                assert!(read(&bad).is_none());
            }
        }
        if limit == 0 {
            for phase in ["retained_replay", "repetition_scan"] {
                let mut bad = report.clone();
                bad["outcome"]["phase"] = json!(phase);
                assert!(read(&bad).is_none());
            }
        }
        if report["outcome"]["status"] != "cutoff" {
            let mut bad = report.clone();
            bad["work"] = json!("1");
            assert!(read(&bad).is_none(), "underpaid replay");
        }
        if report["outcome"]["status"] == "shortened" {
            let mut unchanged = report.clone();
            unchanged["outcome"] =
                json!({"status":"unchanged","original_steps":report["outcome"]["original_steps"]});
            assert!(
                read(&unchanged).is_none(),
                "repeated loop reported unchanged"
            );
            for replacement in ["{}", std::str::from_utf8(trace).unwrap()] {
                let mut substituted = report.clone();
                substituted["outcome"]["trace"] = json!(replacement);
                assert!(read(&substituted).is_none(), "substituted trace");
            }
            let mut bad = report.clone();
            bad["outcome"]["retained_steps"] = report["outcome"]["original_steps"].clone();
            assert!(read(&bad).is_none());
        }
        report["outcome"].clone()
    };
    assert_eq!(wire(&repeated, 0)["phase"], "original_replay");
    assert_eq!(wire(&single, exact)["status"], "unchanged");
    let output = wire(&repeated, exact);
    assert_eq!(output["status"], "shortened");
    assert_eq!(output["trace"].as_str().unwrap().as_bytes(), single);
    assert_eq!(output["loop_start"], start);
    eprintln!(
        "original_steps={original_steps} retained_steps={} original_replay_work={} retained_replay_work={} total_work={exact} elapsed_us={}",
        retained.witness.steps.len(),
        full.work,
        retained.work,
        elapsed.as_micros(),
    );
    assert!(matches!(
        run(&repeated, Some(exact)).outcome,
        Outcome::Shortened { .. }
    ));
    for (limit, phase) in [
        (full.work - 1, Phase::OriginalReplay),
        (full.work, Phase::RepetitionScan),
        (exact - 1, Phase::RetainedReplay),
    ] {
        let output = wire(&repeated, limit);
        assert_eq!(output["status"], "cutoff");
        assert_eq!(
            output["phase"],
            match phase {
                Phase::OriginalReplay => "original_replay",
                Phase::RepetitionScan => "repetition_scan",
                Phase::RetainedReplay => "retained_replay",
            }
        );
        assert!(output.get("trace").is_none());
        let actual = run(&repeated, Some(limit));
        assert!(matches!(actual.outcome,Outcome::Cutoff(at) if at==phase));
        assert!(actual.work <= limit);
    }

    let witness = checked.witness.as_mut().unwrap();
    witness.steps.push(Step {
        action: "idle".into(),
        arguments: vec![],
        destination: witness.steps.last().unwrap().destination.clone(),
    });
    let irregular = encode_trace(&checked).unwrap();
    assert!(matches!(
        run(&irregular, None).outcome,
        Outcome::Unchanged { .. }
    ));

    let witness = checked.witness.as_mut().unwrap();
    witness.steps.truncate(start);
    witness.steps.push(Step {
        action: "idle".into(),
        arguments: vec![],
        destination: loop_state.clone(),
    });
    let unfair = encode_trace(&checked).unwrap();
    assert_eq!(
        shorten_temporal_loop(&document, &unfair, &ReplayOptions::default())
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay,
    );

    let witness = checked.witness.as_mut().unwrap();
    witness.steps.last_mut().unwrap().action = "missing".into();
    let invalid = encode_trace(&checked).unwrap();
    assert_eq!(
        shorten_temporal_loop(&document, &invalid, &ReplayOptions::default())
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay
    );
    let edited = prepare(&format!("{SOURCE}\n")).unwrap();
    assert_eq!(
        shorten_temporal_loop(&edited, &repeated, &ReplayOptions::default())
            .unwrap_err()
            .kind,
        DiagnosticKind::InvalidReplay
    );
}

#[test]
fn equal_destinations_do_not_make_different_grounded_calls_redundant() {
    let document = prepare(
        "model Wait {
        enum Client { A, B }
        var done: Bool
        init { not done }
        action wait(c: Client) when not done { done := false }
        temporal Progress = always(not done implies eventually(done))
        scenario Pending {}
        check Progress in Pending expect violation
    }",
    )
    .unwrap();
    let mut report = check(&document, "Pending", "Progress", None).unwrap();
    let start = report.lasso.as_ref().unwrap().loop_start as usize;
    let witness = report.witness.as_mut().unwrap();
    let state = if start == 0 {
        witness.initial.clone()
    } else {
        witness.steps[start - 1].destination.clone()
    };
    let calls = ["A", "B"].map(|name| Step {
        action: "wait".into(),
        arguments: vec![model_workbench::Binding::new(
            "c",
            model_workbench::Value::Atom(model_workbench::Atom {
                sort: "Client".into(),
                name: name.into(),
            }),
        )],
        destination: state.clone(),
    });
    witness.steps.truncate(start);
    witness.steps.extend(calls.iter().cloned());
    let pair = encode_trace(&report).unwrap();
    let run =
        |bytes: &[u8]| shorten_temporal_loop(&document, bytes, &ReplayOptions::default()).unwrap();
    assert!(matches!(run(&pair).outcome, Outcome::Unchanged { .. }));
    report
        .witness
        .as_mut()
        .unwrap()
        .steps
        .extend(calls.iter().cloned());
    let Outcome::Shortened { trace, replay, .. } = run(&encode_trace(&report).unwrap()).outcome
    else {
        panic!()
    };
    assert_eq!(trace, pair);
    assert_eq!(&replay.witness.steps[start..], calls);
}
