//! Conversions between [serde](https://serde.rs) types and XPC dictionaries.
//!
//! [`to_dictionary`] serializes a value into a new [`Dictionary`], and [`from_dictionary`]
//! deserializes one back. One `#[derive(Serialize, Deserialize)]` type shared by a client and its
//! service keeps both sides of a protocol in step. The dictionary is a plain XPC dictionary, so
//! peers written in C or Swift read it unchanged.
//!
//! | serde | XPC |
//! |---|---|
//! | `bool` | [`Bool`] |
//! | `i8` to `i64` | [`Int64`] |
//! | `u8` to `u64` | [`Uint64`] |
//! | `i128`, `u128` | [`Int64`], [`Uint64`], when the value fits |
//! | `f32`, `f64` | [`Double`] |
//! | `char`, `str` | [`String`](super::String) |
//! | bytes | [`Data`] |
//! | seq, tuple, tuple struct | [`Array`] |
//! | struct, map | [`Dictionary`] |
//! | unit, unit struct | [`Null`] |
//! | newtype struct, `Some` | the inner value |
//! | `None` | an absent struct field, or [`Null`] elsewhere |
//! | unit variant | [`String`](super::String) of the variant's name |
//! | other enum variants | [`Dictionary`] with the variant's name as its one key |
//!
//! # Options
//!
//! A `None` struct field leaves its key out of the dictionary, which matches the `get_*` methods
//! returning `None` for a missing key. Elsewhere a `None` becomes [`Null`]: in an array, which
//! can't leave a value out; as a map value, so the entry survives; and inside a newtype struct,
//! which serde can't rebuild from a missing key. Serde writes a struct with a `#[serde(flatten)]`
//! field as a map, so every `None` field of that struct and of the flattened one becomes [`Null`]
//! too. Deserialization reads both a missing key and a [`Null`] as `None`, so `Some(None)` and
//! `Some(())` read back as `None`.
//!
//! A field with `#[serde(with = ...)]` or `deserialize_with`, such as one using `serde_bytes` on an
//! `Option<Vec<u8>>`, also needs `#[serde(default)]`. Serde reads a missing key for such a field as
//! an error, not as `None`.
//!
//! # Integers
//!
//! Peers written in C may store a number as either integer type. So deserialization accepts an
//! [`Int64`] for an unsigned field when it isn't negative, and a [`Uint64`] for a signed field when
//! it fits. A value outside the field's range is an error.
//!
//! # Strings, keys and bytes
//!
//! Strings and keys can't contain a nul, and map keys must serialize as strings. A string that
//! isn't UTF-8 fails to deserialize into `str` or `String`. Deserialization borrows from the
//! dictionary, so `&str` fields and borrowed bytes need no copy. Serde writes a `Vec<u8>` or a
//! `&[u8]` as an array of numbers, and the [`serde_bytes`](https://docs.rs/serde_bytes) crate
//! writes it as [`Data`] instead. A borrowed `&[u8]` field can't read an array, so it needs
//! `#[serde(with = "serde_bytes")]` to read back what it wrote. Serde writes a `CString` as bytes,
//! so it arrives as [`Data`], and text for a peer to read as a string needs a `String` or `&str`.
//!
//! # Conversions
//!
//! Each field's [`Deserialize`] impl decides which XPC types it reads, as it does with
//! `serde_json`. So a float field reads an integer and rounds one it can't hold exactly, an `f32`
//! field reads a double beyond its range as infinity, a string field reads UTF-8 [`Data`], a byte
//! field reads a string or an array of numbers, and a struct reads an array of its fields in order.
//! A field that needs a stricter read can use `#[serde(deserialize_with = ...)]`.
//!
//! # XPC types
//!
//! Serde has no type for a file descriptor, an endpoint, a UUID or a date. So [`Fd`],
//! [`Endpoint`], [`Uuid`] and [`Date`] implement [`Serialize`], and their [`Retained`] forms
//! implement [`Deserialize`]. A field of one of these types passes its XPC object through
//! [`to_dictionary`] and [`from_dictionary`] unchanged. Other formats use a serde form:
//!
//! | XPC | serde form |
//! |---|---|
//! | [`Uuid`] | a hyphenated string such as `6f1c0a52-9b3e-4d1f-8a7c-2e5b9d0c4f61` in a human-readable format, and 16 bytes otherwise |
//! | [`Date`] | an `i64` of nanoseconds since the Unix epoch |
//! | [`Fd`], [`Endpoint`] | none, so serializing one to another format fails |
//!
//! A plain field reads the same form from a dictionary, so a `String` field reads a [`Uuid`]'s
//! text and an `i64` field a [`Date`]'s nanoseconds. A `Retained<Uuid>` or `Retained<Date>` field
//! reads the form too, such as a UUID's text in a dictionary built from JSON. An [`Fd`] or an
//! [`Endpoint`] needs a `Retained<Fd>` or `Retained<Endpoint>` field.
//!
//! # Untyped values
//!
//! [`Value`], [`ValueRef`], [`Dictionary`] and [`Array`] implement [`Serialize`], and [`Value`]
//! implements [`Deserialize`], so a message converts without a matching struct.
//! [`to_dictionary`] and [`from_dictionary`] pass the object itself through, so a [`Value`] field
//! keeps its exact XPC type, such as a [`Uint64`] or an [`Fd`].
//!
//! Other formats get each value's serde form, from the tables above. Values without a variant of
//! their own, such as shared memory, have none, and serializing one fails, as it does for a string
//! or key that isn't UTF-8.
//!
//! A [`Value`] read from another format takes the XPC type that fits the data. An integer becomes
//! an [`Int64`] when it fits, and a [`Uint64`] only above `i64::MAX`, because formats report every
//! non-negative integer as unsigned and C peers read an [`Int64`]. A float becomes a [`Double`], a
//! string a [`String`](super::String), bytes [`Data`], a sequence an [`Array`], a map a
//! [`Dictionary`], and null a [`Null`]. A round trip through a format like JSON loses what JSON
//! doesn't keep, so a [`Uuid`] comes back as a [`String`](super::String).
//!
//! ```
//! use serde_json::json;
//! use xpc::message::Dictionary;
//!
//! let dict = Dictionary::builder()
//!     .insert_string(c"name", c"counter")
//!     .insert_int64(c"count", 3)
//!     .build();
//! let logged = serde_json::to_value(&dict)?;
//! assert_eq!(logged, json!({ "name": "counter", "count": 3 }));
//! # Ok::<(), serde_json::Error>(())
//! ```
//!
//! [`Value`]: super::Value
//!
//! # Buffered values
//!
//! Serde buffers the values of `#[serde(flatten)]` fields and of untagged and internally tagged
//! enums before it reads them. An adjacently tagged enum buffers its content only when the
//! dictionary lists the content key before the tag key, and libxpc decides that order.
//!
//! A buffered value can't hold an XPC object, so it travels in its serde form. A [`Uuid`] or a
//! [`Date`] still reads back from its form, and one written from the tuple or struct variant of a
//! flattened or internally tagged enum, which serde buffers on the way out too, arrives as a
//! [`String`](super::String) or an [`Int64`]. An [`Fd`] or an [`Endpoint`] fails, even under a
//! key the type doesn't declare, so a peer that adds such a field breaks a receiver that
//! flattens. A buffered [`Value`] gets the XPC type that fits its form.
//!
//! Serde can't read a buffered value into an `i128` or `u128` field, even a small one, so buffered
//! fields need `i64` for signed values and `u64` for unsigned ones.
//!
//! # Errors
//!
//! An [`Error`] names where it happened inside nested dictionaries and arrays, such as
//! `items[2].name`.
//!
//! # Examples
//!
//! A struct makes a round trip through a dictionary.
//!
//! ```
//! use serde::{Deserialize, Serialize};
//! use xpc::message::serde::{from_dictionary, to_dictionary};
//!
//! #[derive(Debug, PartialEq, Serialize, Deserialize)]
//! struct Resize {
//!     width: u32,
//!     height: u32,
//!     label: Option<String>,
//! }
//!
//! # fn main() -> Result<(), xpc::message::serde::Error> {
//! let request = Resize { width: 800, height: 600, label: None };
//! let message = to_dictionary(&request)?;
//! assert_eq!(message.get_uint64(c"width"), Some(800));
//! assert!(!message.contains_key(c"label"));
//!
//! let received: Resize = from_dictionary(&message)?;
//! assert_eq!(received, request);
//! # Ok(())
//! # }
//! ```
//!
//! A `&str` field borrows from the dictionary, and an unsigned field accepts a peer's `int64`.
//!
//! ```
//! use serde::Deserialize;
//! use xpc::message::{Dictionary, serde::from_dictionary};
//!
//! #[derive(Deserialize)]
//! struct Command<'a> {
//!     name: &'a str,
//!     width: u32,
//! }
//!
//! # fn main() -> Result<(), xpc::message::serde::Error> {
//! let message = Dictionary::builder()
//!     .insert_string(c"name", c"resize")
//!     .insert_int64(c"width", 800)
//!     .build();
//!
//! let command: Command<'_> = from_dictionary(&message)?;
//! assert_eq!(command.name, "resize");
//! assert_eq!(command.width, 800);
//! # Ok(())
//! # }
//! ```

