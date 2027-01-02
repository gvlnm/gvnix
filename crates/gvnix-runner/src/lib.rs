//! The gvnix runner (C1.7–C1.10): the argument splitter, `config.yml`, the `gvnix run`
//! pipeline syntax, and the executor that wires stages into a graph and runs them.

pub mod config;
pub mod decode;
mod exec;
pub mod graph;
/// Private; public for [`decode::DecodeJob`] only.
#[doc(hidden)]
pub mod inputs;
mod mqtt;
mod nats;
pub mod pipeline;
pub mod profile;
pub mod query;
pub mod reshape;
pub mod routes;
mod s3;
pub mod schema_file;
pub mod snapshot;
pub mod split;
mod table;
mod telegram;
mod web;

pub use exec::{
    Refusal, RunOpts, Session, TelegramChat, authorize_exec, authorize_install_links,
    authorize_secret_write, read_secret, run, set_startup_only, shell_path_check, telegram_ask,
    worker_process_name,
};
pub use pipeline::{PIPE_WORD, StageSpec, parse, pipe_word, split_argv};

/// The prefix of the links that live next to GNU's tools on `PATH` (02 §3.5.1): `gv-ls` is
/// `ls`.
pub const LINK_PREFIX: &str = "gv-";

/// The applet a command word names (02 §3.5.1): `gv-NAME` is `NAME` when `NAME` is an
/// applet of this build (`gv-[` is not: `gv-test`); any other word is itself. Every place
/// that turns a command word into an applet goes through this: a link's `argv[0]`,
/// `gvnix X`, a stage of `__p__`/`gvnix run`/`--batch`, a legacy child, `gvnix sh`.
pub fn applet_word(word: &str) -> &str {
    match word.strip_prefix(LINK_PREFIX) {
        Some(rest) if rest != "[" && gvnix_applet_api::find(rest).is_some() => rest,
        _ => word,
    }
}

/// Runs one applet invocation (`gvnix cat -n f`, or a `cat` link): a one-stage pipeline.
pub fn run_argv(sess: &Session, argv: Vec<std::ffi::OsString>) -> u8 {
    run(
        sess,
        vec![StageSpec {
            argv,
            redirs: Vec::new(),
        }],
        RunOpts::default(),
    )
}

/// [`run_argv`] with the options a caller chose (`--pipefail`, `GVNIX_PIPEFAIL`).
pub fn run_argv_with(sess: &Session, argv: Vec<std::ffi::OsString>, opts: RunOpts) -> u8 {
    run(
        sess,
        vec![StageSpec {
            argv,
            redirs: Vec::new(),
        }],
        opts,
    )
}

/// Runs `gvnix run '<pipeline>'`.
pub fn run_pipeline(sess: &Session, text: &str, opts: RunOpts) -> u8 {
    match parse(text) {
        Ok(specs) => run(sess, specs, opts),
        Err(e) => {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "gvnix: run: {e}");
            2
        }
    }
}
