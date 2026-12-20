//! `StageQuery`: fragments planned over a schema, compiled, and run over rows.

use gvnix_core::{FieldCost, FieldDef, LogicalType as T, PlatformSet, Schema, SchemaId, Value};
use gvnix_plan::{LogicalPlan, Need, StageQuery};
use gvnix_sql::{Env, FunctionRegistry};
use std::sync::Arc;

fn ls() -> Arc<Schema> {
    let f = |n: &str, t| FieldDef::new(n, t, FieldCost::Free, "test");
    Arc::new(Schema::new(
        SchemaId::new("coreutils.ls", "1"),
        vec![
            f("name", T::Path),
            f("dir", T::Path),
            f("kind", T::Str),
            f("size", T::U64),
            f("owner", T::Str),
        ],
    ))
}

fn rows() -> Vec<Vec<Value>> {
    let r = |n: &str, d: &str, k: &str, s: u64, o: Option<&str>| {
        vec![
            Value::from(n),
            Value::from(d),
            Value::from(k),
            Value::U64(s),
            o.map_or(Value::Null, Value::from),
        ]
    };
    vec![
        r("a.log", "d", "file", 3 << 20, Some("root")),
        r("b.txt", "d", "file", 10, Some("bob")),
        r("sub", "d", "dir", 4096, Some("root")),
        r("c.log", "d/sub", "file", 2 << 20, None),
        r("big.iso", "d/sub", "file", 700 << 20, Some("bob")),
        r("e", "d/sub", "file", 0, Some("bob")),
    ]
}

fn compile(sql: &[&str], select: &[&str]) -> Result<gvnix_plan::Compiled, String> {
    let q = StageQuery::parse(
        &sql.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        &select.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
    )
    .map_err(|e| e.to_string())?;
    q.compile(&ls(), FunctionRegistry::builtin(), PlatformSet::LINUX)
        .map_err(|e| e.to_string())
}

fn run_rows(
    sql: &[&str],
    select: &[&str],
    input: Vec<Vec<Value>>,
) -> (Arc<Schema>, Vec<Vec<Value>>) {
    let c = compile(sql, select).unwrap_or_else(|e| panic!("{e}"));
    let mut ex = c.exec(Env::default());
    let mut out = Vec::new();
    for r in input {
        if !ex.push(r, &mut |row| {
            out.push(row);
            true
        }) {
            break;
        }
    }
    ex.finish(&mut |row| {
        out.push(row);
        true
    });
    (c.schema.clone(), out)
}

fn run(sql: &[&str], select: &[&str]) -> (Arc<Schema>, Vec<Vec<Value>>) {
    run_rows(sql, select, rows())
}

fn names(rows: &[Vec<Value>]) -> Vec<String> {
    rows.iter()
        .map(|r| r[0].as_str().unwrap_or("?").to_string())
        .collect()
}

#[test]
fn where_keeps_the_schema() {
    let (s, out) = run(&["WHERE size > 1M"], &[]);
    assert_eq!(
        s,
        ls(),
        "the producer's schema: its formatter still applies"
    );
    assert_eq!(names(&out), ["a.log", "c.log", "big.iso"]);
    let (_, out) = run(&["name LIKE '%.log'"], &[]);
    assert_eq!(names(&out), ["a.log", "c.log"]);
    let (_, out) = run(&["owner = 'root' OR owner IS NULL"], &[]);
    assert_eq!(names(&out), ["a.log", "sub", "c.log"]);
}

#[test]
fn the_exit_gate_query() {
    // M3 exit gate: ls -l --sql "SELECT name,size WHERE size > 1M ORDER BY size DESC LIMIT 5"
    let (s, out) = run(
        &["SELECT name,size WHERE size > 1M ORDER BY size DESC LIMIT 5"],
        &[],
    );
    assert_eq!(s.present_names(), ["name", "size"]);
    assert_eq!(s.fields[1].ty, T::U64, "a selected field keeps its type");
    assert_eq!(
        out,
        vec![
            vec![Value::from("big.iso"), Value::U64(700 << 20)],
            vec![Value::from("a.log"), Value::U64(3 << 20)],
            vec![Value::from("c.log"), Value::U64(2 << 20)],
        ]
    );
}

