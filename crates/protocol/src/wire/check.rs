//! Query selection and execution options at the engine boundary.

use std::borrow::Cow;

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeOwned, Error as _, IntoDeserializer},
};

use crate::{
    WorkUnits,
    check::v2::{CanonicalRows, ExecutionMode, GenerationMode, SolverMode},
    strict_json::Strict,
};

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum CheckRequest<'a> {
    Check(OrdinaryCheckArguments<'a>),
    CheckPinned(PinnedCheckArguments<'a>),
    CheckVerified(VerifiedCheckArguments<'a>),
}

impl<'de> Deserialize<'de> for CheckRequest<'_> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let Strict(mut request) = Strict::deserialize(deserializer)?;
        let fields = request
            .as_object_mut()
            .ok_or_else(|| D::Error::custom("expected a check request object"))?;
        let operation = fields.remove("operation");
        let decoded = match operation.as_ref().and_then(serde_json::Value::as_str) {
            Some("check") => OrdinaryCheckArguments::deserialize(&request).map(Self::Check),
            Some("check_pinned") => {
                PinnedCheckArguments::deserialize(&request).map(Self::CheckPinned)
            }
            Some("check_verified") => {
                VerifiedCheckArguments::deserialize(&request).map(Self::CheckVerified)
            }
            _ => return Err(D::Error::custom("expected a check operation")),
        };
        decoded.map_err(D::Error::custom)
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct OrdinaryCheckArguments<'a> {
    pub source: Cow<'a, str>,
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    #[serde(default, deserialize_with = "check_options")]
    pub options: CheckOptions,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_trace: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_instance: bool,
}

macro_rules! ordinary_presentation_policy {
    ($($flag:ident),+ $(,)?) => {
        #[cfg(feature = "report-schema")]
        const ORDINARY_PRESENTATION_FLAGS: &[&str] = &[$(stringify!($flag)),+];

        impl OrdinaryCheckArguments<'_> {
            pub fn requires_presentation(&self) -> bool {
                $(self.$flag)||+
            }
        }
    };
}

ordinary_presentation_policy!(include_trace, include_instance);
pub const PINNED_CHECK_PRESENTATION: bool = false;
pub const VERIFIED_CHECK_PRESENTATION: bool = true;

#[cfg(feature = "report-schema")]
pub(crate) fn request_schema() -> schemars::Schema {
    let mut schema = crate::report_schema::for_deserialize::<CheckRequest<'static>>();
    schema.insert(
        "x-workbench-presentation-policy".into(),
        serde_json::json!({
            "check": ORDINARY_PRESENTATION_FLAGS,
            "check_pinned": PINNED_CHECK_PRESENTATION,
            "check_verified": VERIFIED_CHECK_PRESENTATION,
        }),
    );
    schema
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct PinnedCheckArguments<'a> {
    pub source: Cow<'a, str>,
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    pub instance: Cow<'a, str>,
    #[serde(default, deserialize_with = "check_options")]
    pub options: CheckOptions,
}

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct VerifiedCheckArguments<'a> {
    pub source: Cow<'a, str>,
    pub scenario: Cow<'a, str>,
    pub property: Cow<'a, str>,
    #[serde(deserialize_with = "string_enum")]
    pub solver: SolverMode,
    #[serde(
        default,
        deserialize_with = "supplied_instance",
        skip_serializing_if = "Option::is_none"
    )]
    #[cfg_attr(feature = "report-schema", schemars(with = "Cow<'a, str>"))]
    pub instance: Option<Cow<'a, str>>,
    #[serde(default, deserialize_with = "check_options")]
    pub options: CheckOptions,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CheckOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_limit: Option<WorkUnits>,
    #[serde(default, deserialize_with = "string_enum")]
    pub generation: GenerationMode,
    #[serde(default, deserialize_with = "string_enum")]
    pub execution: ExecutionMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symmetry: Option<CanonicalRows>,
}

fn check_options<'de, D: Deserializer<'de>>(d: D) -> Result<CheckOptions, D::Error> {
    let Strict(options) = Strict::deserialize(d)?;
    if !options.is_object()
        || options
            .get("symmetry")
            .is_some_and(|symmetry| !symmetry.is_object() && !symmetry.is_null())
    {
        return Err(D::Error::custom("check options must be JSON records"));
    }
    CheckOptions::deserialize(&options).map_err(D::Error::custom)
}

