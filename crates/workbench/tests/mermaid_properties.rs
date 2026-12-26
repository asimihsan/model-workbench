//! Laws of the Mermaid witness renderer, over generated witnesses and styles.
//!
//! The golden diagrams in `mermaid.rs` pin a few real witnesses. These properties cover
//! the shapes those cannot: names that are Mermaid syntax, stutters, lassos that start
//! or trigger anywhere, and styles that name actions, variables and atoms the witness
//! may not use. Each generated diagram must parse under [`parse`], a checker for the
//! subset of Mermaid the renderer emits, and say each step once in order.
//!
//! `renders_with_mermaid_cli` feeds a sample to mermaid-cli itself. It is ignored by
//! default because it needs `mmdc`; run it with
//! `MMDC=$(command -v mmdc) cargo test -p model-workbench --test mermaid_properties -- --ignored`.

use std::collections::BTreeMap;

use model_workbench::{
    ActionLane, ActionStyle, Atom, Binding, DiagramDetail, DiagramStyle, ENVIRONMENT_PARTICIPANT,
    Instance, Lasso, MermaidOptions, STUTTER_ACTION, SelectionInfo, Step, Value, Witness,
    WitnessDiagramInput, WitnessEnding, witness_mermaid,
};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

/// Everything a diagram is drawn from, owned so a strategy can produce it.
#[derive(Clone, Debug)]
struct Case {
    selection: SelectionInfo,
    instance: Option<Instance>,
    ending: WitnessEnding,
    witness: Witness,
    lasso: Option<Lasso>,
    options: MermaidOptions,
}

impl Case {
    fn draw(&self) -> String {
        witness_mermaid(
            WitnessDiagramInput {
                selection: &self.selection,
                instance: self.instance.as_ref(),
                ending: self.ending,
                witness: &self.witness,
                lasso: self.lasso.as_ref(),
            },
            &self.options,
        )
        .text
    }
}

const ACTIONS: [&str; 4] = ["send", "deliver", "end", "loop"];
const VARIABLES: [&str; 3] = ["phase", "queue", "note"];

/// Names a reader might choose, biased toward Mermaid's own syntax and characters.
fn name() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => "[A-Za-z][A-Za-z0-9_]{0,6}",
        1 => Just("end".to_owned()),
        1 => Just("loop".to_owned()),
        1 => Just("participant".to_owned()),
        1 => Just("Note over".to_owned()),
        3 => "[A-Za-z][A-Za-z0-9 ;#%<>\"'\\\\:,.{}()|&`\\-\n\r\t]{0,8}",
        1 => Just("%%{init: {}}%%".to_owned()),
        1 => "[A-Za-z]é[µ✓ ]{0,3}",
    ]
}

fn atom() -> impl Strategy<Value = Value> {
    name().prop_map(|name| {
        Value::Atom(Atom {
            sort: "S".into(),
            name,
        })
    })
}

fn value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        any::<bool>().prop_map(Value::Bool),
        (0u32..5).prop_map(Value::Nat),
        atom(),
    ];
    leaf.prop_recursive(2, 6, 3, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..3).prop_map(Value::Set),
            prop::collection::vec(inner.clone(), 0..3).prop_map(Value::Seq),
            prop::collection::vec(inner.clone(), 1..3).prop_map(Value::Record),
            prop::collection::vec((inner.clone(), inner), 0..3).prop_map(Value::Map),
        ]
    })
}

fn state() -> impl Strategy<Value = Vec<Binding>> {
    prop::collection::vec(value(), VARIABLES.len()).prop_map(|values| {
        VARIABLES
            .iter()
            .zip(values)
            .map(|(name, value)| Binding {
                name: (*name).to_owned(),
                value,
            })
            .collect()
    })
}

fn step() -> impl Strategy<Value = Step> {
    let action = prop_oneof![
        4 => prop::sample::select(ACTIONS.to_vec()).prop_map(str::to_owned),
        1 => Just(STUTTER_ACTION.to_owned()),
    ];
    let arguments = prop::collection::vec(value(), 0..3).prop_map(|values| {
        values
            .into_iter()
            .enumerate()
            .map(|(index, value)| Binding {
                name: format!("a{index}"),
                value,
            })
            .collect::<Vec<_>>()
    });
    (action, arguments, state()).prop_map(|(action, arguments, destination)| {
        // A stutter keeps the state and takes no arguments.
        Step {
            arguments: if action == STUTTER_ACTION {
                Vec::new()
            } else {
                arguments
            },
            action,
            destination,
        }
    })
}

