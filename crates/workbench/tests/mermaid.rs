//! Witnesses rendered as Mermaid match checked-in diagrams.
//!
//! Each expected file rendered with mermaid-cli (`mmdc`) when it was written. Set
//! `UPDATE_MERMAID=1` to rewrite them after an intended change, and render them again.

use std::{fs, path::PathBuf};

use model_workbench::{
    ActionLane, ActionStyle, DiagramDetail, DiagramStyle, MermaidOptions, WitnessDiagramInput,
    WitnessEnding, check, decode_diagram_style, encode_trace, prepare, replay, witness_mermaid,
};

const RETRY: &str = include_str!("../../../examples/retry-ack/retry_ack.model");
const LOCK: &str = include_str!("../../../examples/fair-lock/fair_lock.model");
const PACKAGES: &str = include_str!("../../../examples/pip/packages.model");

fn lane(action: &str, from: &str, to: &str) -> ActionLane {
    ActionLane {
        action: action.to_owned(),
        from: from.to_owned(),
        to: to.to_owned(),
    }
}

fn retry_lanes() -> Vec<ActionLane> {
    vec![
        lane("start", "Sender", "Network"),
        lane("retry", "Sender", "Network"),
        lane("receiveRequest", "Network", "Receiver"),
        lane("receiveAck", "Network", "Sender"),
        lane("dropRequest", "Network", "Network"),
        lane("dropAck", "Network", "Network"),
    ]
}

fn retry_style() -> DiagramStyle {
    decode_diagram_style(
        br#"{
          "participants": ["Sender", "Network", "Receiver"],
          "actions": {
            "start": {"from": "Sender", "to": "Network", "label": "sends the request"},
            "retry": {"from": "Sender", "to": "Network", "label": "sends the request again"},
            "receiveRequest": {"from": "Network", "to": "Receiver", "label": "delivers a request"},
            "receiveAck": {"from": "Network", "to": "Sender", "label": "delivers the ack"},
            "dropAck": {"from": "Network", "to": "Network", "label": "loses the ack"},
            "dropRequest": {"from": "Network", "to": "Network", "label": "loses a request"}
          },
          "variables": {"effect": "applied", "sawDuplicate": "saw a duplicate"},
          "values": {"Once": "once", "Repeated": "twice or more"},
          "scenarios": {"Broken": "the receiver does not deduplicate"},
          "properties": {"AtMostOnce": "the request is applied at most once"}
        }"#,
    )
    .unwrap()
}

fn render(source: &str, scenario: &str, property: &str, options: &MermaidOptions) -> String {
    let document = prepare(source).unwrap();
    let report = check(&document, scenario, property, None).unwrap();
    let ending = WitnessEnding::for_outcome(report.outcome).expect("a witness");
    witness_mermaid(
        WitnessDiagramInput {
            selection: &report.selection,
            instance: report.instance.as_ref(),
            ending,
            witness: report.witness.as_ref().unwrap(),
            lasso: report.lasso.as_ref(),
        },
        options,
    )
    .text
}

fn assert_matches(name: &str, actual: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/mermaid")
        .join(name);
    if std::env::var_os("UPDATE_MERMAID").is_some() {
        fs::write(&path, actual).unwrap();
    }
    let expected = fs::read_to_string(&path).unwrap();
    assert_eq!(actual, expected, "{} differs", path.display());
}

#[test]
fn a_styled_counterexample_reads_in_words_and_marks_where_it_breaks() {
    let options = MermaidOptions {
        style: retry_style(),
        caption: Some("Without deduplication a lost ack makes the retry apply twice".into()),
        ..MermaidOptions::default()
    };
    let actual = render(RETRY, "Broken", "AtMostOnce", &options);
    assert_matches("retry_ack_broken_explained.mmd", &actual);
    assert!(actual.contains("rect rgb(255, 228, 228)"));
    assert!(actual.contains(
        "BREAKS HERE<br/>AtMostOnce requires that the request is applied at<br/>most once"
    ));
    assert!(
        !actual.contains("sender=Idle"),
        "explained mode dumps no state"
    );
}

#[test]
fn a_long_violation_note_wraps_below_its_marker() {
    let mut options = MermaidOptions {
        style: retry_style(),
        caption: Some("Without deduplication a lost ack makes the retry apply twice".into()),
        ..MermaidOptions::default()
    };
    let explanation = "one request can be applied only once even if its ack goes astray";
    assert_eq!(explanation.chars().count(), 64);
    options
        .style
        .properties
        .insert("AtMostOnce".into(), explanation.into());
    let actual = render(RETRY, "Broken", "AtMostOnce", &options);
    assert_matches("retry_ack_long_note.mmd", &actual);
}

#[test]
fn full_detail_dumps_bindings_initial_state_and_every_change() {
    let options = MermaidOptions {
        lanes: retry_lanes(),
        detail: DiagramDetail::Full,
        ..MermaidOptions::default()
    };
    let actual = render(RETRY, "Broken", "AtMostOnce", &options);
    assert_matches("retry_ack_broken_full.mmd", &actual);
    assert!(actual.contains("initial<br/>sender=Idle"));
}

#[test]
fn a_lasso_names_its_grounding_and_wraps_the_repeating_steps() {
    let actual = render(LOCK, "Weak", "NoStarvation", &MermaidOptions::default());
    assert_matches("fair_lock_weak_no_starvation.mmd", &actual);
    assert_eq!(actual.matches("\n    loop ").count(), 1);
    assert!(actual.contains("is owed"));
    assert!(actual.contains("NoStarvation for c="));
}

