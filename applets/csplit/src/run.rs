//! The run: GNU `csplit.c`'s algorithm, line for line.
//!
//! The shape is GNU's (`split_file`, `csplit.c:855-877`): every control (pattern) runs its
//! repetitions in order, each repetition cutting off one piece, and whatever is left at the
//! end becomes the last piece. The line buffer, the scan position (`current_line`) and the
//! piece bookkeeping (`files_created`, `bytes_written`) mirror the reference's globals so the
//! edge cases — `{*}` against end of input, `-z` elision, `--suppress-matched`, negative
//! offsets, the repetition warnings — land where the reference lands them.
//!
//! One row is emitted exactly where the reference prints one byte count (a piece that is not
//! elided and not silenced under `-s`); the text form of that row is the count itself
//! (`text.rs`). A piece the reference would not print a count for never becomes a row.

use crate::args::{self, CsplitArgs};
use crate::schema::CSPLIT;
use gvnix_applet_api::gnu::posix_regex::{Dialect, PosixOptions, PosixRegex};
use gvnix_applet_api::locale::{Codeset, CodesetScope};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{LineIter, WriteHandle};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io;
use std::path::Path;

// -----------------------------------------------------------------------------
// controls (GNU's `struct control`, csplit.c:49-58)
// -----------------------------------------------------------------------------

/// One parsed PATTERN. `arg` is the argument as given, for the reference's diagnostics
/// (`global_argv[p->argnum]`).
struct Control {
    arg: OsString,
    /// `/RE/` or `%RE%` (as opposed to a line-count pattern).
    regexpr: bool,
    /// `%RE%`: find the match but write no piece for it (`p->ignore`).
    ignore: bool,
    /// Line-count pattern: the line this repetition ends on (`lines_required`).
    lines: u64,
    /// The signed offset after a regexp's closing delimiter (`p->offset`).
    offset: i64,
    /// `{N}`: this pattern runs N+1 times (`p->repeat`).
    repeat: u64,
    /// `{*}`: repeat until the match fails (`repeat_forever`).
    forever: bool,
    /// The compiled BRE (regexp patterns only).
    re: Option<PosixRegex>,
}

// -----------------------------------------------------------------------------
// the line buffer (GNU's `buffer`, `first_available`, `current_line`)
// -----------------------------------------------------------------------------

/// One buffered line: its bytes exactly as read (the terminator included, as `line->str`
/// holds them) and its 1-based line number.
struct Line {
    num: u64,
    raw: Vec<u8>,
}

impl Line {
    /// The bytes a regexp is searched in: the line without its trailing newline, which
    /// `process_regexp` strips "to make '$' in regexps work" (`csplit.c:770-773`).
    fn haystack(&self) -> &[u8] {
        if self.raw.last() == Some(&b'\n') {
            &self.raw[..self.raw.len() - 1]
        } else {
            &self.raw
        }
    }
}

/// GNU's line source: lines are read on demand and kept in a FIFO until a control removes
/// them. `current` is `current_line` — the last line the regexps have examined — and is
/// advanced by the scans, never by the line-count patterns (which is GNU's behaviour, quirks
/// and all). The FIFO holds consecutive line numbers from `buf[0].num`, so `find_line(n)` is
/// `buf[n - buf[0].num]` once `n` has been loaded.
struct Splitter<'a> {
    it: LineIter<'a>,
    buf: VecDeque<Line>,
    /// The number of the next line to be read from the input (`last_line_number + 1`).
    read: u64,
    /// `current_line`: the last line the regexps examined.
    current: i64,
    /// `have_read_eof`.
    eof: bool,
}

impl<'a> Splitter<'a> {
    fn new(it: LineIter<'a>) -> Splitter<'a> {
        Splitter {
            it,
            buf: VecDeque::new(),
            read: 1,
            current: 0,
            eof: false,
        }
    }

    /// Read input lines until line `n` is buffered or the input ends (`load_buffer` + the
    /// loading half of `find_line`). A read error is returned for the caller to report.
    fn fill_to(&mut self, n: u64) -> io::Result<()> {
        while !self.eof && self.buf.back().is_none_or(|l| l.num < n) {
            match self.it.next_line() {
                None => self.eof = true,
                Some(Err(e)) => return Err(e),
                Some(Ok(line)) => {
                    // Copy the line into our own buffer first: that releases the borrow the
                    // lending iterator holds over the stage input, which `terminated()` needs
                    // back (the same trick `cut` uses, cut.rs:512-522).
                    let mut raw = line.to_vec();
                    if self.it.terminated() {
                        raw.push(b'\n');
                    }
                    self.buf.push_back(Line {
                        num: self.read,
                        raw,
                    });
                    self.read += 1;
                }
            }
        }
        Ok(())
    }

    /// `find_line(n)`: the buffered line numbered `n`, or `None` past the end of the input.
    fn find_line(&mut self, n: u64) -> io::Result<Option<&Line>> {
        self.fill_to(n)?;
        let Some(front) = self.buf.front() else {
            return Ok(None);
        };
        let first = front.num;
        if n < first || n > self.buf.back().map_or(0, |l| l.num) {
            return Ok(None);
        }
        Ok(Some(&self.buf[(n - first) as usize]))
    }

    /// `remove_line()` (`csplit.c:514-545`): the oldest buffered line, or `None` at end of
    /// input. The reference reloads the buffer when it runs dry (`if (head == nullptr &&
    /// !load_buffer ()) return nullptr`), so a line-count pattern can keep removing past the
    /// first chunk; and it pulls `current_line` up to the line it is removing.
    fn remove_line(&mut self) -> Option<Line> {
        while self.buf.is_empty() && !self.eof {
            let target = self.read;
            if self.fill_to(target).is_err() {
                // A read error mid-removal ends the input here; the scan reports it.
                self.eof = true;
            }
        }
        if let Some(front) = self.buf.front() {
            let n = front.num as i64;
            if self.current < n {
                self.current = n;
            }
        }
        self.buf.pop_front()
    }

    /// `no_more_lines()`: is there a line after `n`? (`csplit.c:600-604`).
    fn no_more_lines(&mut self, after: i64) -> io::Result<bool> {
        if after < 0 {
            return Ok(true);
        }
        Ok(self.find_line((after + 1) as u64)?.is_none())
    }

    /// `get_first_line_in_buffer()` (`csplit.c:497-505`): the number of the oldest buffered
    /// line, loading more if need be. `None` means the input is gone — the reference's
    /// `input disappeared`.
    fn first_line(&mut self) -> io::Result<Option<u64>> {
        if self.buf.is_empty() {
            self.fill_to(1)?;
            if self.buf.is_empty() {
                return Ok(None);
            }
        }
        Ok(self.buf.front().map(|l| l.num))
    }
}

// -----------------------------------------------------------------------------
// the run
// -----------------------------------------------------------------------------

/// The outcome of one repetition: keep splitting (`Go`), or the run is over (`Stop`) — an
/// error was reported and cleaned up, or a `{*}` reached end of input and exited.
#[derive(PartialEq)]
enum Outcome {
    Go,
    Stop,
}

/// glibc sizes stdout's stdio buffer from `st_blksize`: 4096 for a pipe, a file and
/// `/dev/full` (measured, GNU 9.4); a terminal is line-buffered. Counts go into that buffer
/// and reach the reader when it overflows and at the end of the run, not per count (G12
/// round 3).
const GNU_STDIO_BUF: usize = 4096;

/// An open output piece: its name, its handle and the bytes written so far. The writes go
/// through a buffer (as GNU's stdio does on a piece): a per-line `write(2)` is what makes an
/// ordinary split ~5x GNU (job 356); the buffer flushes at piece close, and a write error
/// surfaces exactly where the unbuffered write would have surfaced — at the flush of the
/// buffer that held it.
struct Piece {
    name: OsString,
    h: std::io::BufWriter<WriteHandle>,
    bytes: u64,
}

/// The mutable state of one run: the line source, the pieces created, and the piece being
/// written. The controls are not held here (the split loop borrows them) so that a method can
/// take `&mut self` while reading a control.
struct Split<'a> {
    a: &'a CsplitArgs,
    sp: Splitter<'a>,
    /// `files_created`: the pieces created and kept so far (the next name's index).
    files_created: u64,
    /// The piece being written, if one is open (`output_stream`).
    cur: Option<Piece>,
    /// Bytes of count text held in the emulated stdio buffer (GNU: stdout's 4096-byte
    /// buffer sized from `st_blksize`), flushed when the next count does not fit it and at
    /// the end of the run (G12 round 3).
    pending: usize,
    /// glibc's stream error flag: a count write or flush failed for a reason other than a
    /// gone reader. No further count goes to the stream and every piece is kept (G12
    /// round 3).
    counts_failed: bool,
    /// The error a classified count failure took off the output, reported at the end of
    /// the run: 141 for EPIPE on the process's stdout, or `write error: …` with status 1.
    count_err: Option<io::Error>,
}

impl<'a> Split<'a> {
    /// `make_filename(num)` (`csplit.c:887-897`): the prefix, then the `-b` format or the
    /// default `%0*d`.
    fn make_filename(&self, num: u64) -> OsString {
        let mut name = self.a.prefix.as_encoded_bytes().to_vec();
        match &self.a.suffix {
            Some(f) => name.extend_from_slice(&f.render(num)),
            None => name.extend_from_slice(&args::render_default(num, self.a.digits)),
        }
        crate::platform::os_from_bytes(&name)
    }

    /// Report a fatal error in the reference's words, clean up (close the current piece,
    /// printing its count, then delete what was created unless `-k`), and stop. This is
    /// `error (...)` followed by `cleanup_fatal ()`.
    fn die(&mut self, io: &mut StageIo, ctx: &RunCtx, msg: String) -> Outcome {
        io.err_record(ErrRecord::new(crate::Csplit::META.name, msg));
        self.cleanup(io, ctx);
        Outcome::Stop
    }

    /// A fatal error the reference prints with a bare `error (...)` and **no** `cleanup()`
    /// (`input disappeared`, `csplit.c:504`): the open piece is closed without printing its
    /// count, and nothing already created is deleted.
    fn die_bare(&mut self, io: &mut StageIo, msg: String) -> Outcome {
        io.err_record(ErrRecord::new(crate::Csplit::META.name, msg));
        drop(self.cur.take());
        Outcome::Stop
    }

    /// `cleanup()` (`csplit.c:205-215`): close the current piece (which prints its count),
    /// then delete every created piece unless `-k`.
    fn cleanup(&mut self, io: &mut StageIo, ctx: &RunCtx) {
        // The count of the piece being written is printed first, then the files go. A failure
        // inside the close is reported but cannot restart the cleanup.
        let _ = self.close_piece(io, ctx);
        self.delete_all_files(ctx);
    }

