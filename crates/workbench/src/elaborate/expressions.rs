mod calls;
mod inspection;
mod literals;
mod membership;
mod navigation;
mod variants;

use std::collections::BTreeMap;
use std::sync::Arc;

use model_workbench_core as core;
use model_workbench_syntax::Node;

use super::{
    declarations::Declarations, input, kids, name, rule, types::Ty, unsupported, unwrap_expression,
    word,
};
use crate::{Diagnostic, DiagnosticKind};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Phase {
    Static,
    State,
    Relation,
    Literal,
}

const EXPRESSION_DEPTH_LIMIT: usize = 128;

/// Every function the elaborator provides. A variant may not take one of these names.
pub(in crate::elaborate) const BUILTIN_FUNCTIONS: [&str; 19] = [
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
];
const EXPRESSION_FRAME_LIMIT: usize = 32;
pub(super) const EXPRESSION_WORK_LIMIT: usize = 100_000;

fn expression_limit(node: Node<'_>, message: &str) -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::Cutoff,
        message: message.to_owned(),
        span: node.span(),
    }
}

fn expression_work_limit(node: Node<'_>) -> Diagnostic {
    expression_limit(node, "expression elaboration work limit exceeded")
}

type Typed = (core::Expr, Ty);
type Bindings = Vec<(String, Ty)>;

#[derive(Clone)]
struct Context {
    phase: Phase,
    bindings: Bindings,
    /// Names a match arm binds to one payload value. Each records how many bindings
    /// were in scope when it was made, so a later quantifier's binder shadows it.
    fixed: Vec<Fixed>,
}

#[derive(Clone)]
struct Fixed {
    name: String,
    value: core::Expr,
    ty: Ty,
    depth: usize,
}

pub(super) struct Lowerer<'a, 'source> {
    declarations: &'a Declarations<'source>,
    atoms: &'a BTreeMap<String, Vec<String>>,
    pub constants: Bindings,
    pub variables: Bindings,
    helpers: BTreeMap<(String, Phase), (Arc<core::Expr>, Ty)>,
    visiting: Vec<String>,
    depth: usize,
    frames: usize,
    work_left: usize,
    read_capture: Option<inspection::Reads>,
    #[cfg(feature = "branch-observation-study")]
    pub(super) branch_sites: Option<super::BranchSites>,
}

impl<'a, 'source> Lowerer<'a, 'source> {
    pub fn new(
        declarations: &'a Declarations<'source>,
        atoms: &'a BTreeMap<String, Vec<String>>,
        include_behavior: bool,
    ) -> Result<Self, Diagnostic> {
        Self::with_types(declarations, atoms, include_behavior, |_, ty| {
            declarations.ty(ty)
        })
    }

    pub(super) fn with_types(
        declarations: &'a Declarations<'source>,
        atoms: &'a BTreeMap<String, Vec<String>>,
        include_behavior: bool,
        mut resolve: impl FnMut(Node<'source>, Node<'source>) -> Result<Ty, Diagnostic>,
    ) -> Result<Self, Diagnostic> {
        let mut typed = |list: &[(Node<'source>, Node<'source>)]| -> Result<Bindings, Diagnostic> {
            list.iter()
                .map(|&(label, ty)| {
                    let ty = resolve(label, ty)?;
                    Ok((word(label).to_owned(), ty))
                })
                .collect()
        };
        Ok(Self {
            declarations,
            atoms,
            constants: typed(&declarations.constants)?,
            variables: if include_behavior {
                typed(&declarations.variables)?
            } else {
                Vec::new()
            },
            helpers: BTreeMap::new(),
            visiting: Vec::new(),
            depth: 0,
            frames: 0,
            work_left: EXPRESSION_WORK_LIMIT,
            read_capture: None,
            #[cfg(feature = "branch-observation-study")]
            branch_sites: None,
        })
    }

    #[cfg(feature = "branch-observation-study")]
    fn select_branch_arms(
        &mut self,
        node: Node<'_>,
        kind: super::BranchKind,
        arms: usize,
    ) -> Result<Option<usize>, Diagnostic> {
        if let Some(sites) = self.branch_sites.as_mut() {
            sites.mark(node, kind, arms)
        } else {
            Ok(None)
        }
    }

    pub fn parameters(&self, node: Node<'_>) -> Result<Bindings, Diagnostic> {
        match kids(node).first() {
            Some(fields) => self.declarations.field_types(fields, "fields"),
            None => Ok(Vec::new()),
        }
    }

