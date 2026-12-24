use crate::{Diagnostic, DiagnosticKind, check, prepare};

fn error(source: &str) -> Diagnostic {
    let model = prepare(source).expect("model syntax");
    check(&model, "Fixed", "Safe", None).expect_err("invalid source model")
}

#[test]
fn static_fact_reports_the_state_read_inside_nested_helpers() {
    let source = "
        model Phases {
            var flag: Bool
            fn readFlag(): Bool = flag
            fn forwarded(): Bool = readFlag()
            fact Static = forwarded()
            init { true }
            invariant Safe = true
            scenario Fixed {}
            check Safe in Fixed
        }
    ";
    let failure = error(source);
    assert_eq!(failure.kind, DiagnosticKind::Input);
    assert!(failure.message.contains("static expression"));
    assert_eq!(&source[failure.span.unwrap()], "flag");
}

#[test]
fn total_map_binding_rejects_duplicates_and_uncovered_keys() {
    let source = "
        model Binding {
            sig K
            enum V { Good }
            const m: TotalMap<K, V>
            init { true }
            invariant Safe = m[a] == Good
            scenario Fixed {
                scope K = {a, b}
                bind m = {a: Good, a: Good}
            }
            check Safe in Fixed
        }
    ";
    let duplicate = error(source);
    assert_eq!(duplicate.kind, DiagnosticKind::Input);
    assert!(duplicate.message.contains("duplicate key"));
    assert_eq!(&source[duplicate.span.unwrap()], "{a: Good, a: Good}");

    let incomplete = source.replace("{a: Good, a: Good}", "{a: Good}");
    let failure = error(&incomplete);
    assert_eq!(failure.kind, DiagnosticKind::Input);
    assert!(failure.message.contains("cover the total map key domain"));
    assert_eq!(&incomplete[failure.span.unwrap()], "{a: Good}");
}

#[test]
fn compressed_record_types_have_a_bounded_expansion() {
    use std::fmt::Write;
    let mut source = String::from("model Records { record T0 { value: Bool } ");
    for index in 1..15 {
        let previous = index - 1;
        write!(
            source,
            "record T{index} {{ left: T{previous} right: T{previous} }} "
        )
        .unwrap();
    }
    source.push_str("var value: T14 init { true } invariant Safe = true scenario Fixed {} check Safe in Fixed }");
    let failure = error(&source);
    assert_eq!(failure.kind, DiagnosticKind::Cutoff);
    assert!(failure.message.contains("type expansion"));
    assert!(failure.span.is_some());
}

#[test]
fn expanded_type_nesting_is_bounded_for_aliases_and_generics() {
    use std::fmt::Write;

    let mut aliases = String::from("model Records { record R0 { member: Bool } ");
    for index in 1..34 {
        let previous = index - 1;
        write!(aliases, "record R{index} {{ member: R{previous} }} ").unwrap();
    }
    aliases.push_str(
        "var v: R33 init { true } invariant Safe = true scenario Fixed {} check Safe in Fixed }",
    );
    let generics = format!(
        "model Collections {{ var v: {}Bool{} init {{ true }} invariant Safe = true scenario Fixed {{}} check Safe in Fixed }}",
        "Set<".repeat(33),
        ">".repeat(33),
    );
    for source in [aliases, generics] {
        let failure = error(&source);
        assert_eq!(failure.kind, DiagnosticKind::Cutoff);
        assert!(failure.message.contains("type nesting"));
        assert!(failure.span.is_some());
    }
}

#[test]
fn deeply_parenthesized_expressions_report_a_cutoff() {
    let source = format!(
        "model Nested {{ init {{ true }} invariant Safe = {}true{} scenario Fixed {{}} check Safe in Fixed }}",
        "(".repeat(100),
        ")".repeat(100),
    );
    let failure = error(&source);
    assert_eq!(failure.kind, DiagnosticKind::Cutoff);
    assert!(failure.message.contains("expression elaboration"));
    assert!(failure.span.is_some());
}

fn structural_tree(source: &str) -> model_workbench_syntax::SyntaxTree {
    model_workbench_syntax::parse_bounded(source)
        .expect("valid source syntax")
        .tree
}