#[test]
fn order_by_keys_directions_and_nulls() {
    let (_, out) = run(&["ORDER BY size"], &[]);
    assert_eq!(
        names(&out),
        ["e", "b.txt", "sub", "c.log", "a.log", "big.iso"]
    );
    let (_, out) = run(&["ORDER BY kind, size DESC"], &[]);
    assert_eq!(
        names(&out),
        ["sub", "big.iso", "a.log", "c.log", "b.txt", "e"]
    );
    // unknown sorts last ascending, first descending; ties keep the input order
    let (_, out) = run(&["ORDER BY owner"], &[]);
    assert_eq!(
        names(&out),
        ["b.txt", "big.iso", "e", "a.log", "sub", "c.log"]
    );
    let (_, out) = run(&["ORDER BY owner DESC"], &[]);
    assert_eq!(
        names(&out),
        ["c.log", "a.log", "sub", "b.txt", "big.iso", "e"]
    );
    let (_, out) = run(&["ORDER BY owner NULLS FIRST"], &[]);
    assert_eq!(names(&out)[0], "c.log");
    let (_, out) = run(&["ORDER BY length(name) DESC, name"], &[]);
    assert_eq!(
        names(&out),
        ["big.iso", "a.log", "b.txt", "c.log", "sub", "e"]
    );
}

#[test]
fn order_by_alias_and_position() {
    let (_, out) = run(
        &["SELECT name, size / 1K AS kib ORDER BY kib DESC LIMIT 2"],
        &[],
    );
    assert_eq!(names(&out), ["big.iso", "a.log"]);
    let (_, out) = run(&["SELECT size, name ORDER BY 2 DESC LIMIT 1"], &[]);
    assert_eq!(out[0][1], Value::from("sub"));
    // a field that is not selected can still order
    let (_, out) = run(&["SELECT name ORDER BY size LIMIT 1"], &[]);
    assert_eq!(out, vec![vec![Value::from("e")]]);
    let e = compile(&["SELECT name ORDER BY 3"], &[]).unwrap_err();
    assert!(
        e.contains("ORDER BY position 3 is not in the select list (1 to 1)"),
        "{e}"
    );
}

#[test]
fn limit_and_offset_stop_reading_early() {
    let c = compile(&["LIMIT 2"], &[]).unwrap();
    let mut ex = c.exec(Env::default());
    let mut got = 0;
    let mut pushed = 0;
    for r in rows() {
        pushed += 1;
        if !ex.push(r, &mut |_| {
            got += 1;
            true
        }) {
            break;
        }
    }
    assert_eq!((pushed, got), (2, 2), "the second row ends the input");
    assert!(ex.is_done());
    let (_, out) = run(&["LIMIT 2 OFFSET 3"], &[]);
    assert_eq!(names(&out), ["c.log", "big.iso"]);
    let (_, out) = run(&["OFFSET 4"], &[]);
    assert_eq!(names(&out), ["big.iso", "e"]);
    let (_, out) = run(&["LIMIT 0"], &[]);
    assert!(out.is_empty());
    let (_, out) = run(&["LIMIT 100"], &[]);
    assert_eq!(out.len(), 6);
}

#[test]
fn holds_says_when_pushed_rows_wait_for_finish() {
    let pushed_one = |sql: &[&str]| {
        let c = compile(sql, &[]).unwrap();
        let mut ex = c.exec(Env::default());
        assert!(!ex.holds(), "{sql:?}: nothing pushed yet");
        ex.push(rows().remove(0), &mut |_| true);
        let held = ex.holds();
        ex.finish(&mut |_| true);
        assert!(!ex.holds(), "{sql:?}: finish releases everything");
        held
    };
    // the query stage holds side rows back exactly while these are true
    assert!(pushed_one(&["ORDER BY size DESC LIMIT 2"]));
    assert!(pushed_one(&["SELECT count(*)"]));
    assert!(!pushed_one(&["WHERE size > 1M"]));
    assert!(!pushed_one(&["LIMIT 2"]));
    assert!(!pushed_one(&["SELECT DISTINCT kind"]));
    // a filter that drops the row holds nothing
    assert!(!pushed_one(&["WHERE size > 1G ORDER BY name"]));
}