use std::{
    borrow::Cow,
    cell::Cell,
    ffi::{CStr, CString},
    fmt,
    marker::PhantomData,
    mem::{self, ManuallyDrop},
};

use serde_core::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{
        self, DeserializeSeed, EnumAccess, Error as _, MapAccess, SeqAccess, VariantAccess,
        Visitor, value::BorrowedStrDeserializer,
    },
    ser::{
        self, Error as _, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant,
        SerializeTuple, SerializeTupleStruct, SerializeTupleVariant,
    },
};

use crate::{
    message::{
        Array, ArrayBuilder, ArrayIter, Bool, Data, Date, Dictionary, DictionaryBuilder,
        DictionaryIter, Double, Endpoint, Fd, Int64, Null, String as XpcString, Uint64, Uuid,
        ValueRef,
    },
    object::Object,
    rc::{Retained, XpcObject},
};

/// Serializes `value` into a new dictionary.
///
/// `value` must serialize as a dictionary. A struct, a map and a newtype around one all do. With
/// serde's default external tagging, so do an enum's newtype, tuple and struct variants. Under
/// other tagging the variant must still serialize as a dictionary, which an untagged variant does
/// only when its content does.
///
/// # Errors
///
/// Returns an error if `value` doesn't serialize as a dictionary, if a string or key contains a
/// nul, if a map key isn't a string, if an `i128` or `u128` doesn't fit in 64 bits, or if
/// `value`'s [`Serialize`] impl fails.
pub fn to_dictionary<T: Serialize + ?Sized>(value: &T) -> Result<Retained<Dictionary>, Error> {
    value.serialize(ValueSerializer).and_then(top_level)
}

