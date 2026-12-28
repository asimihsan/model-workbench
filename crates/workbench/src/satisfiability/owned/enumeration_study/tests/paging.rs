use super::*;

#[test]
fn final_residual_proof_cutoff_retains_the_last_result_for_retry() {
    let document = prepare(SOURCE).unwrap();
    let complete = enumerate_owned_page(&document, "Fixed", "P", None, cap(1), WORK).unwrap();
    assert_eq!(complete.report.status, EnumerationStatus::Exhausted);
    assert_eq!(complete.report.artifacts.len(), 1);
    assert!(complete.report.proof_work > 0);
    let exact = complete.report.work_used();

    let incomplete =
        enumerate_owned_page(&document, "Fixed", "P", None, cap(1), exact - 1).unwrap();
    assert_eq!(incomplete.report.status, EnumerationStatus::Cutoff);
    assert_eq!(
        incomplete.report.cutoff,
        Some(OwnedEnumerationCutoff::ProofChecking)
    );
    assert_eq!(incomplete.report.artifacts, complete.report.artifacts);
    assert!(incomplete.report.work_used() < exact);
    let cursor = incomplete.next_cursor.unwrap();
    let final_page =
        enumerate_owned_page(&document, "Fixed", "P", Some(&cursor), cap(1), exact).unwrap();
    assert_eq!(final_page.report.status, EnumerationStatus::Exhausted);
    assert_eq!(final_page.report.work_used(), exact);
    assert!(final_page.report.artifacts.is_empty());
    assert!(final_page.next_cursor.is_none());
}
use serde_json::json;

const WORK: u64 = 2_000_000;

#[test]
fn paged_sat_order_matches_the_uninterrupted_search() {
    let doc = prepare(SOURCE).unwrap();
    let all = enumerate_owned_study(&doc, "S", "P", cap(128), WORK).unwrap();
    for size in [5, 16, 64] {
        let mut after = None;
        let mut combined = Vec::new();
        for _ in 0..all.artifacts.len().div_ceil(size) {
            let page =
                enumerate_owned_page(&doc, "S", "P", after.as_ref(), cap(size), WORK).unwrap();
            assert_eq!(page.prefix_work == 0, after.is_none());
            assert!(page.prefix_work <= page.report.work_used());
            combined.extend(page.report.artifacts);
            after = page.next_cursor;
            if combined.len() == all.artifacts.len() {
                assert_eq!(page.report.status, EnumerationStatus::Exhausted);
                assert!(after.is_none());
            } else {
                assert_eq!(page.report.status, EnumerationStatus::More);
                assert!(after.is_some());
            }
        }
        assert_eq!(combined, all.artifacts);
    }
}

#[test]
fn prefix_and_first_new_result_cutoffs_preserve_the_previous_cursor() {
    let doc = prepare(SOURCE).unwrap();
    let first = enumerate_owned_page(&doc, "S", "P", None, cap(3), WORK).unwrap();
    let cursor = first.next_cursor.unwrap();
    let expected = enumerate_owned_page(&doc, "S", "P", Some(&cursor), cap(1), WORK).unwrap();
    let prefix = enumerate_owned_study(&doc, "S", "P", cap(2), WORK).unwrap();
    assert_eq!(prefix.status, EnumerationStatus::More);
    // The uninterrupted lookahead verifies the third value without emitting it.
    assert_eq!(expected.prefix_work, prefix.work_used());
    for work in [0, expected.prefix_work - 1, expected.prefix_work] {
        let cutoff = enumerate_owned_page(&doc, "S", "P", Some(&cursor), cap(1), work).unwrap();
        assert_eq!(cutoff.report.status, EnumerationStatus::Cutoff);
        assert_eq!(cutoff.report.cutoff, Some(OwnedEnumerationCutoff::Work));
        assert!(cutoff.report.artifacts.is_empty());
        assert_eq!(cutoff.next_cursor.as_ref(), Some(&cursor));
        assert_eq!(cutoff.prefix_work, cutoff.report.work_used());
    }
    let exact = expected.report.work_used();
    let retried = enumerate_owned_page(&doc, "S", "P", Some(&cursor), cap(1), exact).unwrap();
    assert_eq!(retried.report.status, expected.report.status);
    assert_eq!(retried.report.artifacts, expected.report.artifacts);
    assert_eq!(retried.next_cursor, expected.next_cursor);

    let (mut below, mut enough) = (expected.prefix_work, exact);
    while enough - below > 1 {
        let midpoint = below + (enough - below) / 2;
        let page = enumerate_owned_page(&doc, "S", "P", Some(&cursor), cap(1), midpoint).unwrap();
        if page.report.artifacts.is_empty() {
            below = midpoint;
        } else {
            enough = midpoint;
        }
    }
    let cutoff = enumerate_owned_page(&doc, "S", "P", Some(&cursor), cap(1), below).unwrap();
    assert_eq!(cutoff.report.cutoff, Some(OwnedEnumerationCutoff::Work));
    assert!(cutoff.report.artifacts.is_empty());
    assert_eq!(cutoff.next_cursor.as_ref(), Some(&cursor));
    let first_new = enumerate_owned_page(&doc, "S", "P", Some(&cursor), cap(1), enough).unwrap();
    assert_eq!(first_new.report.artifacts, expected.report.artifacts);
    assert_eq!(first_new.next_cursor, expected.next_cursor);
}

