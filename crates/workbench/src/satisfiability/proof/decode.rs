use std::{borrow::Cow, fmt, marker::PhantomData};

use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, SeqAccess, Visitor, value::MapAccessDeserializer},
};

use super::{CLAUSE_LIMIT, LITERAL_LIMIT, WIDTH_LIMIT};

/// Ask for a map explicitly so Serde cannot also accept positional fields.
pub(super) fn object<'de, D, T>(decoder: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Object<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a structural proof record")
        }

        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }
    decoder.deserialize_map(Object(PhantomData))
}

pub(super) fn present_object<'de, D, T>(decoder: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    object(decoder).map(Some)
}

pub(super) type DecodedClauses<'a> = Option<Cow<'a, [Vec<i32>]>>;

pub(super) fn clauses<'a, 'de, D: Deserializer<'de>>(
    decoder: D,
) -> Result<DecodedClauses<'a>, D::Error> {
    struct Clauses;
    impl<'de> Visitor<'de> for Clauses {
        type Value = Option<Vec<Vec<i32>>>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a bounded sequence of structural proof clauses")
        }

        fn visit_seq<S: SeqAccess<'de>>(self, mut sequence: S) -> Result<Self::Value, S::Error> {
            let mut clauses = Some(Vec::new());
            let mut remaining = LITERAL_LIMIT;
            while let Some(Clause(literals)) = sequence.next_element()? {
                if let (Some(stored), Some(literals)) = (&mut clauses, literals)
                    && stored.len() < CLAUSE_LIMIT
                    && let Some(next) = remaining.checked_sub(literals.len())
                {
                    remaining = next;
                    stored.push(literals);
                } else {
                    clauses = None;
                }
            }
            Ok(clauses)
        }
    }
    decoder
        .deserialize_seq(Clauses)
        .map(|clauses| clauses.map(Cow::Owned))
}

struct Clause(Option<Vec<i32>>);

impl<'de> Deserialize<'de> for Clause {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Literals;
        impl<'de> Visitor<'de> for Literals {
            type Value = Clause;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a bounded sequence of signed literals")
            }

            fn visit_seq<S: SeqAccess<'de>>(self, mut sequence: S) -> Result<Clause, S::Error> {
                let mut literals = Some(Vec::new());
                while let Some(literal) = sequence.next_element::<i32>()? {
                    if let Some(stored) = &mut literals
                        && stored.len() < WIDTH_LIMIT
                    {
                        stored.push(literal);
                    } else {
                        literals = None;
                    }
                }
                Ok(Clause(literals))
            }
        }
        decoder.deserialize_seq(Literals)
    }
}
