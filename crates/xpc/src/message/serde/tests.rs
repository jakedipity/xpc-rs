use std::{
    collections::{BTreeMap, HashMap},
    ffi::CString,
    fs::File,
    marker::PhantomData,
    os::fd::AsFd,
    panic::{self, AssertUnwindSafe},
};

use ::serde::{
    Deserialize, Serialize, Serializer,
    de::{DeserializeOwned, IntoDeserializer, Visitor, value},
};

use super::{
    Error, ObjectVisitor, ValueDeserializer, ValueSerializer, from_dictionary, to_dictionary,
    value::{ValueVisitor, deserialize_uuid, serialize_uuid},
};
use crate::{
    message::{
        Array, AsValue, Data, Date, Dictionary, Double, Endpoint, Fd, Int64, Null, String, Uint64,
        Uuid, Value, ValueRef,
        tests::{endpoint, unwrapped},
    },
    rc::Retained,
};

const _: () = {
    const fn owned<T: Send + Sync + 'static>() {}
    owned::<Error>();
};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Unit;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Newtype(u32);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Pair(i32, std::string::String);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Inner {
    name: std::string::String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Shape {
    Empty,
    Circle(f64),
    Line(i32, i32),
    Rect { w: u32, h: u32 },
    Maybe(Option<u32>),
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Everything {
    bool: bool,
    i8: i8,
    i16: i16,
    i32: i32,
    i64: i64,
    i128: i128,
    u8: u8,
    u16: u16,
    u32: u32,
    u64: u64,
    u128: u128,
    f32: f32,
    f64: f64,
    char: char,
    string: std::string::String,
    #[serde(with = "serde_bytes")]
    bytes: Vec<u8>,
    unit: (),
    unit_struct: Unit,
    newtype: Newtype,
    some: Option<u32>,
    none: Option<u32>,
    seq: Vec<Option<u8>>,
    tuple: (u8, std::string::String),
    tuple_struct: Pair,
    map: HashMap<std::string::String, i32>,
    char_keys: BTreeMap<char, bool>,
    nested: Inner,
    shapes: Vec<Shape>,
}

fn everything() -> Everything {
    Everything {
        bool: true,
        i8: -8,
        i16: -16,
        i32: -32,
        i64: i64::MIN,
        i128: -128,
        u8: 8,
        u16: 16,
        u32: 32,
        u64: u64::MAX,
        u128: 128,
        f32: 1.5,
        f64: -2.25,
        char: 'é',
        string: "text".into(),
        bytes: vec![0, 1, 255],
        unit: (),
        unit_struct: Unit,
        newtype: Newtype(7),
        some: Some(3),
        none: None,
        seq: vec![Some(1), None],
        tuple: (4, "four".into()),
        tuple_struct: Pair(-5, "five".into()),
        map: HashMap::from([("a".into(), 1), ("b".into(), 2)]),
        char_keys: BTreeMap::from([('x', true)]),
        nested: Inner {
            name: "inner".into(),
        },
        shapes: vec![
            Shape::Empty,
            Shape::Circle(1.0),
            Shape::Line(1, 2),
            Shape::Rect { w: 3, h: 4 },
            Shape::Maybe(None),
            Shape::Maybe(Some(5)),
        ],
    }
}

/// A struct with one field `v`, for tests about a single value.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct V<T> {
    v: T,
}

fn single(value: impl AsValue) -> Retained<Dictionary> {
    Dictionary::builder().insert(c"v", value).build()
}

fn read<T: DeserializeOwned>(value: impl AsValue) -> Result<T, Error> {
    from_dictionary::<V<T>>(&single(value)).map(|v| v.v)
}

fn read_err<T: DeserializeOwned>(value: impl AsValue) -> std::string::String {
    read::<T>(value)
        .err()
        .expect("deserialization fails")
        .to_string()
}

fn write_err<T: Serialize>(value: T) -> std::string::String {
    to_dictionary(&V { v: value })
        .expect_err("serialization fails")
        .to_string()
}

const UUID: [u8; 16] = [
    0x6f, 0x1c, 0x0a, 0x52, 0x9b, 0x3e, 0x4d, 0x1f, 0x8a, 0x7c, 0x2e, 0x5b, 0x9d, 0x0c, 0x4f, 0x61,
];
const UUID_TEXT: &str = "6f1c0a52-9b3e-4d1f-8a7c-2e5b9d0c4f61";

fn dev_null() -> Retained<Fd> {
    Fd::new(File::open("/dev/null").unwrap().as_fd()).unwrap()
}

#[test]
fn every_mapping_round_trips() {
    let value = everything();
    let dict = to_dictionary(&value).unwrap();

    assert_eq!(dict.get_bool(c"bool"), Some(true));
    assert_eq!(dict.get_int64(c"i8"), Some(-8));
    assert_eq!(dict.get_int64(c"i16"), Some(-16));
    assert_eq!(dict.get_int64(c"i32"), Some(-32));
    assert_eq!(dict.get_int64(c"i64"), Some(i64::MIN));
    assert_eq!(dict.get_int64(c"i128"), Some(-128));
    assert_eq!(dict.get_uint64(c"u8"), Some(8));
    assert_eq!(dict.get_uint64(c"u16"), Some(16));
    assert_eq!(dict.get_uint64(c"u32"), Some(32));
    assert_eq!(dict.get_uint64(c"u64"), Some(u64::MAX));
    assert_eq!(dict.get_uint64(c"u128"), Some(128));
    assert_eq!(dict.get_double(c"f32"), Some(1.5));
    assert_eq!(dict.get_double(c"f64"), Some(-2.25));
    assert_eq!(dict.get_string(c"char"), Some(c"é"));
    assert_eq!(dict.get_string(c"string"), Some(c"text"));
    assert_eq!(dict.get_data(c"bytes"), Some(&[0, 1, 255][..]));
    assert!(matches!(dict.get(c"unit"), Some(ValueRef::Null(_))));
    assert!(matches!(dict.get(c"unit_struct"), Some(ValueRef::Null(_))));
    assert_eq!(dict.get_uint64(c"newtype"), Some(7));
    assert_eq!(dict.get_uint64(c"some"), Some(3));
    assert!(!dict.contains_key(c"none"));

    let seq = dict.get_array(c"seq").unwrap();
    assert_eq!(seq.len(), 2);
    assert_eq!(seq.get_uint64(0), Some(1));
    assert!(matches!(seq.get(1), Some(ValueRef::Null(_))));
    let tuple = dict.get_array(c"tuple").unwrap();
    assert_eq!(tuple.get_uint64(0), Some(4));
    assert_eq!(tuple.get_string(1), Some(c"four"));
    let tuple_struct = dict.get_array(c"tuple_struct").unwrap();
    assert_eq!(tuple_struct.get_int64(0), Some(-5));
    let map = dict.get_dictionary(c"map").unwrap();
    assert_eq!(map.get_int64(c"b"), Some(2));
    assert_eq!(
        dict.get_dictionary(c"char_keys").unwrap().get_bool(c"x"),
        Some(true)
    );
    assert_eq!(
        dict.get_dictionary(c"nested").unwrap().get_string(c"name"),
        Some(c"inner")
    );

    let shapes = dict.get_array(c"shapes").unwrap();
    assert_eq!(shapes.get_string(0), Some(c"Empty"));
    let circle = shapes.get_dictionary(1).unwrap();
    assert_eq!(circle.len(), 1);
    assert_eq!(circle.get_double(c"Circle"), Some(1.0));
    let line = shapes
        .get_dictionary(2)
        .unwrap()
        .get_array(c"Line")
        .unwrap();
    assert_eq!(line.get_int64(1), Some(2));
    let rect = shapes.get_dictionary(3).unwrap().get_dictionary(c"Rect");
    assert_eq!(rect.unwrap().get_uint64(c"h"), Some(4));
    let none = shapes.get_dictionary(4).unwrap();
    assert!(matches!(none.get(c"Maybe"), Some(ValueRef::Null(_))));

    assert_eq!(from_dictionary::<Everything>(&dict).unwrap(), value);
}

#[test]
fn none_is_left_out_of_struct_fields_and_null_elsewhere() {
    let map = HashMap::from([("a".to_owned(), None), ("b".to_owned(), Some(1))]);
    let dict = to_dictionary(&map).unwrap();
    assert!(matches!(dict.get(c"a"), Some(ValueRef::Null(_))));
    assert_eq!(dict.get_int64(c"b"), Some(1));
    assert_eq!(
        from_dictionary::<HashMap<std::string::String, Option<i32>>>(&dict).unwrap(),
        map
    );

    let dict = to_dictionary(&V {
        v: (None::<u8>, Some(Some(2))),
    })
    .unwrap();
    let array = dict.get_array(c"v").unwrap();
    assert!(matches!(array.get(0), Some(ValueRef::Null(_))));
    assert_eq!(array.get_int64(1), Some(2));

    let dict = to_dictionary(&V {
        v: Some(None::<u8>),
    })
    .unwrap();
    assert!(dict.is_empty());
}

#[test]
fn missing_keys_and_null_read_as_none() {
    assert_eq!(read::<Option<u32>>(Null::new()).unwrap(), None);
    assert_eq!(read::<Option<u32>>(Uint64::new(3)).unwrap(), Some(3));
    let empty = Dictionary::builder().build();
    assert_eq!(from_dictionary::<V<Option<u32>>>(&empty).unwrap().v, None);
    let err = from_dictionary::<V<u32>>(&empty).unwrap_err();
    assert_eq!(err.to_string(), "missing field `v`");
}

#[test]
fn integers_cross_signedness_when_they_fit() {
    assert_eq!(read::<u64>(Int64::new(0)).unwrap(), 0);
    assert_eq!(
        read::<u64>(Int64::new(i64::MAX)).unwrap(),
        i64::MAX.unsigned_abs()
    );
    assert_eq!(
        read_err::<u64>(Int64::new(-1)),
        "v: invalid value: integer `-1`, expected u64"
    );
    assert_eq!(read::<u8>(Int64::new(255)).unwrap(), 255);
    assert!(read::<u8>(Int64::new(256)).is_err());
    assert_eq!(read::<u8>(Uint64::new(255)).unwrap(), 255);
    assert!(read::<u8>(Uint64::new(256)).is_err());

    let max = i64::MAX.unsigned_abs();
    assert_eq!(read::<i64>(Uint64::new(max)).unwrap(), i64::MAX);
    assert_eq!(
        read_err::<i64>(Uint64::new(max + 1)),
        "v: invalid value: integer `9223372036854775808`, expected i64"
    );
    assert_eq!(read::<i8>(Uint64::new(127)).unwrap(), 127);
    assert!(read::<i8>(Uint64::new(128)).is_err());
    assert_eq!(read::<i8>(Int64::new(-128)).unwrap(), -128);
    assert!(read::<i8>(Int64::new(-129)).is_err());

    assert_eq!(
        read::<i128>(Uint64::new(u64::MAX)).unwrap(),
        i128::from(u64::MAX)
    );
    assert_eq!(
        read::<u128>(Uint64::new(u64::MAX)).unwrap(),
        u128::from(u64::MAX)
    );
    assert!(read::<u128>(Int64::new(-1)).is_err());
    assert_eq!(read::<f64>(Double::new(0.5)).unwrap(), 0.5);
}

#[test]
fn wide_integers_must_fit_in_64_bits() {
    let fits = to_dictionary(&V {
        v: i128::from(i64::MIN),
    })
    .unwrap();
    assert_eq!(fits.get_int64(c"v"), Some(i64::MIN));
    assert_eq!(
        write_err(i128::from(i64::MAX) + 1),
        "v: 9223372036854775808 doesn't fit in an XPC int64"
    );
    assert_eq!(
        write_err(u128::from(u64::MAX) + 1),
        "v: 18446744073709551616 doesn't fit in an XPC uint64"
    );
    let fits = to_dictionary(&V {
        v: u128::from(u64::MAX),
    })
    .unwrap();
    assert_eq!(fits.get_uint64(c"v"), Some(u64::MAX));
}

#[derive(Serialize)]
struct LongKey {
    #[serde(rename = "a_key_that_is_longer_than_sixty_four_bytes_so_it_needs_a_heap_copy_x")]
    v: u8,
}

#[derive(Serialize)]
struct NulKey {
    #[serde(rename = "nul\0key")]
    v: u8,
}

#[derive(Serialize)]
enum NulVariant {
    #[serde(rename = "nul\0variant")]
    Bad(u8),
}

#[test]
fn strings_and_keys_reject_nuls() {
    let nul = "v: a string or key can't contain a nul";
    assert_eq!(write_err("a\0b"), nul);
    assert_eq!(write_err('\0'), nul);
    assert_eq!(write_err("x".repeat(100) + "\0"), nul);
    assert_eq!(
        to_dictionary(&NulKey { v: 1 }).unwrap_err().to_string(),
        "a string or key can't contain a nul"
    );
    assert_eq!(
        write_err(NulVariant::Bad(1)),
        "v: a string or key can't contain a nul"
    );
    assert_eq!(
        write_err(BTreeMap::from([("a\0", 1)])),
        "v: a string or key can't contain a nul"
    );

    for len in [63, 64, 100] {
        let text = "x".repeat(len);
        let dict = to_dictionary(&V { v: &text }).unwrap();
        assert_eq!(dict.get_string(c"v").unwrap().to_bytes(), text.as_bytes());
    }
    let dict = to_dictionary(&LongKey { v: 1 }).unwrap();
    assert_eq!(
        dict.get_uint64(c"a_key_that_is_longer_than_sixty_four_bytes_so_it_needs_a_heap_copy_x"),
        Some(1)
    );
}

#[test]
fn map_keys_must_be_strings() {
    assert_eq!(
        write_err(BTreeMap::from([(1, 2)])),
        "v: a map key must serialize as a string, not int64"
    );
    assert_eq!(
        write_err(BTreeMap::from([(None::<&str>, 2)])),
        "v: a map key must serialize as a string, not `None`"
    );
    assert!(
        read::<BTreeMap<u32, u32>>(Dictionary::builder().insert_int64(c"1", 1).build()).is_err()
    );
}

#[test]
fn the_top_level_must_be_a_dictionary() {
    #[derive(Serialize)]
    struct Wrapper(Inner);

    let err = |result: Result<Retained<Dictionary>, Error>| result.unwrap_err().to_string();
    assert_eq!(
        err(to_dictionary(&5_u32)),
        "the top-level value must serialize as a dictionary, not uint64"
    );
    assert_eq!(
        err(to_dictionary(&[1])),
        "the top-level value must serialize as a dictionary, not array"
    );
    assert_eq!(
        err(to_dictionary(&None::<Inner>)),
        "the top-level value must serialize as a dictionary, not `None`"
    );
    assert_eq!(
        err(to_dictionary(&Shape::Empty)),
        "the top-level value must serialize as a dictionary, not string"
    );
    let inner = Inner { name: "n".into() };
    let wrapped = to_dictionary(&Wrapper(inner)).unwrap();
    assert_eq!(wrapped.get_string(c"name"), Some(c"n"));
    let circle = to_dictionary(&Shape::Circle(2.0)).unwrap();
    assert_eq!(circle.get_double(c"Circle"), Some(2.0));
    let map = to_dictionary(&BTreeMap::from([("k", "v")])).unwrap();
    assert_eq!(map.get_string(c"k"), Some(c"v"));
}

#[test]
fn borrowed_fields_point_into_the_dictionary() {
    #[derive(Deserialize)]
    struct Borrowed<'a> {
        text: &'a str,
        bytes: &'a [u8],
    }

    let dict = Dictionary::builder()
        .insert_string(c"text", c"hello")
        .insert_data(c"bytes", b"raw")
        .build();
    let borrowed: Borrowed<'_> = from_dictionary(&dict).unwrap();
    assert_eq!(borrowed.text, "hello");
    assert_eq!(borrowed.bytes, b"raw");
    assert_eq!(
        borrowed.text.as_ptr(),
        dict.get_string(c"text").unwrap().as_ptr().cast()
    );
    assert_eq!(
        borrowed.bytes.as_ptr(),
        dict.get_data(c"bytes").unwrap().as_ptr()
    );
}

