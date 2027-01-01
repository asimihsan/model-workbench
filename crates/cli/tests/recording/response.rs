use model_workbench::{
    Binding, CompatiblePath, DiagnosticKind, ObservedObligation, RecordingOutcome,
    ResponseObservationLimits, STUTTER_ACTION, SessionError, SessionInstance, SessionModel,
    Value as ModelValue, check_recording, prepare, state_field,
};

use super::*;

const LIMIT: u64 = model_workbench::DEFAULT_WORK_LIMIT;

#[test]
fn observes_response_on_a_freshly_checked_recording_path() {
    let source = SOURCE.replacen(
        "  scenario Safe",
        r#"  temporal AppliedAfterSubmit = all r in Request:
    always((r in requests and applications[r] == Never) implies eventually(applications[r] != Never))
  check AppliedAfterSubmit in Safe
  scenario Safe"#,
        1,
    );
    let document = prepare(&source).unwrap();
    let model = SessionModel::prepare(&document, "Safe", "AtMostOnce").unwrap();
    let mut mapping = mapping();
    mapping["commands"].as_array_mut().unwrap().push(json!({
        "command":"poll", "parameters":[], "alternatives":[alternative(STUTTER_ACTION, "sampled", false)]
    }));
    let mapping = serde_json::to_vec(&mapping).unwrap();
    let mut recorded = recording(&mapping);
    recorded["source_sha256"] = json!(document.source_sha256());
    recorded["steps"].as_array_mut().unwrap().insert(4, json!({
        "command":"poll","arguments":[],"reply":"sampled","destination":state("Restarted","Never","Once")
    }));

    let limits = ResponseObservationLimits {
        replay_work: LIMIT,
        observation_work: LIMIT,
    };
    let observe = |instance: &SessionInstance<'_>, path: &CompatiblePath, request: &str, budget| {
        instance.observe_compatible_response(
            &document,
            path,
            "AppliedAfterSubmit",
            &[Binding::new("r", ModelValue::atom("Request", request))],
            budget,
        )
    };
    for (steps, request, trigger, response) in [
        (1, "Second", 1, None),
        (2, "Second", 1, Some(2)),
        (6, "Second", 1, Some(2)),
        (7, "First", 7, None),
        (8, "First", 7, Some(8)),
    ] {
        let mut prefix = recorded.clone();
        prefix["steps"].as_array_mut().unwrap().truncate(steps);
        let bytes = serde_json::to_vec(&prefix).unwrap();
        let checked = check_recording(&document, "Safe", &mapping, &bytes, LIMIT).unwrap();
        assert_eq!(checked.recording_sha256, digest(&bytes));
        if steps == 7 {
            check_fair_wire(&source, &checked);
        }
        if steps == 8 {
            check_wire(&source, &checked);
        }
        let RecordingOutcome::Matched {
            steps: matched,
            path,
        } = checked.result
        else {
            panic!("recording did not match");
        };
        assert_eq!(matched, steps);
        let instance = model.bind(Some(&checked.instance), LIMIT).unwrap();
        let path = CompatiblePath {
            source_sha256: checked.source_sha256,
            scenario: checked.scenario,
            property: checked.property,
            instance: checked.instance,
            initial: path.initial,
            steps: path.steps,
        };
        let result = observe(&instance, &path, request, limits).unwrap();
        assert!(!result.cutoff);
        assert_eq!(result.observed_states, steps + 1);
        assert_eq!(
            result.obligations,
            [ObservedObligation {
                triggered_at: trigger,
                responded_at: response
            }]
        );
        if matches!(steps, 1 | 7 | 8) {
            check_continuation(&document, &instance, &path, request, trigger, response);
        }
        if steps == 8 {
            assert_eq!(path.steps[4].action, STUTTER_ACTION);
            assert!(state_field(&path.steps[4].destination, "applications").is_some());
            let exact = ResponseObservationLimits {
                replay_work: result.replay_work,
                observation_work: result.observation_work,
            };
            assert_eq!(observe(&instance, &path, request, exact).unwrap(), result);
            let interrupted = observe(
                &instance,
                &path,
                request,
                ResponseObservationLimits {
                    observation_work: exact.observation_work - 1,
                    ..exact
                },
            )
            .unwrap();
            assert!(interrupted.cutoff);
            assert_eq!(interrupted.observed_states, 8);
            assert_eq!(
                interrupted.obligations,
                [ObservedObligation {
                    triggered_at: 7,
                    responded_at: None
                }]
            );
            assert!(
                matches!(observe(&instance, &path, request, ResponseObservationLimits {
                replay_work: exact.replay_work - 1, ..exact
            }), Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Cutoff)
            );
            let mut tampered = path;
            tampered.steps[4].destination = tampered.initial.clone();
            assert!(matches!(observe(&instance, &tampered, request, limits),
                Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::InvalidReplay));
        }
    }
}

