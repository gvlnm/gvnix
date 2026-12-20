//! Round trips per format (C4.4): encode rows of a schema with every type, decode, fit back
//! into the schema, compare.

use super::*;
use gvnix_core::{FieldCost, FieldDef, SchemaId};
use std::io::Cursor;

fn schema() -> Schema {
    let f = |n: &str, t| FieldDef::new(n, t, FieldCost::Free, "test");
    Schema::new(
        SchemaId::new("test.all", "1"),
        vec![
            f("b", LogicalType::Bool),
            f("i", LogicalType::I64),
            f("u", LogicalType::U64),
            f("x", LogicalType::F64),
            f("s", LogicalType::Str),
            f("raw", LogicalType::StrOrBytes),
            f("t", LogicalType::Time),
            f("d", LogicalType::Dur),
            f("l", LogicalType::List),
            f("gone", LogicalType::Str),
        ],
    )
}

fn rows() -> Vec<Vec<Value>> {
    vec![
        vec![
            Value::Bool(true),
            Value::I64(-5),
            Value::U64(u64::MAX),
            Value::F64(0.5),
            Value::Str("a,b \"q\"\tc\nd\\e é".into()),
            Value::Bytes(b"\xff\xfe raw".to_vec().into()),
            Value::Time(-1_500_000_000),
            Value::Dur(42),
            Value::List(vec![Value::I64(1), Value::Str("two".into())]),
            Value::Absent,
        ],
        vec![
            Value::Bool(false),
            Value::I64(i64::MIN),
            Value::U64(0),
            Value::F64(-1e20),
            Value::Str("".into()),
            Value::Str("plain".into()),
            Value::Time(1_767_225_600_123_456_789),
            Value::Dur(-1),
            Value::List(vec![]),
            Value::Absent,
        ],
        vec![Value::Null; 10],
    ]
}

fn round_trip(fmt: &str, sch: &Schema) -> Vec<Vec<Value>> {
    let mut enc = encoder(fmt, sch).unwrap().unwrap();
    let mut buf = Vec::new();
    enc.header(&mut buf);
    for r in rows() {
        enc.row(sch, &r, &mut buf);
    }
    let mut dec = decoder(fmt).unwrap();
    let mut cur = Cursor::new(buf);
    let mut out = Vec::new();
    while let Some(rec) = dec.next(&mut cur).unwrap() {
        out.push(fit(sch, rec).unwrap());
    }
    out
}

#[test]
fn jsonl_ljsonl_msgpack_and_cbor_round_trip_every_type() {
    let sch = schema();
    for fmt in ["jsonl", "ljsonl", "msgpack", "cbor"] {
        let back = round_trip(fmt, &sch);
        // Absent stays absent, Null stays Null, invalid UTF-8 goes through `{"$bytes": …}`
        // (JSON) or `bin` (msgpack) and back, the empty list stays a list.
        assert_eq!(back, rows(), "{fmt}");
    }
}

#[test]
fn csv_and_tsv_round_trip_scalars_with_empty_as_null() {
    let mut sch = schema();
    // nested values are JSON text in CSV: leave the list out of this round trip
    sch.present[8] = false;
    for fmt in ["csv", "tsv"] {
        let back = round_trip(fmt, &sch);
        let mut want = rows();
        for r in &mut want {
            r[8] = Value::Absent;
            // `gone` is present but never set: an empty cell, which reads back as NULL
            r[9] = Value::Null;
        }
        // an empty string is an empty cell: it comes back as NULL
        want[1][4] = Value::Null;
        assert_eq!(back, want, "{fmt}");
    }
}

#[test]
fn jsonl_text_is_what_the_goldens_expect() {
    let sch = schema();
    let mut enc = encoder("jsonl", &sch).unwrap().unwrap();
    let mut out = Vec::new();
    let mut r = vec![Value::Absent; 10];
    r[1] = Value::I64(3);
    r[4] = Value::Str("a".into());
    r[3] = Value::F64(f64::NAN);
    enc.row(&sch, &r, &mut out);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "{\"i\":3,\"x\":null,\"s\":\"a\"}\n"
    );
}

#[test]
fn ljsonl_l_counts_the_whole_line() {
    let sch = schema();
    let mut enc = encoder("ljsonl", &sch).unwrap().unwrap();
    for n in [0usize, 1, 80, 9000] {
        let mut r = vec![Value::Absent; 10];
        r[4] = Value::Str("x".repeat(n).into());
        let mut out = Vec::new();
        enc.row(&sch, &r, &mut out);
        let text = String::from_utf8(out.clone()).unwrap();
        let l: usize = text[5..text.find([',', '}']).unwrap()].parse().unwrap();
        assert_eq!(l, out.len(), "{text}");
    }
    let mut empty = Vec::new();
    enc.row(&sch, &vec![Value::Absent; 10], &mut empty);
    assert_eq!(empty, b"{\"l\":8}\n");
}

