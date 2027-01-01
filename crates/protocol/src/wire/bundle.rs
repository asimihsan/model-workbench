//! A versioned bundle of explicit in-memory model sources.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use crate::strict_json::Strict;

pub const BUNDLE_MANIFEST_BYTE_LIMIT: usize = 2 * 1024 * 1024;
pub const BUNDLE_ID_BYTE_LIMIT: usize = 64;
pub const BUNDLE_PRESENTATION: bool = false;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
enum Schema {
    #[serde(rename = "model-workbench/source-bundle/v1")]
    V1,
}

/// The original ordered sources and dependency names, before resolution.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct SourceBundle(ManifestRecord);

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct ManifestRecord {
    schema: Schema,
    sources: Vec<BundleSource>,
}

/// A named model source and its explicit dependencies within the bundle.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BundleSource {
    pub id: String,
    pub source: String,
    pub requires: Vec<String>,
}

impl SourceBundle {
    pub fn sources(&self) -> &[BundleSource] {
        &self.0.sources
    }
}

impl<'de> Deserialize<'de> for SourceBundle {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(value) = Strict::deserialize(d)?;
        if !value["schema"].is_string()
            || !value["sources"]
                .as_array()
                .is_some_and(|sources| sources.iter().all(serde_json::Value::is_object))
        {
            return Err(D::Error::custom(
                "source bundle and its sources must use JSON records",
            ));
        }
        ManifestRecord::deserialize(value)
            .map(Self)
            .map_err(D::Error::custom)
    }
}

pub fn valid_bundle_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= BUNDLE_ID_BYTE_LIMIT
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum BundleRequest<'a> {
    ResolveBundle(BundleArguments<'a>),
}

impl<'de> Deserialize<'de> for BundleRequest<'_> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(mut input) = Strict::deserialize(d)?;
        let fields = input
            .as_object_mut()
            .ok_or_else(|| D::Error::custom("expected a bundle request object"))?;
        let operation = fields.remove("operation");
        if operation.as_ref().and_then(serde_json::Value::as_str) != Some("resolve_bundle") {
            return Err(D::Error::custom("expected the resolve_bundle operation"));
        }
        BundleArguments::deserialize(input)
            .map(Self::ResolveBundle)
            .map_err(D::Error::custom)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BundleArguments<'a> {
    pub entry: Cow<'a, str>,
    pub bundle: SourceBundle,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BundleReport<'a> {
    ResolvedBundle { source: &'a str },
}

#[cfg(feature = "report-schema")]
pub(crate) fn request_schema() -> schemars::Schema {
    let mut schema = crate::report_schema::for_deserialize::<BundleRequest<'static>>();
    schema.insert(
        "x-workbench-presentation-policy".into(),
        serde_json::json!({"resolve_bundle": BUNDLE_PRESENTATION}),
    );
    schema
}

#[cfg(feature = "report-schema")]
pub(crate) fn reply_schema() -> schemars::Schema {
    crate::report_schema::for_serialize::<super::WireReply<BundleReport<'static>>>()
}
