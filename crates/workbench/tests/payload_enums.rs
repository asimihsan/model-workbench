//! Enums with payloads: their flattened domains and spelling, every diagnostic they
//! add, and that elaborating them checks exactly like the same model flattened by hand.

use std::collections::BTreeMap;

use model_workbench::{
    CheckReport, DiagnosticKind, Value, Witness, check, decode_instance, describe, encode_instance,
    prepare,
};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

fn model(body: &str) -> String {
    format!(
        "model M {{
          enum Pos {{ P0, P1, P2 }}
          {body}
        }}"
    )
}

fn error(source: &str) -> (DiagnosticKind, String, String) {
    let document = match prepare(source) {
        Ok(document) => document,
        Err(error) => return (error.kind, error.message, String::new()),
    };
    let error = describe(&document)
        .err()
        .or_else(|| check(&document, "S", "Q", None).err())
        .expect("a diagnostic");
    let located = error
        .span
        .map(|span| source[span].to_owned())
        .unwrap_or_default();
    (error.kind, error.message, located)
}

#[test]
fn a_domain_is_variants_in_order_then_payloads_last_field_fastest() {
    let source = model(
        "enum E { None, Pair(Pos, Bool), Flag(Bool) }
         const e: E
         predicate Q = true
         scenario S {}
         find instance Q in S",
    );
    let report = check(&prepare(&source).unwrap(), "S", "Q", None).unwrap();
    assert_eq!(
        report.selection.scope["E"],
        [
            "None",
            "Pair(P0, false)",
            "Pair(P0, true)",
            "Pair(P1, false)",
            "Pair(P1, true)",
            "Pair(P2, false)",
            "Pair(P2, true)",
            "Flag(false)",
            "Flag(true)",
        ]
    );
}

#[test]
fn nested_payloads_spell_their_inner_values() {
    let source = model(
        "enum Cursor { NoCursor, At(Pos) }
         enum Seen { Never, Saw(Cursor) }
         const s: Seen
         predicate Q = s == Saw(At(P1))
         scenario S { bind s = Saw(At(P1)) }
         find instance Q in S",
    );
    let report = check(&prepare(&source).unwrap(), "S", "Q", None).unwrap();
    assert_eq!(report.outcome, model_workbench::Outcome::InstanceFound);
    assert_eq!(
        report.selection.scope["Seen"],
        [
            "Never",
            "Saw(NoCursor)",
            "Saw(At(P0))",
            "Saw(At(P1))",
            "Saw(At(P2))"
        ]
    );
    assert_eq!(
        report.selection.bindings[0].value.to_string(),
        "Saw(At(P1))"
    );
}

#[test]
fn constructors_tests_and_matches_evaluate() {
    let source = model(
        "enum Cursor { NoCursor, At(Pos) }
         var c: Cursor
         init { c == NoCursor }
         fn posOf(x: Cursor): Pos = match x { NoCursor => P0, At(p) => p }
         action move(p: Pos) when c is NoCursor or posOf(c) != p { c := At(p) }
         action clear() when c is At { c := NoCursor }
         predicate AtTwo = match c { At(p) => p == P2, NoCursor => false }
         invariant NeverTwo = not AtTwo
         scenario S {}
         find reachable AtTwo in S
         check NeverTwo in S",
    );
    let document = prepare(&source).unwrap();
    let found = check(&document, "S", "AtTwo", None).unwrap();
    assert_eq!(found.outcome, model_workbench::Outcome::Found);
    let witness = found.witness.unwrap();
    let last = &witness.steps.last().unwrap().destination[0].value;
    assert_eq!(last.to_string(), "At(P2)");
    assert_eq!(found.stats.states, 4);
}

#[test]
fn an_arm_binder_shadows_and_is_shadowed_by_quantifier_binders() {
    let source = model(
        "enum Cursor { NoCursor, At(Pos) }
         const c: Cursor
         // The arm's p hides the outer p; the inner quantifier's p hides the arm's.
         predicate Q = all p in Pos: match c {
           NoCursor => true,
           At(p) => p == P1 and (any p in Pos: p == P2)
         }
         scenario S { bind c = At(P1) }
         find instance Q in S",
    );
    let report = check(&prepare(&source).unwrap(), "S", "Q", None).unwrap();
    assert_eq!(report.outcome, model_workbench::Outcome::InstanceFound);
}