#[test]
fn text_that_isnt_utf8_fails() {
    let invalid = || String::new(c"\xff");
    assert!(read_err::<std::string::String>(invalid()).starts_with("v: a string isn't UTF-8"));
    assert!(read_err::<Shape>(invalid()).starts_with("v: a string isn't UTF-8"));
    let variant = Dictionary::builder().insert_int64(c"\xff", 1).build();
    assert!(read_err::<Shape>(variant).starts_with("v: a string isn't UTF-8"));
    let key = Dictionary::builder().insert_int64(c"\xff", 1).build();
    let err = from_dictionary::<BTreeMap<std::string::String, i64>>(&key).unwrap_err();
    assert!(err.to_string().starts_with("a string isn't UTF-8"), "{err}");
    let data: std::string::String = read(String::new(c"ok")).unwrap();
    assert_eq!(data, "ok");
}

#[test]
fn any_reads_every_plain_type() {
    let dict = Dictionary::builder()
        .insert_bool(c"bool", true)
        .insert_int64(c"int", -1)
        .insert_uint64(c"uint", 1)
        .insert_double(c"double", 0.5)
        .insert_string(c"string", c"s")
        .insert(c"array", Array::builder().push_int64(1).build())
        .insert(c"null", Null::new())
        .insert(c"dict", Dictionary::builder().build())
        .build();
    let json: serde_json::Value = from_dictionary(&dict).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "bool": true,
            "int": -1,
            "uint": 1,
            "double": 0.5,
            "string": "s",
            "array": [1],
            "null": null,
            "dict": {},
        })
    );
    assert_eq!(
        read_err::<serde_json::Value>(Data::new(b"d")),
        "v: invalid type: byte array, expected any valid JSON value"
    );
}

