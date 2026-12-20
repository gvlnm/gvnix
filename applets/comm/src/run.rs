//! `comm`: read the two inputs in line order and print each line in the column that says
//! where it was found.
//!
//! The algorithm is GNU's `compare_files` (`src/comm.c:255-421`), line for line: compare the
//! next line of each input, print the smaller one in its column and step that input; print
//! both on equality and step both; an input that ended counts as greater than any line. The
//! order check runs where GNU runs it (`src/comm.c:215-247`, `src/comm.c:364-380`), which is
//! what makes the default mode's warning appear *after* the line that preceded it — one of
//! the pitfalls in spec card §7. The comparisons use the core's one collator, so an input
//! `sort` wrote in this locale reads as sorted here (02 §11.1).
//!
//! Both inputs are read in turn, never one to its end before the other (02 §2.4 rule 2): the
//! merge asks for the next line of the side whose line it consumed, and a diamond test proves
//! it (G7, `testing::run_diamond`).

use crate::args::{CheckOrder, CommArgs};
use crate::schema::{COMM, TOTAL};
use crate::text;
use crate::upstream::comm::{Columns, line_cmp};
use gvnix_applet_api::prelude::*;
use std::cmp::Ordering;
use std::io;

/// The names of `AppletMeta.inputs` (04 §2.1). The core wires port 0 to them; on a diamond
/// it wires both (02 §2.4), which is when `right` exists.
const RIGHT: &str = "right";

/// How many bytes the text fast path collects before one port write (04 §9.1). `nl` and
/// `seq` use the same size; one write per line would be the cost this path exists to avoid.
const BATCH: usize = 1 << 16;

/// `EBADF`, the errno GNU's second `fclose (stdin)` leaves in `errno` (`src/comm.c:389-391`).
/// The same value on Linux, macOS and the Windows CRT, which is what `error (…, errno, …)`
/// prints the name of (`Bad file descriptor`).
const EBADF: i32 = 9;

/// Where one side reads from.
enum Source {
    /// An `Input` from `StageIo::open_operands` (04 §4): an operand opened as a file, or a
    /// handle sharing the stage input for `-`. Two `-` operands share one stream, as the
    /// reference's two `stdin` handles do.
    File(Input),
    /// One of the stage's named input ports. Only for the side the core wired as such: an
    /// operand of `-` there cannot be a second handle on port 0, because there is a real
    /// second input to read.
    Port(&'static str),
}

/// One input side: its source, the line being compared, and the two lines before it.
///
/// The three line buffers are rotated by swapping, never reallocated: a million-line run must
/// not pay an allocation per line (G10), and GNU reuses its four `linebuffer`s for the same
/// reason. `has_*` says whether the buffer holds a line, which `Option` would say for free —
/// and cost an allocation on every `take`.
struct Side {
    src: Source,
    /// The operand as given, for the message the reference prints for a failing input.
    name: OsString,
    cur: Vec<u8>,
    prev: Vec<u8>,
    prev2: Vec<u8>,
    /// The bytes of the last chunk read, and where the next line starts in them. `Input`
    /// hands out a chunk at a time; keeping the tail of one here is what lets a line span
    /// two of them. See [`Side::read_line_into`] for why the line is read this way.
    buf: Vec<u8>,
    pos: usize,
    /// This side shares one stream with the other (`-` for both operands): see
    /// [`Side::read_line_by_line`].
    shared: bool,
    has_line: bool,
    has_prev: bool,
    has_prev2: bool,
    /// Whether "file N is not in sorted order" has been issued for this input: at most once
    /// per input (`src/comm.c:59`, `issued_disorder_warning`).
    warned: bool,
}

impl Side {
    /// Read the next line, rotating the history first exactly as GNU rotates its four line
    /// buffers before each read (`src/comm.c:364-367`) — that history is what the order check
    /// compares, including at end of input.
    fn fill(&mut self, io: &mut StageIo, term: u8) -> Result<(), io::Error> {
        // The rotation, exactly where GNU rotates its line buffers
        // (`prev2 <- prev <- cur`), by swapping the Vecs so their capacity is kept.
        let (had_prev, had_line) = (self.has_prev, self.has_line);
        std::mem::swap(&mut self.prev2, &mut self.prev);
        std::mem::swap(&mut self.prev, &mut self.cur);
        self.has_prev2 = had_prev;
        self.has_prev = had_line;
        self.has_line = false;
        self.has_line = self.read_line_into(io, term)?;
        Ok(())
    }

    /// The next line of this input into `cur`, without its terminator; false at end of
    /// input. A final line with no terminator is still a line — the reference appends the
    /// delimiter to it (`readlinebuffer_delim`), which is what `writeline` then prints and
    /// `check_order` compares, so the terminator never reaches the bytes either way.
    ///
    /// Why not `Input::lines`: its iterator builds a line buffer per line, which is an
    /// allocation per line (measured on the card's benchmark, 1e6 lines: ×2.15 of GNU with
    /// it, ×1.1 without). A chunk costs one copy, which the reference pays per byte through
    /// `getc_unlocked`, and the line is one `extend_from_slice` into a buffer this `Side`
    /// keeps and reuses (08 §2: cost proportional to the data, not the lines).
    fn read_line_into(&mut self, io: &mut StageIo, term: u8) -> Result<bool, io::Error> {
        if self.shared {
            return self.read_line_by_line(io, term);
        }
        self.cur.clear();
        loop {
            let rest = &self.buf[self.pos..];
            if let Some(i) = memchr::memchr(term, rest) {
                self.cur.extend_from_slice(&rest[..i]);
                self.pos += i + 1;
                return Ok(true);
            }
            // What is buffered is the beginning of a line that continues past it.
            self.cur.extend_from_slice(rest);
            self.pos = self.buf.len();
            if !self.fetch(io)? {
                return Ok(!self.cur.is_empty());
            }
        }
    }

    /// Drop the bytes already taken and append the next non-empty chunk; false at end of
    /// input. Only the bytes of the line being built survive the drop.
    fn fetch(&mut self, io: &mut StageIo) -> Result<bool, io::Error> {
        if self.pos >= self.buf.len() {
            self.buf.clear();
        } else if self.pos > 0 {
            self.buf.drain(..self.pos);
        }
        self.pos = 0;
        match &mut self.src {
            Source::File(inp) => {
                let mut it = inp.chunks();
                push_chunk(&mut self.buf, it.next_chunk())
            }
            Source::Port(p) => {
                let mut it = io.input_named(p).chunks();
                push_chunk(&mut self.buf, it.next_chunk())
            }
        }
    }

    /// One line at a time, from a stream this side shares with the other: `comm - -` reads
    /// one `stdin` through two operands, and the reference takes one line at a time from it,
    /// so the two sides alternate over it. `Input::chunks` would hand the whole chunk to
    /// whichever side asks first, so this case keeps the line iterator with its per-line
    /// buffer. (`sides()` marks it; reading the same *file* twice opens one handle per
    /// operand and is not affected.)
    fn read_line_by_line(&mut self, io: &mut StageIo, term: u8) -> Result<bool, io::Error> {
        self.cur.clear();
        let mut got = false;
        let err = match &mut self.src {
            Source::File(inp) => {
                let mut it = inp.lines(term);
                fill_from_line_iter(&mut it, &mut self.cur, &mut got)
            }
            Source::Port(p) => {
                let mut it = io.input_named(p).lines(term);
                fill_from_line_iter(&mut it, &mut self.cur, &mut got)
            }
        };
        match err {
            Some(e) => Err(e),
            None => Ok(got),
        }
    }

