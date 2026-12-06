//! Serde forms for untyped values, and for the XPC types whose objects only this module's
//! serializer and deserializer pass through.

use std::{ffi::CString, fmt};

use serde_core::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, Error as _, MapAccess, SeqAccess, Visitor},
    ser::Error as _,
};

use super::{Carrier, Marked, VALUE, take, utf8};
use crate::{
    message::{
        Array, Bool, Data, Date, Dictionary, Double, Endpoint, Fd, Int64, Null, String, Uint64,
        Uuid, Value, ValueRef,
    },
    rc::Retained,
};

/// Passes the object itself through [`to_dictionary`](super::to_dictionary). Other serializers
/// get its serde form, which the [module docs](super) describe.
#[cfg_attr(docsrs, doc(cfg(feature = "serde")))]
impl Serialize for ValueRef<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_newtype_struct(VALUE, &Carrier(*self))
    }
}

/// Serializes like [`ValueRef`].
#[cfg_attr(docsrs, doc(cfg(feature = "serde")))]
impl Serialize for Value {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ValueRef::from(self).serialize(serializer)
    }
}

/// Serializes like [`ValueRef`].
#[cfg_attr(docsrs, doc(cfg(feature = "serde")))]
impl Serialize for Dictionary {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ValueRef::Dictionary(self).serialize(serializer)
    }
}

/// Serializes like [`ValueRef`].
#[cfg_attr(docsrs, doc(cfg(feature = "serde")))]
impl Serialize for Array {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ValueRef::Array(self).serialize(serializer)
    }
}

/// Takes the object itself from [`from_dictionary`](super::from_dictionary). Other deserializers
/// build a value from the data, as the [module docs](super) describe.
#[cfg_attr(docsrs, doc(cfg(feature = "serde")))]
impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_newtype_struct(VALUE, ValueVisitor)
    }
}

/// A value's serde form, for serializers other than this module's.
pub(super) struct Form<'a>(pub(super) ValueRef<'a>);

impl Serialize for Form<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            ValueRef::Bool(v) => serializer.serialize_bool(v.value()),
            ValueRef::Int64(v) => serializer.serialize_i64(v.value()),
            ValueRef::Uint64(v) => serializer.serialize_u64(v.value()),
            ValueRef::Double(v) => serializer.serialize_f64(v.value()),
            ValueRef::String(v) => utf8(v.as_bytes())
                .map_err(S::Error::custom)
                .and_then(|v| serializer.serialize_str(v)),
            ValueRef::Data(v) => serializer.serialize_bytes(v.as_slice()),
            ValueRef::Null(_) => serializer.serialize_unit(),
            // Children serialize as `ValueRef`s, so under a serde wrapper that drops the newtype
            // name, such as `#[serde(flatten)]`, each still reaches this module's serializer
            ValueRef::Array(v) => serializer.collect_seq(v.iter()),
            ValueRef::Dictionary(v) => {
                serializer.collect_map(v.iter().map(|(key, value)| (Key(key), value)))
            }
            ValueRef::Uuid(v) => {
                let readable = serializer.is_human_readable();
                serialize_uuid(v, serializer, readable)
            }
            ValueRef::Date(v) => serializer.serialize_i64(v.unix_nanos()),
            ValueRef::Fd(_) => Err(S::Error::custom(super::only_through(Fd::NAME))),
            ValueRef::Endpoint(_) => Err(S::Error::custom(super::only_through(Endpoint::NAME))),
            ValueRef::Other(v) => Err(S::Error::custom(format_args!(
                "an XPC {} has no serde form",
                v.type_name().to_string_lossy()
            ))),
        }
    }
}

struct Key<'a>(&'a std::ffi::CStr);

impl Serialize for Key<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        utf8(self.0.to_bytes())
            .map_err(S::Error::custom)
            .and_then(|key| serializer.serialize_str(key))
    }
}