#[test]
fn plain_fields_read_the_serde_forms_of_xpc_types() {
    use serde_json::Value as Json;

    assert_eq!(
        read_err::<Json>(dev_null()),
        "v: an XPC fd deserializes only into a `Retained<Fd>` that serde doesn't buffer, so not under `#[serde(flatten)]` or in an untagged or internally tagged enum"
    );
    assert_eq!(
        read_err::<Json>(endpoint()),
        "v: an XPC endpoint deserializes only into a `Retained<Endpoint>` that serde doesn't buffer, so not under `#[serde(flatten)]` or in an untagged or internally tagged enum"
    );
    assert_eq!(
        read::<Json>(Uuid::new(UUID)).unwrap(),
        Json::from(UUID_TEXT)
    );
    assert_eq!(
        read::<Json>(Date::from_unix_nanos(1)).unwrap(),
        Json::from(1)
    );
    assert_eq!(
        read_err::<Json>(unwrapped()),
        "v: XPC type error has no serde equivalent"
    );
}

#[test]
fn enums_read_both_forms() {
    assert_eq!(read::<Shape>(String::new(c"Empty")).unwrap(), Shape::Empty);
    let tagged = |key, value: Retained<crate::object::Object>| {
        Dictionary::builder().insert(key, value).build()
    };
    assert_eq!(
        read::<Shape>(tagged(c"Empty", Null::new().into())).unwrap(),
        Shape::Empty
    );
    assert_eq!(
        read_err::<Shape>(tagged(c"Empty", Int64::new(1).into())),
        "v.Empty: invalid type: integer `1`, expected unit"
    );
    assert_eq!(
        read_err::<Shape>(Int64::new(1)),
        "v: expected an enum as a string or a dictionary with one key, found int64"
    );
    let two_keys = Dictionary::builder()
        .insert_int64(c"a", 1)
        .insert_int64(c"b", 2)
        .build();
    assert_eq!(
        read_err::<Shape>(two_keys),
        "v: expected an enum as a string or a dictionary with one key, found dictionary"
    );
    for variant in [c"Circle", c"Line", c"Rect"] {
        let err = read_err::<Shape>(String::new(variant));
        let name = variant.to_str().unwrap();
        assert_eq!(
            err,
            format!("v: variant `{name}` needs a dictionary with its value")
        );
    }
    assert_eq!(
        read_err::<Shape>(tagged(c"Circle", String::new(c"x").into())),
        "v.Circle: invalid type: string \"x\", expected f64"
    );
    assert_eq!(
        read_err::<Shape>(tagged(
            c"Line",
            Array::builder().push_int64(1).build().into()
        )),
        "v.Line: invalid length 1, expected tuple variant Shape::Line with 2 elements"
    );
    assert_eq!(
        read_err::<Shape>(tagged(
            c"Rect",
            Dictionary::builder().insert_int64(c"w", 1).build().into()
        )),
        "v.Rect: missing field `h`"
    );
    assert!(read_err::<Shape>(String::new(c"Nope")).starts_with("v: unknown variant `Nope`"));
}

