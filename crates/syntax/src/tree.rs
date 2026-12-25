//! Owned syntax arena and its borrowed node views.

use std::ops::Range;

use crate::{Diagnostic, adapter, grammar::Syntax, lexer::Token};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct NodeId(u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ByteSpan {
    start: u32,
    end: u32,
}

impl ByteSpan {
    fn from_range(span: Range<usize>) -> Result<Self, Diagnostic> {
        Ok(Self {
            start: compact(span.start)?,
            end: compact(span.end)?,
        })
    }

    fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }
}

#[derive(Debug, Eq, PartialEq)]
struct Entry {
    name: &'static str,
    span: Option<ByteSpan>,
    production: Option<Production>,
}

#[derive(Debug, Eq, PartialEq)]
struct Production {
    rule: u32,
    child_start: u32,
    child_end: u32,
}

/// An owned syntax tree. Tokens share the original source, and direct
/// child lists are ranges in one contiguous array of node IDs.
#[derive(Debug, Eq, PartialEq)]
pub struct SyntaxTree {
    source: Box<str>,
    entries: Vec<Entry>,
    children: Vec<NodeId>,
    root: NodeId,
}

impl SyntaxTree {
    /// The full input, including leading and trailing trivia.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The root of this tree.
    pub fn root(&self) -> Node<'_> {
        Node {
            tree: self,
            id: self.root,
        }
    }
}

/// A borrowed node within a syntax tree.
#[derive(Clone, Copy, Debug)]
pub struct Node<'a> {
    tree: &'a SyntaxTree,
    id: NodeId,
}

#[derive(Clone, Copy, Debug)]
pub enum SyntaxNode<'a> {
    Production {
        name: &'static str,
        rule: usize,
        children: Children<'a>,
    },
    Token {
        kind: &'static str,
        text: &'a str,
    },
}

impl<'a> Node<'a> {
    fn entry(self) -> &'a Entry {
        &self.tree.entries[self.id.0 as usize]
    }

    /// Span covering the first through the last lexeme. Empty productions
    /// have no span.
    pub fn span(self) -> Option<Range<usize>> {
        self.entry().span.map(ByteSpan::range)
    }

    /// Original source bytes covered by this node.
    pub fn source_text(self) -> Option<&'a str> {
        self.tree.source.get(self.span()?)
    }

    pub fn syntax(self) -> SyntaxNode<'a> {
        let entry = self.entry();
        if let Some(production) = &entry.production {
            SyntaxNode::Production {
                name: entry.name,
                rule: production.rule as usize,
                children: self.children(),
            }
        } else {
            let span = entry.span.expect("tokens carry their original span");
            SyntaxNode::Token {
                kind: entry.name,
                text: &self.tree.source[span.range()],
            }
        }
    }

    /// Direct semantic children in grammar order.
    pub fn children(self) -> Children<'a> {
        let ids = self
            .entry()
            .production
            .as_ref()
            .map_or(&[][..], |production| {
                &self.tree.children[production.child_start as usize..production.child_end as usize]
            });
        Children {
            tree: self.tree,
            ids,
        }
    }
}

/// A borrowed range of direct children in grammar order.
#[derive(Clone, Copy, Debug)]
pub struct Children<'a> {
    tree: &'a SyntaxTree,
    ids: &'a [NodeId],
}

impl<'a> Children<'a> {
    pub fn len(self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(self) -> bool {
        self.ids.is_empty()
    }

    pub fn get(self, index: usize) -> Option<Node<'a>> {
        self.ids.get(index).map(|&id| Node {
            tree: self.tree,
            id,
        })
    }

    /// Return a child at an index established by the production shape.
    pub fn at(self, index: usize) -> Node<'a> {
        Node {
            tree: self.tree,
            id: self.ids[index],
        }
    }

    pub fn first(self) -> Option<Node<'a>> {
        self.get(0)
    }

    pub fn last(self) -> Option<Node<'a>> {
        self.ids.last().map(|&id| Node {
            tree: self.tree,
            id,
        })
    }

    pub fn iter(self) -> impl DoubleEndedIterator<Item = Node<'a>> + ExactSizeIterator {
        self.ids.iter().map(move |&id| Node {
            tree: self.tree,
            id,
        })
    }

    /// Read an exact grammar shape without allocating a temporary list.
    pub fn exact<const N: usize>(self) -> Option<[Node<'a>; N]> {
        (self.len() == N).then(|| std::array::from_fn(|index| self.at(index)))
    }
}

struct Frame {
    rule: u32,
    pending_start: usize,
    span: Option<ByteSpan>,
}

