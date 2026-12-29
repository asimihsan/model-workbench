//! Bounded parsing for the Workbench model language.

mod bounded;
mod diagnostic_hint;
mod grammar;
mod lexer;
mod tree;

use std::{ops::Range, sync::OnceLock};

use earley_parsing_core::{
    ParseOptions, Parser,
    cst::{CstNode, CstOptions},
    forest::ParseCount,
    parser::resumable::ResourceFailure,
};

use grammar::{Kind, Syntax};
use lexer::Token;

pub use bounded::{BoundedParse, Work};
pub use diagnostic_hint::{SyntaxHint, contextual_syntax_hint, existential_quantifier_hint};
use tree::TreeBuilder;
pub use tree::{Children, Node, SyntaxNode, SyntaxTree};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Diagnostic {
    Lexical {
        span: Range<usize>,
    },
    Syntax {
        span: Range<usize>,
        expected: Vec<&'static str>,
    },
    /// Legacy form for a bounded rejection without an offending offset.
    BoundedSyntax {
        source: Range<usize>,
    },
    Ambiguous,
    CyclicGrammar(&'static str),
    Cutoff(ResourceFailure),
    Adapter(String),
}

const GRAMMAR: &str = include_str!("model.grammar");

/// Maximum byte length accepted by the bounded parser.
pub const SOURCE_BYTE_LIMIT: usize = include!("../../../source-limit.bytes");

/// The grammar alternative corresponding to an owned tree's production index.
pub fn production(rule: usize) -> Option<&'static str> {
    static PRODUCTIONS: OnceLock<Box<[&'static str]>> = OnceLock::new();
    PRODUCTIONS
        .get_or_init(|| {
            GRAMMAR
                .lines()
                .filter(|line| !line.trim().is_empty())
                .collect()
        })
        .get(rule)
        .copied()
}

fn syntax() -> &'static Syntax {
    static SYNTAX: OnceLock<Syntax> = OnceLock::new();
    SYNTAX.get_or_init(|| Syntax::from_rules(GRAMMAR))
}

/// Parse a trusted fixture with the synchronous Earley path.
pub fn parse_fixture(source: &str) -> Result<SyntaxTree, Diagnostic> {
    parse_sync(syntax(), source)
}

/// Parse a fixture with the three bounded Earley sessions.
pub fn parse_bounded(source: &str) -> Result<BoundedParse, Diagnostic> {
    bounded::parse(syntax(), source, None)
}

fn parse_sync(syntax: &Syntax, source: &str) -> Result<SyntaxTree, Diagnostic> {
    let tokens = lexer::lex(source, &syntax.terminals)?;
    let kinds: Vec<_> = tokens.iter().map(|token| token.kind).collect();
    let parser = Parser::new(syntax.sync()?);
    let result = parser.parse(
        &kinds,
        ParseOptions {
            return_forest: true,
            compute_parse_count: true,
            ..ParseOptions::default()
        },
    );
    if let Some(error) = result.error {
        return Err(Diagnostic::Syntax {
            span: tokens
                .get(error.position)
                .map_or_else(|| eof(source), |token| token.span.clone()),
            expected: error.expected().iter().map(|kind| kind.0).collect(),
        });
    }
    if !result.accepted {
        return Err(adapter("rejected token stream lacks a diagnostic"));
    }
    match result.parse_count {
        Some(ParseCount::One) => {}
        Some(ParseCount::Many) => return Err(Diagnostic::Ambiguous),
        Some(ParseCount::Zero) | None => {
            return Err(adapter("accepted stream lacks a positive parse count"));
        }
    }
    let cst = result
        .cst(parser.grammar(), kinds.as_slice(), CstOptions::default())
        .map_err(|error| Diagnostic::Adapter(error.to_string()))?;
    lower_sync(syntax, source, &tokens, cst)
}

fn lower_sync(
    syntax: &Syntax,
    source: &str,
    tokens: &[Token],
    cst: CstNode<Kind>,
) -> Result<SyntaxTree, Diagnostic> {
    enum Task {
        Visit(CstNode<Kind>),
        Close(usize),
    }

    let mut builder = TreeBuilder::new(syntax);
    let mut pending = vec![Task::Visit(cst)];
    while let Some(task) = pending.pop() {
        match task {
            Task::Close(rule) => builder.close(rule)?,
            Task::Visit(CstNode::Terminal {
                kind, input_span, ..
            }) => {
                let token = tokens
                    .get(input_span.start())
                    .filter(|token| token.kind == kind)
                    .ok_or_else(|| adapter("terminal does not match lexer"))?;
                builder.token(token)?;
            }
            Task::Visit(CstNode::Epsilon { .. }) => {}
            Task::Visit(CstNode::NonTerminal {
                production,
                children,
                ..
            }) => {
                builder.open(production)?;
                pending.push(Task::Close(production));
                pending.extend(children.into_iter().rev().map(Task::Visit));
            }
            Task::Visit(CstNode::Hidden { .. }) => {
                return Err(adapter("unexpected hidden production"));
            }
        }
    }
    builder.finish(source)
}

fn adapter(message: &str) -> Diagnostic {
    Diagnostic::Adapter(message.to_owned())
}

fn eof(source: &str) -> Range<usize> {
    source.len()..source.len()
}

#[cfg(test)]
mod tests;
