//! Enums whose variants carry payloads, flattened to atom domains before the core.
//!
//! `enum Cursor { NoCursor, At(Pos) }` becomes the atom sort
//! `{NoCursor, At(P0), At(P1), At(P2)}`: variants in declaration order, and a
//! variant's payloads in mixed-radix order with the last field varying fastest. An
//! atom's name is its canonical spelling, so reports, traces and configurations need no
//! new kind of value.

use std::collections::{BTreeMap, BTreeSet};

use model_workbench_syntax::Node;

use super::{input, kids, list, word};
use crate::{Diagnostic, DiagnosticKind};

/// The most values one enum may have once its payloads are flattened.
pub(super) const ENUM_DOMAIN_LIMIT: usize = 4_096;

/// A payload field's type: `Bool` or an enum, never a signature, so an enum's domain
/// follows its declaration and not a scenario.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Bool,
    Enum(String),
}

pub(super) struct Variant<'a> {
    pub name: &'a str,
    pub node: Node<'a>,
    pub fields: Vec<Field>,
    /// Index of the variant's first atom in the enum's domain.
    pub first: usize,
    /// Number of atoms the variant contributes: the product of its fields' sizes.
    pub count: usize,
}

pub(super) struct EnumShape<'a> {
    pub atoms: Vec<String>,
    pub variants: Vec<Variant<'a>>,
}

impl<'a> EnumShape<'a> {
    pub fn variant(&self, name: &str) -> Option<&Variant<'a>> {
        self.variants.iter().find(|variant| variant.name == name)
    }
}

/// Flatten every enum, in dependency order. `declared` maps each enum's name to its
/// `variants` node; `types` says which other names are types, for diagnostics.
pub(super) fn flatten<'a>(
    declared: &BTreeMap<&'a str, Node<'a>>,
    is_signature: impl Fn(&str) -> bool,
) -> Result<BTreeMap<&'a str, EnumShape<'a>>, Diagnostic> {
    let mut shapes = BTreeMap::new();
    for name in declared.keys() {
        let mut visiting = Vec::new();
        build(name, declared, &is_signature, &mut shapes, &mut visiting)?;
    }
    Ok(shapes)
}

fn build<'a>(
    name: &'a str,
    declared: &BTreeMap<&'a str, Node<'a>>,
    is_signature: &impl Fn(&str) -> bool,
    shapes: &mut BTreeMap<&'a str, EnumShape<'a>>,
    visiting: &mut Vec<&'a str>,
) -> Result<(), Diagnostic> {
    if shapes.contains_key(name) {
        return Ok(());
    }
    let node = declared[name];
    visiting.push(name);
    let mut seen = BTreeSet::new();
    let mut variants = Vec::new();
    let mut first = 0usize;
    for variant in list(node, "variants") {
        let parts = kids(variant);
        let label = parts.at(0);
        if !seen.insert(word(label)) {
            return Err(input(label, format!("duplicate variant {}", word(label))));
        }
        let mut fields = Vec::new();
        if let Some(types) = parts.get(1) {
            for ty in list(types, "field_types") {
                let [id] = kids(ty).exact().ok_or_else(|| {
                    input(ty, "a payload field is Bool or an enum, not a generic type")
                })?;
                let field = word(id);
                if field == "Bool" {
                    fields.push(Field::Bool);
                } else if declared.contains_key(field) {
                    if visiting.contains(&field) {
                        let mut cycle: Vec<&str> = visiting
                            [visiting.iter().position(|n| *n == field).unwrap_or(0)..]
                            .to_vec();
                        cycle.push(field);
                        return Err(input(
                            id,
                            format!("enum {field} contains itself: {}", cycle.join(" -> ")),
                        ));
                    }
                    build(field, declared, is_signature, shapes, visiting)?;
                    fields.push(Field::Enum(field.to_owned()));
                } else if is_signature(field) {
                    return Err(input(
                        id,
                        format!(
                            "payload field {field} is a signature; its atoms depend on the scenario, so a payload may be Bool or an enum"
                        ),
                    ));
                } else {
                    return Err(input(
                        id,
                        format!("payload field {field} must be Bool or an enum"),
                    ));
                }
            }
        }
        let count = fields.iter().try_fold(1usize, |product, field| {
            product.checked_mul(field_size(field, shapes))
        });
        let next = count.and_then(|count| first.checked_add(count).map(|next| (count, next)));
        let Some((count, next)) = next.filter(|(_, next)| *next <= ENUM_DOMAIN_LIMIT) else {
            return Err(Diagnostic {
                kind: DiagnosticKind::Unsupported,
                message: format!("enum {name} has more than {ENUM_DOMAIN_LIMIT} values"),
                span: declared[name].span(),
            });
        };
        variants.push(Variant {
            name: word(label),
            node: label,
            fields,
            first,
            count,
        });
        first = next;
    }
    let mut atoms = Vec::with_capacity(first);
    for variant in &variants {
        if variant.fields.is_empty() {
            atoms.push(variant.name.to_owned());
            continue;
        }
        for ordinal in 0..variant.count {
            let values = digits(&variant.fields, ordinal, shapes)
                .into_iter()
                .zip(&variant.fields)
                .map(|(digit, field)| field_value(field, digit, shapes))
                .collect::<Vec<_>>();
            atoms.push(format!("{}({})", variant.name, values.join(", ")));
        }
    }
    visiting.pop();
    shapes.insert(name, EnumShape { atoms, variants });
    Ok(())
}

pub(super) fn field_size(field: &Field, shapes: &BTreeMap<&str, EnumShape<'_>>) -> usize {
    match field {
        Field::Bool => 2,
        Field::Enum(name) => shapes[name.as_str()].atoms.len(),
    }
}

fn field_value(field: &Field, digit: usize, shapes: &BTreeMap<&str, EnumShape<'_>>) -> String {
    match field {
        Field::Bool => (digit == 1).to_string(),
        Field::Enum(name) => shapes[name.as_str()].atoms[digit].clone(),
    }
}

/// The field ordinals of a variant's `ordinal`-th atom, last field fastest.
pub(super) fn digits(
    fields: &[Field],
    mut ordinal: usize,
    shapes: &BTreeMap<&str, EnumShape<'_>>,
) -> Vec<usize> {
    let mut digits = vec![0; fields.len()];
    for (index, field) in fields.iter().enumerate().rev() {
        let size = field_size(field, shapes);
        digits[index] = ordinal % size;
        ordinal /= size;
    }
    digits
}

/// The ordinal of the atom whose fields have these ordinals.
pub(super) fn ordinal(
    fields: &[Field],
    digits: &[usize],
    shapes: &BTreeMap<&str, EnumShape<'_>>,
) -> usize {
    fields.iter().zip(digits).fold(0, |total, (field, digit)| {
        total * field_size(field, shapes) + digit
    })
}
