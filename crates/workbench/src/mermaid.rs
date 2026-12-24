//! Witnesses as Mermaid sequence diagrams.
//!
//! The model language has no notion of who takes a step, so by default every action is
//! drawn from an `Environment` participant to one named after the model. A
//! [`DiagramStyle`] names the participants of each action and puts the model's terms
//! into words, which turns a witness into a picture of the protocol that a reader can
//! follow without the model. Output depends only on the inputs, so a diagram can be
//! checked in and compared.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Deserialize;

use crate::{
    Binding, Diagnostic, DiagnosticKind, Instance, Lasso, Outcome, STUTTER_ACTION, SelectionInfo,
    Step, Value, Witness,
};

/// Default sender of an action that no lane or style maps.
pub const ENVIRONMENT_PARTICIPANT: &str = "Environment";

/// Byte limit of a diagram style file.
pub const DIAGRAM_STYLE_BYTE_LIMIT: usize = 1 << 20;

/// What the witness shows, for the closing note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WitnessEnding {
    /// A counterexample: the trace breaks the selected property.
    Violates,
    /// A reachability witness: the trace reaches the selected predicate.
    Reaches,
    /// A trace re-validated by replay, whose verdict the trace does not record.
    Replayed,
}

impl WitnessEnding {
    /// The ending of a check's witness, or `None` for an outcome that carries none.
    pub fn for_outcome(outcome: Outcome) -> Option<Self> {
        match outcome {
            Outcome::Violation => Some(Self::Violates),
            Outcome::Found => Some(Self::Reaches),
            Outcome::Holds
            | Outcome::Unreachable
            | Outcome::InstanceFound
            | Outcome::InstanceNotFound
            | Outcome::Cutoff => None,
        }
    }
}

/// How much state a diagram shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiagramDetail {
    /// Per step, the changes to the variables the style names (every change when it
    /// names none), and no bindings or initial-state dump.
    #[default]
    Explained,
    /// The bindings, the whole initial state, and every change at every step.
    Full,
}

/// Draw every step of `action` as a message from `from` to `to`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionLane {
    pub action: String,
    pub from: String,
    pub to: String,
}

/// How one action is drawn. Every field is optional.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionStyle {
    pub from: Option<String>,
    pub to: Option<String>,
    /// Message text. `{name}` is replaced by the argument `name`'s value.
    pub label: Option<String>,
}

/// Words for a model's terms, usually kept in a JSON file beside the model.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DiagramStyle {
    /// Participants in display order. Others follow in order of first use.
    pub participants: Vec<String>,
    pub actions: BTreeMap<String, ActionStyle>,
    /// Variables to show, with the words to show them under. Empty shows every change.
    pub variables: BTreeMap<String, String>,
    /// Words for atoms, by atom name.
    pub values: BTreeMap<String, String>,
    /// One line describing each scenario, shown at the top.
    pub scenarios: BTreeMap<String, String>,
    /// What each property means, shown where it breaks or is reached.
    pub properties: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MermaidOptions {
    /// Override the style's participants for an action. At most one per action.
    pub lanes: Vec<ActionLane>,
    pub style: DiagramStyle,
    /// The diagram's title. Defaults to `Model: property in scenario`.
    pub caption: Option<String>,
    pub detail: DiagramDetail,
}

/// The witness to draw and what produced it.
#[derive(Clone, Copy, Debug)]
pub struct WitnessDiagramInput<'a> {
    pub selection: &'a SelectionInfo,
    /// The configuration the witness ran under, when the check chose one.
    pub instance: Option<&'a Instance>,
    pub ending: WitnessEnding,
    pub witness: &'a Witness,
    pub lasso: Option<&'a Lasso>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MermaidDiagram {
    pub text: String,
    /// Lanes and styled actions whose action no step of this witness takes, in name
    /// order. A misspelt action shows up here, beside actions this witness skips.
    pub unused_actions: Vec<String>,
    /// Style `variables` that are not variables of the model, in name order. Every
    /// state carries every variable, so each one here is a misspelling.
    pub unknown_variables: Vec<String>,
}

