//! A stage's `--sql` fragments and `--select` (02 §4 order: GNU arguments → each `--sql`
//! in command-line order → `--select` → routing), planned over the stage's output schema
//! and compiled to row operators.
//!
//! One fragment becomes, in this order: `Filter` (WHERE) → `Aggregate` → `Filter`
//! (HAVING) → `Sort` → `Project` → `Distinct` → `Limit`. `ORDER BY` sees the input fields
//! and the select list's aliases and positions; with aggregation it sees the group keys
//! and aggregates.

use crate::exec::{Exec, Op};
use crate::fragment::Need;
use crate::plan::{AggExpr, LogicalPlan, ProjItem, SortKey};
use gvnix_core::{FieldCost, FieldDef, PlatformSet, Schema, SchemaId, Value};
use gvnix_sql::ast::{Expr, OrderItem, Pos, Query, SelectItem};
use gvnix_sql::{FunctionRegistry, Scope, SqlError, bind, bind_predicate, parse_fragment};
use std::borrow::Cow;
use std::sync::Arc;

/// Where a query came from, for messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Sql(String),
    Select(String),
    /// A route rule: its flag (`--out_Big`, `--err_Perm+`) and condition.
    Route(String, String),
}

impl std::fmt::Display for Origin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Origin::Sql(s) => write!(f, "--sql {}", shell_quote(s)),
            Origin::Select(s) => write!(f, "--select {}", shell_quote(s)),
            Origin::Route(flag, c) => write!(f, "{flag}={}", shell_quote(c)),
        }
    }
}

/// `s` quoted so it can be pasted back into a shell: `'…'`, or `"…"` when it holds a single
/// quote and nothing a shell expands inside double quotes, else `'…'\''…'`. Control
/// characters are shown as `\u{…}` (messages escape what they quote, 02 §13.2).
pub fn shell_quote(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| {
            if c.is_control() && c != '\t' && c != '\n' {
                format!("\\u{{{:x}}}", c as u32)
            } else {
                c.to_string()
            }
        })
        .collect();
    if !s.contains('\'') {
        format!("'{s}'")
    } else if !s.contains(['"', '$', '`', '\\', '!']) {
        format!("\"{s}\"")
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// A planning error in one fragment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryError {
    pub origin: Origin,
    pub err: SqlError,
}

impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.origin, self.err)
    }
}

impl std::error::Error for QueryError {}

/// The parsed `--sql`/`--select` options of one stage.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StageQuery {
    pub parts: Vec<(Origin, Query)>,
}

fn qerr(origin: &Origin, message: impl Into<String>, pos: Pos) -> QueryError {
    QueryError {
        origin: origin.clone(),
        err: SqlError {
            message: message.into(),
            pos,
        },
    }
}

