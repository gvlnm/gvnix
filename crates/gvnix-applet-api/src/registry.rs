use crate::getopt::OptTable;
use crate::{
    AppletImpl, AppletMeta, Described, ParseCtx, PlanCtx, PlanError, Requirements, RunCtx,
    RunError, StageIo, TextFormatter,
};
use gvnix_core::PlatformSet;
use gvnix_core::{Action, ActionDef, Schema, Status};
use std::any::Any;
use std::ffi::OsString;
use std::sync::Arc;

/// An applet's parsed arguments, type-erased. The third field is what goes to stderr
/// before the run, already rendered: the errors GNU printed before a `--help`/`--version`
/// that its option loop still reached (`AppletImpl::GETOPT_CONTINUES`, api-0.81).
pub struct ParsedArgs(Box<dyn Any + Send + Sync>, String, String);

impl ParsedArgs {
    /// The arguments of a [`DynApplet`] that is no [`AppletImpl`] (api-0.173, the command of a
    /// package); its other methods get them back with [`ParsedArgs::get`].
    pub fn new<T: std::fmt::Debug + Send + Sync + 'static>(args: T) -> ParsedArgs {
        let shown = format!("{args:?}");
        ParsedArgs(Box::new(args), shown, String::new())
    }

    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.0.downcast_ref()
    }
}

impl std::fmt::Debug for ParsedArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

/// Why parsing stopped.
#[derive(Debug)]
pub enum ParseFailure {
    /// `--help` / `--version`: print `text` to stdout, exit 0.
    Display(String),
    /// `--help` / `--version` after errors in an option loop that went on
    /// (`AppletImpl::GETOPT_CONTINUES`, api-0.81): `errors` (each without the `<prog>: `
    /// prefix) to stderr, then `text` to stdout, exit 0.
    DisplayAfter { errors: Vec<String>, text: String },
    /// A usage error: GNU message (without the `<prog>: ` prefix), the exit code, and
    /// whether the "Try '<prog> --help'" line follows.
    Usage {
        /// Messages printed before `message` (api-0.81), each without the prefix.
        earlier: Vec<String>,
        message: String,
        code: u8,
        hint: bool,
        /// What follows in place of the "Try" line (`AppletImpl::usage_hint`, api-0.44).
        tail: Option<String>,
        /// The tail goes to **stdout** instead of stderr (procps `sysctl`, api-0.146,
        /// `AppletImpl::USAGE_ON_STDOUT`). The message stays on stderr.
        tail_on_stdout: bool,
        /// `message` is the whole stderr text (`UsageError::raw`, api-0.102).
        raw: bool,
    },
}

fn prefixed(prog: &str, lines: &[String]) -> String {
    lines.iter().map(|m| format!("{prog}: {m}\n")).collect()
}

impl ParseFailure {
    /// The full GNU rendering: stdout for `Display`, stderr for `Usage`, and for
    /// `DisplayAfter` the stderr part followed by the stdout part. Prefer
    /// [`stdout`](Self::stdout) and [`stderr`](Self::stderr).
    pub fn message(&self, prog: &str) -> String {
        match self {
            ParseFailure::Display(_) | ParseFailure::DisplayAfter { .. } => {
                self.stderr(prog) + &self.stdout(prog)
            }
            ParseFailure::Usage { .. } => self.stderr(prog),
        }
    }

    /// What goes to stdout (the help or version text, or a usage tail with
    /// `tail_on_stdout`, api-0.146).
    pub fn stdout(&self, _prog: &str) -> String {
        match self {
            ParseFailure::Display(t) | ParseFailure::DisplayAfter { text: t, .. } => t.clone(),
            ParseFailure::Usage {
                hint: true,
                tail: Some(tail),
                tail_on_stdout: true,
                ..
            } => tail.clone(),
            ParseFailure::Usage { .. } => String::new(),
        }
    }

