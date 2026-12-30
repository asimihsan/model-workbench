//! Follow explicitly allowed modeled calls between command boundaries.
use model_workbench_protocol::recording::operations::INTERNAL_STEP_LIMIT;

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationPhase {
    Entry,
    Internal,
}

/// Advance the independent history at a modeled operation boundary.
pub enum OperationObservation<H> {
    /// The modeled completion predicate is still false, even if fields match.
    Pending(H),
    /// A completed operation matches with Some(history) or disagrees with None.
    Finished(Option<H>),
}

impl<H> ObservationFrontier<'_, H> {
    /// Match one external operation with an explicit entry and a bounded set of
    /// permitted internal calls. Only completed and matching paths are retained.
    ///
    /// The observer must decide completion independently of the external reply.
    /// Different histories remain distinct and a cutoff preserves the previous
    /// frontier. The observer must be free of external side effects because
    /// candidates can be discarded after a later cutoff. The work allowance
    /// still includes the attempted exploration.
    pub fn advance_operation(
        &mut self,
        entry: &[FrontierCall],
        internal: &[FrontierCall],
        internal_steps: usize,
        mut observe: impl FnMut(
            OperationPhase,
            &State,
            &FrontierCall,
            &State,
            &H,
        ) -> Result<OperationObservation<H>, Diagnostic>,
    ) -> Result<FrontierStatus, SessionError> {
        if self.compatible.is_empty() {
            return Ok(self.status());
        }
        validate_call_inventory(entry)?;
        if internal.len() > MAX_CALLS
            || internal_steps > INTERNAL_STEP_LIMIT
            || internal
                .iter()
                .any(|call| matches!(call, FrontierCall::Stutter))
        {
            return Err(Diagnostic::new(
                DiagnosticKind::Input,
                "operation needs at most 64 internal named calls and 64 internal steps",
            )
            .into());
        }
        let step = self.step + 1;
        if self.step_limit_reached() {
            return Ok(FrontierStatus::Unresolved { step });
        }
        let mut expansion = Expansion {
            frontier: self,
            completed: Vec::new(),
            added: 0,
            observe: &mut observe,
        };
        let paths = (|| {
            let entry_decoded = self.decode_calls(entry)?;
            let internal_decoded = self.decode_calls(internal)?;
            let mut pending = expansion.layer(
                &self.compatible,
                entry,
                &entry_decoded,
                OperationPhase::Entry,
            )?;
            for _ in 0..internal_steps {
                if pending.is_empty() {
                    break;
                }
                pending = expansion.layer(
                    &pending,
                    internal,
                    &internal_decoded,
                    OperationPhase::Internal,
                )?;
            }
            if pending.is_empty() {
                Ok(())
            } else {
                Err(cutoff("operation exceeds its internal step limit"))
            }
        })();
        match paths {
            Ok(()) => {
                let (paths, added) = (expansion.completed, expansion.added);
                self.evidence_nodes += added;
                self.compatible = paths;
                self.step = step;
                Ok(self.status())
            }
            Err(SessionError::Diagnostic(error)) if error.kind == DiagnosticKind::Cutoff => {
                Ok(FrontierStatus::Unresolved { step })
            }
            Err(error) => Err(error),
        }
    }
}

struct Expansion<'a, 'model, H, O> {
    frontier: &'a ObservationFrontier<'model, H>,
    completed: Vec<Track<H>>,
    added: usize,
    observe: &'a mut O,
}

impl<H, O> Expansion<'_, '_, H, O>
where
    O: FnMut(
        OperationPhase,
        &State,
        &FrontierCall,
        &State,
        &H,
    ) -> Result<OperationObservation<H>, Diagnostic>,
{
    fn layer(
        &mut self,
        paths: &[Track<H>],
        calls: &[FrontierCall],
        decoded: &[Option<core::GroundedUpdate>],
        phase: OperationPhase,
    ) -> Result<Vec<Track<H>>, SessionError> {
        if paths.iter().any(|path| path.evidence.depth == MAX_STEPS) {
            return Err(cutoff("operation exceeds the modeled step limit"));
        }
        let mut pending = Vec::new();
        for path in paths {
            for (call, decoded) in calls.iter().zip(decoded) {
                self.frontier
                    .scan_call(&path.current, call, decoded.as_ref(), |current| {
                        crate::bindings::charge_decode(&self.frontier.session.meter)?;
                        let state = self.frontier.session.named(current.clone());
                        let (history, finished) = match (self.observe)(
                            phase,
                            &path.evidence.state,
                            call,
                            &state,
                            &path.history,
                        )? {
                            OperationObservation::Pending(history) => (history, false),
                            OperationObservation::Finished(Some(history)) => (history, true),
                            OperationObservation::Finished(None) => return Ok(()),
                        };
                        if pending.len() + self.completed.len() >= self.frontier.width {
                            return Err(cutoff("operation exceeds the frontier width"));
                        }
                        if self.frontier.evidence_nodes + self.added >= MAX_EVIDENCE_NODES {
                            return Err(cutoff("operation exceeds the predecessor limit"));
                        }
                        let depth = path.evidence.depth + 1;
                        let paths = if finished {
                            &mut self.completed
                        } else {
                            &mut pending
                        };
                        paths.push(Track {
                            current,
                            history,
                            evidence: Rc::new(Path {
                                depth,
                                command_end: finished,
                                state,
                                incoming: Some((call.evidence(), Rc::clone(&path.evidence))),
                            }),
                        });
                        self.added += 1;
                        Ok(())
                    })?;
            }
        }
        Ok(pending)
    }
}
