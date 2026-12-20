//! The logical plan (02 §4, C3.1/C3.2/C3.6/C3.9):
//!
//! - [`LogicalPlan`]: the serializable plan.
//! - [`PlanFragment`]: GNU arguments as plan operations (what `describe()` returns), with
//!   the lowering helpers applets use, and [`PlanFragment::reads`] for pushdown.
//! - [`StageQuery`]: a stage's `--sql` fragments and `--select`, planned over its output
//!   schema ([`StageQuery::need`] is what to push into the producer) and compiled to an
//!   [`Exec`] over rows.
//! - [`EarlyFilter`]: the `WHERE` terms a stage may test before its expensive work
//!   (predicate pushdown).
//! - [`Graph`]: the stage graph, and which of its edges must be spill edges (diamonds).

mod early;
mod exec;
mod fragment;
mod graph;
mod plan;
mod query;
mod route;

pub use early::{EarlyFilter, EarlyRow, SqlKind, conjuncts};
pub use exec::Exec;
pub use fragment::{Cmp, Need, PlanFragment};
pub use graph::{Diamond, EdgeId, EdgeKind, Graph, GraphEdge};
pub use gvnix_store::{Backend, StoreCfg, StoreStats};
pub use plan::{AggExpr, AppletRef, LogicalPlan, ProjItem, RouteMode, RouteRule, SortKey};
pub use query::{Compiled, Origin, QueryError, StageQuery, shell_quote};
pub use route::{RouteCond, Router};
/// The api-0.72 names (F16 moved the store to `gvnix-store`).
pub type SpillCfg = StoreCfg;
pub type SpillStats = StoreStats;