    /// A cancelled run (Ctrl-C, SIGTERM, SIGHUP — `ctx.cancelled()`): GNU's
    /// `interrupt_handler` deletes every piece created unless `-k` and prints no further
    /// count (measured: 130/143/129, no files; `-k` keeps them). The open piece is dropped
    /// without its count; the status is the cancellation's, as the core reports it.
    fn cancelled_stop(&mut self, ctx: &RunCtx) -> Outcome {
        drop(self.cur.take());
        self.delete_all_files(ctx);
        Outcome::Stop
    }

    /// `delete_all_files()` (`csplit.c:937-953`): unlink pieces `files_created-1 .. 0`,
    /// ignoring names that are already gone. `-k` (`remove_files == false`) keeps them.
    fn delete_all_files(&mut self, ctx: &RunCtx) {
        if self.a.keep_files {
            return;
        }
        let mut i = self.files_created;
        while i > 0 {
            i -= 1;
            let name = self.make_filename(i);
            let _ = ctx.fs().remove_file(Path::new(&name));
        }
        self.files_created = 0;
    }

    /// `create_output_file()` (`csplit.c:900-933`): open the next piece. On failure the
    /// reference reports `<name>: <errno>` and cleans up.
    fn create_piece(&mut self, io: &mut StageIo, ctx: &RunCtx) -> Outcome {
        let nfiles = self.files_created;
        if nfiles == i32::MAX as u64 {
            // `EOVERFLOW` (`csplit.c:906-910`): far beyond any real run.
            return self.die(
                io,
                ctx,
                format!(
                    "{}: Value too large for defined data type",
                    quote_name(
                        self.make_filename(nfiles).as_os_str(),
                        QuoteStyle::ShellEscape
                    )
                ),
            );
        }
        let name = self.make_filename(nfiles);
        match ctx.fs().open_write(Path::new(&name), WriteOpts::truncate()) {
            Ok(h) => {
                self.cur = Some(Piece {
                    name,
                    h: std::io::BufWriter::with_capacity(8192, h),
                    bytes: 0,
                });
                self.files_created = nfiles + 1;
                Outcome::Go
            }
            Err(e) => {
                // `error (0, errno, "%s", quotef (name))` — `quotef` quotes only when needed.
                self.die(
                    io,
                    ctx,
                    format!(
                        "{}: {}",
                        quote_name(name.as_os_str(), QuoteStyle::ShellEscape),
                        error_text(&e)
                    ),
                )
            }
        }
    }

    /// `save_line_to_file()` (`csplit.c:995-1008`): append one line to the current piece.
    fn save_line(&mut self, io: &mut StageIo, ctx: &RunCtx, line: &Line) -> Outcome {
        // GNU only saves to an open piece (every call site is guarded by `!ignore`); a stray
        // call has nowhere to go.
        if self.cur.is_none() {
            return Outcome::Go;
        }
        let result = match self.cur.as_mut() {
            None => return Outcome::Go,
            Some(cur) => match cur.h.write_all(&line.raw) {
                Ok(()) => {
                    cur.bytes += line.raw.len() as u64;
                    Ok(())
                }
                Err(e) => Err((cur.name.clone(), e)),
            },
        };
        match result {
            Ok(()) => Outcome::Go,
            Err((name, _)) => self.die(
                io,
                ctx,
                format!(
                    "write error for {}",
                    quote_name(name.as_os_str(), QuoteStyle::ShellEscapeAlways)
                ),
            ),
        }
    }

    /// `close_output_file()` (`csplit.c:956-993`): close the current piece. An elided empty
    /// piece (`-z`) is unlinked and counted down, with no count printed; otherwise the piece's
    /// size becomes a row — the line the reference prints — unless `-s`.
    fn close_piece(&mut self, io: &mut StageIo, ctx: &RunCtx) -> Result<Outcome, ()> {
        let Some(cur) = self.cur.take() else {
            return Ok(Outcome::Go);
        };
        // `into_inner` flushes the buffered tail (as GNU's stdio flush does in `fclose`);
        // a failed flush is reported at the close, with the piece's errno wording.
        let res = match cur.h.into_inner() {
            Ok(h) => h.close(),
            Err(e) => Err(e.into_error()),
        };
        if let Err(e) = res {
            self.report_close(io, &cur.name, &e);
            return Err(());
        }
        if cur.bytes == 0 && self.a.elide {
            // Unlink in the "critical section"; a name already gone is fine.
            let _ = ctx.fs().remove_file(Path::new(&cur.name));
            self.files_created = self.files_created.saturating_sub(1);
            return Ok(Outcome::Go);
        }
        if !self.a.suppress_count && self.emit_count(io, ctx, &cur.name, cur.bytes).is_err() {
            return Err(());
        }
        Ok(Outcome::Go)
    }

    /// Prints one count into the emulated stdio buffer (G12 round 3). glibc writes counts
    /// into stdout's 4096-byte buffer (sized from `st_blksize`; a terminal is
    /// line-buffered): a count reaches the reader when the buffer overflows and at the end
    /// of the run, not per count. `Err(())` ends the run at this count only when the
    /// reader is gone (G12 round 4: any other write failure — ENOSPC, mid-run or not —
    /// marks the stream failed and goes on; the run ends 1 at its end, as GNU's stream
    /// error flag does); `Ok` goes on.
    fn emit_count(
        &mut self,
        io: &mut StageIo,
        ctx: &RunCtx,
        name: &OsString,
        bytes: u64,
    ) -> Result<Outcome, ()> {
        if self.counts_failed {
            // glibc's stream error flag: nothing more is written to a failed stream.
            return Ok(Outcome::Go);
        }
        // The rendered text of this count (`csplit.c:985`): its digits and the newline.
        let digits = match bytes.checked_ilog10() {
            Some(d) => d as usize + 1,
            None => 1,
        };
        let text_len = digits + 1;
        let tty = io.out().is_terminal();
        // A count that does not fit the buffer flushes what is pending first, as the
        // overflowing write does in glibc.
        let overflow = !tty && self.pending + text_len > GNU_STDIO_BUF;
        if overflow && io.out().flush() == Flow::Stop {
            if self.count_write_failed(io, ctx) {
                return Err(());
            }
            return Ok(Outcome::Go);
        }
        if overflow {
            self.pending = 0;
        }
        let stopped = io
            .out()
            .row()
            .set(CSPLIT::FILE, Value::from(name.as_os_str()))
            .set(CSPLIT::BYTES, bytes)
            .emit()
            == Flow::Stop;
        // On a terminal every count is flushed (`is_terminal`: eager on the process's
        // stdout), so its failure surfaces here.
        if !stopped && tty && io.out().flush() == Flow::Stop {
            if self.count_write_failed(io, ctx) {
                return Err(());
            }
            return Ok(Outcome::Go);
        }
        self.pending += text_len;
        Ok(Outcome::Go)
    }

    /// Tells a failed count write or flush apart (G12 round 3). Returns `true` — the
    /// reader is gone: EPIPE on the process's stdout with SIGPIPE at its default (the
    /// 141 path), or the downstream gvnix stage closed (02 §8 `Closed`). That is GNU's
    /// `interrupt_handler`: the run ends at this count and the pieces made go unless `-k`.
    /// Returns `false` — any other failure (ENOSPC on `/dev/full`, mid-run or at the end):
    /// glibc's stream error flag. The run goes on, no further count is printed, every
    /// piece is kept, and the end of `run` answers the error with status 1 (`close_stdout`).
    /// (G12 round 4: a mid-run flush must return here, not stop the split — GNU keeps
    /// making every piece after ENOSPC and exits 1 at the end. Note an inherited *ignored*
    /// SIGPIPE disposition is not seen: the Rust runtime sets SIG_IGN at startup before
    /// `main`, so a `trap '' PIPE` parent's EPIPE arrives as the default 141 path above.
    /// GNU keeps the pieces there instead; that is the core's to fix, review round 4 B.)
    fn count_write_failed(&mut self, io: &mut StageIo, ctx: &RunCtx) -> bool {
        // From here on the stream is dead: no count goes to it, and the pending counts go
        // with it.
        self.counts_failed = true;
        self.count_err = io.out().take_error();
        let gone = match &self.count_err {
            // A closed OS pipe on the process's stdout: EPIPE kept, the 141 path.
            Some(e) => e.kind() == io::ErrorKind::BrokenPipe,
            // No error kept: the sink closed without one — the downstream gvnix stage
            // gone (02 §8 `Closed`, never an error, 04 §4), or EPIPE on an output the
            // core wires without the SIGPIPE semantics (`sigpipe: false`). Both are a
            // reader gone.
            None => io.out().is_closed(),
        };
        if gone {
            // `interrupt_handler`: the pieces created go unless `-k`, and no further count
            // is printed. The status is settled at the end of `run`.
            self.delete_all_files(ctx);
        }
        gone
    }

    /// The reference's `fclose` failure (`csplit.c:968-973`): `<name>: <errno>`.
    fn report_close(&self, io: &mut StageIo, name: &OsString, e: &io::Error) {
        io.err_record(ErrRecord::new(
            crate::Csplit::META.name,
            format!(
                "{}: {}",
                quote_name(name.as_os_str(), QuoteStyle::ShellEscape),
                error_text(e)
            ),
        ));
    }

    /// `dump_rest_of_file()` (`csplit.c:657-663`): every remaining line goes to the current
    /// piece.
    fn dump_rest(&mut self, io: &mut StageIo, ctx: &RunCtx) -> Outcome {
        while let Some(line) = self.sp.remove_line() {
            if ctx.cancelled() {
                return self.cancelled_stop(ctx);
            }
            match self.save_line(io, ctx, &line) {
                Outcome::Go => {}
                Outcome::Stop => return Outcome::Stop,
            }
        }
        Outcome::Go
    }

    /// `write_to_file(last_line, ignore, argnum)` (`csplit.c:622-655`): move the buffered
    /// lines up to (not including) `last_line` into the current piece. `first_line >
    /// last_line`, or a line that is not there, is the out-of-range error.
    fn write_to_file(
        &mut self,
        io: &mut StageIo,
        ctx: &RunCtx,
        last_line: i64,
        ignore: bool,
        arg: &OsStr,
    ) -> Outcome {
        let first = match self.sp.first_line() {
            Ok(Some(n)) => n as i64,
            Ok(None) => return self.die_bare(io, "input disappeared".to_string()),
            Err(e) => {
                return self.die(io, ctx, format!("read error: {}", error_text(&e)));
            }
        };
        if first > last_line {
            return self.die(
                io,
                ctx,
                format!(
                    "{}: line number out of range",
                    quote_name(arg, QuoteStyle::Locale)
                ),
            );
        }
        let mut lines = last_line - first;
        while lines > 0 {
            lines -= 1;
            match self.sp.remove_line() {
                None => {
                    return self.die(
                        io,
                        ctx,
                        format!(
                            "{}: line number out of range",
                            quote_name(arg, QuoteStyle::Locale)
                        ),
                    );
                }
                Some(line) => {
                    if !ignore && self.save_line(io, ctx, &line) == Outcome::Stop {
                        return Outcome::Stop;
                    }
                }
            }
        }
        Outcome::Go
    }

