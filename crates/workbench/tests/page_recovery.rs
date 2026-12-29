use model_workbench::{Judgement, Outcome, Value, check, describe, encode_trace, prepare, replay};

const SOURCE: &str = include_str!("../../../examples/event-recovery/page_recovery.model");
const CLAIM: &str = "RestoredOnRequestedPage";

#[test]
fn only_the_working_policy_can_recover_in_the_request_transaction() {
    let doc = prepare(SOURCE).unwrap();
    assert_eq!(describe(&doc).unwrap().queries.len(), 19);
    for scenario in [
        "Working",
        "OtherIdentity",
        "Reversed",
        "OtherCause",
        "Disabled",
        "SeparatePages",
    ] {
        for property in ["Missing", "OnScreen", CLAIM] {
            let report = check(&doc, scenario, property, None).unwrap();
            assert_eq!(report.judgement(), Some(Judgement::Met));
            let expected = match (scenario, property) {
                (_, "Missing") => "losePreview",
                (_, "OnScreen") => "snapshot",
                ("Working", CLAIM) => "restore",
                _ => {
                    assert_eq!(report.outcome, Outcome::Unreachable, "{scenario}");
                    assert!(report.witness.is_none());
                    let cutoff =
                        check(&doc, scenario, property, Some(report.stats.work - 1)).unwrap();
                    assert_eq!(cutoff.outcome, Outcome::Cutoff);
                    continue;
                }
            };
            assert_eq!(report.outcome, Outcome::Found);
            let witness = replay(&doc, &encode_trace(&report).unwrap(), None)
                .unwrap()
                .witness;
            let steps = witness.steps;
            if property == CLAIM {
                assert_eq!(
                    steps.iter().map(|s| s.action.as_str()).collect::<Vec<_>>(),
                    ["losePreview", "request", "restore"]
                );
                for step in &steps[1..] {
                    assert_eq!(step.arguments[0].value, Value::atom("Photo", "Lake"));
                }
            } else {
                assert_eq!(steps.len(), 1);
                // A single unrelated snapshot suffices even if restore is disabled.
                if property == "OnScreen" && matches!(scenario, "Working" | "Reversed") {
                    assert!(matches!(steps[0].action.as_str(), "snapshot" | "restore"));
                } else {
                    assert_eq!(steps[0].action, expected, "{scenario}");
                }
            }
        }
    }
}

#[test]
fn retaining_a_request_across_pages_introduces_a_false_success() {
    let broken = SOURCE.replace(
        "advanced := true\n    requested := false",
        "advanced := true",
    );
    let doc = prepare(&broken).unwrap();
    let report = check(&doc, "SeparatePages", CLAIM, None).unwrap();
    assert_eq!(report.outcome, Outcome::Found);
    let witness = replay(&doc, &encode_trace(&report).unwrap(), None)
        .unwrap()
        .witness;
    assert_eq!(
        witness
            .steps
            .iter()
            .map(|s| s.action.as_str())
            .collect::<Vec<_>>(),
        ["losePreview", "request", "closePage", "restore"]
    );
}
