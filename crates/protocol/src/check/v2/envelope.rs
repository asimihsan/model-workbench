//! Complete single-check reports and their publication receipts.
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

use super::CheckResultV2;
use super::{
    CanonicalRows, DiagnosticKind, ExecutionMode, GenerationMode, SolverMode, StructuralProofPhase,
};
use crate::{Instance, WorkUnits};

mod proof;
pub use proof::ProofPublication;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "report-schema", schemars(rename = "Schema"))]
pub enum SingleSchema {
    #[serde(rename = "model-workbench/check/v2")]
    CheckV2,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Engine<'a> {
    pub version: Cow<'a, str>,
    pub revision: Option<Cow<'a, str>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct SelectionRequest<'a> {
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<PinnedRequest<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query_origin: Option<QueryOrigin<'a>>,
    #[serde(flatten)]
    pub options: RequestedOptions<'a>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum QueryOrigin<'a> {
    Declared {},
    Synthesized {
        #[cfg_attr(feature = "report-schema", schemars(regex(pattern = "^[a-f0-9]{64}$")))]
        original_source_sha256: Cow<'a, str>,
    },
    Unresolved {},
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct PinnedRequest<'a> {
    pub instance: Option<Cow<'a, Instance>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct RequestedOptions<'a> {
    pub solver: Option<SolverMode>,
    pub work_limit: WorkUnits,
    pub generation: GenerationMode,
    pub execution: ExecutionMode,
    pub symmetry: Option<Cow<'a, CanonicalRows>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "report-schema", schemars(extend(
    "not" = serde_json::json!({"required": ["result", "diagnostic"]}),
    "if" = receipt_requires_result(),
    "then" = matching_checked_phase(),
    "allOf" = [trace_requires_witness(), configuration_requires_instance(), pinned_requires_exhaustive()]
)))]
pub struct Report<'a> {
    pub schema: SingleSchema,
    pub engine: Engine<'a>,
    pub source_sha256: Option<Cow<'a, str>>,
    pub request: SelectionRequest<'a>,
    #[serde(flatten)]
    pub check: Check<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof: Option<ProofPublication<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<ArtifactPublication<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub configuration: Option<ArtifactPublication<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Check<'a> {
    Checked { result: Box<CheckResultV2<'a>> },
    Error { diagnostic: DiagnosticReport<'a> },
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct DiagnosticReport<'a> {
    pub kind: DiagnosticKind,
    pub message: Cow<'a, str>,
    pub span: Option<Span>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct Span {
    pub start: WorkUnits,
    pub end: WorkUnits,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case")]
#[cfg_attr(feature = "report-schema", schemars(rename = "Publication"))]
pub enum ArtifactPublication<'a> {
    Saved {
        #[cfg_attr(feature = "report-schema", schemars(regex(pattern = "^[a-f0-9]{64}$")))]
        sha256: Cow<'a, str>,
    },
    Failed {
        diagnostic: DiagnosticReport<'a>,
    },
    Unavailable,
}

#[cfg(feature = "report-schema")]
pub(super) fn configuration_requires_instance() -> serde_json::Value {
    use serde_json::json;

    receipt_matches_evidence(
        "configuration",
        json!({
            "required": ["instance", "verdict"],
            "properties": {
                "instance": {"type": "object"},
                "verdict": {"not": {"enum": ["no_admissible_configuration", "unsupported"]}}
            }
        }),
    )
}

#[cfg(feature = "report-schema")]
pub(super) fn trace_requires_witness() -> serde_json::Value {
    use serde_json::json;

    receipt_matches_evidence(
        "trace",
        json!({
            "required": ["verdict", "evidence"],
            "properties": {
                "verdict": {"enum": ["found", "violation"]},
                "evidence": {
                    "required": ["kind", "witness"],
                    "properties": {
                        "kind": {"const": "exhaustive"},
                        "witness": {"type": "object"}
                    }
                }
            }
        }),
    )
}

#[cfg(feature = "report-schema")]
fn receipt_matches_evidence(name: &str, result: serde_json::Value) -> serde_json::Value {
    use serde_json::json;

    let receipt_status = |status: serde_json::Value| {
        json!({
            "properties": {(name): {"properties": {"status": status}}}
        })
    };
    json!({
        "if": {"required": [name]},
        "then": {
            "if": {
                "required": ["result"],
                "properties": {"status": {"const": "checked"}, "result": result}
            },
            "then": receipt_status(json!({"enum": ["saved", "failed"]})),
            "else": receipt_status(json!({"const": "unavailable"}))
        }
    })
}

#[cfg(feature = "report-schema")]
pub(super) fn receipt_requires_result() -> serde_json::Value {
    serde_json::json!({
        "required": ["proof"],
        "properties": {"proof": {
            "type": "object",
            "required": ["status"],
            "properties": {"status": {"enum": ["saved", "failed"]}}
        }}
    })
}

#[cfg(feature = "report-schema")]
pub(super) fn matching_checked_phase() -> serde_json::Value {
    use serde_json::json;

    let phases = ["target", "facts"].map(|phase| json!({
        "properties": {
            "proof": {"properties": {"phase": {"const": phase}}},
            "result": {"required": ["evidence"], "properties": {"evidence": {
                "required": ["basis", "kind"],
                "properties": {
                    "kind": {"const": "structural_sat"},
                    "basis": {
                        "required": ["kind", "phase"],
                        "properties": {"kind": {"const": "checked_contradiction"}, "phase": {"const": phase}}
                    }
                }
            }}}
        }
    }));
    json!({"required": ["result"], "properties": {"status": {"const": "checked"}}, "anyOf": phases})
}

#[cfg(feature = "report-schema")]
fn pinned_requires_exhaustive() -> serde_json::Value {
    use serde_json::json;

    let requested_pin = json!({
        "required": ["request"],
        "properties": {"request": {"required": ["pinned"]}}
    });
    let marker = |field: &str, name: &str, value: &str| {
        json!({
            "required": ["result"],
            "properties": {"result": {
                "required": [field],
                "properties": {(field): {
                    "required": [name],
                    "properties": {(name): {"const": value}}
                }}
            }}
        })
    };
    json!({
        "allOf": [
            {
                "if": requested_pin,
                "then": {
                    "not": {"required": ["proof"]},
                    "properties": {"request": {"properties": {
                        "solver": {"not": {"const": "owned"}}
                    }}},
                    "if": {"properties": {"status": {"const": "checked"}}},
                    "then": {
                        "properties": {
                            "request": {"properties": {"pinned": {
                                "properties": {"instance": {"type": "object"}},
                                "required": ["instance"]
                            }}},
                            "result": {
                                "properties": {
                                    "expectation": {"type": "null"},
                                    "judgement": {"type": "null"},
                                    "evidence": {
                                        "required": ["generation"],
                                        "properties": {
                                            "kind": {"const": "exhaustive"},
                                            "generation": {"const": "pinned"}
                                        }
                                    },
                                    "solver": {
                                        "properties": {
                                            "selected": {"const": "exhaustive"},
                                            "reason": {"const": "pinned_configuration"}
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            },
            {
                "if": {"anyOf": [
                    marker("solver", "reason", "pinned_configuration"),
                    marker("evidence", "generation", "pinned")
                ]},
                "then": requested_pin
            }
        ]
    })
}