#[test]
fn projections_name_and_type_their_fields() {
    let (s, out) = run(
        &["SELECT name AS n, size * 2 AS twice, upper(kind) WHERE name = 'e'"],
        &[],
    );
    assert_eq!(s.present_names(), ["n", "twice", "upper(kind)"]);
    assert_eq!(s.fields[0].ty, T::Path);
    assert_eq!(s.fields[1].ty, T::I64);
    assert_eq!(s.fields[2].ty, T::StrOrBytes);
    assert_eq!(
        out,
        vec![vec![Value::from("e"), Value::I64(0), Value::from("FILE")]]
    );
    let (s, _) = run(&["SELECT *, size / 1K AS kib"], &[]);
    assert_eq!(
        s.present_names(),
        ["name", "dir", "kind", "size", "owner", "kib"]
    );
}

#[test]
fn select_star_uses_present_fields_only() {
    let s = Arc::new(ls().with_present(&["name", "size"]).unwrap());
    let q = StageQuery::parse(&["SELECT *".into()], &[]).unwrap();
    let c = q
        .compile(&s, FunctionRegistry::builtin(), PlatformSet::LINUX)
        .unwrap();
    assert_eq!(c.schema.present_names(), ["name", "size"]);
}

#[test]
fn group_by_and_aggregates() {
    let (s, out) = run(
        &["SELECT kind, count(*) AS n, sum(size) AS total GROUP BY kind ORDER BY n DESC"],
        &[],
    );
    assert_eq!(s.present_names(), ["kind", "n", "total"]);
    assert_eq!(
        out,
        vec![
            vec![
                Value::from("file"),
                Value::U64(5),
                Value::I64((3 << 20) + 10 + (2 << 20) + (700 << 20))
            ],
            vec![Value::from("dir"), Value::U64(1), Value::I64(4096)],
        ]
    );
    let (_, out) = run(
        &["SELECT owner, count(*) GROUP BY owner ORDER BY owner"],
        &[],
    );
    assert_eq!(
        out,
        vec![
            vec![Value::from("bob"), Value::U64(3)],
            vec![Value::from("root"), Value::U64(2)],
            vec![Value::Null, Value::U64(1)],
        ],
        "NULLs are one group"
    );
    let (_, out) = run(
        &["SELECT dir, max(size) GROUP BY dir HAVING count(*) > 2 ORDER BY 1"],
        &[],
    );
    assert_eq!(
        out,
        vec![
            vec![Value::from("d"), Value::U64(3 << 20)],
            vec![Value::from("d/sub"), Value::U64(700 << 20)],
        ]
    );
    let (_, out) = run(&["SELECT dir GROUP BY dir HAVING sum(size) > 100M"], &[]);
    assert_eq!(out, vec![vec![Value::from("d/sub")]]);
    let (_, out) = run(
        &["SELECT count(DISTINCT owner), count(owner), min(name), avg(size) / 1M"],
        &[],
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0][0], Value::U64(2));
    assert_eq!(out[0][1], Value::U64(5));
    assert_eq!(out[0][2], Value::from("a.log"));
    let (_, out) = run(
        &["SELECT ext(name) AS e, count(*) GROUP BY ext(name) ORDER BY e"],
        &[],
    );
    assert_eq!(out[0], vec![Value::from(""), Value::U64(2)]);
    assert_eq!(out[1], vec![Value::from("iso"), Value::U64(1)]);
}

