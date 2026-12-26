// SPDX-License-Identifier: MPL-2.0

use model_workbench::{Outcome, check, describe, encode_trace, prepare, replay};

fn verify_lesson(source: &str, query_count: usize) {
    let document = prepare(source).expect("tutorial parses");
    let lesson = describe(&document).expect("tutorial queries resolve");
    assert_eq!(lesson.queries.len(), query_count, "{}", lesson.model);
    for query in &lesson.queries {
        let label = format!("{} in {}", query.property, query.scenario);
        let expected = query
            .expectation
            .unwrap_or_else(|| panic!("{label} needs a declared expectation"));
        let report = check(&document, &query.scenario, &query.property, None)
            .unwrap_or_else(|error| panic!("{label}: {error}"));
        assert_eq!(report.outcome, expected.outcome(), "{label}");
        if matches!(report.outcome, Outcome::Found | Outcome::Violation) {
            let encoded = encode_trace(&report).expect("tutorial witness encodes");
            let verified = replay(&document, &encoded, None).expect("tutorial witness replays");
            assert_eq!(verified.selection, report.selection, "{label}");
            assert_eq!(Some(verified.witness), report.witness, "{label}");
            assert_eq!(verified.lasso, report.lasso, "{label}");
        }
    }
}

#[test]
fn weather_display_declared_checks_and_replays() {
    verify_lesson(
        include_str!("../../../examples/weather-display/weather_display.model"),
        6,
    );
}

#[test]
fn museum_directory_declared_checks_and_replays() {
    verify_lesson(
        include_str!("../../../examples/museum-directory/museum_directory.model"),
        5,
    );
}

#[test]
fn recipe_labels_declared_checks_and_replays() {
    verify_lesson(
        include_str!("../../../examples/recipe-labels/recipe_labels.model"),
        8,
    );
}

#[test]
fn tombstone_repair_declared_checks_and_replays() {
    verify_lesson(
        include_str!("../../../examples/tombstone-repair/tombstone_repair.model"),
        7,
    );
}

#[test]
fn retry_backlog_declared_checks_and_replays() {
    verify_lesson(
        include_str!("../../../examples/retry-backlog/retry_backlog.model"),
        7,
    );
}
