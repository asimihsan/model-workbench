use std::{num::NonZeroU32, ops::Range, sync::Arc};

use earley_parsing_core::parser::resumable::{
    BoundedTokenLatticeBuilder, ForestEvent, ForestTraversalSession, LatticeInputError,
    ParseCapProfile, Phase, PreparationFailure, PrepareSession, PreparedTextLanguage,
    ProductionBoundary, RecognitionDisposition, ResourceFailure, ResourceKind, ResumeOutcome,
    SessionConstructionError, SourceIdentity, TerminalId, TerminalOutcome, TextParseSession,
    TokenEdge,
};
use sha2::{Digest, Sha256};

use crate::{
    Diagnostic, SyntaxTree, TreeBuilder, adapter,
    grammar::{Kind, Syntax, dense},
    lexer::{self, Token},
};

const SLICE: NonZeroU32 = NonZeroU32::new(4_096).unwrap();

#[derive(Debug, Eq, PartialEq)]
pub struct Work {
    /// Preparation transitions on this call, or zero when reusing the grammar.
    pub preparation: usize,
    pub recognition: usize,
    pub traversal: usize,
}

#[derive(Debug, Eq, PartialEq)]
pub struct BoundedParse {
    pub tree: SyntaxTree,
    pub work: Work,
}

pub(crate) fn parse(
    syntax: &Syntax,
    source: &str,
    recognition_limit: Option<usize>,
) -> Result<BoundedParse, Diagnostic> {
    let source_limit = crate::SOURCE_BYTE_LIMIT;
    if source.len() > source_limit {
        return Err(Diagnostic::Cutoff(ResourceFailure {
            phase: Phase::Recognition,
            resource: ResourceKind::SourceBytes,
            limit: source_limit,
            consumed: 0,
            requested: source.len(),
        }));
    }
    // Preserve the 4 KiB budgets for small models. Add a budget per 4 KiB
    // of admitted source while keeping every parser resource bounded.
    let blocks = source.len().div_ceil(4_096).max(1);
    let cap_profile = || {
        ParseCapProfile::builder()
            .source_bytes(source_limit)
            .positions(source.len() + 1)
            .lattice_edges(8_192 * blocks)
            .chart_items(131_072 * blocks)
            .sppf_nodes(131_072 * blocks)
            .packed_edges(131_072 * blocks)
            .traversal_tasks(131_072 * blocks)
            .traversal_choices(131_072 * blocks)
            .traversal_frames(131_072 * blocks)
            .traversal_active(131_072 * blocks)
            .derivation_output(65_536 * blocks)
    };
    let caps = cap_profile().total_transitions(5_000_000 * blocks).build();
    let identity =
        SourceIdentity::from_digest(source.len(), Sha256::digest(source.as_bytes()).into());
    let (language, prepared_transitions) = prepare(syntax, &caps)?;
    let mut lattice = BoundedTokenLatticeBuilder::new(&language, identity, caps.clone())
        .map_err(Diagnostic::Cutoff)?;
    let tokens = lexer::lex(source, &syntax.terminals)?;
    for (index, token) in tokens.iter().enumerate() {
        let span = padded_span(&tokens, index, source.len());
        let terminal = syntax
            .terminals
            .iter()
            .position(|kind| *kind == token.kind)
            .ok_or_else(|| adapter("lexer produced an unregistered terminal"))?;
        let edge = TokenEdge::new(TerminalId(dense(terminal)), span.start, span.end);
        lattice.push(edge).map_err(|error| match error {
            LatticeInputError::Resource(error) => Diagnostic::Cutoff(error),
            other => Diagnostic::Adapter(format!("{other:?}")),
        })?;
    }

    let caps =
        recognition_limit.map_or(caps, |limit| cap_profile().total_transitions(limit).build());
    let mut recognition = TextParseSession::builder()
        .language(language)
        .lattice(lattice.finish())
        .caps(caps.clone())
        .build()
        .map_err(|error| match error {
            SessionConstructionError::Resource(error) => Diagnostic::Cutoff(error),
            other => Diagnostic::Adapter(format!("{other:?}")),
        })?;
    loop {
        match recognition.resume(SLICE) {
            ResumeOutcome::Yielded { .. } => {}
            ResumeOutcome::Completed(_) => break,
            ResumeOutcome::Failed(error) => return Err(Diagnostic::Cutoff(error.clone())),
            ResumeOutcome::Cancelled => return Err(adapter("recognition unexpectedly cancelled")),
        }
    }
    let Ok(TerminalOutcome::Completed(recognition)) = recognition.into_terminal() else {
        return Err(adapter("recognition completion missing"));
    };
    if !recognition.accepted() {
        let RecognitionDisposition::RejectedStrict { rejection } = recognition.into_disposition()
        else {
            return Err(adapter("strict recognition lacks a rejection position"));
        };
        let index = tokens.partition_point(|token| token.span.start < rejection.position);
        let span = tokens
            .get(index)
            .map_or_else(|| crate::eof(source), |token| token.span.clone());
        return Err(Diagnostic::Syntax {
            span,
            expected: Vec::new(),
        });
    }

    let recognized_transitions = recognition.transitions();
    let mut traversal =
        ForestTraversalSession::new(recognition, caps).map_err(Diagnostic::Cutoff)?;
    loop {
        match traversal.resume(SLICE) {
            ResumeOutcome::Yielded { .. } => {}
            ResumeOutcome::Completed(_) => break,
            ResumeOutcome::Failed(error) => return Err(Diagnostic::Cutoff(error.clone())),
            ResumeOutcome::Cancelled => return Err(adapter("traversal unexpectedly cancelled")),
        }
    }
    // Drop traversal scratch before constructing the owned tree.
    let Ok(TerminalOutcome::Completed(result)) = traversal.into_terminal() else {
        return Err(adapter("traversal completion missing"));
    };
    if result.derivations() > 1 {
        return Err(Diagnostic::Ambiguous);
    }
    if result.overflowed() || result.derivations() != 1 {
        return Err(adapter(
            "bounded traversal failed to retain exactly one derivation",
        ));
    }

    let traversal_transitions = result.transitions();
    let events = result
        .into_candidates()
        .pop()
        .ok_or_else(|| adapter("missing bounded derivation"))?
        .into_events();
    let mut tree = TreeBuilder::new(syntax);
    let mut next_token = 0;
    for event in events {
        match event {
            ForestEvent::Production {
                production,
                boundary: ProductionBoundary::Open,
                ..
            } => {
                tree.open(production as usize)?;
            }
            ForestEvent::Production {
                production,
                boundary: ProductionBoundary::Close,
                ..
            } => tree.close(production as usize)?,
            ForestEvent::Terminal {
                terminal,
                start,
                end,
                ..
            } => {
                let token = tokens
                    .get(next_token)
                    .filter(|token| {
                        syntax.terminals.get(terminal.0 as usize) == Some(&token.kind)
                            && padded_span(&tokens, next_token, source.len()) == (start..end)
                    })
                    .ok_or_else(|| adapter("bounded terminal does not match lexer"))?;
                tree.token(token)?;
                next_token += 1;
            }
        }
    }
    if next_token != tokens.len() {
        return Err(adapter("incomplete bounded derivation"));
    }
    Ok(BoundedParse {
        tree: tree.finish(source)?,
        work: Work {
            preparation: prepared_transitions,
            recognition: recognized_transitions,
            traversal: traversal_transitions,
        },
    })
}