#[test]
fn csv_header_and_quoting() {
    let sch = schema();
    let mut enc = encoder("csv", &sch).unwrap().unwrap();
    let mut out = Vec::new();
    enc.header(&mut out);
    let mut r = vec![Value::Absent; 10];
    r[4] = Value::Str("a,\"b\"".into());
    r[1] = Value::I64(7);
    enc.row(&sch, &r, &mut out);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "b,i,u,x,s,raw,t,d,l,gone\n,7,,,\"a,\"\"b\"\"\",,,,,\n"
    );
}

#[test]
fn rows_of_another_schema_are_skipped() {
    let sch = schema();
    let other = Schema::new(SchemaId::new("test.side", "1"), vec![]);
    for fmt in ["jsonl", "ljsonl", "csv", "tsv", "msgpack", "cbor", "bson"] {
        let mut enc = encoder(fmt, &sch).unwrap().unwrap();
        let mut out = Vec::new();
        enc.row(&other, &[], &mut out);
        assert!(out.is_empty(), "{fmt}");
    }
}

#[test]
fn decode_errors_say_where() {
    let sch = schema();
    let mut d = decoder("jsonl").unwrap();
    let e = d.next(&mut Cursor::new(b"{\"i\":1}\n{bad\n".to_vec()));
    assert!(e.is_ok());
    let e = d.next(&mut Cursor::new(b"{bad\n".to_vec())).unwrap_err();
    assert!(e.0.starts_with("line 2:"), "{e}");
    let e = fit(&sch, vec![("nope".into(), Value::I64(1))]).unwrap_err();
    assert_eq!(e.0, "unknown field 'nope'");
    let e = fit(&sch, vec![("i".into(), Value::Str("x".into()))]).unwrap_err();
    assert_eq!(e.0, "field 'i': a string does not fit I64");
    let mut l = decoder("ljsonl").unwrap();
    let e = l
        .next(&mut Cursor::new(b"{\"l\":99}\n".to_vec()))
        .unwrap_err();
    assert_eq!(e.0, "line 1: \"l\" is 99, the line is 9 bytes");
    assert!(encoder("yaml", &sch).is_err());
    assert!(encoder("text", &sch).unwrap().is_none());
}

#[test]
fn bson_round_trips_with_millisecond_times() {
    let sch = schema();
    let back = round_trip("bson", &sch);
    let mut want = rows();
    // BSON datetimes are milliseconds
    want[1][6] = Value::Time(1_767_225_600_123_000_000);
    assert_eq!(back, want);
}

fn decode_all(fmt: &str, data: &[u8]) -> Result<Vec<Record>, DecodeError> {
    let mut d = decoder(fmt).unwrap();
    let mut cur = Cursor::new(data.to_vec());
    let mut out = Vec::new();
    while let Some(r) = d.next(&mut cur)? {
        out.push(r);
    }
    Ok(out)
}

#[test]
fn cbor_reads_the_rfc_examples() {
    let s = |x: &str| Value::Str(x.into());
    // {"a": 1, "b": [2, 3]} (RFC 8949 appendix A)
    let r = decode_all(
        "cbor",
        &[0xa2, 0x61, 0x61, 0x01, 0x61, 0x62, 0x82, 0x02, 0x03],
    )
    .unwrap();
    assert_eq!(
        r,
        vec![vec![
            ("a".into(), Value::I64(1)),
            ("b".into(), Value::List(vec![Value::I64(2), Value::I64(3)]))
        ]]
    );
    // indefinite map and text, half floats, -1000, tag 1, null/undefined, the self-describe tag
    let data = [
        0xd9, 0xd9, 0xf7, // tag 55799
        0xbf, // {_
        0x61, b'h', 0xf9, 0x7b, 0xff, // "h": 65504.0
        0x61, b'n', 0x39, 0x03, 0xe7, // "n": -1000
        0x61, b't', 0xc1, 0x1a, 0x51, 0x4b, 0x67, 0xb0, // "t": 1(1363896240)
        0x61, b's', 0x7f, 0x62, b's', b't', 0x61, b'r', 0xff, // "s": (_ "st", "r")
        0x61, b'u', 0xf7, // "u": undefined
        0x01, 0xf6, // 1: null (an integer key)
        0xff,
    ];
    let r = decode_all("cbor", &data).unwrap();
    assert_eq!(
        r[0],
        vec![
            ("h".into(), Value::F64(65504.0)),
            ("n".into(), Value::I64(-1000)),
            ("t".into(), Value::Time(1_363_896_240_000_000_000)),
            ("s".into(), s("str")),
            ("u".into(), Value::Null),
            ("1".into(), Value::Null),
        ]
    );
    // a nested map is its JSON text
    let r = decode_all("cbor", &[0xa1, 0x61, b'm', 0xa1, 0x61, b'k', 0xf5]).unwrap();
    assert_eq!(r[0][0].1, s("{\"k\":true}"));
}

