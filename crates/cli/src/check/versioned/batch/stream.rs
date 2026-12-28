use model_workbench::{
    CheckOptions, Diagnostic, Document, QueryDescription, SolverCheckReport, SolverMode,
    check_with_verified_solver,
};

type Checked = Result<SolverCheckReport, Diagnostic>;

pub(super) struct Checks<'a> {
    document: &'a Document,
    queries: &'a [QueryDescription],
    indices: &'a [usize],
    options: &'a CheckOptions,
    solver: Option<SolverMode>,
    #[cfg(feature = "shared-safety-study")]
    share: bool,
    #[cfg(feature = "shared-safety-study")]
    pending: std::vec::IntoIter<Checked>,
}

impl<'a> Checks<'a> {
    pub(super) fn new(
        document: &'a Document,
        queries: &'a [QueryDescription],
        indices: &'a [usize],
        options: &'a CheckOptions,
        solver: Option<SolverMode>,
        share: bool,
    ) -> Self {
        #[cfg(not(feature = "shared-safety-study"))]
        let _ = share;
        Self {
            document,
            queries,
            indices,
            options,
            solver,
            #[cfg(feature = "shared-safety-study")]
            share,
            #[cfg(feature = "shared-safety-study")]
            pending: Vec::new().into_iter(),
        }
    }

    #[cfg(feature = "shared-safety-study")]
    fn shared(&mut self, query: &QueryDescription) -> Option<Checked> {
        use model_workbench::{QueryKind, try_shared_verified_safety};

        let safety = |query: &QueryDescription| {
            matches!(
                query.kind,
                QueryKind::Invariant | QueryKind::TransitionInvariant
            )
        };
        if let Some(ready) = self.pending.next() {
            return Some(ready);
        }
        if !self.share || !safety(query) {
            return None;
        }
        // A small contiguous group bounds buffered reports and witnesses.
        const MAX_GROUP: usize = 8;
        let group: Vec<_> = std::iter::once(query)
            .chain(
                self.indices
                    .iter()
                    .map(|&index| &self.queries[index])
                    .take_while(|next| next.scenario == query.scenario && safety(next)),
            )
            .take(MAX_GROUP)
            .collect();
        if group.len() < 2 {
            return None;
        }
        self.pending =
            try_shared_verified_safety(self.document, &group, self.options, self.solver)?
                .into_iter();
        self.pending.next()
    }
}

impl<'a> Iterator for Checks<'a> {
    type Item = (&'a QueryDescription, Checked);

    fn next(&mut self) -> Option<Self::Item> {
        let (&index, rest) = self.indices.split_first()?;
        self.indices = rest;
        let query = &self.queries[index];
        #[cfg(feature = "shared-safety-study")]
        if let Some(result) = self.shared(query) {
            return Some((query, result));
        }
        Some((
            query,
            check_with_verified_solver(
                self.document,
                &query.scenario,
                &query.property,
                self.options,
                self.solver,
            ),
        ))
    }
}