    /// What goes to stderr, written before [`stdout`](Self::stdout).
    pub fn stderr(&self, prog: &str) -> String {
        match self {
            ParseFailure::Display(_) => String::new(),
            ParseFailure::DisplayAfter { errors, .. } => prefixed(prog, errors),
            ParseFailure::Usage {
                message, raw: true, ..
            } => message.clone(),
            ParseFailure::Usage {
                earlier,
                message,
                tail_on_stdout: true,
                ..
            } => {
                // api-0.146 (procps `sysctl`): the tail is on stdout, so the message alone
                // stays on stderr — an empty message leaves nothing but `earlier`.
                let head = prefixed(prog, earlier);
                if message.is_empty() {
                    head
                } else {
                    format!("{head}{prog}: {message}\n")
                }
            }
            ParseFailure::Usage {
                earlier,
                message,
                hint: true,
                tail,
                ..
            } => {
                let tail = tail
                    .clone()
                    .unwrap_or_else(|| format!("Try '{prog} --help' for more information.\n"));
                // an empty message: the hint alone (GNU sed's `usage (EXIT_BAD_USAGE)`)
                if message.is_empty() {
                    prefixed(prog, earlier) + &tail
                } else {
                    format!("{}{prog}: {message}\n{tail}", prefixed(prog, earlier))
                }
            }
            ParseFailure::Usage {
                earlier, message, ..
            } => format!("{}{prog}: {message}\n", prefixed(prog, earlier)),
        }
    }

    pub fn code(&self) -> u8 {
        match self {
            ParseFailure::Display(_) | ParseFailure::DisplayAfter { .. } => 0,
            ParseFailure::Usage { code, .. } => *code,
        }
    }
}

/// Object-safe form of [`AppletImpl`], produced by the registry. Applets never implement it;
/// the core does for commands that are not built in ([`install_packaged`]).
pub trait DynApplet: Send + Sync {
    fn meta(&self) -> &'static AppletMeta;
    fn command(&self) -> clap::Command;
    fn manifest(&self) -> &'static [ActionDef];
    /// The option table (for the argument splitter), built once per applet and process.
    fn options(&self) -> Arc<OptTable>;
    /// See [`AppletImpl::VERBATIM_ARGS`].
    fn verbatim_args(&self) -> bool;
    /// See [`AppletImpl::FAILURE_EXIT`].
    fn failure_exit(&self) -> u8;
    /// See [`AppletImpl::CLAIMED_OPTIONS`].
    fn claimed_options(&self) -> &'static [&'static str];
    /// `argv[0]` is the applet name.
    fn parse(&self, argv: &[OsString], ctx: &ParseCtx) -> Result<ParsedArgs, ParseFailure>;
    /// Actions with `class` filled in from the manifest.
    fn actions(&self, a: &ParsedArgs, ctx: &PlanCtx) -> Vec<Action>;
    fn describe(
        &self,
        a: &ParsedArgs,
        input: &[Arc<Schema>],
        req: &Requirements,
        ctx: &PlanCtx,
    ) -> Result<Described, PlanError>;
    fn text_formatter(&self, a: &ParsedArgs, s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>>;
    /// See [`AppletImpl::output_format`].
    fn output_format(&self, a: &ParsedArgs) -> Option<&'static str>;
    /// See [`AppletImpl::unbounded`].
    fn unbounded(&self, a: &ParsedArgs) -> bool;
    fn run(&self, a: &ParsedArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError>;
    /// Parse, plan, and run in one go, with no auth (unit tests, the in-process harness).
    fn main(&self, argv: Vec<OsString>, ctx: &mut RunCtx, io: &mut StageIo) -> u8 {
        let prog = self.meta().name;
        io.set_applet(prog);
        io.set_platforms(self.meta().platforms);
        let pctx = ParseCtx {
            prog: prog.into(),
            localtime: Some(ctx.localtime().to_path_buf()),
            env: ctx
                .env_all()
                .map(|(k, v)| (k.to_os_string(), v.to_os_string()))
                .collect(),
            stdout_tty: gvnix_sys::sys().is_terminal(gvnix_sys::Stream::Stdout),
            term_size: gvnix_sys::sys()
                .is_terminal(gvnix_sys::Stream::Stdout)
                .then(|| gvnix_sys::terminal_size(gvnix_sys::Stream::Stdout))
                .flatten(),
            stdin_tty: gvnix_sys::sys().is_terminal(gvnix_sys::Stream::Stdin),
            cwd: ctx.cwd().to_path_buf(),
            ..Default::default()
        };
        let _parse_cs = crate::locale::CodesetScope::for_env(&pctx.env);
        // ParseCtx::now is this RunCtx's clock (api-0.95)
        let _clock = crate::ClockScope::set(ctx.now());
        let parsed = match self.parse(&argv, &pctx) {
            Ok(p) => p,
            Err(f) => {
                let (err, out) = (f.stderr(prog), f.stdout(prog));
                if !err.is_empty() {
                    let _ = io.err().bytes(err.as_bytes());
                }
                if !out.is_empty() {
                    let _ = io.out().bytes(out.as_bytes());
                }
                let _ = io.finish(Status::code(f.code()));
                return f.code();
            }
        };
        let plan = PlanCtx {
            prog: prog.into(),
            ..Default::default()
        };
        let _actions = self.actions(&parsed, &plan);
        let req = Requirements {
            text: true,
            ..Default::default()
        };
        let described = match self.describe(&parsed, &[], &req, &plan) {
            Ok(d) => d,
            Err(e) => {
                let _ = io.err().line(format!("{prog}: {e}").as_bytes());
                let _ = io.finish(Status::code(1));
                return 1;
            }
        };
        let fmt = self.text_formatter(&parsed, &described.schema);
        io.configure_output(described.schema.clone(), fmt);
        let _cs = crate::locale::CodesetScope::for_run(ctx);
        let st = finish_run(prog, self.failure_exit(), self.run(&parsed, ctx, io), io);
        st.as_u8()
    }
}

struct Adapter<A>(std::marker::PhantomData<A>);

impl<A: AppletImpl> Adapter<A> {
    const META: &'static AppletMeta = &A::META;
    const INSTANCE: &'static Adapter<A> = &Adapter(std::marker::PhantomData);

    fn args<'a>(&self, a: &'a ParsedArgs) -> Option<&'a A::Args> {
        a.0.downcast_ref::<A::Args>()
    }
}

