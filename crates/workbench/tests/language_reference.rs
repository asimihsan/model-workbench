use std::collections::{BTreeSet, VecDeque};

use model_workbench::{Judgement, Outcome, Value, check, describe, encode_trace, prepare, replay};
use model_workbench_syntax::production;

const GUIDE: &str = include_str!("../../../site/docs/model-language.md");

fn example(name: &str) -> &str {
    let header = format!("model {name} {{");
    GUIDE
        .split("```text\n")
        .skip(1)
        .filter_map(|block| block.split_once("\n```").map(|(source, _)| source))
        .find(|source| source.starts_with(header.as_str()))
        .unwrap_or_else(|| panic!("missing {name} fenced model"))
}

fn table<'a>(guide: &'a str, heading: &str) -> Vec<&'a str> {
    guide
        .split_once(heading)
        .expect("language guide table heading")
        .1
        .split("\n##")
        .next()
        .unwrap()
        .lines()
        .filter_map(|line| {
            line.strip_prefix("| `")?
                .split_once("` |")
                .map(|(key, _)| key)
        })
        .collect()
}

fn rules() -> impl Iterator<Item = (&'static str, &'static str)> {
    (0..).map_while(production).map(|rule| {
        let (lhs, rhs) = rule.split_once(" ->").unwrap();
        (lhs, rhs.trim())
    })
}

fn terminals(rhs: &str) -> Vec<&str> {
    rhs.split_whitespace()
        .filter_map(|word| word.strip_prefix('"')?.strip_suffix('"'))
        .collect()
}

fn declaration_forms() -> BTreeSet<String> {
    rules()
        .filter_map(|(name, rhs)| {
            let token = terminals(rhs);
            match (name, token.as_slice()) {
                ("declaration", ["find", ..] | ["="]) => None,
                ("declaration", ["action", _, _, form, ..]) => Some(format!("action {form}")),
                ("find_kind", [kind]) => Some(format!("find {kind}")),
                ("property", words) if !words.is_empty() => Some(words.join(" ")),
                ("model" | "declaration" | "directive" | "expectation", [first, ..]) => {
                    Some((*first).to_owned())
                }
                _ => None,
            }
        })
        .collect()
}

fn missing_declarations(guide: &str) -> Vec<String> {
    let declared: BTreeSet<_> = table(guide, "## Declarations").into_iter().collect();
    declaration_forms()
        .into_iter()
        .filter(|name| !declared.contains(name.as_str()))
        .collect()
}

