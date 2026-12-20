//! The logical plan (02 §4, C3.1). Serializable from day one (F6 distribution).

use gvnix_core::Schema;
use gvnix_sql::Expr;
use std::sync::Arc;

/// An applet in a plan: its name and version (the arguments are the node's).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AppletRef {
    pub name: String,
    pub version: String,
}

/// One output column of a `Project`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjItem {
    pub expr: Expr,
    /// The output field name.
    pub name: String,
}

/// One sort key.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SortKey {
    pub expr: Expr,
    pub desc: bool,
    /// Unknown values first (default: last for ascending, first for descending).
    pub nulls_first: bool,
}

impl SortKey {
    pub fn asc(field: &str) -> SortKey {
        SortKey {
            expr: Expr::field(field),
            desc: false,
            nulls_first: false,
        }
    }

    pub fn desc(field: &str) -> SortKey {
        SortKey {
            expr: Expr::field(field),
            desc: true,
            nulls_first: true,
        }
    }

    /// The same key in the other direction (`ls -r`).
    pub fn reversed(mut self) -> SortKey {
        self.desc = !self.desc;
        self.nulls_first = !self.nulls_first;
        self
    }
}

/// One aggregate of an `Aggregate` node: `func(args)` named `name`.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AggExpr {
    pub func: String,
    pub args: Vec<Expr>,
    /// `count(*)`
    pub star: bool,
    pub distinct: bool,
    pub name: String,
}

impl AggExpr {
    /// `count(*)` named `count` (02 §4: `wc -l` → `Aggregate(count)`).
    pub fn count() -> AggExpr {
        AggExpr {
            func: "count".into(),
            args: vec![],
            star: true,
            distinct: false,
            name: "count".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RouteMode {
    /// The first matching rule wins (02 §6).
    First,
}

/// A routing rule (`--out_<Port>=<cond>`, `--err_<Port>=<cond>`; M4).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RouteRule {
    pub port: String,
    pub cond: Expr,
    /// Matches error records (`--err_*`).
    pub err: bool,
}

/// The logical plan.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum LogicalPlan {
    /// A source applet.
    Scan {
        applet: AppletRef,
        /// The applet's arguments as bytes (file names need not be UTF-8).
        args: Vec<Vec<u8>>,
        schema: Arc<Schema>,
    },
    /// An applet that transforms its inputs in ways the plan cannot express.
    Applet {
        input: Vec<LogicalPlan>,
        applet: AppletRef,
        args: Vec<Vec<u8>>,
        schema: Arc<Schema>,
    },
    Filter {
        input: Box<LogicalPlan>,
        pred: Expr,
    },
    Project {
        input: Box<LogicalPlan>,
        cols: Vec<ProjItem>,
    },
    Sort {
        input: Box<LogicalPlan>,
        keys: Vec<SortKey>,
        stable: bool,
    },
    Limit {
        input: Box<LogicalPlan>,
        /// `None`: no limit (an `OFFSET` alone).
        n: Option<u64>,
        offset: u64,
    },
    Aggregate {
        input: Box<LogicalPlan>,
        group: Vec<Expr>,
        aggs: Vec<AggExpr>,
    },
    /// `SELECT DISTINCT`: the first of each set of equal rows.
    Distinct {
        input: Box<LogicalPlan>,
    },
    Route {
        input: Box<LogicalPlan>,
        mode: RouteMode,
        rules: Vec<RouteRule>,
        default_out: String,
        default_err: String,
    },
}

impl LogicalPlan {
    /// The node this one reads from (the first input for an `Applet`).
    pub fn input(&self) -> Option<&LogicalPlan> {
        match self {
            LogicalPlan::Scan { .. } => None,
            LogicalPlan::Applet { input, .. } => input.first(),
            LogicalPlan::Filter { input, .. }
            | LogicalPlan::Project { input, .. }
            | LogicalPlan::Sort { input, .. }
            | LogicalPlan::Limit { input, .. }
            | LogicalPlan::Aggregate { input, .. }
            | LogicalPlan::Distinct { input }
            | LogicalPlan::Route { input, .. } => Some(input),
        }
    }

    /// The node's name, for `explain` (M4) and messages.
    pub fn name(&self) -> &'static str {
        match self {
            LogicalPlan::Scan { .. } => "Scan",
            LogicalPlan::Applet { .. } => "Applet",
            LogicalPlan::Filter { .. } => "Filter",
            LogicalPlan::Project { .. } => "Project",
            LogicalPlan::Sort { .. } => "Sort",
            LogicalPlan::Limit { .. } => "Limit",
            LogicalPlan::Aggregate { .. } => "Aggregate",
            LogicalPlan::Distinct { .. } => "Distinct",
            LogicalPlan::Route { .. } => "Route",
        }
    }

    /// Node names from the source up (`Scan, Filter, Sort, Project, Limit`).
    pub fn chain(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        let mut cur = Some(self);
        while let Some(p) = cur {
            v.push(p.name());
            cur = p.input();
        }
        v.reverse();
        v
    }
}
