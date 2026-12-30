//! Expression tests (C3.3: 300+): each row is a condition or a value expression, parsed
//! as a fragment, bound against `schema()` and evaluated on `row()`.

use gvnix_core::{FieldCost, FieldDef, LogicalType as T, PlatformSet, Schema, SchemaId, Value};
use gvnix_sql::{Env, FunctionRegistry, Scope, bind, parse_condition, parse_fragment};
use std::sync::Arc;

const NOW: i64 = 1_767_225_600 * 1_000_000_000; // 2026-01-01T00:00:00Z
const DAY: i64 = 86_400 * 1_000_000_000;

fn schema() -> Schema {
    let f = |n: &str, t| FieldDef::new(n, t, FieldCost::Free, "test");
    Schema::new(
        SchemaId::new("test.t", "1"),
        vec![
            f("name", T::Path),
            f("size", T::U64),
            f("n", T::I64),
            f("x", T::F64),
            f("mtime", T::Time),
            f("age", T::Dur),
            f("flag", T::Bool),
            f("owner.name", T::Str),
            f("tags", T::List),
            f("raw", T::Bytes),
            f("nul", T::I64),
            f("gone", T::Str),
            f("json", T::Str),
            f("line", T::StrOrBytes),
            f("unix_only", T::U64).platforms(PlatformSet::UNIX),
        ],
    )
}

