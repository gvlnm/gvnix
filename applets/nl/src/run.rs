use crate::upstream::{NlError, NlSink, NlState, Settings};
use gvnix_applet_api::prelude::*;
// not in the prelude: the writer the sinks write through, and the operand type
use gvnix_applet_api::{Operand, Output};

/// How much `TextSink` collects before handing it to the port.
const BATCH: usize = 1 << 16;

/// One output line collected whole, then emitted as a text row. `Output::line` is the row
/// path for a stage that reads rows, and writes `{line}` + `\n` for one that reads text
/// (04 §9) — the same bytes either way.
struct RowSink<'a> {
    out: &'a mut Output,
    buf: Vec<u8>,
}

impl NlSink for RowSink<'_> {
    fn take(&mut self, bytes: &[u8]) -> bool {
        self.buf.extend_from_slice(bytes);
        true
    }

    fn finish_line(&mut self) -> bool {
        let open = self.out.line(&self.buf) != Flow::Stop;
        self.buf.clear();
        open
    }
}

/// The same bytes as `RowSink` produces, written out in bulk: one port write per batch
/// instead of one per line, and a huge fill (08 §2 — `nl -w 2147483647` prints 2 GiB for
/// a single line) streams through the batch instead of being held. 04 §9.1 allows it
/// because the bytes are identical; G4 and G7 run every case on both paths
/// (`--force-rows`), which is what keeps the two equal.
struct TextSink<'a> {
    out: &'a mut Output,
    batch: Vec<u8>,
    /// `Output::is_terminal()` for this port, read once in `run` next to `renders_text()`
    /// (api-0.78, 04 §9.1). Carried here so the batch keeps the rule that decides its size.
    line_buffered: bool,
}

impl NlSink for TextSink<'_> {
    /// Part of a line: only a full batch is handed over, on a terminal as anywhere else —
    /// a line that has not ended is not something stdio would have shown yet.
    fn take(&mut self, bytes: &[u8]) -> bool {
        self.batch.extend_from_slice(bytes);
        self.batch.len() < BATCH || self.drain()
    }

    fn finish_line(&mut self) -> bool {
        self.batch.push(b'\n');
        // A terminal ends the batch here, not at 64 KiB: stdio line-buffers a terminal, so
        // the reference shows every line as it makes it, while a batch held to the next
        // fill shows nothing while the input waits (`nl` on an open pipe). Off a terminal
        // nothing changes — this is the path G10 measures.
        self.batch.len() < BATCH && !self.line_buffered || self.drain()
    }

    fn finish(&mut self) -> bool {
        self.batch.is_empty() || self.drain()
    }
}

impl TextSink<'_> {
    fn drain(&mut self) -> bool {
        let stopped = self.out.bytes(&self.batch) == Flow::Stop;
        self.batch.clear();
        !stopped
    }
}

/// What one operand ended with: a read error, a run-stopping failure (line-number overflow
/// or a `-bp` search that ran out of budget), or a reader that closed (`Flow::Stop`).
type Ended = (
    Option<std::io::Error>,
    Option<crate::upstream::NlError>,
    bool,
);