#[test]
fn structural_slice_without_init_keeps_unbound_constants_and_anonymous_labels() {
    use super::{SelectedQuery, elaborate};

    let root = structural_tree(
        "
        model Generated {
            sig Item
            const fixed: Bool
            const choice: Item
            var unused: UnknownType
            action unused(p: UnknownType) where { false }
            fn readUnused(): Bool = unrecognized
            predicate Wanted = fixed and (any candidate in Item: choice == candidate)
            scenario Fixed { scope Item = exactly 2 bind fixed = true }
            find instance Wanted in Fixed
        }
    ",
    );
    let selection = elaborate(root.root(), "Fixed", "Wanted").unwrap();
    assert!(matches!(selection.plan, SelectedQuery::Structural { .. }));
    assert_eq!(selection.atoms["Item"], ["@Item#0", "@Item#1"]);
    assert_eq!(
        selection.constants,
        [
            (
                "fixed".into(),
                Some(model_workbench_core::Value::Bool(true))
            ),
            ("choice".into(), None),
        ]
    );
    assert!(selection.variables.is_empty());
    assert!(selection.actions.is_empty());
}

#[test]
fn structural_predicate_still_rejects_behavior_reads_through_helpers() {
    use super::elaborate;

    let source = "
        model Phases {
            var flag: Bool
            fn readFlag(): Bool = flag
            predicate Wanted = readFlag()
            scenario Fixed {}
            find instance Wanted in Fixed
        }
    ";
    let root = structural_tree(source);
    let Err(error) = elaborate(root.root(), "Fixed", "Wanted") else {
        panic!("behavior read accepted in structural query");
    };
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.message.contains("static expression"));
    assert_eq!(&source[error.span.unwrap()], "flag");
}

#[test]
fn anonymous_scope_limits_are_cumulative_and_zero_is_a_valid_scope() {
    use super::elaborate;

    let source = "
        model Generated {
            sig A
            sig B
            enum Status { Ready }
            predicate Wanted = true
            scenario Fixed { scope A = exactly 2048 scope B = exactly 2049 }
            find instance Wanted in Fixed
        }
    ";
    let root = structural_tree(source);
    let Err(error) = elaborate(root.root(), "Fixed", "Wanted") else {
        panic!("aggregate oversized scope accepted");
    };
    assert_eq!(error.kind, DiagnosticKind::Cutoff);
    assert!(error.message.contains("4096"));
    assert_eq!(&source[error.span.unwrap()], "scope B = exactly 2049");

    let boundary = structural_tree(&source.replace("2049", "2048"));
    let boundary = elaborate(boundary.root(), "Fixed", "Wanted").unwrap();
    assert_eq!(boundary.atoms["A"].len(), 2048);
    assert_eq!(boundary.atoms["B"].last().unwrap(), "@B#2047");

    let root = structural_tree(
        "
        model Empty {
            sig Key
            const table: TotalMap<Key, Bool>
            predicate Wanted = true
            scenario Fixed { scope Key = exactly 0 bind table = {} }
            find instance Wanted in Fixed
        }
    ",
    );
    let selection = elaborate(root.root(), "Fixed", "Wanted").unwrap();
    assert!(selection.atoms["Key"].is_empty());
    assert_eq!(
        selection.constants[0].1,
        Some(model_workbench_core::Value::Map(Default::default()))
    );
}

#[test]
fn temporal_binders_and_fairness_arguments_preserve_declaration_order() {
    use super::{SelectedQuery, elaborate};
    use model_workbench_core::{Expr, FairnessKind, Read, Sort};

    let root = structural_tree(
        "
        model Temporal {
            sig Client
            enum Mode { Idle, Busy }
            var flag: Bool
            init { not flag }
            action flip(c: Client, m: Mode) when true { flag := not flag }
            temporal Progress = all c in Client: all m in Mode:
                always((flag and c == c) implies eventually(m == Busy))
            scenario Fixed {
                scope Client = {alice, bob}
                assume all m in Mode: all c in Client: strong_fair(flip(c, m))
            }
            check Progress in Fixed
        }
    ",
    );
    let selection = elaborate(root.root(), "Fixed", "Progress").unwrap();
    let SelectedQuery::Temporal {
        query,
        response_binders,
        ..
    } = selection.plan
    else {
        panic!("temporal selection was not lowered");
    };
    assert_eq!(response_binders, ["c", "m"]);
    let [response] = query.responses.as_slice() else {
        panic!("one source response expected")
    };
    let sort_name = |sort: &Sort| match sort {
        Sort::Atom { name, .. } => name.to_string(),
        _ => panic!("outer domain is not nominal"),
    };
    assert_eq!(
        response.binders.iter().map(sort_name).collect::<Vec<_>>(),
        ["Client", "Mode"]
    );
    let [fairness] = query.fairness.as_slice() else {
        panic!("one source assumption expected")
    };
    assert!(matches!(fairness.kind, FairnessKind::Strong));
    assert_eq!(fairness.action, 0);
    assert_eq!(
        fairness.binders.iter().map(sort_name).collect::<Vec<_>>(),
        ["Mode", "Client"]
    );
    assert!(matches!(
        fairness.arguments.as_slice(),
        [Expr::Read(Read::Binding(1)), Expr::Read(Read::Binding(0)),]
    ));
}

