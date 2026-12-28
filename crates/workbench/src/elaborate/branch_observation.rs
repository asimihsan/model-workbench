use std::{collections::BTreeMap, ops::Range};

use super::{
    Declarations, Diagnostic, Node, QueryKind, Selection, core, lower_selected_inner, unsupported,
};

/// The source construct that determines the meaning of each arm index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchKind {
    Conditional,
    Match,
    Implication,
}

#[derive(Clone, Debug)]
pub(crate) struct BranchSite {
    pub span: Range<usize>,
    pub kind: BranchKind,
    pub arms: u8,
}

#[derive(Clone, Default)]
pub(crate) struct BranchSites {
    pub target: Option<Range<usize>>,
    pub sites: Vec<BranchSite>,
    body: Range<usize>,
    indices: BTreeMap<(usize, usize), usize>,
}

impl BranchSites {
    pub fn explicit(span: Range<usize>) -> Self {
        Self {
            target: Some(span),
            ..Self::default()
        }
    }

    pub fn mark(
        &mut self,
        node: Node<'_>,
        kind: BranchKind,
        arms: usize,
    ) -> Result<Option<usize>, Diagnostic> {
        let Some(span) = node.span() else {
            return Ok(None);
        };
        if span.start < self.body.start
            || span.end > self.body.end
            || self.target.as_ref().is_some_and(|target| *target != span)
        {
            return Ok(None);
        }
        if arms > u64::BITS as usize {
            return Err(unsupported(
                node,
                "branch observation supports at most 64 explicit arms",
            ));
        }
        let index = *self
            .indices
            .entry((span.start, span.end))
            .or_insert_with(|| {
                let index = self.sites.len();
                self.sites.push(BranchSite {
                    span,
                    kind,
                    arms: arms as u8,
                });
                index
            });
        Ok(Some(index))
    }
}

pub(crate) fn elaborate_invariant_branches(
    root: Node<'_>,
    scenario: &str,
    property: &str,
    storage: core::StorageMode,
    sites: &mut BranchSites,
) -> Result<Selection, Diagnostic> {
    let declarations = Declarations::read(root)?;
    let selected = declarations.select(scenario, property, None)?;
    if !matches!(selected.query_kind, QueryKind::Invariant) {
        return Err(unsupported(
            selected.property_body,
            "branch study requires a declared invariant",
        ));
    }
    let expression = selected.property_body;
    let Some(body) = expression.span() else {
        return Err(unsupported(
            expression,
            "branch observation requires source spans",
        ));
    };
    if sites.target.as_ref().is_some_and(|target| {
        target.is_empty() || target.start < body.start || body.end < target.end
    }) {
        return Err(unsupported(
            expression,
            "select an entire conditional, match, or implication within the invariant body",
        ));
    }
    sites.body = body;
    lower_selected_inner(root, &declarations, selected, storage, Some(sites))
}

/// A folded operand has no runtime arm to observe. Reject the selection before
/// a marker can instead make the surrounding expression evaluate that operand.
pub(super) fn reject_observed_literal_fold(
    expressions: &[core::Expr],
    enclosing: Node<'_>,
) -> Result<(), Diagnostic> {
    let mut marked = false;
    for mut expression in expressions {
        while let core::Expr::ObserveBranch(_, _, inner) = expression {
            marked = true;
            expression = inner;
        }
        if !matches!(expression, core::Expr::Literal(..)) {
            return Ok(());
        }
    }
    if marked {
        return Err(unsupported(
            enclosing,
            "branch study cannot observe a folded operand",
        ));
    }
    Ok(())
}
