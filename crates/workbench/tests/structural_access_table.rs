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
    use satisfiability::{OwnedStructuralAnswer, check_owned};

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

        let (cutoff, empty) = check_owned(&document, "S", "Valid", 0).unwrap();
        assert_eq!(cutoff, OwnedStructuralAnswer::Cutoff);
        assert!(empty.target.is_none() && empty.facts.is_none());
        assert!(empty.verification.is_none() && empty.instance.is_none());

        let budget = model_workbench::DEFAULT_WORK_LIMIT;
        let (answer, evidence) = check_owned(&document, "S", "Valid", budget).unwrap();
        assert!(evidence.instance.is_some());
        assert!(evidence.target.unwrap().used > 0);
        assert!(evidence.verification.unwrap().used > 0);
        let phases = [evidence.target, evidence.facts, evidence.verification];
        assert!(
            phases
                .into_iter()
                .flatten()
                .all(|phase| phase.used <= phase.limit)
        );
        assert!(
            phases
                .into_iter()
                .flatten()
                .map(|phase| phase.limit)
                .sum::<u64>()
                <= budget
        );
        assert_eq!(
            evidence.facts.is_some(),
            publish_requires_review && review_requires_stage
        );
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

#[test]
fn facts_verification_retains_only_completed_typed_bindings() {
    let source = "model Publishing {
        const allowed: Bool
        fact Legal = allowed
        invariant Valid = allowed
        scenario S {}
        check Valid in S
    }";
    let document = prepare(source).unwrap();
    let formula = satisfiability::compile(&document, "S", "Valid").unwrap();
    assert_eq!(formula.variables, 2);
    let assignment = [true, true];
    let verified = formula
        .verify_configuration(&document, &assignment, None, false)
        .unwrap();
    assert_eq!(verified.outcome, Outcome::Holds);
    let instance = verified.instance.unwrap();
    assert_eq!(instance.bindings.len(), 1);
    assert_eq!(instance.bindings[0].name, "allowed");
    assert!(verified.work > 0);

    let interrupted = formula
        .verify_configuration(&document, &assignment, Some(verified.work - 1), false)
        .unwrap();
    assert_eq!(interrupted.outcome, Outcome::Cutoff);
    assert!(interrupted.instance.is_none());

    let other_source = prepare(&format!("{source}\n")).unwrap();
    assert_eq!(
        formula
            .verify_configuration(&other_source, &assignment, None, false)
            .unwrap_err()
            .kind,
        DiagnosticKind::Input
    );
}

#[test]
fn receipt_checks_repeated_names_before_materializing_bindings() {
    let token = "t".repeat(16_384);
    let document = prepare(&format!(
        "model Publishing {{
            sig Key sig Token
            const value: TotalMap<Key, Token>
            predicate Choose = true
            scenario S {{ scope Key = exactly 2047 scope Token = {{{token}}} }}
            find instance Choose in S
        }}"
    ))
    .unwrap();
    let formula = satisfiability::compile(&document, "S", "Choose").unwrap();
    assert_eq!(formula.variables, 1);
    let receipt = formula
        .verify_configuration(&document, &[true], None, true)
        .unwrap();
    assert_eq!(receipt.outcome, Outcome::Cutoff);
    assert!(receipt.work > 0);
    assert!(receipt.instance.is_none());
    assert_eq!(
        formula.verify_match(&document, &[true], None).unwrap(),
        Outcome::InstanceFound
    );
    #[cfg(all(
        feature = "owned-structural-solver",
        feature = "instrumentation",
        not(target_family = "wasm")
    ))]
    {
        let page = satisfiability::enumerate_owned_page(
            &document,
            "S",
            "Choose",
            None,
            std::num::NonZeroUsize::MIN,
            u64::MAX,
        )
        .unwrap();
        assert_eq!(
            page.report.cutoff,
            Some(satisfiability::OwnedEnumerationCutoff::Artifact)
        );
        assert!(page.report.artifacts.is_empty());
        assert!(page.next_cursor.is_none());
    }
}

#[cfg(feature = "owned-structural-solver")]
#[test]
fn zero_and_one_work_still_validate_the_selected_query() {
    let document = prepare(
        "model Publishing {
            const empty: Seq<Bool, 1>
            predicate Partial = head(empty)
            scenario S { bind empty = [] }
            find instance Partial in S
        }",
    )
    .unwrap();
    for budget in [0, 1] {
        for property in ["Partial", "Missing"] {
            let normal = satisfiability::compile(&document, "S", property)
                .err()
                .unwrap();
            let bounded =
                satisfiability::check_owned(&document, "S", property, budget).unwrap_err();
            assert_eq!(bounded.kind, normal.kind);
        }
    }
}