/// Decode a [`DiagramStyle`] from JSON, rejecting unknown fields and duplicate keys.
pub fn decode_diagram_style(bytes: &[u8]) -> Result<DiagramStyle, Diagnostic> {
    let invalid = |message: String| Diagnostic::new(DiagnosticKind::Input, message);
    if bytes.len() > DIAGRAM_STYLE_BYTE_LIMIT {
        return Err(invalid(format!(
            "diagram style exceeds {DIAGRAM_STYLE_BYTE_LIMIT} bytes"
        )));
    }
    let strict: crate::strict_json::Strict = serde_json::from_slice(bytes)
        .map_err(|error| invalid(format!("diagram style: {error}")))?;
    serde_json::from_value(strict.0).map_err(|error| invalid(format!("diagram style: {error}")))
}

/// Render a witness as a Mermaid `sequenceDiagram`.
///
/// Each step is a numbered message between the participants its action maps to,
/// followed by a note on the receiver with what changed. A lasso's repeating part is
/// wrapped in a `loop` block, and a finite counterexample's last step is highlighted
/// in either detail.
pub fn witness_mermaid(input: WitnessDiagramInput<'_>, options: &MermaidOptions) -> MermaidDiagram {
    let mut diagram = Diagram {
        input,
        options,
        participants: Vec::new(),
        out: String::new(),
    };
    diagram.render();
    let taken: Vec<&str> = input
        .witness
        .steps
        .iter()
        .map(|step| step.action.as_str())
        .collect();
    let mut unused: Vec<String> = options
        .lanes
        .iter()
        .map(|lane| lane.action.as_str())
        .chain(options.style.actions.keys().map(String::as_str))
        .filter(|action| !taken.contains(action))
        .map(str::to_owned)
        .collect();
    unused.sort();
    unused.dedup();
    let unknown_variables = options
        .style
        .variables
        .keys()
        .filter(|name| {
            !input
                .witness
                .initial
                .iter()
                .any(|binding| &binding.name == *name)
        })
        .cloned()
        .collect();
    MermaidDiagram {
        text: diagram.out,
        unused_actions: unused,
        unknown_variables,
    }
}

struct Diagram<'a> {
    input: WitnessDiagramInput<'a>,
    options: &'a MermaidOptions,
    participants: Vec<String>,
    out: String,
}

