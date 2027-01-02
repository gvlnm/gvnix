//! Planning and running a pipeline (C1.8–C1.10).
//!
//! Internally a pipeline is a graph of stages joined by edges; the linear syntax builds the
//! chain `0 → 1 → … → n-1`. Each native stage runs on its own thread (one stage alone runs
//! on the calling thread). Native ⇄ native edges are bounded in-process channels; edges that
//! touch a child process (an external command, or a gvnix applet in legacy mode) are OS pipes,
//! and the native side renders text there (the text boundary).
//!
//! Order (02 §9.1): resolve and parse every stage → describe forward → collect actions →
//! authorize the whole pipeline → open redirections → run. A pipeline is never refused
//! halfway through.

use crate::config::Config;
use crate::decode::At;
use crate::inputs::{From as InFrom, InPort};
use crate::pipeline::{Redir, RedirKind, StageSpec};
use crate::split::{GvnixOpts, split_for};
use gvnix_applet_api::{
    Authz, DynApplet, FilterSupport, InputKind, InputSource, OutputTarget, ParseCtx, ParsedArgs,
    PlanCtx, Requirements, RunCtx, StageIo, TextFormatter, finish_run, quote_path,
};
use gvnix_auth::{Credential, Hooks};
use gvnix_core::{Action, ActionClass, FieldCost, PlatformSet, Resource, Schema, Status};
use gvnix_plan::{Compiled, Need, StageQuery};
use gvnix_sys::Stream;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// Stack for each stage thread. A stack overflow aborts the whole process (it does not
/// unwind, so `catch_unwind` cannot contain it), and Rust's default for spawned threads is
/// 2 MiB, well below the 8 MiB a forked GNU tool gets from `ulimit -s`. The reservation is
/// virtual memory: pages are committed only when a stage actually uses them.
pub const STAGE_STACK_BYTES: usize = 16 << 20;

/// What the process was started with: everything a pipeline needs from the outside.
#[derive(Clone, Debug)]
pub struct Session {
    pub cwd: PathBuf,
    pub env: BTreeMap<OsString, OsString>,
    pub now_ns: i64,
    pub config: Config,
}

impl Session {
    /// `$TMPDIR` when it is absolute, else `/tmp` (Windows: the user's folder): spill files (C4.8) and `ctx.tmp_dir()`.
    pub fn tmp_dir(&self) -> PathBuf {
        match self.env.get(&OsString::from("TMPDIR")).map(PathBuf::from) {
            Some(p) if p.is_absolute() => p,
            _ => gvnix_sys::default_tmp_dir(),
        }
    }

    fn env(&self, k: &str) -> Option<&str> {
        self.env.get(&OsString::from(k)).and_then(|v| v.to_str())
    }

    /// Asks the policies about one file, for what gvnix does itself outside a pipeline (the
    /// page of `gvnix serve` deleting a file), and records it in the audit logs. `Err` is the
    /// refusal.
    pub fn authorize_path(
        &self,
        action: &'static str,
        class: ActionClass,
        path: &Path,
    ) -> Result<(), String> {
        let a = Action::new(action)
            .class(class)
            .resource(Resource::Path(path.to_path_buf()));
        self.hooks()
            .authorize(&gvnix_auth::Credential::None, action, &[a])
            .map(|_| ())
    }

    fn hooks(&self) -> Hooks {
        // A test policy only adds refusals to the configured ones: the environment must
        // never take the system's policy files away (02 §9.4a).
        let test: Option<Box<dyn gvnix_auth::PolicyStore>> = match self.env("GVNIX_TEST_POLICY") {
            Some("deny") => Some(Hooks::deny_all().policy),
            // restrict-only (api-0.118): an unknown class denies everything rather than
            // silently allowing more
            Some(v) if v.starts_with("deny-net:") => Some(
                Hooks::deny_net(&v["deny-net:".len()..])
                    .unwrap_or_else(Hooks::deny_all)
                    .policy,
            ),
            _ => None,
        };
        self.configured_hooks(test)
    }

    /// `config.yml`'s `audit` and `policy` (02 §9.4a). An audit file that cannot be opened
    /// refuses every stage: nothing runs unlogged when a log was asked for.
    fn configured_hooks(&self, test: Option<Box<dyn gvnix_auth::PolicyStore>>) -> Hooks {
        let c = &self.config;
        let uid = gvnix_sys::euid();
        // the system's policy files, root's, on every run whatever config.yml was found;
        // then the user's own (they can only add refusals)
        let system = gvnix_sys::system_config_dir().map(|d| d.join("policies"));
        let mut loaded = match system.map(|d| gvnix_auth::load_dir(&d, Some(0))) {
            Some(Ok(l)) => l,
            Some(Err(e)) => return Hooks::refuse_all(e),
            None => gvnix_auth::Loaded::default(),
        };
        let system_audit = loaded.audit_files.clone();
        // the system's refusals are enforced whatever a user's config.yml says (`auth: {mode:
        // audit}` there must not turn them into log lines)
        let system_rules = !loaded.rules.is_empty();
        if let Some(home) = self.gvnix_home() {
            match gvnix_auth::load_dir(&home.join("policies"), uid) {
                Ok(l) => {
                    loaded.rules.extend(l.rules);
                    loaded.audit_files.extend(l.audit_files);
                }
                Err(e) => return Hooks::refuse_all(e),
            }
        }
        // `GVNIX_RESTRICT_POLICY`: a policy's JSON in the environment (`gvnix serve` runs every
        // command with a read-only one). Restrict-only like every policy file, so honouring it
        // from the environment cannot allow anything; it may not name an audit file (that
        // would be a write chosen by the environment). A policy that does not parse refuses
        // everything: a typo must not run the command unrestricted.
        let env_rules = match self.env("GVNIX_RESTRICT_POLICY").filter(|s| !s.is_empty()) {
            None => false,
            Some(json) => match gvnix_auth::parse_policy(json, Path::new(RESTRICT_POLICY_ENV)) {
                Ok(l) if !l.audit_files.is_empty() => {
                    return Hooks::refuse_all(format!(
                        "{RESTRICT_POLICY_ENV}: a policy in the environment may not name an audit file"
                    ));
                }
                Ok(l) => {
                    let any = !l.rules.is_empty();
                    loaded.rules.extend(l.rules);
                    any
                }
                Err(e) => return Hooks::refuse_all(e),
            },
        };
        let mut files: Vec<(PathBuf, &str)> = loaded
            .audit_files
            .iter()
            .map(|f| {
                let by = if system_audit.contains(f) {
                    "a policy file"
                } else {
                    "your policy file"
                };
                (f.clone(), by)
            })
            .collect();
        if let Some(f) = &c.audit.file {
            files.push((f.clone(), "config.yml"));
        }
        let mut audits: Vec<Box<dyn gvnix_auth::AuditSink>> = Vec::new();
        for (f, by) in files {
            // `{uid}`: one file per user (02 §9.4a), so no user's log blocks another's
            let f = PathBuf::from(f.to_string_lossy().replace(
                "{uid}",
                &uid.map_or_else(|| "unknown".to_string(), |u| u.to_string()),
            )); // lint: allow(lossy) a configured path, written by the administrator
            match gvnix_auth::JsonlAudit::open(&f, uid) {
                Ok(a) => audits.push(Box::new(a)),
                Err(e) => {
                    return Hooks::refuse_all(format!(
                        "the audit log {} cannot be opened ({}): {by} asks for one, so \
                         nothing runs without it",
                        f.display(),
                        gvnix_sys::error_text(&e)
                    ));
                }
            }
        }
        let mut stores: Vec<Box<dyn gvnix_auth::PolicyStore>> = Vec::new();
        if !loaded.rules.is_empty() {
            stores.push(Box::new(gvnix_auth::FilePolicy::new(
                loaded.rules,
                uid,
                self.cwd.clone(),
            )));
        }
        // a test policy is enforced too (it exists to show a refusal)
        let enforce = system_rules || env_rules || test.is_some();
        stores.extend(test);
        let mode = if enforce {
            gvnix_auth::Mode::Enforce
        } else {
            c.auth.mode
        };
        Hooks::configured(mode, &c.policy.deny_net, stores, audits)
            .unwrap_or_else(Hooks::refuse_all)
    }

    /// `$GVNIX_HOME`, else `~/.gvnix` (02 §10.1).
    fn gvnix_home(&self) -> Option<PathBuf> {
        gvnix_sys::gvnix_home(&|k| self.env(k).map(OsString::from))
    }
}

/// The environment variable holding a restrict-only policy (JSON, the policy-file format).
pub const RESTRICT_POLICY_ENV: &str = "GVNIX_RESTRICT_POLICY";

/// `gvnix --gvnix-startup-only APPLET ARG…` (owner, 2026-12-01; 05 §G10): the run is planned,
/// parsed, authorized and wired as usual and each native stage stops just before its
/// applet's `run`. G10 times it as gvnix's start-up for the benchmark's own command line,
/// the way a JVM benchmark leaves out the JVM's start.
static STARTUP_ONLY: AtomicBool = AtomicBool::new(false);

/// See [`STARTUP_ONLY`]; for the whole process.
pub fn set_startup_only() {
    STARTUP_ONLY.store(true, Ordering::Relaxed);
}

/// Options of one run.
#[derive(Clone, Copy, Debug, Default)]
pub struct RunOpts {
    /// Exit status: the rightmost failing stage instead of the last stage.
    pub pipefail: bool,
    /// `gvnix explain`: print the plan instead of running (C4.5).
    pub explain: bool,
    /// A pipeline with a stage that is not a gvnix applet runs every stage as its own
    /// process, gvnix applets as `current_exe()` children (02 §3.4, owner 2026-12-01): the
    /// `__p__` words and `--batch` lines. `gvnix run '…'` keeps native threads beside it.
    pub processes_if_mixed: bool,
    /// `gvnix --gvnix-worker` (M7, ADR 0007 rev 2): an inherited descriptor the run writes its
    /// per-stage statuses to at the end (`0 1 0\n`), the shell's `PIPESTATUS`.
    pub status_fd: Option<i32>,
}

enum Kind {
    Native {
        applet: &'static dyn DynApplet,
        parsed: ParsedArgs,
        /// The `WHERE` terms pushed into it (predicate pushdown, `FilterSupport::Fields`).
        early: Option<gvnix_plan::EarlyFilter>,
        /// `--err_<Port>` rules (02 §6): error records they take skip stderr.
        err_routes: Option<Box<ErrRoutes>>,
    },
    /// `--help`/`--version` output, or a usage error: no applet code runs.
    Text {
        stdout: String,
        stderr: String,
        code: u8,
    },
    /// The core's query stage after a native applet with `--sql`/`--select`
    /// (crate::query). It and its applet are one logical stage.
    Query {
        prog: &'static str,
        compiled: Box<Compiled>,
        /// The applet's described output schema (what the rows should be).
        input: Arc<Schema>,
        /// The applet's formatter, when the result keeps its schema.
        fmt: Option<Box<dyn TextFormatter>>,
        /// The stage's clock and random generator (02 §5.2).
        env: gvnix_sql::Env,
        /// `--out_<Port>` rules (02 §6).
        routes: Option<Box<OutRoutes>>,
        /// `--store` (F16): the backend of this stage's sorts, groups and distincts.
        store: Option<gvnix_plan::Backend>,
        /// `--sql '…'`/`--select '…'` as given, and the `--emit` format (explain).
        texts: Vec<String>,
        emit: Option<String>,
        /// `--snapshot`/`--diff` (01 M5.7): what it does with the applet's rows first.
        snap: Option<Box<crate::snapshot::SnapJob>>,
    },
    /// `--in FMT` (crate::decode): records decoded from bytes, before the applet
    /// (`at=input`) or after it, with the stage's query (`at=output`).
    Decode(Box<crate::decode::DecodeJob>),
    /// A registered applet run as `current_exe() --gvnix-legacy NAME …`.
    Legacy,
    /// Any other program, found on `PATH`.
    External,
}

/// A routed port: its name, where it writes, and how (its own formatter).
struct PortOut {
    name: String,
    spec: gvnix_ports::PortSpec,
    fmt: Option<Box<dyn TextFormatter>>,
}

/// `--out_<Port>` rules bound to the query stage's output, with their ports (in index order).
struct OutRoutes {
    rules: Vec<gvnix_plan::RouteCond>,
    router: gvnix_plan::Router,
    ports: Vec<PortOut>,
    /// Per port: names and `on_error` policies (port indices), for the query stage.
    policy: crate::query::PortPolicy,
}

/// `--err_<Port>` rules bound to `gvnix.err@1`, with their ports and output formats.
struct ErrRoutes {
    rules: Vec<gvnix_plan::RouteCond>,
    router: gvnix_plan::Router,
    ports: Vec<(String, gvnix_ports::PortSpec, Option<String>)>,
}

/// The `--port` bindings of one stage, split by the kind of rule that uses them.
struct RoutePlan {
    out: Vec<(String, gvnix_ports::PortSpec)>,
    err: Vec<(String, gvnix_ports::PortSpec)>,
    /// `--port in=URI`: what the stage reads instead of stdin.
    input: Vec<InPort>,
}

struct Stage {
    prog: String,
    argv: Vec<OsString>,
    redirs: Vec<Redir>,
    kind: Kind,
    /// The stage's output schema (text for non-native stages).
    schema: Arc<Schema>,
    /// Whether its input edge carries rows (decided at plan time; the wiring follows it).
    rows_in: bool,
    /// Whether it writes rows (`OutputKind::Rows`; a query stage does).
    rows_out: bool,
    /// Its plan lowering (`None` for anything not native).
    lowering: gvnix_plan::PlanFragment,
    /// Which stage as written (a query stage shares its applet's).
    spec: usize,
    /// `--seed N` / `GVNIX_SEED` for this stage (`RunCtx::seed`).
    seed: Option<u64>,
    /// `--store` for this stage (F16; `RunCtx::store_cfg`).
    store: Option<gvnix_plan::Backend>,
    /// Profile and inline-secret permission (api-0.119; `RunCtx::cred`).
    secrets: gvnix_applet_api::SecretOpts,
    /// `--port in=…` (02 §7.1): what the first stage reads instead of stdin, in this order.
    in_port: Vec<InPort>,
    /// `--port out=URI` in place of stdout, for the command's own bytes (whole_output_port).
    out_port: Option<(String, gvnix_ports::PortSpec)>,
    /// Its output is encoded bytes (`--emit jsonl`, …): the next stage reads bytes, as from
    /// a process (C4.4).
    encoded: bool,
}

impl Stage {
    fn is_native(&self) -> bool {
        matches!(
            self.kind,
            Kind::Native { .. } | Kind::Text { .. } | Kind::Query { .. } | Kind::Decode(_)
        )
    }

    /// A stage that runs after its applet as part of the same logical stage: the query
    /// stage, or a decode stage after the applet (`from`, `--in …,at=output`). Its status
    /// folds into the applet's.
    fn is_query(&self) -> bool {
        match &self.kind {
            Kind::Query { .. } => true,
            Kind::Decode(j) => j.emit.is_some(),
            _ => false,
        }
    }

    /// A stage that runs before its applet as part of the same logical stage: the decode
    /// stage of `--in FMT` (input side). Its failure (a record that does not decode) is the
    /// applet's unless the applet failed too.
    fn is_pre(&self) -> bool {
        matches!(&self.kind, Kind::Decode(j) if j.emit.is_none())
    }

    fn fold(&self) -> Fold {
        if self.is_query() {
            Fold::IntoPrevious
        } else if self.is_pre() {
            Fold::IntoNext
        } else {
            Fold::Own
        }
    }

    /// Whether this stage gets rows from the stage before it (decided by `plan`).
    fn reads_rows(&self) -> bool {
        self.rows_in
    }
}

/// Whether an in-process edge carries rows: the producer is native and the consumer reads
/// rows. Anything else carries text, rendered by the producer's formatter. The wiring and
/// `PlanCtx::input_rows` both use this, so `describe()` sees what `run()` will get.
fn rows_edge(consumer: InputKind, producer_native: bool) -> bool {
    producer_native && consumer == InputKind::Rows
}

/// A failure before anything ran: message for stderr and the exit status.
#[derive(Debug)]
pub struct Refusal {
    pub message: String,
    pub code: u8,
}

fn refuse(message: impl Into<String>, code: u8) -> Refusal {
    Refusal {
        message: message.into(),
        code,
    }
}

/// Whether a stage with this argv takes rows of any schema, learnt at run time from the rows
/// themselves: `to` without a query, selection or template of its own (those are checked
/// against the fields when the pipeline is planned).
fn feeds_any_rows(argv: &[OsString]) -> bool {
    argv.first().is_some_and(|a| prog_name(a) == "to")
        && !argv.iter().skip(1).any(|w| {
            let w = w.as_encoded_bytes();
            [
                &b"--sql"[..],
                b"--select",
                b"--emit",
                b"--out",
                b"--snapshot",
                b"--diff",
            ]
            .iter()
            .any(|p| w.starts_with(p))
        })
}

/// A stage's command word as an applet name: its basename, `gv-NAME` as `NAME` (02 §3.5.1).
fn prog_name(a: &OsString) -> String {
    let base = Path::new(a)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned()) // lint: allow(lossy) display name
        .unwrap_or_default();
    crate::applet_word(&base).to_string()
}

