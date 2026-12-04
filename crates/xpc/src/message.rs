//! XPC messages and the values they hold.
//!
//! ```
//! use xpc::message::{Dictionary, ValueRef};
//!
//! let message = Dictionary::builder()
//!     .insert_string(c"command", c"resize")
//!     .insert_int64(c"width", 800)
//!     .build();
//!
//! assert_eq!(message.get_string(c"command"), Some(c"resize"));
//! assert_eq!(message.get_int64(c"width"), 800);
//! assert!(matches!(message.get(c"width"), Some(ValueRef::Int64(w)) if w.value() == 800));
//! ```

mod array;
mod data;
mod date;
mod dictionary;
mod fd;
mod scalar;
mod string;
mod uuid;

pub use array::{Array, ArrayBuilder};
pub use data::Data;
pub use date::Date;
pub use dictionary::{Dictionary, DictionaryBuilder, ReplyBuilder};
pub use fd::Fd;
pub use scalar::{Bool, Double, Int64, Null, Uint64};
pub use string::String;
pub use uuid::Uuid;

use crate::{
    object::{Object, Ty},
    rc::{Retained, XpcObject},
};

/// A value that a dictionary or array can hold.
pub trait AsValue: value::Sealed {
    /// Returns the value as an [`Object`].
    fn as_object(&self) -> &Object;
}

mod value {
    pub trait Sealed {}
}

/// Panics in debug builds if `obj` is a connection. A connection can arrive here only as an
/// [`Object`], because a connection doesn't implement [`AsValue`]. libxpc rejects a message that
/// holds a connection without undefined behavior, so release builds skip the check.
#[inline]
fn debug_assert_not_connection(obj: &Object) {
    debug_assert!(
        !obj.is_ty(&Ty::Connection),
        "a connection can't travel in a message"
    );
}

macro_rules! value_types {
    ($($ty:ident),*) => {
        /// An owned XPC value of any type.
        #[derive(Clone)]
        #[non_exhaustive]
        pub enum Value {
            $(
                #[doc = concat!("Holds a value of type [`", stringify!($ty), "`].")]
                $ty(Retained<$ty>),
            )*
            /// Holds a value of a type without its own variant.
            Other(Retained<Object>),
        }

        /// A borrowed XPC value of any type.
        #[derive(Clone, Copy)]
        #[non_exhaustive]
        pub enum ValueRef<'a> {
            $(
                #[doc = concat!("Borrows a value of type [`", stringify!($ty), "`].")]
                $ty(&'a $ty),
            )*
            /// Borrows a value of a type without its own variant.
            Other(&'a Object),
        }

        impl Value {
            /// Returns the value as an [`Object`].
            #[inline]
            #[must_use]
            pub fn as_object(&self) -> &Object {
                match self {
                    $(Self::$ty(v) => v.as_object(),)*
                    Self::Other(v) => v,
                }
            }

            /// Converts to a `Retained<Object>`.
            #[inline]
            #[must_use]
            pub fn into_object(self) -> Retained<Object> {
                match self {
                    $(Self::$ty(v) => v.into(),)*
                    Self::Other(v) => v,
                }
            }
        }

        impl<'a> ValueRef<'a> {
            /// Returns the value as an [`Object`].
            #[inline]
            #[must_use]
            pub fn as_object(&self) -> &'a Object {
                match *self {
                    $(Self::$ty(v) => v.as_object(),)*
                    Self::Other(v) => v,
                }
            }

            /// Converts to an owned [`Value`].
            #[inline]
            #[must_use]
            pub fn to_value(self) -> Value {
                match self {
                    $(Self::$ty(v) => Value::$ty(v.to_owned()),)*
                    Self::Other(v) => Value::Other(v.to_owned()),
                }
            }
        }

        impl From<Retained<Object>> for Value {
            #[inline]
            fn from(obj: Retained<Object>) -> Self {
                let ty = obj.xpc_type();
                $(
                    if ty == Ty::$ty.value() {
                        // SAFETY: The object's type was just checked
                        return Self::$ty(unsafe { Retained::cast_unchecked(obj) });
                    }
                )*
                Self::Other(obj)
            }
        }

        impl<'a> From<&'a Object> for ValueRef<'a> {
            #[inline]
            fn from(obj: &'a Object) -> Self {
                let ty = obj.xpc_type();
                $(
                    if ty == Ty::$ty.value() {
                        // SAFETY: The object's type was just checked
                        return Self::$ty(unsafe { obj.cast_unchecked() });
                    }
                )*
                Self::Other(obj)
            }
        }

        impl std::fmt::Debug for Value {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                std::fmt::Debug::fmt(&ValueRef::from(self), f)
            }
        }

        /// Prints the inner value's `Debug` output, and prints `Other` with libxpc's type name,
        /// such as `Other("endpoint")`.
        impl std::fmt::Debug for ValueRef<'_> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match *self {
                    $(Self::$ty(v) => std::fmt::Debug::fmt(v, f),)*
                    Self::Other(v) => f.debug_tuple("Other").field(&v.type_name()).finish(),
                }
            }
        }

        impl<'a> From<&'a Value> for ValueRef<'a> {
            #[inline]
            fn from(value: &'a Value) -> Self {
                match value {
                    $(Value::$ty(v) => Self::$ty(v),)*
                    Value::Other(v) => Self::Other(v),
                }
            }
        }

        $(
            impl From<Retained<$ty>> for Value {
                #[inline]
                fn from(value: Retained<$ty>) -> Self {
                    Self::$ty(value)
                }
            }

            impl<'a> From<&'a $ty> for ValueRef<'a> {
                #[inline]
                fn from(value: &'a $ty) -> Self {
                    Self::$ty(value)
                }
            }

            impl value::Sealed for $ty {}

            impl AsValue for $ty {
                #[inline]
                fn as_object(&self) -> &Object {
                    $ty::as_object(self)
                }
            }
        )*
    };
}

value_types!(
    Array, Bool, Data, Date, Dictionary, Double, Fd, Int64, Null, String, Uint64, Uuid
);

impl From<Value> for Retained<Object> {
    #[inline]
    fn from(value: Value) -> Self {
        value.into_object()
    }
}

impl value::Sealed for Object {}

impl AsValue for Object {
    #[inline]
    fn as_object(&self) -> &Object {
        self
    }
}

impl value::Sealed for ValueRef<'_> {}

impl AsValue for ValueRef<'_> {
    #[inline]
    fn as_object(&self) -> &Object {
        ValueRef::as_object(self)
    }
}

impl value::Sealed for Value {}

impl AsValue for Value {
    #[inline]
    fn as_object(&self) -> &Object {
        Value::as_object(self)
    }
}

impl<T: AsValue + ?Sized> value::Sealed for &T {}

impl<T: AsValue + ?Sized> AsValue for &T {
    #[inline]
    fn as_object(&self) -> &Object {
        T::as_object(self)
    }
}

impl<T: XpcObject + AsValue> value::Sealed for Retained<T> {}

impl<T: XpcObject + AsValue> AsValue for Retained<T> {
    #[inline]
    fn as_object(&self) -> &Object {
        AsValue::as_object(&**self)
    }
}

#[cfg(test)]
mod tests;