    /// The pair GNU's `check_order` is given after a fill (`src/comm.c:364-380`): the
    /// previous line and the new one for a line, or the last two lines at end of input. The
    /// second case is there because the check at the time that line was read may have been
    /// skipped — no unpairable line had been seen yet (spec card §7.3).
    fn checked_pair(&self) -> Option<(&[u8], &[u8])> {
        match (self.has_prev, self.has_line, self.has_prev2) {
            (true, true, _) => Some((&self.prev, &self.cur)),
            (true, false, true) => Some((&self.prev2, &self.prev)),
            _ => None,
        }
    }
}

/// Where the rows go: either the rows themselves, or the very bytes the text formatter would
/// write for them, collected and handed over in bulk (04 §9.1).
struct Emitter {
    cols: Columns,
    term: u8,
    /// `Some` is the fast path; `None` builds rows.
    batch: Option<Vec<u8>>,
    /// `Output::is_terminal()`, read once next to `renders_text()` (api-0.78, 04 §9.1).
    /// Kept with the batch because it is the other half of the rule that says how long
    /// a batch may stay: on a terminal a finished line is the whole of one.
    line_buffered: bool,
}

impl Emitter {
    fn new(a: &CommArgs, io: &mut StageIo) -> Emitter {
        Emitter {
            cols: text::columns(a),
            term: text::term(a),
            batch: io.out().renders_text().then(Vec::new),
            line_buffered: io.out().is_terminal(),
        }
    }

    fn prints(&self, column: u8) -> bool {
        self.cols.prints(column)
    }

    /// One line of column `n`. Writing to a `Vec` cannot fail; a write error on the port
    /// comes from `drain` and is reported by the core (04 §4).
    fn line(&mut self, io: &mut StageIo, n: u8, line: &[u8]) -> Flow {
        match &mut self.batch {
            Some(b) => {
                let _ = self.cols.write(b, n, line, self.term);
                // The line is complete here. On a terminal that ends the batch: stdio
                // line-buffers a terminal, so the reference shows each line as it makes one,
                // while a batch held to the next 64 KiB shows nothing while the input waits
                // (`comm - /dev/null` on a pipe that stays open). Off a terminal this is
                // the batch G10 measures, unchanged.
                if b.len() >= BATCH || self.line_buffered {
                    self.drain(io)
                } else {
                    Flow::Continue
                }
            }
            None => io
                .out()
                .row()
                .set(COMM::LINE, line_value(line))
                .set(COMM::COLUMN, u64::from(n))
                .emit(),
        }
    }

    /// The `--total` summary: a side row of `coreutils.comm.total@1`, whose text this
    /// applet's formatter writes (spec card §7.2).
    fn total(&mut self, io: &mut StageIo, counts: [u64; 3]) -> Flow {
        match &mut self.batch {
            Some(b) => {
                let _ = self.cols.write_total(b, counts, self.term);
                // The summary is a finished line too, so it goes over like any other: on a
                // terminal it must not wait for a batch that will never fill, and off one
                // `run` drains after it anyway (before the `--total` complaint, 04 §4).
                self.drain(io)
            }
            None => io.out().side_row(
                &TOTAL,
                vec![
                    Value::U64(counts[0]),
                    Value::U64(counts[1]),
                    Value::U64(counts[2]),
                ],
            ),
        }
    }

    /// Hand the collected bytes to the port (a no-op on the row path).
    fn drain(&mut self, io: &mut StageIo) -> Flow {
        let Some(b) = self.batch.as_mut() else {
            return Flow::Continue;
        };
        if b.is_empty() {
            return Flow::Continue;
        }
        let f = io.out().bytes(b);
        b.clear();
        f
    }

    /// A message for the error port, after everything already emitted has reached the output.
    /// `err_record` flushes the stage's output first (04 §0, api-0.14) because glibc's
    /// `error()` does; the batch is above that buffer, so it goes first. The reference's
    /// warnings interleave with its output exactly this way — `comm u y 2>&1` puts
    /// `file 1 is not in sorted order` between the lines.
    fn report(&mut self, io: &mut StageIo, message: impl Into<String>) -> Flow {
        if self.drain(io) == Flow::Stop {
            return Flow::Stop;
        }
        io.err_record(ErrRecord::new(crate::Comm::META.name, message))
    }