#[test]
fn a_payload_atom_round_trips_through_a_saved_configuration() {
    let source = model(
        "enum Cursor { NoCursor, At(Pos) }
         const c: Cursor
         predicate Q = c is At
         scenario S {}
         find instance Q in S",
    );
    let document = prepare(&source).unwrap();
    let report = check(&document, "S", "Q", None).unwrap();
    let bytes = encode_instance(&report).unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("\"At(P0)\""));
    assert_eq!(
        decode_instance(&document, &bytes).unwrap(),
        report.instance.unwrap()
    );
}

#[test]
fn diagnostics_name_what_is_wrong() {
    for (body, kind, message, located) in [
        (
            "sig D enum E { A(D) } const e: E predicate Q = true scenario S { scope D = exactly 1 } find instance Q in S",
            DiagnosticKind::Input,
            "payload field D is a signature; its atoms depend on the scenario, so a payload may be Bool or an enum",
            "D",
        ),
        (
            "enum E { A(Nat) } predicate Q = true scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "payload field Nat must be Bool or an enum",
            "Nat",
        ),
        (
            "enum E { A(Set<Pos>) } predicate Q = true scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "a payload field is Bool or an enum, not a generic type",
            "Set<Pos>",
        ),
        (
            "enum E { A, B(E) } predicate Q = true scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "enum E contains itself: E -> E",
            "E",
        ),
        (
            "enum E { A, B(F) } enum F { C(E) } predicate Q = true scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "enum E contains itself: E -> F -> E",
            "E",
        ),
        (
            "enum E { A, A(Pos) } predicate Q = true scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "duplicate variant A",
            "A",
        ),
        (
            "enum E { A, B } const A: Bool predicate Q = true scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "variant A has the name of a constant, variable, function, property or built-in",
            "A",
        ),
        (
            "enum E { A(Pos) } const e: E predicate Q = e == A(P0, P1) scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "variant A expects 1 payload field",
            "A",
        ),
        (
            "enum E { A, B(Pos) } const e: E predicate Q = e == A(P0) scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "variant A carries no payload; write A without arguments",
            "A",
        ),
        (
            "enum E { A, B(Pos) } const e: E predicate Q = match e { A => true } scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "match on E does not cover B",
            "match e { A => true }",
        ),
        (
            "enum E { A, B(Pos) } const e: E predicate Q = match e { A => true, A => false, B(p) => true } scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "variant A is matched twice",
            "A",
        ),
        (
            "enum E { A, B(Pos) } const e: E predicate Q = match e { A => true, B => true } scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "variant B carries 1 payload field, the arm names 0",
            "B",
        ),
        (
            "enum E { A, B(Pos) } const e: E predicate Q = e is C scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "enum E has no variant C",
            "C",
        ),
        (
            "enum E { A(Pos) } enum F { A(Pos) } predicate Q = (A(P0) == A(P0)) scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "constructor A requires a type context",
            "A",
        ),
        (
            "enum E { head(Pos) } predicate Q = true scenario S {} find instance Q in S",
            DiagnosticKind::Input,
            "variant head has the name of a constant, variable, function, property or built-in",
            "head",
        ),
        (
            "enum E { A, B(Pos) } var c: E init { c == A } predicate Q = match c { A => true, B(c) => c' == A } scenario S {} find reachable Q in S",
            DiagnosticKind::Input,
            "match name c hides a constant or state variable",
            "c",
        ),
        (
            "enum E { A(Pos) } const e: E predicate Q = true scenario S { bind e = A(e) } find instance Q in S",
            DiagnosticKind::Input,
            "unknown name e",
            "e",
        ),
    ] {
        let source = model(body);
        let (got_kind, got_message, got_located) = error(&source);
        assert_eq!((got_kind, got_message.as_str()), (kind, message), "{body}");
        assert_eq!(got_located, located, "{body}");
    }
}

#[test]
fn an_enum_past_the_domain_limit_is_rejected() {
    // 2^13 = 8192 values.
    let fields = ["Bool"; 13].join(", ");
    let source = model(&format!(
        "enum Big {{ V({fields}) }} predicate Q = true scenario S {{}} find instance Q in S"
    ));
    let (kind, message, _) = error(&source);
    assert_eq!(kind, DiagnosticKind::Unsupported);
    assert_eq!(message, "enum Big has more than 4096 values");
}

