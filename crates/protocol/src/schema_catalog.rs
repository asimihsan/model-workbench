//! Draft 2020-12 schema exports and their published encoding conventions.

use schemars::Schema;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Serialize,
    Deserialize,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Encoding {
    Native,
    SortedWithNewline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceGroup {
    Check,
    Review,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Entry {
    pub name: &'static str,
    pub direction: Direction,
    pub encoding: Encoding,
    pub retained: bool,
    pub reference: Option<ReferenceGroup>,
    pub feature: &'static str,
    #[serde(skip)]
    schema: fn() -> Schema,
}

impl Entry {
    pub fn bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        let schema = (self.schema)();
        match self.encoding {
            Encoding::Native => serde_json::to_vec_pretty(&schema),
            Encoding::SortedWithNewline => {
                let mut bytes = serde_json::to_vec_pretty(&serde_json::to_value(&schema)?)?;
                bytes.push(b'\n');
                Ok(bytes)
            }
        }
    }
}

macro_rules! root {
    (@reference) => { None };
    (@reference $reference:ident) => { Some(ReferenceGroup::$reference) };
    ($name:literal, $schema:expr, $direction:ident, $encoding:ident, $retained:literal $(, $reference:ident)?) => {
        Entry {
            name: $name,
            schema: $schema,
            direction: Direction::$direction,
            encoding: Encoding::$encoding,
            retained: $retained,
            reference: root!(@reference $($reference)?),
            feature: "report-schema",
        }
    };
}

mod entries;
pub use entries::ENTRIES;
