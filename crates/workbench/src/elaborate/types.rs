use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use model_workbench_core as core;
use model_workbench_syntax::Node;

use super::{
    declarations::{Declarations, Nominal, unique},
    input, kids, list, portable_nat, word,
};
use crate::{Diagnostic, DiagnosticKind};

// Record aliases are compact in source but duplicate their field types in the
// checker representation. Charge each expanded component before creating it.
pub(super) const TYPE_EXPANSION_LIMIT: usize = 4_096;
// Keep typed values within the replay reader's JSON nesting limit.
const TYPE_DEPTH_LIMIT: usize = 32;

pub(super) struct ObservationTypeBudget {
    nodes: usize,
    name_bytes: usize,
}

impl ObservationTypeBudget {
    pub(super) fn new() -> Self {
        Self {
            nodes: 65_536,
            name_bytes: 256 * 1024,
        }
    }

    fn charge_node(&mut self, node: Node<'_>) -> Result<(), Diagnostic> {
        self.nodes = self.nodes.checked_sub(1).ok_or_else(|| Diagnostic {
            kind: DiagnosticKind::Cutoff,
            message: "type inventory exceeds 65536 expanded nodes".to_owned(),
            span: node.span(),
        })?;
        Ok(())
    }

    pub(super) fn charge_name(&mut self, node: Node<'_>) -> Result<(), Diagnostic> {
        self.name_bytes = self
            .name_bytes
            .checked_sub(word(node).len())
            .ok_or_else(|| Diagnostic {
                kind: DiagnosticKind::Cutoff,
                message: "type inventory exceeds 262144 expanded name bytes".to_owned(),
                span: node.span(),
            })?;
        Ok(())
    }
}

struct Shape<'a> {
    active: Vec<String>,
    remaining: usize,
    depth: usize,
    observation_budget: Option<&'a mut ObservationTypeBudget>,
}