#[test]
fn arrays_must_not_have_extra_values() {
    let array = || Array::builder().push_int64(1).push_int64(2).push_int64(3);
    assert_eq!(
        read_err::<(u32, u32)>(array().build()),
        "v: invalid length 3, expected 2 values"
    );
    assert_eq!(read::<[u32; 3]>(array().build()).unwrap(), [1, 2, 3]);
    assert!(read::<(u32, u32, u32, u32)>(array().build()).is_err());
}

#[test]
fn errors_name_their_path() {
    #[derive(Serialize)]
    enum Text {
        Plain(&'static str),
    }

    #[derive(Debug, Serialize, Deserialize)]
    struct Outer {
        items: Vec<Inner>,
        grid: Vec<Vec<u8>>,
    }

    let items = Array::builder()
        .push(Dictionary::builder().insert_string(c"name", c"a").build())
        .push(Dictionary::builder().insert_int64(c"name", 5).build())
        .build();
    let grid = Array::builder()
        .push(Array::builder().push_int64(1).build())
        .build();
    let dict = Dictionary::builder()
        .insert(c"items", &items)
        .insert(c"grid", &grid)
        .build();
    assert_eq!(
        from_dictionary::<Outer>(&dict).unwrap_err().to_string(),
        "items[1].name: invalid type: integer `5`, expected a string"
    );

    let grid = Array::builder()
        .push(Array::builder().push_int64(1).build())
        .push(Array::builder().push_int64(2).push_int64(300).build())
        .build();
    let dict = Dictionary::builder()
        .insert(c"items", Array::builder().build())
        .insert(c"grid", grid)
        .build();
    assert_eq!(
        from_dictionary::<Outer>(&dict).unwrap_err().to_string(),
        "grid[1][1]: invalid value: integer `300`, expected u8"
    );

    let outer = Outer {
        items: vec![Inner { name: "a\0".into() }],
        grid: vec![],
    };
    assert_eq!(
        to_dictionary(&outer).unwrap_err().to_string(),
        "items[0].name: a string or key can't contain a nul"
    );
    assert_eq!(
        write_err(BTreeMap::from([("k", "a\0")])),
        "v.k: a string or key can't contain a nul"
    );
    assert_eq!(
        write_err(Text::Plain("a\0")),
        "v.Plain: a string or key can't contain a nul"
    );
}

#[derive(Serialize, Deserialize)]
struct Handles {
    fd: Retained<Fd>,
    endpoint: Retained<Endpoint>,
    uuid: Retained<Uuid>,
    date: Retained<Date>,
    fds: Vec<Retained<Fd>>,
    some_uuid: Option<Retained<Uuid>>,
    no_uuid: Option<Retained<Uuid>>,
    dates: BTreeMap<std::string::String, Retained<Date>>,
}

#[test]
fn xpc_types_pass_through_unchanged() {
    #[derive(Serialize)]
    struct Borrowing<'a> {
        fd: &'a Fd,
    }

    let handles = Handles {
        fd: dev_null(),
        endpoint: endpoint(),
        uuid: Uuid::new([7; 16]),
        date: Date::from_unix_nanos(-5),
        fds: vec![dev_null(), dev_null()],
        some_uuid: Some(Uuid::new([8; 16])),
        no_uuid: None,
        dates: BTreeMap::from([("start".into(), Date::from_unix_nanos(9))]),
    };
    let dict = to_dictionary(&handles).unwrap();
    assert_eq!(dict.get_fd(c"fd").unwrap().as_ptr(), handles.fd.as_ptr());
    assert_eq!(
        dict.get_endpoint(c"endpoint").unwrap().as_ptr(),
        handles.endpoint.as_ptr()
    );
    assert_eq!(dict.get_uuid(c"uuid"), Some(&[7; 16]));
    assert_eq!(dict.get_date(c"date"), Some(-5));
    let fds = dict.get_array(c"fds").unwrap();
    assert_eq!(fds.get_fd(1).unwrap().as_ptr(), handles.fds[1].as_ptr());
    assert_eq!(dict.get_uuid(c"some_uuid"), Some(&[8; 16]));
    assert!(!dict.contains_key(c"no_uuid"));
    let dates = dict.get_dictionary(c"dates").unwrap();
    assert_eq!(dates.get_date(c"start"), Some(9));

    let back: Handles = from_dictionary(&dict).unwrap();
    assert_eq!(back.fd.as_ptr(), handles.fd.as_ptr());
    assert_eq!(back.endpoint, handles.endpoint);
    assert_eq!(back.uuid.as_bytes(), &[7; 16]);
    assert_eq!(back.date.unix_nanos(), -5);
    assert_eq!(back.fds[0].as_ptr(), handles.fds[0].as_ptr());
    assert_eq!(back.some_uuid.unwrap().as_bytes(), &[8; 16]);
    assert!(back.no_uuid.is_none());
    assert_eq!(back.dates["start"].unix_nanos(), 9);
    let dict = to_dictionary(&Borrowing { fd: &handles.fd }).unwrap();
    assert_eq!(dict.get_fd(c"fd").unwrap().as_ptr(), handles.fd.as_ptr());

    let read_null: Option<Retained<Uuid>> = read(Null::new()).unwrap();
    assert!(read_null.is_none());
}

#[test]
fn xpc_type_fields_check_the_type() {
    assert_eq!(
        read_err::<Retained<Fd>>(Int64::new(1)),
        "v: expected an XPC `Fd`, found int64"
    );
    assert_eq!(
        read_err::<Retained<Uuid>>(Date::from_unix_nanos(1)),
        "v: expected an XPC `Uuid`, found date"
    );
    let err = from_dictionary::<Retained<Date>>(&Dictionary::builder().build()).unwrap_err();
    assert_eq!(err.to_string(), "expected an XPC `Date`, found dictionary");
}

#[test]
fn unknown_fields_skip_xpc_types() {
    let dict = Dictionary::builder()
        .insert_string(c"name", c"n")
        .insert(c"fd", dev_null())
        .build();
    let inner: Inner = from_dictionary(&dict).unwrap();
    assert_eq!(inner.name, "n");
}

#[test]
fn other_formats_use_serde_forms() {
    let fd = dev_null();
    let err = serde_json::to_string(&fd).unwrap_err();
    assert_eq!(
        err.to_string(),
        "an `Fd` serializes only through `xpc::message::serde::to_dictionary`, outside fields that \
         serde buffers"
    );
    assert!(serde_json::to_string(&*endpoint()).is_err());

    let uuid = Uuid::new(UUID);
    assert_eq!(
        serde_json::to_string(&uuid).unwrap(),
        format!("\"{UUID_TEXT}\"")
    );
    let date = Date::from_unix_nanos(-5);
    assert_eq!(serde_json::to_string(&date).unwrap(), "-5");
    assert_eq!(
        serde_json::from_str::<Retained<Uuid>>(&format!("\"{}\"", UUID_TEXT.to_uppercase()))
            .unwrap()
            .as_bytes(),
        &UUID
    );
    assert_eq!(
        serde_json::from_str::<Retained<Date>>("7")
            .unwrap()
            .unix_nanos(),
        7
    );
    assert_eq!(
        serde_json::from_str::<Retained<Date>>("-7")
            .unwrap()
            .unix_nanos(),
        -7
    );

    let err = serde_json::from_str::<Retained<Fd>>("1").unwrap_err();
    assert_eq!(
        err.to_string(),
        "only `xpc::message::serde::from_dictionary` can deserialize a `Retained<Fd>`"
    );
    assert!(serde_json::from_str::<Retained<Endpoint>>("1").is_err());
    assert!(serde_json::from_str::<Retained<Uuid>>("1").is_err());
    assert_eq!(
        serde_json::from_str::<Retained<Date>>("18446744073709551615")
            .unwrap_err()
            .to_string(),
        "invalid value: integer `18446744073709551615`, expected nanoseconds since the Unix epoch \
         at line 1 column 20"
    );

    let number: value::U32Deserializer<value::Error> = 0_u32.into_deserializer();
    let err = Retained::<Fd>::deserialize(number).unwrap_err();
    assert_eq!(
        err.to_string(),
        "invalid type: integer `0`, expected an XPC `Fd`"
    );
}