/// Lattice edges cover intertoken trivia; semantic nodes use the original span.
fn padded_span(tokens: &[Token], index: usize, source_len: usize) -> Range<usize> {
    let start = if index == 0 {
        0
    } else {
        tokens[index].span.start
    };
    let end = tokens
        .get(index + 1)
        .map_or(source_len, |next| next.span.start);
    start..end
}

fn prepare(
    syntax: &Syntax,
    caps: &ParseCapProfile,
) -> Result<(Arc<PreparedTextLanguage<Kind>>, usize), Diagnostic> {
    if let Some(language) = syntax.prepared.get() {
        return Ok((Arc::clone(language), 0));
    }
    let mut preparation = PrepareSession::new(syntax.bounded()?, caps.clone());
    let mut prepared_transitions = 0;
    let single = NonZeroU32::MIN;
    loop {
        match preparation.resume(single) {
            ResumeOutcome::Yielded { total_consumed, .. } => prepared_transitions = total_consumed,
            ResumeOutcome::Completed(_) => {
                prepared_transitions += 1;
                break;
            }
            ResumeOutcome::Failed(PreparationFailure::Resource(error)) => {
                return Err(Diagnostic::Cutoff(error.clone()));
            }
            ResumeOutcome::Failed(error) => return Err(Diagnostic::Adapter(format!("{error:?}"))),
            ResumeOutcome::Cancelled => return Err(adapter("preparation unexpectedly cancelled")),
        }
    }
    let Ok(TerminalOutcome::Completed(language)) = preparation.into_terminal() else {
        return Err(adapter("preparation completion missing"));
    };
    // Cache only success. A temporary resource failure leaves preparation retryable.
    let language = syntax.prepared.get_or_init(|| Arc::new(language));
    Ok((Arc::clone(language), prepared_transitions))
}