    pub fn in_phase(
        &mut self,
        phase: Phase,
        bindings: &[(String, Ty)],
        node: Node<'_>,
        expected: &Ty,
    ) -> Result<core::Expr, Diagnostic> {
        self.lower(
            node,
            Some(expected),
            &Context {
                phase,
                bindings: bindings.to_vec(),
                fixed: Vec::new(),
            },
        )
        .map(|(expr, _)| expr)
    }

    pub fn validate_helpers(&mut self) -> Result<(), Diagnostic> {
        for (label, &node) in &self.declarations.helpers {
            self.helper(label, node, Phase::Relation)?;
        }
        Ok(())
    }

    fn lower(
        &mut self,
        mut node: Node<'_>,
        expected: Option<&Ty>,
        cx: &Context,
    ) -> Result<Typed, Diagnostic> {
        let mut depth = 0;
        loop {
            if self.work_left == 0 {
                return Err(expression_work_limit(node));
            }
            if self.depth + depth == EXPRESSION_DEPTH_LIMIT {
                return Err(expression_limit(
                    node,
                    "expression elaboration nesting depth limit exceeded",
                ));
            }
            if self.frames == EXPRESSION_FRAME_LIMIT {
                return Err(expression_limit(
                    node,
                    "expression elaboration active-frame limit exceeded",
                ));
            }
            self.work_left -= 1;
            depth += 1;
            match unwrap_expression(node) {
                Some(inner) => node = inner,
                None => break,
            }
        }
        self.depth += depth;
        self.frames += 1;
        let result = self.lower_inner(node, expected, cx);
        self.frames -= 1;
        self.depth -= depth;
        result
    }

    fn lower_inner(
        &mut self,
        node: Node<'_>,
        expected: Option<&Ty>,
        cx: &Context,
    ) -> Result<Typed, Diagnostic> {
        use core::Expr as E;
        let p = kids(node);
        let result = match (name(node), p.len()) {
            ("expr", 5) => {
                let [quantifier, binder, _, domain, body] = p.exact().expect("matched child count");
                self.quantify(word(quantifier), binder, domain, body, expected, cx)
            }
            ("expr", 6) => {
                let [_, cond, _, yes, _, no] = p.exact().expect("matched child count");
                let cond = self.lower(cond, Some(&Ty::Bool), cx)?.0;
                let (yes, no, ty) = self.pair(yes, no, expected, cx)?;
                #[cfg(feature = "branch-observation-study")]
                let (yes, no) = if let Some(site) =
                    self.select_branch_arms(node, super::BranchKind::Conditional, 2)?
                {
                    (
                        E::ObserveBranch(site, 0, Box::new(yes)),
                        E::ObserveBranch(site, 1, Box::new(no)),
                    )
                } else {
                    (yes, no)
                };
                Ok((E::If(Box::new(cond), Box::new(yes), Box::new(no)), ty))
            }
            ("comparison", 3) if word(p.at(1)) == "is" => {
                let [value, _, variant] = p.exact().expect("matched child count");
                self.is_variant(value, variant, cx)
            }
            ("implies", 3) => {
                let [antecedent, _, consequence] = p.exact().expect("matched child count");
                let (antecedent, consequence, _) =
                    self.pair(antecedent, consequence, Some(&Ty::Bool), cx)?;
                #[cfg(feature = "branch-observation-study")]
                let antecedent = if let Some(site) =
                    self.select_branch_arms(node, super::BranchKind::Implication, 2)?
                {
                    E::ObserveCondition(site, Box::new(antecedent))
                } else {
                    antecedent
                };
                Ok((
                    E::Or(vec![E::Not(Box::new(antecedent)), consequence]),
                    Ty::Bool,
                ))
            }
            ("disjunction" | "conjunction" | "comparison" | "union", 3) => {
                let [a, op, b] = p.exact().expect("matched child count");
                self.binary(word(op), a, b, expected, cx)
            }
            ("prefix", 2) => {
                let [_, body] = p.exact().expect("matched child count");
                let body = self.lower(body, Some(&Ty::Bool), cx)?.0;
                Ok((E::Not(Box::new(body)), Ty::Bool))
            }
            ("postfix", 2) if name(p.at(1)) == "arguments" => {
                let [target, args] = p.exact().expect("matched child count");
                self.call(target, args, expected, cx)
            }
            ("postfix", 2) => {
                let [target, key] = p.exact().expect("matched child count");
                let (map, ty) = self.lower(target, None, cx)?;
                let Ty::Map(key_ty, value_ty) = ty else {
                    return Err(input(target, "expected a total map"));
                };
                let (key, _) = self.lower(key, Some(&key_ty), cx)?;
                Ok((E::Get(Box::new(map), Box::new(key)), *value_ty))
            }
            ("postfix", 3) => {
                let [left, _, field] = p.exact().expect("matched child count");
                self.select_field_or_join(left, field, cx)
            }
            ("atom", _) => self.atom(node, expected, cx),
            ("id" | "reachable", 0) => self.identifier(node, false, expected, cx),
            (_, 1) => self.lower(p.at(0), expected, cx),
            _ => Err(input(node, "unsupported expression syntax")),
        }?;
        if let Some(wanted) = expected
            && wanted != &result.1
        {
            return Err(input(
                node,
                format!("expected {wanted:?}, found {:?}", result.1),
            ));
        }
        result.1.check_shape(node)?;
        Ok(result)
    }

