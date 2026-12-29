use std::ops::Range;

use crate::{bounded, grammar::Kind, lexer, syntax};

const HINT_SOURCE_LIMIT: usize = 32 * 1024;
const HINT_RECOGNITION_LIMIT: usize = 1_000_000;
const MAX_REPLACEMENTS: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyntaxHint {
    ExistentialQuantifier,
    ReservedIdentifier,
    ActionGuard,
}

/// Recognize rejected existential binders without changing the token grammar.
/// Suggest a replacement only when bounded parsing accepts the repaired source.
pub fn existential_quantifier_hint(source: &str, rejected: &Range<usize>) -> bool {
    if source.len() > HINT_SOURCE_LIMIT || !source.contains("exists") {
        return false;
    }
    let syntax = syntax();
    let Ok(tokens) = lexer::lex(source, &syntax.terminals) else {
        return false;
    };
    let mut touches_error = false;
    let mut replacements = Vec::new();
    for window in tokens.windows(3) {
        let [before, binding, domain] = window else {
            unreachable!("three-token window");
        };
        if before.kind == Kind("id")
            && &source[before.span.clone()] == "exists"
            && binding.kind == Kind("id")
            && domain.kind == Kind("in")
        {
            touches_error |= binding.span == *rejected;
            if replacements.len() == MAX_REPLACEMENTS {
                return false;
            }
            replacements.push(before.span.clone());
        }
    }
    if !touches_error {
        return false;
    }
    let mut corrected = source.to_owned();
    for range in replacements.into_iter().rev() {
        corrected.replace_range(range, "any");
    }
    bounded::parse(syntax, &corrected, Some(HINT_RECOGNITION_LIMIT)).is_ok()
}

/// Explain selected rejected tokens without moving the primary error span.
pub fn contextual_syntax_hint(source: &str, rejected: &Range<usize>) -> Option<SyntaxHint> {
    if source.len() > HINT_SOURCE_LIMIT {
        return None;
    }
    let syntax = syntax();
    let tokens = lexer::lex(source, &syntax.terminals).ok()?;
    let index = tokens.iter().position(|token| token.span == *rejected)?;
    let token = &tokens[index];
    let previous = index.checked_sub(1).map(|index| tokens[index].kind.0);
    let suggestion = if token.kind == Kind("{") && previous == Some(")") {
        // Only an action update can accept the inserted guard. Reparse
        // under the same small budget before suggesting the change.
        Some((
            rejected.start..rejected.start,
            "when true ",
            SyntaxHint::ActionGuard,
        ))
    } else if token.kind.0.as_bytes()[0].is_ascii_alphabetic()
        && !matches!(token.kind.0, "id" | "number")
        && matches!(
            previous,
            Some(
                "model"
                    | "sig"
                    | "enum"
                    | "record"
                    | "const"
                    | "var"
                    | "fn"
                    | "predicate"
                    | "fact"
                    | "scenario"
                    | "bind"
                    | "scope"
                    | "temporal"
                    | "invariant"
                    | "action"
            )
        )
    {
        Some((
            rejected.clone(),
            "workbench_name",
            SyntaxHint::ReservedIdentifier,
        ))
    } else {
        None
    };
    if let Some((range, replacement, hint)) = suggestion {
        let mut corrected = source.to_owned();
        corrected.replace_range(range, replacement);
        return bounded::parse(syntax, &corrected, Some(HINT_RECOGNITION_LIMIT))
            .is_ok()
            .then_some(hint);
    }
    existential_quantifier_hint(source, rejected).then_some(SyntaxHint::ExistentialQuantifier)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documentation_lists_the_reserved_word_tokens() {
        let doc = include_str!("../../../site/docs/model-language.md");
        let words = doc
            .split_once("## Reserved words")
            .unwrap()
            .1
            .split_once("## Operator precedence")
            .unwrap()
            .0
            .split('`')
            .skip(1)
            .step_by(2)
            .collect::<std::collections::BTreeSet<_>>();
        let terminals = syntax()
            .terminals
            .iter()
            .map(|kind| kind.0)
            .filter(|word| {
                word.bytes()
                    .next()
                    .is_some_and(|byte| byte.is_ascii_alphabetic())
            })
            .filter(|word| !matches!(*word, "id" | "number"))
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(words, terminals);
    }
}
