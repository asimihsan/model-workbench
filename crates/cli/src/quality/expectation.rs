use std::{collections::BTreeSet, fmt, num::NonZeroU64};

use model_workbench::{
    Diagnostic, DiagnosticKind, EntityCoverageProjection, EntityProjectionFinding, Judgement,
    PendingCoverageReason, judge_pending_coverage,
};
use serde::{Deserialize, Deserializer, de};
use serde_json::{Value, json};

use super::{ProbeReport, branch};
use crate::args;

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Expectation {
    #[serde(rename = "holds_with_all_pending")]
    AllPending {
        #[serde(deserialize_with = "count")]
        bindings: NonZeroU64,
    },
    #[serde(rename = "holds_with_entity_pending")]
    EntityPending {
        projection: EntityCoverageProjection,
    },
    #[serde(rename = "holds_with_visited_arms")]
    VisitedArms {
        #[serde(deserialize_with = "arm_indices")]
        arms: Vec<u8>,
    },
}

// A present expectation must be an object. In particular, null is not absence.
pub(super) fn present<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<Expectation>, D::Error> {
    struct ExpectationObject;

    impl<'de> de::Visitor<'de> for ExpectationObject {
        type Value = Option<Expectation>;

        fn expecting(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
            output.write_str("a quality expectation object")
        }

        fn visit_map<M: de::MapAccess<'de>>(self, fields: M) -> Result<Self::Value, M::Error> {
            Expectation::deserialize(de::value::MapAccessDeserializer::new(fields)).map(Some)
        }
    }

    input.deserialize_map(ExpectationObject)
}

fn count<'de, D: Deserializer<'de>>(input: D) -> Result<NonZeroU64, D::Error> {
    let text = String::deserialize(input)?;
    if text.bytes().all(|byte| byte.is_ascii_digit())
        && let Ok(bindings) = text.parse()
    {
        return Ok(bindings);
    }
    Err(serde::de::Error::custom(
        "bindings must be a positive decimal string within the u64 limit",
    ))
}

fn arm_indices<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<u8>, D::Error> {
    let arms = Vec::<u8>::deserialize(input)?;
    let distinct = arms.iter().copied().collect::<BTreeSet<_>>();
    if arms.is_empty() || distinct.len() != arms.len() || arms.iter().any(|arm| *arm >= 64) {
        return Err(de::Error::custom(
            "arms must contain unique zero-based indices from 0 to 63",
        ));
    }
    Ok(arms)
}

impl Expectation {
    pub(super) fn is_branch(&self) -> bool {
        matches!(self, Self::VisitedArms { .. })
    }

    pub(super) fn describe(&self) -> Value {
        match self {
            Self::AllPending { bindings } => json!({
                "kind": "holds_with_all_pending",
                "bindings": bindings.get().to_string(),
            }),
            Self::EntityPending { projection } => json!({
                "kind": "holds_with_entity_pending",
                "projection": projection,
            }),
            Self::VisitedArms { arms } => json!({
                "kind": "holds_with_visited_arms",
                "arms": arms,
            }),
        }
    }

    pub(super) fn projection(&self) -> Option<&EntityCoverageProjection> {
        match self {
            Self::AllPending { .. } | Self::VisitedArms { .. } => None,
            Self::EntityPending { projection } => Some(projection),
        }
    }

    pub(super) fn judge(
        &self,
        report: &Result<ProbeReport, Diagnostic>,
    ) -> Result<(Judgement, Option<&'static str>), Diagnostic> {
        if let Self::VisitedArms { arms } = self {
            return match report {
                Ok(ProbeReport::Branch(report)) => report.judge(arms),
                Ok(ProbeReport::Standard(_)) => {
                    Err(args::input("no branch observation for the expectation"))
                }
                Err(error) => Ok(branch::unresolved(error)),
            };
        }
        let report = match report {
            Err(error) => return Ok(self.unresolved(error)),
            Ok(ProbeReport::Standard(report)) => report,
            Ok(ProbeReport::Branch(_)) => {
                return Err(args::input("no temporal observation for the expectation"));
            }
        };
        if let Some(error) = &report.diagnostic {
            return Ok(self.unresolved(error));
        }
        let check = report
            .check
            .as_ref()
            .ok_or_else(|| args::input("pending coverage did not produce a temporal check"))?;
        let bindings = match self {
            Self::AllPending { bindings } => *bindings,
            Self::EntityPending { projection } => NonZeroU64::new(projection.entities.len() as u64)
                .ok_or_else(|| args::input("entity coverage has no expected entities"))?,
            Self::VisitedArms { .. } => {
                unreachable!("branch expectations are handled separately")
            }
        };
        let judged = judge_pending_coverage(check, bindings)?;
        if self.projection().is_some() && judged.judgement == Judgement::Met {
            match report
                .entity_projection
                .as_ref()
                .map(|report| report.finding)
            {
                Some(EntityProjectionFinding::Matches) => {}
                Some(EntityProjectionFinding::Mismatch) => {
                    return Ok((Judgement::Unmet, Some("entity_projection_mismatch")));
                }
                None => return Err(args::input("entity coverage has no projection observation")),
            }
        }
        let reason = judged.reason.map(|reason| match reason {
            PendingCoverageReason::BindingCoverageMismatch => "binding_coverage_mismatch",
            PendingCoverageReason::Violation => "violation",
            PendingCoverageReason::Cutoff => "cutoff",
            PendingCoverageReason::CheckDiagnostic => "error",
        });
        Ok((judged.judgement, reason))
    }

    fn unresolved(&self, error: &Diagnostic) -> (Judgement, Option<&'static str>) {
        (
            Judgement::Unresolved,
            Some(match error.kind {
                DiagnosticKind::Cutoff => "cutoff",
                DiagnosticKind::Unsupported if self.projection().is_some() => {
                    "unsupported_projection"
                }
                _ => "error",
            }),
        )
    }
}
