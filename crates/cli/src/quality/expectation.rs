use std::{fmt, num::NonZeroU64};

use model_workbench::{
    Diagnostic, DiagnosticKind, EntityCoverageProjection, EntityProjectionFinding, Judgement,
    PendingCoverageReason, QualityReport, judge_pending_coverage,
};
use serde::{Deserialize, Deserializer, de};
use serde_json::{Value, json};

use crate::args;

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Expectation {
    HoldsWithAllPending {
        #[serde(deserialize_with = "count")]
        bindings: NonZeroU64,
    },
    HoldsWithEntityPending {
        projection: EntityCoverageProjection,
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

impl Expectation {
    pub(super) fn describe(&self) -> Value {
        match self {
            Self::HoldsWithAllPending { bindings } => json!({
                "kind": "holds_with_all_pending",
                "bindings": bindings.get().to_string(),
            }),
            Self::HoldsWithEntityPending { projection } => json!({
                "kind": "holds_with_entity_pending",
                "projection": projection,
            }),
        }
    }

    pub(super) fn projection(&self) -> Option<&EntityCoverageProjection> {
        match self {
            Self::HoldsWithAllPending { .. } => None,
            Self::HoldsWithEntityPending { projection } => Some(projection),
        }
    }

    pub(super) fn judge(
        &self,
        report: &Result<QualityReport, Diagnostic>,
    ) -> Result<(Judgement, Option<&'static str>), Diagnostic> {
        let report = match report {
            Err(error) => return Ok(self.unresolved(error)),
            Ok(report) => report,
        };
        if let Some(error) = &report.diagnostic {
            return Ok(self.unresolved(error));
        }
        let check = report
            .check
            .as_ref()
            .ok_or_else(|| args::input("pending coverage did not produce a temporal check"))?;
        let bindings = match self {
            Self::HoldsWithAllPending { bindings } => *bindings,
            Self::HoldsWithEntityPending { projection } => {
                NonZeroU64::new(projection.entities.len() as u64)
                    .ok_or_else(|| args::input("entity coverage has no expected entities"))?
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
