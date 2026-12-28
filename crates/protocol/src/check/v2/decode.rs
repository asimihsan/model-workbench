use std::collections::BTreeMap;

use serde::de::Error as _;
use serde_json::{Error, Value};

use super::{
    Basis, Budget, CheckResultV2, Evidence, ExecutionMode, Expectation, GenerationEngine,
    InitializationFallback, Judgement, SolverEngine, SolverMode, SolverSelectionReason,
    StructuralProofPhase, VERIFIED_STRUCTURAL_WORK_VERSION, Verdict, Work,
};
use crate::{
    Binding,
    strict_json::{Strict, binding_shapes},
};

impl CheckResultV2<'static> {
    /// Parse an owned result from a single report or batch row. The input is
    /// limited to 16 MiB. This checks the reporting contract. Replaying the
    /// model or checking the solver evidence requires the verification engine.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > 16 * 1024 * 1024 {
            return Err(Error::custom("check result exceeds 16 MiB"));
        }
        let Strict(value) = serde_json::from_slice(bytes)?;
        Self::from_strict_value(value)
    }

    pub(crate) fn from_strict_value(value: Value) -> Result<Self, Error> {
        if !result_shape(&value) {
            return Err(Error::custom("invalid check result shape"));
        }
        let result: Self = serde_json::from_value(value)?;
        result.validate()?;
        Ok(result)
    }
}

impl CheckResultV2<'_> {
    /// Check that this result describes the supplied pinned assignment.
    /// An early cutoff can precede checking the fixed scenario bindings.
    pub fn matches_pin(&self, supplied: &crate::Instance) -> bool {
        let Some(bindings) = unique_bindings(&supplied.bindings) else {
            return false;
        };
        self.solver.reason == SolverSelectionReason::PinnedConfiguration
            && self.selection.scope == supplied.scope
            && (self.verdict == Verdict::Cutoff
                || self
                    .selection
                    .bindings
                    .iter()
                    .all(|binding| bindings.get(binding.name.as_str()) == Some(&&binding.value)))
            && self.instance.as_ref().is_none_or(|actual| {
                actual.scope == supplied.scope
                    && unique_bindings(&actual.bindings).as_ref() == Some(&bindings)
            })
    }

    pub(super) fn validate(&self) -> Result<(), Error> {
        if !valid_digest(&self.source_sha256) {
            return Err(Error::custom("invalid check source digest"));
        }

        let expected_judgement = match self.verdict {
            Verdict::NoAdmissibleConfiguration | Verdict::Unsupported => None,
            Verdict::Cutoff => self.expectation.map(|_| Judgement::Unresolved),
            _ => self.expectation.map(|expectation| {
                if Verdict::from(expectation) == self.verdict {
                    Judgement::Met
                } else {
                    Judgement::Unmet
                }
            }),
        };
        if self.judgement != expected_judgement {
            return Err(Error::custom(
                "check judgement disagrees with the verdict and expectation",
            ));
        }

        if !self.valid_selection() {
            return Err(Error::custom(
                "check selection disagrees with the request or instance",
            ));
        }
        let compatible = match (&self.solver.selected, &self.evidence) {
            (
                SolverEngine::Exhaustive,
                Evidence::Exhaustive {
                    execution,
                    stats,
                    witness,
                    lasso,
                    ..
                },
            ) => {
                let valid_execution = execution.initialization_fallback.is_none_or(|reason| {
                    !execution.direct_initialization
                        && (execution.mode == ExecutionMode::Enumerate)
                            == (reason == InitializationFallback::RequestedEnumeration)
                });
                valid_execution
                    && !matches!(
                        self.verdict,
                        Verdict::Unsupported | Verdict::NoAdmissibleConfiguration
                    )
                    && stats.work.0 <= self.work_limit.0
                    && stats.structural_work.0.checked_add(stats.transition_work.0)
                        == Some(stats.work.0)
                    && (witness.is_none()
                        || matches!(self.verdict, Verdict::Found | Verdict::Violation))
                    && lasso.as_ref().is_none_or(|lasso| {
                        self.verdict == Verdict::Violation
                            && witness.as_ref().is_some_and(|witness| {
                                lasso.trigger <= lasso.loop_start
                                    && (lasso.loop_start as usize) < witness.steps.len()
                            })
                    })
            }
            (SolverEngine::Exhaustive, Evidence::ExhaustiveNoInstance) => {
                self.verdict == Verdict::NoAdmissibleConfiguration && self.instance.is_none()
            }
            (SolverEngine::Owned, Evidence::StructuralSat(report)) => {
                self.valid_sat_basis(&report.basis, &report.work)
                    && valid_sat_work(&report.work, self.work_limit.0)
            }
            _ => false,
        };
        if !compatible {
            return Err(Error::custom(
                "check evidence disagrees with the selected engine, verdict, or budget",
            ));
        }
        Ok(())
    }

    fn valid_selection(&self) -> bool {
        use SolverSelectionReason::{Explicit, SupportedStructuralQuery};

        let matching_request = match self.solver.requested {
            Some(SolverMode::Owned) => self.solver.selected == SolverEngine::Owned,
            Some(SolverMode::Exhaustive) => self.solver.selected == SolverEngine::Exhaustive,
            Some(SolverMode::Auto) | None => true,
        };
        let matching_reason = match self.solver.selected {
            SolverEngine::Owned => match self.solver.reason {
                Explicit => self.solver.requested == Some(SolverMode::Owned),
                SupportedStructuralQuery => {
                    matches!(self.solver.requested, None | Some(SolverMode::Auto))
                }
                _ => false,
            },
            SolverEngine::Exhaustive => self.solver.reason != SupportedStructuralQuery,
        };
        let pinned = self.solver.reason == SolverSelectionReason::PinnedConfiguration;
        let pinned_generation = matches!(
            self.evidence,
            Evidence::Exhaustive {
                generation: GenerationEngine::Pinned,
                ..
            }
        );
        matching_request
            && matching_reason
            && pinned == pinned_generation
            && (!pinned || self.expectation.is_none())
            && self.valid_instance()
    }

    fn valid_instance(&self) -> bool {
        let Some(selected) = unique_bindings(&self.selection.bindings) else {
            return false;
        };
        self.instance.as_ref().is_none_or(|instance| {
            instance.scope == self.selection.scope
                && unique_bindings(&instance.bindings).is_some_and(|assigned| {
                    selected
                        .iter()
                        .all(|(name, value)| assigned.get(name) == Some(value))
                })
        })
    }

    fn valid_sat_basis(&self, basis: &Basis, work: &Work) -> bool {
        use StructuralProofPhase::{Facts, Target};

        let phases = [
            work.target.is_some(),
            work.facts.is_some(),
            work.typed_verification.is_some(),
            work.proof_verification.is_some(),
        ];
        match basis {
            Basis::TypedTargetWitness => {
                matches!(self.verdict, Verdict::InstanceFound | Verdict::Violation)
                    && self.instance.is_some()
                    && phases == [true, false, true, false]
            }
            Basis::ReportedContradiction { phase } | Basis::CheckedContradiction { phase } => {
                let claim = match phase {
                    Target => {
                        matches!(self.verdict, Verdict::Holds | Verdict::InstanceNotFound)
                            && self.instance.is_some()
                    }
                    Facts => {
                        self.verdict == Verdict::NoAdmissibleConfiguration
                            && self.instance.is_none()
                    }
                };
                let checked = matches!(basis, Basis::CheckedContradiction { .. });
                claim
                    && matches!(work.budget, Budget::Verified { .. }) == checked
                    && phases == [true, true, *phase == Target, checked]
            }
            Basis::Incomplete { .. } => self.verdict == Verdict::Cutoff,
            Basis::Unsupported => self.verdict == Verdict::Unsupported && self.instance.is_none(),
        }
    }
}