    fn pair(
        &mut self,
        a: Node<'_>,
        b: Node<'_>,
        expected: Option<&Ty>,
        cx: &Context,
    ) -> Result<(core::Expr, core::Expr, Ty), Diagnostic> {
        match self.lower(a, expected, cx) {
            Ok((a, ty)) => Ok((a, self.lower(b, Some(&ty), cx)?.0, ty)),
            Err(first) if expected.is_none() && first.kind != DiagnosticKind::Cutoff => {
                match self.lower(b, None, cx) {
                    Ok((b, ty)) => Ok((self.lower(a, Some(&ty), cx)?.0, b, ty)),
                    Err(second) if second.kind == DiagnosticKind::Cutoff => Err(second),
                    Err(_) => Err(first),
                }
            }
            Err(error) => Err(error),
        }
    }

    fn binary(
        &mut self,
        op: &str,
        a: Node<'_>,
        b: Node<'_>,
        expected: Option<&Ty>,
        cx: &Context,
    ) -> Result<Typed, Diagnostic> {
        use core::Expr as E;
        match op {
            "and" | "or" => {
                let (a, b, _) = self.pair(a, b, Some(&Ty::Bool), cx)?;
                let expr = if op == "and" {
                    E::And(vec![a, b])
                } else {
                    E::Or(vec![a, b])
                };
                Ok((expr, Ty::Bool))
            }
            "==" | "!=" | "<" => {
                let hint = (op == "<").then_some(&Ty::Nat);
                let (a, b, _) = self.pair(a, b, hint, cx)?;
                let result = if op == "<" {
                    E::Less(Box::new(a), Box::new(b))
                } else {
                    E::Eq(Box::new(a), Box::new(b))
                };
                Ok((
                    if op == "!=" {
                        E::Not(Box::new(result))
                    } else {
                        result
                    },
                    Ty::Bool,
                ))
            }
            "union" => {
                let (left, right, ty) = self.pair(a, b, expected, cx)?;
                if !matches!(ty, Ty::Set(_)) {
                    return Err(input(a, "union requires two sets"));
                }
                Ok((E::Union(Box::new(left), Box::new(right)), ty))
            }
            "in" => self.membership(a, b, cx),
            _ => Err(input(a, format!("unknown operator {op}"))),
        }
    }

    fn quantify(
        &mut self,
        quantifier: &str,
        binder: Node<'_>,
        domain: Node<'_>,
        body: Node<'_>,
        expected: Option<&Ty>,
        cx: &Context,
    ) -> Result<Typed, Diagnostic> {
        use core::Expr as E;
        let named = self.type_domain(domain, cx);
        let (collection, item) = if let Some(ty) = named {
            (None, ty)
        } else {
            let (expr, ty) = self.lower(domain, None, cx)?;
            let Ty::Set(item) = ty else {
                return Err(input(domain, "quantifier requires a type or set domain"));
            };
            (Some(expr), *item)
        };
        let mut nested = cx.clone();
        nested
            .bindings
            .push((word(binder).to_owned(), item.clone()));
        if quantifier == "map" {
            if collection.is_some() {
                return Err(unsupported(
                    domain,
                    "total map construction requires a named type domain",
                ));
            }
            let wanted = match expected {
                Some(Ty::Map(_, value)) => Some(value.as_ref()),
                _ => None,
            };
            let (body, value_ty) = self.lower(body, wanted, &nested)?;
            return Ok((
                E::Tabulate(item.sort(self.atoms), Box::new(body)),
                Ty::Map(Box::new(item), Box::new(value_ty)),
            ));
        }
        let body = Box::new(self.lower(body, Some(&Ty::Bool), &nested)?.0);
        let result = match (quantifier, collection) {
            ("all", None) => E::All(item.sort(self.atoms), body),
            ("any", None) => E::Any(item.sort(self.atoms), body),
            ("all", Some(set)) => E::AllIn(Box::new(set), body),
            ("any", Some(set)) => E::AnyIn(Box::new(set), body),
            _ => return Err(input(binder, "invalid quantifier")),
        };
        Ok((result, Ty::Bool))
    }