/// Deserializes a `T` from `dict`. Fields of type `&str` and borrowed bytes borrow from `dict`.
///
/// # Errors
///
/// Returns an error if a value doesn't match its field's type or range, if a required key is
/// missing, if a string isn't UTF-8 where `T` needs text, or if `T`'s [`Deserialize`] impl fails.
pub fn from_dictionary<'de, T: Deserialize<'de>>(dict: &'de Dictionary) -> Result<T, Error> {
    T::deserialize(ValueDeserializer {
        value: ValueRef::Dictionary(dict),
    })
}

/// An error from [`to_dictionary`] or [`from_dictionary`].
///
/// Its message names the key or index where the error happened, such as `items[2].name`, when it
/// happened inside the dictionary.
#[derive(Debug)]
pub struct Error {
    path: std::string::String,
    message: Box<str>,
}

impl Error {
    fn new(message: impl fmt::Display) -> Self {
        Self {
            path: std::string::String::new(),
            message: message.to_string().into(),
        }
    }

    fn at_key(self, key: &str) -> Self {
        self.prepend(key)
    }

    fn at_index(self, index: usize) -> Self {
        self.prepend(&format!("[{index}]"))
    }

    fn prepend(mut self, segment: &str) -> Self {
        if !self.path.is_empty() && !self.path.starts_with('[') {
            self.path.insert(0, '.');
        }
        self.path.insert_str(0, segment);
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

impl std::error::Error for Error {}

impl ser::Error for Error {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self::new(msg)
    }
}

impl de::Error for Error {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self::new(msg)
    }
}

/// An XPC type without a serde equivalent. It travels as a newtype struct with a reserved name,
/// which tells this module's serializer to take the object from [`SLOT`]. A user type renamed to
/// one of these names would redirect that hand-off, so the `$xpc::private::` prefix belongs to
/// this crate.
trait Marked: XpcObject {
    const NAME: &'static str;
    const MARKER: &'static str;

    /// Reads the object's serde form from a deserializer other than this module's.
    fn from_serde<'de, D: Deserializer<'de>>(_deserializer: D) -> Result<Retained<Self>, D::Error> {
        Err(D::Error::custom(format_args!(
            "only `xpc::message::serde::from_dictionary` can deserialize a `Retained<{}>`",
            Self::NAME
        )))
    }

    /// Reads a dictionary value of another XPC type, as a type with a serde form reads that form.
    fn from_other<'de, D: Deserializer<'de>>(
        found: &Object,
        _deserializer: D,
    ) -> Result<Retained<Self>, D::Error> {
        Err(D::Error::custom(mismatch(Self::NAME, found)))
    }
}

macro_rules! marked {
    ($($ty:ident $(=> $from_serde:path)?),*) => {
        const MARKERS: &[&str] = &[$(<$ty as Marked>::MARKER,)* VALUE];

        $(
            impl Marked for $ty {
                const NAME: &'static str = stringify!($ty);
                const MARKER: &'static str = concat!("$xpc::private::", stringify!($ty));

                $(
                    fn from_serde<'de, D: Deserializer<'de>>(
                        deserializer: D,
                    ) -> Result<Retained<Self>, D::Error> {
                        $from_serde(deserializer)
                    }

                    fn from_other<'de, D: Deserializer<'de>>(
                        found: &Object,
                        deserializer: D,
                    ) -> Result<Retained<Self>, D::Error> {
                        $from_serde(deserializer)
                            .map_err(|_| D::Error::custom(mismatch(Self::NAME, found)))
                    }
                )?
            }

            /// Puts the object itself in the dictionary that
            /// [`to_dictionary`](crate::message::serde::to_dictionary) builds. Other serializers
            /// get its serde form, which the [module docs](crate::message::serde) describe.
            #[cfg_attr(docsrs, doc(cfg(feature = "serde")))]
            impl Serialize for $ty {
                fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                    serializer.serialize_newtype_struct(
                        <$ty as Marked>::MARKER,
                        &Carrier(ValueRef::$ty(self)),
                    )
                }
            }

            /// Takes the object from the dictionary that
            /// [`from_dictionary`](crate::message::serde::from_dictionary) reads. Other
            /// deserializers read its serde form, which the
            /// [module docs](crate::message::serde) describe.
            #[cfg_attr(docsrs, doc(cfg(feature = "serde")))]
            impl<'de> Deserialize<'de> for Retained<$ty> {
                fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                    deserializer.deserialize_newtype_struct(
                        <$ty as Marked>::MARKER,
                        ObjectVisitor::<$ty>(PhantomData),
                    )
                }
            }
        )*
    };
}