#[test]
fn a_wide_variant_constructs_from_state_without_a_table() {
    // 4,096 payloads: a payload-to-atom map would exceed the core's value-size limit.
    let fields = ["Bool"; 12].join(", ");
    let arguments = ["b"; 12].join(", ");
    let ones = ["true"; 12].join(", ");
    let zeros = ["false"; 12].join(", ");
    let source = model(&format!(
        "enum Wide {{ W({fields}) }}
         var w: Wide
         init {{ w == W({zeros}) }}
         action set(b: Bool) when true {{ w := W({arguments}) }}
         predicate AllOn = w == W({ones})
         scenario S {{}}
         find reachable AllOn in S"
    ));
    let report = check(&prepare(&source).unwrap(), "S", "AllOn", Some(50_000_000)).unwrap();
    assert_eq!(report.outcome, model_workbench::Outcome::Found);
}

#[test]
fn nested_matches_and_computed_scrutinees_evaluate() {
    let source = model(
        "enum Cursor { NoCursor, At(Pos) }
         enum Seen { Never, Saw(Cursor) }
         var s: Seen
         init { s == Never }
         fn bump(c: Cursor): Cursor =
           match c { NoCursor => At(P0), At(p) => At(if p == P0 then P1 else P2) }
         action see() when true {
           s := match s { Never => Saw(NoCursor), Saw(c) => Saw(bump(c)) }
         }
         predicate Deep = match s {
           Never => false,
           Saw(c) => match bump(c) { NoCursor => false, At(p) => p == P2 }
         }
         scenario S {}
         find reachable Deep in S",
    );
    let report = check(&prepare(&source).unwrap(), "S", "Deep", None).unwrap();
    assert_eq!(report.outcome, model_workbench::Outcome::Found);
    let witness = report.witness.unwrap();
    let last = &witness.steps.last().unwrap().destination[0].value;
    assert_eq!(last.to_string(), "Saw(At(P1))");
}

#[test]
fn a_label_shared_by_a_nullary_and_a_payload_variant_resolves_by_arity() {
    let source = model(
        "enum A { X, Y }
         enum B { X(Bool), Z }
         const a: A
         const b: B
         predicate Q = a == X and b == X(true)
         scenario S {}
         find instance Q in S",
    );
    let report = check(&prepare(&source).unwrap(), "S", "Q", None).unwrap();
    assert_eq!(report.outcome, model_workbench::Outcome::InstanceFound);
}

#[test]
fn a_match_takes_its_type_from_any_arm() {
    let source = model(
        "enum Cursor { NoCursor, At(Pos) }
         const c: Cursor
         predicate Q = (match c { NoCursor => {}, At(p) => {p} }) == {P1}
         scenario S { bind c = At(P1) }
         find instance Q in S",
    );
    let report = check(&prepare(&source).unwrap(), "S", "Q", None).unwrap();
    assert_eq!(report.outcome, model_workbench::Outcome::InstanceFound);
}

#[test]
fn match_and_is_are_reserved_words() {
    for source in [
        "model M { const match: Bool scenario S {} }",
        "model M { const is: Bool scenario S {} }",
    ] {
        assert_eq!(prepare(source).unwrap_err().kind, DiagnosticKind::Input);
    }
    prepare("model M { const matching: Bool const island: Bool scenario S {} }").unwrap();
}

// ---- Generated equivalence with the hand-flattened model. ----

#[derive(Clone, Debug)]
enum FieldTy {
    Pos,
    Bool,
    /// `enum In { I0, I1(Bool) }`, a payload enum as a field.
    In,
}

/// A variant's fields, and per payload a Boolean test for the arm that reads it.
#[derive(Clone, Debug)]
struct Shape {
    variants: Vec<Vec<FieldTy>>,
    /// For each variant, which of its payload values make the arm true, by ordinal.
    targets: Vec<Vec<bool>>,
    initial: usize,
    /// A variant whose `is` test is added to the target, if any.
    also: Option<usize>,
}

fn values(fields: &[FieldTy]) -> Vec<Vec<String>> {
    let mut all = vec![Vec::new()];
    for field in fields {
        let options: &[&str] = match field {
            FieldTy::Pos => &["P0", "P1", "P2"],
            FieldTy::Bool => &["false", "true"],
            FieldTy::In => &["I0", "I1(false)", "I1(true)"],
        };
        all = all
            .into_iter()
            .flat_map(|prefix| {
                options.iter().map(move |option| {
                    let mut next = prefix.clone();
                    next.push((*option).to_owned());
                    next
                })
            })
            .collect();
    }
    all
}