pub(crate) struct TreeBuilder<'a> {
    syntax: &'a Syntax,
    entries: Vec<Entry>,
    children: Vec<NodeId>,
    pending: Vec<NodeId>,
    frames: Vec<Frame>,
    root: Option<NodeId>,
}

impl<'a> TreeBuilder<'a> {
    pub(crate) fn new(syntax: &'a Syntax) -> Self {
        Self {
            syntax,
            entries: Vec::new(),
            children: Vec::new(),
            pending: Vec::new(),
            frames: Vec::new(),
            root: None,
        }
    }

    pub(crate) fn open(&mut self, rule: usize) -> Result<(), Diagnostic> {
        self.frames.push(Frame {
            rule: compact(rule)?,
            pending_start: self.pending.len(),
            span: None,
        });
        Ok(())
    }

    pub(crate) fn token(&mut self, token: &Token) -> Result<(), Diagnostic> {
        let span = ByteSpan::from_range(token.span.clone())?;
        let name = token.kind.0;
        // Delimiters contribute to the parent span but carry no semantic node.
        let id = if matches!(name, "(" | ")" | "{" | "}" | "[" | "]" | "," | ":") {
            None
        } else {
            Some(self.append(Entry {
                name,
                span: Some(span),
                production: None,
            })?)
        };
        self.add_child(id, Some(span))
    }

    pub(crate) fn close(&mut self, rule: usize) -> Result<(), Diagnostic> {
        let frame = self
            .frames
            .pop()
            .filter(|frame| frame.rule as usize == rule)
            .ok_or_else(|| adapter("unbalanced bounded production"))?;
        let name = self
            .syntax
            .name(rule)
            .ok_or_else(|| adapter("unknown production"))?;
        let child_start = compact(self.children.len())?;
        self.children
            .extend_from_slice(&self.pending[frame.pending_start..]);
        self.pending.truncate(frame.pending_start);
        let child_end = compact(self.children.len())?;
        let id = self.append(Entry {
            name,
            span: frame.span,
            production: Some(Production {
                rule: frame.rule,
                child_start,
                child_end,
            }),
        })?;
        if self.frames.is_empty() {
            if self.root.replace(id).is_some() {
                return Err(adapter("multiple bounded roots"));
            }
            Ok(())
        } else {
            self.add_child(Some(id), frame.span)
        }
    }

    fn append(&mut self, entry: Entry) -> Result<NodeId, Diagnostic> {
        let id = NodeId(compact(self.entries.len())?);
        self.entries.push(entry);
        Ok(id)
    }

    fn add_child(&mut self, id: Option<NodeId>, span: Option<ByteSpan>) -> Result<(), Diagnostic> {
        let frame = self
            .frames
            .last_mut()
            .ok_or_else(|| adapter("terminal has no parent"))?;
        if let Some(span) = span {
            frame.span = Some(ByteSpan {
                start: frame.span.map_or(span.start, |previous| previous.start),
                end: span.end,
            });
        }
        if let Some(id) = id {
            self.pending.push(id);
        }
        Ok(())
    }

    pub(crate) fn finish(self, source: &str) -> Result<SyntaxTree, Diagnostic> {
        if !self.frames.is_empty() {
            return Err(adapter("incomplete bounded derivation"));
        }
        Ok(SyntaxTree {
            source: source.into(),
            entries: self.entries,
            children: self.children,
            root: self
                .root
                .ok_or_else(|| adapter("missing bounded model root"))?,
        })
    }
}

fn compact(value: usize) -> Result<u32, Diagnostic> {
    u32::try_from(value).map_err(|_| adapter("syntax arena index exceeds the portable range"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grammar::Kind;

    #[test]
    fn deeply_nested_arena_walk_and_drop_use_bounded_stack() {
        std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(|| {
                const DEPTH: usize = 32_768;
                let syntax = crate::syntax();
                let mut builder = TreeBuilder::new(syntax);
                for _ in 0..DEPTH {
                    builder.open(0).unwrap();
                }
                builder
                    .token(&Token {
                        kind: Kind("id"),
                        span: 0..1,
                    })
                    .unwrap();
                for _ in 0..DEPTH {
                    builder.close(0).unwrap();
                }

                let tree = builder.finish("x").unwrap();
                let mut node = tree.root();
                for _ in 0..DEPTH {
                    assert_eq!(node.span(), Some(0..1));
                    [node] = node.children().exact().unwrap();
                }
                let SyntaxNode::Token { text, .. } = node.syntax() else {
                    panic!("expected the leaf token");
                };
                assert_eq!(text, "x");
                assert!(std::ptr::eq(text.as_ptr(), tree.source.as_ptr()));
                drop(tree);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
