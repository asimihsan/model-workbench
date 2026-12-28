//! JSON decoding that rejects duplicate object keys before map normalization.
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::{collections::BTreeSet, fmt};

pub(crate) struct Strict(pub Value);
impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(JsonVisitor)
    }
}
struct JsonVisitor;
impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Strict;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON without duplicate keys")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Strict, M::Error> {
        let mut result = serde_json::Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if result.contains_key(&key) {
                return Err(de::Error::custom("duplicate JSON key"));
            }
            result.insert(key, map.next_value::<Strict>()?.0);
        }
        Ok(Strict(Value::Object(result)))
    }
    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Strict, S::Error> {
        let mut result = Vec::new();
        while let Some(value) = seq.next_element::<Strict>()? {
            result.push(value.0);
        }
        Ok(Strict(Value::Array(result)))
    }
    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Strict, E> {
        Ok(Strict(v.into()))
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Strict, E> {
        Ok(Strict(v.into()))
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Strict, E> {
        Ok(Strict(v.into()))
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Strict, E> {
        serde_json::Number::from_f64(v)
            .map(|n| Strict(Value::Number(n)))
            .ok_or_else(|| E::custom("invalid number"))
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Strict, E> {
        Ok(Strict(v.into()))
    }
    fn visit_string<E: de::Error>(self, v: String) -> Result<Strict, E> {
        Ok(Strict(v.into()))
    }
    fn visit_unit<E: de::Error>(self) -> Result<Strict, E> {
        Ok(Strict(Value::Null))
    }
}

pub(crate) fn binding_shapes(bindings: &Value) -> bool {
    bindings.as_array().is_some_and(|items| {
        items
            .iter()
            .all(|item| item.is_object() && value_shapes(&item["value"]))
    })
}
pub(crate) fn value_shapes(value: &Value) -> bool {
    let data = &value["value"];
    value.is_object() && match value["kind"].as_str() {
        Some("atom") => data.is_object(),
        Some("record" | "set" | "seq") => data.as_array().is_some_and(|items| items.iter().all(value_shapes)),
        Some("map") => data.as_array().is_some_and(|items| items.iter().all(|item| matches!(item.as_array().map(Vec::as_slice), Some([a,b]) if value_shapes(a) && value_shapes(b)))),
        Some("bool" | "nat") => true,
        _ => false,
    }
}
pub(crate) fn unique<'a>(items: impl IntoIterator<Item = &'a str>) -> bool {
    let mut seen = BTreeSet::new();
    items.into_iter().all(|item| seen.insert(item))
}