fn shape() -> impl Strategy<Value = Shape> {
    let field = prop_oneof![Just(FieldTy::Pos), Just(FieldTy::Bool), Just(FieldTy::In)];
    prop::collection::vec(prop::collection::vec(field, 0..=2), 1..=3)
        .prop_flat_map(|variants| {
            let targets = variants
                .iter()
                .map(|fields| prop::collection::vec(any::<bool>(), values(fields).len()))
                .collect::<Vec<_>>();
            let atoms: usize = variants.iter().map(|fields| values(fields).len()).sum();
            let count = variants.len();
            (
                Just(variants),
                targets,
                0..atoms,
                prop::option::of(0..count),
            )
        })
        .prop_map(|(variants, targets, initial, also)| Shape {
            variants,
            targets,
            initial,
            also,
        })
}

fn type_name(field: &FieldTy) -> &'static str {
    match field {
        FieldTy::Pos => "Pos",
        FieldTy::Bool => "Bool",
        FieldTy::In => "In",
    }
}

/// A field value as the hand-flattened model spells it.
fn flat_value(value: &str) -> String {
    match value {
        "I1(false)" => "I1_false".to_owned(),
        "I1(true)" => "I1_true".to_owned(),
        other => other.to_owned(),
    }
}

/// Both spellings of one atom: the payload enum's and a hand-flattened identifier.
fn spellings(variant: usize, payload: &[String]) -> (String, String) {
    if payload.is_empty() {
        let name = format!("V{variant}");
        return (name.clone(), name);
    }
    (
        format!("V{variant}({})", payload.join(", ")),
        format!(
            "V{variant}_{}",
            payload
                .iter()
                .map(|value| flat_value(value))
                .collect::<Vec<_>>()
                .join("_")
        ),
    )
}

