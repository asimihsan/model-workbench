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
    let cursor = &first.artifacts[1];
    let second = enumerate_instances(&document, "S", "All", Some(cursor), limit, None).unwrap();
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
        enumerate_instances(&document, "S", "LeftOnly", Some(cursor), limit, None).unwrap_err();
    assert_eq!(error.kind, DiagnosticKind::Input);
    let changed = prepare(&format!("{SOURCE}\n")).unwrap();
    assert!(enumerate_instances(&changed, "S", "All", Some(cursor), limit, None).is_err());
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

#[test]
fn artifact_cap_preflights_repeated_names_in_a_single_small_product() {
    let token = "t".repeat(16_384);
    let source = format!(
        "model LargeNames {{
            sig Key sig Token
            const value: TotalMap<Key, Token>
            predicate Choose = true
            scenario S {{ scope Key = exactly 2047 scope Token = {{{token}}} }}
            find instance Choose in S
        }}"
    );
    let document = prepare(&source).unwrap();
    let page =
        enumerate_instances(&document, "S", "Choose", None, NonZeroUsize::MIN, None).unwrap();
    assert_eq!(page.status, EnumerationStatus::Cutoff);
    assert_eq!(page.admissible_instances, 1);
    assert!(page.artifacts.is_empty());
}

#[test]
fn zero_matches_and_a_cursor_at_the_final_match_are_exhausted() {
    let document = prepare(
        "model Singleton { predicate Present = true predicate Absent = false scenario S {} find instance Present in S find instance Absent in S }",
    ).unwrap();
    let first =
        enumerate_instances(&document, "S", "Present", None, NonZeroUsize::MIN, None).unwrap();
    assert_eq!(first.status, EnumerationStatus::Exhausted);
    assert_eq!(first.artifacts.len(), 1);
    let last = enumerate_instances(
        &document,
        "S",
        "Present",
        Some(&first.artifacts[0]),
        NonZeroUsize::MIN,
        None,
    )
    .unwrap();
    let absent =
        enumerate_instances(&document, "S", "Absent", None, NonZeroUsize::MIN, None).unwrap();
    for page in [last, absent] {
        assert_eq!(page.status, EnumerationStatus::Exhausted);
        assert!(page.artifacts.is_empty());
        assert_eq!(page.admissible_instances, 1);
    }
}

#[test]
fn enumeration_requires_an_existential_structural_query() {
    let document = prepare(
        "model Arrangement {
            const ready: Bool
            invariant Valid = ready
            scenario S {}
            check Valid in S
        }",
    )
    .unwrap();
    let error = enumerate_instances(&document, "S", "Valid", None, NonZeroUsize::MIN, None)
        .expect_err("a universal arrangement check cannot be enumerated as a witness query");
    assert_eq!(error.kind, DiagnosticKind::Unsupported);
}