fn row() -> Vec<Value> {
    vec![
        Value::from("report.log"),
        Value::U64(3 << 20),
        Value::I64(-7),
        Value::F64(2.5),
        Value::Time(NOW - 3 * DAY),
        Value::Dur(2 * DAY),
        Value::Bool(true),
        Value::from("alice"),
        Value::List(vec![Value::from("a"), Value::from("b"), Value::I64(3)]),
        Value::Bytes(Arc::from(&b"\xffdata"[..])),
        Value::Null,
        Value::Absent,
        Value::from(r#"{"a":{"b":[1,2,{"c":"deep"}]},"k":"v","n":12}"#),
        Value::from("hello world"),
        Value::U64(1),
    ]
}

fn eval(src: &str) -> Result<Value, String> {
    let s = schema();
    let q = parse_fragment(&format!("SELECT {src}")).map_err(|e| e.to_string())?;
    let item = match q.select.as_ref().and_then(|v| v.first()) {
        Some(gvnix_sql::ast::SelectItem::Expr { expr, .. }) => expr.clone(),
        other => return Err(format!("not one expression: {other:?}")),
    };
    let scope = Scope {
        schema: &s,
        registry: FunctionRegistry::builtin(),
        platform: PlatformSet::LINUX,
    };
    let b = bind(&item, &scope).map_err(|e| e.to_string())?;
    Ok(b.expr.eval(&row(), &Env::new(NOW)))
}

fn cond(src: &str) -> Result<Option<bool>, String> {
    let s = schema();
    let e = parse_condition(src).map_err(|e| e.to_string())?;
    let scope = Scope {
        schema: &s,
        registry: FunctionRegistry::builtin(),
        platform: PlatformSet::LINUX,
    };
    let b = gvnix_sql::bind_predicate(&e, &scope).map_err(|e| e.to_string())?;
    Ok(match b.eval(&row(), &Env::new(NOW)) {
        Value::Bool(b) => Some(b),
        _ => None,
    })
}

/// `(condition, expected)`: `Some(true|false)`, or `None` for unknown.
const CONDITIONS: &[(&str, Option<bool>)] = &[
    // comparisons
    ("size > 1M", Some(true)),
    ("size > 3M", Some(false)),
    ("size >= 3M", Some(true)),
    ("size = 3145728", Some(true)),
    ("size <> 3M", Some(false)),
    ("size != 3M", Some(false)),
    ("size < 4MB", Some(true)),
    ("size < 3MB", Some(false)),
    ("size <= 3M", Some(true)),
    ("size > 3000K", Some(true)),
    ("size > 1.5M", Some(true)),
    ("size BETWEEN 1M AND 4M", Some(true)),
    ("size NOT BETWEEN 1M AND 4M", Some(false)),
    ("size BETWEEN 4M AND 1M", Some(false)),
    ("n < 0", Some(true)),
    ("n = -7", Some(true)),
    ("n > -8", Some(true)),
    ("-n = 7", Some(true)),
    ("n < size", Some(true)),
    ("x = 2.5", Some(true)),
    ("x > 2", Some(true)),
    ("x < 2.50001", Some(true)),
    ("x = 5/2", Some(false)),
    ("x = 5.0/2", Some(true)),
    ("x > n", Some(true)),
    ("1 = 1.0", Some(true)),
    ("2 > 1", Some(true)),
    ("'a' < 'b'", Some(true)),
    ("'B' < 'a'", Some(true)),
    ("'abc' = 'abc'", Some(true)),
    ("'abc' < 'abd'", Some(true)),
    ("'ab' < 'abc'", Some(true)),
    ("'' < 'a'", Some(true)),
    ("name = 'report.log'", Some(true)),
    ("name = \"report.log\"", Some(true)),
    ("name <> 'x'", Some(true)),
    ("name > 'a'", Some(true)),
    ("owner.name = 'alice'", Some(true)),
    ("\"owner.name\" = 'alice'", Some(true)),
    ("flag", Some(true)),
    ("flag = TRUE", Some(true)),
    ("flag = FALSE", Some(false)),
    ("NOT flag", Some(false)),
    ("flag IS TRUE", Some(true)),
    ("flag IS NOT TRUE", Some(false)),
    ("flag IS FALSE", Some(false)),
    ("flag IS NOT FALSE", Some(true)),
    ("TRUE", Some(true)),
    ("FALSE", Some(false)),
    ("TRUE > FALSE", Some(true)),
    // WHERE prefix is optional, and allowed
    ("WHERE size > 1M", Some(true)),
    ("where size > 1M", Some(true)),
    // logic, three-valued
    ("size > 1M AND n < 0", Some(true)),
    ("size > 1M AND n > 0", Some(false)),
    ("size > 1M OR n > 0", Some(true)),
    ("size < 1M OR n > 0", Some(false)),
    ("NOT (size < 1M OR n > 0)", Some(true)),
    ("nul = 1", None),
    ("nul <> 1", None),
    ("nul = nul", None),
    ("nul > 0 AND flag", None),
    ("nul > 0 AND NOT flag", Some(false)),
    ("nul > 0 OR flag", Some(true)),
    ("nul > 0 OR NOT flag", None),
    ("NOT (nul = 1)", None),
    ("nul IS NULL", Some(true)),
    ("nul IS NOT NULL", Some(false)),
    ("nul IS ABSENT", Some(false)),
    ("gone IS NULL", Some(true)),
    ("gone IS ABSENT", Some(true)),
    ("gone IS NOT ABSENT", Some(false)),
    ("size IS ABSENT", Some(false)),
    ("size IS NOT ABSENT", Some(true)),
    ("gone = 'x'", None),
    ("gone LIKE '%'", None),
    ("NULL = NULL", None),
    ("NULL IS NULL", Some(true)),
    ("(nul = 1) IS NOT TRUE", Some(true)),
    ("(nul = 1) IS FALSE", Some(false)),
    ("(nul = 1) IS NOT FALSE", Some(true)),
    ("flag AND TRUE AND TRUE", Some(true)),
    ("FALSE AND nul = 1", Some(false)),
    ("TRUE OR nul = 1", Some(true)),
    ("FALSE OR nul = 1", None),
    ("TRUE AND nul = 1", None),
    // LIKE / ILIKE
    ("tags LIKE 'a b 3'", Some(true)),
    ("tags ILIKE '%B 3'", Some(true)),
    ("tags REGEXP '^a.*3$'", Some(true)),
    ("tags NOT LIKE '%c%'", Some(true)),
    ("name LIKE '%.log'", Some(true)),
    ("name LIKE \"%.log\"", Some(true)),
    ("name LIKE '%.LOG'", Some(false)),
    ("name ILIKE '%.LOG'", Some(true)),
    ("name NOT LIKE '%.log'", Some(false)),
    ("name NOT ILIKE 'REPORT%'", Some(false)),
    ("name LIKE 'report._og'", Some(true)),
    ("name LIKE 'r%t%g'", Some(true)),
    ("name LIKE 'report'", Some(false)),
    ("name LIKE '%'", Some(true)),
    ("name LIKE '______.___'", Some(true)),
    ("name LIKE '_____.___'", Some(false)),
    ("'50%' LIKE '50!%' ESCAPE '!'", Some(true)),
    ("'50x' LIKE '50!%' ESCAPE '!'", Some(false)),
    ("'a_b' LIKE 'a\\_b' ESCAPE '\\'", Some(true)),
    ("raw LIKE '%data'", Some(true)),
    ("raw LIKE '_data'", Some(true)),
    ("owner.name LIKE 'a%'", Some(true)),
    ("line LIKE '%wor%'", Some(true)),
    ("'Straße' ILIKE 'STRASSE'", Some(false)),
    ("'ÉTÉ' ILIKE 'été'", Some(true)),
    ("name LIKE owner.name || '%'", Some(false)),
    ("name LIKE 'rep' || '%'", Some(true)),
    ("name LIKE gone", None),
    // REGEXP
    ("name REGEXP 'log$'", Some(true)),
    ("name REGEXP '^rep'", Some(true)),
    ("name REGEXP 'x'", Some(false)),
    ("name NOT REGEXP 'x'", Some(true)),
    ("name RLIKE 'po.t'", Some(true)),
    ("name REGEXP '(?i)REPORT'", Some(true)),
    ("line REGEXP '\\bworld\\b'", Some(true)),
    ("line REGEXP 'o w'", Some(true)),
    ("raw REGEXP 'data$'", Some(true)),
    ("raw REGEXP '^(?-u:\\xff)'", Some(true)),
    ("name REGEXP '[0-9]'", Some(false)),
    ("gone REGEXP '.'", None),
    ("name REGEXP 'r' || 'e'", Some(true)),
    // regexp_like(s, re [, flags]) = s REGEXP re
    ("regexp_like(name, 'log$')", Some(true)),
    ("regexp_like(name, 'x')", Some(false)),
    ("NOT regexp_like(name, 'x')", Some(true)),
    ("regexp_like(name, 'REPORT')", Some(false)),
    ("regexp_like(name, 'REPORT', 'i')", Some(true)),
    ("regexp_like(name, 'REPORT', '')", Some(false)),
    ("regexp_like(name, 'r' || 'e')", Some(true)),
    ("regexp_like(gone, '.')", None),
    ("regexp_like(name, NULL)", None),
    ("regexp_like(name, 'x', NULL)", None),
    // regexp_expr(s, pattern expression) (02 §5.1): name = 'report.log', line = 'hello world'
    (r"regexp_expr(name, '/\.log$/')", Some(true)),
    (
        r"regexp_expr(name, '/\.log$/ or (not /^tmp/i and /2026/)')",
        Some(true),
    ),
    ("regexp_expr(name, '/^REP/i and not /x/')", Some(true)),
    ("regexp_expr(name, '/^REP/ and not /x/')", Some(false)),
    ("regexp_expr(name, '/x/ or not /y/ and /log/')", Some(true)),
    (
        "regexp_expr(name, '(/x/ or not /y/) and /zzz/')",
        Some(false),
    ),
    ("regexp_expr(name, '!/x/ & /e/ | /q/')", Some(true)),
    ("regexp_expr(line, '/hello/ and /world/')", Some(true)),
    ("regexp_expr(line, '/hello/ and not /world/')", Some(false)),
    ("regexp_expr(line, '/o w/ and /(hel|jel)lo/')", Some(true)),
    ("regexp_expr(line, '/a\\/b/')", Some(false)),
    ("NOT regexp_expr(name, '/log/')", Some(false)),
    ("regexp_expr(gone, '/./')", None),
    ("regexp_expr(gone, 'not /./')", None),
    ("regexp_expr(gone, '/./ or /x/')", None),
    ("regexp_expr(name, NULL)", None),
    ("regexp_expr(owner.name, '/^ALI/i')", Some(true)),
    // IN
    ("n IN (1, -7, 3)", Some(true)),
    ("n IN (1, 2, 3)", Some(false)),
    ("n NOT IN (1, 2, 3)", Some(true)),
    ("n NOT IN (1, -7)", Some(false)),
    ("n IN (1, NULL)", None),
    ("n IN (-7, NULL)", Some(true)),
    ("n NOT IN (1, NULL)", None),
    ("nul IN (1, 2)", None),
    ("name IN ('a', 'report.log')", Some(true)),
    ("size IN (3M, 4M)", Some(true)),
    ("x IN (2.5)", Some(true)),
    ("x IN (2, 3)", Some(false)),
    // times and durations
    ("mtime > now() - 7d", Some(true)),
    ("mtime > now() - 2d", Some(false)),
    ("mtime >= now() - 3d", Some(true)),
    ("mtime < now()", Some(true)),
    ("mtime > '2025-12-01'", Some(true)),
    ("mtime < '2025-12-30'", Some(true)),
    ("mtime = '2025-12-29'", Some(true)),
    ("mtime = '2025-12-29 00:00:00'", Some(true)),
    ("mtime = '2025-12-29T01:00:00+01:00'", Some(true)),
    ("mtime BETWEEN '2025-12-01' AND '2026-01-01'", Some(true)),
    ("mtime IN ('2025-12-29', '2020-01-01')", Some(true)),
    ("within_last(mtime, 7d)", Some(true)),
    ("within_last(mtime, 1d)", Some(false)),
    ("within_last(mtime, 72h)", Some(true)),
    ("within_last(mtime, 71h)", Some(false)),
    ("age > 1d", Some(true)),
    ("age = 48h", Some(true)),
    ("age = 2880m", Some(true)),
    ("age < 1w", Some(true)),
    ("age > 1500ms", Some(true)),
    ("age = 2 * 1d", Some(true)),
    ("age = 1d * 2", Some(true)),
    ("age / 2 = 1d", Some(true)),
    ("age + 1d = 3d", Some(true)),
    ("age - 1d = 1d", Some(true)),
    ("-age < 0s", Some(true)),
    ("now() - mtime = 3d", Some(true)),
    ("now() - mtime > age", Some(true)),
    ("mtime + 3d = now()", Some(true)),
    ("3d + mtime = now()", Some(true)),
    ("1w = 7d", Some(true)),
    ("1d = 86400s", Some(true)),
    ("1s = 1000ms", Some(true)),
    ("1ms = 1000us", Some(true)),
    ("1us = 1000ns", Some(true)),
    ("1.5h = 90m", Some(true)),
    ("1m < 1h", Some(true)),
    // sizes
    ("1K = 1024", Some(true)),
    ("1k = 1024", Some(true)),
    ("1KB = 1000", Some(true)),
    ("1kB = 1000", Some(true)),
    ("1M = 1024 * 1024", Some(true)),
    ("1MB = 1000000", Some(true)),
    ("1G = 1024 * 1M", Some(true)),
    ("1GB = 1000MB", Some(true)),
    ("1T = 1024G", Some(true)),
    ("1TB = 1000GB", Some(true)),
    ("1P = 1024T", Some(true)),
    ("1E = 1024P", Some(true)),
    ("1KiB = 1K", Some(true)),
    ("1MiB = 1M", Some(true)),
    ("0.5K = 512", Some(true)),
    // arithmetic
    ("1 + 2 = 3", Some(true)),
    ("7 / 2 = 3", Some(true)),
    ("-7 / 2 = -3", Some(true)),
    ("7 % 3 = 1", Some(true)),
    ("-7 % 3 = -1", Some(true)),
    ("7.0 / 2 = 3.5", Some(true)),
    ("2 * 3 + 1 = 7", Some(true)),
    ("2 * (3 + 1) = 8", Some(true)),
    ("1 - 2 - 3 = -4", Some(true)),
    ("12 / 2 / 3 = 2", Some(true)),
    ("1 / 0 IS NULL", Some(true)),
    ("1 % 0 IS NULL", Some(true)),
    ("1.0 / 0 IS NULL", Some(true)),
    ("size / 1M = 3", Some(true)),
    ("size % 1M = 0", Some(true)),
    ("n * n = 49", Some(true)),
    ("n + size > 0", Some(true)),
    ("x * 2 = 5", Some(true)),
    ("x + n = -4.5", Some(true)),
    ("nul + 1 IS NULL", Some(true)),
    ("9223372036854775807 + 1 > 0", Some(true)),
    ("18446744073709551615 > 9223372036854775807", Some(true)),
    ("-9223372036854775808 < 0", Some(true)),
    ("0 - 9223372036854775807 - 1 < 0", Some(true)),
    // text
    ("'a' || 'b' = 'ab'", Some(true)),
    ("'n=' || n = 'n=-7'", Some(true)),
    ("'x' || nul IS NULL", Some(true)),
    ("lower(name) = name", Some(true)),
    ("upper(name) = 'REPORT.LOG'", Some(true)),
    ("length(name) = 10", Some(true)),
    ("length(tags) = 3", Some(true)),
    ("length(raw) = 5", Some(true)),
    ("ext(name) = 'log'", Some(true)),
    ("basename('/a/b/c') = 'c'", Some(true)),
    ("dirname('/a/b/c') = '/a/b'", Some(true)),
    ("basename(name) = name", Some(true)),
    ("dirname(name) = '.'", Some(true)),
    ("substr(name, 1, 6) = 'report'", Some(true)),
    ("substr(name, -3) = 'log'", Some(true)),
    ("SUBSTRING(name FROM 8) = 'log'", Some(true)),
    ("SUBSTRING(name FROM 1 FOR 3) = 'rep'", Some(true)),
    ("trim('  a  ') = 'a'", Some(true)),
    ("TRIM('  a  ') = 'a'", Some(true)),
    ("replace(name, '.log', '') = 'report'", Some(true)),
    ("regexp_extract(name, '[a-z]+') = 'report'", Some(true)),
    (
        "regexp_extract(line, '(\\w+) (\\w+)', 2) = 'world'",
        Some(true),
    ),
    ("regexp_extract(name, '[0-9]+') = ''", Some(true)),
    ("coalesce(nul, n) = -7", Some(true)),
    ("coalesce(gone, 'd') = 'd'", Some(true)),
    ("coalesce(nul, NULL) IS NULL", Some(true)),
    ("ifnull(nul, 5) = 5", Some(true)),
    ("nullif(n, -7) IS NULL", Some(true)),
    ("nullif(n, 1) = -7", Some(true)),
    ("abs(n) = 7", Some(true)),
    ("round(x) = 3", Some(true)),
    ("round(-x) = -3", Some(true)),
    ("round(3.14159, 2) = 3.14", Some(true)),
    // json
    ("json_get(json, '$.k') = 'v'", Some(true)),
    ("json_get(json, '$.n') = 12", Some(true)),
    ("json_get(json, '$.a.b[1]') = 2", Some(true)),
    ("json_get(json, '$.a.b[2].c') = 'deep'", Some(true)),
    ("json_get(json, '$.missing') IS NULL", Some(true)),
    ("json_get(json, '$.n') > 10", Some(true)),
    ("json_get(name, '$') IS NULL", Some(true)),
    // lists
    ("tags[0] = 'a'", Some(true)),
    ("tags[1] = 'b'", Some(true)),
    ("tags[2] = 3", Some(true)),
    ("tags[3] IS NULL", Some(true)),
    ("tags[-1] IS NULL", Some(true)),
    ("tags[1 + 1] = 3", Some(true)),
    // CASE and CAST
    (
        "CASE WHEN n < 0 THEN 'neg' ELSE 'pos' END = 'neg'",
        Some(true),
    ),
    ("CASE n WHEN -7 THEN 1 WHEN 7 THEN 2 END = 1", Some(true)),
    ("CASE n WHEN 1 THEN 1 END IS NULL", Some(true)),
    ("CASE WHEN nul = 1 THEN 1 ELSE 2 END = 2", Some(true)),
    ("CAST('12' AS INTEGER) = 12", Some(true)),
    ("CAST(line AS INTEGER) IS NULL", Some(true)),
    ("CAST(x AS INTEGER) = 2", Some(true)),
    ("CAST(n AS TEXT) = '-7'", Some(true)),
    ("CAST(x AS TEXT) = '2.5'", Some(true)),
    ("CAST(size AS REAL) > 3e6", Some(true)),
    ("CAST('1' AS BOOLEAN)", Some(true)),
    ("CAST(n AS BOOLEAN)", Some(true)),
    ("CAST('2025-12-29' AS TEXT) = '2025-12-29'", Some(true)),
    ("'12'::int = 12", Some(true)),
    // unix-only field on Linux
    ("unix_only = 1", Some(true)),
];

/// `(expression, expected value)`.
fn values() -> Vec<(&'static str, Value)> {
    vec![
        ("size", Value::U64(3 << 20)),
        ("size / 1K", Value::I64(3072)),
        ("1M", Value::I64(1 << 20)),
        ("8E * 2", Value::F64(1.8446744073709552e19)),
        ("7d", Value::Dur(7 * DAY)),
        ("-7d", Value::Dur(-7 * DAY)),
        ("now()", Value::Time(NOW)),
        ("now() - 1d", Value::Time(NOW - DAY)),
        ("mtime - mtime", Value::Dur(0)),
        ("name || '!'", Value::from("report.log!")),
        ("raw || ''", Value::Bytes(Arc::from(&b"\xffdata"[..]))),
        ("lower(raw)", Value::Bytes(Arc::from(&b"\xffdata"[..]))),
        ("upper(owner.name)", Value::from("ALICE")),
        ("1 + 1", Value::I64(2)),
        ("2.0 * 2", Value::F64(4.0)),
        ("9223372036854775807 + 1", Value::U64(1 << 63)),
        (
            "18446744073709551615 + 1",
            Value::F64(1.8446744073709552e19),
        ),
        ("-9223372036854775808", Value::I64(i64::MIN)),
        (
            "-9223372036854775808 - 1",
            Value::F64(-9.223372036854776e18),
        ),
        ("NULL", Value::Null),
        ("nul", Value::Null),
        ("gone", Value::Absent),
        ("gone || 'x'", Value::Null),
        ("CAST(gone AS TEXT)", Value::Null),
        ("CAST(mtime AS TEXT)", Value::from("2025-12-29 00:00:00")),
        ("CAST(age AS TEXT)", Value::from("2d")),
        ("CAST(1.0 AS TEXT)", Value::from("1.0")),
        ("CAST(flag AS INTEGER)", Value::I64(1)),
        ("CAST(tags AS TEXT)", Value::from("[a, b, 3]")),
        (
            "tags",
            Value::List(vec![Value::from("a"), Value::from("b"), Value::I64(3)]),
        ),
        (
            "json_get(json, '$.a')",
            Value::from(r#"{"b":[1,2,{"c":"deep"}]}"#),
        ),
        ("CASE WHEN FALSE THEN 1 END", Value::Null),
        ("CASE WHEN TRUE THEN 1 ELSE 2.5 END", Value::I64(1)),
        ("coalesce(nul, 1.5)", Value::F64(1.5)),
        ("length('')", Value::I64(0)),
        ("substr('abc', 0)", Value::from("abc")),
        ("ext('a.')", Value::from("")),
        ("abs(-2.5)", Value::F64(2.5)),
        ("'it''s'", Value::from("it's")),
        ("n = 1", Value::Bool(false)),
        ("nul = 1", Value::Null),
        ("5 > 3 AND 2 > 1", Value::Bool(true)),
        ("1e3", Value::F64(1000.0)),
        ("0.5", Value::F64(0.5)),
        (".5", Value::F64(0.5)),
    ]
}

/// `(fragment or expression, error text)`: plan-time errors with their position.
const ERRORS: &[(&str, &str)] = &[
    ("nope = 1", "column 1: unknown field 'nope'"),
    ("size > 1 AND nope = 1", "column 14: unknown field 'nope'"),
    (
        "size > 'abc'",
        "column 1: cannot compare size (integer) with 'abc' (text)",
    ),
    (
        "line > 5",
        "cannot compare line (text) with 5 (integer) (use CAST(line AS INTEGER))",
    ),
    ("mtime > 'yesterday'", "'yesterday' is not a time"),
    ("mtime > 5", "cannot compare mtime (time) with 5 (integer)"),
    ("age > 5", "cannot compare age (duration) with 5 (integer)"),
    (
        "mtime > 1d",
        "cannot compare mtime (time) with 1d (duration)",
    ),
    ("size", "a condition needs a boolean, but size is integer"),
    ("size AND flag", "AND needs booleans, but size is integer"),
    ("NOT size", "NOT needs a boolean, but size is integer"),
    ("size LIKE '%'", "LIKE needs text, but size is integer"),
    ("name LIKE 5", "a LIKE pattern needs text, but 5 is integer"),
    ("size REGEXP 'x'", "REGEXP needs text, but size is integer"),
    (
        "name REGEXP '('",
        "column 13: invalid regular expression '(': unclosed group",
    ),
    (
        "regexp_like(name, '(')",
        "column 19: invalid regular expression '(': unclosed group",
    ),
    (
        "regexp_like(name, 'a', 'q')",
        "column 24: regexp_like(): unknown flag 'q' (use i, m, s or x)",
    ),
    (
        "regexp_like(name, 'a', name)",
        "column 24: regexp_like(): flags must be a constant text such as 'i'",
    ),
    (
        "regexp_expr(name, '/a/ and')",
        "column 19: regexp_expr(): pattern column 8: missing operand at the end",
    ),
    (
        "regexp_expr(name, '/a/ or (/b/')",
        "column 19: regexp_expr(): pattern column 8: unbalanced '(': no matching ')'",
    ),
    (
        "regexp_expr(name, '/a/q')",
        "column 19: regexp_expr(): pattern column 4: unknown flag 'q' (use i, m, s or x)",
    ),
    (
        "regexp_expr(name, '/a/ and /(/')",
        "column 19: regexp_expr(): pattern column 9: invalid regular expression '(': unclosed group",
    ),
    (
        "regexp_expr(name, name)",
        "column 19: regexp_expr(): the pattern expression must be a constant text",
    ),
    (
        "regexp_expr(size, '/a/')",
        "argument 1 of regexp_expr() must be text, not integer",
    ),
    (
        "regexp_like(size, 'a')",
        "argument 1 of regexp_like() must be text, not integer",
    ),
    (
        "name LIKE 'a!' ESCAPE '!'",
        "LIKE pattern ends with the escape character",
    ),
    (
        "name LIKE 'a' ESCAPE 'xy'",
        "ESCAPE needs a single character",
    ),
    (
        "name + 1 = 2",
        "cannot apply '+' to name (text) and 1 (integer)",
    ),
    (
        "mtime + mtime > now()",
        "cannot apply '+' to mtime (time) and mtime (time)",
    ),
    (
        "lower(size) = 'x'",
        "argument 1 of lower() must be text, not integer",
    ),
    ("lower() = 'x'", "lower() takes 1 argument, got 0"),
    (
        "substr(name) = 'x'",
        "substr() takes 2 to 3 arguments, got 1",
    ),
    ("nosuch(name) = 1", "nosuch() is not a known function"),
    (
        "count(*) > 1",
        "aggregate function count() is not allowed here",
    ),
    ("lower(*) = 'x'", "lower() is not an aggregate"),
    ("coalesce(n, name) = 1", "coalesce() mixes integer and text"),
    (
        "CASE WHEN n THEN 1 END = 1",
        "WHEN needs a boolean, but n is integer",
    ),
    (
        "CASE WHEN flag THEN 1 ELSE 'x' END = 1",
        "CASE mixes integer and text",
    ),
    ("size[0] = 1", "size is integer, not a list"),
    (
        "tags['x'] = 1",
        "a list index needs an integer, but 'x' is text",
    ),
    (
        "n IN (1, 'x')",
        "cannot compare n (integer) with 'x' (text)",
    ),
    ("size > 1X", "column 9: unexpected 'X'"),
    ("size > 16E", "size 16E is out of range"),
    ("size > 1.0001K", "is not a whole number of bytes"),
    ("size >", "found the end of the fragment"),
    ("size > > 1", "column 8: Expected: an expression"),
    ("size = ?", "parameters ('?') are not supported"),
    ("size = $1", "parameters ('$1') are not supported"),
    ("SELECT * FROM t", "column 10: FROM is implicit"),
    (
        "size > 1; DROP x",
        "column 9: one fragment per --sql (no ';')",
    ),
    ("size IN (SELECT 1)", "subqueries is not supported"),
    ("gone IS UNKNOWN", "column 9: IS UNKNOWN is not supported"),
    ("", "empty fragment"),
    ("   ", "empty fragment"),
    (
        "unix_only = 1",
        "field 'unix_only' is not available on windows",
    ),
];

#[test]
fn conditions() {
    let mut fails = Vec::new();
    for (src, want) in CONDITIONS {
        match cond(src) {
            Ok(got) if got == *want => {}
            other => fails.push(format!("{src:?}: want {want:?}, got {other:?}")),
        }
    }
    assert!(
        fails.is_empty(),
        "{} of {} failed:\n{}",
        fails.len(),
        CONDITIONS.len(),
        fails.join("\n")
    );
}

#[test]
fn values_evaluate() {
    let mut fails = Vec::new();
    let vs = values();
    for (src, want) in &vs {
        match eval(src) {
            Ok(got) if got == *want => {}
            other => fails.push(format!("{src:?}: want {want:?}, got {other:?}")),
        }
    }
    assert!(
        fails.is_empty(),
        "{} of {} failed:\n{}",
        fails.len(),
        vs.len(),
        fails.join("\n")
    );
}

#[test]
fn errors_name_the_field_and_position() {
    let mut fails = Vec::new();
    for (src, want) in ERRORS {
        // the platform case binds on windows; everything else on linux
        let r = if src.starts_with("unix_only") {
            let s = schema();
            parse_condition(src)
                .map_err(|e| e.to_string())
                .and_then(|e| {
                    gvnix_sql::bind_predicate(
                        &e,
                        &Scope {
                            schema: &s,
                            registry: FunctionRegistry::builtin(),
                            platform: PlatformSet::WINDOWS,
                        },
                    )
                    .map(|_| None)
                    .map_err(|e| e.to_string())
                })
        } else if src.starts_with("SELECT") || src.contains(';') {
            parse_fragment(src).map(|_| None).map_err(|e| e.to_string())
        } else {
            cond(src)
        };
        match r {
            Err(m) if m.contains(want) => {}
            other => fails.push(format!(
                "{src:?}: want an error containing {want:?}, got {other:?}"
            )),
        }
    }
    assert!(
        fails.is_empty(),
        "{} of {} failed:\n{}",
        fails.len(),
        ERRORS.len(),
        fails.join("\n")
    );
}

#[test]
fn there_are_at_least_300_cases() {
    let n = CONDITIONS.len() + values().len() + ERRORS.len();
    assert!(n >= 300, "{n} expression cases");
}

#[test]
fn not_computed_fields_are_plan_errors_except_for_is_absent() {
    let s = schema().with_present(&["name", "size"]).unwrap();
    let scope = Scope {
        schema: &s,
        registry: FunctionRegistry::builtin(),
        platform: PlatformSet::LINUX,
    };
    let e = parse_condition("mtime > now()").unwrap();
    let m = gvnix_sql::bind_predicate(&e, &scope)
        .unwrap_err()
        .to_string();
    assert_eq!(m, "column 1: field 'mtime' is not computed by this stage");
    let e = parse_condition("mtime IS ABSENT").unwrap();
    let b = gvnix_sql::bind_predicate(&e, &scope).unwrap();
    let mut r = row();
    r[4] = Value::Absent;
    assert!(b.test(&r, &Env::default()));
}

#[test]
fn errors_on_later_lines_say_the_line() {
    let e = parse_fragment("WHERE size > 1\n  AND nope = 2").unwrap();
    let s = schema();
    let m = gvnix_sql::bind_predicate(e.filter.as_ref().unwrap(), &Scope::new(&s))
        .unwrap_err()
        .to_string();
    assert_eq!(
        m.split(" (fields").next().unwrap(),
        "line 2, column 7: unknown field 'nope'"
    );
}

/// api-0.121: `INTERVAL` is a duration, the same as the unit literals; months and years
/// are refused; a bare number against a time says how a duration is written.
#[test]
fn intervals() {
    const H: i64 = 3_600_000_000_000;
    for (src, want) in [
        ("INTERVAL '1 hour'", H),
        ("INTERVAL '1 hour 30 minutes'", H * 3 / 2),
        ("INTERVAL '90' MINUTE", H * 3 / 2),
        ("INTERVAL '2h'", 2 * H),
        ("INTERVAL '1.5 days'", 36 * H),
        ("INTERVAL '2 weeks'", 14 * 24 * H),
        ("INTERVAL '-1 hour'", -H),
        ("INTERVAL 90m", H * 3 / 2),
    ] {
        assert_eq!(eval(src), Ok(Value::Dur(want)), "{src}");
    }
    for (src, msg) in [
        ("INTERVAL '1 month'", "no fixed length"),
        ("INTERVAL '1 fortnight'", "unknown unit 'fortnight'"),
        ("INTERVAL 'soon'", "a number and a unit"),
        ("now() - 3600", "a duration has a unit"),
    ] {
        let e = eval(src).unwrap_err();
        assert!(e.contains(msg), "{src}: {e}");
    }
    assert_eq!(cond("mtime > now() - INTERVAL '4 days'"), Ok(Some(true)));
    assert_eq!(cond("mtime > now() - INTERVAL '2 days'"), Ok(Some(false)));
    assert_eq!(
        cond("within_last(mtime, INTERVAL '4 days')"),
        Ok(Some(true))
    );
}

/// A long filter is answered, or refused in words: never by the end of the stack.
#[test]
fn long_and_deep() {
    let join = |n: usize, part: &str, op: &str| vec![part; n].join(op);
    // as little room as a program may have left (a thread of the page, the main one of Windows)
    let small = |f: Box<dyn FnOnce() + Send>| {
        std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(f)
            .unwrap()
            .join()
            .unwrap();
    };
    for op in [" AND ", " OR "] {
        for (n, part) in [(1900, "size > 1"), (5900, "gone")] {
            let s = join(n, part, op);
            small(Box::new(move || {
                let e = parse_condition(&s).unwrap();
                assert_eq!(e.to_string(), s);
                assert_eq!(parse_condition(&e.to_string()).unwrap(), e);
            }));
        }
    }
    for (s, why) in [
        (join(5000, "size > 1", " AND "), "too long"),
        (format!("size > {}", join(5900, "1", " + ")), "too deeply"),
        (format!("size {}", join(1000, "IS NULL", " ")), "too deeply"),
        (
            format!("{}size > 1{}", "(".repeat(1500), ")".repeat(1500)),
            "too deeply",
        ),
    ] {
        small(Box::new(move || {
            let e = parse_condition(&s).unwrap_err().to_string();
            assert!(
                e.contains(why),
                "{why}: {}",
                &e[e.len().saturating_sub(200)..]
            );
        }));
    }
    // a long list of values is not deep
    let list = format!("size IN ({})", join(20_000, "1", ", "));
    small(Box::new(move || drop(parse_condition(&list).unwrap())));
}
