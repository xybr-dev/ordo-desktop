//! JSON parsing for `.ordo` members: duplicate object keys are refused rather
//! than silently collapsed, and collection sizes are capped while parsing, so
//! a hostile payload is refused before its values are built.

use std::fmt;

use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};

/// Most items one array, or members one object, may hold. A document is one
/// Song or the readings and responses of one Celebration: its lists are
/// sections, slides, Sequence entries, readings and responses, which real
/// documents count in tens.
pub(super) const MAX_LIST_ITEMS: usize = 4096;
/// Most values one parsed member may hold in all. A very large Song (tens of
/// Arrangements of tens of sections) is well under 50,000, and a liturgy
/// document is far smaller.
pub(super) const MAX_VALUES: usize = 200_000;

/// Parses `bytes` as one JSON value. A refusal by these rules, unlike a syntax
/// error, is reported by `serde_json::Error::is_data`.
pub(super) fn parse(bytes: &[u8]) -> Result<Value, serde_json::Error> {
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    let mut budget = MAX_VALUES;
    let value = Strict(&mut budget).deserialize(&mut deserializer)?;
    deserializer.end()?;
    Ok(value)
}

/// One value, drawing on the shared budget of values still allowed.
struct Strict<'a>(&'a mut usize);

impl<'de> DeserializeSeed<'de> for Strict<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        *self.0 = self
            .0
            .checked_sub(1)
            .ok_or_else(|| D::Error::custom(format_args!("holds more than {MAX_VALUES} values")))?;
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Strict<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Value, E> {
        Ok(Number::from_f64(value).map_or(Value::Null, Value::Number))
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(Value::String(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<Value, E> {
        Ok(Value::String(value))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(Strict(&mut *self.0))? {
            if items.len() == MAX_LIST_ITEMS {
                return Err(too_long::<A::Error>("list", "items"));
            }
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Value, A::Error> {
        let mut map = Map::new();
        while let Some(key) = access.next_key::<String>()? {
            if map.contains_key(&key) {
                return Err(A::Error::custom(format_args!(
                    "duplicate object key {key:?}"
                )));
            }
            if map.len() == MAX_LIST_ITEMS {
                return Err(too_long::<A::Error>("object", "members"));
            }
            let value = access.next_value_seed(Strict(&mut *self.0))?;
            map.insert(key, value);
        }
        Ok(Value::Object(map))
    }
}

fn too_long<E: Error>(what: &str, items: &str) -> E {
    E::custom(format_args!(
        "a {what} holds more than {MAX_LIST_ITEMS} {items}"
    ))
}