fn style() -> impl Strategy<Value = DiagramStyle> {
    let action_style = (
        prop::option::of(name()),
        prop::option::of(name()),
        prop::option::of(prop_oneof![
            name(),
            Just("{a0} then {a1} {nope}".to_owned())
        ]),
    )
        .prop_map(|(from, to, label)| ActionStyle { from, to, label });
    (
        prop::collection::vec(name(), 0..3),
        prop::collection::btree_map(
            prop::sample::select(vec!["send", "deliver", "end", "loop", "unused"]),
            action_style,
            0..4,
        ),
        prop::collection::btree_map(
            prop::sample::select(vec!["phase", "queue", "note", "missing"]),
            name(),
            0..3,
        ),
        prop::collection::btree_map(name(), name(), 0..3),
        prop::option::of(name()),
        prop::option::of(name()),
    )
        .prop_map(
            |(participants, actions, variables, values, scenario, property)| DiagramStyle {
                participants,
                actions: actions
                    .into_iter()
                    .map(|(action, style)| (action.to_owned(), style))
                    .collect(),
                variables: variables
                    .into_iter()
                    .map(|(name, words)| (name.to_owned(), words))
                    .collect(),
                values,
                scenarios: scenario
                    .map(|words| BTreeMap::from([("S".to_owned(), words)]))
                    .unwrap_or_default(),
                properties: property
                    .map(|words| BTreeMap::from([("P".to_owned(), words)]))
                    .unwrap_or_default(),
            },
        )
}

fn options() -> impl Strategy<Value = MermaidOptions> {
    let lane =
        (prop::sample::select(ACTIONS.to_vec()), name(), name()).prop_map(|(action, from, to)| {
            ActionLane {
                action: action.to_owned(),
                from,
                to,
            }
        });
    (
        prop::collection::vec(lane, 0..3),
        style(),
        prop::option::of(name()),
        prop_oneof![Just(DiagramDetail::Explained), Just(DiagramDetail::Full)],
    )
        .prop_map(|(lanes, style, caption, detail)| {
            // The renderer takes at most one lane per action.
            let mut seen = Vec::new();
            let lanes = lanes
                .into_iter()
                .filter(|lane| {
                    let fresh = !seen.contains(&lane.action);
                    seen.push(lane.action.clone());
                    fresh
                })
                .collect();
            MermaidOptions {
                lanes,
                style,
                caption,
                detail,
            }
        })
}

fn case() -> impl Strategy<Value = Case> {
    (
        state(),
        prop::collection::vec(step(), 0..7),
        prop_oneof![
            Just(WitnessEnding::Violates),
            Just(WitnessEnding::Reaches),
            Just(WitnessEnding::Replayed),
        ],
        any::<bool>(),
        (any::<prop::sample::Index>(), any::<prop::sample::Index>()),
        prop::collection::vec(value(), 0..2),
        prop::option::of(state()),
        name(),
        options(),
    )
        .prop_map(
            |(
                initial,
                steps,
                ending,
                lasso,
                (trigger, start),
                grounding,
                chosen,
                model,
                options,
            )| {
                let bindings = vec![Binding {
                    name: "k".into(),
                    value: Value::Bool(true),
                }];
                // A lasso closes on a state of the path: its loop starts at a step, and
                // its obligation starts at or before the loop. Unlike a checker's lasso,
                // the last state need not equal the loop's first, and a reachability
                // witness may carry one; the renderer reads neither.
                let lasso = (lasso && !steps.is_empty()).then(|| {
                    let loop_start = start.index(steps.len());
                    Lasso {
                        grounding: grounding
                            .into_iter()
                            .enumerate()
                            .map(|(index, value)| Binding {
                                name: format!("g{index}"),
                                value,
                            })
                            .collect(),
                        trigger: trigger.index(loop_start + 1) as u32,
                        loop_start: loop_start as u32,
                    }
                });
                Case {
                    selection: SelectionInfo {
                        model,
                        scenario: "S".into(),
                        property: "P".into(),
                        scope: BTreeMap::new(),
                        bindings: bindings.clone(),
                    },
                    instance: chosen.map(|mut extra| {
                        extra.extend(bindings);
                        Instance {
                            scope: BTreeMap::new(),
                            bindings: extra,
                        }
                    }),
                    ending,
                    witness: Witness { initial, steps },
                    lasso,
                    options,
                }
            },
        )
}

/// One statement of the emitted subset, with the text Mermaid would display.
#[derive(Debug, PartialEq, Eq)]
enum Statement {
    Participant {
        id: usize,
        label: String,
    },
    Message {
        from: usize,
        to: usize,
        text: String,
    },
    Note {
        over: Vec<usize>,
        text: String,
    },
    Loop(String),
    Rect,
    End,
}