#[test]
fn aggregates_over_an_empty_input() {
    let (_, out) = run_rows(&["SELECT count(*), sum(size), max(name)"], &[], vec![]);
    assert_eq!(out, vec![vec![Value::U64(0), Value::Null, Value::Null]]);
    let (_, out) = run_rows(&["SELECT kind, count(*) GROUP BY kind"], &[], vec![]);
    assert!(out.is_empty(), "no groups, no rows");
}

#[test]
fn distinct() {
    let (_, out) = run(&["SELECT DISTINCT kind"], &[]);
    assert_eq!(
        out,
        vec![vec![Value::from("file")], vec![Value::from("dir")]]
    );
    let (_, out) = run(&["SELECT DISTINCT owner ORDER BY owner DESC LIMIT 2"], &[]);
    assert_eq!(out, vec![vec![Value::Null], vec![Value::from("root")]]);
}

#[test]
fn fragments_chain_then_select() {
    let (s, out) = run(
        &[
            "WHERE kind = 'file'",
            "SELECT name, size AS bytes ORDER BY bytes LIMIT 3",
            "WHERE bytes > 0",
        ],
        &["name"],
    );
    assert_eq!(s.present_names(), ["name"]);
    assert_eq!(
        out,
        vec![vec![Value::from("b.txt")], vec![Value::from("c.log")]]
    );
    let (s, _) = run(&[], &["name, size AS s"]);
    assert_eq!(s.present_names(), ["name", "s"]);
    let (s, _) = run(&[], &["name", "name AS n"]);
    assert_eq!(s.present_names(), ["n"]);
}

#[test]
fn what_is_pushed_into_the_producer() {
    let need = |sql: &[&str], sel: &[&str]| {
        StageQuery::parse(
            &sql.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            &sel.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        )
        .unwrap()
        .need()
    };
    let f = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(need(&["WHERE size > 1M"], &[]), Need::AllPlus(f(&["size"])));
    assert_eq!(need(&["ORDER BY size"], &[]), Need::AllPlus(f(&["size"])));
    // a part that keeps every field passes the producer's fields on: what the next part
    // (or --select) reads is pushed too
    assert_eq!(
        need(&["WHERE kind = 'file'"], &["name,size"]),
        Need::AllPlus(f(&["kind", "name", "size"]))
    );
    assert_eq!(
        need(&["WHERE kind = 'file'", "ORDER BY mtime"], &[]),
        Need::AllPlus(f(&["kind", "mtime"]))
    );
    // ... but not past a projection or a GROUP BY: later parts read the new columns
    assert_eq!(
        need(&["SELECT name AS n", "WHERE n LIKE 'a%'"], &[]),
        Need::Fields(f(&["name"]))
    );
    assert_eq!(
        need(
            &["SELECT name, size WHERE size > 1M ORDER BY size DESC LIMIT 5"],
            &[]
        ),
        Need::Fields(f(&["size", "name"]))
    );
    assert_eq!(
        need(&[], &["name,owner AS o"]),
        Need::Fields(f(&["name", "owner"]))
    );
    assert_eq!(
        need(&["SELECT kind, count(*) GROUP BY kind"], &[]),
        Need::Fields(f(&["kind"]))
    );
    assert_eq!(
        need(&["SELECT name AS n ORDER BY n"], &[]),
        Need::Fields(f(&["name"])),
        "an alias in ORDER BY is not a field"
    );
    assert_eq!(
        need(&["SELECT *, size * 2 AS x"], &[]),
        Need::AllPlus(f(&["size"]))
    );
    assert_eq!(need(&[], &[]), Need::All);
}

#[test]
fn plan_nodes_in_order() {
    let c = compile(
        &["SELECT kind, count(*) WHERE size > 0 GROUP BY kind HAVING count(*) > 1 ORDER BY 2 LIMIT 1"],
        &[],
    )
    .unwrap();
    assert_eq!(
        c.plan.chain(),
        [
            "Applet",
            "Filter",
            "Aggregate",
            "Filter",
            "Sort",
            "Project",
            "Limit"
        ]
    );
    let j = serde_json_round_trip(&c.plan);
    assert_eq!(j, c.plan);
    let c = compile(&["WHERE size > 0"], &["name"]).unwrap();
    assert_eq!(c.plan.chain(), ["Applet", "Filter", "Project"]);
    assert!(!c.keeps_schema);
    assert!(
        compile(&["WHERE size > 0 ORDER BY name LIMIT 1"], &[])
            .unwrap()
            .keeps_schema
    );
}