marked!(Fd, Endpoint, Uuid => value::uuid_from_serde, Date => value::date_from_serde);

/// The name an untyped value travels under, so this module's serializer and deserializer pass the
/// object itself.
const VALUE: &str = "$xpc::private::Value";

/// Serializes the object that `self` owns a reference to.
#[cfg_attr(docsrs, doc(cfg(feature = "serde")))]
impl<T: XpcObject + Serialize> Serialize for Retained<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(serializer)
    }
}

fn is_marker(name: &str) -> bool {
    MARKERS.contains(&name)
}

thread_local! {
    /// Carries a [`Marked`] object between this module's serializer or deserializer and the
    /// object's own impl, so no pointer passes through serde. It holds an object only during that
    /// one hand-off. It has no destructor, so it stays usable while the thread's other
    /// thread-locals drop.
    static SLOT: Cell<Slot> = const { Cell::new(Slot::Idle) };
}

enum Slot {
    Idle,
    /// The serializer waits for a [`Carrier`] to leave its object.
    Waiting,
    /// A [`Carrier`] has left its object for this module's serializer to claim.
    Staged(ManuallyDrop<Retained<Object>>),
    /// The deserializer offers an object to an [`ObjectVisitor`]. Whoever takes it out releases
    /// it, which keeps the slot free of a destructor.
    Filled(ManuallyDrop<Retained<Object>>),
}

impl Slot {
    fn filled(obj: &Object) -> Self {
        Self::Filled(ManuallyDrop::new(obj.to_owned()))
    }

    fn release(self) {
        if let Self::Staged(obj) | Self::Filled(obj) = self {
            drop(ManuallyDrop::into_inner(obj));
        }
    }
}

/// Sets the slot, and restores its previous state on drop, panics included.
struct SlotGuard {
    previous: Slot,
}

impl SlotGuard {
    fn new(slot: Slot) -> Self {
        Self {
            previous: SLOT.replace(slot),
        }
    }
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        SLOT.replace(mem::replace(&mut self.previous, Slot::Idle))
            .release();
    }
}

/// Hands an object to this module's serializer while it waits, and serializes the object's serde
/// form for any other serializer.
struct Carrier<'a>(ValueRef<'a>);

/// The unit struct a [`Carrier`] serializes as. Only this module's serializer claims the object
/// behind it, so another serializer that meets a [`Carrier`] can't take the object.
const CARRIER: &str = "$xpc::private::Carrier";

impl Serialize for Carrier<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !stage(self.0.as_object()) {
            return value::Form(self.0).serialize(serializer);
        }
        let out = serializer.serialize_unit_struct(CARRIER);
        unstage().map_err(S::Error::custom).and(out)
    }
}

fn only_through(name: &str) -> Error {
    Error::new(format_args!(
        "an `{name}` serializes only through `xpc::message::serde::to_dictionary`, outside fields \
         that serde buffers"
    ))
}

/// Leaves `obj` for this module's serializer when it waits for one, and returns whether it did.
fn stage(obj: &Object) -> bool {
    match SLOT.replace(Slot::Idle) {
        Slot::Waiting => {
            SLOT.set(Slot::Staged(ManuallyDrop::new(obj.to_owned())));
            true
        }
        other => {
            SLOT.set(other);
            false
        }
    }
}

/// Fails when another serializer left the object unclaimed, and sets the slot waiting again for
/// this module's serializer.
fn unstage() -> Result<(), Error> {
    match SLOT.replace(Slot::Idle) {
        Slot::Staged(obj) => {
            drop(ManuallyDrop::into_inner(obj));
            SLOT.set(Slot::Waiting);
            Err(Error::new(
                "another serializer met an XPC object meant for \
                 `xpc::message::serde::to_dictionary`",
            ))
        }
        other => {
            SLOT.set(other);
            Ok(())
        }
    }
}

