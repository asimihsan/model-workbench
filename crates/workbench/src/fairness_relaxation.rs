use std::ops::Range;

use crate::{
    Diagnostic, DiagnosticKind, Document,
    elaborate::{Elaboration, SelectedQuery},
    prepare,
};

/// A single edit to one explicitly labeled fairness directive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FairnessRelaxation {
    Drop,
    Weaken,
}

/// Exact model source for checking and ordinary replay of a relaxation.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DerivedFairnessModel {
    pub source: String,
    pub declaring_scenario: String,
    /// Half-open byte range replaced in the original source.
    pub original_span: Range<usize>,
}

/// Derive a model from one named assumption in a declared temporal query.
/// A drop replaces its directive with a single space. A weakening replaces
/// the `strong_fair` identifier with `weak_fair`. The edit preserves every
/// byte outside that range, including the query and its expectation.
///
/// For an inherited label, the edit affects the defining scenario in the
/// derived source. A sibling inheriting from that definition can therefore
/// also see the change. The helper validates the requested query before and
/// after the edit.
pub fn derive_fairness_relaxation(
    document: &Document,
    scenario: &str,
    property: &str,
    label: &str,
    relaxation: FairnessRelaxation,
) -> Result<DerivedFairnessModel, Diagnostic> {
    prepare_relaxation(document, scenario, property, label, relaxation).map(|(model, _)| model)
}

pub(crate) fn prepare_relaxation(
    document: &Document,
    scenario: &str,
    property: &str,
    label: &str,
    relaxation: FairnessRelaxation,
) -> Result<(DerivedFairnessModel, Document), Diagnostic> {
    let (selected, sources) = Elaboration::read(document.tree.root())?
        .select_with_fairness_sources(scenario, property)?;
    let SelectedQuery::Temporal { .. } = &selected.plan else {
        return Err(Diagnostic::new(
            DiagnosticKind::Unsupported,
            "fairness relaxation requires a temporal property",
        ));
    };
    let source = sources
        .into_iter()
        .find(|source| source.label == Some(label))
        .ok_or_else(|| {
            Diagnostic::new(
                DiagnosticKind::Input,
                format!("unknown fairness assumption label {label} in scenario {scenario}"),
            )
        })?;
    let (original_span, replacement) = match relaxation {
        FairnessRelaxation::Drop => (source.span, " "),
        FairnessRelaxation::Weaken => {
            let token = source.strength_token(&selected.atoms)?;
            let span = token.span().expect("fairness identifier has source");
            if token.source_text() != Some("strong_fair") {
                return Err(Diagnostic {
                    kind: DiagnosticKind::Input,
                    message: format!("fairness assumption {label} is already weak"),
                    span: Some(span),
                });
            }
            (span, "weak_fair")
        }
    };
    let mut derived = document.tree.source().to_owned();
    derived.replace_range(original_span.clone(), replacement);

    let prepared = prepare(&derived)?;
    Elaboration::read(prepared.tree.root())?.select(
        scenario,
        property,
        crate::StorageMode::Auto,
    )?;
    Ok((
        DerivedFairnessModel {
            source: derived,
            declaring_scenario: source.scenario.to_owned(),
            original_span,
        },
        prepared,
    ))
}