fn wrong_args(name: &str) -> String {
    format!("internal error: {name} received another applet's arguments")
}

/// Maps a clap error that slipped past the getopt model to GNU wording.
fn clap_message(e: &clap::Error) -> String {
    use clap::error::{ContextKind, ContextValue, ErrorKind};
    let arg = match e.get(ContextKind::InvalidArg) {
        Some(ContextValue::String(s)) => s.clone(),
        _ => String::new(),
    };
    let name = arg.split_whitespace().next().unwrap_or("").to_string();
    match e.kind() {
        ErrorKind::UnknownArgument if name.starts_with("--") => {
            format!("unrecognized option '{name}'")
        }
        // A bare `-` is an operand (standard input/output), never an option: one too many
        // is GNU's `extra operand '-'` (release sweep 7: `to jsonl out.jsonl -` said
        // `invalid option -- ''`).
        ErrorKind::UnknownArgument if name.starts_with('-') && name != "-" => {
            format!("invalid option -- '{}'", name.trim_start_matches('-'))
        }
        ErrorKind::UnknownArgument => format!("extra operand '{name}'"),
        ErrorKind::TooManyValues | ErrorKind::ArgumentConflict => {
            match e.get(ContextKind::InvalidValue) {
                Some(ContextValue::String(v)) => format!("extra operand '{v}'"),
                _ => first_line(e),
            }
        }
        ErrorKind::MissingRequiredArgument => "missing operand".to_string(),
        _ => first_line(e),
    }
}

fn first_line(e: &clap::Error) -> String {
    let s = e.render().to_string();
    let l = s.lines().next().unwrap_or("").trim();
    l.strip_prefix("error: ").unwrap_or(l).to_string()
}

/// An applet's option table and, until `parse` takes it, the clap command it was read from.
struct Built {
    name: &'static str,
    table: Arc<OptTable>,
    command: Option<clap::Command>,
}

static BUILT: std::sync::Mutex<Vec<Built>> = std::sync::Mutex::new(Vec::new());

/// Where an applet's option table comes from before its clap command is built.
pub type StaticTables = fn(&str) -> Option<&'static crate::getopt::StaticOpts>;

static STATIC_TABLES: std::sync::OnceLock<StaticTables> = std::sync::OnceLock::new();