fn claim() -> Result<Out, Error> {
    match SLOT.replace(Slot::Idle) {
        Slot::Staged(obj) => {
            SLOT.set(Slot::Filled(obj));
            Ok(None)
        }
        other => {
            SLOT.set(other);
            Err(Error::new(
                "only this crate's XPC types can use a `$xpc::private` name",
            ))
        }
    }
}

struct ObjectVisitor<T>(PhantomData<T>);

impl<'de, T: Marked> Visitor<'de> for ObjectVisitor<T> {
    type Value = Retained<T>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "an XPC `{}`", T::NAME)
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        match take() {
            Some(obj) => obj
                .downcast::<T>()
                .or_else(|obj| T::from_other(&obj, deserializer)),
            None => T::from_serde(deserializer),
        }
    }
}

/// Takes the object this module's deserializer offers, if it offers one.
fn take() -> Option<Retained<Object>> {
    match SLOT.replace(Slot::Idle) {
        Slot::Filled(obj) => Some(ManuallyDrop::into_inner(obj)),
        other => {
            SLOT.set(other);
            None
        }
    }
}

fn mismatch(name: &str, found: &Object) -> Error {
    Error::new(format_args!(
        "expected an XPC `{name}`, found {}",
        found.type_name().to_string_lossy()
    ))
}

/// The serializer's result for one value. `None` stands for a `None` that a dictionary leaves out.
type Out = Option<Retained<Object>>;

fn or_null(out: Out) -> Retained<Object> {
    out.unwrap_or_else(|| Null::new().into())
}

fn top_level(out: Out) -> Result<Retained<Dictionary>, Error> {
    match out {
        Some(obj) => obj.downcast().map_err(|obj| {
            Error::new(format_args!(
                "the top-level value must serialize as a dictionary, not {}",
                obj.type_name().to_string_lossy()
            ))
        }),
        None => Err(Error::new(
            "the top-level value must serialize as a dictionary, not `None`",
        )),
    }
}

fn map_key(out: Out) -> Result<Retained<XpcString>, Error> {
    match out {
        Some(obj) => obj.downcast().map_err(|obj| {
            Error::new(format_args!(
                "a map key must serialize as a string, not {}",
                obj.type_name().to_string_lossy()
            ))
        }),
        None => Err(Error::new(
            "a map key must serialize as a string, not `None`",
        )),
    }
}

/// The longest text, nul included, that [`c_text`] copies on the stack.
const STACK_TEXT: usize = 64;

/// Copies `text` to a C string in `buf`, or on the heap when it doesn't fit.
fn c_text<'a>(text: &str, buf: &'a mut [u8; STACK_TEXT]) -> Result<Cow<'a, CStr>, Error> {
    let nul = || Error::new("a string or key can't contain a nul");
    let len = text.len();
    match buf.get_mut(..=len) {
        Some(stack) => {
            stack[..len].copy_from_slice(text.as_bytes());
            stack[len] = 0;
            CStr::from_bytes_with_nul(stack)
                .map(Cow::Borrowed)
                .map_err(|_| nul())
        }
        None => CString::new(text).map(Cow::Owned).map_err(|_| nul()),
    }
}

/// Wraps `obj` as `{variant: obj}`, or returns it unchanged when `variant` is `None`.
fn tag(variant: Option<&str>, obj: Retained<Object>) -> Result<Out, Error> {
    let Some(variant) = variant else {
        return Ok(Some(obj));
    };
    let mut buf = [0; STACK_TEXT];
    let key = c_text(variant, &mut buf)?;
    Ok(Some(Dictionary::builder().insert(&key, obj).build().into()))
}

struct ValueSerializer;

impl Serializer for ValueSerializer {
    type Ok = Out;
    type Error = Error;
    type SerializeSeq = ArraySerializer;
    type SerializeTuple = ArraySerializer;
    type SerializeTupleStruct = ArraySerializer;
    type SerializeTupleVariant = ArraySerializer;
    type SerializeMap = DictionarySerializer;
    type SerializeStruct = DictionarySerializer;
    type SerializeStructVariant = DictionarySerializer;

    fn serialize_bool(self, v: bool) -> Result<Out, Error> {
        Ok(Some(Bool::new(v).into()))
    }

    fn serialize_i8(self, v: i8) -> Result<Out, Error> {
        self.serialize_i64(v.into())
    }

    fn serialize_i16(self, v: i16) -> Result<Out, Error> {
        self.serialize_i64(v.into())
    }

    fn serialize_i32(self, v: i32) -> Result<Out, Error> {
        self.serialize_i64(v.into())
    }

    fn serialize_i64(self, v: i64) -> Result<Out, Error> {
        Ok(Some(Int64::new(v).into()))
    }

    fn serialize_i128(self, v: i128) -> Result<Out, Error> {
        i64::try_from(v)
            .map_err(|_| Error::new(format_args!("{v} doesn't fit in an XPC int64")))
            .and_then(|v| self.serialize_i64(v))
    }

    fn serialize_u8(self, v: u8) -> Result<Out, Error> {
        self.serialize_u64(v.into())
    }

