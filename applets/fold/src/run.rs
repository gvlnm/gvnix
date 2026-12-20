use crate::upstream::fold::{FoldSink, Folder};
use gvnix_applet_api::prelude::*;
// not in the prelude: the writer `StageIo::out()` hands out
use gvnix_applet_api::Output;

/// Writes folded lines to the `out` port. `terminated` lines go out with `\n`, the last
/// piece of an operand that had no newline goes out as bytes (04 §9: never invent data).
struct PortSink<'a> {
    out: &'a mut Output,
}

impl FoldSink for PortSink<'_> {
    fn line(&mut self, bytes: &[u8], terminated: bool) -> bool {
        let flow = if terminated {
            self.out.line_with(bytes, b'\n')
        } else {
            self.out.bytes(bytes)
        };
        flow != Flow::Stop
    }
}

pub fn run(
    a: &crate::args::FoldArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    use crate::args::Display;
    // `--help`/`--version`: print and succeed; nothing about the operands is looked at
    // (glibc prints from inside the option loop and exits). The text is ours — NOTES.md.
    // Whether this or the width error below happens is decided in `parse`, in argv order:
    // `fold --help -w x` prints the help, `fold -w x --help` only reports `‘x’`.
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }

    // A width GNU refuses (`-w 0`, `-w x`, `-w 99999999999999999999999`): one message,
    // exit 1, nothing read, no `Try 'fold --help'` line — the reference prints exactly
    // that, so this is an error record and not a `UsageError`.
    if let Some(message) = &a.bad_width {
        io.err_record(ErrRecord::new(crate::Fold::META.name, message.clone()));
        io.set_failed(1);
        return Ok(io.status());
    }

    // `-` is stdin for GNU too (`fold_file ("-")`), which is what `open_operands` does;
    // with no operands the stage input is read, as in GNU's `if (optind == argc)`.
    for op in io.open_operands(ctx, &a.operands) {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let op = match op {
            Ok(o) => o,
            Err(e) => {
                // `fold: nope: No such file or directory`, and on to the next operand
                // (GNU's `fold_files` loop and `ok` flag).
                let _ = io.soft_error(e.path(), e.io());
                continue;
            }
        };
        let path = op.path().to_path_buf();
        let mut input = op.input;
        // One folder per operand: `column`, `width` and the pending line restart at every
        // `fold_file` call in GNU, and an operand's last line without a newline is not
        // given one (it is not even counted as having read a newline).
        let mut folder = Folder::new(a.width, a.opts.spaces, a.opts.bytes);
        let mut chunks = input.chunks();
        let mut failed = false;
        let mut stopped = false;
        while !stopped {
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
            let Some(got) = chunks.next_chunk() else {
                break;
            };
            let chunk = match got {
                Ok(c) => c,
                Err(e) => {
                    // GNU reports it the same way it reports an open failure —
                    // `error (0, saved_errno, "%s", quotef (filename))` — and moves on to
                    // the next operand, which is what `soft_error` + `continue` do.
                    let _ = io.soft_error(&path, &e);
                    failed = true;
                    break;
                }
            };
            {
                let mut sink = PortSink { out: io.out() };
                if !folder.feed(chunk, &mut sink) {
                    stopped = true;
                }
            }
            if stopped {
                return Ok(io.status()); // the reader of our output went away (04 §9)
            }
            // A fold's lines are short; flushing per chunk keeps a pipe's reader from
            // waiting on us (the same reason `cat` flushes per chunk).
            if io.out().flush() == Flow::Stop {
                return Ok(Status::OK);
            }
        }
        if !stopped && !failed {
            let ok = {
                let mut sink = PortSink { out: io.out() };
                folder.finish(&mut sink)
            };
            if !ok {
                return Ok(io.status());
            }
            if io.out().flush() == Flow::Stop {
                return Ok(Status::OK);
            }
        }
    }

    // `fold` never dies on input: 04 §7.
    Ok(io.status())
}
