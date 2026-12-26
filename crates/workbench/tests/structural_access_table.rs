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