fn serde_json_round_trip(p: &LogicalPlan) -> LogicalPlan {
    let j = serde_json::to_string(p).unwrap();
    serde_json::from_str(&j).unwrap()
}

#[test]
fn planning_errors() {
    for (sql, sel, want) in [
        (
            &["WHERE nope = 1"][..],
            &[][..],
            "--sql 'WHERE nope = 1': column 7: unknown field 'nope'",
        ),
        (
            &["SELECT * GROUP BY kind"],
            &[],
            "SELECT * cannot be combined with GROUP BY",
        ),
        (
            &["SELECT name, count(*)"],
            &[],
            "column 8: field 'name' must be in GROUP BY or inside an aggregate",
        ),
        (
            &["SELECT kind, name GROUP BY kind"],
            &[],
            "field 'name' must be in GROUP BY",
        ),
        (
            &["SELECT count(max(size))"],
            &[],
            "aggregates cannot be nested",
        ),
        (
            &["SELECT kind GROUP BY count(*)"],
            &[],
            "GROUP BY cannot contain an aggregate",
        ),
        (&["SELECT sum(name)"], &[], "sum() needs a number, not text"),
        (
            &["WHERE count(*) > 1"],
            &[],
            "aggregate function count() is not allowed here",
        ),
        (
            &["SELECT name, name"],
            &[],
            "the output has two fields named 'name' (use AS to rename one)",
        ),
        (
            &["SELECT size AS x, name AS x"],
            &[],
            "two fields named 'x'",
        ),
        (
            &[],
            &["size * 2"],
            "--select 'size * 2': --select takes field names",
        ),
        (&[], &["name WHERE x"], "--select takes field names"),
        (&[], &[""], "--select '': no fields"),
        (
            &["WHERE size > 1", "WHERE name = 1"],
            &[],
            "--sql 'WHERE name = 1': column 7: cannot compare name (text) with 1 (integer)",
        ),
        (
            &["SELECT name", "WHERE size > 1"],
            &[],
            "--sql 'WHERE size > 1': column 7: unknown field 'size' (fields: name)",
        ),
    ] {
        match compile(sql, sel) {
            Err(e) if e.contains(want) => {}
            other => panic!("{sql:?} {sel:?}: want {want:?}, got {other:?}"),
        }
    }
}

#[test]
fn a_field_the_producer_did_not_compute_is_a_plan_error() {
    let s = Arc::new(ls().with_present(&["name"]).unwrap());
    let q = StageQuery::parse(&["WHERE size > 1".into()], &[]).unwrap();
    let e = q
        .compile(&s, FunctionRegistry::builtin(), PlatformSet::LINUX)
        .unwrap_err()
        .to_string();
    assert_eq!(
        e,
        "--sql 'WHERE size > 1': column 7: field 'size' is not computed by this stage"
    );
}

#[test]
fn now_comes_from_the_env() {
    let s = {
        let f = |n: &str, t| FieldDef::new(n, t, FieldCost::Free, "t");
        Arc::new(Schema::new(
            SchemaId::new("t", "1"),
            vec![f("mtime", T::Time)],
        ))
    };
    let q = StageQuery::parse(&["WHERE mtime > now() - 1d".into()], &[]).unwrap();
    let c = q
        .compile(&s, FunctionRegistry::builtin(), PlatformSet::LINUX)
        .unwrap();
    let day = 86_400_000_000_000i64;
    let mut ex = c.exec(Env::new(10 * day));
    let mut out = Vec::new();
    for t in [8 * day, 9 * day + 1, 10 * day] {
        ex.push(vec![Value::Time(t)], &mut |r| {
            out.push(r);
            true
        });
    }
    assert_eq!(out.len(), 2);
}

