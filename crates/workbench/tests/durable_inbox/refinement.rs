//! Compare two abstract ledgers against an independent concrete graph.

use model_workbench::{
    DiagnosticKind, RefinementObligation, RefinementSelection, check_refinement, prepare_ad_hoc,
    replay_refinement,
};
use model_workbench_protocol::refinement::MappingDocument;

use super::*;

const ROOT_EFFECT: &str = include_str!("../../../../examples/inbox-refinement/effect_ledger.model");
const ROOT_COUNT: &str =
    include_str!("../../../../examples/inbox-refinement/counting_ledger.model");
const MAP_EFFECT: &[u8] =
    include_bytes!("../../../../examples/inbox-refinement/effect_mapping.json");
const MAP_COUNT: &[u8] =
    include_bytes!("../../../../examples/inbox-refinement/counting_mapping.json");
const LIMIT: u64 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ledger {
    submitted: u8,
    recorded: u8,
    counts: Option<[u8; 2]>,
}

impl Ledger {
    fn project(state: Inbox, counting: bool) -> Self {
        Self {
            submitted: state.requests,
            recorded: state.effects,
            counts: counting.then_some(state.applications),
        }
    }

    fn safe(self) -> bool {
        if let Some(counts) = self.counts {
            !counts.contains(&2)
        } else {
            self.recorded & !self.submitted == 0
        }
    }

    fn simulates(self, change: &Edge<Inbox>) -> bool {
        let target = Self::project(change.target, self.counts.is_some());
        match change.action {
            "submit" => {
                let bit = 1 << change.arguments[0];
                self.submitted & bit == 0
                    && target
                        == Self {
                            submitted: self.submitted | bit,
                            ..self
                        }
            }
            "commit" | "apply" => {
                let r = change.arguments[0];
                let bit = 1 << r;
                self.submitted & bit != 0
                    && (self.counts.is_none() || self.recorded & bit == 0)
                    && target
                        == Self {
                            recorded: self.recorded | bit,
                            counts: self.counts.map(|mut counts| {
                                counts[usize::from(r)] = 1;
                                counts
                            }),
                            ..self
                        }
            }
            _ => target == self,
        }
    }
}

#[test]
fn application_counts_distinguish_a_lost_safety_fact_from_a_bad_step() {
    let document = prepare(MODEL).unwrap();
    let (_, additional) = prepare_ad_hoc(MODEL, "Forgotten", "AckedEffect").unwrap();
    let effect = prepare(ROOT_EFFECT).unwrap();
    let counted = prepare(ROOT_COUNT).unwrap();
    let effect_map = MappingDocument::decode(MAP_EFFECT).unwrap().mapping;
    let count_map = MappingDocument::decode(MAP_COUNT).unwrap().mapping;
    let modified = prepare(&format!("// Altered replay source.\n{ROOT_EFFECT}")).unwrap();

    for (source, property, expected_edges) in [
        (&effect, "EffectWasSubmitted", 18),
        (&counted, "CountedOnce", 12),
    ] {
        let report = check(source, "Ledger", property, Some(LIMIT)).unwrap();
        assert_eq!(report.outcome, Outcome::Holds);
        assert_eq!(
            (report.stats.states, report.stats.named_edges),
            (9, expected_edges)
        );
    }

    for (policy, scenario, property, counting, expected_failures) in [
        (0, "Safe", "AtMostOnce", false, (0, 0)),
        (0, "Safe", "AtMostOnce", true, (0, 0)),
        (2, "Forgotten", "AckedEffect", false, (0, 0)),
        (2, "Forgotten", "AtMostOnce", false, (0, 56)),
        (2, "Forgotten", "AtMostOnce", true, (48, 0)),
        (1, "Split", "AtMostOnce", false, (0, 52)),
        (1, "Split", "AtMostOnce", true, (12, 0)),
        (3, "LostEffect", "AckedEffect", false, (12, 29)),
    ] {
        let concrete = RefinementSelection {
            document: if scenario == "Forgotten" && property == "AckedEffect" {
                &additional
            } else {
                &document
            },
            scenario,
            property,
        };
        let (abstract_document, abstract_property, mapping) = if counting {
            (&counted, "CountedOnce", &count_map)
        } else {
            (&effect, "EffectWasSubmitted", &effect_map)
        };
        let abstraction = RefinementSelection {
            document: abstract_document,
            scenario: "Ledger",
            property: abstract_property,
        };
        let (states, named_edges) = oracle::graph(INITIAL, |state| successors(state, policy));
        let unsafe_states = states
            .keys()
            .filter(|&&state| violated(&state, property) && Ledger::project(state, counting).safe())
            .count();
        let bad_steps = states
            .keys()
            .map(|&state| {
                let projected = Ledger::project(state, counting);
                successors(&state, policy)
                    .iter()
                    .filter(|change| !projected.simulates(change))
                    .count()
            })
            .sum::<usize>();
        assert_eq!(
            (bad_steps, unsafe_states),
            expected_failures,
            "{scenario}/{property}/{counting}"
        );

        let checked = check_refinement(concrete, abstraction, mapping, LIMIT).unwrap();
        assert_eq!(
            (checked.states.0 as usize, checked.named_edges.0),
            (states.len(), named_edges)
        );
        assert_eq!(checked.initial.count.0, 0);
        assert_eq!(checked.transitions.count.0 as usize, bad_steps);
        assert_eq!(checked.safety.count.0 as usize, unsafe_states);
        assert_eq!(checked.rejects(), bad_steps + unsafe_states > 0);

        for (obligation, count) in [
            (RefinementObligation::Transition, bad_steps),
            (RefinementObligation::Safety, unsafe_states),
        ] {
            let evidence = checked.evidence(obligation);
            assert_eq!(evidence.is_some(), count > 0);
            let Some(evidence) = evidence else {
                continue;
            };
            let end = oracle::validate(
                &evidence.prefix,
                INITIAL,
                decode,
                |value| oracle::ordinal(value, REQUESTS),
                |state| successors(state, policy),
            );
            if obligation == RefinementObligation::Safety {
                assert!(violated(&end, property) && Ledger::project(end, counting).safe());
            } else {
                let mut steps = evidence.prefix.steps.iter().rev();
                let last = steps.next().unwrap();
                let before = decode(
                    steps
                        .next()
                        .map_or(&evidence.prefix.initial, |step| &step.destination),
                );
                let args = last
                    .arguments
                    .iter()
                    .map(|binding| oracle::ordinal(&binding.value, REQUESTS))
                    .collect::<Vec<_>>();
                let step = successors(&before, policy)
                    .into_iter()
                    .find(|edge| {
                        edge.action == last.action && edge.arguments == args && edge.target == end
                    })
                    .unwrap();
                assert!(!Ledger::project(before, counting).simulates(&step));
            }
            if scenario == "Forgotten" {
                assert_eq!(
                    evidence
                        .prefix
                        .steps
                        .iter()
                        .map(|step| step.action.as_str())
                        .collect::<Vec<_>>(),
                    ["submit", "commit", "crash", "recover", "commit"],
                );
            }
            assert!(
                replay_refinement(concrete.document, abstract_document, &evidence, LIMIT).is_ok()
            );
            if !counting {
                assert!(matches!(
                    replay_refinement(concrete.document, &modified, &evidence, LIMIT),
                    Err(error) if error.kind == DiagnosticKind::InvalidReplay
                ));
            }
        }
    }
}