/// Takes `readable` rather than asking `serializer`, so tests can drive both forms through one
/// serializer.
pub(super) fn serialize_uuid<S: Serializer>(
    uuid: &Uuid,
    serializer: S,
    readable: bool,
) -> Result<S::Ok, S::Error> {
    if readable {
        serializer.collect_str(uuid)
    } else {
        serializer.serialize_bytes(uuid.as_bytes())
    }
}

/// Accepts upper- or lowercase hex digits.
fn parse_uuid(text: &str) -> Option<[u8; 16]> {
    let text = text.as_bytes();
    if text.len() != 36 || [8, 13, 18, 23].iter().any(|&i| text[i] != b'-') {
        return None;
    }
    let mut digits = text.iter().filter(|&&c| c != b'-').map(|&c| hex(c));
    let mut bytes = [0; 16];
    for byte in &mut bytes {
        let high = digits.next()??;
        let low = digits.next()??;
        *byte = high << 4 | low;
    }
    Some(bytes)
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

pub(super) fn uuid_from_serde<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Retained<Uuid>, D::Error> {
    let readable = deserializer.is_human_readable();
    deserialize_uuid(deserializer, readable)
}

pub(super) fn deserialize_uuid<'de, D: Deserializer<'de>>(
    deserializer: D,
    readable: bool,
) -> Result<Retained<Uuid>, D::Error> {
    if readable {
        deserializer.deserialize_str(UuidVisitor)
    } else {
        deserializer.deserialize_bytes(UuidVisitor)
    }
}

struct UuidVisitor;

impl Visitor<'_> for UuidVisitor {
    type Value = Retained<Uuid>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a hyphenated UUID or 16 bytes")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        parse_uuid(v)
            .map(Uuid::new)
            .ok_or_else(|| E::invalid_value(de::Unexpected::Str(v), &self))
    }

    fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
        <[u8; 16]>::try_from(v)
            .map(Uuid::new)
            .map_err(|_| E::invalid_length(v.len(), &self))
    }
}

pub(super) fn date_from_serde<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Retained<Date>, D::Error> {
    deserializer.deserialize_i64(DateVisitor)
}

struct DateVisitor;

impl Visitor<'_> for DateVisitor {
    type Value = Retained<Date>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("nanoseconds since the Unix epoch")
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
        Ok(Date::from_unix_nanos(v))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
        i64::try_from(v)
            .map(Date::from_unix_nanos)
            .map_err(|_| E::invalid_value(de::Unexpected::Unsigned(v), &self))
    }
}

pub(super) struct ValueVisitor;

impl<'de> Visitor<'de> for ValueVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an XPC value")
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Value, E> {
        Ok(Bool::new(v).into())
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Value, E> {
        Ok(Int64::new(v).into())
    }

    /// Formats report every non-negative integer as unsigned, so one that fits becomes an
    /// [`Int64`], the type C peers read with `xpc_dictionary_get_int64`.
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Value, E> {
        Ok(i64::try_from(v).map_or_else(|_| Uint64::new(v).into(), |v| Int64::new(v).into()))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Value, E> {
        Ok(Double::new(v).into())
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Value, E> {
        CString::new(v)
            .map(|v| String::new(&v).into())
            .map_err(|_| E::custom("a string can't contain a nul"))
    }

    fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Value, E> {
        Ok(Data::new(v).into())
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Null::new().into())
    }

    fn visit_none<E: de::Error>(self) -> Result<Value, E> {
        self.visit_unit()
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        Value::deserialize(deserializer)
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Value, D::Error> {
        match take() {
            Some(obj) => Ok(Value::from(obj)),
            None => deserializer.deserialize_any(self),
        }
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut array = Array::builder();
        while let Some(value) = seq.next_element::<Value>()? {
            array = array.push(value);
        }
        Ok(array.build().into())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut dict = Dictionary::builder();
        while let Some((key, value)) = map.next_entry::<std::string::String, Value>()? {
            let key =
                CString::new(key).map_err(|_| A::Error::custom("a key can't contain a nul"))?;
            dict = dict.insert(&key, value);
        }
        Ok(dict.build().into())
    }
}
