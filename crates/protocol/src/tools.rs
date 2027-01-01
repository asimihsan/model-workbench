//! Arguments accepted by the public WebMCP tools.

pub mod batch;
mod bounded;
pub mod bundle;
pub mod continuation;
pub mod contrast;
pub mod describe;
pub mod fairness;
pub mod observation;
pub mod ordinary_check;
pub mod recording;
pub mod reduction;
pub mod replay;
pub mod verified_check;

use serde::{Deserialize, Serialize};

pub const MODEL_SOURCE_BYTE_LIMIT: usize = include!("../../../source-limit.bytes");

/// Complete model input. The registration length is expressed in characters,
/// while admission also enforces the UTF-8 byte budget.
#[derive(Debug, Deserialize, Serialize)]
#[serde(try_from = "String")]
pub(crate) struct ModelSource(String);

impl ModelSource {
    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ModelSource {
    type Error = &'static str;

    fn try_from(source: String) -> Result<Self, Self::Error> {
        if source.len() > MODEL_SOURCE_BYTE_LIMIT {
            return Err("model source exceeds the UTF-8 byte limit");
        }
        if source.chars().all(browser_trim_whitespace) {
            return Err("model source must contain non-whitespace text");
        }
        Ok(Self(source))
    }
}

// Match String.trim at the existing browser boundary.
fn browser_trim_whitespace(character: char) -> bool {
    matches!(
        character,
        '\u{0009}'..='\u{000D}'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

#[cfg(feature = "report-schema")]
impl schemars::JsonSchema for ModelSource {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ModelSource".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "minLength": 1,
            "maxLength": MODEL_SOURCE_BYTE_LIMIT,
            "description": format!("Complete UTF-8 model, up to {MODEL_SOURCE_BYTE_LIMIT} bytes."),
        })
    }
}