/// Resolves, parses, and describes every stage; collects the actions.
/// Plans the pipeline: once, then again with what each stage's rows consumer reads pushed
/// into it (02 §4: planning flows forward, pushdown backward; `describe` is pure).
fn plan(sess: &Session, specs: Vec<StageSpec>) -> Result<(Vec<Stage>, Vec<Action>), Refusal> {
    let n = specs.len();
    let (stages, actions) = plan_once(sess, specs.clone(), &vec![None; n])?;
    let needs = backward_needs(&stages, n);
    if needs.iter().all(Option::is_none) {
        return Ok((stages, actions));
    }
    plan_once(sess, specs, &needs)
}

/// What each written stage's rows consumer reads from it, where that is less than
/// everything: folded from the end of the pipeline, so a need travels through every stage
/// that passes rows on (02 §4). For each producer `s` and its consumer `t`:
/// - `t` is `s`'s own query stage (`--sql`/`--select`): the first plan already narrowed
///   `s` to what the query reads, so `s`'s planned presence is that need;
/// - `t` reads rows: `t`'s lowering says what it reads, given what `t`'s own consumer
///   needs (`find | sort -k size --select name` asks `find` for `name, size`; before
///   api-0.74 each pair was asked as if `t`'s consumer read everything, and a consumer
///   with its own query was skipped, so `ls -lR | sort -k size --select name` made `ls`
///   compute every field);
/// - otherwise (bytes, an external command): everything.
fn backward_needs(stages: &[Stage], n: usize) -> Vec<Option<Need>> {
    let mut out = vec![None; n];
    // what the consumer of stage `i` reads of its output; the last one's is rendered
    let mut down = Need::All;
    for i in (1..stages.len()).rev() {
        let (s, t) = (&stages[i - 1], &stages[i]);
        let need = if t.is_query() && t.spec == s.spec {
            Need::Fields(
                s.schema
                    .present_names()
                    .iter()
                    .map(|f| f.to_string())
                    .collect(),
            )
        } else if t.rows_in && matches!(t.kind, Kind::Native { .. }) {
            t.lowering.reads(&down)
        } else {
            Need::All
        };
        if matches!(s.kind, Kind::Native { .. }) && need != Need::All && s.spec != t.spec {
            out[s.spec] = Some(need.clone());
        }
        down = need;
    }
    out
}

