use super::{INITIAL, Inbox, MODEL, REQUESTS, decode, oracle, successors};
use model_workbench::{Outcome, check, encode_trace, prepare, replay};

const DECLARATIONS: &str =
    include_str!("../../examples/mutation_matrix/durable_inbox/declarations.model");

#[test]
fn fault_activation_targets_require_a_change_to_the_same_request() {
    const FIRST: u8 = 1;
    type Target = fn(&Inbox) -> bool;

    let cases: [(usize, &str, &str, usize, Target); 3] = [
        (1, "Split", "SplitActivated", 2, |s| {
            s.pending == FIRST && s.effects & FIRST != 0 && s.inbox & FIRST == 0
        }),
        (2, "Forgotten", "DedupLossActivated", 4, |s| {
            !s.up && s.acknowledged & FIRST != 0 && s.effects & FIRST != 0 && s.inbox & FIRST == 0
        }),
        (3, "LostEffect", "EffectLossActivated", 4, |s| {
            !s.up && s.acknowledged & FIRST != 0 && s.inbox & FIRST != 0 && s.effects & FIRST == 0
        }),
    ];
    let prefix = MODEL.trim_end().strip_suffix('}').unwrap();
    let document = prepare(&format!("{prefix}{DECLARATIONS}}}\n")).unwrap();
    let (safe, _) = oracle::graph(INITIAL, |s| successors(s, 0));

    for (policy, scenario, property, shortest, target) in cases {
        assert!(!safe.keys().any(target), "{property}");
        let safe_result = check(&document, "Safe", property, None).unwrap();
        assert_eq!(safe_result.outcome, Outcome::Unreachable, "{property}");

        let (states, _) = oracle::graph(INITIAL, |s| successors(s, policy));
        let first = states
            .iter()
            .filter(|(s, _)| target(s))
            .map(|(_, d)| *d)
            .min();
        assert_eq!(first, Some(shortest), "{property}");
        let result = check(&document, scenario, property, None).unwrap();
        assert_eq!(result.outcome, Outcome::Found, "{property}");
        let replayed = replay(&document, &encode_trace(&result).unwrap(), None).unwrap();
        assert_eq!(replayed.witness.steps.len(), shortest, "{property}");
        let endpoint = oracle::validate(
            &replayed.witness,
            INITIAL,
            decode,
            |v| oracle::ordinal(v, REQUESTS),
            |s| successors(s, policy),
        );
        assert!(target(&endpoint), "{property}");
    }
}
