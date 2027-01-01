//! Engine replies and transport-level diagnostics.

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use crate::{check::v2::DiagnosticKind, strict_json::Strict};

pub mod bundle;
pub mod check;
pub mod continuation;
pub mod contrast;
pub mod describe;
pub mod fairness;
pub mod observation;
pub mod recording;
pub mod reduction;
pub mod replay;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "bool", into = "bool")]
pub struct Status<const OK: bool>;

impl<const OK: bool> From<Status<OK>> for bool {
    fn from(_: Status<OK>) -> Self {
        OK
    }
}

impl<const OK: bool> TryFrom<bool> for Status<OK> {
    type Error = &'static str;

    fn try_from(value: bool) -> Result<Self, Self::Error> {
        if value == OK {
            Ok(Self)
        } else {
            Err("wrong wire reply status")
        }
    }
}

#[cfg(feature = "report-schema")]
impl<const OK: bool> schemars::JsonSchema for Status<OK> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        if OK { "WireSuccess" } else { "WireError" }.into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({"type": "boolean", "const": OK})
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(untagged, deny_unknown_fields)]
pub enum WireReply<T> {
    Success { ok: Status<true>, report: T },
    Failure { error: WireError, ok: Status<false> },
}

impl<T> WireReply<T> {
    pub fn success(report: T) -> Self {
        Self::Success { ok: Status, report }
    }

    pub fn failure(error: WireError) -> Self {
        Self::Failure { error, ok: Status }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum WireError {
    Diagnostic(WireDiagnostic),
    OutputBytes(OutputBytesCutoff),
}

impl WireError {
    pub fn kind(&self) -> DiagnosticKind {
        match self {
            Self::Diagnostic(diagnostic) => diagnostic.kind,
            Self::OutputBytes(_) => DiagnosticKind::Cutoff,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Diagnostic(diagnostic) => &diagnostic.message,
            Self::OutputBytes(cutoff) => &cutoff.message,
        }
    }
}

impl<'de> Deserialize<'de> for WireError {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let Strict(value) = Strict::deserialize(deserializer)?;
        let error = if value.get("limit").is_some() {
            OutputBytesCutoff::deserialize(&value).map(Self::OutputBytes)
        } else {
            WireDiagnostic::deserialize(&value).map(Self::Diagnostic)
        }
        .map_err(D::Error::custom)?;
        // Serde also accepts positional structs, omitted optional fields and
        // externally tagged unit enums. The wire schema requires records.
        if serde_json::to_value(&error).map_err(D::Error::custom)? != value {
            return Err(D::Error::custom("invalid wire diagnostic shape"));
        }
        Ok(error)
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct WireDiagnostic {
    pub kind: DiagnosticKind,
    pub message: String,
    pub span: Option<WireSpan>,
}

/// The gateway uses numeric byte offsets within a bounded input. Evidence
/// reports define their own decimal string span types.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct WireSpan {
    pub end: usize,
    pub start: usize,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct OutputBytesCutoff {
    kind: CutoffKind,
    limit: OutputLimit,
    message: String,
    span: (),
}

impl OutputBytesCutoff {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            kind: CutoffKind::Cutoff,
            limit: OutputLimit::OutputBytes,
            message: message.into(),
            span: (),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
enum CutoffKind {
    Cutoff,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
enum OutputLimit {
    OutputBytes,
}

#[cfg(feature = "report-schema")]
pub(crate) fn closed_reply_schema<T: schemars::JsonSchema>(records: &[&str]) -> schemars::Schema {
    let mut schema = crate::report_schema::for_serialize::<WireReply<T>>();
    let definitions = schema
        .as_object_mut()
        .expect("wire reply schema is an object")
        .get_mut("$defs")
        .and_then(serde_json::Value::as_object_mut)
        .expect("wire reply has local schema definitions");
    for record in records {
        definitions
            .get_mut(*record)
            .and_then(serde_json::Value::as_object_mut)
            .expect("wire reply contains the fixed record")
            .insert(
                "additionalProperties".into(),
                serde_json::Value::Bool(false),
            );
    }
    schema
}

mod operations;
pub use operations::{Operation, WIRE_OPERATION_ROOTS};