/// The `gvnix` binary installs its generated tables here (api-0.106; gvnix-cli's
/// `applet_tables.rs`, used for an applet only while its sources hash as they did when
/// the table was written). A binary without them (tests, fuzzers) builds each table from
/// the applet's clap command.
pub fn install_option_tables(f: StaticTables) {
    let _ = STATIC_TABLES.set(f);
}

/// An applet's option table as its clap command defines it, never a generated one: what
/// `gvnix --gvnix-opt-tables` writes, and what the generated tables are tested against.
pub fn option_table_from_clap(a: &dyn DynApplet) -> OptTable {
    OptTable::of_built(&mut a.command())
}

impl<A: AppletImpl> Adapter<A> {
    /// A run asks for the table three times (split, the getopt check, clap's arguments) and
    /// parses once: the command is built once per applet and process, its table read in
    /// place, and the command itself kept for the first `parse` (api-0.106; G10's
    /// sub-millisecond runs paid for a clone and a second build before).
    fn built<R>(&self, f: impl FnOnce(&mut Built) -> R) -> R {
        let name = A::META.name;
        let mut all = BUILT.lock().unwrap_or_else(|e| e.into_inner());
        let i = match all.iter().position(|b| b.name == name) {
            Some(i) => i,
            None => {
                let generated = STATIC_TABLES.get().and_then(|f| f(name));
                let (table, command) = match generated {
                    Some(t) => (OptTable::from_static(t), None),
                    None => {
                        let mut c = self.command();
                        (OptTable::of_built(&mut c), Some(c))
                    }
                };
                all.push(Built {
                    name,
                    table: Arc::new(table),
                    command,
                });
                all.len() - 1
            }
        };
        f(&mut all[i])
    }

    /// The applet's clap command: the one the table was read from, the first time;
    /// a new one after that (a second parse, `cut_error`).
    fn parser(&self) -> clap::Command {
        self.built(|b| b.command.take())
            .unwrap_or_else(|| self.command())
    }
}

