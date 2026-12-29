// SPDX-License-Identifier: MPL-2.0

use model_workbench::{Judgement, Outcome, check, describe, encode_trace, prepare, replay};

const SOURCE: &str = include_str!("../../../examples/authorization-scale/invitation_reissue.model");

#[test]
fn reject_stale_tickets_and_keep_replacements_usable() {
    let document = prepare(SOURCE).unwrap();
    let queries = describe(&document).unwrap().queries;
    let no_pending = ["issueOld", "revokeOld", "presentOld"];
    let stale = ["issueOld", "revokeOld", "reissue", "presentOld"];
    let fresh = ["issueOld", "revokeOld", "reissue", "presentNew"];
    let expected: [(&str, &str, Outcome, &[&str]); 8] = [
        ("Exact", "OnlyPresentedPending", Outcome::Holds, &[]),
        (
            "AccountMatch",
            "OnlyPresentedPending",
            Outcome::Violation,
            &stale,
        ),
        ("AccountBlock", "OnlyPresentedPending", Outcome::Holds, &[]),
        (
            "AccountMatch",
            "SomeInvitationWasPending",
            Outcome::Holds,
            &[],
        ),
        (
            "NoPendingCheck",
            "SomeInvitationWasPending",
            Outcome::Violation,
            &no_pending,
        ),
        (
            "Exact",
            "FreshApprovalAfterRevocation",
            Outcome::Found,
            &fresh,
        ),
        (
            "AccountMatch",
            "FreshApprovalAfterRevocation",
            Outcome::Found,
            &fresh,
        ),
        (
            "AccountBlock",
            "FreshApprovalAfterRevocation",
            Outcome::Unreachable,
            &[],
        ),
    ];
    assert_eq!(queries.len(), expected.len());
    for (scenario, property, outcome, actions) in expected {
        let report = check(&document, scenario, property, None).unwrap();
        assert_eq!(
            report.judgement(),
            Some(Judgement::Met),
            "{scenario}/{property}"
        );
        assert_eq!(report.outcome, outcome, "{scenario}/{property}");
        if actions.is_empty() {
            assert!(report.witness.is_none(), "{scenario}/{property}");
            // Independent invitation-ledger graph sizes for exhausted queries.
            let counts = match scenario {
                "Exact" => (6, 5),
                "AccountMatch" => (8, 7),
                "AccountBlock" => (5, 4),
                _ => panic!("unexpected exhausted scenario: {scenario}"),
            };
            assert_eq!(
                (report.stats.states, report.stats.named_edges),
                counts,
                "{scenario}/{property}"
            );
        } else {
            let trace = encode_trace(&report).unwrap();
            let replayed = replay(&document, &trace, None).unwrap();
            assert_eq!(Some(&replayed.witness), report.witness.as_ref());
            assert_eq!(
                replayed
                    .witness
                    .steps
                    .iter()
                    .map(|step| step.action.as_str())
                    .collect::<Vec<_>>(),
                actions,
                "{scenario}/{property}"
            );
        }
    }
}