/// Parse a diagram in the subset the renderer emits, checking what Mermaid would
/// otherwise misread: text carrying statement syntax, undeclared participants, a
/// title that is not one YAML double-quoted scalar, and unbalanced blocks.
fn parse(diagram: &str) -> Result<Vec<Statement>, String> {
    let mut lines = diagram.lines();
    if lines.next() != Some("---") {
        return Err("missing front matter".into());
    }
    let title = lines.next().ok_or("missing title")?;
    let quoted = title
        .strip_prefix("title: \"")
        .and_then(|rest| rest.strip_suffix('"'))
        .ok_or_else(|| format!("title is not double-quoted: {title:?}"))?;
    let mut escaped = false;
    for ch in quoted.chars() {
        match (escaped, ch) {
            (true, '"' | '\\') => escaped = false,
            (true, other) => return Err(format!("unknown YAML escape \\{other}")),
            (false, '\\') => escaped = true,
            (false, '"') => return Err("unescaped quote in title".into()),
            (false, _) => {}
        }
    }
    if escaped || lines.next() != Some("---") || lines.next() != Some("sequenceDiagram") {
        return Err("malformed header".into());
    }
    let mut statements = Vec::new();
    let mut declared = 0;
    let mut depth = 0usize;
    let participant = |id: &str, declared: usize| -> Result<usize, String> {
        let index = id
            .strip_prefix('p')
            .and_then(|digits| digits.parse::<usize>().ok())
            .ok_or_else(|| format!("bad participant id {id:?}"))?;
        if index < declared {
            Ok(index)
        } else {
            Err(format!("undeclared participant {id}"))
        }
    };
    for line in lines {
        let line = line
            .strip_prefix("    ")
            .ok_or_else(|| format!("statement not indented: {line:?}"))?;
        let statement = if let Some(rest) = line.strip_prefix("participant ") {
            let (id, label) = rest
                .split_once(" as ")
                .ok_or_else(|| format!("participant without alias: {line:?}"))?;
            if id != format!("p{declared}") || depth > 0 {
                return Err(format!("participant out of order: {line:?}"));
            }
            declared += 1;
            Statement::Participant {
                id: declared - 1,
                label: text(label, false)?,
            }
        } else if let Some(rest) = line.strip_prefix("Note over ") {
            let (over, note) = rest
                .split_once(": ")
                .ok_or_else(|| format!("note without text: {line:?}"))?;
            let over = over
                .split(',')
                .map(|id| participant(id, declared))
                .collect::<Result<Vec<_>, _>>()?;
            Statement::Note {
                over,
                text: text(note, true)?,
            }
        } else if let Some(rest) = line.strip_prefix("loop ") {
            depth += 1;
            Statement::Loop(text(rest, false)?)
        } else if line == "rect rgb(255, 228, 228)" {
            depth += 1;
            Statement::Rect
        } else if line == "end" {
            depth = depth.checked_sub(1).ok_or("`end` closes no block")?;
            Statement::End
        } else {
            let (arrow, message) = line
                .split_once(": ")
                .ok_or_else(|| format!("unknown statement {line:?}"))?;
            let (from, to) = arrow
                .split_once("->>")
                .ok_or_else(|| format!("unknown statement {line:?}"))?;
            Statement::Message {
                from: participant(from, declared)?,
                to: participant(to, declared)?,
                text: text(message, false)?,
            }
        };
        statements.push(statement);
    }
    if depth != 0 {
        return Err("unclosed block".into());
    }
    Ok(statements)
}

/// Decode display text, rejecting the characters Mermaid would read as syntax. Only
/// notes may break lines, and only with the `<br/>` the renderer inserts.
fn text(raw: &str, breaks: bool) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(ch) = rest.chars().next() {
        if breaks && let Some(after) = rest.strip_prefix("<br/>") {
            out.push('\n');
            rest = after;
            continue;
        }
        let entity = [
            ("#35;", '#'),
            ("#37;", '%'),
            ("#59;", ';'),
            ("#lt;", '<'),
            ("#gt;", '>'),
        ]
        .into_iter()
        .find(|(code, _)| rest.starts_with(code));
        if let Some((code, decoded)) = entity {
            out.push(decoded);
            rest = &rest[code.len()..];
            continue;
        }
        if matches!(ch, '#' | '%' | ';' | '<' | '>' | '\n' | '\r') {
            return Err(format!("raw {ch:?} in text {raw:?}"));
        }
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    Ok(out)
}

