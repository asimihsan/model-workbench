use std::ops::Range;

use crate::{Diagnostic, grammar::Kind};

pub(crate) struct Token {
    pub(crate) kind: Kind,
    pub(crate) span: Range<usize>,
}

pub(crate) fn lex(source: &str, terminals: &[Kind]) -> Result<Vec<Token>, Diagnostic> {
    let mut tokens = Vec::new();
    let mut offset = 0;
    while offset < source.len() {
        let rest = &source[offset..];
        if rest.starts_with("//") {
            offset += rest.find('\n').unwrap_or(rest.len());
            continue;
        }
        let first = rest.chars().next().expect("nonempty UTF-8 suffix");
        if first.is_whitespace() {
            offset += first.len_utf8();
            continue;
        }

        let (kind, length) = if first.is_ascii_alphabetic() || first == '_' {
            let length = rest
                .bytes()
                .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                .count();
            let word = &rest[..length];
            let kind = terminals
                .iter()
                .copied()
                .find(|kind| kind.0 == word && !matches!(kind.0, "id" | "number"))
                .unwrap_or(Kind("id"));
            (kind, length)
        } else if first.is_ascii_digit() {
            let length = rest.bytes().take_while(u8::is_ascii_digit).count();
            (Kind("number"), length)
        } else if let Some(kind) = terminals
            .iter()
            .copied()
            .filter(|kind| !kind.0.as_bytes()[0].is_ascii_alphabetic() && rest.starts_with(kind.0))
            .max_by_key(|kind| kind.0.len())
        {
            (kind, kind.0.len())
        } else {
            return Err(Diagnostic::Lexical {
                span: offset..offset + first.len_utf8(),
            });
        };
        tokens.push(Token {
            kind,
            span: offset..offset + length,
        });
        offset += length;
    }
    Ok(tokens)
}
