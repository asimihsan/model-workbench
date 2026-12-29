// SPDX-License-Identifier: MPL-2.0

use model_workbench::{Outcome, check, encode_trace, prepare, replay};

const SOURCE: &str = include_str!("../../../site/docs/startup-pair.model");

#[test]
fn readiness_and_service_activation_are_separate_obligations() {
    // With two services that only start, enumerate every Boolean guard over
    // database readiness. An API allowed before database startup violates Ready.
    for (guard, safe, reachable, states) in [
        ("", false, true, 4),
        (" and Database in running", true, true, 3),
        (" and not (Database in running)", false, true, 4),
        (" and false", true, false, 2),
    ] {
        let source = SOURCE.replace(
            "when not (Api in running)",
            &format!("when not (Api in running){guard}"),
        );
        let extended = source
            .replace(
                "  scenario Pair",
                "  invariant Reverse = Database in running implies Api in running\n  scenario Pair",
            )
            .replace(
                "  check Ready in Pair",
                "  check Ready in Pair\n  check Reverse in Pair",
            );
        let extended = prepare(&extended).unwrap();
        let reverse = check(&extended, "Pair", "Reverse", None).unwrap();
        assert_eq!(reverse.outcome, Outcome::Violation);
        let trace = encode_trace(&reverse).unwrap();
        let witness = replay(&extended, &trace, None).unwrap().witness;
        assert_eq!(witness.steps.len(), 1);
        assert_eq!(witness.steps[0].action, "startDatabase");
        let document = prepare(&source).unwrap();
        let ready = check(&document, "Pair", "Ready", None).unwrap();
        if safe {
            assert_eq!(ready.outcome, Outcome::Holds);
            assert_eq!(ready.stats.states, states);
        } else {
            assert_eq!(ready.outcome, Outcome::Violation);
            let trace = encode_trace(&ready).unwrap();
            let witness = replay(&document, &trace, None).unwrap().witness;
            assert_eq!(witness.steps.len(), 1);
            assert_eq!(witness.steps[0].action, "startApi");
        }
        let serving = check(&document, "Pair", "Serving", None).unwrap();
        if reachable {
            assert_eq!(serving.outcome, Outcome::Found);
            let trace = encode_trace(&serving).unwrap();
            let witness = replay(&document, &trace, None).unwrap().witness;
            assert_eq!(witness.steps.len(), if safe { 2 } else { 1 });
            assert_eq!(witness.steps.last().unwrap().action, "startApi");
        } else {
            assert_eq!(serving.outcome, Outcome::Unreachable);
        }
    }
}
