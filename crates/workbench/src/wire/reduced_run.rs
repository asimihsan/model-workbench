// SPDX-License-Identifier: MPL-2.0
//! Execute one explicit reduced check. The worker delivers the trace inline.
use crate::{
    BindingStrategy, Diagnostic, DiagnosticKind, Document, ReducedCheckOptions, WorkUnits,
    check_reduced_safety_with_options,
};
use model_workbench_protocol::{
    check::v2::{ArtifactPublication, Engine},
    reduced_safety as wire,
    reduction_plan::Request,
};
use sha2::{Digest, Sha256};

pub(super) fn execute(
    document: &Document,
    request: Request<'static>,
) -> Result<wire::portable::Run<'static>, Diagnostic> {
    let strategy = (!request.classes.is_empty()).then_some(wire::BindingStrategy::Membership);
    let result = super::reduction::with_groups(&request, |groups| {
        check_reduced_safety_with_options(
            document,
            &request.scenario,
            &request.property,
            groups,
            ReducedCheckOptions {
                work_limit: request.work_limit.0,
                analysis_work_limit: request.analysis_work_limit.map(|cap| cap.0),
                include_trace: true,
                empty_cache: None,
                bindings: if groups.is_empty() {
                    BindingStrategy::Enumerate
                } else {
                    BindingStrategy::Membership
                },
            },
        )
    })?;
    let work = result.projection.stats.work;
    let checked = super::ReducedEvidence::try_from(result).map_err(|mut diagnostic| {
        diagnostic
            .message
            .push_str(&format!(" Reduced check used {work} work units."));
        diagnostic
    })?;
    let (publication, trace) = match checked.trace {
        Some(Ok(bytes)) => {
            let sha256 = crate::lower_hex(&Sha256::digest(&bytes));
            (
                ArtifactPublication::Saved {
                    sha256: sha256.into(),
                },
                Some(String::from_utf8(bytes).expect("encoded trace is JSON")),
            )
        }
        Some(Err(error)) => (
            ArtifactPublication::Failed {
                diagnostic: super::comparison::diagnostic(&error),
            },
            None,
        ),
        None => (ArtifactPublication::Unavailable, None),
    };
    let report = wire::Report {
        schema: wire::Schema::V1,
        engine: Engine {
            version: env!("CARGO_PKG_VERSION").into(),
            revision: option_env!("MODEL_WORKBENCH_REVISION").map(Into::into),
        },
        source_sha256: Some(document.source_sha256().to_owned().into()),
        request: wire::Request {
            scenario: request.scenario,
            property: request.property,
            classes: request.classes,
            work_limit: WorkUnits(request.work_limit.0),
            analysis_work_limit: request.analysis_work_limit,
            trace_requested: true,
            binding_strategy: strategy,
            empty_cache_limits: None,
        },
        check: wire::Check::Checked {
            result: checked.evidence,
        },
        binding_execution: checked.binding_execution,
        empty_cache_execution: None,
        trace: Some(publication),
    };
    let mut bytes = super::Capped::<{ wire::REPORT_BYTE_LIMIT }>(Vec::new());
    serde_json::to_writer(&mut bytes, &report).map_err(|_| {
        Diagnostic::new(
            DiagnosticKind::Cutoff,
            "reduced check exceeds its report byte limit",
        )
    })?;
    Ok(wire::portable::Run {
        kind: wire::portable::Version::V1,
        report,
        trace,
    })
}