#[test]
fn a_cursor_is_bound_to_source_selection_formula_order_and_verified_anchor() {
    let doc = prepare(SOURCE).unwrap();
    let prefix = enumerate_owned_page(&doc, "S", "P", None, cap(2), WORK).unwrap();
    let original = prefix.next_cursor.unwrap();
    let source = prepare(&format!("{SOURCE}\n")).unwrap();
    for (document, scenario, property) in [
        (&source, "S", "P"),
        (&doc, "Fixed", "P"),
        (&doc, "S", "All"),
    ] {
        let rejected =
            enumerate_owned_page(document, scenario, property, Some(&original), cap(1), 0)
                .unwrap_err();
        assert_eq!(rejected.kind, DiagnosticKind::Input);
    }
    let json = serde_json::to_value(&original).unwrap();
    let restored: OwnedEnumerationCursor = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(original, restored);
    for (name, value) in [
        ("order_version", json!(999)),
        ("formula_sha256", json!("0".repeat(64))),
        ("position", json!(0)),
        ("position", json!(3)),
        ("position", json!(4097)),
        ("position", json!(65)),
        ("anchor_sha256", json!("0".repeat(64))),
    ] {
        let mut changed = json.clone();
        changed[name] = value;
        let cursor = serde_json::from_value(changed).unwrap();
        let rejected =
            enumerate_owned_page(&doc, "S", "P", Some(&cursor), cap(1), WORK).unwrap_err();
        assert_eq!(rejected.kind, DiagnosticKind::Input, "{name}");
    }
}

#[test]
fn no_match_and_no_instance_have_no_resume_position() {
    let normal = prepare(SOURCE).unwrap();
    let impossible =
        prepare(&SOURCE.replace("  predicate P", "  fact Impossible = false\n  predicate P"))
            .unwrap();
    for (doc, property, status) in [
        (&normal, "Absent", EnumerationStatus::Exhausted),
        (&impossible, "P", EnumerationStatus::NoInstance),
    ] {
        let page = enumerate_owned_page(doc, "S", property, None, cap(5), WORK).unwrap();
        assert_eq!(page.report.status, status);
        assert!(page.report.artifacts.is_empty());
        assert!(page.next_cursor.is_none());
    }
}

#[test]
fn flexible_paxos_pages_finish_in_the_uninterrupted_order_and_charge_reconstruction() {
    let source = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/flexible-paxos/quorums.model"
    ));
    let doc = prepare(source).unwrap();
    let property = "SingleFailureAvailable";
    let limit = 20_000_000;
    let one_shot = enumerate_owned_study(&doc, "Safe", property, cap(128), limit).unwrap();
    assert_eq!(one_shot.status, EnumerationStatus::Exhausted);
    assert_eq!(one_shot.artifacts.len(), 24);
    let mut after = None;
    let mut observed = Vec::new();
    let mut total_work = 0;
    for index in 0..4 {
        let page =
            enumerate_owned_page(&doc, "Safe", property, after.as_ref(), cap(7), limit).unwrap();
        let work = page.report.work_used();
        total_work += work;
        assert_eq!(page.prefix_work == 0, index == 0);
        if index == 3 {
            assert_eq!(page.report.status, EnumerationStatus::Exhausted);
            assert_eq!(page.report.artifacts.len(), 3);
            assert_eq!(work, one_shot.work_used());
            assert!(page.next_cursor.is_none());
        } else {
            assert_eq!(page.report.status, EnumerationStatus::More);
            assert_eq!(page.report.artifacts.len(), 7);
        }
        observed.extend(page.report.artifacts);
        after = page.next_cursor;
    }
    assert_eq!(observed, one_shot.artifacts);
    assert!(total_work > one_shot.work_used());
}
