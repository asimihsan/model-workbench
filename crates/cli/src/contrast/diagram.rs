use std::path::PathBuf;

use model_workbench::{ContrastAssessment, ContrastReport, Diagnostic, MermaidOptions};

#[derive(Clone)]
pub(super) struct Output {
    pub(super) path: PathBuf,
    pub(super) options: MermaidOptions,
}

pub(super) fn save(
    output: Option<&Output>,
    report: Option<&ContrastReport>,
) -> Result<Option<PathBuf>, Diagnostic> {
    let (Some(output), Some(report)) = (output, report) else {
        return Ok(None);
    };
    if !matches!(report.assessment, Some(ContrastAssessment::Behavior(_))) {
        return Ok(None);
    }
    let diagram = model_workbench::behavior_mermaid(report, &output.options)?;
    crate::files::publish(&output.path, diagram.as_bytes())?;
    Ok(Some(output.path.clone()))
}
