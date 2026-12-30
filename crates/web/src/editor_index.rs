//! Translate a checked declaration inventory to CodeMirror positions once per source.
use crate::{artifact_digest::sha256, state::Description};
use model_workbench_protocol::editor::{Locations, Span, Target};
use std::{collections::BTreeSet, ops::Range};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Variable(String),
    Query(String, String),
    Invariant(String),
}

#[derive(Debug)]
pub(crate) struct Row {
    pub action: Action,
    pub name: Span,
    pub editor: Range<u32>,
}

fn width(text: &str) -> u32 {
    // A CRLF occupies one CodeMirror line break. A lone CR is also one.
    (text.encode_utf16().count() - text.matches("\r\n").count()) as u32
}

pub(crate) fn index(
    source: &str,
    description: &Description,
    locations: Locations,
) -> Option<Vec<Row>> {
    if sha256(source.as_bytes()) != locations.source_sha256 {
        return None;
    }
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
        let action = match d.target {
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
        let start = position + width(gap);
        position = start + width(text);
        byte = d.span.end as usize;
        rows.push(Row {
            action,
            name: d.name,
            editor: start..position,
        });
    }
    (queries.next().is_none() && variables.next().is_none()).then_some(rows)
}

pub(crate) fn at(rows: &[Row], from: u32, to: u32) -> Option<Action> {
    let row = rows.get(rows.partition_point(|row| row.editor.end <= from))?;
    (row.editor.contains(&from) && from <= to && to <= row.editor.end).then(|| row.action.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use model_workbench_protocol::editor::{Declaration, Schema};
    #[test]
    fn exact_utf8_ranges_map_to_normalized_selection_only() {
        let source = "// 📫\r\nvar x: Bool\r\n";
        let description = Description {
            model: "M".into(),
            variables: vec!["x".into()],
            queries: vec![],
        };
        let mut locations = Locations {
            schema: Schema::V1,
            source_sha256: sha256(source.as_bytes()),
            declarations: vec![Declaration {
                span: Span { start: 9, end: 20 },
                name: Span { start: 13, end: 14 },
                target: Target::Variable {},
            }],
        };
        let rows = index(source, &description, locations.clone()).unwrap();
        assert_eq!(at(&rows, 6, 17), Some(Action::Variable("x".into())));
        assert_eq!(at(&rows, 10, 11), at(&rows, 10, 10));
        assert_eq!(at(&rows, 17, 17), None);
        assert_eq!(at(&rows, 10, 18), None);
        assert_eq!(rows[0].name.text(source), Some("x"));
        assert!(index(&source.replace('\r', ""), &description, locations.clone()).is_none());
        locations.declarations[0].span.start = 4;
        assert!(index(source, &description, locations).is_none());
    }
}
