//! Load and render a requested witness diagram.

use std::path::PathBuf;

use model_workbench::{self as workbench, ActionLane, Diagnostic, DiagramDetail};

use crate::{files, note};

pub(crate) struct Request {
    pub(crate) path: PathBuf,
    pub(crate) style_source: Option<PathBuf>,
    pub(crate) lanes: Vec<ActionLane>,
    pub(crate) caption: Option<String>,
    pub(crate) detail: DiagramDetail,
}

pub(crate) struct Diagram {
    pub(crate) path: PathBuf,
    pub(crate) style_source: Option<PathBuf>,
    pub(crate) options: workbench::MermaidOptions,
}

impl Request {
    pub(crate) fn load(self) -> Result<Diagram, Diagnostic> {
        let style = self
            .style_source
            .as_deref()
            .map(|path| {
                let bytes = files::diagram_style(path)?;
                workbench::decode_diagram_style(&bytes)
            })
            .transpose()?
            .unwrap_or_default();
        Ok(Diagram {
            path: self.path,
            style_source: self.style_source,
            options: workbench::MermaidOptions {
                lanes: self.lanes,
                style,
                caption: self.caption,
                detail: self.detail,
            },
        })
    }
}

impl Diagram {
    pub(crate) fn draw(&self, input: workbench::WitnessDiagramInput<'_>) -> Result<(), Diagnostic> {
        let drawn = workbench::witness_mermaid(input, &self.options);
        for action in &drawn.unused_actions {
            note(&format!(
                "style or lane action {action} matched no step of this witness"
            ));
        }
        for variable in &drawn.unknown_variables {
            note(&format!(
                "style variable {variable} is not a variable of the model"
            ));
        }
        files::publish(&self.path, drawn.text.as_bytes())
    }
}
