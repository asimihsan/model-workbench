//! Shared draft and direction settings for the portable schema exports.

use schemars::{JsonSchema, Schema, generate::SchemaSettings};

pub(crate) fn for_serialize<T: JsonSchema>() -> Schema {
    SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<T>()
}

pub(crate) fn for_deserialize<T: JsonSchema>() -> Schema {
    SchemaSettings::draft2020_12()
        .for_deserialize()
        .into_generator()
        .into_root_schema_for::<T>()
}