    /// The scan half of `process_regexp` (`csplit.c:749-838`): advance `current_line` until a
    /// line matches. `offset >= 0` discards (and, unless ignored, saves) each non-matching
    /// line as it goes; `offset < 0` buffers them. End of input under `{*}` exits cleanly;
    /// otherwise it is `match not found`.
    fn scan_to_match(
        &mut self,
        io: &mut StageIo,
        ctx: &RunCtx,
        ctrl: &Control,
        repetition: u64,
    ) -> Outcome {
        let re = match &ctrl.re {
            Some(re) => re,
            None => return Outcome::Go,
        };
        let ignore = ctrl.ignore;
        loop {
            if ctx.cancelled() {
                return self.cancelled_stop(ctx);
            }
            let next = self.sp.current + 1;
            self.sp.current = next;
            let matched = match self.sp.find_line(next as u64) {
                Ok(Some(line)) => re.is_match(line.haystack()),
                Ok(None) => {
                    // End of input.
                    if ctrl.forever {
                        if !ignore {
                            let _ = self.dump_rest(io, ctx);
                            // A failed `fclose` at the EOF of a `{*}` run is `cleanup_fatal`
                            // (`csplit.c:968-973`): every piece made goes unless `-k`
                            // (measured GNU 9.4, job 359: the pieces stayed before).
                            if self.close_piece(io, ctx).is_err() {
                                self.delete_all_files(ctx);
                            }
                        }
                        return Outcome::Stop;
                    }
                    return self.regexp_error(io, ctx, ctrl, repetition, ignore);
                }
                Err(e) => {
                    return self.die(io, ctx, format!("read error: {}", error_text(&e)));
                }
            };
            if matched {
                break;
            }
            if ctrl.offset >= 0 {
                // Discard the line just examined (the head, which may be an earlier line).
                if let Some(line) = self.sp.remove_line()
                    && !ignore
                    && self.save_line(io, ctx, &line) == Outcome::Stop
                {
                    return Outcome::Stop;
                }
            }
        }
        Outcome::Go
    }

    /// `regexp_error()` (`csplit.c:723-747`): `<arg>: match not found[ on repetition N]`,
    /// then (unless ignored) the rest of the file closes the current piece, then clean up.
    fn regexp_error(
        &mut self,
        io: &mut StageIo,
        ctx: &RunCtx,
        ctrl: &Control,
        repetition: u64,
        ignore: bool,
    ) -> Outcome {
        let mut msg = format!(
            "{}: match not found",
            quote_name(&ctrl.arg, QuoteStyle::Locale)
        );
        if repetition != 0 {
            msg.push_str(&format!(" on repetition {repetition}"));
        }
        io.err_record(ErrRecord::new(crate::Csplit::META.name, msg));
        if !ignore {
            let _ = self.dump_rest(io, ctx);
            let _ = self.close_piece(io, ctx);
        }
        self.delete_all_files(ctx);
        Outcome::Stop
    }

    /// `process_regexp()` (`csplit.c:749-853`): one repetition of a regexp pattern.
    fn process_regexp(
        &mut self,
        io: &mut StageIo,
        ctx: &RunCtx,
        ctrl: &Control,
        repetition: u64,
    ) -> Outcome {
        let ignore = ctrl.ignore;
        if !ignore {
            match self.create_piece(io, ctx) {
                Outcome::Go => {}
                Outcome::Stop => return Outcome::Stop,
            }
        }
        if self.scan_to_match(io, ctx, ctrl, repetition) == Outcome::Stop {
            return Outcome::Stop;
        }
        // `break_line = current_line + offset` (`csplit.c:840`). The sum can only overflow
        // at the extremes of the offset (`±(2^63-1)`, `2^63`); the reference's wrapped
        // answer there is the out-of-range error below (G12 round 1).
        let Some(break_line) = self.sp.current.checked_add(ctrl.offset) else {
            return self.offset_out_of_range(io, ctx, ctrl);
        };
        if self.write_to_file(io, ctx, break_line, ignore, &ctrl.arg) == Outcome::Stop {
            return Outcome::Stop;
        }
        if !ignore && self.close_piece(io, ctx).is_err() {
            // `cleanup_fatal` (`csplit.c:968-973`): the pieces made go unless `-k`.
            self.delete_all_files(ctx);
            return Outcome::Stop;
        }
        if ctrl.offset > 0 {
            self.sp.current = break_line;
        }
        if self.a.suppress_matched {
            self.sp.remove_line();
        }
        Outcome::Go
    }

    /// The out-of-range error a huge regexp offset's wrapped `break_line` produces, in the
    /// reference's measured order (GNU 9.4, G12 round 1): the error first, then the piece's
    /// count, then the cleanup. Nothing of the rest of the input is written: a positive
    /// offset's scan already saved the lines before the match (so the count is their bytes,
    /// `8` on `seq 10` for `/5/+9223372036854775807`), while a negative one buffered them
    /// and the piece stays empty (its count prints `0`); an ignored `%RE%` opens no piece at
    /// all and prints nothing.
    fn offset_out_of_range(&mut self, io: &mut StageIo, ctx: &RunCtx, ctrl: &Control) -> Outcome {
        io.err_record(ErrRecord::new(
            crate::Csplit::META.name,
            format!(
                "{}: line number out of range",
                quote_name(&ctrl.arg, QuoteStyle::Locale)
            ),
        ));
        if !ctrl.ignore {
            let _ = self.close_piece(io, ctx);
        }
        self.delete_all_files(ctx);
        Outcome::Stop
    }

    /// `handle_line_error()` (`csplit.c:669-686`): the line-count out-of-range error, with
    /// `on repetition N` when the repetition is nonzero.
    fn line_error(
        &mut self,
        io: &mut StageIo,
        ctx: &RunCtx,
        ctrl: &Control,
        repetition: u64,
    ) -> Outcome {
        let mut msg = format!(
            "{}: line number out of range",
            quote_name(OsStr::new(&ctrl.lines.to_string()), QuoteStyle::Locale)
        );
        if repetition != 0 {
            msg.push_str(&format!(" on repetition {repetition}"));
        }
        self.die(io, ctx, msg)
    }

    /// `process_line_count()` (`csplit.c:689-721`): one repetition of a line-count pattern.
    fn process_line_count(
        &mut self,
        io: &mut StageIo,
        ctx: &RunCtx,
        ctrl: &Control,
        repetition: u64,
    ) -> Outcome {
        let last_line_to_save = match (ctrl.lines as i64).checked_mul(repetition as i64 + 1) {
            Some(n) => n,
            None => i64::MAX,
        };
        match self.create_piece(io, ctx) {
            Outcome::Go => {}
            Outcome::Stop => return Outcome::Stop,
        }
        if self.a.suppress_matched && self.sp.no_more_lines(self.sp.current).unwrap_or(false) {
            return self.line_error(io, ctx, ctrl, repetition);
        }
        let first = match self.sp.first_line() {
            Ok(Some(n)) => n as i64,
            Ok(None) => return self.die_bare(io, "input disappeared".to_string()),
            Err(e) => return self.die(io, ctx, format!("read error: {}", error_text(&e))),
        };
        let mut linenum = first;
        while linenum < last_line_to_save {
            linenum += 1;
            match self.sp.remove_line() {
                None => return self.line_error(io, ctx, ctrl, repetition),
                Some(line) => {
                    if self.save_line(io, ctx, &line) == Outcome::Stop {
                        return Outcome::Stop;
                    }
                }
            }
        }
        if self.close_piece(io, ctx).is_err() {
            // `cleanup_fatal` (`csplit.c:968-973`): the pieces made go unless `-k`.
            self.delete_all_files(ctx);
            return Outcome::Stop;
        }
        if self.a.suppress_matched {
            self.sp.remove_line();
        }
        if !self.a.suppress_matched && self.sp.no_more_lines(self.sp.current).unwrap_or(false) {
            return self.line_error(io, ctx, ctrl, repetition);
        }
        Outcome::Go
    }
}

// -----------------------------------------------------------------------------
// pattern parsing (GNU's parse_patterns and friends)
// -----------------------------------------------------------------------------

/// `xstrtoumax(s, 10, "")` for a line-count pattern: leading whitespace, an optional `+`,
/// digits, and nothing after. `None` is the reference's `invalid pattern`.
fn parse_count(b: &[u8]) -> Option<u64> {
    let mut i = 0;
    while i < b.len() && is_space(b[i]) {
        i += 1;
    }
    let mut j = i;
    if j < b.len() && b[j] == b'+' {
        j += 1;
    }
    let start = j;
    while j < b.len() && b[j].is_ascii_digit() {
        j += 1;
    }
    if j == start || j != b.len() {
        return None;
    }
    let s = std::str::from_utf8(&b[start..j]).ok()?;
    let val: u64 = s.parse().ok()?;
    if val > i64::MAX as u64 {
        return None;
    }
    Some(val)
}

/// `xstrtoimax(s, 10, "")` for a regexp offset: a signed integer, nothing after.
fn parse_offset(b: &[u8]) -> Option<i64> {
    let mut i = 0;
    while i < b.len() && is_space(b[i]) {
        i += 1;
    }
    let mut j = i;
    let neg = if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
        let neg = b[j] == b'-';
        j += 1;
        neg
    } else {
        false
    };
    let start = j;
    while j < b.len() && b[j].is_ascii_digit() {
        j += 1;
    }
    if j == start || j != b.len() {
        return None;
    }
    let s = std::str::from_utf8(&b[start..j]).ok()?;
    let mag: u64 = s.parse().ok()?;
    // `xstrtoimax` accepts exactly `intmax_t`'s range (`check_for_offset`,
    // `csplit.c:1041-1046`): `2^63` is in only as the negative minimum; anything past it
    // is the reference's `integer expected after delimiter`. The conversions below are
    // range-checked, never bare casts between `u64` and `i64`.
    if mag > i64::MAX as u64 + 1 || (!neg && mag > i64::MAX as u64) {
        return None;
    }
    if neg {
        match i64::try_from(mag) {
            Ok(m) => Some(-m),
            // mag == 2^63 with the sign: exactly the minimum, which is valid.
            Err(_) => Some(i64::MIN),
        }
    } else {
        i64::try_from(mag).ok()
    }
}