impl Shape<'_> {
    fn new() -> Self {
        Self {
            active: Vec::new(),
            remaining: TYPE_EXPANSION_LIMIT,
            depth: 0,
            observation_budget: None,
        }
    }

    fn charge(&mut self, node: Node<'_>) -> Result<(), Diagnostic> {
        let Some(remaining) = self.remaining.checked_sub(1) else {
            return Err(expansion_error(node));
        };
        self.remaining = remaining;
        self.charge_inventory_node(node)
    }

    fn charge_inventory_node(&mut self, node: Node<'_>) -> Result<(), Diagnostic> {
        if let Some(budget) = &mut self.observation_budget {
            budget.charge_node(node)?;
        }
        Ok(())
    }

    fn charge_name(&mut self, node: Node<'_>) -> Result<(), Diagnostic> {
        if let Some(budget) = &mut self.observation_budget {
            budget.charge_name(node)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Ty {
    Bool,
    Nat,
    Atom(String),
    Record(String, Vec<(String, Ty)>),
    Tuple(Vec<Ty>),
    Set(Box<Ty>),
    Seq(Box<Ty>, usize),
    Map(Box<Ty>, Box<Ty>),
}

impl Ty {
    pub(super) fn check_shape(&self, node: Node<'_>) -> Result<(), Diagnostic> {
        self.checked_nodes(node).map(|_| ())
    }

    pub(super) fn checked_nodes(&self, node: Node<'_>) -> Result<usize, Diagnostic> {
        if matches!(self, Self::Bool | Self::Nat | Self::Atom(_)) {
            return Ok(1);
        }
        let mut remaining = Shape::new();
        let mut pending = vec![(self, 1)];
        while let Some((ty, depth)) = pending.pop() {
            if depth > TYPE_DEPTH_LIMIT {
                return Err(depth_error(node));
            }
            remaining.charge(node)?;
            let next = depth + 1;
            match ty {
                Self::Bool | Self::Nat | Self::Atom(_) => {}
                Self::Record(_, fields) => pending.extend(fields.iter().map(|(_, ty)| (ty, next))),
                Self::Tuple(fields) => pending.extend(fields.iter().map(|ty| (ty, next))),
                Self::Map(key, value) => {
                    pending.extend([(key.as_ref(), next), (value.as_ref(), next)])
                }
                Self::Set(item) | Self::Seq(item, _) => pending.push((item, next)),
            }
        }
        Ok(TYPE_EXPANSION_LIMIT - remaining.remaining)
    }

    pub fn sort(&self, atoms: &BTreeMap<String, Vec<String>>) -> core::Sort {
        match self {
            Self::Bool => core::Sort::Bool,
            Self::Nat => core::Sort::Nat,
            Self::Atom(name) => core::Sort::Atom {
                name: Arc::from(name.as_str()),
                size: atoms[name].len(),
            },
            Self::Record(_, fields) => {
                core::Sort::Record(fields.iter().map(|(_, ty)| ty.sort(atoms)).collect())
            }
            Self::Tuple(fields) => {
                core::Sort::Record(fields.iter().map(|ty| ty.sort(atoms)).collect())
            }
            Self::Set(item) => core::Sort::Set(Box::new(item.sort(atoms))),
            Self::Seq(item, cap) => core::Sort::Seq(Box::new(item.sort(atoms)), *cap),
            Self::Map(key, item) => {
                core::Sort::Map(Box::new(key.sort(atoms)), Box::new(item.sort(atoms)))
            }
        }
    }
}

impl Declarations<'_> {
    pub fn ty(&self, node: Node<'_>) -> Result<Ty, Diagnostic> {
        check_depth(node, self.resolve(node, &mut Shape::new())?)
    }

    pub(super) fn observation_ty(
        &self,
        node: Node<'_>,
        budget: &mut ObservationTypeBudget,
    ) -> Result<Ty, Diagnostic> {
        let mut shape = Shape {
            observation_budget: Some(budget),
            ..Shape::new()
        };
        check_depth(node, self.resolve(node, &mut shape)?)
    }

    pub fn field_types(
        &self,
        fields: Node<'_>,
        list_name: &str,
    ) -> Result<Vec<(String, Ty)>, Diagnostic> {
        let resolved = self.fields(fields, list_name, &mut Shape::new())?;
        for (_, ty) in &resolved {
            ty.check_shape(fields)?;
        }
        Ok(resolved)
    }

    fn fields(
        &self,
        mut node: Node<'_>,
        list_name: &str,
        shape: &mut Shape<'_>,
    ) -> Result<Vec<(String, Ty)>, Diagnostic> {
        let mut fields = Vec::new();
        let mut seen = BTreeSet::new();
        loop {
            let parts = kids(node);
            unique(&mut seen, parts.at(0))?;
            shape.charge_name(parts.at(0))?;
            fields.push((
                word(parts.at(0)).to_owned(),
                self.resolve(parts.at(1), shape)?,
            ));
            match parts.get(2) {
                Some(next) if super::name(next) == list_name => node = next,
                _ => return Ok(fields),
            }
        }
    }

    fn resolve(&self, node: Node<'_>, shape: &mut Shape<'_>) -> Result<Ty, Diagnostic> {
        if shape.depth == TYPE_DEPTH_LIMIT {
            return Err(depth_error(node));
        }
        shape.charge(node)?;
        shape.depth += 1;
        let result = self.resolve_inner(node, shape);
        shape.depth -= 1;
        result
    }

    fn resolve_inner(&self, node: Node<'_>, shape: &mut Shape<'_>) -> Result<Ty, Diagnostic> {
        let parts = kids(node);
        let label = word(parts.at(0));
        if parts.len() == 1 {
            return match label {
                "Bool" => Ok(Ty::Bool),
                "Nat" => Ok(Ty::Nat),
                _ => self.nominal(parts.at(0), label, shape),
            };
        }
        let args = list(parts.at(2), "type_args");
        let ty = |arg: Node<'_>, shape: &mut Shape| {
            let child = kids(arg).at(0);
            if super::name(child) != "type" {
                return Err(input(child, "expected a type argument"));
            }
            self.resolve(child, shape)
        };
        match (label, args.as_slice()) {
            ("Set", &[item]) => Ok(Ty::Set(Box::new(ty(item, shape)?))),
            ("TotalMap", &[key, item]) => Ok(Ty::Map(
                Box::new(ty(key, shape)?),
                Box::new(ty(item, shape)?),
            )),
            ("Seq", &[item, cap]) => {
                let number = kids(cap).at(0);
                if super::name(number) != "number" {
                    return Err(input(number, "sequence capacity must be a natural literal"));
                }
                let cap = portable_nat(number, "sequence capacity is out of range")?;
                Ok(Ty::Seq(Box::new(ty(item, shape)?), cap))
            }
            ("Rel", items) if items.len() >= 2 => {
                // Relations add a tuple node that has no separate source type node.
                shape.charge_inventory_node(node)?;
                Ok(Ty::Set(Box::new(Ty::Tuple(
                    items
                        .iter()
                        .map(|item| ty(*item, shape))
                        .collect::<Result<_, _>>()?,
                ))))
            }
            _ => Err(input(
                node,
                format!("invalid type constructor {label} or argument count"),
            )),
        }
    }

    pub fn record(&self, node: Node<'_>) -> Result<Ty, Diagnostic> {
        let ty = self.nominal(node, word(node), &mut Shape::new())?;
        if matches!(ty, Ty::Record(..)) {
            check_depth(node, ty)
        } else {
            Err(input(node, "expected a record type"))
        }
    }

    fn nominal(
        &self,
        node: Node<'_>,
        label: &str,
        shape: &mut Shape<'_>,
    ) -> Result<Ty, Diagnostic> {
        match self.types.get(label) {
            Some(Nominal::Signature | Nominal::Enumeration(_)) => {
                shape.charge_name(node)?;
                Ok(Ty::Atom(label.to_owned()))
            }
            Some(Nominal::Record(fields)) => {
                if shape.active.iter().any(|name| name == label) {
                    return Err(input(node, format!("recursive record type {label}")));
                }
                shape.charge_name(node)?;
                shape.active.push(label.to_owned());
                let resolved = self.fields(*fields, "record_fields", shape);
                shape.active.pop();
                Ok(Ty::Record(label.to_owned(), resolved?))
            }
            None => Err(input(node, format!("unknown type {label}"))),
        }
    }
}

fn check_depth(node: Node<'_>, ty: Ty) -> Result<Ty, Diagnostic> {
    ty.check_shape(node)?;
    Ok(ty)
}

fn depth_error(node: Node<'_>) -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::Cutoff,
        message: format!("type nesting exceeds {TYPE_DEPTH_LIMIT} levels"),
        span: node.span(),
    }
}

pub(super) fn expansion_error(node: Node<'_>) -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::Cutoff,
        message: format!("type expansion exceeds {TYPE_EXPANSION_LIMIT} components"),
        span: node.span(),
    }
}