#[test]
fn group_by_a_select_alias_groups_by_its_expression() {
    let s = ls();
    let q = StageQuery::parse(
        &["SELECT lower(name) AS k, count(*) AS n GROUP BY k ORDER BY k".to_string()],
        &[],
    )
    .unwrap();
    let c = q
        .compile(&s, FunctionRegistry::builtin(), PlatformSet::current())
        .unwrap();
    assert_eq!(c.schema.present_names(), ["k", "n"]);
}

#[test]
fn messages_quote_fragments_for_a_shell() {
    use gvnix_plan::shell_quote;
    assert_eq!(shell_quote("WHERE n > 1"), r#"'WHERE n > 1'"#);
    assert_eq!(
        shell_quote("WHERE lvl = 'ERROR'"),
        r#""WHERE lvl = 'ERROR'""#
    );
    assert_eq!(
        shell_quote(r#"WHERE "a" = 'b'"#),
        r#"'WHERE "a" = '\''b'\'''"#
    );
    assert_eq!(shell_quote("a\u{1b}[31m"), r"'a\u{1b}[31m'");
}

/// api-0.72: the buffering operators within a memory budget. Each query runs over enough
/// rows to pass the smallest budget many times, once with room to spare and once with
/// `SpillCfg::MIN_MEM`; the outputs must be identical and the second must have spilled.
mod budget {
    use super::*;
    use gvnix_plan::SpillCfg;

    fn many(n: u64) -> Vec<Vec<Value>> {
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        (0..n)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                vec![
                    Value::from(format!("f{}", x % 5000).as_str()),
                    Value::from(format!("d/{}", i % 37).as_str()),
                    Value::from(if x % 7 == 0 { "dir" } else { "file" }),
                    Value::U64(x % 100_000),
                    if x % 11 == 0 {
                        Value::Null
                    } else {
                        Value::from(format!("u{}", x % 13).as_str())
                    },
                ]
            })
            .collect()
    }

    fn run(
        sql: &str,
        mem: usize,
        input: &[Vec<Value>],
    ) -> (Vec<Vec<Value>>, gvnix_plan::SpillStats) {
        let c = compile(&[sql], &[]).unwrap_or_else(|e| panic!("{e}"));
        let mut ex = c.exec(Env::default()).with_spill(SpillCfg {
            backend: gvnix_plan::Backend::Spill,
            dir: std::env::temp_dir(),
            mem,
        });
        let mut out = Vec::new();
        for r in input {
            if !ex.push(r.clone(), &mut |row| {
                out.push(row);
                true
            }) {
                break;
            }
        }
        ex.finish(&mut |row| {
            out.push(row);
            true
        });
        assert!(ex.take_error().is_none());
        let st = ex.spill_stats();
        (out, st)
    }

    #[test]
    fn spilled_queries_give_the_same_rows() {
        let input = many(60_000);
        // (query, whether its state outgrows the smallest budget: 37 `dir` groups do not)
        for (sql, spills) in [
            ("SELECT name, size ORDER BY size, name", true),
            ("SELECT * ORDER BY owner DESC NULLS FIRST, size", true),
            (
                "SELECT name, size ORDER BY size DESC LIMIT 25 OFFSET 5",
                false,
            ),
            ("SELECT DISTINCT name, kind", true),
            ("SELECT DISTINCT name ORDER BY name", true),
            (
                "SELECT dir, count(*) AS n, sum(size) AS s, max(name) AS m GROUP BY dir ORDER BY dir",
                false,
            ),
            (
                "SELECT name, count(DISTINCT owner) AS o, sum(size) AS s GROUP BY name HAVING count(*) > 10 ORDER BY name",
                true,
            ),
            (
                "SELECT owner, avg(size) AS a GROUP BY owner ORDER BY owner",
                false,
            ),
        ] {
            let (want, st) = run(sql, 1 << 30, &input);
            assert_eq!(st.runs, 0, "{sql}: spilled with room to spare");
            let (got, st) = run(sql, SpillCfg::MIN_MEM, &input);
            assert_eq!(st.runs > 0, spills, "{sql}: {st:?}");
            assert_eq!(got.len(), want.len(), "{sql}");
            assert_eq!(got, want, "{sql}");
        }
    }

    /// A GROUP BY or DISTINCT without ORDER BY keeps its groups' first-seen order while it
    /// fits; once spilled, the groups that did not fit come after, in key order. Both have
    /// every group exactly once.
    #[test]
    fn spilled_groups_are_each_there_once() {
        let input = many(60_000);
        for sql in [
            "SELECT name, count(*) AS n GROUP BY name",
            "SELECT DISTINCT name",
        ] {
            let (mut want, _) = run(sql, 1 << 30, &input);
            let (mut got, st) = run(sql, SpillCfg::MIN_MEM, &input);
            assert!(st.runs > 0, "{sql}");
            let k = |r: &Vec<Value>| format!("{r:?}");
            want.sort_by_key(k);
            got.sort_by_key(k);
            assert_eq!(got, want, "{sql}");
        }
    }

    /// `ORDER BY … LIMIT k` keeps k rows, however many arrive.
    #[test]
    fn a_top_k_holds_k_rows() {
        let input = many(200_000);
        let (out, st) = run(
            "SELECT name, size ORDER BY size DESC LIMIT 10",
            1 << 30,
            &input,
        );
        assert_eq!(out.len(), 10);
        assert_eq!(st.runs, 0);
        assert!(st.peak_mem < 256 << 10, "{st:?}");
    }
}