/// C `isspace` in the C locale.
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// Build one control from one argument, compiling its regexp if it is one. The diagnostics
/// are the reference's; each returns `Err(msg)` (the message after `csplit: `) to be reported
/// as a fatal error.
fn parse_one(
    arg: &OsString,
    last_val: &mut u64,
    warn: &mut Vec<String>,
) -> Result<Control, String> {
    let bytes = arg.as_encoded_bytes();
    let first = bytes.first().copied();
    if first == Some(b'/') || first == Some(b'%') {
        let ignore = first == Some(b'%');
        let delim = bytes[0];
        // `strrchr(str + 1, delim)`: the LAST delimiter (`csplit.c:1093`).
        let close = match bytes[1..].iter().rposition(|&c| c == delim) {
            Some(p) => p + 1,
            None => {
                return Err(format!(
                    "{}: closing delimiter '{}' missing",
                    String::from_utf8_lossy(bytes),
                    delim as char
                ));
            }
        };
        let pat = &bytes[1..close];
        let utf8 = matches!(Codeset::current(), Codeset::Utf8);
        let options = PosixOptions {
            dialect: Dialect::Basic,
            utf8,
            ..PosixOptions::default()
        };
        let re = PosixRegex::new(pat, &options).map_err(|e| {
            format!(
                "{}: invalid regular expression: {}",
                quote_name(arg, QuoteStyle::Locale),
                e
            )
        })?;
        let mut offset = 0i64;
        if close + 1 < bytes.len() {
            // `closing_delim[1]`: a character follows the closing delimiter, so an offset does.
            offset = match parse_offset(&bytes[close + 1..]) {
                Some(o) => o,
                None => {
                    return Err(format!(
                        "{}: integer expected after delimiter",
                        quote_name(arg, QuoteStyle::Locale)
                    ));
                }
            };
        }
        Ok(Control {
            arg: arg.clone(),
            regexpr: true,
            ignore,
            lines: 0,
            offset,
            repeat: 0,
            forever: false,
            re: Some(re),
        })
    } else {
        // A line-count pattern.
        let val = match parse_count(bytes) {
            Some(v) => v,
            None => {
                return Err(format!(
                    "{}: invalid pattern",
                    quote_name(arg, QuoteStyle::Locale)
                ));
            }
        };
        if val == 0 {
            // `argv[i]` unquoted (`csplit.c:1152-1153`).
            return Err(format!(
                "{}: line number must be greater than zero",
                String::from_utf8_lossy(bytes)
            ));
        }
        if val < *last_val {
            return Err(format!(
                "line number {} is smaller than preceding line number, {}",
                quote_name(arg, QuoteStyle::Locale),
                last_val
            ));
        }
        if val == *last_val {
            warn.push(format!(
                "warning: line number {} is the same as preceding line number",
                quote_name(arg, QuoteStyle::Locale)
            ));
        }
        *last_val = val;
        Ok(Control {
            arg: arg.clone(),
            regexpr: false,
            ignore: false,
            lines: val,
            offset: 0,
            repeat: 0,
            forever: false,
            re: None,
        })
    }
}

/// `parse_repeat_count()` (`csplit.c:1054-1082`): the `{...}` that follows a pattern. On the
/// integer-required error the reference has already truncated the argument in place (the `}`
/// became `'\0'`), so the quoted argument is the argument minus its final `}`.
fn parse_repeat(ctrl: &mut Control, arg: &OsString) -> Result<(), String> {
    let bytes = arg.as_encoded_bytes();
    if bytes.last() != Some(&b'}') {
        return Err(format!(
            "{}: '}}' is required in repeat count",
            quote_name(arg, QuoteStyle::Locale)
        ));
    }
    let body = &bytes[1..bytes.len() - 1]; // between { and }
    if body == b"*" {
        ctrl.forever = true;
        return Ok(());
    }
    match parse_count(body) {
        Some(v) => {
            ctrl.repeat = v;
            Ok(())
        }
        None => {
            // The quoted argument is the truncated one: `{-1}` has become `{-1`. The
            // reference's format is `"%s}: integer required between '{' and '}'"`
            // (`csplit.c:1071-1075`): a literal `}` follows the quoted (truncated) argument,
            // so `{abc}` prints `‘{abc’}: integer required …`.
            let truncated = crate::platform::os_from_bytes(&bytes[..bytes.len() - 1]);
            Err(format!(
                "{}}}: integer required between '{{' and '}}'",
                quote_name(&truncated, QuoteStyle::Locale)
            ))
        }
    }
}

/// `parse_patterns()` (`csplit.c:1131-1182`): every PATTERN, with the repeat counts that
/// follow them. Returns the controls, or the first fatal message; `warn` collects the
/// non-fatal "same as preceding" warnings, in order.
fn parse_patterns(a: &CsplitArgs) -> (Result<Vec<Control>, String>, Vec<String>) {
    let mut controls = Vec::new();
    let mut warn = Vec::new();
    let mut last_val: u64 = 0;
    let args = &a.patterns;
    let mut i = 0;
    while i < args.len() {
        let mut ctrl = match parse_one(&args[i], &mut last_val, &mut warn) {
            Ok(c) => c,
            Err(msg) => return (Err(msg), warn),
        };
        if i + 1 < args.len() && args[i + 1].as_encoded_bytes().first() == Some(&b'{') {
            i += 1;
            if let Err(msg) = parse_repeat(&mut ctrl, &args[i]) {
                return (Err(msg), warn);
            }
        }
        controls.push(ctrl);
        i += 1;
    }
    (Ok(controls), warn)
}

// -----------------------------------------------------------------------------
// run
// -----------------------------------------------------------------------------

