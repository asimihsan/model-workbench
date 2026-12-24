use std::{
    collections::BTreeSet,
    fmt,
    sync::{Arc, OnceLock},
};

use earley_parsing_core::{
    GrammarBuilder, Symbol,
    grammar::Grammar,
    parser::resumable::{
        NonterminalId, PreparedGrammar, PreparedTerminal, PreparedTextLanguage, RawProduction,
        RawSymbol, TerminalId, TerminalKey,
    },
};

use crate::Diagnostic;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Kind(pub(crate) &'static str);

impl fmt::Display for Kind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

#[derive(Clone, Copy)]
enum Entry {
    Terminal(usize),
    Nonterminal(usize),
}

struct Rule {
    lhs: usize,
    rhs: Vec<Entry>,
}

pub(crate) struct Syntax {
    pub(crate) terminals: Vec<Kind>,
    pub(crate) prepared: OnceLock<Arc<PreparedTextLanguage<Kind>>>,
    nonterminals: Vec<&'static str>,
    rules: Vec<Rule>,
}

impl Syntax {
    pub(crate) fn from_rules(source: &'static str) -> Self {
        let lines: Vec<_> = source
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| line.split_once("->").expect("production must contain ->"))
            .collect();
        let mut nonterminals = Vec::new();
        for (lhs, _) in &lines {
            if !nonterminals.contains(&lhs.trim()) {
                nonterminals.push(lhs.trim());
            }
        }
        let mut terminals = Vec::new();
        let rules = lines
            .into_iter()
            .map(|(lhs, rhs)| Rule {
                lhs: nonterminals
                    .iter()
                    .position(|name| *name == lhs.trim())
                    .expect("declared left side"),
                rhs: rhs
                    .split_whitespace()
                    .map(|symbol| {
                        if let Some(index) = nonterminals.iter().position(|name| *name == symbol) {
                            return Entry::Nonterminal(index);
                        }
                        let spelling = symbol
                            .strip_prefix('"')
                            .and_then(|quoted| quoted.strip_suffix('"'))
                            .unwrap_or(symbol);
                        let kind = Kind(spelling);
                        let index = terminals
                            .iter()
                            .position(|value| *value == kind)
                            .unwrap_or_else(|| {
                                terminals.push(kind);
                                terminals.len() - 1
                            });
                        Entry::Terminal(index)
                    })
                    .collect(),
            })
            .collect();
        Self {
            terminals,
            prepared: OnceLock::new(),
            nonterminals,
            rules,
        }
    }

    pub(crate) fn name(&self, production: usize) -> Option<&'static str> {
        self.rules
            .get(production)
            .map(|rule| self.nonterminals[rule.lhs])
    }

    pub(crate) fn sync(&self) -> Result<Grammar<Kind>, Diagnostic> {
        let mut builder = GrammarBuilder::new(self.nonterminals[0])
            .map_err(|err| Diagnostic::Adapter(err.to_string()))?;
        let mut nonterminals = vec![builder.start()];
        for name in &self.nonterminals[1..] {
            nonterminals.push(
                builder
                    .nt(*name)
                    .map_err(|err| Diagnostic::Adapter(err.to_string()))?,
            );
        }
        for rule in &self.rules {
            builder
                .rule(nonterminals[rule.lhs])
                .rhs(rule.rhs.iter().map(|symbol| match *symbol {
                    Entry::Terminal(index) => Symbol::T(self.terminals[index]),
                    Entry::Nonterminal(index) => Symbol::N(nonterminals[index]),
                }));
        }
        builder
            .build()
            .map_err(|err| Diagnostic::Adapter(err.to_string()))
    }

    pub(crate) fn bounded(&self) -> Result<PreparedGrammar<Kind>, Diagnostic> {
        self.reject_zero_progress_recursion()?;
        let terminals = self
            .terminals
            .iter()
            .map(|kind| PreparedTerminal::normal(TerminalKey::new(Box::from(kind.0.as_bytes()))))
            .collect();
        let productions = self
            .rules
            .iter()
            .map(|rule| RawProduction {
                lhs: NonterminalId(dense(rule.lhs)),
                rhs: rule
                    .rhs
                    .iter()
                    .map(|symbol| match *symbol {
                        Entry::Terminal(index) => RawSymbol::Terminal(TerminalId(dense(index))),
                        Entry::Nonterminal(index) => {
                            RawSymbol::Nonterminal(NonterminalId(dense(index)))
                        }
                    })
                    .collect(),
            })
            .collect();
        Ok(PreparedGrammar::new(
            NonterminalId(0),
            terminals,
            productions,
            Box::new([]),
            Box::new([]),
        ))
    }

    fn reject_zero_progress_recursion(&self) -> Result<(), Diagnostic> {
        let mut nullable = vec![false; self.nonterminals.len()];
        loop {
            let mut changed = false;
            for rule in &self.rules {
                if !nullable[rule.lhs] && rule.rhs.iter().all(|entry| vanishes(*entry, &nullable)) {
                    nullable[rule.lhs] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut adjacency = vec![Vec::new(); self.nonterminals.len()];
        for rule in &self.rules {
            for (selected, entry) in rule.rhs.iter().enumerate() {
                if let Entry::Nonterminal(target) = *entry
                    && rule
                        .rhs
                        .iter()
                        .enumerate()
                        .all(|(index, sibling)| index == selected || vanishes(*sibling, &nullable))
                {
                    adjacency[rule.lhs].push(target);
                }
            }
        }
        for root in 0..adjacency.len() {
            let mut visited = BTreeSet::new();
            let mut work = adjacency[root].clone();
            while let Some(next) = work.pop() {
                if next == root {
                    return Err(Diagnostic::CyclicGrammar(self.nonterminals[root]));
                }
                if visited.insert(next) {
                    work.extend(&adjacency[next]);
                }
            }
        }
        Ok(())
    }
}

fn vanishes(entry: Entry, nullable: &[bool]) -> bool {
    match entry {
        Entry::Terminal(_) => false,
        Entry::Nonterminal(index) => nullable[index],
    }
}

pub(crate) fn dense(index: usize) -> u32 {
    u32::try_from(index).expect("static fixture grammar fits in u32")
}
