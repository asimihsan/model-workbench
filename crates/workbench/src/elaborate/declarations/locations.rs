//! Read spans from the same syntax tree and associations used by describe.
mod bindings;
use super::{Node, declaration_kind, input, kids, list, query_parts};
use crate::Diagnostic;
use model_workbench_protocol::editor::{Declaration, Locations, Schema, Span, Target};
use sha2::{Digest, Sha256};

fn span(node: Node<'_>) -> Result<Span, Diagnostic> {
    let invalid = || input(node, "missing or oversized declaration location");
    let range = node.span().ok_or_else(invalid)?;
    Ok(Span {
        start: range.start.try_into().map_err(|_| invalid())?,
        end: range.end.try_into().map_err(|_| invalid())?,
    })
}

pub(crate) fn locations(
    root: Node<'_>,
    digest: &str,
    source: &str,
    include_actions: bool,
) -> Result<Locations, Diagnostic> {
    let mut declarations = Vec::new();
    for node in list(kids(root).at(2), "declarations") {
        let (name, target) = match declaration_kind(node) {
            "action" if include_actions => {
                let parts = kids(node);
                let mut assignments = Vec::new();
                let mut guard = None;
                if super::word(parts.at(3)) == "when" {
                    guard = Some(span(parts.at(4))?);
                    for (target, value) in super::super::update_writes(parts.at(5)) {
                        assignments.push(model_workbench_protocol::editor::Assignment {
                            variable: span(target)?,
                            expression: span(value)?,
                        });
                    }
                }
                (parts.at(1), Target::Action { guard, assignments })
            }
            "var" => (kids(node).at(1), Target::Variable {}),
            "invariant" => (kids(node).at(1), Target::Invariant {}),
            "find" | "check" => {
                let (property, scenario, _) = query_parts(node);
                (
                    property,
                    Target::Query {
                        scenario: span(scenario)?,
                    },
                )
            }
            _ => continue,
        };
        declarations.push(Declaration {
            span: span(node)?,
            name: span(name)?,
            target,
        });
    }
    declarations.extend(bindings::collect(root, source)?);
    declarations.sort_by_key(|row| row.span.start);
    let encoded = serde_json::to_vec(&declarations)
        .map_err(|_| input(root, "cannot encode source locations"))?;
    Ok(Locations {
        declarations_sha256: crate::lower_hex(&Sha256::digest(encoded)),
        schema: if include_actions {
            Schema::V2
        } else {
            Schema::V1
        },
        source_sha256: digest.into(),
        declarations,
    })
}
