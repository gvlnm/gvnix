use crate::{
    Described, ParseCtx, PlanCtx, PlanError, Requirements, RunCtx, RunError, StageIo,
    TextFormatter, UsageError,
};
use gvnix_core::{Action, ActionDef, PlatformSet, Schema, Status};
use std::ffi::OsString;
use std::sync::Arc;

/// What kind of stage an applet is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum AppletKind {
    Source,
    Transform,
    Sink,
    Effect,
}

/// What an applet reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum InputKind {
    None,
    Bytes,
    Rows,
    Either,
}

/// A named input or output port of a stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PortDef {
    pub name: &'static str,
    pub doc: &'static str,
    /// `in0`, `in1`, … for applets such as `paste` and `comm`.
    pub variadic: bool,
}

impl PortDef {
    pub const IN: PortDef = PortDef {
        name: "in",
        doc: "standard input / operands",
        variadic: false,
    };
    pub const OUT: PortDef = PortDef {
        name: "out",
        doc: "standard output",
        variadic: false,
    };
    pub const ERR: PortDef = PortDef {
        name: "err",
        doc: "error records / stderr",
        variadic: false,
    };
}

/// Static description of an applet (04 §2.1).
#[derive(Clone, Copy, Debug)]
pub struct AppletMeta {
    pub name: &'static str,
    pub version: &'static str,
    pub gnu_ref: &'static str,
    pub upstream: &'static str,
    pub kind: AppletKind,
    pub input: InputKind,
    pub platforms: PlatformSet,
    pub bounded_memory: bool,
    pub inputs: &'static [PortDef],
    pub outputs: &'static [PortDef],
}