    fn serialize_u16(self, v: u16) -> Result<Out, Error> {
        self.serialize_u64(v.into())
    }

    fn serialize_u32(self, v: u32) -> Result<Out, Error> {
        self.serialize_u64(v.into())
    }

    fn serialize_u64(self, v: u64) -> Result<Out, Error> {
        Ok(Some(Uint64::new(v).into()))
    }

    fn serialize_u128(self, v: u128) -> Result<Out, Error> {
        u64::try_from(v)
            .map_err(|_| Error::new(format_args!("{v} doesn't fit in an XPC uint64")))
            .and_then(|v| self.serialize_u64(v))
    }

    fn serialize_f32(self, v: f32) -> Result<Out, Error> {
        self.serialize_f64(v.into())
    }

    fn serialize_f64(self, v: f64) -> Result<Out, Error> {
        Ok(Some(Double::new(v).into()))
    }

    fn serialize_char(self, v: char) -> Result<Out, Error> {
        self.serialize_str(v.encode_utf8(&mut [0; 4]))
    }

    fn serialize_str(self, v: &str) -> Result<Out, Error> {
        let mut buf = [0; STACK_TEXT];
        c_text(v, &mut buf).map(|text| Some(XpcString::new(&text).into()))
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<Out, Error> {
        Ok(Some(Data::new(v).into()))
    }

    fn serialize_none(self) -> Result<Out, Error> {
        Ok(None)
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Out, Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Out, Error> {
        Ok(Some(Null::new().into()))
    }

    fn serialize_unit_struct(self, name: &'static str) -> Result<Out, Error> {
        if name == CARRIER {
            return claim();
        }
        self.serialize_unit()
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
    ) -> Result<Out, Error> {
        self.serialize_str(variant)
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        value: &T,
    ) -> Result<Out, Error> {
        let capture = Capture::new(name);
        capture.finish(value.serialize(self))
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Out, Error> {
        value
            .serialize(self)
            .map_err(|e| e.at_key(variant))
            .and_then(|out| tag(Some(variant), or_null(out)))
    }

    fn serialize_seq(self, _len: Option<usize>) -> Result<ArraySerializer, Error> {
        Ok(ArraySerializer::new(None))
    }

    fn serialize_tuple(self, _len: usize) -> Result<ArraySerializer, Error> {
        Ok(ArraySerializer::new(None))
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<ArraySerializer, Error> {
        Ok(ArraySerializer::new(None))
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<ArraySerializer, Error> {
        Ok(ArraySerializer::new(Some(variant)))
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<DictionarySerializer, Error> {
        Ok(DictionarySerializer::new(None))
    }

    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<DictionarySerializer, Error> {
        Ok(DictionarySerializer::new(None))
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        _len: usize,
    ) -> Result<DictionarySerializer, Error> {
        Ok(DictionarySerializer::new(Some(variant)))
    }
}

/// Waits for a [`Carrier`] while a [`Marked`] object's newtype struct serializes.
struct Capture(Option<SlotGuard>);

impl Capture {
    fn new(name: &str) -> Self {
        Self(is_marker(name).then(|| SlotGuard::new(Slot::Waiting)))
    }

    fn finish(self, out: Result<Out, Error>) -> Result<Out, Error> {
        // A newtype around `None` writes Null, because serde reads a missing key back as `None`
        // only for a plain `Option`
        let Some(_guard) = self.0 else {
            return out.map(|out| Some(or_null(out)));
        };
        // A value that serde buffered arrives in its serde form, not through the slot
        out.map(|out| match SLOT.replace(Slot::Idle) {
            Slot::Filled(obj) => Some(ManuallyDrop::into_inner(obj)),
            _ => out,
        })
    }
}

struct ArraySerializer {
    builder: ArrayBuilder,
    len: usize,
    variant: Option<&'static str>,
}

impl ArraySerializer {
    fn new(variant: Option<&'static str>) -> Self {
        Self {
            builder: Array::builder(),
            len: 0,
            variant,
        }
    }

    fn push<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let index = self.len;
        value
            .serialize(ValueSerializer)
            .map_err(|e| e.at_index(index))
            .map(|out| self.append(out))
    }

    fn append(&mut self, out: Out) {
        self.builder.extend([or_null(out)]);
        self.len += 1;
    }

    fn finish(self) -> Result<Out, Error> {
        tag(self.variant, self.builder.build().into())
    }
}

impl SerializeSeq for ArraySerializer {
    type Ok = Out;
    type Error = Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.push(value)
    }

    fn end(self) -> Result<Out, Error> {
        self.finish()
    }
}

impl SerializeTuple for ArraySerializer {
    type Ok = Out;
    type Error = Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.push(value)
    }

    fn end(self) -> Result<Out, Error> {
        self.finish()
    }
}

impl SerializeTupleStruct for ArraySerializer {
    type Ok = Out;
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.push(value)
    }

    fn end(self) -> Result<Out, Error> {
        self.finish()
    }
}

impl SerializeTupleVariant for ArraySerializer {
    type Ok = Out;
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.push(value)
    }

    fn end(self) -> Result<Out, Error> {
        self.finish()
    }
}

struct DictionarySerializer {
    builder: DictionaryBuilder,
    key: Option<Retained<XpcString>>,
    variant: Option<&'static str>,
}

impl DictionarySerializer {
    fn new(variant: Option<&'static str>) -> Self {
        Self {
            builder: Dictionary::builder(),
            key: None,
            variant,
        }
    }

