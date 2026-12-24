//! How much type checking one source may ask for. A call's body is typed again wherever
//! it is called, so nested calls multiply. A large model is checked, and runaway nesting
//! is refused as a cutoff, not as an error in the model.

use model_workbench::{CheckReport, Diagnostic, DiagnosticKind, Outcome, check, prepare};

/// Build a shared call graph with independent controls for depth and fan-out.
fn nested_calls(levels: usize, fanout: usize) -> String {
    let functions: String = (1..=levels)
        .map(|n| {
            let calls = std::iter::repeat_n(format!("f{}(x)", n - 1), fanout)
                .collect::<Vec<_>>()
                .join(", ");
            format!("fn f{n}(x: Bool): Bool = true in {{{calls}}}\n")
        })
        .collect();
    format!(
        "model Nested {{
          var on: Bool
          fn f0(x: Bool): Bool = x or not x
          {functions}
          init {{ on }}
          action flip() when true {{ on := not on }}
          invariant Always = f{levels}(on)
          scenario Only {{}}
          check Always in Only expect holds
        }}"
    )
}

fn run(levels: usize, fanout: usize) -> Result<CheckReport, Diagnostic> {
    check(
        &prepare(&nested_calls(levels, fanout))?,
        "Only",
        "Always",
        None,
    )
}

#[test]
fn a_large_model_is_checked() {
    // 12^4 = 20,736 leaf calls.
    let report = run(4, 12).unwrap();
    assert_eq!(report.outcome, Outcome::Holds);
}

#[test]
fn a_shallow_wider_model_still_hits_the_typing_work_limit() {
    // Keep the same depth as the passing case and increase the number of calls.
    let refused = run(4, 18).unwrap_err();
    assert_eq!(refused.kind, DiagnosticKind::Cutoff, "{}", refused.message);
    assert!(
        refused.message.contains("StaticTypingLimit")
            || refused.message.contains("static typing limit exceeded"),
        "{}",
        refused.message
    );
}
