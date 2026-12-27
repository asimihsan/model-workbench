use super::{
    Declarations, Diagnostic, Node, QueryKind, Selection, core, lower_selected_inner, unsupported,
    unwrap_expression,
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
    let mut expression = selected.property_body;
    while let Some(child) = unwrap_expression(expression) {
        expression = child;
    }
    if expression.span().as_ref() != Some(&site.span) {
        return Err(unsupported(
            expression,
            "select the entire outer conditional or match",
        ));
    }
    lower_selected_inner(root, &declarations, selected, storage, Some(site))
}