#[test]
fn named_declaration_and_expression_forms_follow_the_grammar() {
    let declarations = table(GUIDE, "## Declarations");
    let grammar = declaration_forms();
    let documented_count = declarations.len();
    assert_eq!(
        declarations
            .into_iter()
            .map(str::to_owned)
            .collect::<BTreeSet<_>>(),
        grammar
    );
    assert_eq!(documented_count, grammar.len());

    let forms = rules()
        .filter_map(|(name, rhs)| match (name, terminals(rhs).as_slice()) {
            ("quantifier", [word]) => Some(*word),
            ("expr", ["if", ..]) => Some("if"),
            ("atom", ["match", ..]) => Some("match"),
            ("atom", ["{", "in", "|", "}"]) => Some("filter"),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(
        table(GUIDE, "### Full expressions")
            .into_iter()
            .collect::<BTreeSet<_>>(),
        forms
    );

    let mut chain = Vec::new();
    let mut level = "implies";
    while level != "atom" {
        assert!(!chain.contains(&level), "precedence cycle at {level}");
        chain.push(level);
        let mut links = rules()
            .filter(move |(name, _)| *name == level)
            .map(|(_, rhs)| rhs)
            .filter(|rhs| rhs.split_whitespace().count() == 1 && !rhs.starts_with('"'));
        level = links.next().expect("missing tighter grammar level");
        assert!(links.next().is_none(), "ambiguous precedence link");
    }
    chain.reverse();
    assert_eq!(table(GUIDE, "## Operator precedence"), chain);
    for (level, examples) in [
        (
            "postfix",
            [("(", "f(x)"), ("[", "tickets[r]"), (".", "left.right")].as_slice(),
        ),
        ("prefix", &[("not", "not p")]),
        ("union", &[("union", "a union b")]),
        (
            "comparison",
            &[
                ("==", "=="),
                ("!=", "!="),
                ("<", "<"),
                ("in", "in"),
                ("is", "is"),
            ],
        ),
        ("conjunction", &[("and", "p and q")]),
        ("disjunction", &[("or", "p or q")]),
        ("implies", &[("implies", "p implies q")]),
    ] {
        let marker = format!("| `{level}` |");
        let row = GUIDE
            .lines()
            .find(|line| line.starts_with(&marker))
            .unwrap();
        let actual: BTreeSet<_> = rules()
            .filter(|(name, _)| {
                *name == level || (level == "comparison" && *name == "comparison_op")
            })
            .flat_map(|(_, rhs)| terminals(rhs).into_iter().take(1))
            .collect();
        assert_eq!(
            actual,
            examples.iter().map(|(spelling, _)| *spelling).collect()
        );
        for (_, example) in examples {
            assert!(row.contains(&format!("`{example}`")), "{row}");
        }
    }
    let removed = GUIDE
        .lines()
        .filter(|line| !line.starts_with("| `action where` |"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(missing_declarations(&removed), ["action where"]);
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Place {
    Unsent,
    Waiting(u8),
    Buffered,
    Handled,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct State {
    items: [Place; 2],
    displayed: Option<usize>,
}

#[derive(Default)]
struct Survey {
    states: u64,
    edges: u64,
    handled: bool,
    both_handled: bool,
    buffered_before_display: bool,
    two_waiting: bool,
    shortest_reversal: Option<usize>,
}

fn explore(first: usize, delivery: bool, reject_stale: bool, cap: usize) -> Survey {
    let initial = State {
        items: [Place::Unsent; 2],
        displayed: None,
    };
    let mut seen = BTreeSet::from([initial]);
    let mut work = VecDeque::from([(initial, 0)]);
    let mut survey = Survey::default();
    while let Some((state, depth)) = work.pop_front() {
        let waiting = state
            .items
            .iter()
            .filter(|item| matches!(item, Place::Waiting(_)))
            .count();
        let occupied = state.items.contains(&Place::Buffered);
        survey.two_waiting |= waiting == 2;
        survey.handled |= state.items.contains(&Place::Handled);
        survey.both_handled |= state.items == [Place::Handled; 2] && state.displayed == Some(1);
        survey.buffered_before_display |= occupied && state.displayed.is_none();
        for item in 0..2 {
            let mut next = state;
            match state.items[item] {
                Place::Unsent
                    if waiting < cap && (item == first || state.items[first] != Place::Unsent) =>
                {
                    next.items[item] = Place::Waiting(u8::from(item != first));
                }
                Place::Waiting(rank)
                    if delivery
                        && !occupied
                        && !state
                            .items
                            .iter()
                            .any(|item| matches!(item, Place::Waiting(older) if *older < rank)) =>
                {
                    next.items[item] = Place::Buffered;
                }
                Place::Buffered => {
                    next.items[item] = Place::Handled;
                    if !reject_stale || state.displayed != Some(1) {
                        next.displayed = Some(item);
                    }
                }
                _ => continue,
            }
            if state.displayed == Some(1) && next.displayed == Some(0) {
                survey.shortest_reversal.get_or_insert(depth + 1);
            }
            survey.edges += 1;
            if seen.insert(next) {
                work.push_back((next, depth + 1));
            }
        }
    }
    survey.states = seen.len() as u64;
    survey
}

#[test]
fn reference_models_meet_all_expectations_and_match_the_delivery_oracle() {
    for model in ["AccessIndex", "NoticeDelivery"] {
        let document = prepare(example(model)).unwrap();
        for query in describe(&document).unwrap().queries {
            let report = check(&document, &query.scenario, &query.property, None).unwrap();
            assert_eq!(
                report.judgement(),
                Some(Judgement::Met),
                "{model} / {query:?}"
            );
        }
    }
    let document = prepare(example("NoticeDelivery")).unwrap();
    let description = describe(&document).unwrap();
    for (scenario, first, delivery, stale, cap) in [
        ("Ordered", 0, true, false, 2),
        ("Reversed", 1, true, false, 2),
        ("Guarded", 1, true, true, 2),
        ("Disabled", 0, false, false, 2),
        ("OneWaiting", 0, true, false, 1),
    ] {
        let survey = explore(first, delivery, stale, cap);
        let conserved = check(&document, scenario, "Conserved", None).unwrap();
        assert_eq!(conserved.outcome, Outcome::Holds);
        assert_eq!(
            (conserved.stats.states, conserved.stats.named_edges),
            (survey.states, survey.edges),
            "{scenario}"
        );
        for (property, expected) in [
            ("Handled", survey.handled),
            ("BothHandled", survey.both_handled),
            ("BufferedBeforeDisplay", survey.buffered_before_display),
            ("TwoWaiting", survey.two_waiting),
        ] {
            if description
                .queries
                .iter()
                .any(|query| query.scenario == scenario && query.property == property)
            {
                assert_eq!(
                    check(&document, scenario, property, None).unwrap().outcome == Outcome::Found,
                    expected
                );
            }
        }
        if scenario == "OneWaiting" {
            continue;
        }
        let monotonic = check(&document, scenario, "NeverShowOlder", None).unwrap();
        let Some(depth) = survey.shortest_reversal else {
            assert_eq!(monotonic.outcome, Outcome::Holds, "{scenario}");
            continue;
        };
        assert_eq!(monotonic.outcome, Outcome::Violation);
        let verified = replay(&document, &encode_trace(&monotonic).unwrap(), None).unwrap();
        assert_eq!(verified.witness.steps.len(), depth);
        let labels = |name| {
            verified
                .witness
                .steps
                .iter()
                .filter_map(|step| {
                    if step.action != name {
                        return None;
                    }
                    match &step.arguments[0].value {
                        Value::Atom(atom) => Some(atom.name.as_str()),
                        other => panic!("expected a notice argument, got {other:?}"),
                    }
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(labels("send"), ["Newer", "Older"]);
        assert_eq!(labels("show"), ["Newer", "Older"]);
    }
}

#[test]
fn documented_queue_boundaries_keep_duplicates_and_diagnose_invalid_operations() {
    let property = |body: &str| {
        format!(
            "model QueueBounds {{
                enum Item {{ A, B, C }}
                const pending: Seq<Item, 3>
                predicate Probe = {body}
                scenario Full {{ bind pending = [A, B, A] }}
                scenario Empty {{ bind pending = [] }}
                find instance Probe in Full
                find instance Probe in Empty
            }}"
        )
    };
    let correct = prepare(&property(
        "length(pending) == 3 and not queueHasRoom(pending)
         and removeFirst(pending, A) == [B, A]
         and not contains(pending, C)",
    ))
    .unwrap();
    assert_eq!(
        check(&correct, "Full", "Probe", None).unwrap().outcome,
        Outcome::InstanceFound
    );
    assert_eq!(
        check(&correct, "Empty", "Probe", None).unwrap().outcome,
        Outcome::InstanceNotFound
    );
    for (scenario, body) in [
        ("Full", "append(pending, B) == pending"),
        ("Empty", "head(pending) == A"),
        ("Full", "removeFirst(pending, C) == pending"),
    ] {
        let document = prepare(&property(body)).unwrap();
        assert_eq!(
            check(&document, scenario, "Probe", None).unwrap_err().kind,
            model_workbench::DiagnosticKind::Evaluation,
            "{scenario} / {body}"
        );
    }
}