/// api-0.76: `SELECT DISTINCT … ORDER BY` with output-column keys deduplicates before it
/// sorts; the rows and their order are those of sorting first (stable) and then keeping
/// each row's first occurrence.
#[test]
fn distinct_then_order_is_sort_then_distinct() {
    let input = budget_input();
    for (sql, cols, keys) in [
        (
            "SELECT DISTINCT kind, owner ORDER BY owner DESC, kind",
            vec![2usize, 4],
            vec![(1usize, true), (0, false)],
        ),
        (
            "SELECT DISTINCT name AS n ORDER BY n LIMIT 7",
            vec![0],
            vec![(0, false)],
        ),
    ] {
        let (_, got) = run_rows(&[sql], &[], input.clone());
        // reference: project, keep the first of each row in arrival order, stable sort
        let mut seen = std::collections::HashSet::new();
        let mut want: Vec<Vec<Value>> = Vec::new();
        for r in &input {
            let p: Vec<Value> = cols.iter().map(|&c| r[c].clone()).collect();
            if seen.insert(format!("{p:?}")) {
                want.push(p);
            }
        }
        want.sort_by(|a, b| {
            for &(k, desc) in &keys {
                let o = match (&a[k], &b[k]) {
                    (Value::Null, Value::Null) => std::cmp::Ordering::Equal,
                    // NULLs last ascending, first descending (the engine's default)
                    (Value::Null, _) => std::cmp::Ordering::Greater,
                    (_, Value::Null) => std::cmp::Ordering::Less,
                    (x, y) => format!("{x:?}").cmp(&format!("{y:?}")),
                };
                let o = if desc { o.reverse() } else { o };
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
            }
            std::cmp::Ordering::Equal
        });
        if sql.contains("LIMIT 7") {
            want.truncate(7);
        }
        assert_eq!(got, want, "{sql}");
    }
}

fn budget_input() -> Vec<Vec<Value>> {
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    (0..3000u64)
        .map(|i| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            vec![
                Value::from(format!("f{}", x % 50).as_str()),
                Value::from(format!("d/{}", i % 7).as_str()),
                Value::from(if x % 3 == 0 { "dir" } else { "file" }),
                Value::U64(x % 1000),
                if x % 5 == 0 {
                    Value::Null
                } else {
                    Value::from(format!("u{}", x % 4).as_str())
                },
            ]
        })
        .collect()
}