impl<A: AppletImpl> DynApplet for Adapter<A> {
    fn meta(&self) -> &'static AppletMeta {
        Self::META
    }

    fn command(&self) -> clap::Command {
        A::command()
            .name(A::META.name)
            .version(A::META.version)
            .infer_long_args(true)
    }

    fn manifest(&self) -> &'static [ActionDef] {
        A::manifest()
    }

    fn options(&self) -> Arc<OptTable> {
        self.built(|t| t.table.clone())
    }

    fn verbatim_args(&self) -> bool {
        A::VERBATIM_ARGS
    }

    fn failure_exit(&self) -> u8 {
        A::FAILURE_EXIT
    }

    fn claimed_options(&self) -> &'static [&'static str] {
        A::CLAIMED_OPTIONS
    }

    fn parse(&self, argv: &[OsString], ctx: &ParseCtx) -> Result<ParsedArgs, ParseFailure> {
        let _cs = crate::locale::CodesetScope::for_env(&ctx.env);
        let usage = |earlier: Vec<String>, message: String| {
            let mut tail = A::usage_hint();
            if let Some(note) = A::usage_note(argv.get(1..).unwrap_or(&[]), ctx) {
                let rest = tail.unwrap_or_else(|| {
                    format!("Try '{} --help' for more information.\n", ctx.prog)
                });
                tail = Some(note + &rest);
            }
            ParseFailure::Usage {
                earlier,
                message,
                code: A::USAGE_EXIT,
                hint: true,
                tail,
                tail_on_stdout: A::USAGE_ON_STDOUT,
                raw: false,
            }
        };
        // glibc order: a `--help`/`--version` ends option processing, so clap only sees the
        // arguments up to it (`cat --help --bogus` prints the help, as GNU does).
        let applet_error = |e: crate::UsageError| ParseFailure::Usage {
            code: e.code.unwrap_or(A::USAGE_EXIT),
            hint: e.hint,
            earlier: e.earlier,
            message: e.message,
            tail: A::usage_hint(),
            // procps prints parse()-time errors with the Try line on stderr like every
            // other tool (api-0.146); only the option table's own errors move.
            tail_on_stdout: false,
            raw: e.raw,
        };
        // `-i.bak` (an optional value of a short option) as clap takes it: `-i=.bak`
        let clap_args = |argv: &[OsString]| {
            let mut v = vec![argv[0].clone()];
            v.extend(
                self.options()
                    .inline_optional_shorts(&argv[1..], A::INLINE_SHORT_VALUES),
            );
            v
        };
        // api-0.80: what the applet reports for the options GNU read before a getopt
        // error (`cut` with argv[0]). A prefix clap refuses has no such error to give.
        let cut_error = |cut: &[OsString]| -> Option<crate::UsageError> {
            let m = self.command().try_get_matches_from(clap_args(cut)).ok()?;
            let cctx = ParseCtx {
                args: cut.get(1..).unwrap_or(&[]).to_vec(),
                options_cut: true,
                ..ctx.clone()
            };
            A::parse(&m, &cctx).err()
        };
        // api-0.81: an option loop that goes on after getopt errors. Every error is printed
        // in the order the loop met it: the applet's deferred ones (from `options_cut`
        // parses of what was read before each getopt error, and of everything after the
        // last), the getopt ones between them; one Try line after the loop. An applet error
        // that is not deferred ends it there, as GNU's `error (EXIT_FAILURE, …)` does.
        let mut notes: Vec<String> = Vec::new();
        let continued;
        let argv: &[OsString] = if A::GETOPT_CONTINUES {
            let checked = self.options().check_all(argv.get(1..).unwrap_or(&[]));
            if checked.faults.is_empty() {
                argv
            } else {
                let mut seen = 0usize;
                // the applet's messages not printed yet; `Some` when the last one ends the loop
                let mut take = |e: crate::UsageError, lines: &mut Vec<String>| {
                    let all: Vec<String> = e.messages().map(str::to_string).collect();
                    lines.extend(all.iter().skip(seen).cloned());
                    seen = seen.max(all.len());
                    (!e.deferred).then_some(e)
                };
                let fatal = |mut lines: Vec<String>, e: crate::UsageError| {
                    lines.pop();
                    ParseFailure::Usage {
                        code: e.code.unwrap_or(A::USAGE_EXIT),
                        hint: e.hint,
                        earlier: lines,
                        message: e.message,
                        tail: A::usage_hint(),
                        tail_on_stdout: false,
                        raw: e.raw,
                    }
                };
                for f in &checked.faults {
                    if A::OPTIONS_IN_ORDER {
                        let mut cut = vec![argv[0].clone()];
                        cut.extend(f.before.iter().cloned());
                        if let Some(e) = cut_error(&cut)
                            && let Some(e) = take(e, &mut notes)
                        {
                            return Err(fatal(notes, e));
                        }
                    }
                    notes.push(f.message.clone());
                }
                let mut rest = vec![argv[0].clone()];
                rest.extend(checked.clean);
                // what the loop read after the last error, up to a `--help`/`--version`
                let read = &rest[..rest.len() - usize::from(checked.ends)];
                if A::OPTIONS_IN_ORDER
                    && let Some(e) = cut_error(read)
                    && let Some(e) = take(e, &mut notes)
                {
                    return Err(fatal(notes, e));
                }
                if !checked.ends {
                    let message = notes.pop().unwrap_or_default();
                    return Err(usage(notes, message));
                }
                // `--help`/`--version` after the errors: printed, exit 0, as GNU's loop
                // reaches it (`du -Q --help`). The messages go first, to stderr.
                continued = rest;
                &continued
            }
        } else {
            argv
        };
        let (keep, ending) = match self.options().check_end(argv.get(1..).unwrap_or(&[])) {
            Ok(k) => k,
            Err((at, message)) => {
                // api-0.80: GNU checked the options before `at` while reading them, so an
                // error the applet finds there comes first; api-0.81: a deferred one is
                // printed and the getopt error follows it.
                if A::OPTIONS_IN_ORDER
                    && let Some(e) = cut_error(&argv[..(at + 1).min(argv.len())])
                {
                    if !e.deferred {
                        return Err(applet_error(e));
                    }
                    let earlier = e.messages().map(str::to_string).collect();
                    return Err(usage(earlier, message));
                }
                return Err(usage(Vec::new(), message));
            }
        };
        let mut argv = &argv[..argv.len().min(keep + 1)];
        // A `--help`/`--version` after deferred errors (api-0.81; `nl -b x --help`): GNU
        // printed them while reading the options before it, then prints the help and exits
        // 0. A fatal one there ends GNU's loop before it reaches the help
        // (`du --threshold=x --help`: the error, exit 1); a cut parse reports only checks
        // GNU makes in its loop, so that error is the answer.
        // `ending`: the walk stopped at the option itself; a `--help` after `--`, or one
        // that is an option's value, is an operand (`nl -b x -- --help`: the error, Try).
        if ending
            && A::OPTIONS_IN_ORDER
            && notes.is_empty()
            && let Some(e) = cut_error(&argv[..argv.len() - 1])
        {
            if !e.deferred {
                return Err(applet_error(e));
            }
            notes = e.messages().map(str::to_string).collect();
        }
        // The help or version text does not depend on the options before it: with
        // messages to print first, it is taken from that option alone.
        let alone;
        if ending && !notes.is_empty() {
            alone = [argv[0].clone(), argv[argv.len() - 1].clone()];
            argv = &alone;
        }
        let m = match self.parser().try_get_matches_from(clap_args(argv)) {
            Ok(m) => m,
            Err(e) if !e.use_stderr() => {
                // api-0.137: clap's default version flag prints the core's text (08 §2)
                let text = if e.kind() == clap::error::ErrorKind::DisplayVersion {
                    crate::version_text(&A::META)
                } else {
                    e.render().to_string()
                };
                return Err(if notes.is_empty() {
                    ParseFailure::Display(text)
                } else {
                    ParseFailure::DisplayAfter {
                        errors: notes,
                        text,
                    }
                });
            }
            Err(e) => return Err(usage(notes, clap_message(&e))),
        };
        let ctx = ParseCtx {
            args: argv.get(1..).unwrap_or(&[]).to_vec(),
            options_cut: false,
            ..ctx.clone()
        };
        let a = A::parse(&m, &ctx).map_err(|e| {
            let mut f = applet_error(e);
            if let ParseFailure::Usage { earlier, .. } = &mut f {
                notes.append(earlier);
                *earlier = std::mem::take(&mut notes);
            }
            f
        })?;
        let dbg = format!("{a:?}");
        Ok(ParsedArgs(Box::new(a), dbg, prefixed(&ctx.prog, &notes)))
    }

    fn actions(&self, a: &ParsedArgs, ctx: &PlanCtx) -> Vec<Action> {
        let Some(args) = self.args(a) else {
            return Vec::new();
        };
        A::actions(args, ctx)
            .into_iter()
            .map(|mut act| {
                if act.class.is_none() {
                    act.class = A::manifest()
                        .iter()
                        .find(|d| d.name == act.name)
                        .map(|d| d.class);
                }
                act
            })
            .collect()
    }

    fn describe(
        &self,
        a: &ParsedArgs,
        input: &[Arc<Schema>],
        req: &Requirements,
        ctx: &PlanCtx,
    ) -> Result<Described, PlanError> {
        let args = self
            .args(a)
            .ok_or_else(|| PlanError::new(wrong_args(A::META.name)))?;
        A::describe(args, input, req, ctx)
    }

    fn text_formatter(&self, a: &ParsedArgs, s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        A::text_formatter(self.args(a)?, s)
    }

    fn output_format(&self, a: &ParsedArgs) -> Option<&'static str> {
        A::output_format(self.args(a)?)
    }

    fn unbounded(&self, a: &ParsedArgs) -> bool {
        self.args(a).is_some_and(A::unbounded)
    }

    fn run(&self, a: &ParsedArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        let _cs = crate::locale::CodesetScope::for_run(ctx);
        let args = self
            .args(a)
            .ok_or_else(|| RunError::Other(wrong_args(A::META.name)))?;
        if !a.2.is_empty() {
            // errors GNU printed before the `--help`/`--version` it then ran (api-0.81)
            let _ = io.err().bytes(a.2.as_bytes());
        }
        A::run(args, ctx, io)
    }
}

