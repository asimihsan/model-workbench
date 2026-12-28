use std::collections::BTreeSet;

use model_workbench_protocol::property_observations::{Access, Observation, Origin, Read as Site};

use super::{DiagnosticKind, Lowerer, Node, Phase, Ty, core::Read};

pub(super) type Reads = BTreeSet<(Access, Origin, usize)>;

impl Lowerer<'_, '_> {
    pub(in crate::elaborate) fn limit_observation(&mut self, limit: u64) {
        self.work_left = self
            .work_left
            .min(usize::try_from(limit).unwrap_or(usize::MAX));
    }

    pub(in crate::elaborate) fn observation_work_left(&self) -> usize {
        self.work_left
    }

    pub(in crate::elaborate) fn observe_expression(
        &mut self,
        phase: Phase,
        bindings: &[(String, Ty)],
        node: Node<'_>,
    ) -> Result<Observation, crate::Diagnostic> {
        // Helper bodies are cached in a phase. Each reporting section needs
        // its own fresh capture, even if another section already used it.
        self.helpers.clear();
        self.read_capture = Some(Reads::new());
        let outcome = self.in_phase(phase, bindings, node, &Ty::Bool);
        let captured = self.read_capture.take().expect("read capture enabled");
        match outcome {
            Ok(_) => {
                let reads = captured
                    .into_iter()
                    .map(|(access, origin, index)| {
                        let fields = match access {
                            Access::Constant => &self.constants,
                            Access::Current | Access::Next => &self.variables,
                        };
                        Site {
                            name: fields[index].0.clone(),
                            access,
                            origin,
                        }
                    })
                    .collect();
                Ok(Observation::Known { reads })
            }
            Err(error)
                if matches!(
                    error.kind,
                    DiagnosticKind::Unsupported | DiagnosticKind::Cutoff
                ) =>
            {
                Ok(Observation::Unknown {
                    diagnostic: error.kind,
                    message: error.message,
                })
            }
            Err(error) => Err(error),
        }
    }

    pub(super) fn record_read(&mut self, read: Read) {
        let Some(captured) = &mut self.read_capture else {
            return;
        };
        let (access, index) = match read {
            Read::Constant(index) => (Access::Constant, index),
            Read::Current(index) => (Access::Current, index),
            Read::Next(index) => (Access::Next, index),
            Read::Binding(_) => return,
        };
        let origin = if self.visiting.is_empty() {
            Origin::Direct
        } else {
            Origin::Helper
        };
        captured.insert((access, origin, index));
    }
}