fn plan_once(
    sess: &Session,
    specs: Vec<StageSpec>,
    needs: &[Option<Need>],
) -> Result<(Vec<Stage>, Vec<Action>), Refusal> {
    let mut stages = Vec::with_capacity(specs.len());
    let mut actions = Vec::new();
    let mut upstream = Schema::text();
    let n_specs = specs.len();
    let stdout_tty = gvnix_sys::sys().is_terminal(gvnix_sys::Stream::Stdout);
    let stdin_tty = gvnix_sys::sys().is_terminal(gvnix_sys::Stream::Stdin);
    let mut seeds: Vec<Option<u64>> = vec![None; specs.len()];
    let mut stores: Vec<Option<gvnix_plan::Backend>> = vec![None; specs.len()];
    let mut secret_opts: Vec<gvnix_applet_api::SecretOpts> = vec![Default::default(); specs.len()];
    let mut in_ports: Vec<Vec<InPort>> = vec![Vec::new(); specs.len()];
    // Stages followed by a plain `to` (no query of its own): `to` encodes whatever rows it is
    // given, with the schema they carry, so a decode (`from jsonl f | to csv`) may pass rows
    // whose fields are known only at run time (without `--schema`).
    let late_rows_ok: Vec<bool> = (0..n_specs)
        .map(|i| specs.get(i + 1).is_some_and(|t| feeds_any_rows(&t.argv)))
        .collect();
    for (spec_i, mut spec) in specs.into_iter().enumerate() {
        let last = spec_i + 1 == n_specs;
        let Some(a0) = spec.argv.first() else {
            return Err(refuse("gvnix: empty stage", 2));
        };
        let name = prog_name(a0);
        let mut query_stage: Option<Stage> = None;
        // the query stage reads the input, and the applet does not run
        let mut direct = false;
        let mut out_port = None;
        let (mut rows_in, mut rows_out) = (false, false);
        let mut lowering = gvnix_plan::PlanFragment::None;
        // `sql` (02 §5.2): the core's table-function source while no applet has the name
        let core_sql = name == "sql" && gvnix_applet_api::find("sql").is_none();
        let registered = if core_sql {
            Some(crate::table::applet())
        } else {
            gvnix_applet_api::find(&name)
        };
        let legacy = sess.config.legacy.contains(&name);
        let (kind, schema) = match registered {
            Some(applet) if !legacy => {
                let (args, gvnix) = split_for(
                    &spec.argv[1..],
                    &applet.options(),
                    applet.verbatim_args(),
                    applet.claimed_options(),
                )
                .map_err(|e| refuse(format!("{name}: {e}"), 2))?;
                let mut gvnix = gvnix;
                if core_sql && let Some(rest) = crate::table::fragment(&args) {
                    // the query minus its FROM runs as the stage's first --sql
                    gvnix.sql.insert(0, rest.clone());
                    let q = args[0].to_string_lossy().into_owned(); // lint: allow(lossy) checked UTF-8 above
                    gvnix.sql_query = Some((q, rest));
                }
                let env = |k: &str| sess.env.get(&OsString::from(k)).cloned();
                if let Some(f) = crate::routes::expand(&mut gvnix, &sess.cwd, &env)
                    .map_err(|m| refuse(format!("{name}: {m}"), 2))?
                {
                    actions.push(
                        Action::new("gvnix.routes.read")
                            .class(ActionClass::Read)
                            .resource(Resource::Path(f)),
                    );
                }
                rebind_defaults(&name, &mut gvnix, last, &spec.redirs)?;
                check_gvnix_opts(&name, &gvnix)?;
                // one clock and one random generator for the stage's queries and routes
                let seed = stage_seed(sess, &name, &gvnix)?;
                seeds[spec_i] = seed;
                secret_opts[spec_i] = gvnix_applet_api::SecretOpts {
                    profile: gvnix.profile.clone().or_else(|| {
                        sess.env("GVNIX_PROFILE")
                            .filter(|v| !v.is_empty())
                            .map(str::to_string)
                    }),
                    allow_inline: gvnix.allow_inline_secrets || sess.config.secrets.allow_inline,
                };
                // F16: `--store` for this stage's sorts, groups and distincts (its query, and
                // the applet's own through `RunCtx::store_cfg`)
                let store = match gvnix.store.as_deref() {
                    None => None,
                    Some(v) => Some(gvnix_plan::Backend::from_name(v).ok_or_else(|| {
                        refuse(
                            format!(
                                "gvnix: invalid argument '{v}' for '--store'\nValid arguments are: memory, spill, sqlite, auto"
                            ),
                            2,
                        )
                    })?),
                };
                stores[spec_i] = store;
                let stage_env = gvnix_sql::Env::seeded(sess.now_ns, seed);
                let mut argv = vec![OsString::from(applet.meta().name)];
                argv.extend(args);
                let pctx = ParseCtx {
                    prog: name.clone(),
                    env: sess.env.clone(),
                    localtime: Some(PathBuf::from("/etc/localtime")),
                    stdout_tty: stdout_tty && last && !spec.redirs.iter().any(|r| r.fd == 1),
                    term_size: (stdout_tty && last && !spec.redirs.iter().any(|r| r.fd == 1))
                        .then(|| gvnix_sys::terminal_size(gvnix_sys::Stream::Stdout))
                        .flatten(),
                    stdin_tty: stdin_tty && spec_i == 0 && !spec.redirs.iter().any(|r| r.fd == 0),
                    cwd: sess.cwd.clone(),
                    ..Default::default()
                };
                // the stage's codeset for the messages `parse` and `message` quote (api-0.71)
                let _cs = gvnix_applet_api::locale::CodesetScope::for_env(&pctx.env);
                // and its clock, the one its RunCtx gets (api-0.95: ParseCtx::now)
                let _clock = gvnix_applet_api::ClockScope::set(sess.now_ns);
                // `--gvnix-version` (api-0.137, 08 §2): the applet's own version, gvnix's and
                // the reference's, on every applet; `--version` speaks in the reference's terms
                let gvnix_version = gvnix.gvnix.iter().any(|(n, _)| n == "version");
                match applet.parse(&argv, &pctx) {
                    // `--examples[=WORD]` (api-0.140): the USAGE page's examples
                    _ if gvnix.examples.is_some() => {
                        let name = applet.meta().name;
                        let word = gvnix.examples.as_deref().unwrap_or("");
                        let (stdout, stderr, code) = match gvnix_applet_api::examples::render(
                            name,
                            gvnix_applet_api::examples::of(name),
                            word,
                        ) {
                            Ok(t) => (t, String::new(), 0),
                            Err(m) => (String::new(), format!("{m}\n"), 1),
                        };
                        (
                            Kind::Text {
                                stdout,
                                stderr,
                                code,
                            },
                            Schema::text(),
                        )
                    }
                    _ if gvnix_version => (
                        Kind::Text {
                            stdout: gvnix_applet_api::gvnix_version_line(applet.meta()),
                            stderr: String::new(),
                            code: 0,
                        },
                        Schema::text(),
                    ),
                    Err(f) => (
                        Kind::Text {
                            stdout: f.stdout(&name),
                            stderr: f.stderr(&name),
                            code: f.code(),
                        },
                        Schema::text(),
                    ),
                    Ok(parsed) => {
                        // `--in FMT[,at=…]` (crate::decode): where the records are decoded.
                        let in_spec = gvnix
                            .input
                            .as_deref()
                            .map(crate::decode::parse_in)
                            .transpose()
                            .map_err(|m| refuse(format!("{name}: {m}"), 2))?;
                        // `--in` decodes the stage's input unless `at=output` says otherwise
                        // (owner, 2026-11-14: line tools stay line tools; `from` is the
                        // format streamer).
                        let in_at = in_spec.as_ref().map(|i| match i.at {
                            At::Auto => At::Input,
                            at => at,
                        });
                        // `--schema` (02 §13.2), or the schema of the port: declared fields
                        // for the decoded records
                        let records = in_spec.is_some() || applet.output_format(&parsed).is_some();
                        // an input in JSON lines may bring its own
                        let in_fmt = in_spec.as_ref().map(|i| i.fmt.as_str());
                        let own = in_fmt.or(applet.output_format(&parsed)) == Some("jsonl");
                        let (one, port_fields) = schemas(sess, &name, &gvnix, records, own)?;
                        let mut load = |a: &str| -> Result<_, Refusal> {
                            let env = |k: &str| sess.env.get(&OsString::from(k)).cloned();
                            let d = crate::schema_file::load(a, &sess.cwd, &env)
                                .map_err(|m| refuse(format!("{name}: {m}"), 2))?;
                            actions.push(
                                Action::new("gvnix.schema.read")
                                    .class(ActionClass::Read)
                                    .resource(Resource::Path(d.path.clone())),
                            );
                            Ok(Arc::new(d))
                        };
                        let declared = one.as_deref().map(&mut load).transpose()?;
                        let select = |s: &Option<String>| {
                            let r = s.as_deref().map(crate::reshape::parse).transpose();
                            r.map(|r| r.map(Arc::new))
                                .map_err(|m| refuse(format!("{name}: --port in: {m}"), 2))
                        };
                        let mut port_choices = Vec::new();
                        for (list, by_port) in &port_fields {
                            let mut all = Vec::new();
                            for w in list {
                                all.push(crate::schema_file::Choice {
                                    when: w.clone(),
                                    declared: match w.schema.as_str() {
                                        "" => None,
                                        n => Some(load(n)?),
                                    },
                                    select: select(&w.select)?,
                                });
                            }
                            port_choices.push((Arc::new(all), select(by_port)?));
                        }
                        if let (Some(i), Some(At::Input)) = (&in_spec, in_at) {
                            // A decode stage in front: it reads what the applet would have
                            // (`<` included) and hands it records.
                            let (r0, rest): (Vec<Redir>, Vec<Redir>) =
                                spec.redirs.drain(..).partition(|r| r.fd == 0);
                            spec.redirs = rest;
                            stages.push(Stage {
                                prog: name.clone(),
                                argv: Vec::new(),
                                redirs: r0,
                                kind: Kind::Decode(Box::new(crate::decode::DecodeJob {
                                    prog: applet.meta().name,
                                    label: format!("--in {}", i.fmt),
                                    fmt: i.fmt.clone(),
                                    query: None,
                                    emit: None,
                                    env: stage_env.clone(),
                                    routes: None,
                                    declared: declared.clone(),
                                    schema_required: gvnix.schema_required,
                                    gate: None,
                                    follow: false,
                                    sources: None,
                                })),
                                schema: Schema::text(),
                                rows_in: false,
                                rows_out: true,
                                lowering: gvnix_plan::PlanFragment::Opaque,
                                spec: spec_i,
                                seed: seeds[spec_i],
                                store: stores[spec_i],
                                secrets: secret_opts[spec_i].clone(),
                                in_port: Vec::new(),
                                out_port: None,
                                encoded: false,
                            });
                            // with a schema file the applet is told the records' fields
                            upstream = match &declared {
                                Some(d) => d.schema.clone(),
                                None => Schema::text(),
                            };
                        }
                        // Whether rows reach this stage. A `Rows` consumer after a native
                        // producer always gets them. An `Either` consumer gets them from a
                        // producer of structured rows when, told so, it plans a field
                        // operation on them (`ls -l | cut -f name,size`); anything else
                        // reads the producer's text, as at a terminal.
                        let prev = stages.last();
                        let prev_native = prev.is_some_and(|s: &Stage| s.is_native() && !s.encoded);
                        let structured_prev = prev.is_some_and(|s: &Stage| {
                            s.is_native()
                                && !s.encoded
                                && s.rows_out
                                && s.schema.id != Schema::text().id
                        });
                        let ctx_for = |input_rows: bool| PlanCtx {
                            prog: name.clone(),
                            input_rows,
                        };
                        let mut input_rows = rows_edge(applet.meta().input, prev_native);
                        if applet.meta().input == InputKind::Either && structured_prev {
                            input_rows = applet
                                .describe(
                                    &parsed,
                                    &[upstream.clone()],
                                    &Requirements::default(),
                                    &ctx_for(true),
                                )
                                .is_ok_and(|d| {
                                    // ... and only fields the producer has: `df | grep 8`
                                    // plans `line ~ 8`, which df's rows do not carry, so
                                    // grep reads df's text, not its fields tab-joined.
                                    // A row filter on `line` alone is a text operation
                                    // (grep, `sed -n /re/p`): it reads the producer's
                                    // text, even when the producer has a field of that
                                    // name — seq's, uniq's and nl's `line` is not the line
                                    // they print (release sweep 8: `seq 3 | grep 3`
                                    // printed `3<TAB>3`). A projection naming `line`
                                    // (`seq 3 | cut -f line`) still gets rows.
                                    let filter =
                                        matches!(d.lowering, gvnix_plan::PlanFragment::Filter(_));
                                    d.lowering.reads_fields()
                                        && match d.lowering.reads(&Need::Fields(Vec::new())) {
                                            Need::Fields(fs) | Need::AllPlus(fs) => {
                                                !(filter && fs.len() == 1 && fs[0] == "line")
                                                    && fs
                                                        .iter()
                                                        .all(|f| upstream.field_id(f).is_some())
                                            }
                                            Need::All => true,
                                        }
                                });
                        }
                        let plan = ctx_for(input_rows);
                        actions.extend(applet.actions(&parsed, &plan));
                        let mut routing = route_plan(sess, &name, &gvnix, &mut actions)?;
                        in_ports[spec_i] = std::mem::take(&mut routing.input);
                        for (p, l) in in_ports[spec_i].iter_mut().zip(port_choices) {
                            (p.schemas, p.select) = l;
                        }
                        if in_spec.is_none() && wants_packed(applet.meta()) {
                            if in_ports[spec_i].len() > 1
                                || in_ports[spec_i].iter().any(InPort::is_pattern)
                            {
                                return Err(refuse(
                                    format!(
                                        "{name}: --port in: {name} is about the bytes of one \
                                         input; several inputs are for commands that read lines \
                                         or records"
                                    ),
                                    2,
                                ));
                            }
                            for p in &mut in_ports[spec_i] {
                                if p.how == gvnix_ports::Unpacking::Auto {
                                    p.how = gvnix_ports::Unpacking::None;
                                }
                            }
                        }
                        let mut query = stage_query(sess, &name, &gvnix, &mut actions)?;
                        // `--snapshot`/`--diff` (01 M5.7): the applet's own rows, stored or
                        // compared, before the stage's query
                        let snap_plan = {
                            let env = |k: &str| sess.env.get(&OsString::from(k)).cloned();
                            crate::snapshot::plan(applet.meta().name, &gvnix, &env)
                                .map_err(|m| refuse(format!("{name}: {m}"), 2))?
                        };
                        // --snapshot never replaces a snapshot; --snapshot-force does
                        if let Some(crate::snapshot::Plan::Write { path, .. }) = &snap_plan
                            && !gvnix.snapshot_force
                            && path.exists()
                        {
                            return Err(refuse(
                                format!(
                                    "{name}: {}",
                                    crate::snapshot::exists_message(
                                        gvnix.snapshot.as_deref().unwrap_or_default(),
                                        path
                                    )
                                ),
                                1,
                            ));
                        }
                        let mut snap_key: Vec<String> = Vec::new();
                        let mut snap_cheap: Vec<String> = Vec::new();
                        if let Some(sp) = &snap_plan {
                            let opt = if sp.is_diff() { "--diff" } else { "--snapshot" };
                            if in_spec.is_some() || applet.output_format(&parsed).is_some() {
                                return Err(refuse(
                                    format!(
                                        "{name}: {opt} works on a command's rows, not on decoded records"
                                    ),
                                    2,
                                ));
                            }
                            if applet.unbounded(&parsed) {
                                return Err(refuse(
                                    format!("{name}: {opt}: this command's output never ends"),
                                    2,
                                ));
                            }
                            let d0 = applet
                                .describe(
                                    &parsed,
                                    &[upstream.clone()],
                                    &Requirements::default(),
                                    &plan,
                                )
                                .map_err(|e| refuse(format!("{name}: {e}"), 1))?;
                            if d0.output != gvnix_applet_api::OutputKind::Rows
                                || d0.schema.id == Schema::text().id
                            {
                                return Err(refuse(
                                    format!("{name}: {opt}: this command writes text, not rows"),
                                    2,
                                ));
                            }
                            let Some(key) = crate::snapshot::key_for(&d0.schema.id.applet) else {
                                return Err(refuse(
                                    format!(
                                        "{name}: {opt}: rows of {} have no key, so they cannot be compared",
                                        d0.schema.id
                                    ),
                                    2,
                                ));
                            };
                            snap_key = key.iter().map(|k| k.to_string()).collect();
                            // a snapshot keeps every cheap field too (find's size and times,
                            // not only the paths it prints): what a later diff can compare
                            if !sp.is_diff() {
                                snap_cheap = d0
                                    .schema
                                    .fields
                                    .iter()
                                    .filter(|f| matches!(f.cost, FieldCost::Free | FieldCost::Stat))
                                    .map(|f| f.path.to_string())
                                    .collect();
                            }
                            if let crate::snapshot::Plan::Diff { r, stored, .. } = sp
                                && stored.meta.schema_applet() != d0.schema.id.applet
                            {
                                return Err(refuse(
                                    format!(
                                        "{name}: --diff {}: the snapshot holds rows of {}, this command makes {}",
                                        r.name, stored.meta.schema, d0.schema.id
                                    ),
                                    2,
                                ));
                            }
                            actions.push(
                                Action::new(if sp.is_diff() {
                                    "gvnix.snapshot.read"
                                } else {
                                    "gvnix.snapshot.write"
                                })
                                .class(if sp.is_diff() {
                                    ActionClass::Read
                                } else {
                                    ActionClass::Write
                                })
                                .resource(Resource::Path(sp.path().to_path_buf())),
                            );
                            if query.is_none() {
                                query = StageQuery::parse(&[], &[]).ok();
                            }
                        }
                        let snap_diff = snap_plan.as_ref().is_some_and(|p| p.is_diff());
                        // An endless output (`tail -f`) cannot feed whole-input operators
                        // (02 §13.2): refused before anything runs.
                        // a subscription that never ends (02 §7.1.3) makes the stage's
                        // output endless too
                        let unbounded = applet.unbounded(&parsed)
                            || in_ports[spec_i].iter().any(InPort::unbounded);
                        if unbounded
                            && let Some((origin, what)) = query
                                .as_ref()
                                .and_then(|q| q.whole_input(gvnix_sql::FunctionRegistry::builtin()))
                        {
                            return Err(refuse(
                                format!(
                                    "{name}: {origin}: {what} needs the whole input, and this \
                                     command's output never ends (only WHERE, SELECT, DISTINCT \
                                     and LIMIT work on it)"
                                ),
                                2,
                            ));
                        }
                        // `at=output`: the query runs on the decoded records, after the
                        // applet, not on the applet's own rows.
                        // ... and an applet that writes records (`from jsonl`) is decoded after,
                        // with its format.
                        let decode_after = match (&in_spec, in_at, applet.output_format(&parsed)) {
                            (Some(i), Some(At::Output), _) => Some((i.fmt.clone(), query.take())),
                            (_, _, Some(f)) => Some((f.to_string(), query.take())),
                            _ => None,
                        };
                        let describe = |req: &Requirements| {
                            applet
                                .describe(&parsed, &[upstream.clone()], req, &plan)
                                .map_err(|e| refuse(format!("{name}: {e}"), 1))
                        };
                        // Pushdown (02 §4): what the query reads, or what the next stage
                        // reads of its rows, becomes the applet's requirements.
                        // `Need::AllPlus` needs the applet's own presence first, so that is
                        // a second (pure) describe.
                        // Fields named in `--out_*` conditions are computed (02 §6).
                        // ... and so are the fields an `--emit 'fmt:…'` template prints.
                        let mut route_fields: Vec<String> = gvnix
                            .out_rules
                            .iter()
                            .flat_map(gvnix_plan::RouteCond::fields)
                            .collect();
                        if let Some(t) = gvnix.emit.as_deref().and_then(|e| e.strip_prefix("fmt:"))
                        {
                            route_fields.extend(gvnix_formats::template_fields(t));
                        }
                        let need = match query.as_ref().map(StageQuery::need) {
                            Some(n) => Some(n.with(&route_fields)),
                            None => needs.get(spec_i).cloned().flatten(),
                        };
                        // a snapshot stores what the applet computes by default, the query's
                        // fields and the key; a diff asks for the snapshot's fields (the
                        // query and routes read the diff rows, not the applet's)
                        let need = match &snap_plan {
                            None => need,
                            Some(crate::snapshot::Plan::Write { .. }) => Some(
                                match need {
                                    Some(Need::Fields(f)) => Need::AllPlus(f),
                                    Some(n) => n,
                                    None => Need::All,
                                }
                                .with(&snap_key)
                                .with(&snap_cheap),
                            ),
                            Some(crate::snapshot::Plan::Diff { stored, .. }) => Some(Need::Fields(
                                stored.fields.iter().map(|(n, _)| n.clone()).collect(),
                            )),
                        };
                        // api-0.168: whether the rows end as the command's own text
                        let text = gvnix.emit.as_deref().is_none_or(|e| e == "text")
                            && gvnix.out_rules.is_empty()
                            && snap_plan.is_none();
                        let all = Requirements {
                            text,
                            ..Default::default()
                        };
                        let mut req = match need {
                            None | Some(Need::All) => all,
                            Some(need) => {
                                let d0 = describe(&all)?;
                                Requirements {
                                    fields: need.fields(&d0.schema.present_names()),
                                    ..all
                                }
                            }
                        };
                        let mut d = describe(&req)?;
                        // Predicate pushdown (02 §4): the first fragment's `WHERE` terms that
                        // read only fields the applet knows early. Told them, `describe`
                        // runs once more (it is pure); the query stage still applies the
                        // whole `WHERE`, so the applet may skip rows, never add them.
                        let mut early_terms = Vec::new();
                        // (not with --snapshot/--diff: the applet's rows are stored or compared
                        // whole)
                        if let (Some(q), FilterSupport::Fields(early)) = (
                            query.as_ref().filter(|_| snap_plan.is_none()),
                            d.supports.filter_pushdown,
                        ) {
                            early_terms = q.early_terms(early);
                            if !early_terms.is_empty() {
                                req.filters = early_terms.iter().map(|t| t.to_string()).collect();
                                d = describe(&req)?;
                            }
                        }
                        let early = match d.supports.filter_pushdown {
                            FilterSupport::Fields(_) => gvnix_plan::EarlyFilter::compile(
                                &early_terms,
                                &d.schema,
                                gvnix_sql::FunctionRegistry::builtin(),
                                PlatformSet::current(),
                                stage_env.clone(),
                            ),
                            FilterSupport::None => None,
                        };
                        if decode_after.is_none()
                            && snap_plan.is_none()
                            && d.schema.id == Schema::text().id
                            && let Some(p) = whole_output_port(&gvnix, &routing.out)
                        {
                            query = None;
                            out_port = Some(p);
                        }
                        rows_in = input_rows;
                        rows_out = d.output == gvnix_applet_api::OutputKind::Rows;
                        lowering = d.lowering.clone();
                        if let Some(q) = query {
                            // A text applet's output reaches the query stage as bytes, read
                            // as full `gvnix.text@1` rows: `line` and `lineno` both exist,
                            // whatever the applet's presence mask says about its own rows.
                            let rows_schema = if d.schema.id == Schema::text().id {
                                Schema::text()
                            } else {
                                d.schema.clone()
                            };
                            let mut diff_rows = None;
                            let snap = match snap_plan {
                                None => None,
                                Some(crate::snapshot::Plan::Write { r, path }) => {
                                    let tty = gvnix_sys::sys()
                                        .is_terminal(gvnix_sys::Stream::Stderr)
                                        || sess
                                            .env
                                            .get(&OsString::from("GVNIX_TEST_STDERR_TTY"))
                                            .is_some_and(|v| !v.is_empty());
                                    let replaces = path.exists();
                                    // a key field these arguments do not compute (du's
                                    // `is_total` without -c) is left out of the key
                                    let first = snap_key.first().cloned().unwrap_or_default();
                                    snap_key.retain(|k| {
                                        d.schema.field_id(k).is_some_and(|i| d.schema.is_present(i))
                                    });
                                    if snap_key.is_empty() {
                                        return Err(refuse(
                                            format!(
                                                "{name}: --snapshot: the key field '{first}' is not computed"
                                            ),
                                            2,
                                        ));
                                    }
                                    Some(Box::new(crate::snapshot::SnapJob::Write {
                                        label: r.name.clone(),
                                        path,
                                        meta: Box::new(crate::snapshot::Meta {
                                            applet: applet.meta().name.to_string(),
                                            schema: d.schema.id.to_string(),
                                            command: crate::snapshot::command_text(&spec.argv),
                                            created: sess.now_ns,
                                            key: snap_key.clone(),
                                            rows: 0,
                                            gvnix: env!("CARGO_PKG_VERSION").to_string(),
                                        }),
                                        fields: crate::snapshot::stored_fields(&d.schema),
                                        notice: tty.then(|| {
                                            crate::snapshot::shown(&r, applet.meta().name)
                                        }),
                                        replaces,
                                    }))
                                }
                                Some(crate::snapshot::Plan::Diff { r, stored, .. }) => {
                                    let mut differ = crate::snapshot::Differ::new(
                                        *stored,
                                        &d.schema,
                                        &gvnix.diff_ignore,
                                    )
                                    .map_err(|m| {
                                        refuse(format!("{name}: --diff {}: {m}", r.name), 2)
                                    })?;
                                    let wanted = match q.need().with(&route_fields) {
                                        Need::All => Vec::new(),
                                        Need::AllPlus(f) | Need::Fields(f) => f,
                                    };
                                    differ.carry(&d.schema, &wanted);
                                    diff_rows = Some(differ.schema());
                                    Some(Box::new(crate::snapshot::SnapJob::Diff {
                                        differ: Box::new(differ),
                                        fail_on_change: gvnix.fail_on_change,
                                    }))
                                }
                            };
                            // --diff: the query reads the change rows (gvnix.diff@1)
                            let q_schema = diff_rows.unwrap_or_else(|| rows_schema.clone());
                            let compiled = q
                                .compile(
                                    &q_schema,
                                    gvnix_sql::FunctionRegistry::builtin(),
                                    PlatformSet::current(),
                                )
                                .map_err(|e| refuse(query_message(&name, &e, &gvnix), 1))?;
                            // the applet's formatter renders only its own rows
                            let applet_fmt = compiled.keeps_schema && !snap_diff;
                            // A query that keeps the rows as they are writes the fields the
                            // applet computes (`echo` has no `lineno`); a projection writes
                            // its own.
                            let enc_schema = if snap_diff {
                                &compiled.schema
                            } else if compiled.keeps_schema {
                                &d.schema
                            } else {
                                &compiled.schema
                            };
                            let encoder = emit_encoder(&name, &gvnix, enc_schema)?;
                            let encoded = encoder.is_some();
                            let routes = if gvnix.out_rules.is_empty() {
                                None
                            } else {
                                let names: Vec<&str> =
                                    routing.out.iter().map(|(n, _)| n.as_str()).collect();
                                let router = gvnix_plan::Router::compile(
                                    &gvnix.out_rules,
                                    false,
                                    |p| names.iter().position(|n| *n == p).unwrap_or(0),
                                    &compiled.schema,
                                    gvnix_sql::FunctionRegistry::builtin(),
                                    PlatformSet::current(),
                                    stage_env.clone(),
                                )
                                .map_err(|e| refuse(query_message(&name, &e, &gvnix), 1))?;
                                let policy = port_policy(
                                    &routing.out,
                                    &names.iter().map(|n| n.to_string()).collect::<Vec<_>>(),
                                );
                                let mut ports = Vec::new();
                                for (pname, spec) in &routing.out {
                                    // a port writes what the stage writes, unless its URI
                                    // says `?format=`
                                    let f = match spec.format.as_deref().or(gvnix.emit.as_deref()) {
                                        Some(f) if f != "text" => encoder_formatter(f, enc_schema)
                                            .map_err(|m| {
                                                refuse(format!("{name}: --port {pname}: {m}"), 2)
                                            })?,
                                        _ if applet_fmt => {
                                            applet.text_formatter(&parsed, &rows_schema)
                                        }
                                        _ => None,
                                    };
                                    ports.push(PortOut {
                                        name: pname.clone(),
                                        spec: spec.clone(),
                                        fmt: f,
                                    });
                                }
                                Some(Box::new(OutRoutes {
                                    rules: gvnix.out_rules.clone(),
                                    router,
                                    ports,
                                    policy,
                                }))
                            };
                            let fmt = if let Some(e) = encoder {
                                Some(e)
                            } else if applet_fmt {
                                applet.text_formatter(&parsed, &rows_schema)
                            } else {
                                None
                            };
                            query_stage = Some(Stage {
                                prog: name.clone(),
                                argv: Vec::new(),
                                redirs: Vec::new(),
                                rows_in: true,
                                rows_out: !encoded,
                                lowering: gvnix_plan::PlanFragment::Opaque,
                                spec: spec_i,
                                seed: seeds[spec_i],
                                store: stores[spec_i],
                                secrets: secret_opts[spec_i].clone(),
                                in_port: Vec::new(),
                                out_port: None,
                                encoded,
                                schema: compiled.schema.clone(),
                                kind: Kind::Query {
                                    store,
                                    prog: applet.meta().name,
                                    compiled: Box::new(compiled),
                                    input: rows_schema,
                                    fmt,
                                    env: stage_env.clone(),
                                    routes,
                                    texts: q.parts.iter().map(|(o, _)| o.to_string()).collect(),
                                    emit: gvnix.emit.clone(),
                                    snap,
                                },
                            });
                        }
                        let err_routes = if gvnix.err_rules.is_empty() {
                            None
                        } else {
                            let names: Vec<&str> =
                                routing.err.iter().map(|(n, _)| n.as_str()).collect();
                            let router = gvnix_plan::Router::compile(
                                &gvnix.err_rules,
                                true,
                                |p| names.iter().position(|n| *n == p).unwrap_or(0),
                                &Schema::err(),
                                gvnix_sql::FunctionRegistry::builtin(),
                                PlatformSet::current(),
                                stage_env.clone(),
                            )
                            .map_err(|e| refuse(query_message(&name, &e, &gvnix), 1))?;
                            let emit = gvnix.emit.clone().filter(|e| e != "text");
                            let mut ports = Vec::new();
                            for (pname, spec) in &routing.err {
                                let f = spec.format.clone().or_else(|| emit.clone());
                                if let Some(f) = &f {
                                    gvnix_formats::encoder(f, &Schema::err()).map_err(|m| {
                                        refuse(format!("{name}: --port {pname}: --emit: {m}"), 2)
                                    })?;
                                }
                                ports.push((pname.clone(), spec.clone(), f));
                            }
                            Some(Box::new(ErrRoutes {
                                rules: gvnix.err_rules.clone(),
                                router,
                                ports,
                            }))
                        };
                        // `from FORMAT` only hands its input on. With several inputs (or for
                        // the column `source`) the decoder reads them itself: each has its
                        // own fields, its own CSV header and its own end.
                        let by_source = decode_after.as_ref().is_some_and(|(_, q)| {
                            let asked = q.as_ref().is_some_and(|q| match q.need() {
                                Need::Fields(f) | Need::AllPlus(f) => {
                                    f.iter().any(|n| n == crate::decode::SOURCE)
                                }
                                Need::All => false,
                            });
                            let n = in_ports[spec_i].len();
                            let many = in_ports[spec_i].iter().any(InPort::is_pattern);
                            let own = in_ports[spec_i].iter().any(InPort::has_own_fields);
                            n > 1 || many || own || (n == 1 && asked && !unbounded)
                        });
                        if by_source && applet.output_format(&parsed).is_none() {
                            return Err(refuse(
                                format!(
                                    "{name}: --in …,at=output takes one input; for several use \
                                     at=input, or: gvnix from FORMAT --port in=… --port in=…"
                                ),
                                2,
                            ));
                        }
                        if by_source
                            && applet
                                .actions(&parsed, &plan)
                                .iter()
                                .any(|a| !a.resources.is_empty())
                        {
                            return Err(refuse(
                                format!(
                                    "{name}: --port in= and a FILE both give the input (a file \
                                     can be one of several: --port in=file:NAME)"
                                ),
                                2,
                            ));
                        }
                        if by_source && err_routes.is_some() {
                            return Err(refuse(
                                format!("{name}: --err_… does not work with several inputs yet"),
                                2,
                            ));
                        }
                        direct = by_source;
                        if let Some((fmt, q)) = decode_after {
                            let emit = gvnix.emit.clone().unwrap_or_else(|| fmt.clone());
                            // declared fields: the query, routes and --emit are checked now,
                            // before anything runs, and (without an --emit) the next stage
                            // gets rows of a known schema (`from jsonl f --schema @s | cut -f msg`)
                            let mut decl_out: Option<Arc<Schema>> = None;
                            if let Some(d) = &declared {
                                let out_schema = match &q {
                                    Some(q) => q
                                        .compile(
                                            &d.schema,
                                            gvnix_sql::FunctionRegistry::builtin(),
                                            PlatformSet::current(),
                                        )
                                        .map_err(|e| refuse(query_message(&name, &e, &gvnix), 1))?
                                        .schema
                                        .clone(),
                                    None => d.schema.clone(),
                                };
                                gvnix_plan::Router::compile(
                                    &gvnix.out_rules,
                                    false,
                                    |_| 0,
                                    &out_schema,
                                    gvnix_sql::FunctionRegistry::builtin(),
                                    PlatformSet::current(),
                                    stage_env.clone(),
                                )
                                .map_err(|e| refuse(query_message(&name, &e, &gvnix), 1))?;
                                encoder_formatter(&emit, &out_schema)
                                    .map_err(|m| refuse(format!("{name}: {m}"), 2))?;
                                decl_out = Some(out_schema);
                            }
                            let late = decl_out.is_none() && late_rows_ok[spec_i];
                            let rows_after = (decl_out.is_some() || late) && gvnix.emit.is_none();
                            // routes on the decoded records: bound at run time, when the
                            // fields are known
                            let decode_routes = (!gvnix.out_rules.is_empty()).then(|| {
                                let names: Vec<String> =
                                    routing.out.iter().map(|(n, _)| n.clone()).collect();
                                crate::decode::DecodeRoutes {
                                    rules: gvnix.out_rules.clone(),
                                    ports: routing.out.clone(),
                                    policy: port_policy(&routing.out, &names),
                                }
                            });
                            query_stage = Some(Stage {
                                prog: name.clone(),
                                argv: Vec::new(),
                                redirs: Vec::new(),
                                kind: Kind::Decode(Box::new(crate::decode::DecodeJob {
                                    prog: applet.meta().name,
                                    label: if in_at == Some(At::Output) {
                                        format!("--in {fmt}")
                                    } else {
                                        fmt.clone()
                                    },
                                    fmt,
                                    query: q,
                                    emit: Some(emit),
                                    env: stage_env.clone(),
                                    routes: decode_routes,
                                    declared: declared.clone(),
                                    schema_required: gvnix.schema_required,
                                    gate: None,
                                    follow: unbounded,
                                    sources: None,
                                })),
                                schema: match (&decl_out, rows_after) {
                                    (Some(s), true) => s.clone(),
                                    // the fields come with the rows (see `late_rows_ok`)
                                    (None, true) => Arc::new(Schema::new(
                                        gvnix_core::SchemaId::new("gvnix.in", "1"),
                                        Vec::new(),
                                    )),
                                    _ => Schema::text(),
                                },
                                rows_in: false,
                                rows_out: rows_after,
                                lowering: gvnix_plan::PlanFragment::Opaque,
                                spec: spec_i,
                                seed: seeds[spec_i],
                                store: stores[spec_i],
                                secrets: secret_opts[spec_i].clone(),
                                in_port: Vec::new(),
                                out_port: None,
                                encoded: !rows_after,
                            });
                        }
                        (
                            Kind::Native {
                                applet,
                                parsed,
                                early,
                                err_routes,
                            },
                            d.schema,
                        )
                    }
                }
            }
            Some(_) => {
                actions.push(exec_action(&name));
                (Kind::Legacy, Schema::text())
            }
            None => {
                actions.push(exec_action(&name));
                (Kind::External, Schema::text())
            }
        };
        upstream = schema.clone();
        let mut redirs = spec.redirs;
        if let Some(mut q) = query_stage {
            // The query stage writes where the applet would have: `>` moves to it; `2>`
            // stays with the applet and applies to the query stage too.
            q.redirs = redirs.iter().filter(|r| r.fd != 0).cloned().collect();
            redirs.retain(|r| r.fd != 1);
            upstream = q.schema.clone();
            if direct {
                q.argv = spec.argv;
                q.in_port = std::mem::take(&mut in_ports[spec_i]);
                stages.push(q);
                continue;
            }
            stages.push(Stage {
                prog: name,
                argv: spec.argv,
                redirs,
                kind,
                schema,
                rows_in,
                rows_out: true,
                lowering,
                spec: spec_i,
                seed: seeds[spec_i],
                store: stores[spec_i],
                secrets: secret_opts[spec_i].clone(),
                in_port: std::mem::take(&mut in_ports[spec_i]),
                out_port: out_port.take(),
                encoded: false,
            });
            stages.push(q);
            continue;
        }
        stages.push(Stage {
            prog: name,
            argv: spec.argv,
            redirs,
            kind,
            schema,
            rows_in,
            rows_out,
            lowering,
            spec: spec_i,
            seed: seeds[spec_i],
            store: stores[spec_i],
            secrets: secret_opts[spec_i].clone(),
            in_port: std::mem::take(&mut in_ports[spec_i]),
            out_port: out_port.take(),
            encoded: false,
        });
    }
    Ok((stages, actions))
}