/// Why a command that failed may have: it does not declare the system it runs on.
fn not_for(here: PlatformSet, declared: PlatformSet) -> Option<String> {
    (!declared.contains(here)).then(|| {
        let (here, there) = (here.names().join(", "), declared.names().join(", "));
        format!("this command is not made for {here}, only for {there}")
    })
}

/// Notes are for a person: on a terminal, never in a script's or a log's stderr.
/// `GVNIX_NOTES=on` or `off` decides instead.
fn notes_wanted() -> bool {
    match std::env::var("GVNIX_NOTES").as_deref() {
        Ok("on") => true,
        Ok("off") => false,
        _ => std::io::IsTerminal::is_terminal(&std::io::stderr()),
    }
}

/// Turns a stage's result into its final status: reports a fatal error or a write error
/// on stdout GNU-style (`<prog>: write error: …`), flushes, and sends `Eos`. `failure` is
/// the applet's [`AppletImpl::FAILURE_EXIT`], the status of both.
#[doc(hidden)]
pub fn finish_run(
    prog: &str,
    failure: u8,
    r: Result<Status, RunError>,
    io: &mut StageIo,
) -> Status {
    if r.is_ok() && notes_wanted() {
        let mut notes = io.out().take_notes();
        notes.extend(io.out().unknown_here());
        if !notes.is_empty() {
            let _ = io.out().flush();
        }
        for n in notes {
            let _ = io.err().line(format!("{prog}: note: {n}").as_bytes());
        }
    }
    if r.is_err() {
        // As glibc's `error()`: the output so far goes out before the diagnostic.
        let _ = io.out().flush();
    }
    let mut st = match r {
        Ok(s) => Status::worst(io.status(), s),
        Err(RunError::Denied(m)) => {
            let _ = io.err().line(format!("{prog}: {m}").as_bytes());
            Status::denied()
        }
        Err(e) => {
            let _ = io.err().line(format!("{prog}: {e}").as_bytes());
            Status::worst(io.status(), Status::code(failure))
        }
    };
    if let Some(e) = io.finish_out(st) {
        if e.kind() == std::io::ErrorKind::BrokenPipe {
            // Our stdout's reader is gone: GNU tools die of SIGPIPE (128 + 13).
            st = Status::code(141);
        } else {
            let _ = io
                .err()
                .line(format!("{prog}: write error: {}", gvnix_sys::error_text(&e)).as_bytes());
            st = Status::worst(st, Status::code(failure));
        }
    }
    if st.as_u8() != 0
        && let Some(n) = not_for(PlatformSet::current(), io.platforms())
        && notes_wanted()
    {
        let _ = io.err().line(format!("{prog}: note: {n}").as_bytes());
    }
    io.finish_err(st);
    st
}