/// The step number each message or stutter note opens with, in diagram order.
fn step_numbers(statements: &[Statement]) -> Vec<usize> {
    statements
        .iter()
        .filter_map(|statement| match statement {
            Statement::Message { text, .. } => Some(text.as_str()),
            Statement::Note { text, .. } => text
                .split_once(". ")
                .filter(|(number, rest)| {
                    *rest == "nothing happens" && number.bytes().all(|b| b.is_ascii_digit())
                })
                .map(|_| text.as_str()),
            _ => None,
        })
        .map(|text| {
            let (number, _) = text.split_once(". ").expect("numbered step");
            number.parse().expect("step number")
        })
        .collect()
}

/// Notes over every participant that start with `prefix`. Notes over everyone carry
/// only the renderer's own words at their start; a style's words for a variable start
/// a note over one receiver instead.
fn notes_over_everyone(statements: &[Statement], prefixes: &[&str]) -> Vec<usize> {
    let participants = statements
        .iter()
        .filter(|s| matches!(s, Statement::Participant { .. }))
        .count();
    let everyone = if participants > 1 {
        vec![0, participants - 1]
    } else {
        vec![0]
    };
    statements
        .iter()
        .enumerate()
        .filter(|(_, statement)| {
            matches!(statement, Statement::Note { over, text }
                if *over == everyone && prefixes.iter().any(|prefix| text.starts_with(prefix)))
        })
        .map(|(index, _)| index)
        .collect()
}

const VERDICTS: [&str; 3] = [
    "BREAKS HERE\n",
    "violated. ",
    "never satisfied, the loop runs forever. ",
];

/// The index of the `End` that closes the block opened at `open`.
fn closing(statements: &[Statement], open: usize) -> usize {
    let mut depth = 0usize;
    for (index, statement) in statements.iter().enumerate().skip(open) {
        match statement {
            Statement::Loop(_) | Statement::Rect => depth += 1,
            Statement::End => {
                depth -= 1;
                if depth == 0 {
                    return index;
                }
            }
            _ => {}
        }
    }
    unreachable!("parse balances blocks")
}

/// Every name a participant may be drawn as, with line breaks as the renderer folds them.
fn candidate_participants(case: &Case) -> Vec<String> {
    let style = &case.options.style;
    let mut names = vec![
        ENVIRONMENT_PARTICIPANT.to_owned(),
        case.selection.model.clone(),
    ];
    names.extend(style.participants.iter().cloned());
    for lane in &case.options.lanes {
        names.extend([lane.from.clone(), lane.to.clone()]);
    }
    for action in style.actions.values() {
        names.extend(action.from.iter().chain(action.to.iter()).cloned());
    }
    names.into_iter().map(|name| fold(&name)).collect()
}

fn fold(text: &str) -> String {
    text.replace(['\n', '\r'], " ")
}