impl StageQuery {
    /// Parses each `--sql` fragment, then each `--select` list.
    pub fn parse(sql: &[String], select: &[String]) -> Result<StageQuery, QueryError> {
        let mut parts = Vec::new();
        for s in sql {
            let o = Origin::Sql(s.clone());
            let q = parse_fragment(s).map_err(|err| QueryError {
                origin: o.clone(),
                err,
            })?;
            parts.push((o, q));
        }
        for s in select {
            let o = Origin::Select(s.clone());
            if s.trim().is_empty() {
                return Err(qerr(&o, "no fields", Pos::NONE));
            }
            let mut q = parse_fragment(&format!("SELECT {s}")).map_err(|mut err| {
                // positions are in `SELECT <list>`: make them positions in the list
                if err.pos.line == 1 && err.pos.col > 7 {
                    err.pos.col -= 7;
                }
                QueryError {
                    origin: o.clone(),
                    err,
                }
            })?;
            let only_fields = q.filter.is_none()
                && q.group_by.is_empty()
                && q.order_by.is_empty()
                && q.limit.is_none()
                && q.offset == 0
                && !q.distinct
                && q.select.as_ref().is_some_and(|items| {
                    items.iter().all(|i| {
                        matches!(
                            i,
                            SelectItem::Expr {
                                expr: Expr::Field { .. },
                                ..
                            }
                        )
                    })
                });
            if !only_fields {
                return Err(qerr(
                    &o,
                    "--select takes field names, each optionally 'AS name' (use --sql for expressions)",
                    Pos::NONE,
                ));
            }
            q.source = s.clone();
            parts.push((o, q));
        }
        Ok(StageQuery { parts })
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// The first part that needs the whole input before it can write a row: `ORDER BY`,
    /// `GROUP BY`/`HAVING` or an aggregate (api-0.38). On a stage whose output never ends
    /// (`tail -f`, `AppletImpl::unbounded`) that is a plan-time error, until windowing
    /// exists (02 §13.2). `LIMIT`, `WHERE`, `SELECT` and `DISTINCT` stream.
    pub fn whole_input(&self, registry: &FunctionRegistry) -> Option<(&Origin, &'static str)> {
        fn agg(e: &Expr, r: &FunctionRegistry) -> bool {
            matches!(e, Expr::Call { name, .. } if r.is_aggregate(name))
                || e.children().into_iter().any(|c| agg(c, r))
        }
        self.parts.iter().find_map(|(o, q)| {
            let items_agg = q.select.iter().flatten().any(|i| match i {
                SelectItem::Expr { expr, .. } => agg(expr, registry),
                _ => false,
            });
            let what = if !q.order_by.is_empty() {
                "ORDER BY"
            } else if !q.group_by.is_empty() || q.having.is_some() {
                "GROUP BY"
            } else if items_agg {
                "an aggregate"
            } else {
                return None;
            };
            Some((o, what))
        })
    }

    /// Whether the result keeps the producer's schema (so its text formatter still
    /// renders it): no part selects, aggregates or removes duplicates.
    pub fn keeps_schema(&self) -> bool {
        self.parts.iter().all(|(_, q)| q.keeps_schema())
    }

    /// What the first part reads from the producer (pushdown, 02 §4).
    pub fn need(&self) -> Need {
        let Some((_, q)) = self.parts.first() else {
            return Need::All;
        };
        let (mut fields, star) = part_fields(q);
        if !star {
            return Need::Fields(fields);
        }
        // A part that keeps every field (`WHERE …`, `ORDER BY …`) hands the next part the
        // producer's own fields, so what that part reads is the producer's to compute too
        // (`--sql "WHERE kind = 'file'" --select name,size`).
        let mut keeps = q.group_by.is_empty();
        for (_, next) in &self.parts[1..] {
            if !keeps {
                break;
            }
            let (f, s) = part_fields(next);
            for x in f {
                if !fields.contains(&x) {
                    fields.push(x);
                }
            }
            keeps = s && next.group_by.is_empty();
        }
        Need::All.with(&fields)
    }

    /// Plans and compiles every part over `input` (the producer's described schema).
    pub fn compile(
        &self,
        input: &Arc<Schema>,
        registry: &FunctionRegistry,
        platform: PlatformSet,
    ) -> Result<Compiled, QueryError> {
        let mut schema = input.clone();
        let mut plan = LogicalPlan::Applet {
            input: vec![],
            applet: crate::plan::AppletRef {
                name: input.id.applet.to_string(),
                version: input.id.version.to_string(),
            },
            args: vec![],
            schema: input.clone(),
        };
        let mut ops = Vec::new();
        for (origin, q) in &self.parts {
            let cx = Cx {
                origin,
                registry,
                platform,
            };
            let q = &group_by_aliases(q, &schema);
            let (p, s) = cx.query(q, plan, &schema, &mut ops)?;
            plan = p;
            schema = s;
        }
        Ok(Compiled {
            plan,
            schema,
            keeps_schema: self.keeps_schema(),
            ops,
        })
    }
}

/// A stage's queries, compiled.
#[derive(Clone)]
pub struct Compiled {
    /// The plan above the producer (an `Applet` node standing for it).
    pub plan: LogicalPlan,
    /// The schema of the result.
    pub schema: Arc<Schema>,
    /// The result is the producer's schema (render it with the producer's formatter).
    pub keeps_schema: bool,
    ops: Vec<Op>,
}

impl std::fmt::Debug for Compiled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Compiled")
            .field("plan", &self.plan.chain())
            .field("schema", &self.schema.id)
            .finish()
    }
}