/// The stage's `--sql`/`--select`, parsed (`None` without them). `@file` and `@name`
/// fragments are read here, at plan time, and recorded as `gvnix.sql.read` actions.
fn stage_query(
    sess: &Session,
    name: &str,
    o: &GvnixOpts,
    actions: &mut Vec<Action>,
) -> Result<Option<StageQuery>, Refusal> {
    if o.sql.is_empty() && o.select.is_empty() {
        // `--emit FMT` or `--out_*` alone is a query that keeps every row: its stage writes
        // the format and routes the rows.
        let identity = emits(o) || !o.out_rules.is_empty();
        return Ok(identity.then(|| StageQuery::parse(&[], &[]).ok()).flatten());
    }
    let mut texts = Vec::with_capacity(o.sql.len());
    for t in &o.sql {
        let env = |k: &str| sess.env.get(&OsString::from(k)).cloned();
        let (text, file) = crate::query::resolve_sql(t, &sess.cwd, &env)
            .map_err(|m| refuse(format!("{name}: {m}"), 1))?;
        if let Some(f) = file {
            actions.push(
                Action::new("gvnix.sql.read")
                    .class(ActionClass::Read)
                    .resource(Resource::Path(f)),
            );
        }
        texts.push(text);
    }
    StageQuery::parse(&texts, &o.select)
        .map(Some)
        .map_err(|e| refuse(query_message(name, &e, o), 1))
}

/// `<applet>: --sql '…': column 7: …`, naming the applet where the planner says "this stage".
fn query_message(name: &str, e: &gvnix_plan::QueryError, o: &GvnixOpts) -> String {
    // `gvnix sql`'s own query: quote it as written (the fragment only blanks out its FROM,
    // so the column is the same)
    if let (Some((q, rest)), gvnix_plan::Origin::Sql(s)) = (&o.sql_query, &e.origin)
        && s == rest
    {
        return format!("{name}: '{q}': {}", e.err);
    }
    let m = e.to_string().replace(
        "is not computed by this stage",
        &format!("is not computed by {name} with these arguments"),
    );
    format!("{name}: {m}")
}

/// Whether `--emit` asks for an encoder (anything but the applet's own `text`).
fn emits(o: &GvnixOpts) -> bool {
    o.emit.as_deref().is_some_and(|e| e != "text")
}

/// The `--emit` encoder for rows of `schema`, as the query stage's formatter (C4.4).
fn emit_encoder(
    name: &str,
    o: &GvnixOpts,
    schema: &Arc<Schema>,
) -> Result<Option<Box<dyn gvnix_applet_api::TextFormatter>>, Refusal> {
    let Some(e) = o.emit.as_deref() else {
        return Ok(None);
    };
    encoder_formatter(e, schema).map_err(|m| refuse(format!("{name}: {m}"), 2))
}

/// The `TextFormatter` that writes `fmt` (`None` for `text`: the applet's own, or the
/// default row rendering).
pub(crate) fn encoder_formatter(
    fmt: &str,
    schema: &Schema,
) -> Result<Option<Box<dyn gvnix_applet_api::TextFormatter>>, String> {
    let enc = gvnix_formats::encoder(fmt, schema).map_err(|m| format!("--emit: {m}"))?;
    Ok(enc.map(|enc| -> Box<dyn gvnix_applet_api::TextFormatter> {
        Box::new(EmitFormatter {
            enc,
            // a log without records still says what it would hold
            always: fmt == "jsonl+schema",
            header_done: false,
            buf: Vec::new(),
        })
    }))
}

/// An [`gvnix_formats::Encoder`] where the output expects a `TextFormatter`.
struct EmitFormatter {
    enc: Box<dyn gvnix_formats::Encoder>,
    always: bool,
    header_done: bool,
    buf: Vec<u8>,
}

impl EmitFormatter {
    fn header_once(&mut self, w: &mut gvnix_applet_api::TextWriter<'_>) -> io::Result<()> {
        if !self.header_done {
            self.header_done = true;
            self.buf.clear();
            self.enc.header(&mut self.buf);
            w.write_all(&self.buf)?;
        }
        Ok(())
    }
}

impl gvnix_applet_api::TextFormatter for EmitFormatter {
    fn header(&mut self, w: &mut gvnix_applet_api::TextWriter<'_>) -> io::Result<()> {
        self.header_once(w)
    }
    fn row(
        &mut self,
        r: &gvnix_applet_api::RowRef<'_>,
        w: &mut gvnix_applet_api::TextWriter<'_>,
    ) -> io::Result<()> {
        self.header_once(w)?;
        self.buf.clear();
        self.enc.row(r.schema(), r.values(), &mut self.buf);
        w.write_all(&self.buf)
    }
    fn header_without_rows(&self) -> bool {
        self.always
    }
    fn footer(&mut self, w: &mut gvnix_applet_api::TextWriter<'_>) -> io::Result<()> {
        self.header_once(w)
    }
}

/// A port profile (`@scheme/name`), as the session and `--profile` have it.
fn resolve_port(
    sess: &Session,
    o: &GvnixOpts,
    uri: &str,
) -> Result<crate::profile::Resolved, String> {
    let env = |k: &str| sess.env.get(&OsString::from(k)).cloned();
    let dirs = crate::config::search_path(&sess.cwd, &env);
    let env_profile = env("GVNIX_PROFILE")
        .and_then(|v| v.into_string().ok())
        .filter(|v| !v.is_empty());
    let prof = o.profile.clone().or(env_profile);
    crate::profile::resolve(uri, prof.as_deref(), &dirs)
}

/// The entries of `schemas:` for a port, and the select for what they leave without one.
type PortFields = (Vec<gvnix_ports::SchemaFor>, Option<String>);

/// The schemas of a stage's inputs (F47): one for all, or a list for each `--port in=`.
/// `?schema=` goes before `--schema`, and that before the port's profile. `own`: an input may
/// say its fields itself, so one without is found when it is read.
fn schemas(
    sess: &Session,
    name: &str,
    o: &GvnixOpts,
    records: bool,
    own: bool,
) -> Result<(Option<String>, Vec<PortFields>), Refusal> {
    use gvnix_ports::SchemaFor;
    let no_records = |what: &str| {
        refuse(
            format!("{name}: {what} describes decoded records: use it with --in FMT (or from FMT)"),
            2,
        )
    };
    if !records {
        if o.schema.is_some() {
            return Err(no_records("--schema"));
        }
        if o.schema_required {
            return Err(no_records("--schema-required"));
        }
    }
    let mut all: Vec<PortFields> = Vec::new();
    for (_, uri) in o.ports.iter().filter(|(p, _)| p == "in") {
        let spec = match uri.starts_with('@') {
            true => resolve_port(sess, o, uri).map(|r| r.spec),
            false => gvnix_ports::parse_port_uri(uri),
        };
        let Ok(spec) = spec else {
            // told when the ports are bound
            return Ok((o.schema.clone(), Vec::new()));
        };
        if spec.schema.is_some() && !records {
            return Err(no_records("--port in: schema="));
        }
        if spec.select.is_some() && !records && !uri.starts_with('@') {
            return Err(no_records("--port in: select="));
        }
        let list = match (spec.schema.as_deref(), o.schema.as_deref()) {
            (Some("none"), _) => Vec::new(),
            (Some(s), _) | (None, Some(s)) => vec![SchemaFor::all(s)],
            (None, None) => spec.schemas,
        };
        if list.iter().all(|s| s.schema.is_empty()) && o.schema_required && !own {
            return Err(refuse(
                format!(
                    "{name}: --port in: no schema for {} (--schema-required): schema= in the \
                     port, schema: in its profile, or --schema",
                    gvnix_auth::redact_command(&format!("in={uri}")).split_off(3)
                ),
                2,
            ));
        }
        all.push((list, spec.select));
    }
    if !records {
        return Ok((None, Vec::new()));
    }
    if all.is_empty() && o.schema.is_none() && o.schema_required && !own {
        return Err(refuse(
            format!("{name}: no schema for the input (--schema-required): --schema @NAME"),
            2,
        ));
    }
    let plain = all
        .iter()
        .all(|(l, s)| s.is_none() && l.iter().all(|e| e.select.is_none()));
    match all.first().map(|(l, _)| l.as_slice()) {
        None => Ok((o.schema.clone(), Vec::new())),
        // the same for all: as --schema
        Some([s]) if plain && s.is_for_all() && all.iter().all(|a| *a == all[0]) => {
            Ok((Some(s.schema.clone()), Vec::new()))
        }
        _ => Ok((None, all)),
    }
}