#[derive(Serialize, Deserialize)]
#[serde(rename = "$xpc::private::Fd")]
struct Impostor(u32);

#[test]
fn reserved_names_write_other_types_unchanged() {
    let dict = to_dictionary(&V { v: Impostor(1) }).unwrap();
    assert_eq!(dict.get_uint64(c"v"), Some(1));

    // A slot still holding the offered object would change serde_json's error to a type mismatch
    assert_eq!(read::<Impostor>(Uint64::new(2)).unwrap().0, 2);
    assert_eq!(
        serde_json::from_str::<Retained<Fd>>("1")
            .unwrap_err()
            .to_string(),
        "only `xpc::message::serde::from_dictionary` can deserialize a `Retained<Fd>`"
    );
}

#[test]
fn a_panic_resets_the_slot() {
    struct Panics;

    impl Serialize for Panics {
        fn serialize<S: Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            panic!("serialize panicked");
        }
    }

    #[derive(Serialize)]
    #[serde(rename = "$xpc::private::Fd")]
    struct PanickingImpostor(Panics);

    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        to_dictionary(&V {
            v: PanickingImpostor(Panics),
        })
    }));
    assert!(result.is_err());
    assert!(serde_json::to_string(&dev_null()).is_err());
}

#[test]
fn errors_format() {
    let err = read::<u8>(Int64::new(-1)).unwrap_err();
    let debug = format!("{err:?}");
    assert!(debug.contains("path: \"v\""), "{debug}");
    let source: &dyn std::error::Error = &err;
    assert!(source.source().is_none());
    assert_eq!(
        <Error as ::serde::ser::Error>::custom("plain").to_string(),
        "plain"
    );
}

#[test]
fn a_map_value_serialized_without_its_key_is_an_error() {
    use ::serde::ser::SerializeMap;

    struct ValueTwice;

    impl Serialize for ValueTwice {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut map = serializer.serialize_map(None)?;
            map.serialize_key("v")?;
            map.serialize_value(&1)?;
            map.serialize_value(&2)?;
            map.end()
        }
    }

    assert_eq!(
        to_dictionary(&ValueTwice).unwrap_err().to_string(),
        "a map value was serialized before its key"
    );
}

#[test]
fn a_map_value_deserialized_without_its_key_is_an_error() {
    use ::serde::{
        Deserializer,
        de::{IgnoredAny, MapAccess, Visitor},
    };

    struct ValueTwice;

    impl<'de> Visitor<'de> for ValueTwice {
        type Value = ();

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a map")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            map.next_key::<IgnoredAny>()?;
            map.next_value::<IgnoredAny>()?;
            map.next_value::<IgnoredAny>().map(drop)
        }
    }

    struct ReadsValueTwice;

    impl<'de> Deserialize<'de> for ReadsValueTwice {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            deserializer.deserialize_map(ValueTwice).map(|()| Self)
        }
    }

    let dict = Dictionary::builder().insert_int64(c"v", 1).build();
    assert_eq!(
        from_dictionary::<ReadsValueTwice>(&dict)
            .err()
            .unwrap()
            .to_string(),
        "a map value was deserialized before its key"
    );
}

#[test]
fn options_that_serde_cant_rebuild_from_a_missing_key_round_trip() {
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Label(Option<u32>);

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Request {
        label: Label,
        #[serde(default, with = "serde_bytes")]
        payload: Option<Vec<u8>>,
    }

    for request in [
        Request {
            label: Label(None),
            payload: None,
        },
        Request {
            label: Label(Some(7)),
            payload: Some(b"hi".to_vec()),
        },
    ] {
        let dict = to_dictionary(&request).unwrap();
        assert_eq!(from_dictionary::<Request>(&dict).unwrap(), request);
    }

    let dict = to_dictionary(&Request {
        label: Label(None),
        payload: None,
    })
    .unwrap();
    assert!(matches!(dict.get(c"label"), Some(ValueRef::Null(_))));
    assert!(!dict.contains_key(c"payload"));
}

#[test]
fn buffered_fields_cant_carry_xpc_types() {
    #[derive(Serialize, Deserialize)]
    struct Inner {
        fd: Retained<Fd>,
    }

    #[derive(Serialize, Deserialize)]
    struct Flattened {
        #[serde(flatten)]
        inner: Inner,
    }

    #[derive(Serialize)]
    enum Kind {
        Open { fd: Retained<Fd> },
    }

    #[derive(Serialize)]
    struct FlattenedEnum {
        #[serde(flatten)]
        kind: Kind,
    }

    let dict = to_dictionary(&Flattened {
        inner: Inner { fd: dev_null() },
    })
    .unwrap();
    assert!(from_dictionary::<Flattened>(&dict).is_err());

    assert_eq!(
        write_err(FlattenedEnum {
            kind: Kind::Open { fd: dev_null() },
        }),
        "v: an `Fd` serializes only through `xpc::message::serde::to_dictionary`, outside fields \
         that serde buffers"
    );
}

#[test]
fn string_like_keys_round_trip() {
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
    struct Name(std::string::String);

    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
    enum Color {
        Red,
    }

    let options = BTreeMap::from([(Some("name".to_owned()), 1)]);
    let dict = to_dictionary(&options).unwrap();
    assert_eq!(dict.get_int64(c"name"), Some(1));
    assert_eq!(
        from_dictionary::<BTreeMap<Option<std::string::String>, i32>>(&dict).unwrap(),
        options
    );

    let colors = BTreeMap::from([(Color::Red, 3)]);
    let dict = to_dictionary(&colors).unwrap();
    assert_eq!(dict.get_int64(c"Red"), Some(3));
    assert_eq!(
        from_dictionary::<BTreeMap<Color, i32>>(&dict).unwrap(),
        colors
    );

    let names = BTreeMap::from([(Name("name".into()), 2)]);
    let dict = to_dictionary(&names).unwrap();
    assert_eq!(dict.get_int64(c"name"), Some(2));
    assert_eq!(
        from_dictionary::<BTreeMap<Name, i32>>(&dict).unwrap(),
        names
    );
}