    fn field<T: Serialize + ?Sized>(&mut self, key: &str, value: &T) -> Result<(), Error> {
        value
            .serialize(ValueSerializer)
            .map_err(|e| e.at_key(key))
            .and_then(|out| self.insert(key, out))
    }

    fn insert(&mut self, key: &str, out: Out) -> Result<(), Error> {
        let Some(obj) = out else {
            return Ok(());
        };
        let mut buf = [0; STACK_TEXT];
        self.put(&c_text(key, &mut buf)?, obj)
    }

    /// Adds an entry, failing when the key is already there, as when a struct field and a
    /// flattened map share a key.
    fn put(&mut self, key: &CStr, value: Retained<Object>) -> Result<(), Error> {
        if self.builder.contains_key(key) {
            return Err(Error::new(format_args!(
                "the key `{}` appears twice in one dictionary",
                key.to_string_lossy()
            )));
        }
        self.builder.extend([(key, value)]);
        Ok(())
    }

    fn finish(self) -> Result<Out, Error> {
        tag(self.variant, self.builder.build().into())
    }
}

impl SerializeMap for DictionarySerializer {
    type Ok = Out;
    type Error = Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        key.serialize(ValueSerializer)
            .and_then(map_key)
            .map(|key| self.key = Some(key))
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let key = self
            .key
            .take()
            .ok_or_else(|| Error::new("a map value was serialized before its key"))?;
        value
            .serialize(ValueSerializer)
            .map_err(|e| e.at_key(&key.to_string()))
            .and_then(|out| self.put(key.to_c_str(), or_null(out)))
    }

    fn end(self) -> Result<Out, Error> {
        self.finish()
    }
}

impl SerializeStruct for DictionarySerializer {
    type Ok = Out;
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.field(key, value)
    }

    fn end(self) -> Result<Out, Error> {
        self.finish()
    }
}

impl SerializeStructVariant for DictionarySerializer {
    type Ok = Out;
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.field(key, value)
    }

    fn end(self) -> Result<Out, Error> {
        self.finish()
    }
}

fn utf8(bytes: &[u8]) -> Result<&str, Error> {
    std::str::from_utf8(bytes).map_err(|e| Error::new(format_args!("a string isn't UTF-8: {e}")))
}

fn unsupported(value: ValueRef<'_>) -> Error {
    let found = value.as_object().type_name().to_string_lossy();
    let field = match value {
        ValueRef::Fd(_) => Fd::NAME,
        ValueRef::Endpoint(_) => Endpoint::NAME,
        _ => return Error::new(format_args!("XPC type {found} has no serde equivalent")),
    };
    Error::new(format_args!(
        "an XPC {found} deserializes only into a `Retained<{field}>` that serde doesn't buffer, \
         so not under `#[serde(flatten)]` or in an untagged or internally tagged enum"
    ))
}

fn offer(name: &str, value: ValueRef<'_>) -> Option<SlotGuard> {
    is_marker(name).then(|| SlotGuard::new(Slot::filled(value.as_object())))
}

struct ValueDeserializer<'de> {
    value: ValueRef<'de>,
}

impl<'de> Deserializer<'de> for ValueDeserializer<'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.value {
            ValueRef::Bool(v) => visitor.visit_bool(v.value()),
            ValueRef::Int64(v) => visitor.visit_i64(v.value()),
            ValueRef::Uint64(v) => visitor.visit_u64(v.value()),
            ValueRef::Double(v) => visitor.visit_f64(v.value()),
            ValueRef::String(v) => utf8(v.as_bytes()).and_then(|v| visitor.visit_borrowed_str(v)),
            ValueRef::Data(v) => visitor.visit_borrowed_bytes(v.as_slice()),
            ValueRef::Array(v) => {
                let mut seq = SeqDeserializer {
                    iter: v.iter(),
                    len: v.len(),
                };
                visitor
                    .visit_seq(&mut seq)
                    .and_then(|value| seq.end().map(|()| value))
            }
            ValueRef::Dictionary(v) => visitor.visit_map(MapDeserializer {
                iter: v.iter(),
                value: None,
            }),
            ValueRef::Null(_) => visitor.visit_unit(),
            ValueRef::Uuid(v) => visitor.visit_string(v.to_string()),
            ValueRef::Date(v) => visitor.visit_i64(v.unix_nanos()),
            other => Err(unsupported(other)),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.value {
            ValueRef::Null(_) => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        let _offer = offer(name, self.value);
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        EnumDeserializer::new(self.value).and_then(|e| visitor.visit_enum(e))
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    serde_core::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf unit
        unit_struct seq tuple tuple_struct map struct identifier
    }
}

