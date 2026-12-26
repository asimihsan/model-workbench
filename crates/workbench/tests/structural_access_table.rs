use model_workbench::{DiagnosticKind, Outcome, check, prepare, satisfiability};

#[test]
fn quantified_payload_grants_match_ordinary_search() {
    for (property, outcome) in [
        (
            "all t in Team: Granted(t, Publish) in grants",
            Outcome::InstanceNotFound,
        ),
        (
            "any t in Team: Granted(t, Publish) in grants",
            Outcome::InstanceFound,
        ),
        (
            "any t in Team: t == News and Granted(t, Publish) in grants",
            Outcome::InstanceFound,
        ),
        (
            "any t in Team: t == Books and Granted(t, Publish) in grants",
            Outcome::InstanceNotFound,
        ),
    ] {
        let document = prepare(&format!(
            "model Publishing {{
                enum Team {{ News, Books }}
                enum Action {{ Publish, Review }}
                enum Grant {{ Granted(Team, Action) }}
                const grants: Set<Grant>
                fact Allowed = Granted(News, Publish) in grants
                    and not (Granted(Books, Publish) in grants)
                predicate Target = {property}
                scenario S {{}}
                find instance Target in S
            }}"
        ))
        .unwrap();
        assert_eq!(
            check(&document, "S", "Target", None).unwrap().outcome,
            outcome
        );
        let formula = satisfiability::compile(&document, "S", "Target").unwrap();
        assert!(formula.variables <= 12, "tiny exhaustive control");
        let mut matches = 0;
        let mut legal = 0;
        for mask in 0..(1_u32 << formula.variables) {
            let assignment: Vec<_> = (0..formula.variables)
                .map(|bit| mask & (1 << bit) != 0)
                .collect();
            legal += usize::from(formula.decode_values(&assignment, false).is_some());
            if formula.decode_values(&assignment, true).is_some() {
                assert_eq!(
                    formula.verify_match(&document, &assignment, None).unwrap(),
                    Outcome::InstanceFound
                );
                matches += 1;
            }
        }
        assert_eq!(legal, 4);
        assert_eq!(
            matches,
            if outcome == Outcome::InstanceFound {
                4
            } else {
                0
            }
        );
    }
}

#[test]
fn grounded_non_boolean_conditional_does_not_hide_a_partial_branch() {
    let document = prepare(
        "model Publishing {
            enum Team { News, Books }
            const empty: Seq<Team, 1>
            predicate Target = (if true then News else head(empty)) == News
            scenario S { bind empty = [] }
            find instance Target in S
        }",
    )
    .unwrap();
    assert_eq!(
        satisfiability::compile(&document, "S", "Target")
            .err()
            .unwrap()
            .kind,
        DiagnosticKind::Unsupported
    );
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn owned_solver_checks_six_by_six_grants_and_detects_missing_rules() {
    use std::num::NonZeroU64;

    use satisfiability::{OwnedStructuralAnswer, solve_owned};

    for (publish_requires_review, review_requires_stage) in
        [(true, true), (true, false), (false, true)]
    {
        let publish_rule = if publish_requires_review {
            "fact PublishRule = all t in Team:
                (Granted(t, Publish) in grants) implies (Granted(t, Review) in grants)"
        } else {
            ""
        };
        let review_rule = if review_requires_stage {
            "fact ReviewRule = all t in Team:
                (Granted(t, Review) in grants) implies (Granted(t, Stage) in grants)"
        } else {
            ""
        };
        let document = prepare(&format!(
            "model Publishing {{
                enum Team {{ News, Books, Sports, Arts, Science, Travel }}
                enum Action {{ Publish, Review, Stage, Archive, Read, Edit }}
                enum Grant {{ Granted(Team, Action) }}
                const grants: Set<Grant>
                {publish_rule}
                {review_rule}
                invariant Valid = all t in Team:
                    (Granted(t, Publish) in grants) implies (Granted(t, Stage) in grants)
                scenario S {{}}
                check Valid in S
            }}"
        ))
        .unwrap();

        let answer = solve_owned(
            &document,
            "S",
            "Valid",
            NonZeroU64::new(5_000_000).unwrap(),
            Some(5_000_000),
        )
        .unwrap();
        if publish_requires_review && review_requires_stage {
            assert_eq!(answer, OwnedStructuralAnswer::Holds);
        } else {
            let OwnedStructuralAnswer::Violation { assignment } = answer else {
                panic!("missing rule must produce a violating arrangement, got {answer:?}");
            };
            let formula = satisfiability::compile(&document, "S", "Valid").unwrap();
            assert_eq!(
                formula.verify_match(&document, &assignment, None).unwrap(),
                Outcome::Violation
            );
        }
    }
}