    fn type_domain(&self, node: Node<'_>, cx: &Context) -> Option<Ty> {
        let label = bare_word(node)?;
        if cx
            .bindings
            .iter()
            .chain(&self.constants)
            .chain(&self.variables)
            .any(|(candidate, _)| candidate == label)
            || self
                .declarations
                .variables
                .iter()
                .any(|(node, _)| word(*node) == label)
            || self.declarations.helpers.contains_key(label)
        {
            return None;
        }
        if cx.fixed.iter().any(|fixed| fixed.name == label) {
            return None;
        }
        if label == "Bool" {
            return Some(Ty::Bool);
        }
        self.atoms
            .contains_key(label)
            .then(|| Ty::Atom(label.to_owned()))
    }

    fn identifier(
        &mut self,
        node: Node<'_>,
        prime: bool,
        expected: Option<&Ty>,
        cx: &Context,
    ) -> Result<Typed, Diagnostic> {
        use core::{Expr as E, Read};
        let label = word(node);
        if cx.phase != Phase::Literal && !prime {
            let bound = cx
                .bindings
                .iter()
                .enumerate()
                .rev()
                .find(|(_, (name, _))| name == label);
            let fixed = cx.fixed.iter().rev().find(|fixed| fixed.name == label);
            match (bound, fixed) {
                (Some((index, _)), Some(fixed)) if fixed.depth > index => {
                    return Ok((fixed.value.clone(), fixed.ty.clone()));
                }
                (None, Some(fixed)) => return Ok((fixed.value.clone(), fixed.ty.clone())),
                (Some((index, (_, ty))), _) => {
                    return Ok((E::Read(Read::Binding(index)), ty.clone()));
                }
                (None, None) => {}
            }
            if let Some((index, (_, ty))) = self
                .constants
                .iter()
                .enumerate()
                .find(|(_, (name, _))| name == label)
            {
                let ty = ty.clone();
                let read = Read::Constant(index);
                self.record_read(read);
                return Ok((E::Read(read), ty));
            }
        }
        if cx.phase == Phase::Static
            && self
                .declarations
                .variables
                .iter()
                .any(|(node, _)| word(*node) == label)
        {
            return Err(input(
                node,
                format!("state variable {label} is unavailable in a static expression"),
            ));
        }
        if cx.phase != Phase::Literal {
            if let Some((index, (_, ty))) = self
                .variables
                .iter()
                .enumerate()
                .find(|(_, (name, _))| name == label)
            {
                let read = match (cx.phase, prime) {
                    (Phase::State | Phase::Relation, false) => Read::Current(index),
                    (Phase::Relation, true) => Read::Next(index),
                    (_, false) => {
                        return Err(input(
                            node,
                            format!("state variable {label} is unavailable in a static expression"),
                        ));
                    }
                    (_, true) => {
                        return Err(input(
                            node,
                            format!(
                                "next-state variable {label}' is available in relational actions and action invariants"
                            ),
                        ));
                    }
                };
                let ty = ty.clone();
                self.record_read(read);
                return Ok((E::Read(read), ty));
            }
            if !prime && let Some(helper) = self.declarations.helpers.get(label).copied() {
                if word(kids(helper).at(0)) == "predicate" {
                    let (body, ty) = self.helper(label, helper, cx.phase)?;
                    return Ok((E::Call(Vec::new(), body), ty));
                }
                return Err(input(node, format!("function {label} requires a call")));
            }
        }
        if prime {
            return Err(input(
                node,
                format!("unknown primed state variable {label}"),
            ));
        }
        self.atom_value(node, expected)
    }
}

fn bare_word(mut node: Node<'_>) -> Option<&str> {
    loop {
        match (name(node), kids(node).is_empty(), kids(node).exact()) {
            ("id" | "reachable", true, _) => return Some(word(node)),
            ("atom", _, Some([child])) if matches!(name(child), "id" | "reachable") => node = child,
            (
                "expr" | "implies" | "disjunction" | "conjunction" | "comparison" | "union"
                | "prefix" | "postfix",
                _,
                Some([child]),
            ) => node = child,
            _ => return None,
        }
    }
}