struct SeqDeserializer<'de> {
    iter: ArrayIter<'de>,
    len: usize,
}

impl SeqDeserializer<'_> {
    /// Fails if the visitor left values unread, such as a third value for a pair.
    fn end(&self) -> Result<(), Error> {
        let unread = self.iter.len();
        if unread == 0 {
            Ok(())
        } else {
            let expected = format!("{} values", self.len - unread);
            Err(Error::invalid_length(self.len, &expected.as_str()))
        }
    }
}

impl<'de> SeqAccess<'de> for SeqDeserializer<'de> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Error> {
        let index = self.len - self.iter.len();
        self.iter
            .next()
            .map(|value| {
                seed.deserialize(ValueDeserializer { value })
                    .map_err(|e| e.at_index(index))
            })
            .transpose()
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.iter.len())
    }
}

struct MapDeserializer<'de> {
    iter: DictionaryIter<'de>,
    value: Option<(&'de CStr, ValueRef<'de>)>,
}

impl<'de> MapAccess<'de> for MapDeserializer<'de> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Error> {
        self.iter
            .next()
            .map(|(key, value)| {
                self.value = Some((key, value));
                utf8(key.to_bytes()).and_then(|key| seed.deserialize(KeyDeserializer(key)))
            })
            .transpose()
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        let (key, value) = self
            .value
            .take()
            .ok_or_else(|| Error::new("a map value was deserialized before its key"))?;
        seed.deserialize(ValueDeserializer { value })
            .map_err(|e| e.at_key(&key.to_string_lossy()))
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.iter.len())
    }
}

/// A dictionary key, which reads into a string, a unit variant, or an `Option` or newtype around
/// one, matching the keys the serializer accepts.
struct KeyDeserializer<'de>(&'de str);

impl<'de> Deserializer<'de> for KeyDeserializer<'de> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_borrowed_str(self.0)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        BorrowedStrDeserializer::new(self.0).deserialize_enum(name, variants, visitor)
    }

    serde_core::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf unit
        unit_struct seq tuple tuple_struct map struct identifier ignored_any
    }
}

/// An enum variant, from a string for a unit variant or a dictionary with one key for the others.
struct EnumDeserializer<'de> {
    variant: &'de str,
    value: Option<ValueRef<'de>>,
}

fn not_an_enum(value: ValueRef<'_>) -> Error {
    Error::new(format_args!(
        "expected an enum as a string or a dictionary with one key, found {}",
        value.as_object().type_name().to_string_lossy()
    ))
}

impl<'de> EnumDeserializer<'de> {
    fn new(value: ValueRef<'de>) -> Result<Self, Error> {
        match value {
            ValueRef::String(name) => Ok(Self {
                variant: utf8(name.as_bytes())?,
                value: None,
            }),
            ValueRef::Dictionary(dict) => {
                // A peer's dictionary may report a count that doesn't match its entries
                let mut entries = dict.iter();
                match (entries.next(), entries.next()) {
                    (Some((name, value)), None) => Ok(Self {
                        variant: utf8(name.to_bytes())?,
                        value: Some(value),
                    }),
                    _ => Err(not_an_enum(value)),
                }
            }
            _ => Err(not_an_enum(value)),
        }
    }

    /// Fails for the string form, which has no value.
    fn content(&self) -> Result<ValueDeserializer<'de>, Error> {
        self.value
            .map(|value| ValueDeserializer { value })
            .ok_or_else(|| {
                Error::new(format_args!(
                    "variant `{}` needs a dictionary with its value",
                    self.variant
                ))
            })
    }
}

impl<'de> EnumAccess<'de> for EnumDeserializer<'de> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Error> {
        seed.deserialize(BorrowedStrDeserializer::new(self.variant))
            .map(|variant| (variant, self))
    }
}

impl<'de> VariantAccess<'de> for EnumDeserializer<'de> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        self.value.map_or(Ok(()), |value| {
            <()>::deserialize(ValueDeserializer { value }).map_err(|e| e.at_key(self.variant))
        })
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        let variant = self.variant;
        self.content()
            .and_then(|content| seed.deserialize(content).map_err(|e| e.at_key(variant)))
    }

    fn tuple_variant<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value, Error> {
        let variant = self.variant;
        self.content().and_then(|content| {
            content
                .deserialize_seq(visitor)
                .map_err(|e| e.at_key(variant))
        })
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        let variant = self.variant;
        self.content().and_then(|content| {
            content
                .deserialize_map(visitor)
                .map_err(|e| e.at_key(variant))
        })
    }
}

mod value;

#[cfg(test)]
mod tests;
