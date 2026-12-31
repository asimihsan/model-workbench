//! Translate a checked declaration inventory to CodeMirror positions once per source.
use crate::{artifact_digest::sha256, state::Description};
use model_workbench_protocol::editor::{Locations, Span, Target};
use std::{collections::BTreeSet, ops::Range};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Binding(Binding),
    Variable(String),
    Transition(std::sync::Arc<Transition>),
    Query(String, String),
    Invariant(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Transition {
    pub name: String,
    pub guard: Option<Span>,
    pub writes: Vec<(String, Span)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Binding {
    pub owner: String,
    pub constant: String,
    pub inherited_by: Vec<String>,
    pub value: Span,
    pub current: String,
    pub choices: Vec<String>,
    pub start: u32,
}

impl Binding {
    pub fn permits(&self, source: &str, replacement: &str) -> bool {
        self.value.text(source) == Some(&self.current)
            && source.len() - self.current.len() + replacement.len() <= crate::state::SOURCE_LIMIT
            && replacement != self.current
            && self.choices.iter().any(|v| v == replacement)
    }
}

#[derive(Debug)]
pub(crate) struct Row {
    pub action: Action,
    pub name: Span,
    pub editor: Range<u32>,
    ends_line: bool,
}

pub(crate) fn width(text: &str) -> u32 {
    // A CRLF occupies one CodeMirror line break. A lone CR is also one.
    (text.encode_utf16().count() - text.matches("\r\n").count()) as u32
}

pub(crate) fn index(
    source: &str,
    description: &Description,
    locations: Locations,
) -> Option<Vec<Row>> {
    if sha256(source.as_bytes()) != locations.source_sha256
        || sha256(&serde_json::to_vec(&locations.declarations).ok()?)
            != locations.declarations_sha256
    {
        return None;
    }
    let fields = description
        .variables
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let mut actions = BTreeSet::new();
    let mut variables = description.variables.iter();
    let mut queries = description.queries.iter();
    let mut invariants = BTreeSet::new();
    let mut rows = Vec::new();
    let (mut byte, mut position) = (0, 0);
    for d in locations.declarations {
        let name = d.name.text(source)?;
        let text = d.span.text(source)?;
        let gap = source.get(byte..d.span.start as usize)?;
        if d.name.start < d.span.start || d.name.end > d.span.end {
            return None;
        }
        let start = position + width(gap);
        let action = match d.target {
            Target::Binding {
                owner,
                value,
                choices,
                inherited_by,
            } => {
                let current = value.text(source)?;
                if !text.starts_with("bind")
                    || value.start <= d.name.end
                    || value.end != d.span.end
                    || !(2..=16).contains(&choices.len())
                    || !choices.iter().any(|v| v == current)
                    || choices.iter().any(|v| {
                        v.is_empty() || !v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    })
                    || choices.iter().collect::<BTreeSet<_>>().len() != choices.len()
                {
                    return None;
                }
                let offset = width(source.get(d.span.start as usize..value.start as usize)?);
                Action::Binding(Binding {
                    owner,
                    constant: name.into(),
                    inherited_by,
                    value,
                    current: current.into(),
                    choices,
                    start: start + offset,
                })
            }
            Target::Action { guard, assignments }
                if locations.schema == model_workbench_protocol::editor::Schema::V2
                    && actions.insert(name)
                    && text.starts_with("action") =>
            {
                let mut end = d.name.end;
                if guard.is_some() == assignments.is_empty() {
                    return None;
                }
                if let Some(g) = guard {
                    g.text(source)?;
                    if g.start < end || g.end > d.span.end {
                        return None;
                    }
                    end = g.end;
                }
                let mut writes = Vec::new();
                let mut seen = BTreeSet::new();
                for assignment in assignments {
                    let variable = assignment.variable;
                    let expression = assignment.expression;
                    let field = variable.text(source)?;
                    expression.text(source)?;
                    if !fields.contains(field)
                        || !seen.insert(field)
                        || variable.start < end
                        || variable.end > expression.start
                        || expression.end > d.span.end
                    {
                        return None;
                    }
                    writes.push((
                        field.to_owned(),
                        Span {
                            start: variable.start,
                            end: expression.end,
                        },
                    ));
                    end = expression.end;
                }
                Action::Transition(std::sync::Arc::new(Transition {
                    name: name.into(),
                    guard,
                    writes,
                }))
            }
            Target::Variable {} if variables.next()? == name && text.starts_with("var") => {
                Action::Variable(name.into())
            }
            Target::Invariant {} if invariants.insert(name) && text.starts_with("invariant") => {
                Action::Invariant(name.into())
            }
            Target::Query { scenario } => {
                let query = queries.next()?;
                if scenario.start < d.name.end
                    || scenario.end > d.span.end
                    || name != query.property
                    || scenario.text(source)? != query.scenario
                    || !(text.starts_with("check") || text.starts_with("find"))
                {
                    return None;
                }
                Action::Query(name.into(), query.scenario.clone())
            }
            _ => return None,
        };
        position = start + width(text);
        byte = d.span.end as usize;
        rows.push(Row {
            action,
            name: d.name,
            editor: start..position,
            ends_line: matches!(source.as_bytes().get(byte), None | Some(b'\r' | b'\n')),
        });
    }
    (queries.next().is_none() && variables.next().is_none()).then_some(rows)
}

pub(crate) fn at(rows: &[Row], from: u32, to: u32) -> Option<Action> {
    let row = rows.get(rows.partition_point(|row| row.editor.end <= from))?;
    (row.editor.contains(&from) && from <= to && to <= row.editor.end).then(|| row.action.clone())
}

/// A click in the blank area after a line places the caret just past
/// its last character. Keep exact spans for selections and all edits.
pub(crate) fn cursor_action(rows: &[Row], from: u32, to: u32) -> Option<Action> {
    at(rows, from, to).or_else(|| {
        if from != to {
            return None;
        }
        let row = rows.get(rows.partition_point(|r| r.editor.end < from))?;
        (row.ends_line
            && row.editor.end == from
            && matches!(
                row.action,
                Action::Query(..) | Action::Variable(_) | Action::Invariant(_)
            ))
        .then(|| row.action.clone())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use model_workbench_protocol::editor::{Declaration, Schema};
    #[test]
    fn action_links_require_nonoverlapping_ranges_inside_one_declaration() {
        use model_workbench_protocol::editor::Assignment;
        let source = "var x: Bool\naction flip() when x { x := false }\n// extra";
        let description = Description {
            model: "M".into(),
            fairness_groups: vec![],
            variables: vec!["x".into()],
            queries: vec![],
        };
        let guard = Span { start: 31, end: 32 };
        let write = Assignment {
            variable: Span { start: 35, end: 36 },
            expression: Span { start: 40, end: 45 },
        };
        let accepted = |schema, guard, assignments| {
            let declarations = vec![
                Declaration {
                    span: Span { start: 0, end: 11 },
                    name: Span { start: 4, end: 5 },
                    target: Target::Variable {},
                },
                Declaration {
                    span: Span { start: 12, end: 47 },
                    name: Span { start: 19, end: 23 },
                    target: Target::Action { guard, assignments },
                },
            ];
            let locations = Locations {
                schema,
                source_sha256: sha256(source.as_bytes()),
                declarations_sha256: sha256(&serde_json::to_vec(&declarations).unwrap()),
                declarations,
            };
            index(source, &description, locations).is_some()
        };
        assert!(accepted(Schema::V2, Some(guard), vec![write.clone()]));
        assert!(!accepted(Schema::V1, Some(guard), vec![write.clone()]));
        assert!(!accepted(Schema::V2, None, vec![write.clone()]));
        assert!(!accepted(
            Schema::V2,
            Some(guard),
            vec![write.clone(), write.clone()]
        ));
        for end in 33..=source.len() as u32 {
            let mut changed = write.clone();
            changed.expression.end = end;
            assert_eq!(
                accepted(Schema::V2, Some(guard), vec![changed]),
                (41..=47).contains(&end)
            );
        }
        assert!(!accepted(Schema::V2, Some(write.variable), vec![write]));
    }

    #[test]
    fn exact_utf8_ranges_map_to_normalized_selection_only() {
        let source = "// 📫\r\nvar x: Bool\r\n";
        let description = Description {
            model: "M".into(),
            fairness_groups: vec![],
            variables: vec!["x".into()],
            queries: vec![],
        };
        let mut locations = Locations {
            schema: Schema::V1,
            declarations_sha256: String::new(),
            source_sha256: sha256(source.as_bytes()),
            declarations: vec![Declaration {
                span: Span { start: 9, end: 20 },
                name: Span { start: 13, end: 14 },
                target: Target::Variable {},
            }],
        };
        locations.declarations_sha256 =
            sha256(&serde_json::to_vec(&locations.declarations).unwrap());
        let rows = index(source, &description, locations.clone()).unwrap();
        assert_eq!(at(&rows, 6, 17), Some(Action::Variable("x".into())));
        assert_eq!(at(&rows, 10, 11), at(&rows, 10, 10));
        assert_eq!(at(&rows, 17, 17), None);
        for suffix in [
            "",
            "\n",
            "\r",
            "\r\n",
            " ",
            " // spare",
            "// spare",
            "\n// spare",
        ] {
            let changed = format!("{}{}", &source[..20], suffix);
            let mut inventory = locations.clone();
            inventory.source_sha256 = sha256(changed.as_bytes());
            let rows = index(&changed, &description, inventory).unwrap();
            for offset in 6..=width(&changed) {
                let expected = offset < 17
                    || (offset == 17 && (suffix.is_empty() || suffix.starts_with(['\r', '\n'])));
                assert_eq!(
                    cursor_action(&rows, offset, offset).is_some(),
                    expected,
                    "suffix {suffix:?} at {offset}"
                );
            }
            assert_eq!(cursor_action(&rows, 17, 18), None);
        }
        assert_eq!(at(&rows, 10, 18), None);
        assert_eq!(rows[0].name.text(source), Some("x"));
        assert!(index(&source.replace('\r', ""), &description, locations.clone()).is_none());
        locations.declarations[0].span.start = 4;
        assert!(index(source, &description, locations).is_none());
    }

    #[test]
    fn a_later_query_cannot_be_reassigned_to_a_comment() {
        let source = "check Safe in A
check Safe in B
// check Safe in B";
        let description = Description {
            model: "M".into(),
            fairness_groups: vec![],
            variables: vec![],
            queries: ["A", "B"]
                .map(|s| crate::state::Query {
                    expectation: None,
                    property: "Safe".into(),
                    kind: "invariant".into(),
                    scenario: s.into(),
                })
                .into(),
        };
        let query = |start| Declaration {
            span: Span {
                start,
                end: start + 15,
            },
            name: Span {
                start: start + 6,
                end: start + 10,
            },
            target: Target::Query {
                scenario: Span {
                    start: start + 14,
                    end: start + 15,
                },
            },
        };
        let mut locations = Locations {
            schema: Schema::V1,
            declarations_sha256: String::new(),
            source_sha256: sha256(source.as_bytes()),
            declarations: vec![query(0), query(16)],
        };
        locations.declarations_sha256 =
            sha256(&serde_json::to_vec(&locations.declarations).unwrap());
        let rows = index(source, &description, locations.clone()).unwrap();
        assert_eq!(
            at(&rows, 18, 18),
            Some(Action::Query("Safe".into(), "B".into()))
        );
        locations.declarations[0].span.end = 31;
        locations.declarations[1] = query(35);
        assert!(
            index(source, &description, locations).is_none(),
            "extended A captured B"
        );
    }

    #[test]
    fn longer_replacement_must_fit_and_match_the_original_token() {
        let binding = Binding {
            owner: "S".into(),
            constant: "retry".into(),
            value: Span { start: 0, end: 4 },
            current: "true".into(),
            choices: vec!["true".into(), "false".into()],
            start: 0,
            inherited_by: vec![],
        };
        let mut source = format!("true{}", " ".repeat(crate::state::SOURCE_LIMIT - 5));
        assert!(binding.permits(&source, "false"));
        assert!(!binding.permits(&source, "true"));
        assert!(!binding.permits(&source, "no"));
        assert!(!binding.permits("test", "false"));
        source.push(' ');
        assert!(!binding.permits(&source, "false"));
    }
}