impl Compiled {
    /// A fresh executor (its own sort buffers and group tables).
    pub fn exec(&self, env: gvnix_sql::Env) -> Exec {
        Exec::new(self.ops.clone(), env)
    }
}

struct Cx<'a> {
    origin: &'a Origin,
    registry: &'a FunctionRegistry,
    platform: PlatformSet,
}

/// Hidden names of the aggregate node's output columns (no one can type them unquoted).
fn group_name(i: usize) -> String {
    format!("\u{1}g{i}")
}
fn agg_name(i: usize) -> String {
    format!("\u{1}a{i}")
}

fn derived(fields: Vec<FieldDef>) -> Arc<Schema> {
    Arc::new(Schema::new(SchemaId::new("gvnix.query", "1"), fields))
}

impl Cx<'_> {
    fn err(&self, e: SqlError) -> QueryError {
        QueryError {
            origin: self.origin.clone(),
            err: e,
        }
    }

    fn scope<'s>(&'s self, schema: &'s Schema) -> Scope<'s> {
        Scope {
            schema,
            registry: self.registry,
            platform: self.platform,
        }
    }

    /// The select list with `*` expanded to the present fields, in schema order.
    fn items(&self, q: &Query, schema: &Schema) -> Vec<(Expr, String)> {
        let star = || {
            schema
                .present_names()
                .into_iter()
                .map(|n| (Expr::field(n), n.to_string()))
                .collect::<Vec<_>>()
        };
        match &q.select {
            None => star(),
            Some(items) => items
                .iter()
                .flat_map(|i| match i {
                    SelectItem::Wildcard => star(),
                    SelectItem::Expr { expr, .. } => {
                        vec![(expr.clone(), i.name().unwrap_or_default())]
                    }
                })
                .collect(),
        }
    }

    /// `ORDER BY` keys resolved: a position or an alias names a select item.
    fn order_exprs(
        &self,
        q: &Query,
        items: &[(Expr, String)],
    ) -> Result<Vec<OrderItem>, QueryError> {
        let aliases: Vec<&str> = q
            .select
            .iter()
            .flatten()
            .filter_map(|i| match i {
                SelectItem::Expr { alias: Some(a), .. } => Some(a.as_str()),
                _ => None,
            })
            .collect();
        q.order_by
            .iter()
            .map(|o| {
                let expr = match &o.expr {
                    Expr::Lit(Value::I64(k), pos) => {
                        let k = *k;
                        if k < 1 || k as usize > items.len() {
                            return Err(qerr(
                                self.origin,
                                format!(
                                    "ORDER BY position {k} is not in the select list (1 to {})",
                                    items.len()
                                ),
                                *pos,
                            ));
                        }
                        items[k as usize - 1].0.clone()
                    }
                    Expr::Field {
                        path,
                        quoted: false,
                        ..
                    } if aliases.contains(&path.as_str()) => items
                        .iter()
                        .find(|(_, n)| n == path)
                        .map(|(e, _)| e.clone())
                        .unwrap_or_else(|| o.expr.clone()),
                    e => e.clone(),
                };
                Ok(OrderItem {
                    expr,
                    desc: o.desc,
                    nulls_first: o.nulls_first,
                })
            })
            .collect()
    }

    fn query(
        &self,
        q: &Query,
        input: LogicalPlan,
        schema: &Arc<Schema>,
        ops: &mut Vec<Op>,
    ) -> Result<(LogicalPlan, Arc<Schema>), QueryError> {
        let mut plan = input;
        let mut cur = schema.clone();
        if let Some(w) = &q.filter {
            let b = bind_predicate(w, &self.scope(&cur)).map_err(|e| self.err(e))?;
            ops.push(Op::filter(b));
            plan = LogicalPlan::Filter {
                input: Box::new(plan),
                pred: w.clone(),
            };
        }
        let items = self.items(q, &cur);
        let order = self.order_exprs(q, &items)?;
        let aggregating = !q.group_by.is_empty()
            || q.having.is_some()
            || items.iter().any(|(e, _)| self.has_agg(e))
            || order.iter().any(|o| self.has_agg(&o.expr));
        let (items, order) = if aggregating {
            if matches!(&q.select, Some(v) if v.contains(&SelectItem::Wildcard))
                || q.select.is_none()
            {
                return Err(qerr(
                    self.origin,
                    "SELECT * cannot be combined with GROUP BY or aggregates: name the fields",
                    Pos::NONE,
                ));
            }
            let (p, s, items, order) = self.aggregate(q, plan, &cur, items, order, ops)?;
            plan = p;
            cur = s;
            (items, order)
        } else {
            (items, order)
        };
        // The sort is pushed with the projection after it (api-0.72): it stores the
        // projected row, not the input row, and with `LIMIT` (and no `DISTINCT` between)
        // it keeps only the first `limit + offset` rows.
        let mut pending_sort = None;
        let projects_now = !q.keeps_schema() || aggregating;
        // api-0.76: `SELECT DISTINCT … ORDER BY` whose keys are all output columns (what
        // standard SQL requires) deduplicates first and sorts the distinct rows, as `sort
        // -u` does: `find --sql "SELECT DISTINCT name ORDER BY name"` sorted 200 000 rows
        // to keep 2 300. Same rows, same order (equal rows are interchangeable, and the
        // stable sort keeps first arrivals in order either way).
        let late_keys: Option<Vec<(usize, bool, bool)>> =
            if q.distinct && projects_now && !order.is_empty() {
                order
                    .iter()
                    .map(|o| {
                        let k = o.expr.to_string();
                        items
                            .iter()
                            .position(|(e, _)| e.to_string() == k)
                            .map(|i| (i, o.desc, o.nulls_first()))
                    })
                    .collect()
            } else {
                None
            };
        let limit_after = q
            .limit
            .map(|n| usize::try_from(n.saturating_add(q.offset)).unwrap_or(usize::MAX));
        let sort_limit = if q.distinct { None } else { limit_after };
        if !order.is_empty() && late_keys.is_none() {
            let scope = self.scope(&cur);
            let mut keys = Vec::with_capacity(order.len());
            let mut plan_keys = Vec::with_capacity(order.len());
            for o in &order {
                let b = bind(&o.expr, &scope).map_err(|e| self.err(e))?;
                keys.push((b.expr, o.desc, o.nulls_first()));
                plan_keys.push(SortKey {
                    expr: o.expr.clone(),
                    desc: o.desc,
                    nulls_first: o.nulls_first(),
                });
            }
            pending_sort = Some(keys);
            plan = LogicalPlan::Sort {
                input: Box::new(plan),
                keys: plan_keys,
                stable: true,
            };
        }
        let projects = !q.keeps_schema() || aggregating;
        if projects {
            let scope = self.scope(&cur);
            let mut exprs = Vec::with_capacity(items.len());
            let mut fields: Vec<FieldDef> = Vec::with_capacity(items.len());
            let mut cols = Vec::with_capacity(items.len());
            for (e, name) in &items {
                if fields.iter().any(|f| *f.path == **name) {
                    return Err(qerr(
                        self.origin,
                        format!("the output has two fields named '{name}' (use AS to rename one)"),
                        e.pos(),
                    ));
                }
                let b = bind(e, &scope).map_err(|err| self.err(err))?;
                let def = match &b.expr {
                    gvnix_sql::BExpr::Field(id)
                        if !cur.fields[*id as usize].path.starts_with('\u{1}') =>
                    {
                        let mut d = cur.fields[*id as usize].clone();
                        d.path = name.as_str().into();
                        d
                    }
                    gvnix_sql::BExpr::Field(id) => {
                        let mut d = cur.fields[*id as usize].clone();
                        d.path = name.as_str().into();
                        d.doc = Cow::Owned(e.to_string());
                        d
                    }
                    _ => FieldDef {
                        path: name.as_str().into(),
                        ty: b.ty.logical(),
                        doc: Cow::Owned(e.to_string()),
                        platforms: PlatformSet::ALL,
                        cost: FieldCost::Free,
                        keys: None,
                    },
                };
                fields.push(def);
                exprs.push(b.expr);
                cols.push(ProjItem {
                    expr: e.clone(),
                    name: name.clone(),
                });
            }
            match pending_sort.take() {
                Some(keys) => ops.push(Op::sort(keys, Some(exprs), sort_limit)),
                None => ops.push(Op::project(exprs)),
            }
            plan = LogicalPlan::Project {
                input: Box::new(plan),
                cols,
            };
            cur = derived(fields);
        }
        if let Some(keys) = pending_sort.take() {
            ops.push(Op::sort(keys, None, sort_limit));
        }
        if q.distinct {
            ops.push(Op::distinct());
            plan = LogicalPlan::Distinct {
                input: Box::new(plan),
            };
        }
        if let Some(keys) = late_keys {
            let bound: Vec<(gvnix_sql::BExpr, bool, bool)> = keys
                .iter()
                .map(|&(i, d, n)| (gvnix_sql::BExpr::Field(i as u32), d, n))
                .collect();
            ops.push(Op::sort(bound, None, limit_after));
            plan = LogicalPlan::Sort {
                input: Box::new(plan),
                keys: order
                    .iter()
                    .map(|o| SortKey {
                        expr: o.expr.clone(),
                        desc: o.desc,
                        nulls_first: o.nulls_first(),
                    })
                    .collect(),
                stable: true,
            };
        }
        if q.limit.is_some() || q.offset > 0 {
            ops.push(Op::limit(q.limit, q.offset));
            plan = LogicalPlan::Limit {
                input: Box::new(plan),
                n: q.limit,
                offset: q.offset,
            };
        }
        Ok((plan, cur))
    }

    fn has_agg(&self, e: &Expr) -> bool {
        if let Expr::Call { name, .. } = e
            && self.registry.is_aggregate(name)
        {
            return true;
        }
        e.children().into_iter().any(|c| self.has_agg(c))
    }

    /// The `Aggregate` node, then `HAVING`; returns the select items and order keys
    /// rewritten over the aggregate's output.
    #[allow(clippy::type_complexity)]
    fn aggregate(
        &self,
        q: &Query,
        input: LogicalPlan,
        schema: &Arc<Schema>,
        items: Vec<(Expr, String)>,
        order: Vec<OrderItem>,
        ops: &mut Vec<Op>,
    ) -> Result<
        (
            LogicalPlan,
            Arc<Schema>,
            Vec<(Expr, String)>,
            Vec<OrderItem>,
        ),
        QueryError,
    > {
        let scope = self.scope(schema);
        // aggregate calls, deduplicated by text, in first-use order
        let mut calls: Vec<Expr> = Vec::new();
        let mut collect = |e: &Expr| self.collect_aggs(e, &mut calls);
        for (e, _) in &items {
            collect(e)?;
        }
        if let Some(h) = &q.having {
            collect(h)?;
        }
        for o in &order {
            collect(&o.expr)?;
        }
        let mut fields = Vec::new();
        let mut key_exprs = Vec::new();
        for (i, g) in q.group_by.iter().enumerate() {
            if self.has_agg(g) {
                return Err(qerr(
                    self.origin,
                    "GROUP BY cannot contain an aggregate",
                    g.pos(),
                ));
            }
            let b = bind(g, &scope).map_err(|e| self.err(e))?;
            let def = match &b.expr {
                gvnix_sql::BExpr::Field(id) => {
                    let mut d = schema.fields[*id as usize].clone();
                    d.path = group_name(i).into();
                    d
                }
                _ => FieldDef {
                    path: group_name(i).into(),
                    ty: b.ty.logical(),
                    doc: Cow::Owned(g.to_string()),
                    platforms: PlatformSet::ALL,
                    cost: FieldCost::Free,
                    keys: None,
                },
            };
            fields.push(def);
            key_exprs.push(b.expr);
        }
        let mut aggs = Vec::new();
        let mut plan_aggs = Vec::new();
        for (j, c) in calls.iter().enumerate() {
            let Expr::Call {
                name,
                args,
                star,
                distinct,
                pos,
            } = c
            else {
                continue;
            };
            let f = self
                .registry
                .aggregate(name)
                .ok_or_else(|| qerr(self.origin, format!("{name}() is not an aggregate"), *pos))?;
            let mut bargs = Vec::with_capacity(args.len());
            let mut tys = Vec::with_capacity(args.len());
            for a in args {
                let b = bind(a, &scope).map_err(|e| self.err(e))?;
                tys.push(b.ty);
                bargs.push(b.expr);
            }
            let ty = f
                .check(&tys, *star)
                .map_err(|m| qerr(self.origin, m, *pos))?;
            if *distinct && *star {
                return Err(qerr(
                    self.origin,
                    "count(DISTINCT *) is not supported",
                    *pos,
                ));
            }
            fields.push(FieldDef {
                path: agg_name(j).into(),
                ty: ty.logical(),
                doc: Cow::Owned(c.to_string()),
                platforms: PlatformSet::ALL,
                cost: FieldCost::Free,
                keys: None,
            });
            aggs.push((f.clone(), bargs, *distinct));
            plan_aggs.push(AggExpr {
                func: name.clone(),
                args: args.clone(),
                star: *star,
                distinct: *distinct,
                name: c.to_string(),
            });
        }
        ops.push(Op::aggregate(key_exprs, aggs, q.group_by.is_empty()));
        let out = Arc::new(Schema::new(SchemaId::new("gvnix.aggregate", "1"), fields));
        let mut plan = LogicalPlan::Aggregate {
            input: Box::new(input),
            group: q.group_by.clone(),
            aggs: plan_aggs,
        };
        let rewrite = |e: &Expr| self.rewrite(e, &q.group_by, &calls);
        if let Some(h) = &q.having {
            let hr = rewrite(h)?;
            let b = bind_predicate(&hr, &self.scope(&out)).map_err(|e| self.err(e))?;
            ops.push(Op::filter(b));
            plan = LogicalPlan::Filter {
                input: Box::new(plan),
                pred: h.clone(),
            };
        }
        let items = items
            .into_iter()
            .map(|(e, n)| Ok((rewrite(&e)?, n)))
            .collect::<Result<Vec<_>, QueryError>>()?;
        let order = order
            .into_iter()
            .map(|o| {
                Ok(OrderItem {
                    expr: rewrite(&o.expr)?,
                    desc: o.desc,
                    nulls_first: o.nulls_first,
                })
            })
            .collect::<Result<Vec<_>, QueryError>>()?;
        Ok((plan, out, items, order))
    }

    fn collect_aggs(&self, e: &Expr, out: &mut Vec<Expr>) -> Result<(), QueryError> {
        if let Expr::Call {
            name, args, pos, ..
        } = e
            && self.registry.is_aggregate(name)
        {
            if args.iter().any(|a| self.has_agg(a)) {
                return Err(qerr(self.origin, "aggregates cannot be nested", *pos));
            }
            if !out.iter().any(|x| x.same(e)) {
                out.push(e.clone());
            }
            return Ok(());
        }
        for c in e.children() {
            self.collect_aggs(c, out)?;
        }
        Ok(())
    }

    /// `e` over the aggregate's output: group expressions and aggregate calls become its
    /// columns; any other field is an error.
    fn rewrite(&self, e: &Expr, group: &[Expr], calls: &[Expr]) -> Result<Expr, QueryError> {
        if let Some(i) = group.iter().position(|g| g.same(e)) {
            return Ok(Expr::Field {
                path: group_name(i),
                quoted: true,
                pos: e.pos(),
            });
        }
        if let Some(j) = calls.iter().position(|c| c.same(e)) {
            return Ok(Expr::Field {
                path: agg_name(j),
                quoted: true,
                pos: e.pos(),
            });
        }
        let r = |x: &Expr| self.rewrite(x, group, calls);
        let rb = |x: &Expr| r(x).map(Box::new);
        Ok(match e {
            Expr::Field { path, quoted, pos } => {
                if *quoted {
                    // a quoted name might be a string literal; let the binder decide on
                    // the aggregate output, where it is no field
                    return Ok(e.clone());
                }
                return Err(qerr(
                    self.origin,
                    format!("field '{path}' must be in GROUP BY or inside an aggregate"),
                    *pos,
                ));
            }
            Expr::Lit(..) => e.clone(),
            Expr::Index { base, index, pos } => Expr::Index {
                base: rb(base)?,
                index: rb(index)?,
                pos: *pos,
            },
            Expr::Unary { op, expr, pos } => Expr::Unary {
                op: *op,
                expr: rb(expr)?,
                pos: *pos,
            },
            Expr::Binary { op, l, r: rr, pos } => Expr::Binary {
                op: *op,
                l: rb(l)?,
                r: rb(rr)?,
                pos: *pos,
            },
            Expr::Like {
                expr,
                pattern,
                escape,
                negated,
                case_insensitive,
                pos,
            } => Expr::Like {
                expr: rb(expr)?,
                pattern: rb(pattern)?,
                escape: *escape,
                negated: *negated,
                case_insensitive: *case_insensitive,
                pos: *pos,
            },
            Expr::Regexp {
                expr,
                pattern,
                negated,
                pos,
            } => Expr::Regexp {
                expr: rb(expr)?,
                pattern: rb(pattern)?,
                negated: *negated,
                pos: *pos,
            },
            Expr::Between {
                expr,
                low,
                high,
                negated,
                pos,
            } => Expr::Between {
                expr: rb(expr)?,
                low: rb(low)?,
                high: rb(high)?,
                negated: *negated,
                pos: *pos,
            },
            Expr::InList {
                expr,
                list,
                negated,
                pos,
            } => Expr::InList {
                expr: rb(expr)?,
                list: list.iter().map(r).collect::<Result<_, _>>()?,
                negated: *negated,
                pos: *pos,
            },
            Expr::IsNull { expr, negated, pos } => Expr::IsNull {
                expr: rb(expr)?,
                negated: *negated,
                pos: *pos,
            },
            Expr::IsAbsent { expr, negated, pos } => Expr::IsAbsent {
                expr: rb(expr)?,
                negated: *negated,
                pos: *pos,
            },
            Expr::IsBool {
                expr,
                value,
                negated,
                pos,
            } => Expr::IsBool {
                expr: rb(expr)?,
                value: *value,
                negated: *negated,
                pos: *pos,
            },
            Expr::Call {
                name,
                args,
                star,
                distinct,
                pos,
            } => Expr::Call {
                name: name.clone(),
                args: args.iter().map(r).collect::<Result<_, _>>()?,
                star: *star,
                distinct: *distinct,
                pos: *pos,
            },
            Expr::Cast { expr, ty, pos } => Expr::Cast {
                expr: rb(expr)?,
                ty: *ty,
                pos: *pos,
            },
            Expr::Case {
                operand,
                whens,
                otherwise,
                pos,
            } => Expr::Case {
                operand: operand.as_deref().map(rb).transpose()?,
                whens: whens
                    .iter()
                    .map(|(w, t)| Ok((r(w)?, r(t)?)))
                    .collect::<Result<_, QueryError>>()?,
                otherwise: otherwise.as_deref().map(rb).transpose()?,
                pos: *pos,
            },
        })
    }
}

