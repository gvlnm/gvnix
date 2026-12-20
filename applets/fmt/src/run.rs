use crate::upstream::fmt::{ByteSource, FormatOutcome, Formatter, Opts, Sink, set_prefix};
use gvnix_applet_api::prelude::*;
// not in the prelude: the writer `StageIo::out()` hands out
use gvnix_applet_api::Output;

/// Writes fmt's output to the `out` port as raw byte runs — the formatter emits whole
/// runs of the output stream (line boundaries and all, past a per-run cap), so every
/// call is [`Sink::bytes`]. Answers `false` when the reader of our output went away and
/// the formatter stops (04 §9).
struct PortSink<'a> {
    out: &'a mut Output,
    /// The shared SIGINT flag. fmt's C transcription has no loop of its own to poll (its
    /// `format()` runs to the end of one operand), so every write is also the place a
    /// cancellation is noticed — the same job `fold`'s per-chunk `ctx.cancelled()` check
    /// does in its read loop (04 §9).
    cancel: &'a RunCtx,
}

impl Sink for PortSink<'_> {
    fn bytes(&mut self, b: &[u8]) -> bool {
        if self.cancel.cancelled() {
            return false;
        }
        self.out.bytes(b) != Flow::Stop
    }
}

pub fn run(
    a: &crate::args::FmtArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    use crate::args::Display;
    // `--help`/`--version`: print and succeed; nothing about the operands is looked at
    // (glibc prints from inside the option loop and exits). The text is ours — NOTES.md.
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }

    // A width GNU refuses (`-w x`, `-w 2501`, `-g 76`): one message, exit 1, nothing read,
    // no `Try 'fmt --help'` line — the reference prints exactly that, so this is an error
    // record and not a `UsageError`.
    if let Some(message) = &a.bad_width {
        io.err_record(ErrRecord::new(crate::Fmt::META.name, message.clone()));
        io.set_failed(1);
        return Ok(io.status());
    }

    // The prefix, trimmed as `set_prefix(optarg)` does it (fmt.c:456-472); the last `-p`
    // wins, which is what `parse` read. No `-p` (or `-p ''`) trims to no prefix at all.
    let (lead, prefix_bytes, full_length, length) = set_prefix(&a.prefix);
    let base_opts = Opts {
        crown: a.opts.crown,
        tagged: a.opts.tagged,
        split: a.opts.split,
        uniform: a.opts.uniform,
        prefix: prefix_bytes,
        prefix_lead_space: lead,
        prefix_full_length: full_length,
        prefix_length: length,
        max_width: a.max_width,
        goal_width: a.goal_width,
    };

    // `-` is stdin for GNU too, and with no operands the stage input is read (GNU's
    // `if (optind == argc) fmt (stdin, "-")`). One formatter per operand: the per-file
    // state (`tabs`, `other_indent`, the columns) restarts at every `fmt(FILE *)` call.
    for op in io.open_operands(ctx, &a.operands) {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let op = match op {
            Ok(o) => o,
            Err(e) => {
                // GNU: `error (0, errno, _("cannot open %s for reading"), quoteaf (file))`
                // (fmt.c:437-439). `quoteaf` is shell-escape-always, so the name is wrapped
                // in ASCII `'…'`; the message continues to the next operand (`ok = false`).
                let message = format!(
                    "cannot open {} for reading: {}",
                    quote_name(e.path().as_os_str(), QuoteStyle::ShellEscapeAlways),
                    error_text(e.io())
                );
                io.err_record(ErrRecord::new(crate::Fmt::META.name, message));
                continue;
            }
        };
        let mut input = op.input;
        // The formatter owns the sink for the whole operand; scoping it here lets `io` be
        // used again (for a diagnostic) once the borrow ends.
        let outcome = {
            let mut sink = PortSink {
                out: io.out(),
                cancel: ctx,
            };
            let src = ByteSource::new(input.chunks());
            let mut formatter = Formatter::new(base_opts.clone(), src, &mut sink);
            formatter.format()
        };
        match outcome {
            FormatOutcome::Done => {}
            // the reader of our output went away, or the run was cancelled: stop everything
            FormatOutcome::Stopped => {
                if ctx.cancelled() {
                    return Ok(Status::cancelled());
                }
                return Ok(io.status());
            }
            FormatOutcome::ReadError => {
                // GNU: `error (0, 0, _("read error"), quotef (file))` (fmt.c:500-502) — the
                // format string is `read error` (no `%s`), so the name is not shown:
                // `fmt: read error`, and on to the next operand.
                io.err_record(ErrRecord::new(crate::Fmt::META.name, "read error"));
            }
        }
        // Flushing per operand keeps a pipe's reader from waiting on us (the same reason
        // `cat` flushes per chunk).
        if io.out().flush() == Flow::Stop {
            return Ok(Status::OK);
        }
    }

    // `fmt` never dies on input: 04 §7. The status is 1 iff an operand failed to open or
    // read (GNU's `ok` flag and `EXIT_FAILURE`).
    Ok(io.status())
}
