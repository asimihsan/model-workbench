//! Source-bound, complete configuration artifacts, independent of witness traces.
use crate::strict_json::{Strict, binding_shapes, unique};
use crate::{CheckReport, Diagnostic, DiagnosticKind, Document, Instance, SolverCheckReport};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, Write};

pub const INSTANCE_BYTE_LIMIT: usize = 16 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    version: u32,
    sha256: String,
    payload: Payload,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    source_sha256: String,
    model: String,
    origin_scenario: String,
    instance: Instance,
}

/// Save the complete configuration selected by a successful check.
pub fn encode_instance(report: &CheckReport) -> Result<Vec<u8>, Diagnostic> {
    let instance = report
        .instance
        .clone()
        .ok_or_else(|| bad("check produced no configuration"))?;
    encode_configuration(
        &report.source_sha256,
        &report.selection.model,
        &report.selection.scenario,
        instance,
    )
}

/// Save the typed configuration retained by an exhaustive or structural solver check.
/// For a checked absence, this configuration can witness admissibility of the facts.
pub fn encode_solver_instance(report: &SolverCheckReport) -> Result<Vec<u8>, Diagnostic> {
    let instance = report
        .instance()
        .cloned()
        .ok_or_else(|| bad("check produced no configuration"))?;
    let selection = report.selection();
    encode_configuration(
        &report.source_sha256,
        &selection.model,
        &selection.scenario,
        instance,
    )
}

pub(crate) fn encode_configuration(
    source_sha256: &str,
    model: &str,
    scenario: &str,
    instance: Instance,
) -> Result<Vec<u8>, Diagnostic> {
    let payload = Payload {
        source_sha256: source_sha256.to_owned(),
        model: model.to_owned(),
        origin_scenario: scenario.to_owned(),
        instance,
    };
    let bytes = bounded(&payload)?;
    let envelope = Envelope {
        version: 1,
        sha256: crate::lower_hex(&Sha256::digest(bytes)),
        payload,
    };
    bounded(&envelope)
}

/// Decode source-bound data. `check_instance` validates destination-scenario admission.
pub fn decode_instance(document: &Document, bytes: &[u8]) -> Result<Instance, Diagnostic> {
    if bytes.len() > INSTANCE_BYTE_LIMIT {
        return Err(too_large());
    }
    let Strict(json) = serde_json::from_slice::<Strict>(bytes)
        .map_err(|e| bad(format!("invalid configuration JSON: {e}")))?;
    let payload = &json["payload"];
    let instance = &payload["instance"];
    if !json.is_object()
        || !payload.is_object()
        || !instance.is_object()
        || !instance["scope"].is_object()
        || !binding_shapes(&instance["bindings"])
    {
        return Err(bad("configuration records must be JSON objects"));
    }
    let envelope: Envelope =
        serde_json::from_value(json).map_err(|e| bad(format!("invalid configuration: {e}")))?;
    if envelope.version != 1 {
        return Err(bad("unsupported configuration version"));
    }
    if envelope.payload.source_sha256 != document.source_sha256 {
        return Err(bad("configuration source digest does not match this model"));
    }
    let digest = crate::lower_hex(&Sha256::digest(bounded(&envelope.payload)?));
    if digest != envelope.sha256 {
        return Err(bad("configuration payload digest mismatch"));
    }
    let payload = envelope.payload;
    if payload.model != crate::elaborate::model_name(document.tree.root())
        || payload.origin_scenario.is_empty()
    {
        return Err(bad("missing configuration provenance"));
    }
    if !unique(payload.instance.bindings.iter().map(|b| b.name.as_str()))
        || payload
            .instance
            .scope
            .values()
            .any(|names| !unique(names.iter().map(String::as_str)))
    {
        return Err(bad("duplicate configuration binding or atom"));
    }
    // Decode values now to reject malformed ordering and unknown atoms. Semantic
    // type/fact validation remains in the target check's single shared meter.
    let names = payload
        .instance
        .bindings
        .iter()
        .map(|b| b.name.clone())
        .collect::<Vec<_>>();
    crate::bindings::decode(
        &payload.instance.scope,
        &names,
        &payload.instance.bindings,
        &model_workbench_core::Meter::new(None),
    )?;
    Ok(payload.instance)
}
fn bounded(value: &impl Serialize) -> Result<Vec<u8>, Diagnostic> {
    let mut output = Capped(Vec::new());
    serde_json::to_writer(&mut output, value).map_err(|e| {
        if e.io_error_kind() == Some(io::ErrorKind::FileTooLarge) {
            too_large()
        } else {
            bad(e.to_string())
        }
    })?;
    Ok(output.0)
}
struct Capped(Vec<u8>);
impl Write for Capped {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > INSTANCE_BYTE_LIMIT - self.0.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn bad(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DiagnosticKind::Input, message)
}
fn too_large() -> Diagnostic {
    Diagnostic::new(
        DiagnosticKind::Cutoff,
        format!("configuration exceeds {INSTANCE_BYTE_LIMIT} bytes"),
    )
}