fn check_continuation(
    document: &model_workbench::Document,
    instance: &SessionInstance<'_>,
    path: &CompatiblePath,
    request: &str,
    trigger: usize,
    response: Option<usize>,
) {
    use model_workbench::{ContinuationOutcome, ReplayOptions, replay_with_options};

    let grounding = [Binding::new("r", ModelValue::atom("Request", request))];
    let check = |work_limit| {
        instance
            .continue_compatible_response(
                document,
                path,
                "AppliedAfterSubmit",
                (trigger, &grounding),
                &ReplayOptions {
                    work_limit: Some(work_limit),
                    ..ReplayOptions::default()
                },
            )
            .unwrap()
    };
    let result = check(LIMIT);
    assert_eq!(check(result.work), result);
    assert_eq!(check(result.work - 1).outcome, ContinuationOutcome::Cutoff);
    if response.is_some() {
        assert_eq!(result.outcome, ContinuationOutcome::Discharged);
        return;
    }
    let ContinuationOutcome::FairFailure { trace } = result.outcome else {
        panic!("no declared fairness prevents waiting on the pending request");
    };
    let replay = replay_with_options(document, &trace, &ReplayOptions::default()).unwrap();
    assert_eq!(replay.instance, path.instance);
    assert_eq!(replay.selection.scenario, path.scenario);
    assert_eq!(replay.selection.property, "AppliedAfterSubmit");
    assert_eq!(replay.witness.initial, path.initial);
    assert!(replay.witness.steps.starts_with(&path.steps));
    let lasso = replay.lasso.unwrap();
    assert_eq!(lasso.trigger as usize, trigger);
    assert_eq!(lasso.grounding, grounding);
}

fn check_fair_wire(source: &str, checked: &RecordingCheck) {
    let report_text = serde_json::to_string(checked).unwrap();
    let mut request = json!({
        "operation": "recording_continuation",
        "source": source,
        "recording_report": report_text,
        "property": "AppliedAfterSubmit",
        "grounding": [arg("r", atom("Request", "First"))],
        "trigger": 7,
        "work_limit": LIMIT.to_string()
    });
    let response = run_wire(&request);
    assert_eq!(response["ok"], true, "{response}");
    let report = &response["report"];
    assert_eq!(report["kind"], "recording_continuation");
    assert_eq!(
        report["recording_report_sha256"],
        digest(report_text.as_bytes())
    );
    assert_eq!(report["trigger"], 7);
    assert_eq!(report["outcome"]["status"], "fair_failure");
    let exact: u64 = ["setup_work", "continuation_work"]
        .into_iter()
        .map(|phase| report[phase].as_str().unwrap().parse::<u64>().unwrap())
        .sum();
    request["work_limit"] = json!(exact.to_string());
    assert_eq!(run_wire(&request), response);
    request["work_limit"] = json!((exact - 1).to_string());
    let cutoff = run_wire(&request);
    assert_eq!(cutoff["report"]["outcome"]["status"], "cutoff", "{cutoff}");
    assert!(cutoff["report"]["outcome"].get("trace").is_none());
    request["work_limit"] = json!(LIMIT.to_string());
    request["trigger"] = json!(0);
    assert_eq!(run_wire(&request)["error"]["kind"], "invalid_replay");
}

pub(super) fn run_wire(request: &Value) -> Value {
    let mut session = model_workbench::wire::Session::default();
    let result = session.execute_json(&request.to_string());
    assert_eq!(
        session.presentation_sha256(),
        None,
        "observing a recorded response does not issue a presentation receipt"
    );
    let reply: Value = serde_json::from_str(&result).unwrap();
    if reply["ok"] == true {
        assert_eq!(result, reply.to_string());
    }
    reply
}

fn check_wire(source: &str, checked: &RecordingCheck) {
    let report_text = serde_json::to_string(checked).unwrap();
    let mut request = json!({
        "operation": "recording_response",
        "source": source,
        "recording_report": report_text,
        "property": "AppliedAfterSubmit",
        "grounding": [arg("r", atom("Request", "First"))],
        "work_limit": LIMIT.to_string()
    });
    let response = run_wire(&request);
    assert_eq!(response["ok"], true, "{response}");
    let report = &response["report"];
    assert_eq!(report["kind"], "recording_response");
    assert_eq!(
        report["recording_report_sha256"],
        digest(report_text.as_bytes())
    );
    assert_eq!(report["path_property"], "AtMostOnce");
    assert_eq!(report["property"], "AppliedAfterSubmit");
    assert_eq!(
        report["obligations"],
        json!([{"triggered_at": 7, "responded_at": 8}])
    );
    assert_eq!(report["observed_states"], 9);
    let exact: u64 = ["setup_work", "replay_work", "observation_work"]
        .into_iter()
        .map(|phase| report[phase].as_str().unwrap().parse::<u64>().unwrap())
        .sum();
    request["work_limit"] = json!(exact.to_string());
    assert_eq!(run_wire(&request), response);
    request["work_limit"] = json!((exact - 1).to_string());
    let partial = run_wire(&request);
    assert_eq!(partial["report"]["cutoff"], true, "{partial}");
    assert_eq!(
        partial["report"]["obligations"],
        json!([{"triggered_at": 7, "responded_at": null}])
    );
    request["work_limit"] = json!("0");
    assert_eq!(run_wire(&request)["error"]["kind"], "cutoff");

    request["work_limit"] = json!(LIMIT.to_string());
    request["source"] = json!(format!("{source}\n"));
    assert_eq!(run_wire(&request)["error"]["kind"], "invalid_replay");
    request["source"] = json!(source);
    for (field, value) in [
        ("completion", "interrupted"),
        ("recording_sha256", "invalid"),
    ] {
        let mut tampered = serde_json::to_value(checked).unwrap();
        tampered[field] = json!(value);
        request["recording_report"] = json!(tampered.to_string());
        assert_eq!(run_wire(&request)["error"]["kind"], "input");
    }
    request["recording_report"] = json!(report_text);
    request["grounding"] = json!([["r", atom("Request", "First")]]);
    assert_eq!(run_wire(&request)["error"]["kind"], "input");
}