impl Diagram<'_> {
    fn style(&self) -> &DiagramStyle {
        &self.options.style
    }

    fn full(&self) -> bool {
        self.options.detail == DiagramDetail::Full
    }

    fn line(&mut self, text: impl AsRef<str>) {
        let _ = writeln!(self.out, "    {}", text.as_ref());
    }

    fn lane(&self, action: &str) -> (String, String) {
        if let Some(lane) = self.options.lanes.iter().find(|lane| lane.action == action) {
            return (lane.from.clone(), lane.to.clone());
        }
        let styled = self.style().actions.get(action);
        (
            styled
                .and_then(|style| style.from.clone())
                .unwrap_or_else(|| ENVIRONMENT_PARTICIPANT.to_owned()),
            styled
                .and_then(|style| style.to.clone())
                .unwrap_or_else(|| self.input.selection.model.clone()),
        )
    }

    fn id(&self, name: &str) -> String {
        let index = self
            .participants
            .iter()
            .position(|known| known == name)
            .unwrap_or(0);
        format!("p{index}")
    }

    fn everyone(&self) -> String {
        match self.participants.as_slice() {
            [first, .., last] => format!("{},{}", self.id(first), self.id(last)),
            _ => "p0".to_owned(),
        }
    }

    fn note(&mut self, over: &str, lines: &[String]) {
        let text = lines.join("<br/>");
        self.line(format!("Note over {over}: {text}"));
    }

    fn value(&self, value: &Value) -> String {
        match value {
            Value::Atom(atom) => self
                .style()
                .values
                .get(&atom.name)
                .cloned()
                .unwrap_or_else(|| atom.name.clone()),
            Value::Set(items) => self.items("{", "}", items),
            Value::Seq(items) => self.items("[", "]", items),
            Value::Record(items) => self.items("(", ")", items),
            Value::Map(entries) => {
                let inner = entries
                    .iter()
                    .map(|(key, value)| format!("{}: {}", self.value(key), self.value(value)))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{{{inner}}}")
            }
            Value::Bool(_) | Value::Nat(_) => value.to_string(),
        }
    }

    fn items(&self, open: &str, close: &str, items: &[Value]) -> String {
        let inner = items
            .iter()
            .map(|item| self.value(item))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{open}{inner}{close}")
    }

    /// The property's name, with a lasso's grounding, and joined to its words by
    /// `link` when the style gives them.
    fn property(&self, link: &str) -> String {
        let name = &self.input.selection.property;
        let grounding = self
            .input
            .lasso
            .filter(|lasso| !lasso.grounding.is_empty())
            .map(|lasso| format!(" for {}", raw(lasso.grounding.iter())))
            .unwrap_or_default();
        match self.style().properties.get(name) {
            Some(words) => format!("{name}{grounding}{link}{words}"),
            None => format!("{name}{grounding}"),
        }
    }

    /// Lines of a state note: every binding in full detail, otherwise only the
    /// variables the style names, under its words.
    fn facts<'b>(&self, bindings: impl Iterator<Item = &'b Binding>) -> Vec<String> {
        let shown = &self.style().variables;
        bindings
            .filter_map(|binding| {
                if self.full() || shown.is_empty() {
                    Some(format!("{}={}", binding.name, binding.value))
                } else {
                    shown
                        .get(&binding.name)
                        .map(|words| format!("{words}: {}", self.value(&binding.value)))
                }
            })
            .map(|line| escape(&line))
            .collect()
    }

    fn label(&self, step: &Step, number: usize) -> String {
        let template = self
            .style()
            .actions
            .get(&step.action)
            .and_then(|style| style.label.as_ref());
        let text = match template {
            Some(template) if !self.full() => self.fill(template, &step.arguments),
            _ => format!("{}({})", step.action, raw(step.arguments.iter())),
        };
        escape(&format!("{number}. {text}"))
    }

    /// Replace each `{name}` in one pass with argument `name`'s value. A placeholder no
    /// argument matches is left as written.
    fn fill(&self, template: &str, arguments: &[Binding]) -> String {
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            let argument = after.find('}').and_then(|close| {
                let name = &after[..close];
                arguments
                    .iter()
                    .find(|binding| binding.name == name)
                    .map(|binding| (close, self.value(&binding.value)))
            });
            match argument {
                Some((close, value)) => {
                    out.push_str(&value);
                    rest = &after[close + 1..];
                }
                None => {
                    out.push('{');
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        out
    }

    fn render(&mut self) {
        let input = self.input;
        for name in &self.options.style.participants {
            if !self.participants.contains(name) {
                self.participants.push(name.clone());
            }
        }
        for step in &input.witness.steps {
            if step.action != STUTTER_ACTION {
                let (from, to) = self.lane(&step.action);
                for name in [from, to] {
                    if !self.participants.contains(&name) {
                        self.participants.push(name);
                    }
                }
            }
        }
        if self.participants.is_empty() {
            self.participants = vec![
                ENVIRONMENT_PARTICIPANT.to_owned(),
                input.selection.model.clone(),
            ];
        }
        let everyone = self.everyone();
        let selection = input.selection;
        let title = self.options.caption.clone().unwrap_or_else(|| {
            format!(
                "{}: {} in {}",
                selection.model, selection.property, selection.scenario
            )
        });
        let _ = writeln!(self.out, "---\ntitle: \"{}\"\n---", yaml_quoted(&title));
        let _ = writeln!(self.out, "sequenceDiagram");
        for (index, name) in self.participants.clone().iter().enumerate() {
            self.line(format!("participant p{index} as {}", escape(name)));
        }
        if let Some(words) = self.style().scenarios.get(&selection.scenario).cloned() {
            let line = escape(&format!("{}: {words}", selection.scenario));
            self.note(&everyone, &[line]);
        }
        if self.full() && !selection.bindings.is_empty() {
            let mut lines = vec!["bindings".to_owned()];
            lines.extend(self.facts(selection.bindings.iter()));
            self.note(&everyone, &lines);
        }
        if let Some(instance) = input
            .instance
            .filter(|instance| instance.bindings != selection.bindings)
        {
            // The check chose these; the scenario's own bindings are above or implied.
            let mut lines = vec!["chosen by the check".to_owned()];
            lines.extend(
                instance
                    .bindings
                    .iter()
                    .filter(|binding| self.full() || !selection.bindings.contains(binding))
                    .map(|binding| escape(&format!("{}={}", binding.name, binding.value))),
            );
            self.note(&everyone, &lines);
        }
        if self.full() {
            let mut lines = vec!["initial".to_owned()];
            lines.extend(self.facts(input.witness.initial.iter()));
            self.note(&everyone, &lines);
        }

        let steps = &input.witness.steps;
        let loop_start = input
            .lasso
            .map(|lasso| lasso.loop_start as usize)
            .filter(|start| *start < steps.len());
        let trigger = input.lasso.map(|lasso| lasso.trigger as usize);
        let highlight = (input.ending == WitnessEnding::Violates && input.lasso.is_none())
            .then(|| steps.len().checked_sub(1))
            .flatten();
        let mut previous = &input.witness.initial;
        for (index, step) in steps.iter().enumerate() {
            if trigger == Some(index) {
                let line = escape(&format!("from here, {} is owed", self.property(": ")));
                self.note(&everyone, &[line]);
            }
            if loop_start == Some(index) {
                self.line(format!("loop repeats forever from state {index}"));
            }
            if highlight == Some(index) {
                self.line("rect rgb(255, 228, 228)");
            }
            if step.action == STUTTER_ACTION {
                self.note(&everyone, &[format!("{}. nothing happens", index + 1)]);
            } else {
                let (from, to) = self.lane(&step.action);
                let arrow = format!(
                    "{}->>{}: {}",
                    self.id(&from),
                    self.id(&to),
                    self.label(step, index + 1)
                );
                self.line(arrow);
                let facts = self.facts(step.changes(previous));
                let receiver = self.id(&to);
                if !facts.is_empty() {
                    self.note(&receiver, &facts);
                } else if self.full() {
                    self.note(&receiver, &["unchanged".to_owned()]);
                }
            }
            if highlight == Some(index) {
                let line = escape(&format!(
                    "BREAKS HERE. {}",
                    self.property(" requires that ")
                ));
                self.note(&everyone, &[line]);
                self.line("end");
            }
            previous = &step.destination;
        }
        if trigger == Some(steps.len()) {
            let line = escape(&format!("from here, {} is owed", self.property(": ")));
            self.note(&everyone, &[line]);
        }
        if loop_start.is_some() {
            self.line("end");
        }
        if highlight.is_some() {
            return;
        }
        let line = match (input.ending, input.lasso.is_some()) {
            (WitnessEnding::Violates, true) => format!(
                "never satisfied, the loop runs forever. {}",
                self.property(" requires that ")
            ),
            (WitnessEnding::Violates, false) => {
                format!("violated. {}", self.property(" requires that "))
            }
            (WitnessEnding::Reaches, _) => format!("reached {}", self.property(": ")),
            (WitnessEnding::Replayed, _) => format!("replayed {}", self.property(": ")),
        };
        let line = escape(&line);
        self.note(&everyone, &[line]);
    }
}

fn raw<'a>(bindings: impl Iterator<Item = &'a Binding>) -> String {
    bindings
        .map(|binding| format!("{}={}", binding.name, binding.value))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Mermaid reads `;` and `#` as syntax in message text, `<`/`>` as HTML, `%%{...}%%`
/// as a directive it strips from anywhere in the source, and a line break ends a
/// statement. Entity codes and spaces keep them literal.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '#' => out.push_str("#35;"),
            '%' => out.push_str("#37;"),
            ';' => out.push_str("#59;"),
            '<' => out.push_str("#lt;"),
            '>' => out.push_str("#gt;"),
            '\n' | '\r' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

/// The front-matter title is YAML, where Mermaid decodes no entities.
fn yaml_quoted(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\n', '\r'], " ")
}

#[cfg(test)]
mod tests {
    use super::{escape, yaml_quoted};

    #[test]
    fn escapes_mermaid_syntax_in_text() {
        assert_eq!(escape("a;b#c<d>e\nf"), "a#59;b#35;c#lt;d#gt;e f");
        assert_eq!(escape("%%{init}%%"), "#37;#37;{init}#37;#37;");
    }

    #[test]
    fn quotes_yaml_titles() {
        assert_eq!(yaml_quoted("a \"q\" \\ b\nc"), "a \\\"q\\\" \\\\ b c");
    }
}