/// `nl`: number the lines of each operand (or stdin) and write them out. Line numbers,
/// the numbering style a section line selected, and the blank-line count carry across
/// operands, as GNU's do; a per-file error is reported and the next operand is read
/// (GNU's behaviour).
pub fn run(
    a: &crate::args::NlArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // `--help`/`--version`: print and finish; nothing about the operands is looked at
    // (glibc prints from inside the option loop and exits). The text is ours — NOTES.md.
    if let Some(d) = a.display {
        let text = match d {
            crate::args::Display::Help => crate::args::help_text(),
            crate::args::Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }

    // Every value `nl.c` refuses inside its loop is answered by `args::parse` now
    // (api-0.81): a fatal one as `UsageError::fatal` — `<prog>: <message>`, exit 1, no
    // `Try` line, nothing read — and a print-and-continue one as a `deferred` chain the
    // core prints in the reference's order. Nothing is carried to `run` any more, so a
    // run that gets here has options the reference accepts.
    let s = &a.settings;
    let mut state = NlState::new(s.starting_line_number);
    // 04 §9.1: rows are only worth building when a stage reads them; when they would be
    // rendered back as their own text, write that text instead. The choice is made once
    // and `count_lines` is instantiated for each sink, so the per-line writes are direct
    // calls, not virtual ones — a million short lines is where that shows up (G10).
    let as_text = io.out().renders_text();
    // …and once, next to it: whether that output is a terminal, which decides when the
    // text batch may be handed over (04 §9.1's rule for `is_terminal()`, api-0.78).
    let line_buffered = io.out().is_terminal();
    for op in io.open_operands(ctx, &a.files) {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let mut op = match op {
            Ok(o) => o,
            Err(e) => {
                // `nl: nope: No such file or directory`, and on to the next operand
                let _ = io.soft_error(e.path(), e.io());
                continue;
            }
        };
        let (read_err, failure, stopped) = {
            let out = io.out();
            if as_text {
                let mut sink = TextSink {
                    out,
                    batch: Vec::new(),
                    line_buffered,
                };
                count_lines(&mut sink, &mut state, s, &mut op, ctx)
            } else {
                let mut sink = RowSink {
                    out,
                    buf: Vec::new(),
                };
                count_lines(&mut sink, &mut state, s, &mut op, ctx)
            }
        };
        if let Some(failure) = failure {
            // Both are `error (EXIT_FAILURE, 0, …)` in `nl.c`: every byte already written
            // has been written, the message names the applet, and the run stops with 1.
            // The line-number one is the reference's own text; the other is what `nl.c`
            // prints when `re_search` fails (NOTES.md, "Styles and POSIX BRE").
            let message = match failure {
                crate::upstream::NlError::LineNumberOverflow => "line number overflow",
                crate::upstream::NlError::RegexSearch => "error in regular expression search",
            };
            io.err_record(ErrRecord::new(crate::Nl::META.name, message));
            return Ok(io.status());
        }
        if let Some(e) = read_err {
            let _ = io.soft_error(Path::new(&op.name), &e);
        }
        if stopped {
            return Ok(Status::OK); // downstream closed (04 §4)
        }
    }
    Ok(io.status())
}

/// The line loop of one operand, written once for both sinks.
fn count_lines<S: NlSink>(
    sink: &mut S,
    state: &mut NlState,
    s: &Settings,
    op: &mut Operand,
    ctx: &mut RunCtx,
) -> Ended {
    let mut read_err: Option<std::io::Error> = None;
    let mut failure: Option<NlError> = None;
    let mut stopped = false;
    let mut chunks = op.input.chunks();
    while let Some(chunk) = chunks.next_chunk() {
        match chunk {
            Err(e) => {
                // "Is a directory" and friends: report it, stop this operand
                read_err = Some(e);
                break;
            }
            Ok(chunk) => {
                if ctx.cancelled() {
                    return (None, None, false);
                }
                match state.feed(s, chunk, sink) {
                    Ok(false) => {
                        stopped = true;
                        break;
                    }
                    Ok(true) => {}
                    Err(e) => {
                        failure = Some(e);
                        break;
                    }
                }
            }
        }
    }
    if !(stopped || failure.is_some() || read_err.is_some()) {
        // the operand's last line, which had no newline: `nl` gives it one
        match state.end_input(s, sink) {
            Ok(false) => stopped = true,
            Ok(true) => {}
            Err(e) => failure = Some(e),
        }
    }
    if !stopped {
        // Hand the last bytes over before anything else touches the ports: what `nl` has
        // already written is written, even when the line number then overflowed, the
        // pattern search then ran out of budget, or the read failed.
        stopped = !sink.finish();
    }
    (read_err, failure, stopped)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A port a test can read back (the shape `seq`'s unit tests use for the same job).
    /// `StageIo::wire` is the only way an applet gets an output whose `is_terminal()`
    /// answers `true` — `eager` and `sigpipe` are what it asks for — so the batch's two
    /// wirings are tested here rather than in the goldens, which cannot hold a terminal
    /// open behind the applet.
    #[derive(Clone, Default)]
    struct Buf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Buf {
        fn bytes(&self) -> Vec<u8> {
            self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
        }
    }

    /// The stage of one test run: its output a terminal, or a pipe.
    fn stage(terminal: bool) -> (gvnix_applet_api::StageIo, Buf) {
        let buf = Buf::default();
        let io = gvnix_applet_api::StageIo::wire(
            "nl",
            vec![("in".into(), gvnix_applet_api::InputSource::Empty)],
            gvnix_applet_api::OutputTarget::Writer {
                w: Box::new(buf.clone()),
                eager: terminal,
                meta: None,
                probe: None,
                sigpipe: terminal,
            },
            gvnix_applet_api::OutputTarget::Null,
        );
        (io, buf)
    }

    /// One numbered line through `TextSink`, in the order `count_lines` calls it: the
    /// line's bytes, then its end. Returns what the batch still holds, and what the port
    /// already has.
    fn one_line(terminal: bool) -> (Vec<u8>, Vec<u8>) {
        let (mut io, buf) = stage(terminal);
        let line_buffered = io.out().is_terminal();
        let mut sink = TextSink {
            out: io.out(),
            batch: Vec::new(),
            line_buffered,
        };
        assert_eq!(
            sink.line_buffered, terminal,
            "is_terminal() follows the wiring",
        );
        assert!(sink.take(b"     1 a"), "the bytes of one line");
        assert!(sink.finish_line(), "and the end of that line");
        let held = sink.batch;
        (held, buf.bytes())
    }

    /// 04 §9.1 (api-0.78) — the paste review's finding, pinned on the batch itself: on a
    /// terminal the batch ends with the line, so the reader sees each line while its own
    /// input is still open. Off a terminal the batch is the same 64 KiB it always was,
    /// which is the path G10 measures.
    #[test]
    fn a_terminal_hands_the_batch_over_after_every_line() {
        let (held, written) = one_line(true);
        assert!(held.is_empty(), "nothing is kept once the line has ended");
        assert_eq!(written, b"     1 a\n", "the port got the line at its end");
    }

    #[test]
    fn off_a_terminal_the_batch_is_still_kept() {
        let (held, _) = one_line(false);
        assert_eq!(
            held, b"     1 a\n",
            "the bytes stay in the batch, as before",
        );
    }

    /// A line longer than the batch still streams it (08 §2, G9's `edge-huge` cases): a
    /// full batch goes over mid-line, and a terminal changes only what an *ended* line
    /// does — bytes in the middle of one wait for the rest of the line, as anywhere.
    #[test]
    fn a_huge_line_still_streams_through_the_batch() {
        let (mut io, _) = stage(true);
        let mut sink = TextSink {
            out: io.out(),
            batch: Vec::new(),
            line_buffered: true,
        };
        let fill: Vec<u8> = "x".repeat(BATCH + 16).as_bytes().to_vec();
        assert!(sink.take(&fill), "a line longer than one batch");
        assert!(
            sink.batch.is_empty(),
            "a full batch is handed over mid-line",
        );
        assert!(sink.take(b"tail"), "the bytes after it are kept");
        assert_eq!(
            sink.batch, b"tail",
            "a line that has not ended is not flushed early",
        );
    }
}
