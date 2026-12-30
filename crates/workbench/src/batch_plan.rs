//! Source-bound query planning for independently budgeted checks.

use model_workbench_protocol::check::v2::{
    BatchFilters, BatchSelection, QueryDescription as WireQuery, SelectedQueries,
};

use crate::{
    CheckOptions, Diagnostic, DiagnosticKind, Document, ModelDescription, QueryDescription,
    QueryKind, SolverCheckReport, SolverMode, check_with_verified_solver, describe,
};

const SHARED_GROUP_LIMIT: usize = 8;

/// A source-ordered selection and its report metadata.
pub struct BatchQuerySelection {
    pub indices: Vec<usize>,
    pub selection: Option<BatchSelection<'static>>,
    pub missing_examples: Vec<String>,
}

pub fn select_batch_queries(
    declared: &[QueryDescription],
    filters: BatchFilters,
) -> Result<BatchQuerySelection, Diagnostic> {
    if filters.is_empty() {
        return Ok(BatchQuerySelection {
            indices: (0..declared.len()).collect(),
            selection: None,
            missing_examples: Vec::new(),
        });
    }
    let declared = declared
        .iter()
        .map(|query| WireQuery {
            scenario: query.scenario.clone().into(),
            property: query.property.clone().into(),
            kind: query.kind,
            expectation: query.expectation.map(Into::into),
        })
        .collect::<Vec<_>>();
    let SelectedQueries {
        indices,
        missing_combinations,
        missing_examples,
    } = filters
        .select(&declared)
        .map_err(|error| Diagnostic::new(DiagnosticKind::Input, error))?;
    Ok(BatchQuerySelection {
        indices,
        selection: Some(BatchSelection {
            filters,
            declared,
            missing_combinations,
        }),
        missing_examples,
    })
}

#[derive(Clone, Debug, Default)]
pub struct BatchCheckOptions {
    /// The allowance applies separately to each selected query.
    pub check: CheckOptions,
    pub solver: Option<SolverMode>,
    pub share_safety: bool,
    pub save_traces: bool,
}

/// A plan owns request metadata and may be used with separately prepared source.
pub struct BatchCheckPlan {
    source_sha256: String,
    model: ModelDescription,
    selected: BatchQuerySelection,
    fixed_by_declaration: Vec<bool>,
    options: BatchCheckOptions,
}

impl BatchCheckPlan {
    pub fn prepare(
        document: &Document,
        filters: BatchFilters,
        options: BatchCheckOptions,
    ) -> Result<Self, Diagnostic> {
        if options.share_safety && !cfg!(feature = "shared-safety-study") {
            return Err(Diagnostic::new(
                DiagnosticKind::Unsupported,
                "shared safety requires a build with the shared-safety-study feature",
            ));
        }
        let mut fixed_by_declaration = Vec::new();
        let model = if options.share_safety {
            crate::elaborate::describe_batch(document.tree.root(), &mut fixed_by_declaration)?
        } else {
            describe(document)?
        };
        let selected = select_batch_queries(&model.queries, filters)?;
        Ok(Self {
            source_sha256: document.source_sha256().to_owned(),
            model,
            selected,
            fixed_by_declaration,
            options,
        })
    }

    pub fn source_sha256(&self) -> &str {
        &self.source_sha256
    }

    pub fn model(&self) -> &str {
        &self.model.model
    }

    pub fn options(&self) -> &BatchCheckOptions {
        &self.options
    }

    pub fn selection(&self) -> &BatchQuerySelection {
        &self.selected
    }

    /// The selected query at a report position, including after sparse filtering.
    pub fn query(&self, position: usize) -> Option<&QueryDescription> {
        self.selected
            .indices
            .get(position)
            .map(|&index| &self.model.queries[index])
    }

    /// The largest candidate group beginning here. Typed eligibility is
    /// determined during execution, so a candidate can decline sharing.
    pub fn proposed_group_len(&self, position: usize) -> usize {
        let Some(first) = self.query(position) else {
            return 0;
        };
        let safety = |query: &QueryDescription| {
            matches!(
                query.kind,
                QueryKind::Invariant | QueryKind::TransitionInvariant
            )
        };
        // The shared checker requires a fixed configuration. Keep free
        // scenarios independently schedulable even when sharing was requested.
        if !self.options.share_safety
            || !safety(first)
            || !self.fixed_by_declaration[self.selected.indices[position]]
        {
            return 1;
        }
        1 + self.selected.indices[position + 1..]
            .iter()
            .map(|&index| &self.model.queries[index])
            .take(SHARED_GROUP_LIMIT - 1)
            .take_while(|next| next.scenario == first.scenario && safety(next))
            .count()
    }