#[test]
fn fairness_arguments_cannot_read_state_but_ordinary_checks_ignore_assumptions() {
    use super::{SelectedQuery, elaborate};

    let source = "
        model Effects {
            var flag: Bool
            fn current(): Bool = flag
            init { not flag }
            action write(value: Bool) when true { flag := value }
            invariant Safe = true
            temporal Progress = always(true implies eventually(flag))
            scenario Fixed { assume weak_fair(write(current())) }
            check Safe in Fixed
            check Progress in Fixed
        }
    ";
    let root = structural_tree(source);
    assert!(matches!(
        elaborate(root.root(), "Fixed", "Safe").unwrap().plan,
        SelectedQuery::Behavior { .. }
    ));
    let Err(error) = elaborate(root.root(), "Fixed", "Progress") else {
        panic!("stateful fairness argument accepted");
    };
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.message.contains("static expression"));
    assert_eq!(&source[error.span.unwrap()], "flag");
}

#[test]
fn temporal_outer_binders_require_distinct_names_and_nominal_domains() {
    use super::elaborate;

    let source = "
        model Binders {
            sig Client
            init { true }
            temporal Progress = all c in Client: all c in Client: always(true implies eventually(true))
            scenario Fixed { scope Client = exactly 0 }
            check Progress in Fixed
        }
    ";
    let Err(error) = elaborate(structural_tree(source).root(), "Fixed", "Progress") else {
        panic!("duplicate temporal binder accepted");
    };
    assert_eq!(error.kind, DiagnosticKind::Input);
    assert!(error.message.contains("duplicate outer binder c"));

    let changed = source.replace("all c in Client: all c in Client:", "all c in Bool:");
    let Err(error) = elaborate(structural_tree(&changed).root(), "Fixed", "Progress") else {
        panic!("non-nominal temporal domain accepted");
    };
    assert_eq!(error.kind, DiagnosticKind::Unsupported);
    assert_eq!(&changed[error.span.unwrap()], "Bool");
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(48))]

    #[test]
    fn syntax_arena_keeps_lexemes_in_order_with_generated_trivia(
        long_names in proptest::collection::vec(1..12usize, 1..16),
        comment_before in proptest::collection::vec(proptest::bool::ANY, 15),
    ) {
        use std::fmt::Write as _;
        use model_workbench_syntax::SyntaxNode;

        let mut source = String::from(" // lead λ\nmodel M { enum E {");
        let mut expected = vec!["model".to_owned(), "M".into(), "enum".into(), "E".into()];
        for (index, length) in long_names.into_iter().enumerate() {
            if index > 0 {
                source.push(',');
            }
            if comment_before[index] {
                source.push_str(" // member 🧪\n");
            }
            let label = format!("name{index}{}", "x".repeat(length));
            write!(source, " {label}").unwrap();
            expected.push(label);
        }
        source.push_str(" } } // tail π");
        let tree = structural_tree(&source);
        let root = tree.root();
        let span_start = source.find("model").unwrap();
        let span_end = source.rfind('}').unwrap() + 1;
        proptest::prop_assert_eq!(root.span(), Some(span_start..span_end));

        let mut stack = vec![root];
        let mut seen = Vec::new();
        while let Some(node) = stack.pop() {
            match node.syntax() {
                SyntaxNode::Production { children, .. } => stack.extend(children.iter().rev()),
                SyntaxNode::Token { text, .. } => {
                    proptest::prop_assert_eq!(source.get(node.span().unwrap()), Some(text));
                    seen.push(text);
                }
            }
        }
        proptest::prop_assert_eq!(seen, expected.iter().map(String::as_str).collect::<Vec<_>>());
    }
}