/// The fields one part reads, and whether it keeps every input field (no select list, or `*`).
fn part_fields(q: &Query) -> (Vec<String>, bool) {
    let mut fields: Vec<String> = Vec::new();
    let mut add = |e: &Expr| {
        for f in e.fields() {
            if !fields.contains(&f) {
                fields.push(f);
            }
        }
    };
    if let Some(w) = &q.filter {
        add(w);
    }
    for g in &q.group_by {
        add(g);
    }
    if let Some(h) = &q.having {
        add(h);
    }
    let mut star = q.select.is_none();
    if let Some(items) = &q.select {
        for i in items {
            match i {
                SelectItem::Wildcard => star = true,
                SelectItem::Expr { expr, .. } => add(expr),
            }
        }
    }
    let aliases: Vec<String> = q
        .select
        .iter()
        .flatten()
        .filter_map(|i| match i {
            SelectItem::Expr { alias: Some(a), .. } => Some(a.clone()),
            _ => None,
        })
        .collect();
    for o in &q.order_by {
        // an alias names a select item, which is counted already
        if let Expr::Field { path, .. } = &o.expr
            && aliases.contains(path)
        {
            continue;
        }
        add(&o.expr);
    }
    (fields, star)
}

/// `SELECT trim(x) AS level, count(*) … GROUP BY level`: a GROUP BY name that is no input
/// field but a select alias groups by the aliased expression (SQLite, PostgreSQL, DuckDB).
fn group_by_aliases<'q>(q: &'q Query, schema: &Schema) -> Cow<'q, Query> {
    let alias_of = |path: &str| -> Option<Expr> {
        q.select.iter().flatten().find_map(|i| match i {
            SelectItem::Expr {
                expr,
                alias: Some(a),
            } if a == path => Some(expr.clone()),
            _ => None,
        })
    };
    let needs = q.group_by.iter().any(|g| {
        matches!(g, Expr::Field { path, .. } if schema.field_id(path).is_none() && alias_of(path).is_some())
    });
    if !needs {
        return Cow::Borrowed(q);
    }
    let mut q2 = q.clone();
    for g in &mut q2.group_by {
        if let Expr::Field { path, .. } = g
            && schema.field_id(path).is_none()
            && let Some(e) = alias_of(path)
        {
            *g = e;
        }
    }
    Cow::Owned(q2)
}

