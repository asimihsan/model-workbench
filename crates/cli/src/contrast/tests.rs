use super::*;
use model_workbench::{ObservedCheck, TriggerCoverage};

#[test]
fn result_diagnostics_distinguish_cutoff_from_error() {
    for (kind, line) in [
        (
            DiagnosticKind::Cutoff,
            b"baseline check=cutoff\n".as_slice(),
        ),
        (
            DiagnosticKind::Evaluation,
            b"baseline check=error\n".as_slice(),
        ),
    ] {
        let side = ContrastSide {
            scenario: "A".into(),
            origin: ContrastOrigin::Generated,
            check: Some(ObservedCheck {
                result: Err(Diagnostic {
                    kind,
                    message: "example diagnostic".into(),
                    span: None,
                }),
                trigger_coverage: TriggerCoverage::NotStarted,
                work: 1,
            }),
            trace: None,
            assumptions: None,
        };
        let mut out = Vec::new();
        render_side(&mut out, "baseline", &side).unwrap();
        assert_eq!(out, line);
    }
}