#[test]
fn a_key_written_twice_is_an_error() {
    #[derive(Serialize)]
    struct Message {
        id: i32,
        #[serde(flatten)]
        extra: BTreeMap<std::string::String, i32>,
    }

    let message = Message {
        id: 1,
        extra: BTreeMap::from([("id".to_owned(), 2)]),
    };
    assert_eq!(
        to_dictionary(&message).unwrap_err().to_string(),
        "the key `id` appears twice in one dictionary"
    );
}

#[test]
fn a_flattening_struct_writes_its_none_fields_as_null() {
    #[derive(Serialize)]
    struct Inner {
        b: Option<i32>,
    }

    #[derive(Serialize)]
    struct Outer {
        a: Option<i32>,
        #[serde(flatten)]
        inner: Inner,
    }

    let dict = to_dictionary(&Outer {
        a: None,
        inner: Inner { b: None },
    })
    .unwrap();
    assert!(matches!(dict.get(c"a"), Some(ValueRef::Null(_))));
    assert!(matches!(dict.get(c"b"), Some(ValueRef::Null(_))));
}

#[test]
fn buffered_fields_cant_read_128_bit_integers() {
    #[derive(Debug, Serialize, Deserialize)]
    struct Counts {
        wide: u128,
    }

    #[derive(Debug, Serialize, Deserialize)]
    struct Message {
        #[serde(flatten)]
        counts: Counts,
    }

    let dict = to_dictionary(&Message {
        counts: Counts { wide: 7 },
    })
    .unwrap();
    assert_eq!(dict.get_uint64(c"wide"), Some(7));
    assert_eq!(
        from_dictionary::<Message>(&dict).unwrap_err().to_string(),
        "u128 is not supported"
    );
    assert_eq!(read::<u128>(Uint64::new(7)).unwrap(), 7);
}

#[test]
fn a_thread_local_destructor_can_serialize_xpc_types() {
    struct Late(std::sync::mpsc::Sender<Result<i64, std::string::String>>);

    impl Drop for Late {
        fn drop(&mut self) {
            let result = to_dictionary(&V {
                v: Date::from_unix_nanos(7),
            })
            .map(|dict| dict.get_date(c"v").unwrap_or(0))
            .map_err(|e| e.to_string());
            let _ = self.0.send(result);
        }
    }

    thread_local! {
        static LATE: std::cell::RefCell<Option<Late>> = const { std::cell::RefCell::new(None) };
    }

    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        LATE.with(|late| *late.borrow_mut() = Some(Late(tx)));
        to_dictionary(&V {
            v: Date::from_unix_nanos(1),
        })
        .unwrap();
    });
    assert!(handle.join().is_ok());
    assert_eq!(rx.recv().unwrap(), Ok(7));
}

#[test]
fn byte_fields_read_data_and_strings() {
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Borrowed<'a> {
        #[serde(with = "serde_bytes")]
        v: &'a [u8],
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Owned {
        #[serde(with = "serde_bytes")]
        v: Vec<u8>,
    }

    let dict = to_dictionary(&Borrowed { v: b"raw" }).unwrap();
    assert_eq!(dict.get_data(c"v"), Some(&b"raw"[..]));
    assert_eq!(
        from_dictionary::<Borrowed<'_>>(&dict).unwrap(),
        Borrowed { v: b"raw" }
    );
    assert_eq!(
        from_dictionary::<Owned>(&dict).unwrap(),
        Owned { v: b"raw".to_vec() }
    );

    let string = Dictionary::builder().insert_string(c"v", c"raw").build();
    assert_eq!(
        from_dictionary::<Borrowed<'_>>(&string).unwrap(),
        Borrowed { v: b"raw" }
    );
    assert_eq!(
        from_dictionary::<Owned>(&string).unwrap(),
        Owned { v: b"raw".to_vec() }
    );
    assert_eq!(
        read::<std::ffi::CString>(crate::message::String::new(c"raw")).unwrap(),
        c"raw"
    );
    let written = to_dictionary(&V {
        v: std::ffi::CString::from(c"raw"),
    })
    .unwrap();
    assert_eq!(written.get_data(c"v"), Some(&b"raw"[..]));
}

#[test]
fn an_untagged_variant_serializes_only_when_its_content_is_a_dictionary() {
    #[derive(Serialize)]
    #[serde(untagged)]
    enum Count {
        Wide(u64),
        Named { n: u64 },
    }

    assert!(to_dictionary(&Count::Wide(7)).is_err());
    let dict = to_dictionary(&Count::Named { n: 7 }).unwrap();
    assert_eq!(dict.get_uint64(c"n"), Some(7));
}

#[test]
fn only_this_serializer_claims_an_xpc_object() {
    use ::serde::Serializer;

    use super::{Carrier, Marked};

    // Serializes the `Carrier` to JSON first, as a teeing wrapper would, then to the real
    // serializer
    struct Tee<'a>(&'a Fd);

    impl Serialize for Tee<'_> {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let json = serde_json::to_string(&Carrier(ValueRef::Fd(self.0))).unwrap_err();
            assert_eq!(
                json.to_string(),
                "another serializer met an XPC object meant for \
                 `xpc::message::serde::to_dictionary`"
            );
            Carrier(ValueRef::Fd(self.0)).serialize(serializer)
        }
    }

    struct Wrapped(Retained<Fd>);

    impl Serialize for Wrapped {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_newtype_struct(<Fd as Marked>::MARKER, &Tee(&self.0))
        }
    }

    #[derive(Serialize)]
    #[serde(rename = "$xpc::private::Carrier")]
    struct Impostor;

    let dict = to_dictionary(&V {
        v: Wrapped(dev_null()),
    })
    .unwrap();
    assert!(matches!(dict.get(c"v"), Some(ValueRef::Fd(_))));
    assert_eq!(
        to_dictionary(&V { v: Impostor }).unwrap_err().to_string(),
        "v: only this crate's XPC types can use a `$xpc::private` name"
    );
}