/// The stage's `--port` bindings, checked against its rules (02 §6): every rule's port is
/// bound, every bound port is used, and no port takes both rows and error records. File
/// ports are `port.write` actions, authorized with the rest of the plan.
fn route_plan(
    sess: &Session,
    name: &str,
    o: &GvnixOpts,
    actions: &mut Vec<Action>,
) -> Result<RoutePlan, Refusal> {
    let mut bound: Vec<(String, gvnix_ports::PortSpec)> = Vec::new();
    let mut input: Vec<InPort> = Vec::new();
    for (p, uri) in &o.ports {
        if bound.iter().any(|(n, _)| n == p) {
            return Err(refuse(format!("{name}: --port {p}: bound twice"), 2));
        }
        // 02 §10: a password inside a URI is refused (development: --allow-inline-secrets),
        // and is never repeated in a message either way
        let redacted = gvnix_secrets::inline_secret(uri);
        if let Some(r) = &redacted
            && !o.allow_inline_secrets
            && !sess.config.secrets.allow_inline
        {
            return Err(refuse(
                format!(
                    "{name}: --port {p}: '{r}' has a password in it; keep it in a secret \
                     (@cred:NAME in a port profile, $GVNIX_HOME/creds/NAME.yml) or, for \
                     development only, pass --allow-inline-secrets"
                ),
                2,
            ));
        }
        let shown = redacted.unwrap_or_else(|| uri.clone());
        let spec = if uri.starts_with('@') {
            // a port profile (02 §7.1, C4.9): reading it is an action; with a secret inside,
            // an action on that secret too
            let r = resolve_port(sess, o, uri)
                .map_err(|m| refuse(format!("{name}: --port {p}: {m}"), 2))?;
            for f in &r.files {
                actions.push(
                    Action::new("port.profile.read")
                        .class(ActionClass::Read)
                        .resource(Resource::Path(f.clone())),
                );
            }
            if r.secret {
                actions.push(
                    Action::new("port.profile.read")
                        .class(ActionClass::Read)
                        .resource(Resource::Secret(r.name.clone())),
                );
            }
            r.spec
        } else {
            gvnix_ports::parse_port_uri(uri).map_err(|m| {
                refuse(
                    format!("{name}: --port {p}: {}", m.replace(uri.as_str(), &shown)),
                    2,
                )
            })?
        };
        if let gvnix_ports::PortTarget::File(f) = &spec.target {
            let (action, class) = match p == "in" {
                true => ("port.read", ActionClass::Read),
                false => ("port.write", ActionClass::Write),
            };
            actions.push(
                Action::new(action)
                    .class(class)
                    .resource(Resource::Path(gvnix_sys::absolutize(&sess.cwd, f))),
            );
        }
        if let gvnix_ports::PortTarget::S3(t) = &spec.target
            && let Some(ca) = &t.ca
        {
            actions.push(
                Action::new("s3.ca.read")
                    .class(ActionClass::Read)
                    .resource(Resource::Path(crate::s3::ca_path(&sess.env, &sess.cwd, ca))),
            );
        }
        if let gvnix_ports::PortTarget::Http(t) = &spec.target
            && let Some(ca) = &t.ca
        {
            actions.push(
                Action::new("http.ca.read")
                    .class(ActionClass::Read)
                    .resource(Resource::Path(crate::s3::ca_path(&sess.env, &sess.cwd, ca))),
            );
        }
        if let gvnix_ports::PortTarget::Nats(t) = &spec.target
            && let Some(ca) = &t.ca
        {
            actions.push(
                Action::new("nats.ca.read")
                    .class(ActionClass::Read)
                    .resource(Resource::Path(crate::s3::ca_path(&sess.env, &sess.cwd, ca))),
            );
        }
        if p == "in" {
            // 02 §7.1, §7.1.3: the stage's input from a port (an S3 object or a NATS
            // subscription in this release; MQTT ports are output only)
            if spec.format.is_some() {
                return Err(refuse(
                    format!("{name}: --port in: format= is for outputs; use --in FORMAT"),
                    2,
                ));
            }
            let skip = match &spec.on_error {
                gvnix_ports::OnError::Fail => false,
                gvnix_ports::OnError::Skip => true,
                _ => {
                    return Err(refuse(
                        format!("{name}: --port in: on_error= is fail or skip for an input"),
                        2,
                    ));
                }
            };
            let from = match spec.target {
                gvnix_ports::PortTarget::S3(t) => {
                    actions.push(
                        Action::new("s3.get")
                            .class(ActionClass::Read)
                            .resource(Resource::Host(t.uri())),
                    );
                    InFrom::S3(t)
                }
                gvnix_ports::PortTarget::Nats(t) => {
                    gvnix_nats::valid_filter(&t.subject).map_err(|m| {
                        refuse(format!("{name}: --port in: {}: {m}", t.server()), 2)
                    })?;
                    actions.push(
                        Action::new("nats.subscribe")
                            .class(ActionClass::Read)
                            .resource(Resource::Host(t.uri())),
                    );
                    InFrom::Nats(t)
                }
                gvnix_ports::PortTarget::Http(t) => {
                    actions.push(
                        Action::new("http.get")
                            .class(ActionClass::Read)
                            .resource(Resource::Host(t.uri())),
                    );
                    InFrom::Http(t)
                }
                gvnix_ports::PortTarget::File(f) => InFrom::File(f),
                _ => {
                    return Err(refuse(
                        format!(
                            "{name}: --port in: takes a file, an s3:// object, an https:// \
                             address or a nats:// subject"
                        ),
                        2,
                    ));
                }
            };
            input.push(InPort {
                from,
                how: spec.compress,
                skip,
                any: spec.any_order,
                parallel: spec.parallel,
                schemas: Arc::default(),
                select: None,
            });
            if input.len() > 1 && input.iter().any(|i| matches!(i.from, InFrom::Nats(_))) {
                return Err(refuse(
                    format!(
                        "{name}: --port in: a nats:// subject cannot be one of several inputs yet"
                    ),
                    2,
                ));
            }
            continue;
        }
        if spec.any_order
            || spec.parallel.is_some()
            || spec.schema.is_some()
            || (spec.select.is_some() && !uri.starts_with('@'))
        {
            return Err(refuse(
                format!(
                    "{name}: --port {p}: order=, parallel=, schema= and select= are for --port in="
                ),
                2,
            ));
        }
        if spec.on_error == gvnix_ports::OnError::Skip {
            return Err(refuse(
                format!("{name}: --port {p}: on_error=skip is for --port in="),
                2,
            ));
        }
        if let gvnix_ports::PortTarget::Http(t) = &spec.target {
            return Err(refuse(
                format!(
                    "{name}: --port {p}: {}: a web address is for --port in=",
                    t.uri()
                ),
                2,
            ));
        }
        if let gvnix_ports::PortTarget::S3(t) = &spec.target
            && t.key.contains('*')
        {
            return Err(refuse(
                format!("{name}: --port {p}: {}: * is for --port in=", t.uri()),
                2,
            ));
        }
        if let gvnix_ports::PortTarget::S3(t) = &spec.target {
            // 02 §7.1: the object; each connection is a net.connect at run time
            actions.push(
                Action::new("s3.put")
                    .class(ActionClass::Write)
                    .resource(Resource::Host(t.uri())),
            );
        }
        if let gvnix_ports::PortTarget::Mqtt(t) = &spec.target {
            // 02 §7.1.2: the broker and topic template; each connection a net.connect
            actions.push(
                Action::new("mqtt.publish")
                    .class(ActionClass::Write)
                    .resource(Resource::Host(t.uri())),
            );
            if let Some(ca) = &t.ca {
                actions.push(
                    Action::new("mqtt.ca.read")
                        .class(ActionClass::Read)
                        .resource(Resource::Path(crate::s3::ca_path(&sess.env, &sess.cwd, ca))),
                );
            }
        }
        if let gvnix_ports::PortTarget::Nats(t) = &spec.target {
            // 02 §7.1.3: the server and subject template (`$KV.…` for kv=); each
            // connection a net.connect
            actions.push(
                Action::new("nats.publish")
                    .class(ActionClass::Write)
                    .resource(Resource::Host(t.uri())),
            );
        }
        if let gvnix_ports::PortTarget::Telegram(t) = &spec.target {
            // 02 §7.1.4: each chat; the connection a net.connect
            for c in &t.chats {
                actions.push(
                    Action::new("telegram.send")
                        .class(ActionClass::Write)
                        .resource(Resource::Host(format!("telegram://{c}"))),
                );
            }
        }
        bound.push((p.clone(), spec));
    }
    let uses = |rules: &[gvnix_plan::RouteCond], p: &str| rules.iter().any(|r| r.port == p);
    // `on_error=port:Y`: Y is a dead-letter port of the same kind of rule as the port it backs
    let dead_for = |p: &str| -> Option<String> {
        bound.iter().find_map(|(n, s)| match &s.on_error {
            gvnix_ports::OnError::Port(y) if y == p => Some(n.clone()),
            _ => None,
        })
    };
    for (n, s) in &bound {
        if let gvnix_ports::OnError::Port(y) = &s.on_error
            && (y == n || !bound.iter().any(|(m, _)| m == y))
        {
            return Err(refuse(
                format!("{name}: --port {n}: on_error=port:{y} names no other bound port"),
                2,
            ));
        }
    }
    for (rules, err) in [(&o.out_rules, false), (&o.err_rules, true)] {
        for r in rules.iter() {
            if !bound.iter().any(|(n, _)| *n == r.port) {
                return Err(refuse(
                    format!(
                        "{name}: {}: no --port {}=URI binding (rows are never dropped silently)",
                        r.flag(err),
                        r.port
                    ),
                    2,
                ));
            }
        }
    }
    let mut plan = RoutePlan {
        out: Vec::new(),
        err: Vec::new(),
        input,
    };
    let backs = |p: &str| -> (bool, bool) {
        match dead_for(p) {
            Some(n) => (uses(&o.out_rules, &n), uses(&o.err_rules, &n)),
            None => (false, false),
        }
    };
    for (p, spec) in bound.clone() {
        let (bo, be) = backs(&p);
        match (uses(&o.out_rules, &p) || bo, uses(&o.err_rules, &p) || be) {
            (true, true) => {
                return Err(refuse(
                    format!(
                        "{name}: port {p} is used by both --out_ and --err_ rules; give each \
                         its own port"
                    ),
                    2,
                ));
            }
            (true, false) => plan.out.push((p, spec)),
            (false, true) => plan.err.push((p, spec)),
            (false, false) => {
                return Err(refuse(
                    format!("{name}: --port {p}: no --out_{p} or --err_{p} rule uses it"),
                    2,
                ));
            }
        }
    }
    Ok(plan)
}

/// The routed ports' names and `on_error` policies, by port index.
fn port_policy(
    ports: &[(String, gvnix_ports::PortSpec)],
    names: &[String],
) -> crate::query::PortPolicy {
    use crate::query::OnFail;
    crate::query::PortPolicy {
        names: names.to_vec(),
        on_error: ports
            .iter()
            .map(|(_, s)| match &s.on_error {
                gvnix_ports::OnError::Fail | gvnix_ports::OnError::Skip => OnFail::Stop,
                gvnix_ports::OnError::Drop => OnFail::Drop,
                gvnix_ports::OnError::Port(y) => {
                    OnFail::To(names.iter().position(|n| n == y).unwrap_or(0))
                }
            })
            .collect(),
    }
}

/// Opens a port's writer (`None` for `null:`).
fn port_writer(
    authz: &Arc<Authz>,
    cwd: &Path,
    spec: &gvnix_ports::PortSpec,
) -> Result<Option<Box<dyn Write + Send>>, Refusal> {
    use gvnix_ports::PortTarget as T;
    Ok(match &spec.target {
        T::Null => None,
        T::Stdout => Some(std_writer(Stream::Stdout)),
        T::Stderr => Some(std_writer(Stream::Stderr)),
        T::Fd(n) => Some(Box::new(gvnix_sys::inherited_fd(*n).map_err(|e| {
            refuse(
                format!("gvnix: --port fd:{n}: {}", gvnix_sys::error_text(&e)),
                1,
            )
        })?)),
        T::File(f) => {
            let r = Redir {
                fd: 1,
                kind: if spec.append {
                    RedirKind::Append
                } else {
                    RedirKind::Out
                },
                path: f.clone().into_os_string(),
            };
            Some(Box::new(open_redir(authz, cwd, &r)?))
        }
        T::S3(t) => {
            return Err(refuse(
                format!(
                    "gvnix: --port {}: an S3 object takes a stage's rows, not its error records \
                     (in this release)",
                    t.uri()
                ),
                2,
            ));
        }
        T::Mqtt(t) => {
            return Err(refuse(
                format!(
                    "gvnix: --port {}: an MQTT port takes a stage's rows, not its error records \
                     (in this release)",
                    t.uri()
                ),
                2,
            ));
        }
        T::Nats(t) => {
            return Err(refuse(
                format!(
                    "gvnix: --port {}: a NATS port takes a stage's rows, not its error records \
                     (in this release)",
                    t.uri()
                ),
                2,
            ));
        }
        T::Http(t) => {
            return Err(refuse(
                format!("gvnix: --port {}: a web address is for --port in=", t.uri()),
                2,
            ));
        }
        T::Telegram(t) => {
            return Err(refuse(
                format!(
                    "gvnix: --port {}: a Telegram port takes a stage's rows, not its error \
                     records (in this release)",
                    t.uri()
                ),
                2,
            ));
        }
    })
}

/// `out`, packed as the port wants it (`compress=`, or the ending of its name). `keep`: what
/// was written stays when the command fails.
fn packed(
    spec: &gvnix_ports::PortSpec,
    keep: bool,
    out: Box<dyn gvnix_applet_api::Committing>,
    name: &str,
) -> Result<OutputTarget, Refusal> {
    Ok(OutputTarget::Committing(match spec.packing() {
        None => out,
        Some((p, always)) => Box::new(
            gvnix_compress::stream::Packed::new(p, always, keep, out)
                .map_err(|e| refuse(format!("{name}: {e}"), 1))?,
        ),
    }))
}

fn open_port(
    authz: &Arc<Authz>,
    cwd: &Path,
    s3: &crate::s3::Stage<'_>,
    spec: &gvnix_ports::PortSpec,
) -> Result<OutputTarget, Refusal> {
    if let gvnix_ports::PortTarget::S3(t) = &spec.target {
        let w = crate::s3::writer(s3, t).map_err(|m| refuse(format!("{}: {m}", s3.name), 1))?;
        return packed(spec, false, w, s3.name);
    }
    if let gvnix_ports::PortTarget::Mqtt(t) = &spec.target {
        let p =
            crate::mqtt::publisher(s3, t).map_err(|m| refuse(format!("{}: {m}", s3.name), 1))?;
        // a topic with {field}s needs each row; otherwise the port gets what a file would
        let rows = crate::mqtt::wants_rows(t);
        if rows && spec.format.as_deref() == Some("text") {
            return Err(refuse(
                format!(
                    "{}: --port {}: a topic with {{field}}s takes rows: format=jsonl, csv, … or \
                     fmt:TEMPLATE, not text",
                    s3.name,
                    t.uri()
                ),
                2,
            ));
        }
        return Ok(OutputTarget::Port {
            port: Box::new(crate::mqtt::MsgPort::new(
                Box::new(p),
                t.topic.clone(),
                "topic",
                t.uri(),
                spec.format.clone(),
            )),
            rows,
        });
    }
    if let gvnix_ports::PortTarget::Nats(t) = &spec.target {
        let sink =
            crate::nats::publisher(s3, t).map_err(|m| refuse(format!("{}: {m}", s3.name), 1))?;
        // a subject with {field}s needs each row; otherwise the port gets what a file would
        let rows = crate::nats::wants_rows(t);
        if rows && spec.format.as_deref() == Some("text") {
            return Err(refuse(
                format!(
                    "{}: --port {}: a subject with {{field}}s takes rows: format=jsonl, csv, … \
                     or fmt:TEMPLATE, not text",
                    s3.name,
                    t.uri()
                ),
                2,
            ));
        }
        return Ok(OutputTarget::Port {
            port: Box::new(crate::nats::port(sink, t, spec.format.clone())),
            rows,
        });
    }
    if let gvnix_ports::PortTarget::Telegram(t) = &spec.target {
        let sink =
            crate::telegram::sink(s3, t).map_err(|m| refuse(format!("{}: {m}", s3.name), 1))?;
        return Ok(OutputTarget::Port {
            port: Box::new(crate::mqtt::MsgPort::new(
                Box::new(sink),
                String::new(),
                "chat",
                t.uri(),
                spec.format.clone(),
            )),
            rows: false,
        });
    }
    Ok(match port_writer(authz, cwd, spec)? {
        None => OutputTarget::Null,
        Some(w) if spec.packing().is_some() => {
            let w = Box::new(gvnix_compress::stream::Kept(w));
            packed(spec, true, w, s3.name)?
        }
        Some(w) => OutputTarget::Writer {
            w,
            // a port backed by a dead-letter port writes through, so a failure is seen at
            // the row that failed and that row goes to the other port
            eager: matches!(spec.on_error, gvnix_ports::OnError::Port(_)),
            meta: None,
            probe: None,
            sigpipe: false,
        },
    })
}

/// The `--err_<Port>` router for a stage: each error record becomes a `gvnix.err@1` row, is
/// tested against the rules, and is written (as text, or in its port's format) to every
/// port that takes or copies it. Returns whether a plain rule took it (then stderr does not
/// see it).
fn err_router(
    r: ErrRoutes,
    authz: &Arc<Authz>,
    cwd: &Path,
) -> Result<gvnix_applet_api::ErrRouter, Refusal> {
    struct Sink {
        w: Option<Box<dyn Write + Send>>,
        enc: Option<Box<dyn gvnix_formats::Encoder>>,
        header_done: bool,
    }
    let schema = Schema::err();
    let mut sinks = Vec::new();
    for (n, spec, fmt) in &r.ports {
        if let Some((p, _)) = spec.packing() {
            return Err(refuse(
                format!(
                    "gvnix: --port {n}: error records are not packed with {} (in this release); \
                     use another name or compress=none",
                    p.name()
                ),
                2,
            ));
        }
        let enc = match fmt {
            Some(f) => gvnix_formats::encoder(f, &schema).map_err(|m| refuse(m, 2))?,
            None => None,
        };
        sinks.push(Sink {
            w: port_writer(authz, cwd, spec)?,
            enc,
            header_done: false,
        });
    }
    let router = r.router;
    Ok(Box::new(move |e: &gvnix_core::ErrRecord| {
        use gvnix_core::Value;
        let row = vec![
            Value::Str(e.applet.as_str().into()),
            e.path.clone().unwrap_or(Value::Null),
            e.errno
                .as_deref()
                .map_or(Value::Null, |x| Value::Str(x.into())),
            e.code.map_or(Value::Null, Value::I64),
            Value::Str(e.message.as_str().into()),
            e.lineno.map_or(Value::Null, Value::U64),
        ];
        let mut copies = Vec::new();
        let mut failed = false;
        let taken = router.route(&row, &mut copies);
        for i in copies.into_iter().chain(taken) {
            let Some(s) = sinks.get_mut(i) else { continue };
            let mut buf = Vec::new();
            match &mut s.enc {
                Some(enc) => {
                    if !s.header_done {
                        s.header_done = true;
                        enc.header(&mut buf);
                    }
                    enc.row(&schema, &row, &mut buf);
                }
                None => {
                    buf.extend_from_slice(e.render().as_bytes());
                    buf.push(b'\n');
                }
            }
            if let Some(w) = &mut s.w
                && w.write_all(&buf).and_then(|()| w.flush()).is_err()
            {
                // a port that cannot be written gives the record back to stderr
                s.w = None;
                failed = true;
            }
        }
        taken.is_some() && !failed
    }))
}

mod explain;

/// A secret, after the policy allowed `secret.read` on it (02 §10, C6.5 minimal): the
/// environment's `GVNIX_CRED_*` (captured at start), then `$GVNIX_HOME/creds`. `Ok(None)`: no
/// provider has it.
pub fn read_secret(
    sess: &Session,
    r: &gvnix_secrets::SecretRef,
) -> Result<Option<(gvnix_secrets::Secret, &'static str)>, String> {
    let action = Action::new("secret.read")
        .class(ActionClass::Read)
        .resource(Resource::Secret(r.resource()));
    let hooks = sess.hooks();
    let grant = hooks
        .authorize(
            &Credential::None,
            &format!("secret {}", r.resource()),
            &[action],
        )
        .map_err(|m| format!("secret {}: {m}", r.resource()))?;
    let home = sess
        .gvnix_home()
        .ok_or_else(|| "secrets: no home directory (set GVNIX_HOME or HOME)".to_string())?;
    let env = |k: &str| sess.env.get(&OsString::from(k)).cloned();
    let authz = Authz::new(hooks, grant);
    gvnix_applet_api::cred::find(&authz, &env, "gvnix secret.read", &home, r)
}