    /// `<applet>: <operand>: <strerror>` for an input that failed (04 §4), with the same
    /// flush before it.
    fn soft_error(&mut self, io: &mut StageIo, path: &Path, e: &io::Error) -> Flow {
        if self.drain(io) == Flow::Stop {
            return Flow::Stop;
        }
        io.soft_error(path, e)
    }
}

/// One line from a line iterator into `buf`, setting `got`; the read error is returned as
/// the caller sees it.
fn fill_from_line_iter(
    it: &mut gvnix_applet_api::LineIter<'_>,
    buf: &mut Vec<u8>,
    got: &mut bool,
) -> Option<io::Error> {
    match it.next_line() {
        Some(Ok(l)) => {
            buf.extend_from_slice(l);
            *got = true;
            None
        }
        Some(Err(e)) => Some(e),
        None => None,
    }
}

/// Append the next chunk to `buf`; false at end of input. `Input` hands out a chunk at a
/// time and considers it consumed, so the bytes the line still needs are kept here.
fn push_chunk(buf: &mut Vec<u8>, got: Option<io::Result<&[u8]>>) -> Result<bool, io::Error> {
    match got {
        Some(Err(e)) => Err(e),
        None => Ok(false),
        Some(Ok(c)) => {
            buf.extend_from_slice(c);
            Ok(true)
        }
    }
}

/// A line as the `line` field: text when it is UTF-8, raw bytes otherwise. Never a lossy
/// conversion (04 §7) — invalid bytes come through as they were read.
fn line_value(line: &[u8]) -> Value {
    match std::str::from_utf8(line) {
        Ok(s) => Value::from(s),
        Err(_) => Value::Bytes(Arc::from(line)),
    }
}

/// The two inputs, opened in order and with their first line read, exactly as the reference
/// initializes (`src/comm.c:282-301`): FILE1 is opened and its first line read before FILE2
/// is opened at all, so an input that fails while being read stops the run before the other
/// is even opened.
fn sides(
    a: &CommArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
    em: &mut Emitter,
    term: u8,
    both_ports: bool,
    one_stream: bool,
) -> Result<Vec<Side>, Status> {
    let mut out = Vec::with_capacity(2);
    let mut ops = io.open_operands(ctx, &a.operands);
    while out.len() < 2 {
        let i = out.len();
        let op = match ops.next() {
            Some(Ok(o)) => o,
            Some(Err(e)) => {
                em.soft_error(io, e.path(), e.io());
                return Err(io.status());
            }
            // `parse` answers GNU's "missing operand" before this is ever reached.
            None => return Err(io.status()),
        };
        let src = if op.is_stdin() && i == 1 && both_ports {
            Source::Port(RIGHT)
        } else {
            Source::File(op.input)
        };
        let mut side = Side {
            src,
            name: op.name,
            cur: Vec::new(),
            prev: Vec::new(),
            prev2: Vec::new(),
            buf: Vec::new(),
            pos: 0,
            shared: one_stream,
            has_line: false,
            has_prev: false,
            has_prev2: false,
            warned: false,
        };
        if let Err(e) = side.fill(io, term) {
            // A directory, a FIFO with nothing behind it: the reference reports the operand
            // by name and exits (`src/comm.c:300-301`).
            let name = side.name.clone();
            em.soft_error(io, Path::new(&name), &e);
            return Err(io.status());
        }
        out.push(side);
    }
    Ok(out)
}

pub fn run(a: &CommArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // A value error the reference reports inside its option loop and exits from
    // (`src/comm.c:474-479`): one message, exit 1, no usage text, and nothing is opened.
    if let Some(m) = a.error {
        io.err_record(ErrRecord::new(crate::Comm::META.name, m));
        return Ok(io.status());
    }
    // `--help`/`--version`: print and finish, exit 0 — the reference prints from inside its
    // option loop (`case_GETOPT_HELP_CHAR`, `src/comm.c:487`) and exits, so no operand is asked
    // for and nothing is opened. `parse` has already let an earlier value error win.
    if let Some(d) = a.display {
        let text = match d {
            crate::args::Display::Help => crate::args::help_text(),
            crate::args::Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }
    let term = text::term(a);
    let coll = Collation::from_ctx(ctx);
    let mut em = Emitter::new(a, io);
    // Whether the core wired the second named port (a diamond, 02 §2.4): then `-` on that
    // side reads it, instead of a second handle on the stage input.
    let both_ports = io.input_names().iter().any(|n| n == RIGHT);
    // `-` for both operands with a single port wired: both sides read the same stream.
    let one_stream = !both_ports && a.operands.iter().all(|o| o == OsStr::new("-"));
    let mut sides = match sides(a, ctx, io, &mut em, term, both_ports, one_stream) {
        Ok(s) => s,
        Err(status) => return Ok(status),
    };

    let mut counts = [0u64; 3];
    let mut seen_unpairable = false;
    while sides[0].has_line || sides[1].has_line {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        // An input that ended is greater than any line of the other (`src/comm.c:311-313`).
        let order = match (sides[0].has_line, sides[1].has_line) {
            (false, _) => Ordering::Greater,
            (_, false) => Ordering::Less,
            (true, true) => line_cmp(&coll, &sides[0].cur, &sides[1].cur),
        };
        // Which line is printed and in which column (`src/comm.c:331-352`). For a shared
        // line the reference prints FILE2's copy (`src/comm.c:335`), which is what happens
        // here; our comparison answers `Equal` only for byte-identical lines
        // (`Collation::compare` is total), so the copy cannot matter.
        let (side, column) = match order {
            Ordering::Equal => (1, 3),
            Ordering::Less => (0, 1),
            Ordering::Greater => (1, 2),
        };
        // Every line is counted whether or not its column is printed (`src/comm.c:333-351`):
        // the `--total` summary is of what was compared, not of what was shown.
        counts[usize::from(column) - 1] += 1;
        if order != Ordering::Equal {
            seen_unpairable = true;
        }
        if em.prints(column) && em.line(io, column, &sides[side].cur) == Flow::Stop {
            return Ok(Status::OK);
        }
        // Step the input the line came from, both if they matched (`src/comm.c:356-386`),
        // and check that input's order at the same point GNU does.
        let step = [order != Ordering::Greater, order != Ordering::Less];
        for k in 0..2 {
            if !step[k] {
                continue;
            }
            if let Err(e) = sides[k].fill(io, term) {
                let name = sides[k].name.clone();
                em.soft_error(io, Path::new(&name), &e);
                return Ok(io.status());
            }
            if a.check_order == CheckOrder::Disabled || sides[k].warned {
                continue;
            }
            // The default mode checks only after an unpairable line has been seen: an input
            // whose lines all pair is not checked at all, which is why `comm x x` with
            // unsorted `x` is silent and exits 0 (`src/comm.c:221-223`).
            if a.check_order == CheckOrder::Default && !seen_unpairable {
                continue;
            }
            let disordered = match sides[k].checked_pair() {
                Some((prev, cur)) => line_cmp(&coll, prev, cur) == Ordering::Greater,
                None => false,
            };
            if !disordered {
                continue;
            }
            // `--check-order` makes it fatal and, unlike a warning, does not mark the input
            // as already reported (`src/comm.c:237-243`).
            sides[k].warned = a.check_order != CheckOrder::Enabled;
            em.report(io, format!("file {} is not in sorted order", k + 1));
            if a.check_order == CheckOrder::Enabled {
                return Ok(io.status());
            }
        }
    }

    // `comm - -` with a single port wired: both operands are the stage input, exactly as the
    // reference's two `stdin` handles are, so its second `fclose` fails with EBADF and
    // `error (EXIT_FAILURE, errno, "%s", quotef (infiles[i]))` exits on the spot — after the last
    // line, before the `--total` summary and before the `input is not in sorted order` complaint
    // (`src/comm.c:388-391`, both measured with `cargo xtask gnu-run comm`). The reference's own
    // answer, reproduced rather than invented; NOTES.md, "Known differences from GNU".
    if one_stream {
        // glibc's `error()` flushes stdout first; ours is the `StageIo` equivalent.
        if em.drain(io) == Flow::Stop {
            return Ok(Status::OK);
        }
        io.soft_error(Path::new("-"), &io::Error::from_raw_os_error(EBADF));
        return Ok(io.status());
    }

    if a.total && em.total(io, counts) == Flow::Stop {
        return Ok(Status::OK);
    }
    // Everything written reaches the output before the summary complaint, as it does in the
    // reference, whose `error()` flushes first.
    if em.drain(io) == Flow::Stop {
        return Ok(Status::OK);
    }
    if sides[0].warned || sides[1].warned {
        io.err_record(ErrRecord::new(
            crate::Comm::META.name,
            "input is not in sorted order",
        ));
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::{RunOutput, run, run_env};
    use std::os::unix::fs::PermissionsExt;

    /// The inputs of a test, written under the OS temporary directory (as the other applets'
    /// unit tests do, so nothing lands in the source tree) and passed as absolute operands.
    ///
    /// Every expected byte here is the reference's: measured with `/usr/bin/comm` (GNU
    /// coreutils 9.4) in a scratch directory with `LC_ALL=C.UTF-8` — the same environment the
    /// goldens and `gnu-diff` run in (06 §2) — and recorded again as golden cases in
    /// `tests/golden/text.yaml` from the pinned container.
    struct Fix {
        dir: PathBuf,
    }

    /// Tests run in parallel and several use the same fixture names, so each directory is
    /// unique and removed with the fixture.
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    impl Drop for Fix {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Fix {
        fn new(name: &str, files: &[(&str, &[u8])]) -> Fix {
            let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("gvnix-comm-unit-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("mkdir");
            for (n, c) in files {
                std::fs::write(dir.join(n), c).expect("write");
            }
            Fix { dir }
        }

        fn run(&self, args: &[&str], files: &[&str], stdin: &[u8]) -> RunOutput {
            self.run_env(args, files, stdin, &[])
        }

        fn run_env(
            &self,
            args: &[&str],
            files: &[&str],
            stdin: &[u8],
            env: &[(&str, &str)],
        ) -> RunOutput {
            let paths: Vec<String> = files
                .iter()
                .map(|f| self.dir.join(f).to_string_lossy().into_owned())
                .collect();
            let mut argv: Vec<&str> = args.to_vec();
            argv.extend(paths.iter().map(|p| p.as_str()));
            run_env::<crate::Comm>(&argv, stdin, env)
        }
    }

    /// What a run produced, for a failure message.
    fn show(o: &RunOutput) -> String {
        format!(
            "code {}\nstdout {:?}\nstderr {:?}",
            o.code,
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    }

    /// The three-column fixture of the spec card's examples: `x` = a b d, `y` = b c d.
    fn xy() -> Fix {
        Fix::new("xy", &[("x", b"a\nb\nd\n"), ("y", b"b\nc\nd\n")])
    }

    const X: &str = "x";
    const Y: &str = "y";

    /// The three columns: unindented, one separator, two.
    #[test]
    fn three_columns() {
        let f = xy();
        let o = f.run(&[], &[X, Y], b"");
        assert_eq!(o.stdout, b"a\n\t\tb\n\tc\n\t\td\n", "{}", show(&o));
        assert_eq!(o.code, 0, "{}", show(&o));
    }

    /// Spec card §7.1: suppressing a column moves the ones after it left. The indentation
    /// counts the columns still printed, not the column number.
    #[test]
    fn suppression_moves_the_other_columns_left() {
        let f = xy();
        for (args, want) in [
            (vec!["-1"], "\tb\nc\n\td\n"),
            (vec!["-2"], "a\n\tb\n\td\n"),
            (vec!["-3"], "a\n\tc\n"),
            (vec!["-12"], "b\nd\n"),
            (vec!["-13"], "c\n"),
            (vec!["-23"], "a\n"),
            (vec!["-123"], ""),
            (vec!["-3", "-1"], "c\n"),
        ] {
            let o = f.run(&args, &[X, Y], b"");
            assert_eq!(o.stdout, want.as_bytes(), "{args:?} {}", show(&o));
            assert_eq!(o.code, 0, "{args:?} {}", show(&o));
        }
    }

    /// Spec card §7.2: the summary counts every line compared, whether or not its column was
    /// printed, and is never indented.
    #[test]
    fn the_total_summary_line() {
        let f = xy();
        for (args, want) in [
            (vec!["--total"], "a\n\t\tb\n\tc\n\t\td\n1\t1\t2\ttotal\n"),
            (vec!["--total", "-12"], "b\nd\n1\t1\t2\ttotal\n"),
            (vec!["--total", "-123"], "1\t1\t2\ttotal\n"),
            (
                vec!["--total", "--output-delimiter=:"],
                "a\n::b\n:c\n::d\n1:1:2:total\n",
            ),
            (
                vec!["--t", "--output-delimiter=@z"],
                "a\n@z@zb\n@zc\n@z@zd\n1@z1@z2@ztotal\n",
            ),
        ] {
            let o = f.run(&args, &[X, Y], b"");
            assert_eq!(o.stdout, want.as_bytes(), "{args:?} {}", show(&o));
            assert_eq!(o.code, 0, "{args:?} {}", show(&o));
        }
    }

    /// `--output-delimiter=` (an empty STR) is the NUL byte, in the columns and in the
    /// summary: the reference writes the C string's terminator.
    #[test]
    fn an_empty_delimiter_is_nul() {
        let f = xy();
        let o = f.run(&["--output-delimiter=", "--total"], &[X, Y], b"");
        assert_eq!(
            o.stdout,
            b"a\n\0\0b\n\0c\n\0\0d\n1\x001\x002\x00total\n",
            "{}",
            show(&o)
        );
        assert_eq!(o.code, 0, "{}", show(&o));
    }

    /// A separator given twice with the same value is not an error (measured: the reference
    /// prints normally), and a hyphen value is a value, not an option.
    #[test]
    fn the_same_delimiter_twice_is_fine() {
        let f = xy();
        let o = f.run(
            &["--output-delimiter=a", "--output-delimiter=a"],
            &[X, Y],
            b"",
        );
        assert_eq!(o.stdout, b"a\naab\nac\naad\n", "{}", show(&o));
        assert_eq!(o.code, 0, "{}", show(&o));
        let o = f.run(&["--output-delimiter", "-1"], &[X, Y], b"");
        assert_eq!(o.stdout, b"a\n-1-1b\n-1c\n-1-1d\n", "{}", show(&o));
    }

    /// `-z`: NUL-terminated lines, the summary included. A newline-terminated file read under
    /// `-z` is one line, and it gets a NUL at the end because the reference appends the
    /// delimiter to a line that has none.
    #[test]
    fn nul_terminated_lines() {
        let f = Fix::new("nul", &[("x", b"a\0b\0d\0"), ("y", b"b\0c\0d\0")]);
        let o = f.run(&["-z", "--total"], &[X, Y], b"");
        assert_eq!(
            o.stdout,
            b"a\0\t\tb\0\tc\0\t\td\x001\t1\t2\ttotal\0",
            "{}",
            show(&o)
        );
        let f = xy();
        let o = f.run(&["-z"], &[X, Y], b"");
        assert_eq!(o.stdout, b"a\nb\nd\n\0\tb\nc\nd\n\0", "{}", show(&o));
    }

    /// Spec card §7.3: with unsorted input the default is one warning per input, in the order
    /// the disorder is found, then `input is not in sorted order`, and exit 1 — and the
    /// comparison still prints everything.
    #[test]
    fn unsorted_input_warns_once_and_continues() {
        let f = Fix::new("unsorted", &[("x", b"b\na\n"), ("y", b"b\nc\nd\n")]);
        let o = f.run(&[], &[X, Y], b"");
        assert_eq!(o.stdout, b"\t\tb\na\n\tc\n\td\n", "{}", show(&o));
        assert_eq!(
            o.stderr,
            b"comm: file 1 is not in sorted order\ncomm: input is not in sorted order\n",
            "{}",
            show(&o)
        );
        assert_eq!(o.code, 1, "{}", show(&o));
    }

    /// `--check-order`: the first disorder is fatal, the run stops there, and the summary
    /// message does not follow (`error (EXIT_FAILURE, …)` in `src/comm.c:237-243`).
    #[test]
    fn check_order_is_fatal() {
        let f = Fix::new("unsorted", &[("x", b"b\na\n"), ("y", b"b\nc\nd\n")]);
        let o = f.run(&["--check-order"], &[X, Y], b"");
        assert_eq!(o.stdout, b"\t\tb\n", "{}", show(&o));
        assert_eq!(
            o.stderr,
            b"comm: file 1 is not in sorted order\n",
            "{}",
            show(&o)
        );
        assert_eq!(o.code, 1, "{}", show(&o));
    }

    /// `--nocheck-order`: nothing is checked and the exit status stays 0.
    #[test]
    fn nocheck_order_is_silent() {
        let f = Fix::new("unsorted", &[("x", b"b\na\n"), ("y", b"b\nc\nd\n")]);
        let o = f.run(&["--nocheck-order"], &[X, Y], b"");
        assert_eq!(o.stdout, b"\t\tb\na\n\tc\n\td\n", "{}", show(&o));
        assert_eq!(o.stderr, b"", "{}", show(&o));
        assert_eq!(o.code, 0, "{}", show(&o));
    }

    /// The default mode checks only after an unpairable line: an input whose lines all pair
    /// is not checked at all, even when it is not sorted. `comm f f` is silent and exits 0;
    /// with `--check-order` the same input is an error.
    #[test]
    fn an_input_that_pairs_with_itself_is_not_checked() {
        let f = Fix::new("same-unsorted", &[("x", b"b\na\n")]);
        let o = f.run(&[], &[X, X], b"");
        assert_eq!(o.stdout, b"\t\tb\n\t\ta\n", "{}", show(&o));
        assert_eq!(o.stderr, b"", "{}", show(&o));
        assert_eq!(o.code, 0, "{}", show(&o));
        let o = f.run(&["--check-order"], &[X, X], b"");
        assert_eq!(o.stdout, b"\t\tb\n", "{}", show(&o));
        assert_eq!(o.code, 1, "{}", show(&o));
    }

    /// Both inputs unsorted, interleaved pairs: one warning per input, in the order the
    /// disorders are found. Measured: the reference gives file 2 first here.
    #[test]
    fn both_inputs_warn_in_the_order_they_are_found() {
        let f = Fix::new(
            "both-unsorted",
            &[("x", b"e\nd\nb\na\n"), ("y", b"e\nc\nb\na\n")],
        );
        let o = f.run(&[], &[X, Y], b"");
        assert_eq!(o.stdout, b"\t\te\n\tc\n\tb\n\ta\nd\nb\na\n", "{}", show(&o));
        assert_eq!(
            o.stderr,
            b"comm: file 2 is not in sorted order\ncomm: file 1 is not in sorted order\ncomm: input is not in sorted order\n",
            "{}",
            show(&o)
        );
        assert_eq!(o.code, 1, "{}", show(&o));
    }

    /// The other order of the same pair: file 1 is found first.
    #[test]
    fn the_first_input_can_be_the_one_that_warns_first() {
        let f = Fix::new("first-unsorted", &[("x", b"0\n3\n1\n"), ("y", b"2\n3\n")]);
        let o = f.run(&[], &[X, Y], b"");
        assert_eq!(o.stdout, b"0\n\t2\n\t\t3\n1\n", "{}", show(&o));
        assert_eq!(
            o.stderr,
            b"comm: file 1 is not in sorted order\ncomm: input is not in sorted order\n",
            "{}",
            show(&o)
        );
        assert_eq!(o.code, 1, "{}", show(&o));
    }

    /// A last line with no terminator still gets one — the reference's reader appends the
    /// delimiter, so it is compared and printed with it (08 §2).
    #[test]
    fn a_final_line_without_a_terminator_gets_one() {
        let f = Fix::new("nonl", &[("x", b"a\nb"), ("y", b"a\nb\nc")]);
        let o = f.run(&["--total"], &[X, Y], b"");
        assert_eq!(
            o.stdout,
            b"\t\ta\n\t\tb\n\tc\n0\t1\t2\ttotal\n",
            "{}",
            show(&o)
        );
        assert_eq!(o.code, 0, "{}", show(&o));
    }

    /// Empty inputs: nothing, and the summary of nothing.
    #[test]
    fn empty_inputs() {
        let f = Fix::new("empty", &[("x", b""), ("y", b""), ("y2", b"b\nc\n")]);
        let o = f.run(&[], &[X, Y], b"");
        assert_eq!(o.stdout, b"", "{}", show(&o));
        assert_eq!(o.code, 0, "{}", show(&o));
        let o = f.run(&["--total"], &[X, Y], b"");
        assert_eq!(o.stdout, b"0\t0\t0\ttotal\n", "{}", show(&o));
        let o = f.run(&[], &[X, "y2"], b"");
        assert_eq!(o.stdout, b"\tb\n\tc\n", "{}", show(&o));
        let o = f.run(&[], &["y2", X], b"");
        assert_eq!(o.stdout, b"b\nc\n", "{}", show(&o));
    }

    /// Bytes that are not UTF-8 are compared as bytes (in the C locale, as the goldens run)
    /// and printed unchanged.
    #[test]
    fn bytes_that_are_not_text_pass_through() {
        let f = Fix::new("invalid", &[("x", b"\xfe\n\xff\n"), ("y", b"\xff\n\xfe\n")]);
        let o = f.run(&[], &[X, Y], b"");
        assert_eq!(o.stdout, b"\xfe\n\t\t\xff\n\t\xfe\n", "{}", show(&o));
        assert_eq!(
            o.stderr,
            b"comm: file 2 is not in sorted order\ncomm: input is not in sorted order\n",
            "{}",
            show(&o)
        );
        assert_eq!(o.code, 1, "{}", show(&o));
    }

    /// A NUL inside a line is data like any other byte.
    #[test]
    fn a_nul_inside_a_line_is_data() {
        let f = Fix::new("nulbyte", &[("x", b"a\0b\n"), ("y", b"a\0b\n")]);
        let o = f.run(&[], &[X, Y], b"");
        assert_eq!(o.stdout, b"\t\ta\0b\n", "{}", show(&o));
        assert_eq!(o.code, 0, "{}", show(&o));
    }

    /// Repeated lines pair one for one, and the counts say so.
    #[test]
    fn repeated_lines_are_matched_one_for_one() {
        let f = Fix::new("dup", &[("x", b"a\na\nb\n"), ("y", b"a\nb\nb\n")]);
        let o = f.run(&["--total"], &[X, Y], b"");
        assert_eq!(
            o.stdout,
            b"\t\ta\na\n\t\tb\n\tb\n1\t1\t2\ttotal\n",
            "{}",
            show(&o)
        );
        assert_eq!(o.code, 0, "{}", show(&o));
    }

    /// An input that cannot be opened, and one that fails while being read: the reference
    /// reports the first name and exits, without reading the other at all.
    #[test]
    fn input_errors_stop_the_run_like_gnu() {
        let f = xy();
        let missing = f.dir.join("nope").to_string_lossy().into_owned();
        let want = format!("comm: {missing}: No such file or directory\n");
        let o = f.run(&[], &["nope", Y], b"");
        assert_eq!(o.stderr, want.as_bytes(), "{}", show(&o));
        assert_eq!(o.stdout, b"", "{}", show(&o));
        assert_eq!(o.code, 1, "{}", show(&o));
        let o = f.run(&[], &[X, "nope"], b"");
        assert_eq!(o.stderr, want.as_bytes(), "{}", show(&o));
        assert_eq!(o.code, 1, "{}", show(&o));
        // A directory opens and is found when read; the second operand is never opened, as
        // the reference initializes one input completely before the next.
        std::fs::create_dir_all(f.dir.join("adir")).expect("mkdir");
        let dir = f.dir.join("adir").to_string_lossy().into_owned();
        let want = format!("comm: {dir}: Is a directory\n");
        let o = f.run(&[], &["adir", "nope"], b"");
        assert_eq!(o.stderr, want.as_bytes(), "{}", show(&o));
        assert_eq!(o.code, 1, "{}", show(&o));
        let o = f.run(&[], &[X, "adir"], b"");
        assert_eq!(o.stderr, want.as_bytes(), "{}", show(&o));
        assert_eq!(o.code, 1, "{}", show(&o));
    }

    /// A permission denied operand. Written mode 000, which the reference reports the same way.
    #[test]
    fn an_unreadable_operand_is_reported() {
        let f = Fix::new("locked", &[("x", b"a\n"), ("y", b"a\n")]);
        let p = f.dir.join("locked");
        std::fs::write(&p, b"a\n").expect("write");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        let o = f.run(&[], &["locked", X], b"");
        let want = format!("comm: {}: Permission denied\n", p.to_string_lossy());
        assert_eq!(o.stderr, want.as_bytes(), "{}", show(&o));
        assert_eq!(o.code, 1, "{}", show(&o));
    }

    /// A value error the reference makes inside its option loop: one message, exit 1, no
    /// usage text, and nothing is opened.
    #[test]
    fn multiple_delimiters_are_refused_before_anything_is_read() {
        let o = run::<crate::Comm>(
            &[
                "--output-delimiter=a",
                "--output-delimiter=b",
                "nope-a",
                "nope-b",
            ],
            b"",
        );
        assert_eq!(
            o.stderr,
            b"comm: multiple output delimiters specified\n",
            "{}",
            show(&o)
        );
        assert_eq!(o.stdout, b"", "{}", show(&o));
        assert_eq!(o.code, 1, "{}", show(&o));
        // …before the operand check too: no operand is missing here.
        let o = run::<crate::Comm>(&["--output-delimiter=a", "--output-delimiter=b"], b"");
        assert_eq!(
            o.stderr,
            b"comm: multiple output delimiters specified\n",
            "{}",
            show(&o)
        );
    }

    /// The operand-count messages are the reference's, with the Try line and exit 1.
    #[test]
    fn operand_count_messages() {
        for (args, want) in [
            (vec![], "comm: missing operand\n"),
            (vec!["x"], "comm: missing operand after \u{2018}x\u{2019}\n"),
            (
                vec!["x", "y", "z"],
                "comm: extra operand \u{2018}z\u{2019}\n",
            ),
            (
                vec!["a b", "c", "d e"],
                "comm: extra operand \u{2018}d e\u{2019}\n",
            ),
        ] {
            let o = run::<crate::Comm>(&args, b"");
            assert!(
                o.stderr.starts_with(want.as_bytes()),
                "{args:?} {}",
                show(&o)
            );
            assert!(
                String::from_utf8_lossy(&o.stderr)
                    .contains("Try 'comm --help' for more information."),
                "{args:?} {}",
                show(&o)
            );
            assert_eq!(o.code, 1, "{args:?} {}", show(&o));
        }
    }

    /// Two `-` operands read the stage input once, as the reference's two `stdin` handles do:
    /// the sides get the lines in turn — and the run ends the way the reference's does, with the
    /// second `fclose (stdin)`'s error and exit 1 (`src/comm.c:388-391`; measured with
    /// `cargo xtask gnu-run comm -- - -`, and pinned by `comm-dash-dash-closes-stdin`).
    #[test]
    fn two_dash_operands_share_the_stage_input() {
        let o = run::<crate::Comm>(&["-", "-"], b"a\nb\nc\n");
        assert_eq!(o.stdout, b"a\n\tb\nc\n", "{}", show(&o));
        assert_eq!(o.stderr, b"comm: -: Bad file descriptor\n", "{}", show(&o));
        assert_eq!(o.code, 1, "{}", show(&o));
    }

    /// That exit happens inside `compare_files`, before the `--total` summary is printed
    /// (`src/comm.c:388-393`), so the summary line never appears. Measured with
    /// `cargo xtask gnu-run comm -- --total - -`; golden `comm-dash-dash-total`.
    #[test]
    fn two_dash_operands_end_before_the_total_line() {
        let o = run::<crate::Comm>(&["--total", "-", "-"], b"a\nb\nc\n");
        assert_eq!(o.stdout, b"a\n\tb\nc\n", "{}", show(&o));
        assert_eq!(o.stderr, b"comm: -: Bad file descriptor\n", "{}", show(&o));
        assert_eq!(o.code, 1, "{}", show(&o));
    }

    /// The same for the order complaint the default mode ends with: it follows the closes in the
    /// reference (`src/comm.c:419-421`), so with two `-` operands it is never reached — the
    /// per-input `file N is not in sorted order` warning is, because that is inside the loop.
    /// Measured with `cargo xtask gnu-run comm -- - -` on `c`, `b`, `a`: stdout `\tb`, `\ta`,
    /// `c`; stderr the file-2 warning then `comm: -: Bad file descriptor`; exit 1. Golden
    /// `comm-dash-dash-unsorted`.
    #[test]
    fn two_dash_operands_do_not_reach_the_order_summary() {
        let o = run::<crate::Comm>(&["-", "-"], b"c\nb\na\n");
        assert_eq!(o.stdout, b"\tb\n\ta\nc\n", "{}", show(&o));
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            "comm: file 2 is not in sorted order\ncomm: -: Bad file descriptor\n",
            "{}",
            show(&o)
        );
        assert!(
            !String::from_utf8_lossy(&o.stderr).contains("input is not in sorted order"),
            "{}",
            show(&o)
        );
        assert_eq!(o.code, 1, "{}", show(&o));
    }

    /// REQUIRED 1 (review round 1): a bad option *value* reaches glibc's loop first, so it wins
    /// over the `--help` that follows it. Golden `comm-err-delimiters-before-help`.
    #[test]
    fn a_delimiter_error_before_help_is_still_an_error() {
        let o = run::<crate::Comm>(
            &[
                "--output-delimiter=a",
                "--output-delimiter=b",
                "--help",
                "x",
                "y",
            ],
            b"",
        );
        assert_eq!(o.stdout, b"", "{}", show(&o));
        assert_eq!(
            o.stderr,
            b"comm: multiple output delimiters specified\n",
            "{}",
            show(&o)
        );
        assert_eq!(o.code, 1, "{}", show(&o));
    }

    /// …and `--help` beats everything after it, including the operand check: `comm --help` alone
    /// prints the help, not `missing operand`. Goldens `comm-err-help-ends-options`,
    /// `comm-help-same-delimiter-twice`, `comm-help-alone`.
    #[test]
    fn help_prints_and_exits_zero() {
        for args in [
            vec!["--help"],
            vec![
                "--help",
                "--output-delimiter=a",
                "--output-delimiter=b",
                "x",
                "y",
            ],
            vec!["--output-delimiter=a", "--output-delimiter=a", "--help"],
        ] {
            let o = run::<crate::Comm>(&args, b"");
            assert!(
                o.stdout
                    .starts_with(b"Compare sorted files FILE1 and FILE2 line by line."),
                "{args:?}: {}",
                show(&o)
            );
            assert_eq!(o.stderr, b"", "{args:?}: {}", show(&o));
            assert_eq!(o.code, 0, "{args:?}: {}", show(&o));
        }
    }

    /// `--version` is the same shape: print, exit 0, no operand asked for.
    #[test]
    fn version_prints_and_exits_zero() {
        for args in [
            vec!["--version"],
            vec![
                "--version",
                "--output-delimiter=a",
                "--output-delimiter=b",
                "x",
                "y",
            ],
        ] {
            let o = run::<crate::Comm>(&args, b"");
            assert!(
                String::from_utf8_lossy(&o.stdout)
                    .starts_with("comm (gvnix, GNU coreutils compatible) 9.4\n"),
                "{args:?}: {}",
                show(&o)
            );
            assert_eq!(o.stderr, b"", "{args:?}: {}", show(&o));
            assert_eq!(o.code, 0, "{args:?}: {}", show(&o));
        }
    }

    /// One side from the stage input, one from a file.
    #[test]
    fn one_side_from_the_stage_input() {
        let f = xy();
        let o = f.run(&["-"], &[Y], b"a\nb\n");
        assert_eq!(o.stdout, b"a\n\t\tb\n\tc\n\td\n", "{}", show(&o));
        assert_eq!(o.code, 0, "{}", show(&o));
        let y = f.dir.join(Y).to_string_lossy().into_owned();
        let o = f.run(&[&y, "-"], &[], b"a\nb\n");
        assert_eq!(o.stdout, b"\ta\n\t\tb\nc\nd\n", "{}", show(&o));
    }

    // The row path (04 §9.1) writing what the formatter writes is tested in `tests/rows.rs`:
    // the `GVNIX_TEST_FORCE_ROWS` hook is read once per process, so it needs its own binary.

    /// A large input streams: the run keeps the line being compared on each side and the two
    /// before it for the order check, and nothing else. 200 000 lines are far more than that.
    #[test]
    fn a_long_input_is_read_in_turn() {
        let n = 200_000usize;
        let x: Vec<u8> = (0..n)
            .flat_map(|i| format!("{i:08}\n").into_bytes())
            .collect();
        let mut y: Vec<u8> = (0..n)
            .step_by(2)
            .flat_map(|i| format!("{i:08}\n").into_bytes())
            .collect();
        y.extend_from_slice(b"zzzzzzzz\n");
        let f = Fix::new("big", &[("x", &x), ("y", &y)]);
        let o = f.run(&["--total"], &[X, Y], b"");
        assert_eq!(o.code, 0, "{}", show(&o));
        let lines: Vec<&[u8]> = o.stdout.split(|&b| b == b'\n').collect();
        assert_eq!(lines[0], b"\t\t00000000", "the shared line comes first");
        assert_eq!(lines[1], b"00000001", "then the line only in FILE1");
        assert_eq!(lines[2], b"\t\t00000002", "and the next shared one");
        assert_eq!(lines[lines.len() - 3], b"\tzzzzzzzz", "FILE2's last line");
        assert_eq!(
            lines[lines.len() - 2],
            format!("{}\t1\t{}\ttotal", n - n / 2, n / 2).into_bytes(),
            "the counts of what was compared"
        );
    }

    /// A line longer than the core's read chunk (128 KiB), and inputs that straddle the
    /// boundary: the chunk reader keeps the tail of one chunk while the next is read, and a
    /// line without a terminator at the end of the last one is still a line.
    #[test]
    fn lines_span_the_read_chunks() {
        let long = "A".repeat(200_000);
        let x = format!("{long}\nshared\n");
        let y = format!("{long}\nzeta\n");
        let f = Fix::new("chunks", &[("x", x.as_bytes()), ("y", y.as_bytes())]);
        let o = f.run(&[], &[X, Y], b"");
        assert_eq!(
            o.stdout,
            format!("\t\t{long}\nshared\n\tzeta\n").as_bytes(),
            "{}",
            show(&o)
        );
        assert_eq!(o.stderr, b"", "{}", show(&o));
        assert_eq!(o.code, 0, "{}", show(&o));
        // the same, with the last line of each file unterminated
        let x2 = format!("{long}\nshared");
        let y2 = format!("{long}\nzeta");
        let g = Fix::new("chunks-nl", &[("x", x2.as_bytes()), ("y", y2.as_bytes())]);
        let o = g.run(&["--total"], &[X, Y], b"");
        assert_eq!(
            o.stdout,
            format!("\t\t{long}\nshared\n\tzeta\n1\t1\t1\ttotal\n").as_bytes(),
            "{}",
            show(&o)
        );
    }

    /// The comparison and the order check use the run's collation, not bytes: in a UTF-8
    /// locale `a1` before `a-b` is the sorted order, and reading it with a byte comparison
    /// would call it a disorder and lose the shared line (upstream's comment on `line_cmp`).
    #[test]
    fn the_order_and_the_columns_follow_the_locale() {
        let f = Fix::new("collate", &[("x", b"a1\na-b\n"), ("y", b"a-b\n")]);
        // C: byte order puts `a-b` first, so FILE1's order is a disorder.
        let o = f.run(&["-12"], &[X, Y], b"");
        assert_eq!(o.stdout, b"", "{}", show(&o));
        assert_eq!(o.code, 1, "{}", show(&o));
        // en_US.UTF-8: the input is in the locale's order; the shared line is found.
        let o = f.run_env(&["-12"], &[X, Y], b"", &[("LC_ALL", "en_US.UTF-8")]);
        assert_eq!(o.stdout, b"a-b\n", "{}", show(&o));
        assert_eq!(o.stderr, b"", "{}", show(&o));
        assert_eq!(o.code, 0, "{}", show(&o));
    }

    /// A locale *name that is no locale* is the C order, which is what the reference's failed
    /// `setlocale` leaves (api-0.64, `Collation::is_locale_name` — the same rule `sort` uses, so
    /// what it writes reads back as sorted). `a`,`B` against `B`,`a` tells the two orders apart:
    /// bytes put `B` first, so FILE1 is the disordered one. Measured against the pinned reference
    /// (golden `comm-locale-name-that-is-no-locale`), and against `/usr/bin/comm` 9.4 here.
    #[test]
    fn a_name_that_is_no_locale_is_the_byte_order() {
        let f = Fix::new("no-locale", &[("f1", b"a\nB\n"), ("f2", b"B\na\n")]);
        for lc in ["not-a-locale", "en_USA", "x_y"] {
            let o = f.run_env(&["--check-order"], &["f1", "f2"], b"", &[("LC_ALL", lc)]);
            assert_eq!(o.stdout, b"\tB\n\t\ta\n", "{lc}: {}", show(&o));
            assert_eq!(
                o.stderr,
                b"comm: file 1 is not in sorted order\n",
                "{lc}: {}",
                show(&o)
            );
            assert_eq!(o.code, 1, "{lc}: {}", show(&o));
        }
    }

    /// A name that *is* well formed but has no CLDR data (`xx_YY`) stays the root order: the
    /// owner's reading of 02 §11.1 (the core does not ask the host which locales it has), which
    /// is a documented deviation from the reference — `/usr/bin/comm` with that `LC_ALL` answers
    /// exactly as with `not-a-locale`, because glibc could not set the locale either. NOTES.md.
    #[test]
    fn a_wellformed_name_with_no_data_is_the_root_order() {
        let f = Fix::new("root-order", &[("f1", b"a\nB\n"), ("f2", b"B\na\n")]);
        let o = f.run_env(
            &["--check-order"],
            &["f1", "f2"],
            b"",
            &[("LC_ALL", "xx_YY")],
        );
        assert_eq!(o.stdout, b"a\n\t\tB\n", "{}", show(&o));
        assert_eq!(
            o.stderr,
            b"comm: file 2 is not in sorted order\n",
            "{}",
            show(&o)
        );
        assert_eq!(o.code, 1, "{}", show(&o));
    }

    /// `line_value`: text when it is UTF-8, raw bytes when it is not, never a lossy copy
    /// (04 §7).
    #[test]
    fn line_values_keep_the_bytes() {
        assert_eq!(line_value(b"abc"), Value::from("abc"));
        assert_eq!(line_value(b""), Value::from(""));
        assert_eq!(
            line_value(b"\xfe\xff"),
            Value::Bytes(Arc::from(&b"\xfe\xff"[..]))
        );
        // A valid UTF-8 line that looks like `total` is still a line.
        assert_eq!(line_value("total".as_bytes()), Value::from("total"));
    }

    /// The history a side keeps, and the pair its order check compares: the previous line and
    /// the new one for a line, the last two lines at end of input, nothing after a single
    /// line (the reference compares a line with itself there, which is never a disorder).
    #[test]
    fn the_side_history_pairs_what_the_order_check_needs() {
        let f = Fix::new("history", &[("x", b"1\n2\n3\n")]);
        let mut io = gvnix_applet_api::StageIo::new(
            Box::new(std::io::Cursor::new(Vec::new())),
            Box::new(std::io::sink()),
            Box::new(std::io::sink()),
        );
        let mut s = Side {
            src: Source::File(Input::empty()),
            name: "x".into(),
            cur: Vec::new(),
            prev: Vec::new(),
            prev2: Vec::new(),
            buf: Vec::new(),
            pos: 0,
            shared: false,
            has_line: false,
            has_prev: false,
            has_prev2: false,
            warned: false,
        };
        assert_eq!(s.checked_pair(), None);
        // an empty input: still no pair
        s.fill(&mut io, b'\n').expect("fill");
        assert_eq!(s.checked_pair(), None);
        drop(io);
        // lines fed by hand: the pair is (previous, new)
        s.cur = b"1".to_vec();
        s.has_line = true;
        assert_eq!(s.checked_pair(), None);
        s.prev = b"0".to_vec();
        s.has_prev = true;
        assert_eq!(s.checked_pair(), Some((&b"0"[..], &b"1"[..])));
        // at end of input it is the last two lines
        s.prev2 = b"1".to_vec();
        s.has_prev2 = true;
        s.cur.clear();
        s.has_line = false;
        assert_eq!(s.checked_pair(), Some((&b"1"[..], &b"0"[..])));
        // and with only one line, nothing (the reference's own guard)
        s.has_prev2 = false;
        assert_eq!(s.checked_pair(), None);
        let _ = f;
    }

    /// A port a test can read back, and a stage whose output is a terminal: `Output::is_terminal`
    /// (api-0.78) asks for `eager` and `sigpipe` on the writer, which only `StageIo::wire` can
    /// give an applet — no golden holds a terminal open behind the applet with its input waiting,
    /// so the batch's two wirings are pinned here.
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

    fn stage(terminal: bool) -> (gvnix_applet_api::StageIo, Buf) {
        let buf = Buf::default();
        let io = gvnix_applet_api::StageIo::wire(
            "comm",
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

    /// The arguments of a default run, for an `Emitter` built by hand.
    fn plain() -> CommArgs {
        CommArgs {
            suppress: [false, false, false],
            check_order: CheckOrder::Default,
            delim: b"\t".to_vec(),
            total: false,
            zero: false,
            operands: vec![OsString::new(), OsString::new()],
            display: None,
            error: None,
        }
    }

    /// What `Emitter` holds, and what the port already has, after one line of column 1.
    fn after_one_line(terminal: bool) -> (Vec<u8>, Vec<u8>) {
        let (mut io, buf) = stage(terminal);
        let mut em = Emitter::new(&plain(), &mut io);
        assert_eq!(
            em.line_buffered, terminal,
            "is_terminal() follows the wiring",
        );
        assert!(
            em.line(&mut io, 1, b"only in the first input") != Flow::Stop,
            "the fast path must be the one taken (GVNIX_TEST_FORCE_ROWS is for `tests/rows.rs`)",
        );
        let held = match em.batch {
            Some(b) => b,
            None => panic!("no batch: the row path, not 04 §9.1's"),
        };
        (held, buf.bytes())
    }

    /// 04 §9.1 (api-0.78), the paste review's finding on the batch itself: on a terminal the
    /// line that has just been completed is handed over there, so `comm - /dev/null` with its
    /// input still open shows it at once, as the reference's line-buffered stdio does.
    #[test]
    fn a_terminal_hands_the_batch_over_after_every_line() {
        let (held, written) = after_one_line(true);
        assert!(
            held.is_empty(),
            "nothing stays in the batch once the line ended"
        );
        assert_eq!(
            written, b"only in the first input\n",
            "column 1 is unindented, and the port has the line",
        );
    }

    #[test]
    fn off_a_terminal_the_batch_is_still_kept() {
        let (held, _) = after_one_line(false);
        assert_eq!(
            held, b"only in the first input\n",
            "the line waits in the batch for the next 64 KiB, as before",
        );
    }

    /// The `--total` summary is a finished line too: on a terminal it reaches the port with
    /// the same rule as any other line (off one, `run` drains after it anyway — the ordering
    /// the reference's `error()` flush is pinned by `report` and `soft_error`).
    #[test]
    fn a_terminal_hands_over_the_total_line_too() {
        let (mut io, buf) = stage(true);
        let mut em = Emitter::new(&plain(), &mut io);
        assert!(em.line_buffered, "is_terminal() follows the wiring");
        assert!(em.total(&mut io, [1, 2, 3]) != Flow::Stop);
        match em.batch {
            Some(b) => assert!(b.is_empty(), "the summary line is at the port"),
            None => panic!("no batch: the row path, not 04 §9.1's"),
        }
        assert_eq!(
            buf.bytes(),
            b"1\t2\t3\ttotal\n",
            "the counts, then the word",
        );
    }
}
