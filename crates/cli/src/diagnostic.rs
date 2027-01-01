use model_workbench::{Diagnostic, DiagnosticKind};

pub(crate) fn input(message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::Input,
        message: message.into(),
        span: None,
    }
}
