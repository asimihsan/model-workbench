use serde::{Deserialize, Serialize, de::Error};

/// A zero-based selection into the bounded fairness evidence rows.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct EvidenceOrdinal(u8);

impl EvidenceOrdinal {
    pub const MAX: u8 = 63;

    pub const fn new(value: u8) -> Option<Self> {
        if value <= Self::MAX {
            Some(Self(value))
        } else {
            None
        }
    }

    pub const fn get(self) -> u8 {
        self.0
    }
}

impl<'de> Deserialize<'de> for EvidenceOrdinal {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = u8::deserialize(deserializer)?;
        Self::new(value).ok_or_else(|| {
            D::Error::custom(format_args!(
                "evidence_row must be between 0 and {}",
                Self::MAX
            ))
        })
    }
}

#[cfg(feature = "report-schema")]
impl schemars::JsonSchema for EvidenceOrdinal {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "EvidenceOrdinal".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let mut schema = u8::json_schema(generator);
        schema.insert("maximum".into(), Self::MAX.into());
        schema
    }
}

/// Deserialize a supplied ordinal. Use with serde default so an omitted field
/// becomes None while a supplied null is rejected by the scalar.
pub fn supplied_evidence_ordinal<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<EvidenceOrdinal>, D::Error> {
    EvidenceOrdinal::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn evidence_ordinal_construction_and_wire_agree_for_every_byte() {
        for raw in u8::MIN..=u8::MAX {
            let expected = raw <= 63;
            assert_eq!(EvidenceOrdinal::new(raw).is_some(), expected);
            let parsed = serde_json::from_str::<EvidenceOrdinal>(&raw.to_string());
            assert_eq!(parsed.is_ok(), expected, "ordinal {raw}");
            if let Ok(value) = parsed {
                assert_eq!(value.get(), raw);
                assert_eq!(serde_json::to_string(&value).unwrap(), raw.to_string());
            }
        }
    }
}