/// The typed applet trait (04 §2). The registry adapts it to [`crate::DynApplet`].
pub trait AppletImpl: Send + Sync + 'static {
    type Args: Send + Sync + Clone + std::fmt::Debug + 'static;

    const META: AppletMeta;

    /// Exit code for usage errors (bad options, bad values): GNU's `EXIT_FAILURE` (1) for
    /// most coreutils; some use 2 (`ls`, `du`). Take it from the spec card.
    const USAGE_EXIT: u8 = 1;

    /// Exit code when the stage fails on its own account after parsing (api-0.62): a write
    /// error on its output, or a `RunError` it returns. GNU's `exit_failure`: 1 for most
    /// coreutils; `EXIT_CANCELED` (125) for the tools that run a command (`env`, `nohup`,
    /// `timeout`, `chroot`), so their own failure is told from the command's status.
    const FAILURE_EXIT: u8 = 1;

    /// The arguments are data (`echo`, `printf`): the core passes every argument through
    /// untouched, so `echo --sql` prints `--sql`. gvnix options are then recognized only
    /// after the marker `--gvnix` (`echo a b --gvnix --emit jsonl`). Set only if the spec card
    /// says so.
    const VERBATIM_ARGS: bool = false;

    /// Short options whose optional value is the rest of their cluster, as glibc's `i::`
    /// (`sed -i.bak`; api-0.45): the dispatcher hands them to clap as `-i=.bak`. Others
    /// with an optional value keep it for their long form only (`ls -F`, `--classify[=W]`).
    const INLINE_SHORT_VALUES: &'static [char] = &[];

    /// GNU checks some option values while it reads the options (`head -n x -c` says
    /// `invalid number of lines: 'x'`, not that `-c` lacks its value). Set it when the
    /// applet does such checks in `parse()` (api-0.80): when the core's getopt check fails
    /// at an argument, it first calls `parse()` on the arguments before it, with
    /// [`ParseCtx::options_cut`] set, and an error from there is the one printed.
    ///
    /// [`ParseCtx::options_cut`]: crate::ParseCtx::options_cut
    const OPTIONS_IN_ORDER: bool = false;

    /// GNU's option loop goes on after a getopt error (`default: ok = false;`, then
    /// `if (!ok) usage (EXIT_FAILURE);` after the loop: `du`, `nl`; api-0.81). The core
    /// then reports every getopt error, in order, with the applet's [`UsageError::deferred`]
    /// errors between them, and one Try line at the end; a `--help`/`--version` after them
    /// still prints and exits 0, after the messages. Most GNU tools stop at the first one
    /// (`usage (EXIT_FAILURE)` in `default:`), which is the default.
    ///
    /// [`UsageError::deferred`]: crate::UsageError::deferred
    const GETOPT_CONTINUES: bool = false;

    /// What follows a usage error in place of "Try '<prog> --help' for more
    /// information." (api-0.44): GNU sed prints its whole usage text there. A
    /// `UsageError` with an empty message then prints this alone (sed without a script).
    fn usage_hint() -> Option<String> {
        None
    }

    /// procps `sysctl`'s option errors (release sweep 12a, job 365): a message goes to
    /// stderr and the tail — [`usage_hint`](Self::usage_hint), or the Try line — goes to
    /// **stdout**, with the status [`USAGE_EXIT`](Self::USAGE_EXIT) (0 there). False (GNU
    /// and the other procps tools: message and tail both on stderr). Only the errors of
    /// the option table (getopt's `default:` case, an unknown/ambiguous option, a missing
    /// argument) move; `parse()`'s own errors never do — procps prints those with the Try
    /// line on stderr like every other tool.
    const USAGE_ON_STDOUT: bool = false;

    /// Extra lines between an option error and the "Try" line (api-0.53), from the
    /// arguments as typed (`args`, without `argv[0]`). GNU `rm` adds
    /// `Try 'rm ./-foo' to remove the file '-foo'.` when `-foo` names an existing file
    /// (`diagnose_leading_hyphen`, src/rm.c:102-121). Called only for errors of the option
    /// table (getopt's `default:` case), never for `parse()`'s own errors. It may look at
    /// the file system: `ctx.cwd` is the stage's directory. Each line ends with `\n`.
    fn usage_note(args: &[OsString], ctx: &ParseCtx) -> Option<String> {
        let _ = (args, ctx);
        None
    }

    /// Reserved option names this applet's own command line already uses (04 §8, owner's
    /// decision 2026-11-14): e.g. `&["sql", "in"]` for a tool whose real CLI has `--sql` and
    /// `--in`. The splitter then leaves those names to the applet; their gvnix meaning is
    /// reached after the `--gvnix` marker (`tool --sql x --gvnix --sql "WHERE …"`). Only the
    /// exact reserved names may be claimed (`sql`, `select`, `port`, `emit`, `in`, `profile`,
    /// `routes`, `crlf`, `seed`, `schema`, `schema-required`, `store`, `snapshot`, `snapshot-force`, `diff`, `diff-ignore`,
    /// `dry-run`, `stats`, `explain`, `fail-on-change`, `allow-inline-secrets`), never the
    /// `out_`/`err_`/`gvnix-` prefixes or the marker. Set only if the spec card says so.
    const CLAIMED_OPTIONS: &'static [&'static str] = &[];

    /// GNU-compatible CLI definition. Never declare reserved options (04 §8). Define long
    /// options in GNU's `long_options` order: ambiguity messages list them in that order.
    fn command() -> clap::Command;

    /// clap matches → typed args. Validate here, not in `run()`.
    fn parse(m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<Self::Args, UsageError>;

    /// Every action this applet can ever emit.
    fn manifest() -> &'static [ActionDef];

    /// Actions this invocation will perform. Pure: no I/O.
    fn actions(a: &Self::Args, ctx: &PlanCtx) -> Vec<Action>;

    /// Output schema and plan lowering. Pure: no I/O.
    fn describe(
        a: &Self::Args,
        input: &[Arc<Schema>],
        req: &Requirements,
        ctx: &PlanCtx,
    ) -> Result<Described, PlanError>;

    /// Do the work.
    fn run(a: &Self::Args, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError>;

    /// GNU text rendering of your rows. `None`: rows render as `{line}` / tab-separated
    /// present fields; bytes pass through.
    fn text_formatter(_a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        None
    }

    /// The applet writes records in a gvnix format (02 §13.2), not text: `from jsonl f`
    /// returns `Some("jsonl")`. The core then decodes its output bytes with that format, so
    /// `--sql`, `--select`, `--emit` and `--out_*` see the records' fields (api-0.33). One of
    /// `gvnix_formats::DECODERS`. Only `from` sets it.
    fn output_format(_a: &Self::Args) -> Option<&'static str> {
        None
    }

    /// The output never ends with these arguments (api-0.38): `tail -f`/`-F`, `shuf -r`
    /// without `-n`. The core then refuses whole-input operations in the stage's `--sql`
    /// (`ORDER BY`, aggregates, `GROUP BY`, `DISTINCT`) at plan time, and a decoder after
    /// the stage (`--in FMT,at=output`) turns a bad record into an error record on `:err`
    /// and goes on, instead of stopping (02 §13.2 "Following a file").
    fn unbounded(_a: &Self::Args) -> bool {
        false
    }
}