#[test]
fn a_reachability_witness_says_what_it_reaches() {
    let actual = render(LOCK, "Weak", "BothWaiting", &MermaidOptions::default());
    assert_matches("fair_lock_weak_both_waiting.mmd", &actual);
    assert!(actual.ends_with("reached BothWaiting\n"));
}

#[test]
fn a_chosen_configuration_is_shown_and_its_atoms_escaped() {
    let actual = render(
        PACKAGES,
        "inferred",
        "InstalledDependencies",
        &MermaidOptions::default(),
    );
    assert_matches("packages_inferred_configuration.mmd", &actual);
    let full = render(
        PACKAGES,
        "inferred",
        "InstalledDependencies",
        &MermaidOptions {
            detail: DiagramDetail::Full,
            ..Default::default()
        },
    );
    assert_eq!(full.matches("policy=Replace").count(), 1);
    assert!(full.contains("bindings<br/>policy=Replace"));
    for view in [&actual, &full] {
        let (_, instance) = view.split_once("instance bindings<br/>").unwrap();
        let note = instance.lines().next().unwrap();
        assert!(note.contains("name=") && note.contains("version=") && note.contains("requires="));
        assert!(!note.contains("policy="));
    }
    assert!(
        !actual.contains("policy=Replace"),
        "the scenario's own binding is not repeated"
    );
    assert!(actual.contains("#35;"), "`#` in atom names is escaped");
}

#[test]
fn names_that_are_mermaid_syntax_stay_labels() {
    let options = MermaidOptions {
        lanes: vec![
            lane("start", "end", "loop"),
            lane("retry", "a \"q\" b;#x<br/>y", "participant"),
        ],
        caption: Some("a \"quoted\" \\ title".into()),
        ..MermaidOptions::default()
    };
    let actual = render(RETRY, "Broken", "AtMostOnce", &options);
    assert_matches("odd_names.mmd", &actual);
    assert!(actual.contains("title: \"a \\\"quoted\\\" \\\\ title\""));
    assert!(actual.contains("as a \"q\" b#59;#35;x#lt;br/#gt;y"));
}

#[test]
fn actions_no_step_takes_are_reported() {
    let document = prepare(RETRY).unwrap();
    let report = check(&document, "Broken", "AtMostOnce", None).unwrap();
    let mut style = DiagramStyle::default();
    style
        .actions
        .insert("recieveRequest".into(), ActionStyle::default());
    let options = MermaidOptions {
        lanes: vec![lane("nosuch", "A", "B")],
        style,
        ..MermaidOptions::default()
    };
    let drawn = witness_mermaid(
        WitnessDiagramInput {
            selection: &report.selection,
            instance: report.instance.as_ref(),
            ending: WitnessEnding::Violates,
            witness: report.witness.as_ref().unwrap(),
            lasso: None,
        },
        &options,
    );
    assert_eq!(drawn.unused_actions, ["nosuch", "recieveRequest"]);
}

#[test]
fn a_replayed_trace_draws_the_same_steps() {
    let document = prepare(RETRY).unwrap();
    let report = check(&document, "Broken", "AtMostOnce", None).unwrap();
    let replayed = replay(&document, &encode_trace(&report).unwrap(), None).unwrap();
    let options = MermaidOptions {
        style: retry_style(),
        ..MermaidOptions::default()
    };
    let checked = render(RETRY, "Broken", "AtMostOnce", &options);
    let drawn = witness_mermaid(
        WitnessDiagramInput {
            selection: &replayed.selection,
            instance: Some(&replayed.instance),
            ending: WitnessEnding::Replayed,
            witness: &replayed.witness,
            lasso: replayed.lasso.as_ref(),
        },
        &options,
    )
    .text;
    let (checked_head, _) = checked.split_once("    rect").unwrap();
    assert!(drawn.starts_with(checked_head));
    assert!(
        !drawn.contains("BREAKS HERE"),
        "a replay records no verdict"
    );
    assert!(drawn.ends_with("replayed AtMostOnce: the request is applied at<br/>most once\n"));
}

#[test]
fn styles_reject_unknown_fields_and_duplicate_keys() {
    assert!(decode_diagram_style(br#"{"actors": []}"#).is_err());
    assert!(decode_diagram_style(br#"{"values": {"a": "x", "a": "y"}}"#).is_err());
    assert!(decode_diagram_style(br#"{"actions": {"a": {"form": "X"}}}"#).is_err());
    assert_eq!(
        decode_diagram_style(b"{}").unwrap(),
        DiagramStyle::default()
    );
}

#[test]
fn labels_fill_each_placeholder_once_and_misspelt_variables_are_reported() {
    let document = prepare(LOCK).unwrap();
    let report = check(&document, "Weak", "BothWaiting", None).unwrap();
    let style = decode_diagram_style(
        br#"{
          "participants": ["Client", "Lock", "Client"],
          "actions": {"request": {"from": "Client", "to": "Lock", "label": "{c} asks {c} {missing}"}},
          "values": {"alice": "{c}-alice"},
          "variables": {"phse": "phase"}
        }"#,
    )
    .unwrap();
    let drawn = witness_mermaid(
        WitnessDiagramInput {
            selection: &report.selection,
            instance: report.instance.as_ref(),
            ending: WitnessEnding::Reaches,
            witness: report.witness.as_ref().unwrap(),
            lasso: None,
        },
        &MermaidOptions {
            style,
            ..MermaidOptions::default()
        },
    );
    assert!(
        drawn
            .text
            .contains("p0->>p1: 1. {c}-alice asks {c}-alice {missing}\n"),
        "{}",
        drawn.text
    );
    assert_eq!(
        drawn.text.matches(" as Client\n").count(),
        1,
        "one lifeline per name"
    );
    assert_eq!(drawn.unknown_variables, ["phse"]);
}
