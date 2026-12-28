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
