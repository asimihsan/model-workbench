use super::*;

#[test]
fn candidate_frame_is_indirect_and_production_none_builder_preserves_values() {
    assert_eq!(
        std::mem::size_of::<Option<Box<RuntimeTypes<'_>>>>(),
        std::mem::size_of::<usize>()
    );
    assert_eq!(
        std::mem::size_of::<Context<'_, Value>>(),
        std::mem::size_of::<Context<'_, Sort>>()
    );
    let declared = [Sort::Bool];
    for mode in [StorageMode::Generic, StorageMode::Auto] {
        let storage = StorageContext::new(mode);
        let cx = Context {
            constants: &[],
            current: crate::expression::Current::Slice(&[]),
            next: &[],
            bindings: vec![Value::Bool(true)],
            scope: Default::default(),
            meter: None,
            typing: None,
            runtime: storage.runtime_types(&[], &[], &[]),
            storage: Some(&storage),
        };
        assert!(cx.runtime.is_none());
        assert!(!cx.runtime_active());
        let values = cx.bindings.as_ptr();
        let cx = cx.with_binding_sorts(&declared);
        assert!(cx.runtime.is_none());
        assert_eq!(cx.bindings.as_ptr(), values);
        assert_eq!(cx.bindings, [Value::Bool(true)]);
        assert!(storage.metadata.is_none());
    }
    let candidate = StorageContext::candidate(StorageMode::Auto);
    let cx = Context {
        constants: &[],
        current: crate::expression::Current::Slice(&[]),
        next: &[],
        bindings: Vec::<Value>::new(),
        scope: Default::default(),
        meter: None,
        typing: None,
        runtime: candidate.runtime_types(&[], &[], &[]),
        storage: Some(&candidate),
    };
    assert!(cx.runtime_active());
}
