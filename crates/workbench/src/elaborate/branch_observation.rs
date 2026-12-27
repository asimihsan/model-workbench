use super::{
    Declarations, Diagnostic, Node, QueryKind, Selection, core, lower_selected_inner, unsupported,
};

#[derive(Clone)]
pub(crate) struct BranchSite {
    pub span: std::ops::Range<usize>,
    pub arms: Option<u8>,
}

pub(crate) fn elaborate_invariant_branches(
    root: Node<'_>,
    scenario: &str,
    property: &str,
    storage: core::StorageMode,
    site: &mut BranchSite,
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
    if site.span.is_empty()
        || !expression
            .span()
            .is_some_and(|body| body.start <= site.span.start && site.span.end <= body.end)
    {
        return Err(unsupported(
            expression,
            "select an entire conditional, match, or implication within the invariant body",
        ));
    }
    lower_selected_inner(root, &declarations, selected, storage, Some(site))
}

/// A folded operand has no runtime arm to observe. Reject the selection before
/// a marker can instead make the surrounding expression evaluate that operand.
pub(super) fn reject_observed_literal_fold(
    expressions: &[core::Expr],
    enclosing: Node<'_>,
) -> Result<(), Diagnostic> {
    let mut marked = false;
    for mut expression in expressions {
        while let core::Expr::ObserveBranch(_, inner) = expression {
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