pub fn run(
    a: &crate::args::CsplitArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // `--help`/`--version` print and succeed: glibc exits from its option loop, so nothing
    // is opened and no record is made.
    if let Some(d) = &a.display {
        let text = match d {
            crate::args::Display::Help => crate::args::help_text(),
            crate::args::Display::Version => crate::args::version_text(),
        };
        if io.out().bytes(text.as_bytes()) == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }

    // The codeset the regexps compile under (`expr` does the same, engine.rs).
    let _codeset = CodesetScope::for_run(ctx);

    // GNU opens INPUT before it looks at any pattern (`set_input_file`, `csplit.c:1377`):
    // `cannot open %s for reading`, with the always-quoted style (`quoteaf`).
    let files = if a.input == "-" {
        Vec::new()
    } else {
        vec![a.input.clone()]
    };
    let mut op = match io.open_operands(ctx, &files).next() {
        Some(Ok(o)) => o,
        Some(Err(e)) => {
            io.err_record(ErrRecord::new(
                crate::Csplit::META.name,
                format!(
                    "cannot open {q} for reading: {s}",
                    q = quote_name(&a.input, QuoteStyle::ShellEscapeAlways),
                    s = error_text(e.io())
                ),
            ));
            return Ok(io.status());
        }
        None => return Ok(io.status()),
    };

    // The patterns are parsed (and their regexps compiled) after the input is open.
    let (controls, warnings) = parse_patterns(a);
    for w in &warnings {
        let _ = io
            .err()
            .line(format!("{}: {w}", crate::Csplit::META.name).as_bytes());
    }
    let controls = match controls {
        Ok(c) => c,
        Err(msg) => {
            io.err_record(ErrRecord::new(crate::Csplit::META.name, msg));
            return Ok(io.status());
        }
    };

    let mut split = Split {
        a,
        sp: Splitter::new(op.input.lines(b'\n')),
        files_created: 0,
        cur: None,
        pending: 0,
        counts_failed: false,
        count_err: None,
    };

    // `split_file()` (`csplit.c:855-877`).
    let mut stopped = false;
    'controls: for ctrl in &controls {
        let mut j = 0u64;
        loop {
            if !ctrl.forever && j > ctrl.repeat {
                break;
            }
            if ctx.cancelled() {
                split.cancelled_stop(ctx);
                stopped = true;
                break 'controls;
            }
            let outcome = if ctrl.regexpr {
                split.process_regexp(io, ctx, ctrl, j)
            } else {
                split.process_line_count(io, ctx, ctrl, j)
            };
            if matches!(outcome, Outcome::Stop) {
                stopped = true;
                break 'controls;
            }
            j += 1;
        }
    }

    if !stopped {
        if ctx.cancelled() {
            // Cancelled before the last piece: nothing more is written, and the pieces made
            // go unless `-k` (the status is the cancellation's, as now).
            split.cancelled_stop(ctx);
        } else if matches!(split.create_piece(io, ctx), Outcome::Go)
            && matches!(split.dump_rest(io, ctx), Outcome::Go)
        {
            // The last piece's failed `fclose` is `cleanup_fatal` (`csplit.c:968-973`):
            // every piece made goes unless `-k` (measured GNU 9.4, job 359).
            if split.close_piece(io, ctx).is_err() {
                split.delete_all_files(ctx);
            }
        }
    }

    // The end-of-run flush of the emulated stdio buffer: glibc writes what is pending at
    // the end of the run. A gone reader here ends the run as a mid-run one does (141, the
    // pieces go unless `-k` — `seq 10 | csplit - 4 | head -c0` stays 141 with 0 files);
    // any other failure keeps every piece (G12 round 3).
    if !split.counts_failed && io.out().flush() == Flow::Stop {
        split.count_write_failed(io, ctx);
    }

    // A downstream stage that stopped reading is answered as the reference is: a broken pipe
    // is 141 with no message. Any other stop is gnulib's `close_stdout` at exit
    // (`csplit.c:1306`): `error (EXIT_FAILURE, 0, "write error")` followed by the errno's
    // text — measured: `csplit: write error: No space left on device` when stdout is
    // `/dev/full` (G12 round 1) — with status 1 and every piece kept (round 3).
    if let Some(e) = split.count_err.take().or_else(|| io.out().take_error()) {
        if e.kind() == io::ErrorKind::BrokenPipe {
            io.set_failed(141);
        } else {
            io.err_record(ErrRecord::new(
                crate::Csplit::META.name,
                format!("write error: {}", error_text(&e)),
            ));
        }
    }

    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    // The inputs, each one as the golden cases name it.
    /// `seq 1 10`: 21 bytes, the golden suite's line-count input.
    const SEQ10: &[u8] = b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";
    /// Ten lines with an `x` on every odd line after the first two, the golden suite's
    /// regexp input.
    const RX: &[u8] = b"l1\nl2\nx\nl4\nx\nl6\nx\nl8\nx\nl10\n";

    /// A scratch directory, one per test (`cargo test` runs them in parallel), with a
    /// `Drop` guard, so nothing is left in TMPDIR. Every file a run writes goes under the
    /// `-f` prefix inside here; the inputs sit in its `in/` subdirectory.
    struct Scratch(PathBuf);

    impl Scratch {
        /// A file under the scratch directory (its parent is made), as an argument.
        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let p = self.0.join(name);
            if let Some(d) = p.parent() {
                std::fs::create_dir_all(d).expect("mkdir in");
            }
            std::fs::write(&p, bytes).expect("write the input");
            p
        }

        /// A directory under the scratch directory.
        fn dir(&self, name: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::create_dir_all(&p).expect("mkdir");
            p
        }

        /// The `-f` prefix to pass, as an argument: pieces land beside `in/`.
        fn prefix(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        /// The pieces the run left at the top of the scratch directory, by name, as
        /// `(name, bytes)`, sorted. A name the run could not create is not here, which is
        /// what makes a failed run's answer checkable too.
        fn pieces(&self) -> Vec<(String, Vec<u8>)> {
            let mut v = Vec::new();
            for e in std::fs::read_dir(&self.0).expect("read the scratch directory") {
                let e = e.expect("an entry");
                if !e.file_type().expect("a file type").is_file() {
                    continue;
                }
                let name = e.file_name().to_string_lossy().to_string();
                v.push((name, std::fs::read(e.path()).expect("read a piece")));
            }
            v.sort();
            v
        }

        fn want(pieces: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
            pieces
                .iter()
                .map(|(n, b)| (n.to_string(), b.to_vec()))
                .collect()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(tag: &str) -> Scratch {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("gvnix-csplit-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("mkdir");
        Scratch(d)
    }

    /// A path as an argument: every scratch path here is plain ASCII.
    fn arg(p: &Path) -> &str {
        p.to_str().expect("a utf-8 scratch path")
    }

    fn text(b: &[u8]) -> String {
        String::from_utf8_lossy(b).to_string()
    }

    /// `csplit -f <scratch>/xx INPUT PATTERNS…`: the pieces stay inside the scratch.
    fn run_f(d: &Scratch, args: &[&str], stdin: &[u8]) -> gvnix_applet_api::testing::RunOutput {
        let prefix = d.prefix("xx");
        let mut full = vec!["-f", arg(&prefix)];
        full.extend_from_slice(args);
        gvnix_applet_api::testing::run::<crate::Csplit>(&full, stdin)
    }

    /// A run that succeeded: exit 0, no diagnostic, exactly this stdout and these pieces.
    fn ok_run(
        out: &gvnix_applet_api::testing::RunOutput,
        d: &Scratch,
        stdout: &[u8],
        pieces: &[(&str, &[u8])],
    ) {
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(out.stderr, b"", "the reference printed nothing on stderr");
        assert_eq!(out.stdout, stdout, "the piece sizes");
        assert_eq!(d.pieces(), Scratch::want(pieces), "the pieces");
    }

    /// A run the reference ended in failure: exit 1, this stdout, and this one diagnostic.
    fn failed_run(
        out: &gvnix_applet_api::testing::RunOutput,
        d: &Scratch,
        stdout: &[u8],
        msg: &str,
    ) {
        assert_eq!(out.code, 1, "stderr: {}", text(&out.stderr));
        assert_eq!(text(&out.stderr), format!("csplit: {msg}\n"));
        assert_eq!(out.stdout, stdout, "the piece sizes");
        let _ = d;
    }

    // -----------------------------------------------------------------
    // the pure parsing helpers
    // -----------------------------------------------------------------

    #[test]
    fn parse_count_accepts_the_references_shapes() {
        // `xstrtoumax(s, 10, "")`: leading whitespace, an optional `+`, digits, nothing
        // after (`csplit.c:1140` decides a line-count pattern by it).
        assert_eq!(parse_count(b"10"), Some(10));
        assert_eq!(parse_count(b"  +10"), Some(10));
        assert_eq!(parse_count(b"\t7 "), None); // trailing space is not nothing after
        assert_eq!(parse_count(b"0"), Some(0));
        assert_eq!(parse_count(b""), None);
        assert_eq!(parse_count(b"x"), None);
        assert_eq!(parse_count(b"1x"), None);
        assert_eq!(parse_count(b"+"), None);
    }

    #[test]
    fn parse_count_refuses_what_i64_cannot_hold() {
        // `parse_patterns` compares against signed line numbers, so a value past
        // `i64::MAX` is the reference's `invalid pattern` (`csplit.c`'s `intmax_t`).
        assert_eq!(parse_count(b"9223372036854775807"), Some(i64::MAX as u64));
        assert_eq!(parse_count(b"9223372036854775808"), None);
    }

    #[test]
    fn parse_offset_accepts_the_references_shapes() {
        // `xstrtoimax(s, 10, "")` for the text after a closing delimiter.
        assert_eq!(parse_offset(b"+2"), Some(2));
        assert_eq!(parse_offset(b"-1"), Some(-1));
        assert_eq!(parse_offset(b" 0"), Some(0));
        assert_eq!(parse_offset(b"2x"), None);
        assert_eq!(parse_offset(b"-"), None);
        assert_eq!(parse_offset(b""), None);
    }

    /// The reference's `xstrtoimax` accepts exactly the `intmax_t` range: 2^63-1 and -2^63
    /// are in, everything past them is the reference's `integer expected after delimiter`
    /// (`check_for_offset`, csplit.c:1041-1046). Measured against GNU 9.4 (G12 round 1).
    #[test]
    fn parse_offset_stays_within_the_reference_integer_range() {
        assert_eq!(parse_offset(b"+9223372036854775807"), Some(i64::MAX));
        assert_eq!(parse_offset(b"-9223372036854775808"), Some(i64::MIN));
        // Past the top: `integer expected after delimiter`, even though a `u64` holds it.
        assert_eq!(parse_offset(b"9223372036854775808"), None);
        assert_eq!(parse_offset(b"+9223372036854775808"), None);
        assert_eq!(parse_offset(b"+18446744073709551615"), None);
        assert_eq!(parse_offset(b"18446744073709551616"), None);
        // Past the bottom: likewise (a `u64` magnitude negated used to wrap or panic).
        assert_eq!(parse_offset(b"-9223372036854775809"), None);
        assert_eq!(parse_offset(b"-18446744073709551615"), None);
    }

    #[test]
    fn is_space_matches_c_isspace() {
        assert!(is_space(b' ') && is_space(b'\t') && is_space(b'\n') && is_space(0x0b));
        assert!(is_space(0x0c) && is_space(b'\r'));
        assert!(!is_space(0x1c)); // not in the C locale
        assert!(!is_space(b'x'));
    }

    #[test]
    fn haystack_drops_only_a_trailing_newline() {
        // `process_regexp` strips the terminator "to make '$' in regexps work"
        // (`csplit.c:770-773`).
        let line = Line {
            num: 1,
            raw: b"a\n".to_vec(),
        };
        assert_eq!(line.haystack(), b"a");
        let eof_line = Line {
            num: 1,
            raw: b"b".to_vec(),
        };
        assert_eq!(eof_line.haystack(), b"b");
        let blank = Line {
            num: 1,
            raw: b"\n".to_vec(),
        };
        assert_eq!(blank.haystack(), b"");
    }

    // -----------------------------------------------------------------
    // line-count patterns
    // -----------------------------------------------------------------

    /// Pitfall 1: `csplit seq10 4` prints the sizes `6` and `15` and writes lines 1-3 and
    /// 4-10 (golden `csplit-lineno`).
    #[test]
    fn line_count_cuts_at_the_line_and_writes_both_pieces() {
        let d = scratch("lineno");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &[arg(&inp), "4"], b"");
        ok_run(
            &out,
            &d,
            b"6\n15\n",
            &[("xx00", b"1\n2\n3\n"), ("xx01", b"4\n5\n6\n7\n8\n9\n10\n")],
        );
    }

    /// Pitfall 3 without `-k`: the size of the piece written before the error is still
    /// printed (`21`, the whole input), then the pieces are removed (golden
    /// `csplit-out-of-range`).
    #[test]
    fn out_of_range_prints_the_size_then_removes_the_pieces() {
        let d = scratch("oor");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &[arg(&inp), "20"], b"");
        failed_run(&out, &d, b"21\n", "‘20’: line number out of range");
        assert_eq!(d.pieces(), Vec::new(), "cleanup removed the pieces");
    }

    /// Pitfall 3 with `-k`: the pieces stay (golden `csplit-out-of-range-keep`).
    #[test]
    fn out_of_range_with_keep_files_keeps_the_pieces() {
        let d = scratch("oor-keep");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &["-k", arg(&inp), "20"], b"");
        failed_run(&out, &d, b"21\n", "‘20’: line number out of range");
        assert_eq!(
            d.pieces(),
            Scratch::want(&[("xx00", SEQ10)]),
            "-k kept the piece"
        );
    }

    /// The error names the line count that failed, not the file: `‘20’`.
    #[test]
    fn out_of_range_quotes_the_pattern() {
        let d = scratch("oor-quote");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &[arg(&inp), "1", "20"], b"");
        // `1` ends no line (the empty first piece prints `0`); `20` then swallows the
        // remaining nine lines and fails.
        failed_run(&out, &d, b"0\n21\n", "‘20’: line number out of range");
    }

    /// Pitfall 6: a pattern that is neither a number nor a regex (golden
    /// `csplit-bad-pattern`).
    #[test]
    fn bad_pattern_is_fatal_and_writes_nothing() {
        let d = scratch("bad");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &[arg(&inp), "x"], b"");
        failed_run(&out, &d, b"", "‘x’: invalid pattern");
        assert_eq!(d.pieces(), Vec::new());
    }

    /// `0` is refused in the reference's unquoted wording (`csplit.c:1152-1153` passes
    /// `argv[i]`, not `quote(argv[i])`).
    #[test]
    fn zero_is_refused_without_quotes() {
        let d = scratch("zero");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &[arg(&inp), "0"], b"");
        failed_run(&out, &d, b"", "0: line number must be greater than zero");
    }

    /// A count smaller than the preceding one is an error naming both.
    #[test]
    fn smaller_than_preceding_is_fatal() {
        let d = scratch("smaller");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &[arg(&inp), "10", "5"], b"");
        // The patterns are parsed before the input is read, so nothing is written.
        failed_run(
            &out,
            &d,
            b"",
            "line number ‘5’ is smaller than preceding line number, 10",
        );
        assert_eq!(d.pieces(), Vec::new());
    }

    /// An equal count warns and runs (the warning goes to stderr, the run succeeds).
    #[test]
    fn same_as_preceding_warns_and_runs() {
        let d = scratch("same");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &[arg(&inp), "5", "5"], b"");
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(
            text(&out.stderr),
            "csplit: warning: line number ‘5’ is the same as preceding line number\n"
        );
        assert_eq!(out.stdout, b"8\n0\n13\n");
        assert_eq!(
            d.pieces(),
            Scratch::want(&[
                ("xx00", b"1\n2\n3\n4\n"),
                ("xx01", b""),
                ("xx02", b"5\n6\n7\n8\n9\n10\n"),
            ])
        );
    }

    /// The final piece is whatever is left after the last pattern, even without one
    /// (`split_file`, `csplit.c:874-876`).
    #[test]
    fn the_rest_of_the_input_is_the_last_piece() {
        let d = scratch("rest");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &[arg(&inp), "10"], b"");
        // `10` ends at the last line: the piece is lines 1-9 and the remainder is line 10
        // (measured, GNU 9.4: `csplit seq10.txt 10` prints `18` and `3`).
        ok_run(
            &out,
            &d,
            b"18\n3\n",
            &[("xx00", b"1\n2\n3\n4\n5\n6\n7\n8\n9\n"), ("xx01", b"10\n")],
        );
    }

    /// A final line without a terminator is written as it is (`find_line` keeps the bytes;
    /// measured against GNU 9.4).
    #[test]
    fn an_unterminated_last_line_keeps_no_terminator() {
        let d = scratch("noeol");
        let out = run_f(&d, &["-", "2"], b"a\nb");
        ok_run(&out, &d, b"2\n1\n", &[("xx00", b"a\n"), ("xx01", b"b")]);
    }

    /// The input from the stage (`-`). The first line-count pattern cuts *before* its
    /// line, so `1` ends no line: the first piece is empty and the last piece is the whole
    /// input (measured, GNU 9.4).
    #[test]
    fn stdin_is_a_plain_input() {
        let d = scratch("stdin");
        let out = run_f(&d, &["-", "1"], b"only\n");
        ok_run(&out, &d, b"0\n5\n", &[("xx00", b""), ("xx01", b"only\n")]);
    }

    /// An empty input: the reference's bare `input disappeared`, with no cleanup message
    /// (measured: `printf '' | csplit - 4`).
    #[test]
    fn empty_input_disappears() {
        let d = scratch("empty");
        let inp = d.file("in/empty", b"");
        let out = run_f(&d, &[arg(&inp), "4"], b"");
        failed_run(&out, &d, b"", "input disappeared");
        // The piece was already created when the empty input was first read, and the bare
        // `input disappeared` does not clean it up — GNU 9.4 leaves the empty `xx00` too.
        assert_eq!(d.pieces(), Scratch::want(&[("xx00", b"")]));
    }

    #[test]
    fn truly_missing_input_names_the_file() {
        let d = scratch("missing");
        let nope = d.0.join("nope");
        let out = run_f(&d, &[arg(&nope), "4"], b"");
        assert_eq!(out.code, 1, "stderr: {}", text(&out.stderr));
        let err = text(&out.stderr);
        assert!(
            err.starts_with("csplit: cannot open '")
                && err.contains("' for reading: No such file or directory\n"),
            "got {err:?}"
        );
        assert_eq!(d.pieces(), Vec::new());
    }

    /// A directory as the input: GNU prints the empty first piece's count, then the read
    /// error (measured, `xtask gnu-run csplit -- adir 1`).
    #[test]
    fn directory_input_prints_the_count_then_the_read_error() {
        let d = scratch("dir");
        let adir = d.dir("adir");
        let out = run_f(&d, &[arg(&adir), "1"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(out.stdout, b"0\n");
        assert_eq!(text(&out.stderr), "csplit: read error: Is a directory\n");
    }

    // -----------------------------------------------------------------
    // regexp patterns
    // -----------------------------------------------------------------

    /// `/RE/` writes everything up to and including the match, then the rest is the last
    /// piece.
    #[test]
    fn regexp_cuts_at_the_match() {
        let d = scratch("rx");
        let inp = d.file("in/rx", RX);
        let out = run_f(&d, &[arg(&inp), "/x/"], b"");
        // A regexp ends its piece *before* the matched line: the match starts the next
        // piece (golden `csplit-regex-repeat`: `xx00` = `l1`, `l2`).
        ok_run(
            &out,
            &d,
            b"6\n21\n",
            &[
                ("xx00", b"l1\nl2\n"),
                ("xx01", b"x\nl4\nx\nl6\nx\nl8\nx\nl10\n"),
            ],
        );
    }

    /// Pitfall 2: `{*}` repeats until the pattern no longer matches (golden
    /// `csplit-regex-repeat`).
    #[test]
    fn repeat_forever_runs_until_the_match_fails() {
        let d = scratch("forever");
        let inp = d.file("in/rx", RX);
        let out = run_f(&d, &[arg(&inp), "/x/", "{*}"], b"");
        ok_run(
            &out,
            &d,
            b"6\n5\n5\n5\n6\n",
            &[
                ("xx00", b"l1\nl2\n"),
                ("xx01", b"x\nl4\n"),
                ("xx02", b"x\nl6\n"),
                ("xx03", b"x\nl8\n"),
                ("xx04", b"x\nl10\n"),
            ],
        );
    }

    /// `%RE%` skips to the match without writing the skipped part (golden
    /// `csplit-skip`): only the last piece exists.
    #[test]
    fn skip_to_match_writes_nothing_before_it() {
        let d = scratch("skip");
        let inp = d.file("in/rx", RX);
        let out = run_f(&d, &[arg(&inp), "%x%"], b"");
        ok_run(
            &out,
            &d,
            b"21\n",
            &[("xx00", b"x\nl4\nx\nl6\nx\nl8\nx\nl10\n")],
        );
    }

    /// A positive offset runs the piece past the match (golden `csplit-offsets`).
    #[test]
    fn positive_offset_extends_the_piece() {
        let d = scratch("off+");
        let inp = d.file("in/rx", RX);
        let out = run_f(&d, &[arg(&inp), "/x/+2"], b"");
        ok_run(
            &out,
            &d,
            b"11\n16\n",
            &[
                ("xx00", b"l1\nl2\nx\nl4\n"),
                ("xx01", b"x\nl6\nx\nl8\nx\nl10\n"),
            ],
        );
    }

    /// A negative offset stops the piece before the match (golden
    /// `csplit-offsets-negative`); the skipped lines are held in the context buffer.
    #[test]
    fn negative_offset_shortens_the_piece() {
        let d = scratch("off-");
        let inp = d.file("in/rx", RX);
        let out = run_f(&d, &[arg(&inp), "/x/-1"], b"");
        ok_run(
            &out,
            &d,
            b"3\n24\n",
            &[
                ("xx00", b"l1\n"),
                ("xx01", b"l2\nx\nl4\nx\nl6\nx\nl8\nx\nl10\n"),
            ],
        );
    }

    /// G12 round 1: a huge positive offset wraps `current + offset` in the reference. GNU's
    /// measured answer on `seq 10` for `/5/+9223372036854775807` and `/5/+9223372036854775806`:
    /// the out-of-range error, the bytes of the buffered lines before the match printed as
    /// the piece's count (`8` = "1..4"), then the piece is removed and the status is 1.
    #[test]
    fn regexp_offset_at_i64_max_is_out_of_range() {
        for off in ["+9223372036854775807", "+9223372036854775806"] {
            let d = scratch(&format!("maxoff{off}"));
            let inp = d.file("in/seq10", SEQ10);
            let out = run_f(&d, &[arg(&inp), &format!("/5/{off}")], b"");
            failed_run(
                &out,
                &d,
                b"8\n",
                &format!("‘/5/{off}’: line number out of range"),
            );
            assert_eq!(d.pieces(), Vec::new(), "the piece is removed");
        }
    }

    /// The reference's minimum offset is a valid `intmax_t`; its out-of-range error writes
    /// nothing, prints the count of the empty piece (`0`), and removes it.
    #[test]
    fn regexp_offset_at_i64_min_is_out_of_range() {
        let d = scratch("minoff");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &[arg(&inp), "/5/-9223372036854775808"], b"");
        failed_run(
            &out,
            &d,
            b"0\n",
            "‘/5/-9223372036854775808’: line number out of range",
        );
        assert_eq!(d.pieces(), Vec::new(), "the piece is removed");
    }

    /// An ignored (`%RE%`) pattern of either huge offset: no piece, no count, the same
    /// out-of-range error (measured).
    #[test]
    fn regexp_huge_offsets_ignored_have_no_count() {
        for off in ["+9223372036854775807", "-9223372036854775808"] {
            let d = scratch(&format!("ignoff{off}"));
            let inp = d.file("in/seq10", SEQ10);
            let out = run_f(&d, &[arg(&inp), &format!("%5%{off}")], b"");
            failed_run(
                &out,
                &d,
                b"",
                &format!("‘%5%{off}’: line number out of range"),
            );
            assert_eq!(d.pieces(), Vec::new());
        }
    }

    /// An offset past the reference's `intmax_t` is `integer expected after delimiter`,
    /// with nothing written and nothing parsed as a wrapped `u64` (G12 round 1).
    #[test]
    fn regexp_offset_past_the_reference_range_is_rejected() {
        for off in [
            "+9223372036854775808",
            "+18446744073709551615",
            "-9223372036854775809",
        ] {
            let d = scratch(&format!("bigoff{off}"));
            let inp = d.file("in/seq10", SEQ10);
            let out = run_f(&d, &[arg(&inp), &format!("/5/{off}")], b"");
            failed_run(
                &out,
                &d,
                b"",
                &format!("‘/5/{off}’: integer expected after delimiter"),
            );
            assert_eq!(d.pieces(), Vec::new());
        }
    }

    /// A regexp with no match at all is `match not found`, and the pieces go unless `-k`.
    #[test]
    fn match_not_found_cleans_up() {
        let d = scratch("nomatch");
        let inp = d.file("in/rx", RX);
        let out = run_f(&d, &[arg(&inp), "/zzz/"], b"");
        // The open piece takes the rest of the input and prints its count before the
        // pieces are removed (`regexp_error`, `csplit.c:723-747`).
        failed_run(&out, &d, b"27\n", "‘/zzz/’: match not found");
        assert_eq!(d.pieces(), Vec::new());
    }

    /// The repetition that failed is named (`csplit.c:723-747`).
    #[test]
    fn match_not_found_names_the_repetition() {
        let d = scratch("nomatch-rep");
        let inp = d.file("in/once", b"a\nx\nb\n");
        let out = run_f(&d, &[arg(&inp), "/x/", "{1}"], b"");
        // The open piece takes the rest of the input before the pieces are removed.
        failed_run(
            &out,
            &d,
            b"2\n4\n",
            "‘/x/’: match not found on repetition 1",
        );
    }

    /// `--suppress-matched`: the matched line is not written (golden `csplit-suppress`).
    #[test]
    fn suppress_matched_drops_the_matched_line() {
        let d = scratch("suppress");
        let inp = d.file("in/rx", RX);
        let out = run_f(&d, &["--suppress-matched", arg(&inp), "/x/"], b"");
        ok_run(
            &out,
            &d,
            b"6\n19\n",
            &[
                ("xx00", b"l1\nl2\n"),
                ("xx01", b"l4\nx\nl6\nx\nl8\nx\nl10\n"),
            ],
        );
    }

    /// Pitfall 4: `-z` leaves out the empty pieces and numbers the kept ones (golden
    /// `csplit-elide`).
    #[test]
    fn elide_drops_empty_pieces() {
        let d = scratch("elide");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &["-z", arg(&inp), "/1/", "/5/"], b"");
        ok_run(
            &out,
            &d,
            b"8\n13\n",
            &[("xx00", b"1\n2\n3\n4\n"), ("xx01", b"5\n6\n7\n8\n9\n10\n")],
        );
    }

    /// A `{N}` repetition count runs the pattern N+1 times.
    #[test]
    fn repeat_count_runs_the_pattern_n_plus_once() {
        let d = scratch("repeat");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &[arg(&inp), "/[0-9]/", "{2}"], b"");
        // `[0-9]` matches every line of seq10; each repetition ends its piece before the
        // match, so the pieces are empty, `1`, `2`, and the rest (measured, GNU 9.4).
        ok_run(
            &out,
            &d,
            b"0\n2\n2\n17\n",
            &[
                ("xx00", b""),
                ("xx01", b"1\n"),
                ("xx02", b"2\n"),
                ("xx03", b"3\n4\n5\n6\n7\n8\n9\n10\n"),
            ],
        );
    }

    /// Pitfall 5: `-b` overrides `-n` (golden `csplit-suffix`).
    #[test]
    fn suffix_format_overrides_digits() {
        let d = scratch("suffix");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &["-n", "3", "-b", "%03d.txt", arg(&inp), "2"], b"");
        ok_run(
            &out,
            &d,
            b"2\n19\n",
            &[
                ("xx000.txt", b"1\n"),
                ("xx001.txt", b"2\n3\n4\n5\n6\n7\n8\n9\n10\n"),
            ],
        );
    }

    /// `-n` alone sizes the default suffix.
    #[test]
    fn digits_size_the_default_suffix() {
        let d = scratch("digits");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &["-n", "4", arg(&inp), "4"], b"");
        ok_run(
            &out,
            &d,
            b"6\n15\n",
            &[
                ("xx0000", b"1\n2\n3\n"),
                ("xx0001", b"4\n5\n6\n7\n8\n9\n10\n"),
            ],
        );
    }

    /// `-s` prints no sizes at all; the pieces are still written.
    #[test]
    fn quiet_prints_no_sizes() {
        let d = scratch("quiet");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &["-s", arg(&inp), "4"], b"");
        ok_run(
            &out,
            &d,
            b"",
            &[("xx00", b"1\n2\n3\n"), ("xx01", b"4\n5\n6\n7\n8\n9\n10\n")],
        );
    }

    /// `-q` is `-s` under another name.
    #[test]
    fn silent_is_quiet() {
        let d = scratch("silent");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &["-q", arg(&inp), "10"], b"");
        ok_run(
            &out,
            &d,
            b"",
            &[("xx00", b"1\n2\n3\n4\n5\n6\n7\n8\n9\n"), ("xx01", b"10\n")],
        );
    }

    // -----------------------------------------------------------------
    // pattern-parsing errors
    // -----------------------------------------------------------------

    /// `{abc}`: the reference truncates the `}` in place and its format prints it after
    /// the quoted argument (measured, GNU 9.4).
    #[test]
    fn brace_repeat_words_the_integer_error() {
        let d = scratch("brace");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &[arg(&inp), "10", "{abc}"], b"");
        failed_run(
            &out,
            &d,
            b"",
            "‘{abc’}: integer required between '{' and '}'",
        );
    }

    /// A repeat count without its `}` names the argument and the missing brace.
    #[test]
    fn repeat_count_needs_its_brace() {
        let d = scratch("brace2");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &[arg(&inp), "10", "{3"], b"");
        failed_run(&out, &d, b"", "‘{3’: '}' is required in repeat count");
    }

    /// `/RE` without its closing delimiter: the reference prints the argument raw.
    #[test]
    fn missing_closing_delimiter_names_the_argument() {
        let d = scratch("delim");
        let inp = d.file("in/seq10", SEQ10);
        let out = run_f(&d, &[arg(&inp), "/x"], b"");
        failed_run(&out, &d, b"", "/x: closing delimiter '/' missing");
    }

    /// A character after the closing delimiter must be an offset.
    #[test]
    fn text_after_the_delimiter_must_be_an_offset() {
        let d = scratch("off");
        let inp = d.file("in/rx", RX);
        let out = run_f(&d, &[arg(&inp), "/x/z"], b"");
        failed_run(&out, &d, b"", "‘/x/z’: integer expected after delimiter");
    }

    /// A regexp that does not compile: `invalid regular expression`, quoting the argument.
    #[test]
    fn invalid_regexp_is_reported() {
        let d = scratch("badre");
        let inp = d.file("in/rx", RX);
        let out = run_f(&d, &[arg(&inp), "/[z-a]/"], b"");
        assert_eq!(out.code, 1);
        let err = text(&out.stderr);
        assert!(
            err.starts_with("csplit: ‘/[z-a]/’: invalid regular expression:"),
            "got {err:?}"
        );
        assert_eq!(d.pieces(), Vec::new());
    }

    // -----------------------------------------------------------------
    // G12 round 2: a reader that is gone, and a cancelled run
    //
    // GNU's `interrupt_handler` (csplit.c, installed for SIGINT, SIGTERM, SIGHUP, SIGPIPE
    // …) calls `delete_all_files (true)` and re-raises: the pieces csplit created go unless
    // `-k`. Measured against GNU 9.4: `seq 10 | csplit - 4 | head -c0` — 141, 0 files;
    // SIGINT/SIGTERM/SIGHUP mid-run — 130/143/129, 0 files; with `-k` the pieces stay.
    // -----------------------------------------------------------------

    /// A stdout whose reader is gone after `cap` bytes it accepted: every write past that
    /// fails with `BrokenPipe` (EPIPE — the 141 path for the process's own stdout), and a
    /// flush of what is pending fails the same way, as `head -c0` closing the pipe does.
    #[derive(Default)]
    struct GoneAfter {
        cap: usize,
        taken: usize,
    }

    impl std::io::Write for GoneAfter {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            if self.taken >= self.cap {
                return Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe));
            }
            let n = (self.cap - self.taken).min(b.len());
            self.taken += n;
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            // The reader took its last byte: a flush that has anything to push fails, as a
            // pipe whose read end is closed does.
            if self.taken >= self.cap {
                return Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe));
            }
            Ok(())
        }
    }

    /// The stands-in for the process's stdout a failed-count test wires (G12 round 3).
    enum Sink {
        /// A pipe whose reader took `cap` bytes and left (`head -c0` is `cap: 0`);
        /// every write or flush past `cap` is EPIPE.
        Gone(GoneAfter),
        /// A live pipe: the buffer takes every byte written, and the flush that
        /// delivers puts it into `Left` (the reader took its line and left).
        Attached,
        /// The reader is gone: every write or flush is EPIPE.
        Left,
        /// `/dev/full`: every write or flush is ENOSPC, by its errno number.
        Full,
    }

    /// A run on the process's stdout wired as `init` (`sigpipe: true`, the 141 path):
    /// returns the status, the stdout bytes that got through and stderr.
    fn run_sink(d: &Scratch, init: Sink, args: &[&str], stdin: &[u8]) -> (u8, Vec<u8>, Vec<u8>) {
        use gvnix_applet_api::{InputSource, OutputTarget};
        use std::sync::{Arc, Mutex};

        struct GoneWriter(Arc<Mutex<Sink>>, Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for GoneWriter {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
                let r = match &mut *s {
                    Sink::Gone(g) => g.write(b),
                    Sink::Attached => Ok(b.len()),
                    Sink::Left => Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe)),
                    Sink::Full => Err(std::io::Error::from_raw_os_error(28)),
                };
                if let Ok(n) = r {
                    self.1
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .extend_from_slice(&b[..n]);
                }
                r
            }
            fn flush(&mut self) -> std::io::Result<()> {
                let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
                match &mut *s {
                    Sink::Gone(g) => g.flush(),
                    // The flush delivers: the reader took what was there and left.
                    Sink::Attached => {
                        *s = Sink::Left;
                        Ok(())
                    }
                    Sink::Left => Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe)),
                    Sink::Full => Err(std::io::Error::from_raw_os_error(28)),
                }
            }
        }
        struct ErrSink(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for ErrSink {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let pfx = d.prefix("xx");
        let mut full = vec!["-f", arg(&pfx)];
        full.extend_from_slice(args);
        let a = crate::args::a(&full);
        let sink = Arc::new(Mutex::new(init));
        let stdout = Arc::new(Mutex::new(Vec::new()));
        let stderr = Arc::new(Mutex::new(Vec::new()));
        let mut io = StageIo::wire(
            "csplit",
            vec![(
                "in".into(),
                InputSource::Reader(Box::new(std::io::Cursor::new(stdin.to_vec())), None),
            )],
            OutputTarget::Writer {
                w: Box::new(GoneWriter(sink, stdout.clone())),
                eager: false,
                meta: None,
                probe: None,
                sigpipe: true,
            },
            OutputTarget::Writer {
                w: Box::new(ErrSink(stderr.clone())),
                eager: false,
                meta: None,
                probe: None,
                sigpipe: false,
            },
        );
        let mut ctx = RunCtx::new(
            std::env::current_dir().expect("cwd"),
            Default::default(),
            1_767_225_600_000_000_000,
            Default::default(),
        );
        let status = super::run(&a, &mut ctx, &mut io).expect("run");
        let out = stdout.lock().map(|v| v.clone()).unwrap_or_default();
        let err = stderr.lock().map(|v| v.clone()).unwrap_or_default();
        let _ = d;
        (status.as_u8(), out, err)
    }

    /// Item 1 on the process's stdout: the reader of the counts is gone from the start.
    /// The run stops at the count that first overflows the stdio buffer (not at the end
    /// of the input) and removes the pieces — GNU 141, 0 files (measured
    /// `seq 10 | csplit - 4 | head -c0`).
    #[test]
    fn a_gone_reader_removes_the_pieces() {
        let d = scratch("gone");
        let input = b"x\n".repeat(20000);
        let (code, _, _) = run_sink(&d, gone_sink(0), &["-", "/x/", "{*}"], &input);
        assert_eq!(code, 141, "the closed reader is answered as EPIPE");
        assert!(
            d.pieces().is_empty(),
            "the pieces are removed, {} left",
            d.pieces().len()
        );
    }

    /// Item 1 with `-k` (round 3): the reader is gone from the start, as `head -c0`'s
    /// is. The counts fill glibc's 4096-byte stdio buffer before the first flush fails:
    /// on this input (2-byte counts) the run ends at count 2049, and every piece made
    /// before it is kept — GNU's own number for
    /// `yes x | head -n 20000 | csplit -k - /x/ '{*}' | head -c0` (141, 2049 pieces,
    /// measured GNU 9.4). Round 2's `<= 4` asserted the flush-per-count stop, which
    /// GNU's buffering does not do.
    #[test]
    fn a_gone_reader_with_keep_files_stops_early_and_keeps_them() {
        let d = scratch("gone-keep");
        let input = b"x\n".repeat(20000);
        let (code, _, _) = run_sink(&d, gone_sink(0), &["-k", "-", "/x/", "{*}"], &input);
        assert_eq!(code, 141);
        let pieces = d.pieces();
        assert_eq!(
            pieces.len(),
            2049,
            "GNU keeps 2049 pieces on this input: count 2049 is the one that \n\
             overflows the 4096-byte stdio buffer, and it fails there"
        );
    }

    fn gone_sink(cap: usize) -> Sink {
        Sink::Gone(GoneAfter {
            cap,
            ..Default::default()
        })
    }

    /// Round 3: a reader that leaves after the first count — `| head -n 1` — with the
    /// counts under 4096 bytes never flushed mid-run. The pipe buffer takes them all, the
    /// end-of-run flush delivers and succeeds, and every piece is kept (measured GNU
    /// 9.4: `csplit big 100 '{8}' | head -1` — 10 pieces). Round 2 flushed after every
    /// count, so the second count met the closed end and the run stopped there.
    #[test]
    fn a_reader_that_leaves_after_the_first_count_keeps_every_piece() {
        let d = scratch("head-one");
        let (code, _stdout, stderr) = run_sink(&d, Sink::Attached, &["-", "4"], SEQ10);
        assert_eq!(code, 0, "stderr: {}", text(&stderr));
        assert!(stderr.is_empty());
        assert_eq!(
            d.pieces(),
            Scratch::want(&[("xx00", b"1\n2\n3\n"), ("xx01", b"4\n5\n6\n7\n8\n9\n10\n")])
        );
    }

    /// Round 3: a failure that is not a gone reader — `/dev/full`'s ENOSPC — keeps every
    /// piece and ends the run 1 with the core's write-error text, and no count gets
    /// through (measured GNU 9.4: `csplit big 100 '{8}' > /dev/full` — 1, all 10 pieces
    /// kept; `csplit s 4 >/dev/full` — 1, 2 kept). Round 2 stopped the run and removed
    /// the pieces at the first failed flush, as it does for a gone reader.
    #[test]
    fn a_write_error_that_is_not_a_gone_reader_keeps_every_piece() {
        let d = scratch("dev-full");
        let (code, stdout, stderr) = run_sink(&d, Sink::Full, &["-", "4"], SEQ10);
        assert_eq!(code, 1);
        // (the exact stdout text depends on the wired formatter; what matters is that no
        // count was delivered to the failed stream — checked through the pieces below)
        assert_eq!(
            text(&stderr),
            "csplit: write error: No space left on device\n",
            "close_stdout's report at the end of the run"
        );
        assert!(stdout.is_empty(), "no count got through: {}", text(&stdout));
        assert_eq!(
            d.pieces(),
            Scratch::want(&[("xx00", b"1\n2\n3\n"), ("xx01", b"4\n5\n6\n7\n8\n9\n10\n")]),
            "every piece is kept"
        );
    }

    /// Round 4 (G12): a failed mid-run flush that is not a gone reader must not stop the
    /// split. The test above has 10 lines — its counts stay under 4096 bytes, so only the
    /// end-of-run flush fails. Here the counts pass the buffer mid-run: 20,000 counts to
    /// the `/dev/full` sink overflow at count 1366. GNU 9.4 (measured, r4 case #24 and
    /// its `-k` twin #23): `seq 20000 | csplit [-k] - '/0$/' '{*}' > /dev/full` — exit
    /// 1, `write error: No space left on device`, **all 2001** pieces (xx00…xx2000).
    /// Before the fix the run stopped at the failed flush with 1366 pieces.
    #[test]
    fn a_mid_run_write_error_keeps_every_piece() {
        let mut input = Vec::new();
        for i in 1..=20000u32 {
            input.extend_from_slice(i.to_string().as_bytes());
            input.push(b'\n');
        }
        for (name, args) in [
            ("dev-full-big", vec!["-", "/0$/", "{*}"]),
            ("dev-full-big-k", vec!["-k", "-", "/0$/", "{*}"]),
        ] {
            let d = scratch(name);
            let (code, stdout, stderr) = run_sink(&d, Sink::Full, &args, &input);
            assert_eq!(code, 1, "{name}: stderr: {}", text(&stderr));
            assert_eq!(
                text(&stderr),
                "csplit: write error: No space left on device\n",
                "{name}: close_stdout's report at the end of the run"
            );
            assert!(
                stdout.is_empty(),
                "{name}: no count got through: {}",
                text(&stdout)
            );
            assert_eq!(
                d.pieces().len(),
                2001,
                "{name}: GNU keeps every piece, xx00…xx2000 ({} left)",
                d.pieces().len()
            );
        }
    }

    /// Item 1 in a gvnix pipeline (02 §8 `Closed`): the downstream stage took its first
    /// count and left (`run_rows` drops its end there). The counts of the first 2048
    /// pieces fill the 4096-byte stdio buffer and that flush delivers them; the end-of-run
    /// flush then meets the closed port, the run ends there and the pieces go. The status
    /// is the pipeline's, settled by the core. (Round 2's 300-line input never flushed
    /// mid-run once counts are buffered: the close was only ever met at the end.)
    #[test]
    fn a_closed_downstream_removes_the_pieces() {
        let d = scratch("gone-pipe");
        let input = b"x\n".repeat(3000);
        let pfx = d.prefix("xx");
        let got = gvnix_applet_api::testing::run_rows::<crate::Csplit>(
            &["-f", arg(&pfx), "-", "/x/", "{*}"],
            gvnix_applet_api::testing::Feed::Bytes(&input),
            &[],
            Some(1),
        );
        assert_eq!(
            got.run.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&got.run.stderr)
        );
        assert!(
            d.pieces().is_empty(),
            "the pieces are removed, {} left",
            d.pieces().len()
        );
    }

    /// A cancelled run wired by hand: the stage input raises the cancellation flag on its
    /// first read (the way the core's stop signals do), so the run is cancelled while it
    /// cuts its first piece. Returns the pieces left and the stdout bytes.
    fn run_cancelled(
        d: &Scratch,
        args: &[&str],
        stdin: &[u8],
    ) -> (Vec<(String, Vec<u8>)>, Vec<u8>) {
        use gvnix_applet_api::StageIo;
        use std::sync::Arc;
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicBool, Ordering};

        struct CancelOnRead {
            flag: Arc<AtomicBool>,
            rest: std::io::Cursor<Vec<u8>>,
        }
        impl std::io::Read for CancelOnRead {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.flag.store(true, Ordering::Relaxed);
                self.rest.read(buf)
            }
        }

        struct Out(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Out {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let pfx = d.prefix("xx");
        let mut full = vec!["-f", arg(&pfx)];
        full.extend_from_slice(args);
        let a = crate::args::a(&full);
        let flag = Arc::new(AtomicBool::new(false));
        let out = Arc::new(Mutex::new(Vec::new()));
        let input: Box<dyn std::io::Read + Send> = Box::new(CancelOnRead {
            flag: flag.clone(),
            rest: std::io::Cursor::new(stdin.to_vec()),
        });
        let mut io = StageIo::new(input, Box::new(Out(out.clone())), Box::new(Vec::new()));
        let mut ctx = RunCtx::new(
            std::env::current_dir().expect("cwd"),
            Default::default(),
            1_767_225_600_000_000_000,
            flag,
        );
        let _ = super::run(&a, &mut ctx, &mut io).expect("run");
        let stdout = out.lock().map(|v| v.clone()).unwrap_or_default();
        (d.pieces(), stdout)
    }

    /// Item 2: a cancelled run removes the pieces unless `-k` (GNU: SIGINT/SIGTERM/SIGHUP
    /// mid-run — 130/143/129, no files), and prints no count after the cancellation.
    #[test]
    fn a_cancelled_run_removes_the_pieces() {
        let d = scratch("cancel");
        let (pieces, stdout) = run_cancelled(&d, &["-", "4"], b"1\n2\n3\n4\n5\n6\n");
        assert!(
            stdout.ends_with(b"xx00\n") && stdout.iter().filter(|&&c| c == b'\n').count() == 1,
            "the count printed before the cancellation stands; none after: {:?}",
            stdout
        );
        assert_eq!(pieces, Vec::new(), "the pieces are removed");
    }

    /// Item 2 with `-k`: the pieces stay.
    #[test]
    fn a_cancelled_run_with_keep_files_keeps_the_pieces() {
        let d = scratch("cancel-keep");
        let (pieces, stdout) = run_cancelled(&d, &["-k", "-", "4"], b"1\n2\n3\n4\n5\n6\n");
        assert!(stdout.ends_with(b"xx00\n"), "one count only: {:?}", stdout);
        assert_eq!(pieces, Scratch::want(&[("xx00", b"1\n2\n3\n")]));
    }

    /// `--version` prints the gvnix text and touches nothing (08 §2).
    #[test]
    fn version_prints_and_runs() {
        let d = scratch("version");
        let out = run_f(&d, &["--version"], b"");
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert!(text(&out.stdout).starts_with("csplit (gvnix, GNU coreutils compatible) 9.4\n"));
        assert_eq!(d.pieces(), Vec::new());
    }
}