/// The same model twice: once with a payload enum, constructors and `match`, and once
/// flattened by hand into a plain enum, `if` chains and disjunctions.
fn sources(shape: &Shape) -> (String, String, BTreeMap<String, String>) {
    let mut rename = BTreeMap::new();
    let mut atoms = Vec::new();
    for (index, fields) in shape.variants.iter().enumerate() {
        for payload in values(fields) {
            let (sum, flat) = spellings(index, &payload);
            rename.insert(sum.clone(), flat.clone());
            atoms.push((index, payload, sum, flat));
        }
    }
    let declaration = shape
        .variants
        .iter()
        .enumerate()
        .map(|(index, fields)| {
            if fields.is_empty() {
                format!("V{index}")
            } else {
                let types: Vec<_> = fields.iter().map(type_name).collect();
                format!("V{index}({})", types.join(", "))
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let flat_declaration = atoms
        .iter()
        .map(|(_, _, _, flat)| flat.clone())
        .collect::<Vec<_>>()
        .join(", ");
    let (initial_sum, initial_flat) = (&atoms[shape.initial].2, &atoms[shape.initial].3);

    // One action per variant, setting it from the action's parameters.
    let mut sum_actions = String::new();
    let mut flat_actions = String::new();
    for (index, fields) in shape.variants.iter().enumerate() {
        let parameter = |field_index: usize, field: &FieldTy| match field {
            FieldTy::Pos => format!("p{field_index}"),
            FieldTy::Bool => format!("b{field_index}"),
            FieldTy::In => format!("i{field_index}"),
        };
        let parameters = fields
            .iter()
            .enumerate()
            .map(|(i, field)| format!("{}: {}", parameter(i, field), type_name(field)))
            .collect::<Vec<_>>()
            .join(", ");
        let arguments: Vec<String> = fields
            .iter()
            .enumerate()
            .map(|(i, field)| parameter(i, field))
            .collect();
        let constructed = if fields.is_empty() {
            format!("V{index}")
        } else {
            format!("V{index}({})", arguments.join(", "))
        };
        sum_actions.push_str(&format!(
            "action set{index}({parameters}) when true {{ c := {constructed} }}\n"
        ));
        // Flattened: an if chain over the payloads.
        let payloads = values(fields);
        let mut chain = spellings(index, payloads.last().unwrap()).1;
        for payload in payloads.iter().rev().skip(1) {
            let test = arguments
                .iter()
                .zip(payload)
                .map(|(argument, value)| format!("{argument} == {}", flat_value(value)))
                .collect::<Vec<_>>()
                .join(" and ");
            chain = format!(
                "if {test} then {} else {chain}",
                spellings(index, payload).1
            );
        }
        flat_actions.push_str(&format!(
            "action set{index}({parameters}) when true {{ c := {chain} }}\n"
        ));
    }

    // The target reads payloads through match in one model, equality in the other.
    let arms = shape
        .variants
        .iter()
        .enumerate()
        .map(|(index, fields)| {
            let binders: Vec<String> = (0..fields.len()).map(|i| format!("x{i}")).collect();
            let payloads = values(fields);
            let truths: Vec<String> = payloads
                .iter()
                .zip(&shape.targets[index])
                .filter(|(_, hit)| **hit)
                .map(|(payload, _)| {
                    if payload.is_empty() {
                        "true".to_owned()
                    } else {
                        let tests = binders
                            .iter()
                            .zip(payload)
                            .map(|(binder, value)| format!("{binder} == {value}"))
                            .collect::<Vec<_>>()
                            .join(" and ");
                        format!("({tests})")
                    }
                })
                .collect();
            let body = if truths.is_empty() {
                "false".to_owned()
            } else {
                truths.join(" or ")
            };
            if fields.is_empty() {
                format!("V{index} => {body}")
            } else {
                format!("V{index}({}) => {body}", binders.join(", "))
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let flat_target = atoms
        .iter()
        .filter(|(index, payload, _, _)| {
            let position = values(&shape.variants[*index])
                .iter()
                .position(|candidate| candidate == payload)
                .unwrap();
            shape.targets[*index][position]
        })
        .map(|(_, _, _, flat)| format!("c == {flat}"))
        .collect::<Vec<_>>();
    let mut flat_target = if flat_target.is_empty() {
        "false".to_owned()
    } else {
        flat_target.join(" or ")
    };
    let mut sum_target = format!("match c {{ {arms} }}");
    if let Some(variant) = shape.also {
        sum_target = format!("({sum_target}) or c is V{variant}");
        let members: Vec<String> = values(&shape.variants[variant])
            .iter()
            .map(|payload| format!("c == {}", spellings(variant, payload).1))
            .collect();
        flat_target = format!("({flat_target}) or {}", members.join(" or "));
    }
    let common = |inner: &str, declaration: &str, initial: &str, actions: &str, target: &str| {
        model(&format!(
            "enum In {{ {inner} }}
             enum E {{ {declaration} }}
             var c: E
             init {{ c == {initial} }}
             {actions}
             predicate Target = {target}
             invariant Avoids = not Target
             scenario S {{}}
             find reachable Target in S
             check Avoids in S"
        ))
    };
    (
        common(
            "I0, I1(Bool)",
            &declaration,
            initial_sum,
            &sum_actions,
            &sum_target,
        ),
        common(
            "I0, I1_false, I1_true",
            &flat_declaration,
            initial_flat,
            &flat_actions,
            &flat_target,
        ),
        rename,
    )
}

fn renamed(witness: &Witness, rename: &BTreeMap<String, String>) -> String {
    fn value(value: &Value, rename: &BTreeMap<String, String>) -> String {
        let text = value.to_string();
        rename
            .get(&text)
            .cloned()
            .unwrap_or_else(|| flat_value(&text))
    }
    witness
        .steps
        .iter()
        .map(|step| {
            let arguments = step
                .arguments
                .iter()
                .map(|binding| value(&binding.value, rename))
                .collect::<Vec<_>>()
                .join(",");
            let state = step
                .destination
                .iter()
                .map(|binding| value(&binding.value, rename))
                .collect::<Vec<_>>()
                .join(",");
            format!("{}({arguments})->{state}", step.action)
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn run(source: &str, property: &str) -> CheckReport {
    check(&prepare(source).unwrap(), "S", property, None).unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("proptest-regressions"))),
        cases: 64,
        ..ProptestConfig::default()
    })]

    /// Elaborating constructors and `match` reaches the same verdicts, states, edges
    /// and witnesses, up to atom spelling, as the same model flattened by hand.
    #[test]
    fn payload_enums_check_like_their_hand_flattening(shape in shape()) {
        let (sum, flat, rename) = sources(&shape);
        let sum = prepare(&sum).unwrap();
        let flat = prepare(&flat).unwrap();
        for property in ["Target", "Avoids"] {
            let left = check(&sum, "S", property, None).unwrap();
            let right = check(&flat, "S", property, None).unwrap();
            prop_assert_eq!(left.outcome, right.outcome);
            prop_assert_eq!(left.stats.states, right.stats.states);
            prop_assert_eq!(left.stats.named_edges, right.stats.named_edges);
            let left_witness = left.witness.as_ref().map(|w| renamed(w, &rename));
            let right_witness = right.witness.as_ref().map(|w| renamed(w, &rename));
            prop_assert_eq!(left_witness, right_witness);
        }
    }

    /// Every atom's printed spelling is itself a source literal for that atom.
    #[test]
    fn a_printed_value_reads_back_as_the_same_atom(shape in shape(), pick in any::<prop::sample::Index>()) {
        let (sum, _, rename) = sources(&shape);
        let atoms: Vec<&String> = rename.keys().collect();
        let spelled = atoms[pick.index(atoms.len())];
        let source = sum
            .replace("var c: E", "var c: E\n const k: E\n predicate Bound = k == k")
            .replace("scenario S {}", &format!("scenario S {{ bind k = {spelled} }}"))
            .replace("find reachable Target in S", "find instance Bound in S");
        let report = check(&prepare(&source).unwrap(), "S", "Bound", None).unwrap();
        let bound = report.selection.bindings.iter().find(|b| b.name == "k").unwrap();
        prop_assert_eq!(&bound.value.to_string(), spelled);
    }
}

#[test]
fn a_large_payload_domain_uses_set_tests_and_reaches_its_last_value() {
    // 64 labels: choices halve through literal sets of up to 32 atoms.
    let labels: Vec<String> = (0..64).map(|i| format!("L{i}")).collect();
    let source = model(&format!(
        "enum Wide {{ {} }}
         enum Slot {{ Empty, Held(Wide) }}
         var s: Slot
         init {{ s == Empty }}
         action hold(w: Wide) when s is Empty {{ s := Held(w) }}
         predicate Last = match s {{ Empty => false, Held(w) => w == L63 }}
         predicate Early = s is Held and not Last
         invariant Fine = true
         scenario S {{}}
         find reachable Last in S
         find reachable Early in S
         check Fine in S",
        labels.join(", ")
    ));
    let document = prepare(&source).unwrap();
    for property in ["Last", "Early"] {
        let report = check(&document, "S", property, None).unwrap();
        assert_eq!(
            report.outcome,
            model_workbench::Outcome::Found,
            "{property}"
        );
    }
    assert_eq!(
        check(&document, "S", "Fine", None).unwrap().stats.states,
        65
    );
}

#[test]
fn every_built_in_is_reserved_from_variant_names() {
    for builtin in [
        "put",
        "contains",
        "subset",
        "cardinality",
        "exactlyOne",
        "atMostOne",
        "head",
        "length",
        "append",
        "removeFirst",
        "reachable",
        "queueHasRoom",
        "queueCanTake",
        "acyclic",
        "allDistinct",
        "always",
        "eventually",
        "strong_fair",
        "weak_fair",
    ] {
        // A call with no arguments is a built-in's error, never "unknown function".
        let source = model(&format!(
            "const k: Bool predicate Q = {builtin}() scenario S {{}} find instance Q in S"
        ));
        let (_, message, _) = error(&source);
        assert!(
            !message.starts_with("unknown function"),
            "{builtin}: {message}"
        );
        let source = model(&format!(
            "enum E {{ {builtin}(Pos) }} predicate Q = true scenario S {{}} find instance Q in S"
        ));
        let (_, message, _) = error(&source);
        // `reachable` is also a keyword, so it fails to parse before the rule applies.
        assert!(
            message.contains("or built-in") || builtin == "reachable",
            "{builtin}: {message}"
        );
    }
}

#[test]
fn a_generated_choice_too_large_to_elaborate_cuts_off() {
    // Each of 4,096 arms constructs a 4,096-payload value from state.
    let fields = ["Bool"; 12].join(", ");
    let binders: Vec<String> = (0..12).map(|i| format!("x{i}")).collect();
    let source = model(&format!(
        "enum Wide {{ W({fields}) }}
         var a: Wide
         var b: Wide
         init {{ a == b }}
         action copy() when true {{ b := match a {{ W({}) => W({}) }} }}
         predicate Q = true
         scenario S {{}}
         find reachable Q in S",
        binders.join(", "),
        binders.iter().rev().cloned().collect::<Vec<_>>().join(", ")
    ));
    let (kind, message, _) = error(&source);
    assert_eq!(kind, DiagnosticKind::Cutoff, "{message}");
    assert_eq!(message, "expression elaboration work limit exceeded");
}

#[test]
fn each_pending_request_has_the_same_crash_orderings_with_inherited_and_explicit_policy() {
    use model_workbench::Outcome;

    let inbox = include_str!("../../../examples/durable-inbox/durable_inbox.model");
    let init = "  init {\n";
    let initial_observers = "    and not duplicateAfterRecovery\n";
    let crash = "    phase := Down\n";
    for anchor in [init, initial_observers, crash] {
        assert_eq!(inbox.matches(anchor).count(), 1);
    }

    for request in ["First", "Second"] {
        let observed = inbox
            .replacen(
                init,
                "  var markerAtCrash: Bool\n  var pendingAtCrash: Bool\n  init {\n",
                1,
            )
            .replacen(
                initial_observers,
                "    and not duplicateAfterRecovery and not markerAtCrash and not pendingAtCrash\n",
                1,
            )
            .replacen(
                crash,
                &format!(
                    "{crash}    markerAtCrash := {request} in inbox\n    pendingAtCrash := pending == AwaitingMarker({request})\n"
                ),
                1,
            );
        let body = observed.trim_end().strip_suffix('}').unwrap();
        for (condition, expected_steps) in [
            (
                "markerAtCrash and not pendingAtCrash",
                &["submit", "apply", "recordMarker", "crash", "recover"][..],
            ),
            (
                "pendingAtCrash and not markerAtCrash",
                &["submit", "apply", "crash", "recover"][..],
            ),
        ] {
            let run = |scenario: &str| {
                let source = format!(
                    "{body}\n  {scenario}\n  predicate ObservedCrash = phase == Restarted
                       and requests == {{{request}}} and effects == {{{request}}} and {condition}
                     find reachable ObservedCrash in Probe\n}}"
                );
                check(&prepare(&source).unwrap(), "Probe", "ObservedCrash", None).unwrap()
            };
            let explicit = run("scenario Probe { bind policy = EffectFirst }");
            let inherited =
                run("scenario ProbeParent extends Split {} scenario Probe extends ProbeParent {}");
            assert_eq!(explicit.outcome, Outcome::Found);
            assert_eq!(inherited.outcome, explicit.outcome);
            assert_eq!(inherited.selection, explicit.selection);
            assert_eq!(inherited.witness, explicit.witness);
            let witness = inherited.witness.unwrap();
            let actions: Vec<_> = witness
                .steps
                .iter()
                .map(|step| step.action.as_str())
                .collect();
            assert_eq!(actions, expected_steps);
            for argument in witness.steps.iter().flat_map(|step| &step.arguments) {
                let Value::Atom(atom) = &argument.value else {
                    panic!("expected a request atom");
                };
                assert_eq!(atom.name, request);
            }
        }
    }
}

#[test]
fn full_domain_variant_tests_evaluate_the_operand() {
    let reported = "model EmptyQueue {
      enum Msg { Data(Bool) }
      var q: Seq<Msg, 1>
      init { q == [] }
      invariant Valid = head(q) is Data
      scenario S {}
      check Valid in S expect holds
    }";
    for (queue, operand, expected) in [
        ("[]", "head(q)", Some("EmptyHead")),
        (
            "[Data(false)]",
            "head(append(q, Data(true)))",
            Some("SequenceFull"),
        ),
        ("[Data(true)]", "head(q)", None),
    ] {
        let strict = reported
            .replace("q == []", &format!("q == {queue}"))
            .replace("head(q)", operand);
        let test = format!("{operand} is Data");
        let reference = strict.replace(
            &test,
            &format!("({operand} == Data(false) or {operand} == Data(true))"),
        );
        let lazy = strict.replace(&test, &format!("if true then true else ({test})"));
        for source in [&reference, &strict] {
            let result = check(&prepare(source).unwrap(), "S", "Valid", None);
            if let Some(expected) = expected {
                let diagnostic = result.expect_err(source);
                assert_eq!(diagnostic.kind, DiagnosticKind::Evaluation);
                assert!(diagnostic.message.contains(expected), "{diagnostic}");
            } else {
                assert_eq!(result.unwrap().outcome, model_workbench::Outcome::Holds);
            }
        }
        assert_eq!(
            check(&prepare(&lazy).unwrap(), "S", "Valid", None)
                .unwrap()
                .outcome,
            model_workbench::Outcome::Holds
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, ..ProptestConfig::default() })]

    #[test]
    fn singleton_literals_and_partial_operands_have_strict_lowering(
        capacity in 1usize..=2,
        size in 0usize..=2,
        append in any::<bool>(),
        lazy in any::<bool>(),
        constructor in any::<bool>(),
    ) {
        let size = size.min(capacity);
        let queue = vec!["Only"; size].join(", ");
        let operand = if append { "head(append(q, Only))" } else { "head(q)" };
        let expression = if constructor {
            format!("Wrap({operand}) == Wrap(Only)")
        } else {
            format!("match {operand} {{ Only => true }}")
        };
        let expected = if lazy {
            None
        } else if append && size == capacity {
            Some("SequenceFull")
        } else if !append && size == 0 {
            Some("EmptyHead")
        } else {
            None
        };
        for expression in [expression, format!("{operand} == Only")] {
            let predicate = if lazy {
                format!("if true then true else ({expression})")
            } else {
                expression
            };
            let source = model(&format!(
                "enum Unit {{ Only }}
                 enum Wrapped {{ Wrap(Unit) }}
                 var q: Seq<Unit, {capacity}>
                 init {{ q == [{queue}] }}
                 invariant Q = {predicate}
                 scenario S {{}}
                 check Q in S"
            ));
            let checked = check(&prepare(&source).unwrap(), "S", "Q", None);
            if let Some(expected) = expected {
                let diagnostic = checked.expect_err(&source);
                prop_assert_eq!(diagnostic.kind, DiagnosticKind::Evaluation);
                prop_assert!(diagnostic.message.contains(expected), "{}", diagnostic);
            } else {
                prop_assert_eq!(checked.unwrap().outcome, model_workbench::Outcome::Holds);
            }
        }
    }
}