pub use crate::telegram::TelegramChat;

/// `gvnix ports test` and `ports chats` of a Telegram port (02 §7.1.4), as the action
/// `telegram.read`: the bot's name, and the chats that wrote to it when `chats`.
pub fn telegram_ask(
    sess: &Session,
    t: &gvnix_ports::TelegramTarget,
    profile: Option<&str>,
    chats: bool,
) -> Result<(String, Vec<TelegramChat>), String> {
    let a = Action::new("telegram.read")
        .class(ActionClass::Read)
        .resource(Resource::Host(t.uri()));
    let hooks = sess.hooks();
    let grant = hooks.authorize(&Credential::None, "gvnix ports", &[a])?;
    let authz = Arc::new(Authz::new(hooks, grant));
    let secrets = gvnix_applet_api::SecretOpts {
        profile: profile.map(str::to_string),
        allow_inline: false,
    };
    let bot = crate::telegram::Bot::new(
        &crate::s3::Stage {
            authz: &authz,
            env: &sess.env,
            name: "gvnix ports",
            secrets: &secrets,
            cancel: &Arc::new(AtomicBool::new(false)),
            cwd: &sess.cwd,
        },
        t,
    )?;
    let name = bot.name()?;
    let list = if chats { bot.chats()? } else { Vec::new() };
    Ok((name, list))
}

/// `gvnix secret init` and `set`: `secret.init` or `secret.write`, before anything is written.
pub fn authorize_secret_write(
    sess: &Session,
    name: &'static str,
    resource: &str,
) -> Result<(), String> {
    let a = Action::new(name)
        .class(ActionClass::Write)
        .resource(Resource::Secret(resource.to_string()));
    sess.hooks()
        .authorize(
            &Credential::None,
            &format!("secret {name} {resource}"),
            &[a],
        )
        .map(|_| ())
        .map_err(|m| format!("secret {resource}: {m}"))
}

/// The shell's launch check (M7, ADR 0007 rev 2): before `gvnix sh` starts an external
/// program it asks the session's policy for `gvnix.exec` on it, the same action `gvnix run`
/// asks for an external stage. `command` is the command line, for the audit record.
/// `gvnix sh`'s check before it starts an external program (api-0.133): `gvnix.exec` on the
/// files it starts (`files`, from `gvnix_sys::found_program_paths`; the name as written when
/// none was found), so a path rule matches the program that runs whatever name started it.
pub fn authorize_exec(
    sess: &Session,
    program: &str,
    files: &[PathBuf],
    command: &str,
) -> Result<(), String> {
    let mut a = Action::new("gvnix.exec").class(ActionClass::Exec);
    if files.is_empty() {
        a = a.resource(Resource::Path(PathBuf::from(program)));
    }
    for f in files {
        a = a.resource(Resource::Path(f.clone()));
    }
    sess.hooks()
        .authorize(&Credential::None, command, &[a])
        .map(|_| ())
        .map_err(|m| format!("{program}: {m}"))
}

/// `gvnix install-links`' check (02 §3.5.2): `gvnix.install_links` on the directory, before
/// any link is written or removed. `command` is the command line, for the audit record.
pub fn authorize_install_links(sess: &Session, dir: &Path, command: &str) -> Result<(), String> {
    let a = Action::new("gvnix.install_links")
        .class(ActionClass::Write)
        .resource(Resource::Path(dir.to_path_buf()));
    sess.hooks()
        .authorize(&Credential::None, command, &[a])
        .map(|_| ())
}

/// `gvnix sh`'s check before it opens or lists a path itself (brush patch 5): `<`, `>`,
/// `.`/`source`, a script, a glob. `list`: a glob's directory listing, checked as a walk's
/// entries are (path rules only, not logged). An open is the shell's own action, `sh.read`
/// or `sh.write` on the path: authorized and logged as an applet's, so applet, action and
/// path rules all apply. The policy is loaded once, when the shell starts.
pub fn shell_path_check(
    sess: &Session,
) -> impl Fn(&Path, ActionClass, bool) -> Result<(), String> + Send + Sync + use<> {
    let hooks = sess.hooks();
    move |p, class, list| {
        if list {
            let name = gvnix_auth::class_action("sh", class);
            return hooks.check_path(&gvnix_auth::Principal::anonymous(), p, class, &[&name]);
        }
        let (name, op) = if class == ActionClass::Read {
            ("sh.read", "<")
        } else {
            ("sh.write", ">")
        };
        let a = Action::new(name)
            .class(class)
            .resource(Resource::Path(p.to_path_buf()));
        hooks
            .authorize(&Credential::None, &format!("sh {op} {}", p.display()), &[a])
            .map(|_| ())
    }
}

fn exec_action(name: &str) -> Action {
    Action::new("gvnix.exec")
        .class(ActionClass::Exec)
        .resource(Resource::Path(PathBuf::from(name)))
}

/// `--seed N`, else `GVNIX_SEED` (02 §5.2): a decimal u64. Without either, the generator is
/// seeded from the OS.
fn stage_seed(sess: &Session, name: &str, o: &GvnixOpts) -> Result<Option<u64>, Refusal> {
    let (v, what) = match &o.seed {
        Some(v) => (v.as_str(), "--seed"),
        None => match sess.env("GVNIX_SEED") {
            Some(v) if !v.is_empty() => (v, "GVNIX_SEED"),
            _ => return Ok(None),
        },
    };
    v.trim().parse::<u64>().map(Some).map_err(|_| {
        refuse(
            format!("{name}: {what} '{v}': not a number (0 to 18446744073709551615)"),
            2,
        )
    })
}

/// Whether a command gets a packed object as it is, unless `compress=` says otherwise: one
/// that works on the bytes themselves (`gunzip`, `sha256sum`, `split`), for which unpacking
/// on the way would be a surprise. `tr` and `from` are about text and records.
fn wants_packed(m: &gvnix_applet_api::AppletMeta) -> bool {
    // a checksum is that of the object, although some of these can read rows too
    let checksum = m.name.ends_with("sum");
    checksum || (m.input == gvnix_applet_api::InputKind::Bytes && !["from", "tr"].contains(&m.name))
}

/// The port that simply takes the place of stdout: `--port out=URI` alone, with no query,
/// no format and no other rule, on a command that writes text. It gets the command's own
/// bytes, as `> FILE` would: read as lines, a compressed file would end in a newline it does
/// not have, and a last line without one would get it. Ports that send messages keep getting
/// lines, and so does one with another `on_error=`, which is about single rows.
fn whole_output_port(
    o: &GvnixOpts,
    ports: &[(String, gvnix_ports::PortSpec)],
) -> Option<(String, gvnix_ports::PortSpec)> {
    use gvnix_ports::{OnError, PortTarget as T};
    let text = |f: &Option<String>| f.as_deref().is_none_or(|f| f == "text");
    let [(name, spec)] = ports else { return None };
    let [rule] = o.out_rules.as_slice() else {
        return None;
    };
    (o.sql.is_empty()
        && o.select.is_empty()
        && text(&o.emit)
        && text(&spec.format)
        && name == "out"
        && rule.port == "out"
        && rule.cond == "TRUE"
        && !rule.copy
        && matches!(spec.on_error, OnError::Fail)
        && matches!(
            spec.target,
            T::File(_) | T::Fd(_) | T::Null | T::Stdout | T::Stderr | T::S3(_)
        ))
    .then(|| (name.clone(), spec.clone()))
}

/// `--port out=URI` / `--port err=URI` (C4.3, 02 §7): the stage's default output (the rows
/// no rule took) or its error records go to that port instead of stdout/stderr. Built as a
/// last catch-all rule, so formats, `append=` and `on_error=` work as on any port. Only the
/// last stage's `out` can move (an earlier stage's feeds the next one), and not together
/// with a `>` redirection of the same stream.
fn rebind_defaults(
    name: &str,
    o: &mut GvnixOpts,
    last: bool,
    redirs: &[Redir],
) -> Result<(), Refusal> {
    for (port, fd, err) in [("out", 1u8, false), ("err", 2, true)] {
        if !o.ports.iter().any(|(p, _)| p == port) {
            continue;
        }
        if !err && !last {
            return Err(refuse(
                format!(
                    "{name}: --port out: only the last stage's output can be rebound (this one feeds the next stage)"
                ),
                2,
            ));
        }
        if redirs.iter().any(|r| r.fd == fd) {
            return Err(refuse(
                format!(
                    "{name}: --port {port} and a {}> redirection both rebind {port}",
                    if err { "2" } else { "" }
                ),
                2,
            ));
        }
        let rule = gvnix_plan::RouteCond {
            port: port.into(),
            cond: "TRUE".into(),
            copy: false,
        };
        if err {
            o.err_rules.push(rule);
        } else {
            o.out_rules.push(rule);
        }
    }
    Ok(())
}

fn check_gvnix_opts(name: &str, o: &GvnixOpts) -> Result<(), Refusal> {
    if let Some(opt) = o.unsupported() {
        return Err(refuse(
            format!("{name}: {opt} is not supported by this gvnix build yet"),
            2,
        ));
    }
    if let Some((flag, _)) = o
        .gvnix
        .iter()
        .find(|(f, _)| f != "legacy" && f != "version")
    {
        return Err(refuse(
            format!("{name}: unknown option '--gvnix-{flag}'"),
            2,
        ));
    }
    if o.gvnix.iter().any(|(f, v)| f == "version" && v.is_some()) {
        return Err(refuse(
            format!("{name}: option '--gvnix-version' doesn't allow an argument"),
            2,
        ));
    }
    Ok(())
}

/// stderr shared by every native stage (one write per message).
#[derive(Clone)]
struct SharedErr(Arc<Mutex<Box<dyn Write + Send>>>);

impl Write for SharedErr {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let mut g = self.0.lock().unwrap_or_else(|p| p.into_inner());
        g.write_all(b)?;
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).flush()
    }
}

fn std_writer(s: Stream) -> Box<dyn Write + Send> {
    match gvnix_sys::stream_file(s) {
        Some(f) => Box::new(f),
        None if s == Stream::Stderr => Box::new(io::stderr()),
        None => Box::new(io::stdout()),
    }
}

/// `(offset, appending)` of an open file, for `cat`'s "input file is output file" check.
fn file_probe(f: std::fs::File) -> gvnix_applet_api::PositionProbe {
    Box::new(move || {
        use std::io::Seek;
        let pos = (&f).stream_position().ok()?;
        Some((pos, gvnix_sys::is_append(&f)))
    })
}

/// The process's stdin as a stage input. A file (a duplicate of fd 0) lets the core leave
/// a seekable stdin positioned after the bytes the stage used (04 §5, `ChunkIter::unread`).
fn std_input() -> InputSource {
    let meta = gvnix_sys::stream_metadata(Stream::Stdin);
    match gvnix_sys::stream_file(Stream::Stdin) {
        Some(f) => InputSource::File(f, meta),
        None => InputSource::Reader(Box::new(io::stdin()), meta),
    }
}

/// One end of a link between two stages.
enum Link {
    Port(Box<dyn gvnix_ports::InPort>),
    Pipe(io::PipeReader),
}

/// Opens a redirection target (authorized like any other file access).
fn open_redir(authz: &Arc<Authz>, cwd: &Path, r: &Redir) -> Result<std::fs::File, Refusal> {
    let path = PathBuf::from(&r.path);
    let abs = gvnix_sys::absolutize(cwd, &path);
    let class = if r.kind == RedirKind::In {
        ActionClass::Read
    } else {
        ActionClass::Write
    };
    authz
        .check_path(&abs, class)
        .map_err(|m| refuse(format!("gvnix: {m}"), 126))?;
    let res = match r.kind {
        RedirKind::In => std::fs::File::open(&abs),
        RedirKind::Out => std::fs::File::create(&abs),
        RedirKind::Append => std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&abs),
        // `2>&1` opens nothing: the stage's output is duplicated where it is wired
        RedirKind::DupOut => return Err(refuse("gvnix: 2>&1 has no file to open", 2)),
    };
    res.map_err(|e| {
        refuse(
            format!(
                "gvnix: {}: {}",
                quote_path(&path),
                gvnix_sys::error_text(&e)
            ),
            1,
        )
    })
}

fn redir(st: &Stage, fd: u8) -> Option<&Redir> {
    st.redirs.iter().rev().find(|r| r.fd == fd)
}

/// A native stage ready to run.
struct NativeJob {
    idx: usize,
    prog: &'static str,
    kind: Kind,
    io: StageIo,
    ctx: RunCtx,
    skipped: crate::inputs::Skipped,
}

enum Running {
    Thread,
    /// An external stage, tracked so that a signal that ends gvnix reaches it
    /// (`gvnix_sys::children`, api-0.85); untracked when it is reaped (`Done`).
    Child(
        Child,
        #[allow(dead_code, reason = "held for its Drop: untracks the reaped child")]
        gvnix_sys::children::Tracked,
    ),
    Done(Status),
}