pub(crate) fn string_enum<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    d: D,
) -> Result<T, D::Error> {
    T::deserialize(String::deserialize(d)?.into_deserializer())
}

fn supplied_instance<'de, 'a, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Cow<'a, str>>, D::Error> {
    String::deserialize(d).map(|text| Some(Cow::Owned(text)))
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum VerifiedCheckKind {
    VerifiedCheck,
}

/// A solver report with the exact portable artifacts needed for replay.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct VerifiedCheckReport<'a> {
    pub kind: VerifiedCheckKind,
    pub result: crate::check::v2::CheckResultV2<'a>,
    pub instance_artifact: Option<String>,
    pub trace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "report-schema", schemars(with = "String"))]
    pub pin_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "report-schema", schemars(with = "Vec<String>"))]
    pub canonical_keys: Option<&'a [String]>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum OrdinaryOutcome {
    Holds,
    Found,
    Violation,
    Unreachable,
    InstanceFound,
    InstanceNotFound,
    Cutoff,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct OrdinaryCheckFields<'a> {
    pub selection: &'a crate::SelectionInfo,
    pub outcome: OrdinaryOutcome,
    pub expectation: Option<crate::check::v2::Expectation>,
    pub engine: crate::check::v2::GenerationEngine,
    pub coverage: crate::check::v2::Coverage,
    pub execution: crate::check::v2::ExecutionInfo,
    pub stats: crate::check::v2::CheckStatistics,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "report-schema", schemars(with = "Vec<String>"))]
    pub canonical_keys: Option<&'a [String]>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum OrdinaryKind {
    Check,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TraceKind {
    CheckTraceV1,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ArtifactsKind {
    CheckArtifactsV1,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum OrdinaryCheckReport<'a> {
    Full(FullCheckReport<'a>),
    Trace(TraceCheckReport<'a>),
    Instance(InstanceCheckReport<'a>),
    InstanceAndTrace(InstanceAndTraceCheckReport<'a>),
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct FullCheckReport<'a> {
    pub kind: OrdinaryKind,
    #[serde(flatten)]
    pub check: OrdinaryCheckFields<'a>,
    pub instance: Option<&'a crate::Instance>,
    pub witness: Option<&'a crate::Witness>,
    pub lasso: Option<&'a crate::Lasso>,
    pub instance_artifact: Option<String>,
    pub trace: Option<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TraceCheckReport<'a> {
    pub kind: TraceKind,
    #[serde(flatten)]
    pub check: OrdinaryCheckFields<'a>,
    #[serde(flatten)]
    pub request: AttachmentRequest<'a>,
    #[serde(flatten)]
    pub trace: TraceAttachment,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct InstanceCheckReport<'a> {
    pub kind: ArtifactsKind,
    #[serde(flatten)]
    pub check: OrdinaryCheckFields<'a>,
    #[serde(flatten)]
    pub request: AttachmentRequest<'a>,
    #[serde(flatten)]
    pub instance: InstanceAttachment,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct InstanceAndTraceCheckReport<'a> {
    pub kind: ArtifactsKind,
    #[serde(flatten)]
    pub check: OrdinaryCheckFields<'a>,
    #[serde(flatten)]
    pub request: AttachmentRequest<'a>,
    #[serde(flatten)]
    pub instance: InstanceAttachment,
    #[serde(flatten)]
    pub trace: TraceAttachment,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct AttachmentRequest<'a> {
    pub source_sha256: &'a str,
    pub generation: GenerationMode,
    pub work_limit: Option<WorkUnits>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct InstanceAttachment {
    pub instance_artifact: Option<String>,
    pub instance_sha256: Option<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
pub struct TraceAttachment {
    pub trace: Option<String>,
    pub trace_sha256: Option<String>,
}

#[cfg(feature = "report-schema")]
pub(crate) fn ordinary_reply_schema() -> schemars::Schema {
    super::closed_reply_schema::<OrdinaryCheckReport<'static>>(&[
        "SelectionInfo",
        "CheckStatistics",
        "ExecutionInfo",
    ])
}