#[test]
fn wide_singleton_constructors_do_not_nest_evaluation_per_field() {
    let fields = ["Unit"; 32].join(", ");
    let arguments = ["u"; 32].join(", ");
    let literals = ["Only"; 32].join(", ");
    let source = model(&format!(
        "enum Unit {{ Only }}
         enum Wrapped {{ Wrap({fields}) }}
         var u: Unit
         init {{ u == Only }}
         invariant Q = Wrap({arguments}) == Wrap({literals})
         scenario S {{}}
         check Q in S"
    ));
    assert_eq!(run(&source, "Q").outcome, model_workbench::Outcome::Holds);
}

#[test]
fn singleton_constructor_arguments_report_the_first_error_in_source_order() {
    let empty = "head(empty)";
    let full = "head(append(full, Only))";
    for (first, second, expected) in [(empty, full, "EmptyHead"), (full, empty, "SequenceFull")] {
        let source = model(&format!(
            "enum Unit {{ Only }}
             enum Wrapped {{ Pair(Unit, Unit) }}
             var empty: Seq<Unit, 1>
             var full: Seq<Unit, 1>
             init {{ empty == [] and full == [Only] }}
             invariant Q = Pair({first}, {second}) == Pair(Only, Only)
             scenario S {{}}
             check Q in S"
        ));
        let (kind, message, _) = error(&source);
        assert_eq!(kind, DiagnosticKind::Evaluation);
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn mixed_constructor_fields_preserve_argument_positions_and_outer_bindings() {
    let source = model(
        "enum Unit { Only }
         enum Wrapped { Triple(Bool, Unit, Bool) }
         var u: Unit
         init { u == Only }
         invariant Q = all b in Bool:
           Triple(b, u, not b) == (if b then Triple(true, Only, false)
                                      else Triple(false, Only, true))
         scenario S {}
         check Q in S",
    );
    assert_eq!(run(&source, "Q").outcome, model_workbench::Outcome::Holds);
}