#[cfg(test)]
mod whole_input_tests {
    use super::*;

    fn whole(sql: &[&str], select: &[&str]) -> Option<&'static str> {
        let sql: Vec<String> = sql.iter().map(|s| s.to_string()).collect();
        let select: Vec<String> = select.iter().map(|s| s.to_string()).collect();
        let q = StageQuery::parse(&sql, &select).unwrap();
        q.whole_input(FunctionRegistry::builtin()).map(|(_, w)| w)
    }

    /// api-0.38: what an endless output (`tail -f`) cannot feed.
    #[test]
    fn whole_input_operators_are_found() {
        assert_eq!(whole(&["WHERE a > 1 LIMIT 3"], &["a"]), None);
        assert_eq!(whole(&["SELECT DISTINCT a"], &[]), None);
        assert_eq!(
            whole(&["SELECT lower(a) AS x WHERE a LIKE 'x%'"], &[]),
            None
        );
        assert_eq!(whole(&["WHERE a > 1", "ORDER BY a"], &[]), Some("ORDER BY"));
        assert_eq!(
            whole(&["SELECT a, count(*) GROUP BY a"], &[]),
            Some("GROUP BY")
        );
        assert_eq!(whole(&["SELECT count(*) AS n"], &[]), Some("an aggregate"));
        assert_eq!(
            whole(&["SELECT 1 + max(a) AS m"], &[]),
            Some("an aggregate")
        );
    }
}
