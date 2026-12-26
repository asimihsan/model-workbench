//! Conservative certification and canonical rows for structural orbit representatives.
use crate::{Diagnostic, Expr, Meter, Read, Sort, Value};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Debug)]
pub(super) struct RowPlan {
    keys: Vec<usize>,
    pub prefix: usize,
    sort: Arc<str>,
}
impl RowPlan {
    pub fn certify(
        sorts: &[Sort],
        fixed: &[Option<Value>],
        facts: &[Expr],
        query: &Expr,
        keys: &[usize],
        meter: &Meter,
    ) -> Result<Self, Diagnostic> {
        let fail = || Diagnostic::InvalidRead;
        if keys.is_empty()
            || keys.len() > sorts.len()
            || keys.iter().copied().collect::<BTreeSet<_>>().len() != keys.len()
        {
            return Err(fail());
        }
        let Some(Sort::Map(domain, _)) = keys.first().and_then(|&i| sorts.get(i)) else {
            return Err(fail());
        };
        let Sort::Atom { name, .. } = domain.as_ref() else {
            return Err(fail());
        };
        for &index in keys {
            meter.charge()?;
            let Some(Sort::Map(key, value)) = sorts.get(index) else {
                return Err(fail());
            };
            if key != domain || mentions(value, name) || fixed[index].is_some() {
                return Err(fail());
            }
        }
        let selected: BTreeSet<_> = keys.iter().copied().collect();
        let mut unique = false;
        for fact in facts {
            meter.charge()?;
            match fact {
                Expr::AllDistinct(args)
                    if args
                        .iter()
                        .all(|arg| matches!(arg, Expr::Read(Read::Constant(_)))) =>
                {
                    let indices: Vec<_> = args
                        .iter()
                        .filter_map(|arg| match arg {
                            Expr::Read(Read::Constant(i)) => Some(*i),
                            _ => None,
                        })
                        .collect();
                    if indices.len() == keys.len()
                        && indices.iter().copied().collect::<BTreeSet<_>>() == selected
                    {
                        unique = true;
                    }
                }
                Expr::Acyclic(arg) if matches!(arg.as_ref(), Expr::Read(Read::Constant(_))) => {}
                _ => break,
            }
        }
        if !unique {
            return Err(fail());
        }
        for (sort, fixed) in sorts.iter().zip(fixed) {
            meter.charge()?;
            if fixed.is_some() && mentions(sort, name) {
                return Err(fail());
            }
        }
        let mut walk = Certificate {
            sort: name,
            meter,
            remaining: 65_536,
        };
        for expr in facts.iter().chain(std::iter::once(query)) {
            walk.check(expr)?;
        }
        let last = *keys.iter().max().ok_or_else(fail)?;
        let prefix = fixed[..=last].iter().filter(|v| v.is_none()).count();
        Ok(Self {
            keys: keys.to_vec(),
            prefix,
            sort: Arc::clone(name),
        })
    }
    pub fn certify_query(&self, query: &Expr, meter: &Meter) -> Result<(), Diagnostic> {
        Certificate {
            sort: &self.sort,
            meter,
            remaining: 65_536,
        }
        .check(query)
    }
    pub fn accepts(&self, values: &[Value], meter: &Meter) -> Result<bool, Diagnostic> {
        let maps = self
            .keys
            .iter()
            .map(|&i| match values[i].kind() {
                crate::ValueRef::Map(map) => Ok(map),
                _ => Err(Diagnostic::TypeMismatch),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut previous: Option<Vec<&Value>> = None;
        for key in maps[0].keys() {
            meter.charge()?;
            let mut row = Vec::new();
            for map in &maps {
                meter.charge()?;
                let value = map.get(key).ok_or(Diagnostic::InvalidRead)?;
                value.account_nodes(&mut 0, Some(meter))?;
                row.push(value);
            }
            if let Some(previous) = &previous {
                // Comparisons are bounded by precharged value nodes above.
                if constraint_solver_finite_search::lexicographic::compare_rows(previous, &row)
                    .map_err(|_| Diagnostic::InvalidRead)?
                    != Some(true)
                {
                    return Ok(false);
                }
            }
            previous = Some(row);
        }
        Ok(true)
    }
}
fn mentions(sort: &Sort, name: &Arc<str>) -> bool {
    match sort {
        Sort::Atom { name: n, .. } => n == name,
        Sort::Record(fields) => fields.iter().any(|s| mentions(s, name)),
        Sort::Map(k, v) => mentions(k, name) || mentions(v, name),
        Sort::Set(s) | Sort::Seq(s, _) => mentions(s, name),
        _ => false,
    }
}
fn distinguishes(value: &Value, name: &Arc<str>) -> bool {
    match value.kind() {
        crate::ValueRef::Atom(n, _) => n == name,
        crate::ValueRef::Record(v) | crate::ValueRef::Seq(v) => {
            v.iter().any(|v| distinguishes(v, name))
        }
        crate::ValueRef::Set(v) => v.iter().any(|v| distinguishes(v, name)),
        crate::ValueRef::Map(v) => v
            .iter()
            .any(|(k, v)| distinguishes(k, name) || distinguishes(v, name)),
        _ => false,
    }
}
struct Certificate<'a> {
    sort: &'a Arc<str>,
    meter: &'a Meter,
    remaining: usize,
}
impl Certificate<'_> {
    fn check(&mut self, expr: &Expr) -> Result<(), Diagnostic> {
        self.meter.charge()?;
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or(Diagnostic::InvalidRead)?;
        use Expr::*;
        match expr {
            Literal(_, value) if !distinguishes(value, self.sort) => Ok(()),
            Read(crate::Read::Constant(_) | crate::Read::Binding(_)) => Ok(()),
            Not(a) | Acyclic(a) | Field(a, _) | Length(a) => self.check(a),
            All(sort, a) | Any(sort, a) | Tabulate(sort, a) | FilterDomain(sort, a)
                if sort.axis_width().is_ok() =>
            {
                self.check(a)
            }
            Eq(a, b)
            | Union(a, b)
            | Subset(a, b)
            | Reachable(a, b)
            | Get(a, b)
            | Contains(a, b)
            | Less(a, b)
            | AllIn(a, b)
            | AnyIn(a, b) => {
                self.check(a)?;
                self.check(b)
            }
            If(a, b, c) => {
                self.check(a)?;
                self.check(b)?;
                self.check(c)
            }
            AllDistinct(v) | And(v) | Or(v) | Record(v) | MakeSet(_, v) => {
                for a in v {
                    self.check(a)?;
                }
                Ok(())
            }
            Call(args, body) => {
                for a in args {
                    self.check(a)?;
                }
                self.check(body)
            }
            _ => Err(Diagnostic::InvalidRead),
        }
    }
}
