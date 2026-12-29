use crate::campaign::{READ, STALE, capture, matches_capture, rebuild, schedule};
use model_workbench::{CompatiblePath, SessionInstance};

use crate::{SOURCE, SessionModel, prepare};

use super::{LIMIT, MAX_STEPS, generate, generate_with, seeded_choice};

fn prefer_fault_window(enabled: &[&'static str], random: &mut u64) -> &'static str {
    // Preserve the pending ACK before requesting a reset, and observe it
    // after recovery before a fresh ACK advances the cursor.
    for action in ["sendOriginalSecond", "crash", STALE] {
        if enabled.contains(&action) {
            return action;
        }
    }
    let active = enabled.strip_suffix(&[READ]).unwrap_or(enabled);
    seeded_choice(if active.is_empty() { enabled } else { active }, random)
}

const CASES: u64 = 8;
const DIRECTED_WINDOW: [&str; 8] = [
    "sendOriginalSecond",
    "requestReset",
    "acceptReset",
    "crash",
    "restart",
    "reconnect",
    "replayFirst",
    STALE,
];

fn windows(instance: &SessionInstance<'_>) -> [Vec<(u64, CompatiblePath)>; 2] {
    let mut windows = [Vec::new(), Vec::new()];
    for seed in 0..CASES {
        let arms = [
            generate(instance, seed).unwrap(),
            generate_with(instance, seed, prefer_fault_window).unwrap(),
        ];
        for (arm, commands) in windows.iter_mut().zip(arms) {
            assert!(commands.len() <= MAX_STEPS);
            if !commands.is_empty() {
                let path = rebuild(instance, &commands)
                    .unwrap()
                    .expect("window path replays");
                arm.push((seed, path));
            }
        }
    }
    windows
}

#[test]
fn guides_the_stale_acknowledgment_window_under_the_same_budget() {
    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Bound", "CursorWithinReplay").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let [seeded, guided] = windows(&instance);
    assert_eq!(
        seeded
            .iter()
            .map(|(seed, path)| (*seed, path.steps.len()))
            .collect::<Vec<_>>(),
        [(3, 12), (7, 13)],
    );
    assert_eq!(guided.len() as u64, CASES);
    for (seed, path) in guided {
        assert!(
            path.steps
                .iter()
                .map(|step| step.action.as_str())
                .eq(DIRECTED_WINDOW),
            "guided seed {seed}"
        );
    }
}

#[test]
#[ignore = "requires the process-backed recovery qualification"]
fn captures_guided_and_seeded_stale_acknowledgments_in_sqlite() {
    let document = prepare(SOURCE).unwrap();
    let model = SessionModel::prepare(&document, "Bound", "CursorWithinReplay").unwrap();
    let instance = model.bind(None, LIMIT).unwrap();
    let arms = windows(&instance);
    for (arm, cases) in ["seeded", "guided"].into_iter().zip(&arms) {
        for (seed, path) in cases {
            let schedule = schedule(path).unwrap();
            for (variant, faulty) in [("unbound", true), ("bound", false)] {
                let recording = capture(&schedule, variant).unwrap();
                assert!(
                    matches_capture(&recording, &schedule, faulty),
                    "seed {seed}, {arm}, {variant}"
                );
                let end = &recording["history"][path.steps.len()];
                let (cursor, acknowledgment) = if faulty {
                    ("Second", "accepted")
                } else {
                    ("Empty", "rejected")
                };
                assert_eq!(end["observed"]["cursor"], cursor);
                assert_eq!(end["acknowledgment"]["disposition"], acknowledgment);
            }
        }
    }
    assert_eq!(arms.each_ref().map(Vec::len), [2, CASES as usize]);
}