    /// Check one planned row with its own search and work allowance.
    ///
    /// Independent executors can share the immutable document. A document
    /// prepared separately must have the same source digest as the plan.
    pub fn check_independent(
        &self,
        document: &Document,
        position: usize,
    ) -> Result<SolverCheckReport, Diagnostic> {
        self.require_source(document)?;
        let query = self.query(position).ok_or_else(|| {
            Diagnostic::new(DiagnosticKind::Input, "batch position is out of range")
        })?;
        self.check_query(document, query)
    }

    fn check_query(&self, document: &Document, query: &QueryDescription) -> Checked {
        check_with_verified_solver(
            document,
            &query.scenario,
            &query.property,
            &self.options.check,
            self.options.solver,
        )
    }

    fn require_source(&self, document: &Document) -> Result<(), Diagnostic> {
        if self.source_sha256 != document.source_sha256() {
            return Err(Diagnostic::new(
                DiagnosticKind::Input,
                "batch plan source has changed",
            ));
        }
        Ok(())
    }

    pub fn sequential<'a>(
        &'a self,
        document: &'a Document,
    ) -> Result<SequentialBatch<'a>, Diagnostic> {
        self.require_source(document)?;
        Ok(self.sequential_range(document, 0, self.selected.indices.len()))
    }

    /// Evaluate one bounded candidate group at the selected report position.
    ///
    /// Each row retains its own allowance. If a candidate declines sharing,
    /// the evaluator checks that row independently and can share its suffix.
    pub fn sequential_group<'a>(
        &'a self,
        document: &'a Document,
        position: usize,
    ) -> Result<SequentialBatch<'a>, Diagnostic> {
        self.require_source(document)?;
        let len = self.proposed_group_len(position);
        if len == 0 {
            return Err(Diagnostic::new(
                DiagnosticKind::Input,
                "batch group position is out of range",
            ));
        }
        Ok(self.sequential_range(document, position, position + len))
    }

    fn sequential_range<'a>(
        &'a self,
        document: &'a Document,
        position: usize,
        end: usize,
    ) -> SequentialBatch<'a> {
        SequentialBatch {
            plan: self,
            document,
            position,
            end,
            #[cfg(feature = "shared-safety-study")]
            pending: Vec::new().into_iter(),
            #[cfg(feature = "shared-safety-study")]
            sharing: SharingStats::default(),
        }
    }
}

type Checked = Result<SolverCheckReport, Diagnostic>;

/// Runs the plan with its original per-query allowance and source ordering.
pub struct SequentialBatch<'a> {
    plan: &'a BatchCheckPlan,
    document: &'a Document,
    position: usize,
    end: usize,
    #[cfg(feature = "shared-safety-study")]
    pending: std::vec::IntoIter<Checked>,
    #[cfg(feature = "shared-safety-study")]
    sharing: SharingStats,
}

impl<'a> Iterator for SequentialBatch<'a> {
    type Item = (&'a QueryDescription, Checked);

    fn next(&mut self) -> Option<Self::Item> {
        if self.position >= self.end {
            return None;
        }
        let plan = self.plan;
        let query = plan.query(self.position)?;
        #[cfg(feature = "shared-safety-study")]
        let checked = self
            .shared()
            .unwrap_or_else(|| plan.check_query(self.document, query));
        #[cfg(not(feature = "shared-safety-study"))]
        let checked = plan.check_query(self.document, query);
        self.position += 1;
        Some((query, checked))
    }
}

/// Experimental counters for accepted ordinary safety groups only.
/// A group can be accepted yet generate no transitions at all.
#[cfg(feature = "shared-safety-study")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SharingStats {
    /// Groups handled by the shared checker, including early diagnostics.
    pub groups: usize,
    /// Selected queries in those groups, excluding independent fallback rows.
    pub queries: usize,
    /// Physical named edges generated once by the shared walks.
    pub generated_edges: u128,
    /// Sum of named edge counts charged to individual queries in those walks.
    pub query_edges: u128,
}

#[cfg(feature = "shared-safety-study")]
impl SequentialBatch<'_> {
    /// Entire groups count as soon as evaluated, even before all rows are emitted.
    pub fn sharing_stats(&self) -> SharingStats {
        self.sharing
    }

    /// Number of candidate groups accepted by the shared checker so far.
    pub fn shared_groups(&self) -> usize {
        self.sharing.groups
    }

    fn shared(&mut self) -> Option<Checked> {
        if let Some(ready) = self.pending.next() {
            return Some(ready);
        }
        let count = self
            .plan
            .proposed_group_len(self.position)
            .min(self.end - self.position);
        if count < 2 {
            return None;
        }
        let group: Vec<_> = (self.position..self.position + count)
            .map(|position| self.plan.query(position).expect("planned query"))
            .collect();
        // A declined group falls back for this row only. The next row can
        // propose a different group for the remaining suffix.
        self.pending = crate::solver_check::measure_shared_verified_safety(
            self.document,
            &group,
            &self.plan.options.check,
            self.plan.options.solver,
            &mut self.sharing,
        )?
        .into_iter();
        self.sharing.groups += 1;
        self.sharing.queries += count;
        self.pending.next()
    }
}
