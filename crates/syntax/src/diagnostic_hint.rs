use std::ops::Range;

use crate::{bounded, grammar::Kind, lexer, syntax};

const HINT_SOURCE_LIMIT: usize = 32 * 1024;
const HINT_RECOGNITION_LIMIT: usize = 1_000_000;

/// Recognize a rejected existential binder without changing the token grammar.
/// Only suggest a replacement when bounded parsing accepts the repaired source.
pub fn existential_quantifier_hint(source: &str, rejected: &Range<usize>) -> bool {
    if source.len() > HINT_SOURCE_LIMIT || !source.contains("exists") {
        return false;
    }
    let syntax = syntax();
    let Ok(tokens) = lexer::lex(source, &syntax.terminals) else {
        return false;
    };
    let Some(quantifier) = tokens.windows(3).find_map(|window| {
        let [before, binding, domain] = window else {
            return None;
        };
        (binding.span == *rejected
            && binding.kind == Kind("id")
            && domain.kind == Kind("in")
            && &source[before.span.clone()] == "exists")
            .then_some(before.span.clone())
    }) else {
        return false;
    };
    let mut corrected = source.to_owned();
    corrected.replace_range(quantifier, "any");
    bounded::parse(syntax, &corrected, Some(HINT_RECOGNITION_LIMIT)).is_ok()
}