#[test]
fn bson_reads_the_spec_example_and_types() {
    // {"hello": "world"} (bsonspec.org)
    let doc = b"\x16\x00\x00\x00\x02hello\x00\x06\x00\x00\x00world\x00\x00";
    let r = decode_all("bson", doc).unwrap();
    assert_eq!(
        r,
        vec![vec![("hello".to_string(), Value::Str("world".into()))]]
    );
    // two documents back to back; ObjectId, datetime, int32, regex, null, array
    let mut d2 = Vec::new();
    let mut body = Vec::new();
    body.push(0x07);
    body.extend_from_slice(b"_id\x00");
    body.extend_from_slice(&[
        0x50, 0x7f, 0x1f, 0x77, 0xbc, 0xf8, 0x6c, 0xd7, 0x99, 0x43, 0x90, 0x11,
    ]);
    body.push(0x09);
    body.extend_from_slice(b"ts\x00");
    body.extend_from_slice(&1_700_000_000_123i64.to_le_bytes());
    body.push(0x10);
    body.extend_from_slice(b"n\x00");
    body.extend_from_slice(&(-7i32).to_le_bytes());
    body.push(0x0b);
    body.extend_from_slice(b"re\x00^a.*\x00i\x00");
    body.push(0x0a);
    body.extend_from_slice(b"z\x00");
    body.push(0x00);
    d2.extend_from_slice(&((body.len() + 4) as i32).to_le_bytes());
    d2.extend_from_slice(&body);
    let mut both = doc.to_vec();
    both.extend_from_slice(&d2);
    let r = decode_all("bson", &both).unwrap();
    assert_eq!(r.len(), 2);
    assert_eq!(
        r[1],
        vec![
            ("_id".into(), Value::Str("507f1f77bcf86cd799439011".into())),
            ("ts".into(), Value::Time(1_700_000_000_123_000_000)),
            ("n".into(), Value::I64(-7)),
            ("re".into(), Value::Str("/^a.*/i".into())),
            ("z".into(), Value::Null),
        ]
    );
}

/// Hostile input: a huge declared length, deep nesting, garbage. An error, never a crash,
/// a hang, or an allocation the input did not pay for.
#[test]
fn binary_decoders_survive_hostile_input() {
    let cases: &[(&str, Vec<u8>, &str)] = &[
        // a map whose value claims a 4 GiB string
        (
            "msgpack",
            vec![0x81, 0xa1, b'a', 0xdb, 0xff, 0xff, 0xff, 0xff, b'x'],
            "truncated",
        ),
        (
            "cbor",
            vec![0xa1, 0x61, b'a', 0x7a, 0xff, 0xff, 0xff, 0xff, b'x'],
            "truncated",
        ),
        (
            "cbor",
            vec![
                0xa1, 0x61, b'a', 0x5b, 0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
            ],
            "truncated",
        ),
        // a list that claims 2^63 elements
        (
            "cbor",
            vec![
                0xa1, 0x61, b'a', 0x9b, 0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
            ],
            "truncated",
        ),
        (
            "msgpack",
            vec![0x81, 0xa1, b'a', 0xdd, 0xff, 0xff, 0xff, 0xff],
            "truncated",
        ),
        (
            "bson",
            vec![0xff, 0xff, 0xff, 0x7f, 0x00],
            "larger than 64 MiB",
        ),
        (
            "bson",
            vec![
                0x10, 0x00, 0x00, 0x00, 0x02, b'a', 0x00, 0xff, 0xff, 0xff, 0x7f, b'x', 0, 0, 0, 0,
            ],
            "malformed",
        ),
        ("bson", vec![0x03, 0x00, 0x00, 0x00], "malformed"),
        ("cbor", vec![0x82, 0x01], "a record is a map"),
        ("cbor", vec![0xa1, 0x61, b'a', 0x1c], "reserved"),
        (
            "cbor",
            vec![0xa1, 0x61, b'a', 0x62, 0xff, 0xfe],
            "not UTF-8",
        ),
    ];
    for (fmt, data, want) in cases {
        let e = decode_all(fmt, data).unwrap_err();
        assert!(e.0.contains(want), "{fmt} {data:02x?}: {e}");
    }
    // nesting a million deep
    let mut deep = vec![0x81, 0xa1, b'a'];
    deep.extend(std::iter::repeat_n(0x91, 1_000_000));
    assert!(
        decode_all("msgpack", &deep)
            .unwrap_err()
            .0
            .contains("nested")
    );
    let mut deep = vec![0xa1, 0x61, b'a'];
    deep.extend(std::iter::repeat_n(0x81, 1_000_000));
    assert!(decode_all("cbor", &deep).unwrap_err().0.contains("nested"));
    let mut deep = vec![0xa1, 0x61, b'a'];
    deep.extend(std::iter::repeat_n(0xc1, 1_000_000)); // tags
    assert!(decode_all("cbor", &deep).unwrap_err().0.contains("nested"));
    // arbitrary bytes never panic
    let mut x: u64 = 0x2545_f491_4f6c_dd1d;
    for _ in 0..3000 {
        let n = (x % 64) as usize;
        let mut data = Vec::with_capacity(n);
        for _ in 0..n {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            data.push(x as u8);
        }
        for fmt in ["msgpack", "cbor", "bson"] {
            let _ = decode_all(fmt, &data);
        }
    }
}