#[test]
fn conversions_match_serde_json() {
    #[derive(Debug, PartialEq, Deserialize)]
    struct Size {
        w: u32,
        h: u32,
    }

    #[derive(Debug, PartialEq, Deserialize)]
    enum Shape {
        Rect { w: u32, h: u32 },
    }

    #[derive(Debug, PartialEq, Deserialize)]
    struct Owned {
        #[serde(with = "serde_bytes")]
        v: Vec<u8>,
    }

    fn json<T: DeserializeOwned>(text: &str) -> T {
        serde_json::from_str(text).unwrap()
    }

    assert_eq!(
        read::<f64>(Int64::new((1 << 53) + 1)).unwrap(),
        json::<f64>("9007199254740993")
    );
    assert_eq!(
        read::<f64>(Uint64::new(u64::MAX)).unwrap(),
        json::<f64>(&u64::MAX.to_string())
    );
    assert_eq!(
        read::<f32>(Uint64::new((1 << 24) + 1)).unwrap(),
        json::<f32>("16777217")
    );
    assert_eq!(
        read::<f32>(Double::new(f64::MAX)).unwrap(),
        json::<f32>(&format!("{:e}", f64::MAX))
    );

    let array = Array::builder().push_uint64(3).push_uint64(4).build();
    assert_eq!(read::<Size>(&array).unwrap(), json::<Size>("[3, 4]"));
    let variant = Dictionary::builder().insert(c"Rect", &array).build();
    assert_eq!(
        read::<Shape>(variant).unwrap(),
        json::<Shape>(r#"{"Rect": [3, 4]}"#)
    );

    assert_eq!(
        read::<std::string::String>(Data::new(b"resize")).unwrap(),
        "resize"
    );
    let numbers = single(Array::builder().push_uint64(1).build());
    assert_eq!(
        from_dictionary::<Owned>(&numbers).unwrap(),
        json::<Owned>(r#"{"v": [1]}"#)
    );
}

#[test]
fn untyped_values_pass_through_this_modules_functions() {
    #[derive(Serialize, Deserialize)]
    struct Message {
        extra: Value,
    }

    let dict = Dictionary::builder()
        .insert(c"fd", dev_null())
        .insert_uint64(c"small", 5)
        .build();
    let value = from_dictionary::<Value>(&dict).unwrap();
    let Value::Dictionary(read) = &value else {
        panic!("expected a dictionary, found {value:?}");
    };
    assert!(std::ptr::eq(read.as_object(), dict.as_object()));
    let written = to_dictionary(&value).unwrap();
    assert!(std::ptr::eq(written.as_object(), dict.as_object()));

    let message = to_dictionary(&Message {
        extra: Uint64::new(5).into(),
    })
    .unwrap();
    assert!(matches!(message.get(c"extra"), Some(ValueRef::Uint64(_))));
    let read = from_dictionary::<Message>(&message).unwrap();
    assert!(matches!(read.extra, Value::Uint64(_)));
}

#[test]
fn untyped_values_serialize_to_their_serde_forms() {
    use serde_json::json;

    let list = Array::builder().push_int64(-1).push(Null::new()).build();
    let dict = Dictionary::builder()
        .insert_bool(c"bool", true)
        .insert_int64(c"int", -2)
        .insert_uint64(c"uint", u64::MAX)
        .insert_double(c"double", 1.5)
        .insert_string(c"string", c"text")
        .insert_data(c"data", &[1, 2])
        .insert(c"null", Null::new())
        .insert(c"list", &list)
        .insert(c"uuid", Uuid::new(UUID))
        .insert(c"date", Date::from_unix_nanos(9))
        .build();
    assert_eq!(
        serde_json::to_value(&dict).unwrap(),
        json!({
            "bool": true,
            "int": -2,
            "uint": u64::MAX,
            "double": 1.5,
            "string": "text",
            "data": [1, 2],
            "null": null,
            "list": [-1, null],
            "uuid": UUID_TEXT,
            "date": 9,
        })
    );
    assert_eq!(serde_json::to_value(&list).unwrap(), json!([-1, null]));
    assert_eq!(
        serde_json::to_value(Value::from(Int64::new(3))).unwrap(),
        json!(3)
    );

    let err = |value: Value| serde_json::to_value(value).unwrap_err().to_string();
    assert_eq!(
        err(dev_null().into()),
        "an `Fd` serializes only through `xpc::message::serde::to_dictionary`, outside fields that \
         serde buffers"
    );
    assert_eq!(
        err(endpoint().into()),
        "an `Endpoint` serializes only through `xpc::message::serde::to_dictionary`, outside \
         fields that serde buffers"
    );
    assert_eq!(err(unwrapped().into()), "an XPC error has no serde form");
    assert!(err(String::new(c"\xff").into()).starts_with("a string isn't UTF-8"));
    let key = Dictionary::builder().insert_bool(c"\xff", true).build();
    assert!(err(key.into()).starts_with("a string isn't UTF-8"));
}

#[test]
fn untyped_values_read_from_other_formats() {
    let value: Value = serde_json::from_str(
        r#"{
            "small": 5,
            "edge": 9223372036854775807,
            "over": 9223372036854775808,
            "big": 18446744073709551615,
            "negative": -5,
            "float": 0.5,
            "text": "x",
            "flag": true,
            "none": null,
            "list": [1, "two"],
            "map": { "k": 1 }
        }"#,
    )
    .unwrap();
    let Value::Dictionary(dict) = value else {
        panic!("expected a dictionary, found {value:?}");
    };
    assert_eq!(dict.get_int64(c"small"), Some(5));
    assert_eq!(dict.get_int64(c"edge"), Some(i64::MAX));
    assert_eq!(dict.get_uint64(c"over"), Some(1 << 63));
    assert_eq!(dict.get_uint64(c"big"), Some(u64::MAX));
    assert_eq!(dict.get_int64(c"negative"), Some(-5));
    assert_eq!(dict.get_double(c"float"), Some(0.5));
    assert_eq!(dict.get_string(c"text"), Some(c"x"));
    assert_eq!(dict.get_bool(c"flag"), Some(true));
    assert!(matches!(dict.get(c"none"), Some(ValueRef::Null(_))));
    let list = dict.get_array(c"list").unwrap();
    assert_eq!(list.get_int64(0), Some(1));
    assert_eq!(list.get_string(1), Some(c"two"));
    assert_eq!(
        dict.get_dictionary(c"map").unwrap().get_int64(c"k"),
        Some(1)
    );

    let err = |json: &str| serde_json::from_str::<Value>(json).unwrap_err().to_string();
    assert!(err(r#""a\u0000""#).starts_with("a string can't contain a nul"));
    assert!(err(r#"["a\u0000"]"#).starts_with("a string can't contain a nul"));
    assert!(err(r#"{"a\u0000": 1}"#).starts_with("a key can't contain a nul"));
    assert!(err(r#"{"a": "\u0000"}"#).starts_with("a string can't contain a nul"));

    let bytes = value::BytesDeserializer::<value::Error>::new(b"ab");
    assert!(matches!(Value::deserialize(bytes).unwrap(), Value::Data(d) if d.as_slice() == b"ab"));
    assert!(matches!(
        ValueVisitor.visit_none::<Error>().unwrap(),
        Value::Null(_)
    ));
    let some = ValueVisitor
        .visit_some(&mut serde_json::Deserializer::from_str("2"))
        .unwrap();
    assert!(matches!(some, Value::Int64(_)));
    assert_eq!(
        ValueVisitor.visit_i128::<Error>(1).unwrap_err().to_string(),
        "invalid type: integer `1` as i128, expected an XPC value"
    );
}

#[test]
fn values_read_their_serde_forms_without_an_offer() {
    let text = String::new(&CString::new(UUID_TEXT).unwrap());
    let uuid = ObjectVisitor::<Uuid>(PhantomData)
        .visit_newtype_struct(ValueDeserializer {
            value: ValueRef::String(&text),
        })
        .unwrap();
    assert_eq!(uuid.as_bytes(), &UUID);

    let nanos = Int64::new(3);
    let date = ObjectVisitor::<Date>(PhantomData)
        .visit_newtype_struct(ValueDeserializer {
            value: ValueRef::Int64(&nanos),
        })
        .unwrap();
    assert_eq!(date.unix_nanos(), 3);

    let fd = ObjectVisitor::<Fd>(PhantomData)
        .visit_newtype_struct(ValueDeserializer {
            value: ValueRef::Int64(&nanos),
        })
        .unwrap_err();
    assert_eq!(
        fd.to_string(),
        "only `xpc::message::serde::from_dictionary` can deserialize a `Retained<Fd>`"
    );
    let endpoint = ObjectVisitor::<Endpoint>(PhantomData)
        .visit_newtype_struct(ValueDeserializer {
            value: ValueRef::Int64(&nanos),
        })
        .unwrap_err();
    assert_eq!(
        endpoint.to_string(),
        "only `xpc::message::serde::from_dictionary` can deserialize a `Retained<Endpoint>`"
    );

    let value = ValueVisitor
        .visit_newtype_struct(ValueDeserializer {
            value: ValueRef::Int64(&nanos),
        })
        .unwrap();
    assert!(matches!(value, Value::Int64(_)));
}

#[test]
fn uuids_convert_to_and_from_text_and_bytes() {
    assert_eq!(Uuid::new(UUID).to_string(), UUID_TEXT);

    let uuid = |text: &str| {
        let text = String::new(&CString::new(text).unwrap());
        deserialize_uuid(
            ValueDeserializer {
                value: ValueRef::String(&text),
            },
            true,
        )
        .map(|uuid| *uuid.as_bytes())
    };
    assert_eq!(uuid(UUID_TEXT).unwrap(), UUID);
    assert_eq!(uuid(&UUID_TEXT.to_uppercase()).unwrap(), UUID);
    assert_eq!(
        uuid("00000000-0000-0000-0000-000000000000").unwrap(),
        [0; 16]
    );
    for bad in [
        "6f1c0a52-9b3e-4d1f-8a7c-2e5b9d0c4f6",
        "6f1c0a52x9b3e-4d1f-8a7c-2e5b9d0c4f61",
        "6f1c0a52-9b3e-4d1f-8a7c-2e5b9d0c4f6g",
        "6f1c0a52-9b3e-4d1f-8a7c-2e5b9d0c4f-1",
        "gf1c0a52-9b3e-4d1f-8a7c-2e5b9d0c4f61",
        "6f1c0a52-9b3e-4d1f-8a7c-2e5b9d0c-f-1",
    ] {
        assert_eq!(
            uuid(bad).unwrap_err().to_string(),
            format!("invalid value: string \"{bad}\", expected a hyphenated UUID or 16 bytes")
        );
    }

    let bytes = |data: &[u8]| {
        let data = Data::new(data);
        deserialize_uuid(
            ValueDeserializer {
                value: ValueRef::Data(&data),
            },
            false,
        )
        .map(|uuid| *uuid.as_bytes())
    };
    assert_eq!(bytes(&UUID).unwrap(), UUID);
    assert_eq!(
        bytes(&UUID[..15]).unwrap_err().to_string(),
        "invalid length 15, expected a hyphenated UUID or 16 bytes"
    );

    let compact = serialize_uuid(&Uuid::new(UUID), ValueSerializer, false)
        .unwrap()
        .unwrap();
    assert!(matches!(ValueRef::from(&*compact), ValueRef::Data(d) if d.as_slice() == UUID));
    let readable = serialize_uuid(&Uuid::new(UUID), ValueSerializer, true)
        .unwrap()
        .unwrap();
    assert!(
        matches!(ValueRef::from(&*readable), ValueRef::String(s) if s.as_bytes() == UUID_TEXT.as_bytes())
    );
}

#[test]
fn buffered_uuids_and_dates_travel_in_their_serde_forms() {
    #[derive(Serialize, Deserialize)]
    struct Stamp {
        id: Retained<Uuid>,
        at: Retained<Date>,
    }

    #[derive(Serialize, Deserialize)]
    struct Flattened {
        #[serde(flatten)]
        stamp: Stamp,
    }

    #[derive(Serialize)]
    enum Event {
        Stamped {
            id: Retained<Uuid>,
            at: Retained<Date>,
        },
    }

    #[derive(Serialize)]
    struct FlattenedEnum {
        #[serde(flatten)]
        event: Event,
    }

    let dict = to_dictionary(&Flattened {
        stamp: Stamp {
            id: Uuid::new(UUID),
            at: Date::from_unix_nanos(9),
        },
    })
    .unwrap();
    assert!(matches!(dict.get(c"id"), Some(ValueRef::Uuid(_))));
    let read = from_dictionary::<Flattened>(&dict).unwrap();
    assert_eq!(read.stamp.id.as_bytes(), &UUID);
    assert_eq!(read.stamp.at.unix_nanos(), 9);

    let dict = to_dictionary(&FlattenedEnum {
        event: Event::Stamped {
            id: Uuid::new(UUID),
            at: Date::from_unix_nanos(9),
        },
    })
    .unwrap();
    let stamped = dict.get_dictionary(c"Stamped").unwrap();
    assert_eq!(
        stamped.get_string(c"id"),
        Some(c"6f1c0a52-9b3e-4d1f-8a7c-2e5b9d0c4f61")
    );
    assert_eq!(stamped.get_int64(c"at"), Some(9));

    // A direct field reads the serde form too, as a buffered one does
    let read = from_dictionary::<Stamp>(stamped).unwrap();
    assert_eq!(read.id.as_bytes(), &UUID);
    assert_eq!(read.at.unix_nanos(), 9);
    assert_eq!(
        read_err::<Retained<Uuid>>(Int64::new(1)),
        "v: expected an XPC `Uuid`, found int64"
    );
}

#[test]
fn flattened_untyped_values_keep_their_childrens_types() {
    #[derive(Serialize, Deserialize)]
    struct Request {
        op: std::string::String,
        #[serde(flatten)]
        extra: Value,
    }

    let extra = Dictionary::builder()
        .insert(c"id", Uuid::new(UUID))
        .insert(c"at", Date::from_unix_nanos(9))
        .insert(c"fd", dev_null())
        .insert(c"list", Array::builder().push(Uuid::new(UUID)).build())
        .build();
    let dict = to_dictionary(&Request {
        op: "open".into(),
        extra: extra.into(),
    })
    .unwrap();
    assert!(matches!(dict.get(c"id"), Some(ValueRef::Uuid(_))));
    assert!(matches!(dict.get(c"at"), Some(ValueRef::Date(_))));
    assert!(matches!(dict.get(c"fd"), Some(ValueRef::Fd(_))));
    let list = dict.get_array(c"list").unwrap();
    assert!(matches!(list.get(0), Some(ValueRef::Uuid(_))));

    // Serde buffers a flattened field on the way in, where it can't hold an fd
    let plain = Dictionary::builder()
        .insert_string(c"op", c"open")
        .insert(c"id", Uuid::new(UUID))
        .build();
    let read = from_dictionary::<Request>(&plain).unwrap();
    let Value::Dictionary(extra) = read.extra else {
        panic!("expected a dictionary");
    };
    assert_eq!(
        extra.get_string(c"id"),
        Some(c"6f1c0a52-9b3e-4d1f-8a7c-2e5b9d0c4f61")
    );
}
