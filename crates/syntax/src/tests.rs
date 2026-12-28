use earley_parsing_core::parser::resumable::{Phase, ResourceKind};

use super::*;

const LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");
const PACKAGES: &str = include_str!("../../../examples/pip/packages.model");
const ROLLBACK: &str = include_str!("../../../examples/rollback/rollback.model");

#[derive(Debug, Eq, PartialEq)]
enum Shape<'a> {
    Production(&'static str, usize, usize),
    Token(&'static str, &'a str),
}

fn shape(tree: &SyntaxTree) -> Vec<Shape<'_>> {
    let mut stack = vec![tree.root()];
    let mut result = Vec::new();
    while let Some(node) = stack.pop() {
        match node.syntax() {
            SyntaxNode::Token { kind, text } => result.push(Shape::Token(kind, text)),
            SyntaxNode::Production {
                name,
                rule,
                children,
            } => {
                result.push(Shape::Production(name, rule, children.len()));
                stack.extend(children.iter().rev());
            }
        }
    }
    result
}

fn check_source_spans(tree: &SyntaxTree, source: &str) {
    let mut stack = vec![tree.root()];
    while let Some(node) = stack.pop() {
        match node.syntax() {
            SyntaxNode::Token { text, .. } => {
                assert_eq!(source.get(node.span().unwrap()), Some(text));
            }
            SyntaxNode::Production { children, .. } => {
                if let Some(span) = node.span() {
                    let text = source.get(span).expect("production span is valid UTF-8");
                    assert_eq!(text, text.trim());
                }
                for child in children.iter() {
                    if let Some(span) = child.span() {
                        let parent = node.span().expect("a child span needs a parent span");
                        assert!(parent.start <= span.start && span.end <= parent.end);
                    }
                    stack.push(child);
                }
            }
        }
    }
}

fn first_rule<'a>(node: Node<'a>, target: &str) -> Option<Node<'a>> {
    if let SyntaxNode::Production { name, children, .. } = node.syntax() {
        if name == target {
            return Some(node);
        }
        return children.iter().find_map(|child| first_rule(child, target));
    }
    None
}