/// api-0.57 (id's review): a map inside a row has the row's own field ids as keys, and the
/// text formats name them, `{"gid":4,"group":"adm"}`. A key with no field stays a number.
#[test]
fn a_nested_map_is_keyed_by_field_names() {
    let f = |n: &str, t| FieldDef::new(n, t, FieldCost::Free, "test");
    let sch = Schema::producer(
        SchemaId::new("test.nested", "1"),
        vec![
            f("gid", LogicalType::U64),
            f("group", LogicalType::Str),
            f("groups", LogicalType::List),
        ],
    );
    let mut sch = sch;
    sch.present = vec![false, false, true];
    let row = vec![
        Value::Absent,
        Value::Absent,
        Value::List(vec![
            Value::Map(vec![(0, Value::U64(4)), (1, Value::Str("adm".into()))]),
            Value::Map(vec![(7, Value::U64(9))]),
        ]),
    ];
    let enc = |fmt: &str| {
        let mut e = encoder(fmt, &sch).unwrap().unwrap();
        let mut b = Vec::new();
        e.header(&mut b);
        e.row(&sch, &row, &mut b);
        String::from_utf8(b).unwrap()
    };
    assert_eq!(
        enc("jsonl"),
        "{\"groups\":[{\"gid\":4,\"group\":\"adm\"},{\"7\":9}]}\n"
    );
    assert_eq!(
        enc("csv"),
        "groups\n\"[{\"\"gid\"\":4,\"\"group\"\":\"\"adm\"\"},{\"\"7\"\":9}]\"\n"
    );
    // A projection renumbers the fields and copies `groups`' definition: the keys still name
    // the producer's fields, not the projection's (`SELECT groups, gid, "group"` once wrote
    // `{"group":4,"3":"adm"}`).
    let mut proj = Schema::new(
        SchemaId::new("gvnix.query", "1"),
        vec![
            sch.fields[2].clone(),
            sch.fields[0].clone(),
            sch.fields[1].clone(),
        ],
    );
    proj.present = vec![true, false, false];
    let prow = vec![row[2].clone(), Value::Absent, Value::Absent];
    let mut e = encoder("jsonl", &proj).unwrap().unwrap();
    let mut b = Vec::new();
    e.row(&proj, &prow, &mut b);
    assert_eq!(
        String::from_utf8(b).unwrap(),
        "{\"groups\":[{\"gid\":4,\"group\":\"adm\"},{\"7\":9}]}\n"
    );
    // A field that does not record its keys (a computed column, a hand-made schema) writes
    // numbers: a key is never given a name it may not have.
    let plain = Schema::new(sch.id.clone(), vec![f("groups", LogicalType::List)]);
    let mut e = encoder("jsonl", &plain).unwrap().unwrap();
    let mut b = Vec::new();
    e.row(&plain, &row[2..], &mut b);
    assert_eq!(
        String::from_utf8(b).unwrap(),
        "{\"groups\":[{\"0\":4,\"1\":\"adm\"},{\"7\":9}]}\n"
    );
}