fn static_name(applet: &'static dyn DynApplet) -> &'static str {
    applet.meta().name
}

/// The end of a stage that may have passed over inputs (`on_error=skip`). They are told, and
/// the status is not 0, but what was written counts: an object is there.
fn finish_skipped(
    prog: &'static str,
    failure: u8,
    r: Result<Status, gvnix_applet_api::RunError>,
    io: &mut StageIo,
    skipped: &crate::inputs::Skipped,
) -> Status {
    let skipped = skipped.take();
    if !skipped.is_empty() {
        let _ = io.out().flush();
    }
    for m in &skipped {
        let _ = io.err().line(format!("{prog}: {m}").as_bytes());
    }
    let st = finish_run(prog, failure, r, io);
    match skipped.is_empty() {
        true => st,
        false => Status::worst(st, Status::code(1)),
    }
}

/// Runs one native stage to completion (on whatever thread calls it).
fn run_job(job: NativeJob, panic_test: Option<&str>) -> Status {
    let NativeJob {
        prog,
        kind,
        mut io,
        mut ctx,
        skipped,
        ..
    } = job;
    match kind {
        Kind::Text {
            stdout,
            stderr,
            code,
        } => {
            // stderr first: GNU prints its errors before a help text that follows them
            // (api-0.81); one of the two is empty otherwise
            let _ = io.err().bytes(stderr.as_bytes());
            let _ = io.out().bytes(stdout.as_bytes());
            finish_run(prog, 1, Ok(Status::code(code)), &mut io)
        }
        Kind::Native { applet, parsed, .. } => {
            if panic_test == Some(prog) {
                panic!("injected panic (GVNIX_TEST_PANIC={prog})");
            }
            // the stage's codeset for everything it quotes, its final error report included
            let _cs = gvnix_applet_api::locale::CodesetScope::for_run(&ctx);
            if STARTUP_ONLY.load(Ordering::Relaxed) {
                // `--gvnix-startup-only`: everything but the applet's own work (05 §G10)
                return Status::OK;
            }
            io.set_platforms(applet.meta().platforms);
            let r = applet.run(&parsed, &mut ctx, &mut io);
            finish_skipped(prog, applet.failure_exit(), r, &mut io, &skipped)
        }
        Kind::Query {
            compiled,
            input,
            env,
            routes,
            store,
            snap,
            ..
        } => {
            let router = routes.as_ref().map(|r| (&r.router, &r.policy));
            let st =
                crate::query::run_query(prog, &compiled, &input, env, router, store, snap, &mut io);
            finish_run(prog, 1, Ok(st), &mut io)
        }
        Kind::Decode(j) => {
            let mut j = j;
            let st = crate::decode::run_decode(&mut j, &mut io, &|| ctx.cancelled());
            finish_skipped(prog, 1, Ok(st), &mut io, &skipped)
        }
        Kind::Legacy | Kind::External => Status::internal(),
    }
}

/// Plans, authorizes, wires, and runs `specs`. Returns the exit status.
pub fn run(sess: &Session, specs: Vec<StageSpec>, opts: RunOpts) -> u8 {
    let unix;
    let sess = match opts.processes_if_mixed.then(|| as_processes(sess, &specs)) {
        Some(Some(s)) => {
            unix = s;
            &unix
        }
        _ => sess,
    };
    let stages = specs.len();
    match run_inner(sess, specs, opts) {
        Ok(st) => st.as_u8(),
        Err(r) => {
            let mut e = io::stderr().lock();
            let _ = e.write_all(r.message.as_bytes());
            if !r.message.ends_with('\n') {
                let _ = e.write_all(b"\n");
            }
            // refused before it ran: every stage has the refusal's status (the shell's
            // PIPESTATUS, `gvnix --gvnix-worker`)
            report_statuses(&vec![Some(Status::code(r.code)); stages], opts);
            r.code
        }
    }
}

/// 02 §3.4: when a stage of a pipeline is not a gvnix applet, the session that runs every
/// applet stage as a child process (`legacy`), so no stage shares a thread with an
/// external command's pipes; `None` for a single command or a pipeline of applets only.
fn as_processes(sess: &Session, specs: &[StageSpec]) -> Option<Session> {
    if specs.len() < 2 {
        return None;
    }
    let names: Vec<String> = specs
        .iter()
        .filter_map(|s| s.argv.first().map(prog_name))
        .collect();
    let gvnix = |n: &str| n == "sql" || gvnix_applet_api::find(n).is_some();
    if names.iter().all(|n| gvnix(n)) {
        return None;
    }
    let mut s = sess.clone();
    for n in names.into_iter().filter(|n| n != "sql" && gvnix(n)) {
        if !s.config.legacy.contains(&n) {
            s.config.legacy.push(n);
        }
    }
    Some(s)
}

fn run_inner(sess: &Session, specs: Vec<StageSpec>, opts: RunOpts) -> Result<Status, Refusal> {
    let ask = explain::asked(&specs, opts.explain)?;
    let (mut stages, actions) = plan(sess, specs)?;
    let is_query: Vec<Fold> = stages.iter().map(Stage::fold).collect();
    let command = stages
        .iter()
        .filter(|s| s.fold() == Fold::Own)
        .map(|s| {
            s.argv
                .iter()
                .map(|a| a.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ")
        }) // lint: allow(lossy) audit text
        .collect::<Vec<_>>()
        .join(" | ");
    if ask.explain {
        // the plan only: nothing is authorized, opened or run
        let _ = io::stdout()
            .lock()
            .write_all(explain::render(&stages, &actions).as_bytes());
        return Ok(Status::OK);
    }
    let hooks = sess.hooks();
    let grant = hooks
        .authorize(&Credential::None, &command, &actions)
        .map_err(|m| {
            let prog = stages.first().map_or("gvnix", |s| s.prog.as_str());
            refuse(format!("{prog}: {m}"), Status::denied().as_u8())
        })?;
    if ask.dry_run {
        // planned and authorized: say what would run, run nothing (C4.5)
        let mut text = explain::render(&stages, &actions);
        text.push_str("authorization: allowed\n");
        if ask.stats {
            text.push_str(&explain::stats(&sess.cwd, &actions));
        }
        let _ = io::stdout().lock().write_all(text.as_bytes());
        // a stage that would only print a usage error makes the run fail: say so by the code
        let code = stages.iter().find_map(|s| match &s.kind {
            Kind::Text { code, .. } if *code != 0 => Some(Status::code(*code)),
            _ => None,
        });
        return Ok(code.unwrap_or(Status::OK));
    }
    let authz = Arc::new(Authz::new(hooks, grant));
    // paths a stage finds while running are checked as its planned actions (api-0.148)
    authz.note_planned(&actions);
    let cancel = Arc::new(AtomicBool::new(false));
    let base = RunCtx::new(
        sess.cwd.clone(),
        sess.env.clone(),
        sess.now_ns,
        cancel.clone(),
    )
    .with_authz(authz.clone())
    .with_tmp_dir(sess.tmp_dir());
    let panic_test = if cfg!(debug_assertions) {
        sess.env("GVNIX_TEST_PANIC").map(str::to_string)
    } else {
        None
    };
    let n = stages.len();
    let stderr = SharedErr(Arc::new(Mutex::new(std_writer(Stream::Stderr))));
    let stdout_tty = gvnix_sys::sys().is_terminal(Stream::Stdout);

    // An output committed at the end (an S3 upload) is aborted by its stage when the run is
    // cancelled: the stage may be inside a network request then, so the run waits for it as
    // long as one request may take, not the usual second (an abandoned upload stays open).
    let mut committing = false;
    // ---- wiring, in stage order: the chain 0 → 1 → … (edge i joins stage i to i+1) ----
    let edges = crate::graph::Edges::plan(&gvnix_plan::Graph::chain(n), sess.tmp_dir());
    let mut prev: Option<Link> = None;
    let mut jobs: Vec<NativeJob> = Vec::new();
    let mut running: Vec<Running> = Vec::with_capacity(n);
    // A stage that passes rows through unchanged (`ls -l | sort -k size`, `| head -3`: the
    // same schema and presence mask as the stage before it) prints them with the
    // formatter of the stage that made them, so the text is `ls -l`'s, not tab-separated
    // fields. Built here, while every stage's parsed arguments are still at hand.
    let mut donor_fmt: Vec<Option<Box<dyn TextFormatter>>> = Vec::with_capacity(stages.len());
    for i in 0..stages.len() {
        // a native stage reading rows, or the query stage of one whose result keeps its
        // schema, after another such stage
        let carries = |j: usize| match &stages[j].kind {
            Kind::Native { .. } => stages[j].rows_in,
            // `--emit FMT` sets an encoder there instead: that one stays
            Kind::Query { compiled, emit, .. } => compiled.keeps_schema && emit.is_none(),
            _ => false,
        };
        let passes = |j: usize| {
            j > 0
                && carries(j)
                && (matches!(stages[j - 1].kind, Kind::Native { .. }) || carries(j - 1))
                && *stages[j].schema == *stages[j - 1].schema
        };
        let mut root = i;
        while passes(root) {
            root -= 1;
        }
        donor_fmt.push(match (&stages[root].kind, root < i) {
            (Kind::Native { applet, parsed, .. }, true) => {
                applet.text_formatter(parsed, &stages[i].schema)
            }
            _ => None,
        });
    }
    // `--port in=s3://…` (02 §7.1): the first written stage's input, whichever of its
    // stages reads first (an input-side decode, else the applet)
    let mut in_port = Vec::new();
    // an input broke: no stage's object is committed
    let broken = Arc::new(AtomicBool::new(false));
    for st in stages.iter_mut() {
        let t = std::mem::take(&mut st.in_port);
        if !t.is_empty() {
            if st.spec != 0 {
                return Err(refuse(
                    format!(
                        "{}: --port in: only the first stage reads its input from a port (this \
                         one reads the previous stage)",
                        st.prog
                    ),
                    2,
                ));
            }
            in_port = t;
        }
    }
    let mut stages = stages.into_iter().enumerate().peekable();
    while let Some((i, mut st)) = stages.next() {
        let next_native_rows = stages.peek().map(|(_, s)| (s.is_native(), s.reads_rows()));
        let last = next_native_rows.is_none();
        let in_redir = if i == 0 { redir(&st, 0) } else { None };
        let out_redir = if last { redir(&st, 1) } else { None };
        let err_redir = redir(&st, 2);
        if i == 0
            && in_redir.is_some()
            && let Some(t) = in_port.first()
        {
            return Err(refuse(
                format!(
                    "{}: --port in={} and a < redirection both give the input",
                    st.prog,
                    t.name()
                ),
                2,
            ));
        }
        let in_file = in_redir
            .map(|r| open_redir(&authz, &sess.cwd, r))
            .transpose()?;
        let skipped = crate::inputs::Skipped::new(broken.clone());
        let ports = std::mem::take(&mut in_port);
        let mut sources = Vec::new();
        if !ports.is_empty() {
            let many = ports.len() > 1 || ports[0].is_pattern();
            // an archive is not a log: names and folders, not lines
            let only = match &st.kind {
                _ if many => Some(crate::inputs::Only::Streams),
                Kind::Decode(_) => Some(crate::inputs::Only::Records),
                Kind::Native { applet, parsed, .. } if applet.output_format(parsed).is_some() => {
                    Some(crate::inputs::Only::Records)
                }
                _ => None,
            };
            let stage = crate::s3::Stage {
                authz: &authz,
                env: &sess.env,
                name: &st.prog,
                secrets: &st.secrets,
                cancel: &cancel,
                cwd: &sess.cwd,
            };
            sources = crate::inputs::open_all(&ports, &stage, only, &skipped)
                .map_err(|m| refuse(format!("{}: {m}", st.prog), 1))?;
        }
        let mut in_s3: Option<Box<dyn io::Read + Send>> = None;
        let mut by_input = None;
        if !ports.is_empty() {
            let own = ports.iter().any(InPort::has_own_fields);
            let several = sources.len() > 1 || own || !st.argv.is_empty();
            in_s3 = Some(match &st.kind {
                Kind::Decode(_) if several => {
                    by_input = Some((
                        sources,
                        skipped.clone(),
                        crate::inputs::Together::of(&ports),
                    ));
                    Box::new(io::empty())
                }
                // a subscription is not joined to anything, and waits as it is
                _ if ports[0].unbounded() => match sources.pop() {
                    Some(s) => s.r,
                    None => Box::new(io::empty()),
                },
                _ => {
                    // one input is in its order anyway
                    if sources.len() > 1 && ports.iter().any(|p| p.any) {
                        return Err(refuse(
                            format!(
                                "{}: --port in: order=any is for records (from FORMAT); text \
                                 keeps the order of the inputs",
                                st.prog
                            ),
                            2,
                        ));
                    }
                    if sources.len() > 1 {
                        sources =
                            crate::inputs::read_ahead(sources, crate::inputs::Together::of(&ports))
                                .map_err(|e| refuse(format!("{}: {e}", st.prog), 1))?;
                    }
                    Box::new(crate::inputs::Joined::new(sources, skipped.clone()))
                }
            });
        }
        let out_file = out_redir
            .map(|r| open_redir(&authz, &sess.cwd, r))
            .transpose()?;
        // `2>&1` (api-0.87): stderr is a duplicate of whatever stdout is, made below
        let err_dup = err_redir.is_some_and(|r| r.kind == RedirKind::DupOut);
        let err_file = err_redir
            .filter(|r| r.kind != RedirKind::DupOut)
            .map(|r| open_redir(&authz, &sess.cwd, r))
            .transpose()?;
        let no_dup = || {
            refuse(
                "gvnix: 2>&1: the next stage reads this stage's rows, so its errors cannot go there",
                2,
            )
        };

        if in_s3.is_some() && !st.is_native() {
            return Err(refuse(
                format!(
                    "{}: --port in: only a gvnix command reads from a port",
                    st.prog
                ),
                2,
            ));
        }
        if st.is_native() {
            let input = match (prev.take(), in_file) {
                (Some(Link::Port(p)), _) => InputSource::Port(p),
                (Some(Link::Pipe(r)), _) => InputSource::Reader(Box::new(r), None),
                (None, Some(f)) => {
                    let meta = gvnix_sys::sys().file_metadata(&f).ok();
                    InputSource::File(f, meta)
                }
                (None, None) => match in_s3.take() {
                    Some(r) => InputSource::Reader(r, None),
                    None => std_input(),
                },
            };
            // the OS file behind the output, for a child process (`env CMD`, api-0.62)
            let mut out_os = None;
            let mut dup: Option<Box<dyn Write + Send>> = None;
            let out_port = st.out_port.take();
            let out = match (next_native_rows, out_file, &out_port) {
                // with `2>&1` a next stage that reads rows cannot take the error text
                (Some((true, true)), _, _) if err_dup => return Err(no_dup()),
                (Some((true, rows)), _, _) if !err_dup => {
                    let (tx, rx) = edges.open(i);
                    let rx = match &mut st.kind {
                        // input-side decode: it waits for the applet's first read
                        Kind::Decode(j) if j.emit.is_none() => {
                            let (g_tx, g_rx) = mpsc::channel();
                            j.gate = Some(g_rx);
                            Box::new(crate::decode::Gated {
                                inner: rx,
                                start: Some(g_tx),
                            }) as Box<dyn gvnix_ports::InPort>
                        }
                        _ => rx,
                    };
                    prev = Some(Link::Port(rx));
                    OutputTarget::Port { port: tx, rows }
                }
                // an external next stage, or (with `2>&1`) a native one that reads bytes: an
                // OS pipe, which both the output and its duplicate write into
                (Some(_), _, _) => {
                    let (r, w) = io::pipe().map_err(|e| refuse(format!("gvnix: pipe: {e}"), 1))?;
                    prev = Some(Link::Pipe(r));
                    if err_dup {
                        dup = Some(Box::new(
                            w.try_clone()
                                .map_err(|e| refuse(format!("gvnix: 2>&1: {e}"), 1))?,
                        ));
                    }
                    OutputTarget::Writer {
                        w: Box::new(w),
                        eager: false,
                        meta: None,
                        probe: None,
                        sigpipe: false,
                    }
                }
                (None, Some(f), _) => {
                    let meta = gvnix_sys::sys().file_metadata(&f).ok();
                    let probe = f.try_clone().ok().map(file_probe);
                    out_os = f.try_clone().ok();
                    if err_dup {
                        dup = Some(Box::new(
                            f.try_clone()
                                .map_err(|e| refuse(format!("gvnix: 2>&1: {e}"), 1))?,
                        ));
                    }
                    OutputTarget::Writer {
                        w: Box::new(f),
                        eager: false,
                        meta,
                        probe,
                        sigpipe: false,
                    }
                }
                (None, None, Some((_, spec))) => {
                    let target = open_port(
                        &authz,
                        &sess.cwd,
                        &crate::s3::Stage {
                            authz: &authz,
                            env: &sess.env,
                            name: &st.prog,
                            secrets: &st.secrets,
                            cancel: &cancel,
                            cwd: &sess.cwd,
                        },
                        spec,
                    )?;
                    committing |= matches!(target, OutputTarget::Committing(_));
                    target
                }
                (None, None, None) => OutputTarget::Writer {
                    w: {
                        out_os = gvnix_sys::stream_file(Stream::Stdout);
                        if err_dup {
                            dup = Some(match gvnix_sys::stream_file(Stream::Stdout) {
                                Some(f) => Box::new(f),
                                None => std_writer(Stream::Stdout),
                            });
                        }
                        std_writer(Stream::Stdout)
                    },
                    eager: stdout_tty,
                    meta: gvnix_sys::stream_metadata(Stream::Stdout),
                    probe: gvnix_sys::stream_file(Stream::Stdout).map(file_probe),
                    sigpipe: true,
                },
            };
            let err = match (dup, err_file) {
                (Some(w), _) => OutputTarget::Writer {
                    w,
                    eager: true,
                    meta: None,
                    probe: None,
                    sigpipe: false,
                },
                (None, Some(f)) => OutputTarget::Writer {
                    w: Box::new(f),
                    eager: true,
                    meta: None,
                    probe: None,
                    sigpipe: false,
                },
                (None, None) => OutputTarget::Writer {
                    w: Box::new(stderr.clone()),
                    eager: true,
                    meta: None,
                    probe: None,
                    sigpipe: false,
                },
            };
            let (prog, inputs) = match &st.kind {
                Kind::Native { applet, .. } => {
                    let name = applet.meta().inputs.first().map_or("in", |p| p.name);
                    (static_name(*applet), name)
                }
                Kind::Query { prog, .. } => (*prog, "in"),
                Kind::Decode(j) => (j.prog, "in"),
                _ => ("gvnix", "in"),
            };
            let mut io = StageIo::wire(prog, vec![(inputs.to_string(), input)], out, err);
            io.share_broken(broken.clone());
            if let Some(f) = out_os {
                io.set_out_file(f);
            }
            match &mut st.kind {
                Kind::Native {
                    applet,
                    parsed,
                    early,
                    err_routes,
                } => {
                    let fmt = donor_fmt[i]
                        .take()
                        .or_else(|| applet.text_formatter(parsed, &st.schema));
                    io.configure_output(st.schema.clone(), fmt);
                    io.set_early_filter(early.take());
                    if let Some(r) = err_routes.take() {
                        io.set_err_router(Some(err_router(*r, &authz, &sess.cwd)?));
                    }
                }
                Kind::Decode(j) => {
                    j.sources = by_input.take();
                    // the formatters come when the fields are known (crate::decode)
                    if let Some(r) = &j.routes {
                        for (pname, spec) in &r.ports {
                            let target = open_port(
                                &authz,
                                &sess.cwd,
                                &crate::s3::Stage {
                                    authz: &authz,
                                    env: &sess.env,
                                    name: &st.prog,
                                    secrets: &st.secrets,
                                    cancel: &cancel,
                                    cwd: &sess.cwd,
                                },
                                spec,
                            )?;
                            committing |= matches!(
                                target,
                                OutputTarget::Committing(_) | OutputTarget::Port { .. }
                            );
                            io.add_port(pname, target, Schema::text(), None);
                        }
                    }
                }
                Kind::Query { fmt, routes, .. } => {
                    let fmt = donor_fmt[i].take().or_else(|| fmt.take());
                    io.configure_output(st.schema.clone(), fmt);
                    if let Some(r) = routes {
                        for p in std::mem::take(&mut r.ports) {
                            let target = open_port(
                                &authz,
                                &sess.cwd,
                                &crate::s3::Stage {
                                    authz: &authz,
                                    env: &sess.env,
                                    name: &st.prog,
                                    secrets: &st.secrets,
                                    cancel: &cancel,
                                    cwd: &sess.cwd,
                                },
                                &p.spec,
                            )?;
                            committing |= matches!(
                                target,
                                OutputTarget::Committing(_) | OutputTarget::Port { .. }
                            );
                            io.add_port(&p.name, target, st.schema.clone(), p.fmt);
                        }
                    }
                }
                _ => {}
            }
            jobs.push(NativeJob {
                idx: i,
                prog,
                kind: st.kind,
                ctx: base
                    .fork(prog)
                    .with_seed(st.seed)
                    .with_store(st.store)
                    .with_secrets(st.secrets.clone()),
                io,
                skipped,
            });
            running.push(Running::Thread);
            continue;
        }

        // A child process: legacy gvnix applet or external command.
        let mut cmd = match st.kind {
            Kind::Legacy => {
                let exe = std::env::current_exe()
                    .map_err(|e| refuse(format!("gvnix: current_exe: {e}"), 1))?;
                let mut c = Command::new(exe);
                c.arg("--gvnix-legacy").args(&st.argv);
                c
            }
            _ => {
                let mut c = Command::new(&st.argv[0]);
                c.args(&st.argv[1..]);
                c
            }
        };
        cmd.current_dir(&sess.cwd).env_clear().envs(&sess.env);
        match (prev.take(), in_file) {
            (Some(Link::Pipe(r)), _) => {
                cmd.stdin(Stdio::from(r));
            }
            // A port link only joins two native stages; never produced for a child.
            (Some(Link::Port(_)), _) => {
                cmd.stdin(Stdio::null());
            }
            (None, Some(f)) => {
                cmd.stdin(Stdio::from(f));
            }
            (None, None) => {
                cmd.stdin(Stdio::inherit());
            }
        }
        let dup_err = |r: io::Result<Stdio>| r.map_err(|e| refuse(format!("gvnix: 2>&1: {e}"), 1));
        let mut child_err: Option<Stdio> = None;
        match (next_native_rows, out_file) {
            (Some(_), _) => {
                let (r, w) = io::pipe().map_err(|e| refuse(format!("gvnix: pipe: {e}"), 1))?;
                prev = Some(Link::Pipe(r));
                if err_dup {
                    child_err = Some(dup_err(w.try_clone().map(Stdio::from))?);
                }
                cmd.stdout(Stdio::from(w));
            }
            (None, Some(f)) => {
                if err_dup {
                    child_err = Some(dup_err(f.try_clone().map(Stdio::from))?);
                }
                cmd.stdout(Stdio::from(f));
            }
            (None, None) => {
                if err_dup {
                    child_err = gvnix_sys::stream_file(Stream::Stdout).map(Stdio::from);
                }
                cmd.stdout(Stdio::inherit());
            }
        }
        match (child_err, err_file) {
            (Some(e), _) => cmd.stderr(e),
            (None, Some(f)) => cmd.stderr(Stdio::from(f)),
            (None, None) => cmd.stderr(Stdio::inherit()),
        };
        let r = cmd.spawn();
        drop(cmd); // release our copies of the pipe ends
        running.push(match r {
            Ok(c) => {
                let t = gvnix_sys::children::track(&c);
                Running::Child(c, t)
            }
            Err(e) => {
                let msg = if e.kind() == io::ErrorKind::NotFound {
                    format!("gvnix: {}: command not found\n", st.prog)
                } else {
                    format!("gvnix: {}: {}\n", st.prog, gvnix_sys::error_text(&e))
                };
                let _ = stderr.clone().write_all(msg.as_bytes());
                Running::Done(if e.kind() == io::ErrorKind::NotFound {
                    Status::not_found()
                } else {
                    Status::code(126)
                })
            }
        });
    }
    drop(prev);

    // ---- run ----
    // (not with an upload: an interrupt must be handled, so that it is aborted)
    let only_inline = jobs.len() == 1 && running.len() == 1 && !committing;
    let mut statuses: Vec<Option<Status>> = vec![None; n];
    let mut panicked = false;
    if only_inline {
        let job = jobs.remove(0);
        let idx = job.idx;
        let r = catch_unwind(AssertUnwindSafe(|| run_job(job, panic_test.as_deref())));
        statuses[idx] = Some(r.unwrap_or_else(|_| {
            panicked = true;
            Status::internal()
        }));
        return Ok(aggregate(
            &fold_queries(&statuses, &is_query),
            panicked,
            false,
            opts,
        ));
    }

    let interrupted = Arc::new(AtomicBool::new(false));
    let _ = gvnix_sys::on_interrupt(interrupted.clone());
    let (done_tx, done_rx) = mpsc::channel::<(usize, Status, bool)>();
    let mut handles = Vec::new();
    for job in jobs {
        let tx = done_tx.clone();
        let cancel = cancel.clone();
        let pt = panic_test.clone();
        let idx = job.idx;
        // `u seq`, not `seq` (owner, 2026-12-02): `ps -L`, `top -H` and `/proc/*/task/*/comm`
        // tell a gvnix stage from the system's command of the same name, in Linux's 15 bytes.
        let h = std::thread::Builder::new()
            .name(stage_thread_name(job.prog))
            .stack_size(STAGE_STACK_BYTES)
            .spawn(move || {
                let r = catch_unwind(AssertUnwindSafe(|| run_job(job, pt.as_deref())));
                let (st, p) = match r {
                    Ok(s) => (s, false),
                    Err(_) => {
                        cancel.store(true, Ordering::Relaxed);
                        (Status::internal(), true)
                    }
                };
                let _ = tx.send((idx, st, p));
            })
            .map_err(|e| refuse(format!("gvnix: cannot start a thread: {e}"), 1))?;
        handles.push(h);
    }
    drop(done_tx);
    let mut deadline: Option<Instant> = None;
    loop {
        for (i, r) in running.iter_mut().enumerate() {
            match r {
                Running::Done(s) => {
                    statuses[i] = Some(*s);
                }
                Running::Child(c, _) => {
                    if let Ok(Some(es)) = c.try_wait() {
                        statuses[i] = Some(Status::code(gvnix_sys::exit_code(&es)));
                        *r = Running::Done(Status::code(gvnix_sys::exit_code(&es)));
                    }
                }
                Running::Thread => {}
            }
        }
        while let Ok((i, st, p)) = done_rx.try_recv() {
            statuses[i] = Some(st);
            running[i] = Running::Done(st);
            panicked |= p;
        }
        if statuses.iter().all(Option::is_some) {
            break;
        }
        let cancelled = interrupted.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed);
        if cancelled {
            cancel.store(true, Ordering::Relaxed);
            if deadline.is_none() && !interrupted.load(Ordering::Relaxed) {
                // Cancelled from inside (a stage failed): no signal reached the external
                // commands, the external stages' and those the applets started. A SIGINT
                // was forwarded to them by `gvnix_sys::children` already, or came from the
                // terminal to all of them.
                gvnix_sys::children::signal_all(gvnix_sys::children::Sig::Interrupt);
            }
            let grace = if committing {
                crate::s3::TIMEOUT
            } else {
                Duration::from_secs(1)
            };
            let d = *deadline.get_or_insert_with(|| Instant::now() + grace);
            if Instant::now() >= d {
                // A stage is stuck in a blocking call: stop the process (07 §5), and every
                // external command still running, so none outlives it.
                gvnix_sys::children::signal_all(gvnix_sys::children::Sig::Kill);
                let code = if interrupted.load(Ordering::Relaxed) {
                    Status::cancelled()
                } else {
                    Status::internal()
                };
                return Ok(code);
            }
        }
        if let Ok((i, st, p)) = done_rx.recv_timeout(Duration::from_millis(5)) {
            statuses[i] = Some(st);
            running[i] = Running::Done(st);
            panicked |= p;
        }
    }
    for h in handles {
        let _ = h.join();
    }
    let folded = fold_queries(&statuses, &is_query);
    report_statuses(&folded, opts);
    Ok(aggregate(
        &folded,
        panicked,
        interrupted.load(Ordering::Relaxed),
        opts,
    ))
}

/// How a core stage's status joins its applet's (one logical stage).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fold {
    Own,
    /// A query or output-side decode stage, after its applet.
    IntoPrevious,
    /// An input-side decode stage, before its applet.
    IntoNext,
}