pub(super) fn unique_bindings(bindings: &[Binding]) -> Option<BTreeMap<&str, &crate::Value>> {
    let mut values = BTreeMap::new();
    for binding in bindings {
        if values
            .insert(binding.name.as_str(), &binding.value)
            .is_some()
        {
            return None;
        }
    }
    Some(values)
}

fn valid_sat_work(work: &Work, limit: u64) -> bool {
    let phases = [
        &work.target,
        &work.facts,
        &work.typed_verification,
        &work.proof_verification,
    ];
    let verified = matches!(work.budget, Budget::Verified { .. });
    let mut remaining = limit;
    for phase in phases.into_iter().flatten() {
        if phase.used.0 > phase.limit.0
            || phase.used.0 > remaining
            || phase.limit.0 > limit
            || (verified && phase.limit.0 != remaining)
        {
            return false;
        }
        remaining -= phase.used.0;
    }
    match work.budget {
        Budget::LegacySplit => work.proof_verification.is_none(),
        Budget::Verified { version, used } => {
            version == VERIFIED_STRUCTURAL_WORK_VERSION && used.0 == limit - remaining
        }
    }
}

pub(super) fn result_shape(value: &Value) -> bool {
    let selection = &value["selection"];
    let instance = &value["instance"];
    let evidence = &value["evidence"];
    value.is_object()
        && selection.is_object()
        && binding_shapes(&selection["bindings"])
        && value["solver"].is_object()
        && instance_shape(instance)
        && match evidence["kind"].as_str() {
            Some("exhaustive") => {
                evidence["execution"].is_object()
                    && evidence["stats"].is_object()
                    && witness_shape(&evidence["witness"])
                    && (evidence["lasso"].is_null()
                        || (evidence["lasso"].is_object()
                            && binding_shapes(&evidence["lasso"]["grounding"])))
            }
            Some("exhaustive_no_instance") => true,
            Some("structural_sat") => {
                let work = &evidence["work"];
                work.is_object()
                    && work["budget"].is_object()
                    && [
                        "target",
                        "facts",
                        "typed_verification",
                        "proof_verification",
                    ]
                    .into_iter()
                    .all(|key| work[key].is_null() || work[key].is_object())
                    && evidence["basis"].is_object()
            }
            _ => false,
        }
}

pub(super) fn instance_shape(value: &Value) -> bool {
    value.is_null()
        || (value.is_object() && value["scope"].is_object() && binding_shapes(&value["bindings"]))
}

fn witness_shape(value: &Value) -> bool {
    value.is_null()
        || (value.is_object()
            && binding_shapes(&value["initial"])
            && value["steps"].as_array().is_some_and(|steps| {
                steps.iter().all(|step| {
                    step.is_object()
                        && binding_shapes(&step["arguments"])
                        && binding_shapes(&step["destination"])
                })
            }))
}

impl From<Expectation> for Verdict {
    fn from(expectation: Expectation) -> Self {
        match expectation {
            Expectation::Holds => Self::Holds,
            Expectation::Found => Self::Found,
            Expectation::Violation => Self::Violation,
            Expectation::Unreachable => Self::Unreachable,
            Expectation::InstanceFound => Self::InstanceFound,
            Expectation::InstanceNotFound => Self::InstanceNotFound,
        }
    }
}

pub(super) fn valid_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
