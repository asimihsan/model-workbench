//! Public operands for resolving one entry in exact bundle JSON text.

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};

use super::bounded::Text;
use crate::{
    strict_json::Strict,
    wire::bundle::{BUNDLE_MANIFEST_BYTE_LIMIT, valid_bundle_id},
};

type BundleText = Text<BUNDLE_MANIFEST_BYTE_LIMIT>;

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct ResolveBundleToolArguments(Arguments);

#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "report-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct Arguments {
    /// ID of the model to resolve.
    entry: Entry,
    /// Exact model-workbench/source-bundle/v1 JSON text, up to 2 MiB.
    bundle: BundleText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(try_from = "String")]
struct Entry(String);

impl TryFrom<String> for Entry {
    type Error = &'static str;

    fn try_from(entry: String) -> Result<Self, Self::Error> {
        valid_bundle_id(&entry)
            .then_some(Self(entry))
            .ok_or("invalid bundle entry ID")
    }
}

#[cfg(feature = "report-schema")]
impl schemars::JsonSchema for Entry {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "BundleToolEntry".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "minLength": 1,
            "maxLength": crate::wire::bundle::BUNDLE_ID_BYTE_LIMIT,
            "pattern": r"^[A-Za-z0-9_-]+(?![\s\S])",
        })
    }
}

impl<'de> Deserialize<'de> for ResolveBundleToolArguments {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Strict(input) = Strict::deserialize(d)?;
        if !input.is_object() {
            return Err(D::Error::custom("expected a bundle tool argument record"));
        }
        Arguments::deserialize(&input)
            .map(Self)
            .map_err(D::Error::custom)
    }
}

impl ResolveBundleToolArguments {
    pub fn entry(&self) -> &str {
        &self.0.entry.0
    }

    pub fn bundle_text(&self) -> &str {
        self.0.bundle.as_str()
    }
}