fn parsed(case: &Case) -> Result<Vec<Statement>, TestCaseError> {
    let diagram = case.draw();
    parse(&diagram).map_err(|error| TestCaseError::fail(format!("{error}\n{diagram}")))
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("proptest-regressions"))),
        ..ProptestConfig::default()
    })]

    /// Same-process determinism: the renderer keeps no state between calls and draws
    /// nothing from hash order.
    #[test]
    fn rendering_is_deterministic(case in case()) {
        let first = case.draw();
        prop_assert_eq!(&first, &case.clone().draw());
    }

    #[test]
    fn every_diagram_parses(case in case()) {
        parsed(&case)?;
    }

    #[test]
    fn every_step_appears_once_in_order(case in case()) {
        let statements = parsed(&case)?;
        let expected: Vec<usize> = (1..=case.witness.steps.len()).collect();
        prop_assert_eq!(step_numbers(&statements), expected);
    }

    /// Escaping loses nothing: decoded text is what the renderer was asked to show.
    #[test]
    fn text_decodes_to_its_input(case in case()) {
        let statements = parsed(&case)?;
        let candidates = candidate_participants(&case);
        for statement in &statements {
            if let Statement::Participant { label, .. } = statement {
                prop_assert!(candidates.contains(label), "{:?} not in {:?}", label, candidates);
            }
        }
        if case.options.detail == DiagramDetail::Full {
            let messages: Vec<&String> = statements
                .iter()
                .filter_map(|s| match s {
                    Statement::Message { text, .. } => Some(text),
                    _ => None,
                })
                .collect();
            let expected: Vec<String> = case
                .witness
                .steps
                .iter()
                .enumerate()
                .filter(|(_, step)| step.action != STUTTER_ACTION)
                .map(|(index, step)| {
                    let arguments = step
                        .arguments
                        .iter()
                        .map(|binding| format!("{}={}", binding.name, binding.value))
                        .collect::<Vec<_>>()
                        .join(", ");
                    fold(&format!("{}. {}({arguments})", index + 1, step.action))
                })
                .collect();
            prop_assert_eq!(messages, expected.iter().collect::<Vec<_>>());
        }
    }

    #[test]
    fn the_verdict_is_stated_once_and_a_finite_counterexample_shades_its_last_step(
        case in case()
    ) {
        let statements = parsed(&case)?;
        for statement in &statements {
            if let Statement::Note { text, .. } = statement {
                prop_assert!(text.lines().all(|line| line.chars().count() <= 50));
            }
        }
        let marks = notes_over_everyone(&statements, &VERDICTS);
        let rects: Vec<usize> = statements
            .iter()
            .enumerate()
            .filter(|(_, s)| **s == Statement::Rect)
            .map(|(index, _)| index)
            .collect();
        let closing_note = match case.ending {
            WitnessEnding::Violates => None,
            WitnessEnding::Reaches => Some("reached P"),
            WitnessEnding::Replayed => Some("replayed P"),
        };
        match closing_note {
            None => {
                prop_assert_eq!(marks.len(), 1);
                let shaded = case.lasso.is_none() && !case.witness.steps.is_empty();
                prop_assert_eq!(rects.len(), usize::from(shaded));
                if shaded {
                    // The shading holds the last step and the mark, and nothing after.
                    let end = closing(&statements, rects[0]);
                    prop_assert_eq!(
                        step_numbers(&statements[rects[0]..]),
                        vec![case.witness.steps.len()]
                    );
                    prop_assert!(rects[0] < marks[0] && marks[0] < end);
                    prop_assert_eq!(end, statements.len() - 1);
                }
            }
            Some(prefix) => {
                prop_assert!(marks.is_empty());
                prop_assert!(rects.is_empty());
                prop_assert_eq!(notes_over_everyone(&statements, &[prefix]).len(), 1);
            }
        }
    }

    #[test]
    fn a_lasso_loops_its_tail_and_names_where_its_obligation_starts(case in case()) {
        let statements = parsed(&case)?;
        let loops: Vec<usize> = statements
            .iter()
            .enumerate()
            .filter(|(_, s)| matches!(s, Statement::Loop(_)))
            .map(|(index, _)| index)
            .collect();
        let owed = notes_over_everyone(&statements, &["from here, P"]);
        match &case.lasso {
            Some(lasso) => {
                prop_assert_eq!(loops.len(), 1);
                let end = closing(&statements, loops[0]);
                let looped: Vec<usize> =
                    (lasso.loop_start as usize + 1..=case.witness.steps.len()).collect();
                prop_assert_eq!(step_numbers(&statements[loops[0]..end]), looped);
                prop_assert_eq!(owed.len(), 1);
                let next = step_numbers(&statements[owed[0]..]).first().copied();
                prop_assert_eq!(next, Some(lasso.trigger as usize + 1));
            }
            None => {
                prop_assert!(loops.is_empty());
                prop_assert!(owed.is_empty());
            }
        }
    }
}

#[test]
#[ignore = "needs mermaid-cli: set MMDC to its path and run with --ignored"]
fn renders_with_mermaid_cli() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

    let mmdc = std::env::var_os("MMDC").expect("MMDC names the mermaid-cli executable");
    let directory = tempfile_dir();
    let mut runner = TestRunner::new_with_rng(
        Config::default(),
        TestRng::from_seed(RngAlgorithm::ChaCha, &[7; 32]),
    );
    let strategy = case();
    let samples: usize = std::env::var("MMDC_SAMPLES")
        .ok()
        .and_then(|count| count.parse().ok())
        .unwrap_or(24);
    for sample in 0..samples {
        let diagram = strategy.new_tree(&mut runner).unwrap().current().draw();
        let input = directory.join(format!("case{sample}.mmd"));
        let output = directory.join(format!("case{sample}.svg"));
        std::fs::write(&input, &diagram).unwrap();
        let status = std::process::Command::new(&mmdc)
            .arg("--quiet")
            .arg("-i")
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .status()
            .expect("mmdc runs");
        assert!(status.success(), "mmdc rejected:\n{diagram}");
    }
    std::fs::remove_dir_all(&directory).unwrap();
}

fn tempfile_dir() -> std::path::PathBuf {
    let directory = std::env::temp_dir().join(format!("mermaid-properties-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    directory
}
