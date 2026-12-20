use crate::upstream::unexpand::{Sink, Step, Unexpander};
use gvnix_applet_api::prelude::*;
// not in the prelude: the writer `StageIo::out()` hands out
use gvnix_applet_api::Output;

/// Writes converted lines to the `out` port. `terminated` lines go out with `\n`, the last
/// piece of an operand that had no newline goes out as bytes (04 §9: never invent data).
/// `part` is the same bytes with no line behind them: the head of a line too big to hold
/// at once, which only a text port may see in pieces.
struct PortSink<'a> {
    out: &'a mut Output,
}

impl Sink for PortSink<'_> {
    fn line(&mut self, bytes: &[u8], terminated: bool) -> bool {
        let flow = if terminated {
            self.out.line_with(bytes, b'\n')
        } else {
            self.out.bytes(bytes)
        };
        flow != Flow::Stop
    }

    fn part(&mut self, bytes: &[u8]) -> bool {
        self.out.bytes(bytes) != Flow::Stop
    }

    fn streams_text(&self) -> bool {
        self.out.renders_text()
    }
}

pub fn run(
    a: &crate::args::UnexpandArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    use crate::args::Display;
    // `--help`/`--version`: print and succeed; nothing about the operands is looked at
    // (glibc prints from inside the option loop and exits). Which of this and a bad tab
    // list happens is decided in `parse`, in argv order: `unexpand --help -t x` prints the
    // help, `unexpand -t x --help` only reports `‘x’`.
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }

    // A tab list GNU refuses (`-t 0`, `-t x`, a list that does not ascend, an obsolete
    // number that does not fit): its message or messages, exit 1, nothing read, no
    // `Try 'unexpand --help'` line — the reference prints exactly that, so these are
    // error records and not `UsageError`s.
    if !a.tab_error.is_empty() {
        for message in &a.tab_error {
            io.err_record(ErrRecord::new(crate::Unexpand::META.name, message.clone()));
        }
        io.set_failed(1);
        return Ok(io.status());
    }

    // GNU's `convert_entire_line`: `-a` or `-t`'s implication of it, and `--first-only`
    // cancels both (`unexpand.c`'s `main` applies it after the loop, before the first
    // byte is read).
    let convert_entire_line = (a.all || a.saw_tabs) && !a.first_only;

    // One unexpander for the whole run, not one per operand: GNU's `unexpand ()` calls
    // `next_file (fp)` from inside the line loop, so an operand that ends without a
    // newline leaves the column, the tab-stop index and the pending blanks of its last
    // line to the next operand (golden `unexpand-backspace-between-operands`).
    let mut unexpander = Unexpander::new(a.stops.finish(), convert_entire_line);

    // `-` is stdin for GNU too (`next_file` opens a name of "-" as standard input), which
    // is what `open_operands` does; with no operands the stage input is read, as in GNU's
    // `set_file_list (optind < argc ? &argv[optind] : nullptr)`.
    for op in io.open_operands(ctx, &a.operands) {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let op = match op {
            Ok(o) => o,
            Err(e) => {
                // `unexpand: nope: No such file or directory`, and on to the next operand
                // (GNU's `next_file` loop, which sets `exit_status` and keeps going).
                let _ = io.soft_error(e.path(), e.io());
                continue;
            }
        };
        let path = op.path().to_path_buf();
        let mut input = op.input;
        let mut chunks = input.chunks();
        while let Some(got) = chunks.next_chunk() {
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
            let chunk = match got {
                Ok(c) => c,
                Err(e) => {
                    // GNU reports a read error the way it reports an open failure
                    // (`error (0, errno, "%s", quotef (file))`) and moves on to the next
                    // operand, which is what `soft_error` + `break` do.
                    let _ = io.soft_error(&path, &e);
                    break;
                }
            };
            {
                let mut sink = PortSink { out: io.out() };
                match unexpander.feed(chunk, &mut sink) {
                    Step::Ok => {}
                    Step::Stop => return Ok(io.status()), // the reader of our output went away (04 §9)
                    Step::TooLong => return Ok(too_long(io)),
                }
            }
            // Converting blanks to tabs never produces more bytes than the input, but a
            // line of nothing but blanks does flow out as it is read; flushing per chunk
            // keeps a pipe's reader from waiting on us.
            if io.out().flush() == Flow::Stop {
                return Ok(Status::OK);
            }
        }
    }

    // The last line of the last operand, if it had no newline of its own.
    {
        let mut sink = PortSink { out: io.out() };
        match unexpander.finish(&mut sink) {
            Step::Ok | Step::TooLong => {}
            Step::Stop => return Ok(io.status()),
        }
    }
    if io.out().flush() == Flow::Stop {
        return Ok(Status::OK);
    }

    // `unexpand` never dies on input: 04 §7.
    Ok(io.status())
}

/// GNU's `error (EXIT_FAILURE, 0, _("input line is too long"))`, which ends the program:
/// one message, exit 1, the output up to here already written. `unexpand.c` reaches it
/// only when a column passes `UINTMAX_MAX` or a tab stop lands before the current column
/// through wrapping arithmetic, so no real input can (see NOTES.md, "Unreproducible
/// branches").
fn too_long(io: &mut StageIo) -> Status {
    io.err_record(ErrRecord::new(
        crate::Unexpand::META.name,
        "input line is too long".to_string(),
    ));
    io.set_failed(1);
    io.status()
}
