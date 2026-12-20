//! `gvnix sql "SELECT … FROM range(…) …"` (02 §5.2, minimal form, M4).
//!
//! The runner takes the query apart: the `FROM <table function>(…)` becomes this source
//! stage, which streams the function's rows, and the rest of the query becomes the stage's
//! first `--sql` fragment, run by the core's query stage as for any applet. So `--emit`,
//! `--out_*` routes, further `--sql`, pipes and `LIMIT` (which stops the source early) work
//! as everywhere else. `FROM` an applet, aliases and `JOIN` come with the full `sql` applet
//! in M6.
//!
//! The stage is not in the applet registry (no spec card, no gates of its own): the runner
//! uses it for the name `sql` while no registered applet has that name.

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{DynApplet, Registration};
use gvnix_sql::TableFn;
use std::sync::Arc;

/// The source stage, as the runner's stage list wants it.
pub fn applet() -> &'static dyn DynApplet {
    static REG: Registration = Registration::new::<SqlSource>();
    REG.applet()
}

/// `query` → the rest of the query (a fragment, for `--sql`), or `None` when the arguments
/// are not one query (`--help`, a usage error: the stage's parser reports those).
pub fn fragment(args: &[OsString]) -> Option<String> {
    let [q] = args else { return None };
    let q = q.to_str()?;
    if q.starts_with('-') {
        return None;
    }
    gvnix_sql::split_table_source(q).ok().map(|(rest, _)| rest)
}

pub struct SqlSource;

#[derive(Clone)]
pub struct SourceArgs {
    f: Arc<dyn TableFn>,
    args: Vec<Value>,
    schema: Arc<Schema>,
}

impl std::fmt::Debug for SourceArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SourceArgs({}, {:?})", self.f.name(), self.args)
    }
}

/// A query error: exit 1 like any `--sql` error, without the usage hint.
fn sql_error(e: impl std::fmt::Display) -> UsageError {
    UsageError::fatal(e.to_string(), 1)
}

impl AppletImpl for SqlSource {
    type Args = SourceArgs;
    const META: AppletMeta = AppletMeta {
        name: "sql",
        version: "0.1.0",
        gnu_ref: "none",
        upstream: "fresh",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };
    fn command() -> Command {
        Command::new("sql")
            .about("Run a query over a table function (M4: range, generate_series)")
            .override_usage("gvnix sql 'SELECT … FROM range(START, STOP[, STEP]) [WHERE …] [ORDER BY …] [LIMIT …]'")
            .arg(
                Arg::new("query")
                    .required(true)
                    .help("the query; its FROM is a table function (see gvnix help sql)"),
            )
    }
    fn parse(m: &ArgMatches, _: &ParseCtx) -> Result<SourceArgs, UsageError> {
        let q = m
            .get_one::<String>("query")
            .ok_or_else(|| UsageError::new("missing query"))?;
        let (_, src) = gvnix_sql::split_table_source(q).map_err(sql_error)?;
        let reg = gvnix_sql::FunctionRegistry::builtin();
        let f = reg.table(&src.name).cloned().ok_or_else(|| {
            sql_error(format!(
                "{}() is not a table function (M4 has range and generate_series; see gvnix help functions)",
                src.name
            ))
        })?;
        let mut args = Vec::with_capacity(src.args.len());
        for (i, a) in src.args.iter().enumerate() {
            let v = gvnix_sql::eval_const(a).map_err(|e| {
                sql_error(format!("{}() argument {}: {}", src.name, i + 1, e.message))
            })?;
            args.push(v);
        }
        // arguments are checked now, so a bad call is refused before anything runs
        drop(f.open(&args).map_err(sql_error)?);
        let fields = f
            .columns()
            .into_iter()
            .map(|(n, t)| FieldDef::new(n, t, FieldCost::Free, "a column of the table function"))
            .collect();
        let schema = Arc::new(Schema::new(
            gvnix_core::SchemaId::new("gvnix.sql", "1"),
            fields,
        ));
        Ok(SourceArgs { f, args, schema })
    }
    fn manifest() -> &'static [ActionDef] {
        &[]
    }
    fn actions(_: &SourceArgs, _: &PlanCtx) -> Vec<Action> {
        Vec::new()
    }
    fn describe(
        a: &SourceArgs,
        _: &[Arc<Schema>],
        _: &Requirements,
        _: &PlanCtx,
    ) -> Result<Described, PlanError> {
        Ok(Described::rows(a.schema.clone()).build())
    }
    fn run(a: &SourceArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        let rows = a.f.open(&a.args).map_err(RunError::Other)?;
        let width = a.schema.fields.len();
        for (i, r) in rows.enumerate() {
            if i % 4096 == 0 && ctx.cancelled() {
                return Ok(Status::cancelled());
            }
            let mut b = io.out().row();
            for (id, v) in r.into_iter().take(width).enumerate() {
                b = b.set(id as FieldId, v);
            }
            if b.emit() == Flow::Stop {
                break;
            }
        }
        Ok(io.status())
    }
}

use gvnix_core::FieldDef;