/// One registered applet, submitted by [`crate::register_applet!`].
pub struct Registration {
    /// The applet's name, kept here so that [`find`] compares names in this table: asking
    /// each applet for its `meta()` runs a function inside each applet's code, and a cold
    /// start paid a page fault for most of them (api-0.105).
    name: &'static str,
    make: fn() -> &'static dyn DynApplet,
}

impl Registration {
    pub const fn new<A: AppletImpl>() -> Registration {
        Registration {
            name: A::META.name,
            make: Self::make::<A>,
        }
    }

    fn make<A: AppletImpl>() -> &'static dyn DynApplet {
        Adapter::<A>::INSTANCE
    }

    pub fn applet(&self) -> &'static dyn DynApplet {
        (self.make)()
    }
}

inventory::collect!(Registration);

/// Every registered applet, sorted by name.
pub fn registered() -> Vec<&'static dyn DynApplet> {
    let mut v: Vec<_> = inventory::iter::<Registration>
        .into_iter()
        .map(|r| r.applet())
        .collect();
    v.sort_by_key(|a| a.meta().name);
    v
}

/// The applet registered under `name`; else the command of that name that [`install_packaged`]
/// knows. A built-in command always wins.
pub fn find(name: &str) -> Option<&'static dyn DynApplet> {
    built_in(name).or_else(|| PACKAGED.get().and_then(|f| f(name)))
}

/// The applet registered under `name`, packages left out (api-0.173).
pub fn built_in(name: &str) -> Option<&'static dyn DynApplet> {
    inventory::iter::<Registration>
        .into_iter()
        .find(|r| r.name == name)
        .map(Registration::applet)
}

/// Finds a command that is not built in.
pub type Packaged = fn(&str) -> Option<&'static dyn DynApplet>;

static PACKAGED: std::sync::OnceLock<Packaged> = std::sync::OnceLock::new();

