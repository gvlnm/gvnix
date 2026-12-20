//! `PlanFragment`: GNU arguments expressed as plan operations (02 §4, 04 §2.2), and the
//! lowering helpers applets use (C3.6). `head -n 10` → `limit(10)`, `cut -f a,b` on rows
//! → `project_fields(["a", "b"])`, `grep x` → `filter_regex("line", "x")`, `wc -l` →
//! `aggregate_count()`, `ls` → `sort_within("dir", keys)`.
//!
//! A fragment says what the stage does to its input, not how; the core reads it for
//! pushdown (which fields the stage reads from upstream, [`PlanFragment::reads`]) and for
//! `explain`.

use crate::plan::{AggExpr, SortKey};
use gvnix_core::Value;
use gvnix_sql::ast::{BinOp, Expr, Pos};

/// The comparison of [`PlanFragment::filter_cmp`] (api-0.70).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Cmp {
    fn bin_op(self) -> BinOp {
        match self {
            Cmp::Eq => BinOp::Eq,
            Cmp::Ne => BinOp::Ne,
            Cmp::Lt => BinOp::Lt,
            Cmp::Le => BinOp::Le,
            Cmp::Gt => BinOp::Gt,
            Cmp::Ge => BinOp::Ge,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum PlanFragment {
    /// No plan operation (e.g. `cat` without flags: bytes passthrough).
    #[default]
    None,
    /// Behaviour not expressible as plan operations (e.g. `tr`).
    Opaque,
    /// The first `n` rows.
    Limit(u64),
    /// Only these fields of the input, in this order.
    Project(Vec<String>),
    /// The rows for which the condition holds.
    Filter(Expr),
    /// All rows, ordered.
    Sort(Vec<SortKey>),
    /// Rows ordered within each run of equal `group` values (`ls`: per directory).
    SortWithin { group: String, keys: Vec<SortKey> },
    /// One row per group of the input (no `group`: one row for the whole input).
    Aggregate {
        group: Vec<String>,
        aggs: Vec<AggExpr>,
    },
    /// These operations, in order.
    Seq(Vec<PlanFragment>),
}

impl PlanFragment {
    pub fn none() -> PlanFragment {
        PlanFragment::None
    }

    pub fn opaque() -> PlanFragment {
        PlanFragment::Opaque
    }

    pub fn limit(n: u64) -> PlanFragment {
        PlanFragment::Limit(n)
    }

    /// `cut -f name,size` on rows.
    pub fn project_fields<S: AsRef<str>>(fields: &[S]) -> PlanFragment {
        PlanFragment::Project(fields.iter().map(|f| f.as_ref().to_string()).collect())
    }

    /// `field REGEXP pattern` (`grep pattern` → `filter_regex("line", pattern)`).
    pub fn filter_regex(field: &str, pattern: &str) -> PlanFragment {
        PlanFragment::Filter(Expr::Regexp {
            expr: Box::new(Expr::field(field)),
            pattern: Box::new(Expr::Lit(Value::Str(pattern.into()), Pos::NONE)),
            negated: false,
            pos: Pos::NONE,
        })
    }

    /// `field = value`.
    pub fn filter_eq(field: &str, value: impl Into<Value>) -> PlanFragment {
        PlanFragment::Filter(Expr::binary(
            BinOp::Eq,
            Expr::field(field),
            Expr::Lit(value.into(), Pos::NONE),
        ))
    }

    /// `field <op> value`: a comparison with a constant (`du -t 1M` →
    /// `filter_cmp("size", Cmp::Ge, 1048576u64)`, `-t -1M` → `Cmp::Le`). The comparison is
    /// the query engine's: numbers by value, strings by bytes, Null never passes.
    pub fn filter_cmp(field: &str, op: Cmp, value: impl Into<Value>) -> PlanFragment {
        PlanFragment::Filter(Expr::binary(
            op.bin_op(),
            Expr::field(field),
            Expr::Lit(value.into(), Pos::NONE),
        ))
    }

    /// `count(*)` of the whole input (`wc -l` on one structured input).
    pub fn aggregate_count() -> PlanFragment {
        PlanFragment::Aggregate {
            group: vec![],
            aggs: vec![AggExpr::count()],
        }
    }

    pub fn sort(keys: Vec<SortKey>) -> PlanFragment {
        PlanFragment::Sort(keys)
    }

    /// Ordered within each group (`ls`: `sort_within("dir", [name asc])`).
    pub fn sort_within(group: &str, keys: Vec<SortKey>) -> PlanFragment {
        PlanFragment::SortWithin {
            group: group.into(),
            keys,
        }
    }

    /// `self`, then `next` (a `None` side disappears).
    pub fn then(self, next: PlanFragment) -> PlanFragment {
        match (self, next) {
            (PlanFragment::None, n) => n,
            (s, PlanFragment::None) => s,
            (PlanFragment::Seq(mut a), PlanFragment::Seq(b)) => {
                a.extend(b);
                PlanFragment::Seq(a)
            }
            (PlanFragment::Seq(mut a), n) => {
                a.push(n);
                PlanFragment::Seq(a)
            }
            (s, n) => PlanFragment::Seq(vec![s, n]),
        }
    }

    /// Whether the operation works on fields of rows (a projection, a filter, a sort, an
    /// aggregate), so that a stage lowering to it wants its input as rows. `None`,
    /// `Opaque` and `Limit` work on text as well (`ls -l | head` stays GNU text).
    pub fn reads_fields(&self) -> bool {
        match self {
            PlanFragment::None | PlanFragment::Opaque | PlanFragment::Limit(_) => false,
            PlanFragment::Project(_)
            | PlanFragment::Filter(_)
            | PlanFragment::Sort(_)
            | PlanFragment::SortWithin { .. } => true,
            // `count(*)` of the whole input names no field: `wc -l` counts the producer's
            // text lines, as GNU's (`ls -R | wc -l` counts the headers too)
            PlanFragment::Aggregate { group, aggs } => {
                !group.is_empty() || aggs.iter().any(|a| !a.args.is_empty())
            }
            PlanFragment::Seq(v) => v.iter().any(PlanFragment::reads_fields),
        }
    }

    /// The fields this stage reads from its input, given what downstream needs from it.
    pub fn reads(&self, downstream: &Need) -> Need {
        match self {
            PlanFragment::None | PlanFragment::Opaque => Need::All,
            PlanFragment::Limit(_) => downstream.clone(),
            PlanFragment::Project(fs) => Need::Fields(fs.clone()),
            PlanFragment::Filter(e) => downstream.with(&e.fields()),
            PlanFragment::Sort(keys) => {
                let fs: Vec<String> = keys.iter().flat_map(|k| k.expr.fields()).collect();
                downstream.with(&fs)
            }
            PlanFragment::SortWithin { group, keys } => {
                let mut fs = vec![group.clone()];
                fs.extend(keys.iter().flat_map(|k| k.expr.fields()));
                downstream.with(&fs)
            }
            PlanFragment::Aggregate { group, aggs } => {
                let mut fs = group.clone();
                fs.extend(
                    aggs.iter()
                        .flat_map(|a| a.args.iter().flat_map(Expr::fields)),
                );
                Need::Fields(dedup(fs))
            }
            PlanFragment::Seq(v) => v.iter().rev().fold(downstream.clone(), |d, f| f.reads(&d)),
        }
    }
}

fn dedup(v: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(v.len());
    for s in v {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// Which fields of a stage's output something downstream reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Need {
    /// Everything the stage's arguments make present (rendered text reads all of it).
    All,
    /// The fields the arguments make present, plus these.
    AllPlus(Vec<String>),
    /// Exactly these fields.
    Fields(Vec<String>),
}

impl Need {
    /// Also needs `extra`.
    pub fn with(&self, extra: &[String]) -> Need {
        match self {
            Need::All if extra.is_empty() => Need::All,
            Need::All => Need::AllPlus(dedup(extra.to_vec())),
            Need::AllPlus(v) => {
                let mut v = v.clone();
                v.extend_from_slice(extra);
                Need::AllPlus(dedup(v))
            }
            Need::Fields(v) => {
                let mut v = v.clone();
                v.extend_from_slice(extra);
                Need::Fields(dedup(v))
            }
        }
    }

    /// `Requirements::fields` for the producer: `None` = what its arguments make present.
    /// `present` is that set (from a first `describe` with no requirements).
    pub fn fields(&self, present: &[&str]) -> Option<Vec<String>> {
        match self {
            Need::All => None,
            Need::AllPlus(extra) => {
                let mut v: Vec<String> = present.iter().map(|s| s.to_string()).collect();
                v.extend(extra.iter().cloned());
                Some(dedup(v))
            }
            Need::Fields(v) => Some(v.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn helpers_build_the_documented_operations() {
        assert_eq!(PlanFragment::limit(5), PlanFragment::Limit(5));
        assert_eq!(
            PlanFragment::project_fields(&["name", "size"]),
            PlanFragment::Project(s(&["name", "size"]))
        );
        let PlanFragment::Filter(e) = PlanFragment::filter_regex("line", "x") else {
            panic!()
        };
        assert_eq!(e.to_string(), "line REGEXP 'x'");
        let PlanFragment::Filter(e) = PlanFragment::filter_eq("kind", "dir") else {
            panic!()
        };
        assert_eq!(e.to_string(), "kind = 'dir'");
        for (op, sym) in [
            (Cmp::Eq, "="),
            (Cmp::Ne, "<>"),
            (Cmp::Lt, "<"),
            (Cmp::Le, "<="),
            (Cmp::Gt, ">"),
            (Cmp::Ge, ">="),
        ] {
            let PlanFragment::Filter(e) = PlanFragment::filter_cmp("size", op, 1024u64) else {
                panic!()
            };
            assert_eq!(e.to_string(), format!("size {sym} 1024"));
        }
        assert_eq!(
            PlanFragment::aggregate_count(),
            PlanFragment::Aggregate {
                group: vec![],
                aggs: vec![AggExpr::count()]
            }
        );
    }

    #[test]
    fn then_flattens() {
        let f = PlanFragment::none()
            .then(PlanFragment::filter_eq("a", 1i64))
            .then(PlanFragment::limit(3))
            .then(PlanFragment::None);
        assert!(matches!(&f, PlanFragment::Seq(v) if v.len() == 2));
        assert_eq!(
            PlanFragment::None.then(PlanFragment::limit(1)),
            PlanFragment::limit(1)
        );
    }

    #[test]
    fn what_a_stage_reads_from_upstream() {
        let all = Need::All;
        assert_eq!(
            PlanFragment::Opaque.reads(&Need::Fields(s(&["a"]))),
            Need::All
        );
        assert_eq!(
            PlanFragment::limit(3).reads(&Need::Fields(s(&["a"]))),
            Need::Fields(s(&["a"]))
        );
        assert_eq!(
            PlanFragment::project_fields(&["name", "size"]).reads(&all),
            Need::Fields(s(&["name", "size"]))
        );
        assert_eq!(
            PlanFragment::filter_regex("line", "x").reads(&all),
            Need::AllPlus(s(&["line"]))
        );
        assert_eq!(
            PlanFragment::filter_eq("kind", "dir").reads(&Need::Fields(s(&["name"]))),
            Need::Fields(s(&["name", "kind"]))
        );
        assert_eq!(
            PlanFragment::aggregate_count().reads(&all),
            Need::Fields(vec![])
        );
        assert_eq!(
            PlanFragment::sort_within("dir", vec![SortKey::desc("size")])
                .reads(&Need::Fields(s(&["name"]))),
            Need::Fields(s(&["name", "dir", "size"]))
        );
        // a sequence reads backwards: the project decides, then the filter adds its field
        let seq =
            PlanFragment::filter_eq("kind", "file").then(PlanFragment::project_fields(&["name"]));
        assert_eq!(seq.reads(&all), Need::Fields(s(&["name", "kind"])));
    }

    #[test]
    fn which_operations_read_fields() {
        assert!(!PlanFragment::None.reads_fields());
        assert!(!PlanFragment::Opaque.reads_fields());
        assert!(!PlanFragment::limit(3).reads_fields());
        assert!(PlanFragment::project_fields(&["a"]).reads_fields());
        assert!(
            !PlanFragment::aggregate_count().reads_fields(),
            "count(*) names no field"
        );
        assert!(
            PlanFragment::Aggregate {
                group: vec!["kind".into()],
                aggs: vec![AggExpr::count()]
            }
            .reads_fields()
        );
        assert!(
            PlanFragment::limit(1)
                .then(PlanFragment::filter_eq("a", 1i64))
                .reads_fields()
        );
    }

    #[test]
    fn need_to_requirements() {
        assert_eq!(Need::All.fields(&["a"]), None);
        assert_eq!(
            Need::AllPlus(s(&["size"])).fields(&["name", "size"]),
            Some(s(&["name", "size"]))
        );
        assert_eq!(Need::Fields(s(&["x"])).fields(&["name"]), Some(s(&["x"])));
    }

    #[test]
    fn serde_round_trip() {
        let f = PlanFragment::sort_within("dir", vec![SortKey::asc("name").reversed()])
            .then(PlanFragment::filter_regex("name", "^a"));
        let j = serde_json::to_string(&f).unwrap();
        assert_eq!(serde_json::from_str::<PlanFragment>(&j).unwrap(), f);
    }
}
