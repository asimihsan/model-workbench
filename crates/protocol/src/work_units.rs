use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// Counts travel as decimal strings so JavaScript readers retain all 64 bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkUnits(pub u64);

impl Serialize for WorkUnits {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for WorkUnits {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse::<u64>()
            .ok()
            .filter(|value| value.to_string() == text)
            .map(Self)
            .ok_or_else(|| de::Error::custom("expected a canonical unsigned 64-bit work count"))
    }
}

#[cfg(feature = "report-schema")]
impl schemars::JsonSchema for WorkUnits {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "WorkUnits".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": unsigned_work_pattern(u64::MAX),
            "description": "A canonical unsigned 64-bit integer encoded as a decimal string."
        })
    }
}

#[cfg(feature = "report-schema")]
pub(crate) fn unsigned_work_pattern(maximum: u64) -> String {
    use std::fmt::Write as _;

    let maximum = maximum.to_string();
    // Shorter canonical numbers fit. A number of the same width fits if
    // it equals the maximum or its first differing digit is smaller.
    let mut pattern = if maximum.len() > 1 {
        format!("^(0|[1-9][0-9]{{0,{}}}|{maximum}", maximum.len() - 2)
    } else {
        format!("^(0|{maximum}")
    };
    for (index, digit) in maximum.bytes().enumerate() {
        let minimum = if index == 0 { b'1' } else { b'0' };
        if digit > minimum {
            write!(
                pattern,
                "|{}[{}-{}][0-9]{{{}}}",
                &maximum[..index],
                char::from(minimum),
                char::from(digit - 1),
                maximum.len() - index - 1,
            )
            .expect("write to an in-memory pattern");
        }
    }
    // The lookahead requires the true end even in engines where $ can
    // also match before a final line break.
    pattern.push_str(r")(?![\s\S])");
    pattern
}