fn children(node: Node<'_>) -> Children<'_> {
    let SyntaxNode::Production { children, .. } = node.syntax() else {
        panic!("expected a production")
    };
    children
}

fn is_rule(node: Node<'_>, target: &str) -> bool {
    matches!(node.syntax(), SyntaxNode::Production { name, .. } if name == target)
}

#[test]
fn fixtures_and_trivia_have_equivalent_trees_and_accurate_spans() {
    for (name, source) in [
        ("lock", LOCK),
        ("packages", PACKAGES),
        ("rollback", ROLLBACK),
    ] {
        let reference =
            parse_fixture(source).unwrap_or_else(|error| panic!("{name} sync: {error:?}"));
        let mutated = format!(
            "  // λ leading trivia\n{}  // π trailing trivia\n",
            source.replacen('{', "{ // 🧪 internal trivia\n", 1)
        );
        for text in [source, &mutated] {
            let sync = parse_fixture(text).unwrap_or_else(|error| panic!("{name} sync: {error:?}"));
            let bounded =
                parse_bounded(text).unwrap_or_else(|error| panic!("{name} bounded: {error:?}"));
            assert_eq!(sync, bounded.tree, "{name}");
            check_source_spans(&bounded.tree, text);
            assert_eq!(shape(&bounded.tree), shape(&reference));
            println!("{name} ({} bytes): {:?}", text.len(), bounded.work);
        }
    }
}

#[test]
fn the_lock_acquire_action_is_relational_and_preserves_prime_span() {
    let tree = parse_bounded(LOCK).unwrap().tree;
    fn seek(node: Node<'_>, rule: &str, span: Range<usize>) -> bool {
        is_rule(node, rule) && node.span() == Some(span.clone())
            || matches!(node.syntax(), SyntaxNode::Production { children, .. }
                if children.iter().any(|child| seek(child, rule, span.clone())))
    }
    assert_eq!(&LOCK[516..532], "action acquire(c");
    assert_eq!(&LOCK[595..601], "phase'");
    assert!(seek(tree.root(), "declaration", 516..632));
    assert!(seek(tree.root(), "atom", 595..601));
    let first_action = LOCK.find("action request").unwrap();
    let end = first_action + LOCK[first_action..].find('}').unwrap() + 1;
    assert!(seek(tree.root(), "declaration", first_action..end));
}

#[test]
fn implication_groups_outside_or_and_and_unary_not() {
    let tree = parse_fixture("model M { predicate P = x or y and not z implies w }").unwrap();
    let implication = children(first_rule(tree.root(), "implies").unwrap());
    assert_eq!(implication.len(), 3);
    let or = children(implication.at(0));
    assert_eq!(or.len(), 3);
    assert!(is_rule(or.at(2), "conjunction"));
    let and = children(or.at(2));
    assert_eq!(and.len(), 3);
    assert_eq!(children(first_rule(and.at(2), "prefix").unwrap()).len(), 2);
}

#[test]
fn lexical_and_syntax_failures_point_at_true_source_spans() {
    let unknown = "model M { § }";
    assert_eq!(
        parse_fixture(unknown),
        Err(Diagnostic::Lexical { span: 10..12 })
    );
    assert_eq!(
        parse_bounded(unknown),
        Err(Diagnostic::Lexical { span: 10..12 })
    );
    let incomplete = "  // λ\nmodel M { sig Thing  ";
    assert!(
        matches!(parse_fixture(incomplete), Err(Diagnostic::Syntax { span, expected })
        if span == eof(incomplete) && expected.contains(&"}"))
    );
    assert_eq!(
        parse_bounded(incomplete),
        Err(Diagnostic::Syntax {
            span: eof(incomplete),
            expected: vec![],
        })
    );

    let trailing = "model M {} // λ\n stray ";
    let start = trailing.find("stray").unwrap();
    assert!(
        matches!(parse_fixture(trailing), Err(Diagnostic::Syntax { span, .. })
        if span == (start..start + "stray".len()))
    );
    assert_eq!(
        parse_bounded(trailing),
        Err(Diagnostic::Syntax {
            span: start..start + "stray".len(),
            expected: vec![],
        })
    );
}

#[test]
fn oversized_input_is_rejected_before_lexing() {
    let limit = SOURCE_BYTE_LIMIT;
    let source = format!("§{}", " ".repeat(limit - 1));
    assert!(matches!(parse_bounded(&source),
        Err(Diagnostic::Cutoff(error)) if error.phase == Phase::Recognition
        && error.resource == ResourceKind::SourceBytes && error.limit == limit
        && error.consumed == 0 && error.requested == limit + 1));
}

#[test]
fn ambiguity_cycles_and_recognition_cutoff_have_distinct_diagnostics() {
    let ambiguous = Syntax::from_rules("start -> left\nstart -> right\nleft -> id\nright -> id");
    assert_eq!(parse_sync(&ambiguous, "a"), Err(Diagnostic::Ambiguous));
    assert_eq!(
        bounded::parse(&ambiguous, "a", None),
        Err(Diagnostic::Ambiguous)
    );

    let cyclic = Syntax::from_rules("start -> start empty\nstart -> id\nempty ->");
    assert_eq!(
        bounded::parse(&cyclic, "a", None),
        Err(Diagnostic::CyclicGrammar("start"))
    );

    let nested = format!(
        "model M {{ predicate P = {}x{} }}",
        "(".repeat(150),
        ")".repeat(150)
    );
    assert!(matches!(bounded::parse(syntax(), &nested, Some(1)),
        Err(Diagnostic::Cutoff(error)) if error.phase == Phase::Recognition
        && error.resource == ResourceKind::Transitions && error.limit == 1));
}

#[test]
fn production_index_matches_every_original_untrimmed_alternative() {
    let expected: Vec<_> = GRAMMAR
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    assert!(!expected.is_empty());
    for (rule, line) in expected.iter().enumerate() {
        let actual = production(rule).unwrap();
        assert_eq!(actual, *line);
    }
    for rule in [expected.len(), expected.len() + 1, usize::MAX] {
        assert_eq!(production(rule), None);
    }
    std::thread::scope(|scope| {
        for _ in 0..8 {
            let expected = &expected;
            scope.spawn(move || {
                for (rule, line) in expected.iter().enumerate() {
                    assert_eq!(production(rule), Some(*line));
                }
                assert_eq!(production(usize::MAX), None);
            });
        }
    });
}

/// The dense fixture just under the shipped limit must fit the parser caps.
/// Each generated function packs about 60 tokens into 110 bytes.
#[test]
fn a_dense_model_at_the_source_limit_parses() {
    let head = "model T {\n  enum E { a, b, c }\n  var x: E\n  var s: Set<E>\n  init { x == a and s == {} }\n";
    let tail = "  invariant I = true\n  scenario S { }\n  check I in S\n}\n";
    let mut source = head.to_owned();
    for i in 0.. {
        let line = format!(
            "  fn f{i}(e: E): Bool = (e in s or x == e) and (x != b or not (e in s)) \
             and put({{a: a, b: b, c: c}}, e, x)[a] == a\n"
        );
        if source.len() + line.len() + tail.len() > SOURCE_BYTE_LIMIT {
            break;
        }
        source.push_str(&line);
    }
    source.push_str(tail);
    assert!(
        source.len() > SOURCE_BYTE_LIMIT - 120,
        "{} bytes",
        source.len()
    );
    let parsed = parse_bounded(&source);
    assert!(parsed.is_ok(), "{} bytes: {parsed:?}", source.len());
}

#[test]
fn bounded_parser_enforces_source_limit_in_utf8_bytes() {
    let mut source = format!("{LOCK}\n// ");
    let padding = SOURCE_BYTE_LIMIT - 1 - source.len();
    source.push_str(&"λ".repeat(padding / 2));
    if !padding.is_multiple_of(2) {
        source.push(' ');
    }
    let spans = |tree: &SyntaxTree| {
        let mut pending = vec![tree.root()];
        let mut ordered = Vec::new();
        while let Some(node) = pending.pop() {
            ordered.push(node.span());
            pending.extend(node.children().iter().rev());
        }
        ordered
    };
    let original = parse_bounded(LOCK).unwrap();
    let expected_spans = spans(&original.tree);
    for size in [SOURCE_BYTE_LIMIT - 1, SOURCE_BYTE_LIMIT] {
        assert_eq!(source.len(), size);
        let parsed = parse_bounded(&source).unwrap();
        assert_eq!(shape(&parsed.tree), shape(&original.tree));
        assert_eq!(spans(&parsed.tree), expected_spans);
        source.push(' ');
    }

    let Diagnostic::Cutoff(cutoff) = parse_bounded(&source).unwrap_err() else {
        panic!("source above the limit must produce a parser resource cutoff");
    };
    assert_eq!(cutoff.phase, Phase::Recognition);
    assert_eq!(cutoff.resource, ResourceKind::SourceBytes);
    assert_eq!(cutoff.limit, SOURCE_BYTE_LIMIT);
    assert_eq!(cutoff.consumed, 0);
    assert_eq!(cutoff.requested, SOURCE_BYTE_LIMIT + 1);
}

#[test]
fn repeated_bounded_parses_reuse_preparation_and_preserve_the_tree() {
    let syntax = Syntax::from_rules(GRAMMAR);
    let cold = bounded::parse(&syntax, LOCK, None).unwrap();
    let warm = bounded::parse(&syntax, LOCK, None).unwrap();
    assert!(cold.work.preparation > 0);
    assert_eq!(warm.work.preparation, 0);
    assert_eq!(warm.work.recognition, cold.work.recognition);
    assert_eq!(warm.work.traversal, cold.work.traversal);
    assert_eq!(warm.tree, cold.tree);
}