/// One status per stage as written: a core stage folds into its applet, whose failure wins
/// (`head nope --sql …` is head's exit 1; a bad `--in` record fails a stage that succeeded).
fn fold_queries(st: &[Option<Status>], role: &[Fold]) -> Vec<Option<Status>> {
    let mut out: Vec<Option<Status>> = Vec::with_capacity(st.len());
    let mut pending: Option<Status> = None;
    for (s, r) in st.iter().zip(role) {
        match (r, out.last_mut()) {
            (Fold::IntoPrevious, Some(prev)) => {
                if prev.is_none_or(|p| p.is_ok()) {
                    *prev = *s;
                }
            }
            (Fold::IntoNext, _) => pending = *s,
            _ => {
                let mut s = *s;
                if let Some(p) = pending.take()
                    && !p.is_ok()
                    && s.is_none_or(|x| x.is_ok())
                {
                    s = Some(p);
                }
                out.push(s);
            }
        }
    }
    out
}

/// The pipeline's exit status: cancelled → 130; a panic → 70; `pipefail` → the rightmost
/// failure; otherwise the last stage's status.
/// `RunOpts::status_fd`: one status per stage as written, for the shell's `PIPESTATUS`.
fn report_statuses(st: &[Option<Status>], o: RunOpts) {
    let Some(fd) = o.status_fd else {
        return;
    };
    let line = st
        .iter()
        .map(|s| s.unwrap_or(Status::internal()).as_u8().to_string())
        .collect::<Vec<_>>()
        .join(" ");
    if let Ok(mut f) = gvnix_sys::inherited_fd(fd) {
        let _ = writeln!(f, "{line}");
    }
}

fn aggregate(st: &[Option<Status>], panicked: bool, interrupted: bool, o: RunOpts) -> Status {
    if interrupted {
        return Status::cancelled();
    }
    if panicked {
        return Status::internal();
    }
    let all: Vec<Status> = st.iter().map(|s| s.unwrap_or(Status::internal())).collect();
    if o.pipefail {
        all.iter()
            .rev()
            .find(|s| !s.is_ok())
            .copied()
            .unwrap_or(Status::OK)
    } else {
        all.last().copied().unwrap_or(Status::OK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_rows_consumer_after_a_native_producer_gets_rows() {
        assert!(rows_edge(InputKind::Rows, true));
        assert!(
            !rows_edge(InputKind::Rows, false),
            "an external producer writes bytes"
        );
        for k in [InputKind::Either, InputKind::Bytes, InputKind::None] {
            assert!(
                !rows_edge(k, true),
                "{k:?}: rendered text, as at a terminal"
            );
        }
    }

    #[test]
    fn a_query_stage_folds_into_its_applet() {
        let s = |v: &[u8]| v.iter().map(|c| Some(Status::code(*c))).collect::<Vec<_>>();
        use Fold::{IntoNext as N, IntoPrevious as P, Own as O};
        assert_eq!(fold_queries(&s(&[1, 0, 0]), &[O, P, O]), s(&[1, 0]));
        assert_eq!(fold_queries(&s(&[0, 3]), &[O, P]), s(&[3]));
        assert_eq!(fold_queries(&s(&[2, 3]), &[O, P]), s(&[2]));
        assert_eq!(fold_queries(&s(&[0, 0]), &[O, O]), s(&[0, 0]));
        // an input-side decode before its applet: its failure unless the applet failed
        assert_eq!(fold_queries(&s(&[1, 0]), &[N, O]), s(&[1]));
        assert_eq!(fold_queries(&s(&[1, 2]), &[N, O]), s(&[2]));
        assert_eq!(fold_queries(&s(&[0, 0, 4]), &[N, O, O]), s(&[0, 4]));
        assert_eq!(fold_queries(&s(&[1, 0, 0]), &[N, O, P]), s(&[1]));
    }

    #[test]
    fn status_aggregation() {
        let s = |v: &[u8]| v.iter().map(|c| Some(Status::code(*c))).collect::<Vec<_>>();
        let pf = RunOpts {
            pipefail: true,
            ..Default::default()
        };
        let plain = RunOpts::default();
        assert_eq!(aggregate(&s(&[0, 3, 0]), false, false, plain), Status::OK);
        assert_eq!(aggregate(&s(&[0, 3, 0]), false, false, pf), Status::code(3));
        assert_eq!(aggregate(&s(&[2, 3, 0]), false, false, pf), Status::code(3));
        assert_eq!(
            aggregate(&s(&[0, 0, 4]), false, false, plain),
            Status::code(4)
        );
        assert_eq!(aggregate(&s(&[0]), true, false, plain), Status::internal());
        assert_eq!(aggregate(&s(&[0]), true, true, plain), Status::cancelled());
    }
}

/// C3.2: rows to an `Either` consumer that plans a field operation, and the fields it reads
/// pushed back into the producer. Two applets registered only in this test binary.
#[cfg(test)]
mod pushdown_tests {
    use super::*;
    use gvnix_applet_api::prelude::*;
    use gvnix_core::{FieldDef, SchemaId};

    fn src_schema() -> Arc<Schema> {
        let f = |n: &str| FieldDef::new(n, LogicalType::U64, FieldCost::Stat, "test");
        Arc::new(Schema::new(
            SchemaId::new("test.src", "1"),
            vec![f("a"), f("b"), f("c")],
        ))
    }

    /// A source of rows `{a, b, c}` with projection pushdown.
    struct TestSrc;
    impl AppletImpl for TestSrc {
        type Args = ();
        const META: AppletMeta = AppletMeta {
            name: "__test_src",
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
        fn command() -> clap::Command {
            clap::Command::new("__test_src")
        }
        fn parse(_: &clap::ArgMatches, _: &ParseCtx) -> Result<(), UsageError> {
            Ok(())
        }
        fn manifest() -> &'static [ActionDef] {
            &[]
        }
        fn actions(_: &(), _: &PlanCtx) -> Vec<Action> {
            vec![]
        }
        fn describe(
            _: &(),
            _: &[Arc<Schema>],
            r: &Requirements,
            _: &PlanCtx,
        ) -> Result<Described, PlanError> {
            let s = src_schema();
            let present: Vec<&str> = match &r.fields {
                None => vec!["a", "b", "c"],
                Some(f) => f.iter().map(String::as_str).collect(),
            };
            Ok(
                Described::rows(Arc::new(s.with_present(&present).map_err(PlanError::new)?))
                    .supports(Supports {
                        projection_pushdown: true,
                        ..Supports::default()
                    })
                    .build(),
            )
        }
        fn run(_: &(), _: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
            Ok(io.status())
        }
    }
    gvnix_applet_api::register_applet!(TestSrc);

    /// An `Either` consumer: on rows it projects field `b`, on text it does nothing.
    struct TestPick;
    impl AppletImpl for TestPick {
        type Args = ();
        const META: AppletMeta = AppletMeta {
            name: "__test_pick",
            version: "0.1.0",
            gnu_ref: "none",
            upstream: "fresh",
            kind: AppletKind::Transform,
            input: InputKind::Either,
            platforms: PlatformSet::ALL,
            bounded_memory: true,
            inputs: &[PortDef::IN],
            outputs: &[PortDef::OUT, PortDef::ERR],
        };
        fn command() -> clap::Command {
            clap::Command::new("__test_pick")
        }
        fn parse(_: &clap::ArgMatches, _: &ParseCtx) -> Result<(), UsageError> {
            Ok(())
        }
        fn manifest() -> &'static [ActionDef] {
            &[]
        }
        fn actions(_: &(), _: &PlanCtx) -> Vec<Action> {
            vec![]
        }
        fn describe(
            _: &(),
            _: &[Arc<Schema>],
            _: &Requirements,
            c: &PlanCtx,
        ) -> Result<Described, PlanError> {
            let lowering = if c.input_rows {
                PlanFragment::project_fields(&["b"])
            } else {
                PlanFragment::opaque()
            };
            Ok(Described {
                lowering,
                ..Described::text_transform()
            })
        }
        fn run(_: &(), _: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
            Ok(io.status())
        }
    }
    gvnix_applet_api::register_applet!(TestPick);

    fn sess() -> Session {
        Session {
            cwd: std::env::temp_dir(),
            env: BTreeMap::new(),
            now_ns: 0,
            config: Config::default(),
        }
    }

    fn spec(argv: &[&str]) -> StageSpec {
        StageSpec {
            argv: argv.iter().map(OsString::from).collect(),
            redirs: vec![],
        }
    }

    #[test]
    fn an_either_consumer_that_projects_gets_rows_and_pushes_its_fields_back() {
        let (stages, _) =
            plan(&sess(), vec![spec(&["__test_src"]), spec(&["__test_pick"])]).unwrap();
        assert!(
            stages[1].rows_in,
            "the consumer planned a projection: a rows edge"
        );
        assert_eq!(
            stages[0].schema.present_names(),
            ["b"],
            "only b is computed"
        );
    }

    #[test]
    fn a_text_consumer_after_rows_reads_text_and_pushes_nothing() {
        let (stages, _) = plan(&sess(), vec![spec(&["__test_src"]), spec(&["cat"])]).unwrap();
        assert!(!stages[1].rows_in);
        assert_eq!(stages[0].schema.present_names(), ["a", "b", "c"]);
    }

    #[test]
    fn a_text_producer_never_feeds_rows_to_an_either_consumer() {
        // `cat`'s schema is the text schema: GNU text semantics, whatever the consumer
        let (stages, _) = plan(&sess(), vec![spec(&["cat"]), spec(&["__test_pick"])]).unwrap();
        assert!(!stages[1].rows_in);
    }
}

/// The name a stage's thread runs under: `u <applet>`, without its arguments (owner,
/// 2026-12-02: `u` leaves room in Linux's 15 bytes).
pub fn stage_thread_name(prog: &str) -> String {
    format!("u {prog}")
}

/// A pipeline worker's process name (`gvnix sh`'s `--gvnix-worker`): `u ps|sed|grep`, its
/// stages' applets without arguments, cut at Linux's 15 bytes.
pub fn worker_process_name(progs: &[&str]) -> String {
    format!("u {}", progs.join("|"))
}
