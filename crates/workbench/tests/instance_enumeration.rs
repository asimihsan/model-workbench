use std::num::NonZeroUsize;

use model_workbench::{
    DiagnosticKind, EnumerationStatus, Value, decode_instance, enumerate_instances, prepare,
};

const SOURCE: &str = r"
model Pages {
  const left: Bool
  const right: Bool
  predicate All = true
  predicate LeftOnly = left
  scenario S {}
  find instance All in S
  find instance LeftOnly in S
}
";

#[test]
fn supplied_cursor_returns_the_next_distinct_labeled_configurations() {
    let document = prepare(SOURCE).unwrap();
    let limit = NonZeroUsize::new(2).unwrap();
    let first = enumerate_instances(&document, "S", "All", None, limit, None).unwrap();
    assert_eq!(first.status, EnumerationStatus::More);
    assert_eq!(first.artifacts.len(), 2);
    let cursor = decode_instance(&document, &first.artifacts[1]).unwrap();
    let second = enumerate_instances(&document, "S", "All", Some(&cursor), limit, None).unwrap();
    assert_eq!(second.status, EnumerationStatus::Exhausted);
    let pairs: Vec<_> = first
        .artifacts
        .iter()
        .chain(&second.artifacts)
        .map(|bytes| {
            let pin = decode_instance(&document, bytes).unwrap();
            (
                pin.bindings[0].value == Value::Bool(true),
                pin.bindings[1].value == Value::Bool(true),
            )
        })
        .collect();
    assert_eq!(
        pairs,
        [(false, false), (false, true), (true, false), (true, true)]
    );
    let error =
        enumerate_instances(&document, "S", "LeftOnly", Some(&cursor), limit, None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
    let changed = prepare(&format!("{SOURCE}\n")).unwrap();
    assert!(decode_instance(&changed, &first.artifacts[1]).is_err());
}

#[test]
fn page_cutoff_retains_only_complete_artifacts_and_preserves_admissibility() {
    let document = prepare(SOURCE).unwrap();
    let limit = NonZeroUsize::new(4).unwrap();
    let full = enumerate_instances(&document, "S", "All", None, limit, None).unwrap();
    assert_eq!(full.status, EnumerationStatus::Exhausted);
    assert_eq!(full.artifacts.len(), 4);
    let partial =
        enumerate_instances(&document, "S", "All", None, limit, Some(full.work - 1)).unwrap();
    assert_eq!(partial.status, EnumerationStatus::Cutoff);
    assert!(!partial.artifacts.is_empty());
    assert!(full.artifacts.starts_with(&partial.artifacts));

    let source = SOURCE.replace(
        "  predicate All",
        "  fact Impossible = false\n  predicate All",
    );
    let document = prepare(&source).unwrap();
    let absent = enumerate_instances(&document, "S", "All", None, limit, None).unwrap();
    assert_eq!(absent.status, EnumerationStatus::NoInstance);
    assert!(absent.artifacts.is_empty());
}
