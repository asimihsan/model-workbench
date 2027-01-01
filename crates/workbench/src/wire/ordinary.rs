// SPDX-License-Identifier: MPL-2.0
//! Present ordinary and pinned checks, with or without portable attachments.

use model_workbench_protocol::{
    WorkUnits,
    wire::check::{
        ArtifactsKind, AttachmentRequest, FullCheckReport, InstanceAndTraceCheckReport,
        InstanceAttachment, InstanceCheckReport, OrdinaryCheckFields, OrdinaryCheckReport,
        OrdinaryKind, OrdinaryOutcome, TraceAttachment, TraceCheckReport, TraceKind,
    },
};
use sha2::{Digest, Sha256};

use super::{CheckOptions, Diagnostic, Json};

pub(super) struct OrdinaryResult {
    report: crate::CheckReport,
    options: Option<CheckOptions>,
    trace: bool,
    instance: bool,
    instance_artifact: Option<String>,
    trace_artifact: Option<String>,
}

pub(super) fn prepare(
    report: crate::CheckReport,
    options: Option<CheckOptions>,
    trace: bool,
    instance: bool,
) -> Result<OrdinaryResult, Diagnostic> {
    let instance_artifact = report
        .instance
        .as_ref()
        .map(|_| crate::encode_instance(&report).map(json_text))
        .transpose()?;
    let trace_artifact = report
        .witness
        .as_ref()
        .map(|_| crate::encode_trace(&report).map(json_text))
        .transpose()?;

    Ok(OrdinaryResult {
        report,
        options,
        trace,
        instance,
        instance_artifact,
        trace_artifact,
    })
}

impl OrdinaryResult {
    pub(super) fn canonical(self) -> Result<Json, Diagnostic> {
        let Self {
            report,
            options,
            trace,
            instance,
            instance_artifact,
            trace_artifact,
        } = self;
        let check = OrdinaryCheckFields {
            selection: &report.selection,
            outcome: outcome(report.outcome),
            expectation: report.expectation.map(Into::into),
            engine: report.engine.into(),
            coverage: report.coverage.into(),
            execution: report.execution.into(),
            stats: report.stats.into(),
            canonical_keys: options
                .as_ref()
                .and_then(|options| options.symmetry.as_ref().map(|rows| rows.keys.as_slice())),
        };
        let presentation = if let Some(options) = options.as_ref().filter(|_| trace || instance) {
            let request = AttachmentRequest {
                source_sha256: &report.source_sha256,
                generation: options.generation,
                work_limit: options.work_limit.map(WorkUnits),
            };
            let trace_attachment = || TraceAttachment {
                trace_sha256: digest(trace_artifact.as_deref()),
                trace: trace_artifact,
            };
            if instance {
                let instance = InstanceAttachment {
                    instance_sha256: digest(instance_artifact.as_deref()),
                    instance_artifact,
                };
                if trace {
                    OrdinaryCheckReport::InstanceAndTrace(InstanceAndTraceCheckReport {
                        kind: ArtifactsKind::CheckArtifactsV1,
                        check,
                        request,
                        instance,
                        trace: trace_attachment(),
                    })
                } else {
                    OrdinaryCheckReport::Instance(InstanceCheckReport {
                        kind: ArtifactsKind::CheckArtifactsV1,
                        check,
                        request,
                        instance,
                    })
                }
            } else {
                OrdinaryCheckReport::Trace(TraceCheckReport {
                    kind: TraceKind::CheckTraceV1,
                    check,
                    request,
                    trace: trace_attachment(),
                })
            }
        } else {
            OrdinaryCheckReport::Full(FullCheckReport {
                kind: OrdinaryKind::Check,
                check,
                instance: report.instance.as_ref(),
                witness: report.witness.as_ref(),
                lasso: report.lasso.as_ref(),
                instance_artifact,
                trace: trace_artifact,
            })
        };
        super::response::canonical_report(presentation)
    }
}

pub(super) fn outcome(value: crate::Outcome) -> OrdinaryOutcome {
    match value {
        crate::Outcome::Holds => OrdinaryOutcome::Holds,
        crate::Outcome::Found => OrdinaryOutcome::Found,
        crate::Outcome::Violation => OrdinaryOutcome::Violation,
        crate::Outcome::Unreachable => OrdinaryOutcome::Unreachable,
        crate::Outcome::InstanceFound => OrdinaryOutcome::InstanceFound,
        crate::Outcome::InstanceNotFound => OrdinaryOutcome::InstanceNotFound,
        crate::Outcome::Cutoff => OrdinaryOutcome::Cutoff,
    }
}

fn json_text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).expect("JSON UTF-8")
}

fn digest(artifact: Option<&str>) -> Option<String> {
    artifact.map(|value| crate::lower_hex(&Sha256::digest(value.as_bytes())))
}