/// The `gvnix` binary installs its packages here (api-0.173): [`find`] asks `f` for every name
/// that is not built in. [`registered`] never lists them.
pub fn install_packaged(f: Packaged) {
    let _ = PACKAGED.set(f);
}

/// `A` as the registry would give it, without registering it (api-0.173, `gvnix pkg`).
pub fn adapt<A: AppletImpl>() -> &'static dyn DynApplet {
    Adapter::<A>::INSTANCE
}

/// The option checks of an applet without GNU's special cases, for a [`DynApplet`] that is no
/// [`AppletImpl`] (api-0.173): getopt's rules and messages first, then clap's matches.
/// `argv[0]` is the applet's name, `version` the text of `--version`; a usage error ends with
/// status 1.
pub fn parse_plain(
    a: &dyn DynApplet,
    argv: &[OsString],
    version: &str,
) -> Result<clap::ArgMatches, ParseFailure> {
    let usage = |message: String| ParseFailure::Usage {
        earlier: Vec::new(),
        message,
        code: 1,
        hint: true,
        tail: None,
        tail_on_stdout: false,
        raw: false,
    };
    let keep = a
        .options()
        .check(argv.get(1..).unwrap_or(&[]))
        .map_err(usage)?;
    let argv = &argv[..argv.len().min(keep + 1)];
    a.command().try_get_matches_from(argv).map_err(|e| {
        if e.use_stderr() {
            usage(clap_message(&e))
        } else if e.kind() == clap::error::ErrorKind::DisplayVersion {
            ParseFailure::Display(version.to_string())
        } else {
            ParseFailure::Display(e.render().to_string())
        }
    })
}

#[cfg(test)]
mod usage_tests {
    use super::*;

    #[test]
    fn usage_tail_replaces_the_try_line() {
        let f = |message: &str, tail: Option<&str>| {
            ParseFailure::Usage {
                earlier: Vec::new(),
                message: message.into(),
                code: 1,
                hint: true,
                tail: tail.map(str::to_string),
                tail_on_stdout: false,
                raw: false,
            }
            .message("sed")
        };
        assert_eq!(
            f("bad", None),
            "sed: bad\nTry 'sed --help' for more information.\n"
        );
        assert_eq!(f("bad", Some("Usage: sed X\n")), "sed: bad\nUsage: sed X\n");
        assert_eq!(f("", Some("Usage: sed X\n")), "Usage: sed X\n");
    }

    /// procps `sysctl` (api-0.146): the message on stderr, the usage tail on stdout.
    #[test]
    fn a_command_that_is_not_for_this_system_says_so() {
        assert_eq!(not_for(PlatformSet::LINUX, PlatformSet::LINUX), None);
        let n = not_for(PlatformSet::WINDOWS, PlatformSet::LINUX).unwrap();
        assert_eq!(n, "this command is not made for windows, only for linux");
    }

    #[test]
    fn usage_tail_on_stdout() {
        let f = ParseFailure::Usage {
            earlier: Vec::new(),
            message: "unrecognized option '--du'".into(),
            code: 0,
            hint: true,
            tail: Some("\nUsage:\n sysctl [options]\n".into()),
            tail_on_stdout: true,
            raw: false,
        };
        assert_eq!(f.stderr("sysctl"), "sysctl: unrecognized option '--du'\n");
        assert_eq!(f.stdout("sysctl"), "\nUsage:\n sysctl [options]\n");
        // an empty message: stderr is empty, the tail alone is on stdout
        let f = ParseFailure::Usage {
            earlier: Vec::new(),
            message: String::new(),
            code: 0,
            hint: true,
            tail: Some("Usage:\n".into()),
            tail_on_stdout: true,
            raw: false,
        };
        assert_eq!(f.stderr("sysctl"), "");
        assert_eq!(f.stdout("sysctl"), "Usage:\n");
        // and without the flag the rendering is GNU's: everything on stderr
        let mut g = f;
        if let ParseFailure::Usage { tail_on_stdout, .. } = &mut g {
            *tail_on_stdout = false;
        }
        assert_eq!(g.stderr("sysctl"), "Usage:\n");
        assert_eq!(g.stdout("sysctl"), "");
    }
}
