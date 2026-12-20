//! Wiring the format engine to the stage: bytes to `out`, GNU's messages to `err`, and the
//! exit status GNU would use.

use crate::args::{Display, PrintfArgs};
use crate::engine;
use gvnix_applet_api::prelude::*;

pub fn run(a: &PrintfArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        // `--help` and `--version` as the only argument: the text on stdout, exit 0.
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(Status::OK);
    }
    let format = a
        .format
        .as_deref()
        .map(crate::platform::arg_bytes)
        .unwrap_or_default();
    let args: Vec<Vec<u8>> = a
        .arguments
        .iter()
        // `&OsString` is not `&OsStr` as a function reference, so this one stays a closure
        .map(|s| crate::platform::arg_bytes(s))
        .collect();
    // The environment is data, and one fact about it changes what GNU prints. The locale is
    // not one: gvnix reads no locale (approved deviation 3, NOTES.md), so a character constant
    // decodes as UTF-8 whatever LC_ALL/LC_CTYPE/LANG say.
    let env = engine::Env {
        posixly_correct: ctx.env("POSIXLY_CORRECT").is_some(),
    };
    let outcome = engine::run(&format, &args, env, &mut |sink| match sink {
        engine::Sink::Bytes(b) => io.out().bytes(b) == Flow::Continue,
        engine::Sink::Message(e) => {
            // The two steps glibc's `error()` takes — flush what was written, then the
            // message — so a message follows the output that came before it on a terminal or
            // a merged `2>&1` pipe, exactly as `StageIo::err_record` (stage.rs:275) does for
            // the core's own errors. Not `err_record` itself: it sets the stage status to 1,
            // and two behaviours depend on this not doing that. A `\c` leaves through
            // `exit (EXIT_SUCCESS)` (src/printf.c:220-222), so `printf '%d\c' x` exits 0
            // after its report; and a warning — "character(s) following character constant
            // have been ignored", "ignoring excess arguments" — leaves 0. The status stays
            // what `Outcome::failed` decided from the whole run.
            let _ = io.out().flush();
            let msg = format!("printf: {}\n", e.text());
            io.err().bytes(msg.as_bytes());
            true
        }
    });
    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }
    // The status comes from the messages, except after a `\c`, which leaves `main` through
    // `exit (EXIT_SUCCESS)`: only a failed write is left to set it (see `Ended::Stop`).
    Ok(if outcome.failed() {
        Status::code(1)
    } else {
        Status::OK
    })
}
