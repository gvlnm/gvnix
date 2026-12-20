//! The two runs: digest each operand, or check the lists the operands hold.
//!
//! Both stream. A digest is computed chunk by chunk from the stage input or from the file,
//! and a checksum list is read line by line, each named file hashed as its line is reached
//! — never the whole list first (spec card `bounded_memory: true`, 08 §2). GNU does the
//! same, with a 32 KiB buffer of its own; the stage input here arrives in the core's
//! chunks, and the files a list names are read through a buffer of GNU's size.
//!
//! And a line is *handed over* as it is made: every row is followed by a flush, as GNU's
//! `setvbuf (stdout, nullptr, _IOLBF, 0)` is (`src/digest.c:1363-1365`, which says why
//! in its own comment). The port's buffer is 64 KiB — some 900 digest rows — and nothing
//! in either loop is left in it when the run ends.
//!
//! The shapes of the output and the escaping of the names are in `text.rs`, a checksum
//! line is `line.rs`, and each message below cites the `src/digest.c` (9.4) line it comes
//! from.
//!
//! api-0.110: moved here from `sha256sum` (its behaviour is unchanged: its goldens are
//! the proof) and generalized by [`Program`] and the run's [`Algo`].

use super::algo::{Algo, Digest, Hasher, to_base64, to_hex};
use super::args::{ChecksumArgs, Display, Encoding, Family, Mode, Program};
use super::fields;
use super::line::{NameForm, Rules, digest_matches, name_of, split_line};
use crate::prelude::*;
use std::io::Read;
use std::path::{Path, PathBuf};

/// How much of a file one `read` asks for. GNU's digest stream reads 32 KiB at a time
/// (`lib/digest-stream.c`); the checksums agree either way, and G10 measured the wall clock
/// on 1 GiB inputs, where one big read per MiB beats many small ones.
const READ_BUF: usize = 1024 * 1024;

/// The bytes of a name as an `OsString` (a name from a checksum line).
fn os_from_bytes(b: &[u8]) -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(b.to_vec())
    }
    #[cfg(not(unix))]
    {
        OsString::from(String::from_utf8_lossy(b).into_owned()) // lint: allow(lossy) no byte paths here
    }
}

/// The digest of an algorithm as the text the row holds: GNU's lowercase hex
/// (`output_file`, digest.c:1076-1081), `cksum --base64`'s base64, or a checksum's number;
/// `size` is the checksum's size column (bytes for the CRC, sum.c's blocks for sysv/bsd).
struct Hex {
    text: Vec<u8>,
    size: Option<u64>,
}

impl Hex {
    fn as_bytes(&self) -> &[u8] {
        &self.text
    }
}

/// One algorithm's digest, fed in chunks: `Hasher` with the run's encoding of the result.
struct Digester {
    h: Hasher,
    algo: Algo,
    base64: bool,
}

impl Digester {
    fn new(algo: Algo, base64: bool) -> Digester {
        Digester {
            h: algo.hasher(),
            algo,
            base64,
        }
    }
    fn update(&mut self, b: &[u8]) {
        self.h.update(b);
    }
    fn finish(self) -> Hex {
        match self.h.finish() {
            Digest::Bytes(d) if self.base64 => Hex {
                text: to_base64(&d),
                size: None,
            },
            Digest::Bytes(d) => Hex {
                text: to_hex(&d),
                size: None,
            },
            // `output_crc`: the byte count; `output_sysv` 512-byte and `output_bsd`
            // 1024-byte blocks, rounded up (sum.c)
            Digest::Sum { sum, size } => Hex {
                text: sum.to_string().into_bytes(),
                size: Some(match self.algo {
                    Algo::Sysv => size.div_ceil(512),
                    Algo::Bsd => size.div_ceil(1024),
                    _ => size,
                }),
            },
        }
    }
}

/// How reading one file for its digest ended: GNU's digest, the I/O error it reports and
/// counts as a failed open or read (digest.c:1013-1023), or the stage's cancellation.
enum Outcome {
    Digested(Hex),
    Failed(std::io::Error),
    Cancelled,
}

/// What a stopped stdout means, and what a run ends with when it stopped.
///
/// GNU never looks at the result of a stdout write: the digest stream is line-buffered
/// (`setvbuf (stdout, nullptr, _IOLBF, 0)`, `src/digest.c:1365`), so a failed write is
/// noticed only by `close_stdout` (`src/digest.c:1361`, and it is what `exit` reaches): it
/// prints `error (EXIT_FAILURE, 0, "write error")` — the program's name, those two words,
/// no errno — *after* every per-file message the run produced. Measured, in a scratch
/// directory against the host's GNU 9.4 and in the reference image
/// (`docker run --rm gvnix-gnu-ref:02f2fcaa4b95 sh -c 'sha256sum /etc/hostname > /dev/full; echo $?')`:
///
/// ```text
/// $ sha256sum f nope > /dev/full   # → sha256sum: nope: No such file or directory
///                                    # → sha256sum: write error                  exit 1
/// $ sha256sum -c s   > /dev/full   # → sha256sum: write error                  exit 1
/// $ sha256sum -c --status s > /dev/full   # → (nothing)                     exit 0
/// ```
///
/// So the run carries on — the next operand's message is still printed, into stderr, which
/// is still open — and the record is the last thing the run produces. A `Flow::Stop` with
/// no error kept (`take_error`, 04 §4) is a downstream stage that stopped reading, which
/// ends the run and is never an error. `EPIPE` on the process's own stdout is GNU's death
/// of `SIGPIPE`: the run ends there, with no message, and the shell sees 141 *instead of*
/// whatever the run had earned before — measured, `sha256sum nope a… | true` and
/// `sha256sum -c nope l.sum | true` are 141 for GNU 9.4, not the 1 the `nope` message
/// set. That is why `run_end` answers with `Status::code(141)`, which is what the core
/// does (`st = Status::code(141)`, `crates/gvnix-applet-api/src/registry.rs:361`), and
/// not with `io.set_failed(141)`: that keeps an earlier code ("unless already failed",
/// `crates/gvnix-applet-api/src/stage.rs:438-441`). Left to the core, the answer would be
/// the same in both respects; what this applet changes is only the words of a failed
/// write to a file or `/dev/full`. The first failed write of the run is kept in this
/// struct so that `run_end` can answer it as GNU's `close_stdout` does; an applet that
/// lets its caller report the write (04 §4) keeps `None` and takes `Flow::Stop` as the
/// end of the run.
struct Kept {
    /// The first failed write of the run, if any (`None` while nothing has failed). A
    /// `BrokenPipe` in it can only be the process's own stdout, since that is the only
    /// output which keeps that errno (`sigpipe`,
    /// `crates/gvnix-applet-api/src/output.rs:129-142`); for any other output a closed
    /// reader hands `take_error` over as `None`, which is `Stopped::EndRun`.
    failed: Option<std::io::Error>,
    /// The program's name, for `close_stdout`'s `write error` line.
    prog: &'static str,
}

/// What one `Flow::Stop` of the run's stdout means for the rest of the run.
#[derive(Clone, Copy, Eq, PartialEq, Debug)]
enum Stopped {
    /// A write failed: the run carries on and prints nothing more, as GNU does with a
    /// stdout it never checks — the messages of the operands or lines still to come, and
    /// the tally, are all still produced, into a stderr that is still open, and `run_end`
    /// reports the write at the end. Once a write has failed the output stays closed, so
    /// every later `Flow::Stop` is this same answer: it is not a second event, and
    /// `take_error` has already given its error away.
    CarryOn,
    /// No error was ever kept: a downstream gvnix stage stopped reading, which ends the
    /// run and is never an error (04 §4).
    EndRun,
    /// `EPIPE` on the process's own stdout: GNU dies of `SIGPIPE`, so the run ends
    /// there, with 141 and no message — a list that never ends must not be read on once
    /// its reader left, and neither must a thousand-operand digest run.
    EndPipe,
}

impl Kept {
    /// The three answers, as a function of the state and of the error this output hands
    /// over. Split out from [`Kept::note`] so the tests below can drive it with errors they
    /// build, which is what the review asked for ("unit tests of `note`'s three answers",
    /// or of the state that replaces it).
    fn observe(&mut self, e: Option<std::io::Error>) -> Stopped {
        if self.failed.is_some() {
            // This is the difference between this branch and the one that reported success
            // for a checksum run onto a full disk: asking `take_error` again here would
            // answer `EndRun` for the second failed write, and the caller would drop the
            // kept error, every later message, the tally and the status.
            return Stopped::CarryOn;
        }
        let pipe = match &e {
            Some(x) => x.kind() == std::io::ErrorKind::BrokenPipe,
            None => false,
        };
        if e.is_none() {
            // Nothing was ever kept: a downstream gvnix stage stopped reading, which ends
            // the run and is never an error (04 §4).
            return Stopped::EndRun;
        }
        self.failed = e;
        if pipe {
            // Only the process's own stdout keeps a `BrokenPipe` at all, and GNU's death
            // of `SIGPIPE` at it: the run ends there, with 141 and no message, so a list
            // that never ends is not read on after its reader left.
            return Stopped::EndPipe;
        }
        // Any other errno is a write that failed: keep the first of them for `run_end`
        // and carry on, as GNU does with a stdout it line-buffers and never checks.
        Stopped::CarryOn
    }

    /// What a `Flow::Stop` of the run's output means, taking the error it kept.
    fn note(&mut self, io: &mut StageIo) -> Stopped {
        self.observe(io.out().take_error())
    }

    /// Whether this `Flow::Stop` ends the run: `CarryOn` does not, and the loop goes on.
    /// Both answers that end the run are followed by `run_end` at every call site, which
    /// is what turns an `EndPipe` into 141 in place of whatever the run had earned, and
    /// leaves an `EndRun` the status the run earned (`set_failed`, from the errors of the
    /// operands before it).
    fn ends_run(&mut self, io: &mut StageIo) -> bool {
        self.note(io) != Stopped::CarryOn
    }

    /// The status a run ends with. `io.err_record` flushes stdout first (04 §9), which
    /// is what puts this line after every message written before it.
    fn run_end(&self, io: &mut StageIo) -> Status {
        match &self.failed {
            None => io.status(),
            Some(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {
                // GNU dies of `SIGPIPE`, and 141 replaces the status the run earned
                // rather than adding to it: `sha256sum nope a… | true` is 141 for GNU,
                // where the `nope` message has already set 1. `set_failed` would keep
                // that 1 ("the final status becomes `code` unless already failed",
                // `crates/gvnix-applet-api/src/stage.rs:438-441`), so this is the core's
                // own answer, `st = Status::code(141)`
                // (`crates/gvnix-applet-api/src/registry.rs:361`).
                Status::code(141)
            }
            Some(_) => {
                let _ = io.err_record(ErrRecord::new(self.prog, "write error"));
                io.status()
            }
        }
    }
}

/// The digest of an already-open `Input`, checking for cancellation once per chunk.
fn digest_input(input: &mut Input, ctx: &RunCtx, algo: Algo, base64: bool) -> Outcome {
    let mut d = Digester::new(algo, base64);
    let mut chunks = input.chunks();
    loop {
        match chunks.next_chunk() {
            None => return Outcome::Digested(d.finish()),
            Some(Err(e)) => return Outcome::Failed(e),
            Some(Ok(b)) => d.update(b),
        }
        if ctx.cancelled() {
            return Outcome::Cancelled;
        }
    }
}

/// The digest of an already-open OS file.
fn digest_reader<R: Read>(mut r: R, ctx: &RunCtx, algo: Algo, base64: bool) -> Outcome {
    let mut d = Digester::new(algo, base64);
    let mut buf = vec![0u8; READ_BUF];
    loop {
        match r.read(&mut buf) {
            Ok(0) => return Outcome::Digested(d.finish()),
            Ok(n) => d.update(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Outcome::Failed(e),
        }
        if ctx.cancelled() {
            return Outcome::Cancelled;
        }
    }
}

/// The whole run of a checksum applet (api-0.110): `AppletImpl::run` of each of them.
pub fn run(
    p: &Program,
    a: &ChecksumArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    match a {
        // `--help`/`--version`: glibc exits from inside its option loop, so nothing else is
        // looked at. The text is GNU's own for `--help` and gvnix's for `--version`.
        ChecksumArgs::Display(d) => {
            let text = match d {
                Display::Help => (p.help)(),
                Display::Version => (p.version)(),
            };
            io.out().bytes(text.as_bytes());
            Ok(io.status())
        }
        ChecksumArgs::Run {
            operands,
            mode,
            algo,
            algo_given,
            encoding,
            ..
        } => match *mode {
            Mode::Compute { .. } => {
                compute(p, operands, *algo, *encoding == Encoding::Base64, ctx, io)
            }
            Mode::Check { .. } => {
                let rules = match p.family {
                    Family::Fixed(a) => Rules::Fixed(a),
                    Family::Blake2b => Rules::Blake2b,
                    Family::Cksum => Rules::Cksum(algo_given.then_some(*algo)),
                };
                check(p, operands, *mode, rules, *algo, ctx, io)
            }
        },
    }
}

/// Which of the fields the output port still presents. A projection can drop any of them
/// (04 §2.2: `run()` reads the settled mask from `Output::schema()`), and `RowBuilder`
/// refuses a field that is not present.
struct Slots {
    file: bool,
    hash: bool,
    algo: bool,
    status: bool,
    size: bool,
}

fn slots(io: &mut StageIo) -> Slots {
    let s = io.out().schema();
    Slots {
        file: s.is_present(fields::FILE),
        hash: s.is_present(fields::HASH),
        algo: s.is_present(fields::ALGO),
        status: s.is_present(fields::STATUS),
        size: s.fields.len() > fields::SIZE as usize && s.is_present(fields::SIZE),
    }
}

/// One digest row, and the handover of that row.
fn emit_digest(io: &mut StageIo, name: &[u8], hex: &Hex, algo: Algo, s: &Slots) -> Flow {
    let mut b = io.out().row();
    if s.file {
        b = b.set(fields::FILE, Value::from(name));
    }
    if s.hash {
        b = b.set(fields::HASH, Value::from(hex.as_bytes()));
    }
    if s.algo {
        b = b.set(fields::ALGO, Value::from(algo.name().as_str()));
    }
    if s.size
        && let Some(n) = hex.size
    {
        b = b.set(fields::SIZE, Value::U64(n));
    }
    b.emit();
    hand_over(io)
}

/// One `name: OK` line, as a row. `--status` and a `missing` file render as nothing
/// (`src/text.rs`), which is GNU's `if (!status_only)` and the empty branch an ignored
/// missing file takes (digest.c:1225-1240).
fn emit_verdict(io: &mut StageIo, name: &[u8], verdict: &[u8], s: &Slots) -> Flow {
    let mut b = io.out().row();
    if s.file {
        b = b.set(fields::FILE, Value::from(name));
    }
    if s.status {
        b = b.set(fields::STATUS, Value::from(verdict));
    }
    b.emit();
    hand_over(io)
}

/// Hands the row that was just emitted over to the reader, as it is made, whatever the
/// port is — an OS stream, an in-process edge, a null sink (`Output::flush` covers all
/// three). GNU does the same with its stdout, for the reason its own comment gives
/// (`src/digest.c:1363-1365`):
///
/// ```text
/// /* Line buffer stdout to ensure lines are written atomically and immediately
///    so that processes running in parallel do not intersperse their output.  */
/// setvbuf (stdout, nullptr, _IOLBF, 0);
/// ```
///
/// The port's own buffer is 64 KiB (`crates/gvnix-applet-api/src/output.rs:13`) — some
/// 900 digest rows or 6 500 verdict rows — so a row kept until it fills:
///
/// - is not atomic: runs that share an output mix their lines, since `xargs -P4 sha256sum`
///   appending to one file writes half of a row in the middle of another's — a checksum
///   file that cannot be read back (measured: 272 such wrong lines in ten gvnix runs
///   against GNU's 0, NOTES.md "Line buffering");
/// - shows nothing to a reader that waits between operands or between list lines, where
///   GNU shows each line as it is made;
/// - delays the notice that a reader has left by a whole buffer, so a list is read for
///   thousands of rows past where GNU ends with 141, and messages are printed for
///   operands GNU never reaches.
///
/// The value tested by the two loops is the flush's: an `emit` that stopped has already
/// closed the output, and a closed output answers `Flow::Stop` to a flush as it does to
/// anything after it. Because every row is handed over at itself, neither loop needs
/// an end-of-run flush.
fn hand_over(io: &mut StageIo) -> Flow {
    io.out().flush()
}

/// `digest_file` + `DIGEST_OUT` for each operand (digest.c:963-1025, 1603-1621).
fn compute(
    p: &Program,
    operands: &[OsString],
    algo: Algo,
    base64: bool,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    let s = slots(io);
    let mut kept = Kept {
        failed: None,
        prog: p.name,
    };
    let ops = io.open_operands(ctx, operands);
    for op in ops {
        let (name, mut input) = match op {
            Ok(op) => (op.name, op.input),
            Err(e) => {
                // `error (0, errno, "%s", quotef (filename))`, then the next operand
                // (digest.c:995-996, 1019-1023). An empty operand name is already one
                // of these: api-0.63 gives every `AuthFs` call `ENOENT` for "", as
                // `fopen ("", "r")` does (`src/digest.c:987`), so the core reports it
                // and nothing here is special about it.
                io.soft_error(e.path(), e.io());
                continue;
            }
        };
        match digest_input(&mut input, ctx, algo, base64) {
            // Cancellation is the core's end of a run, not a write: the pipeline
            // reports `Status::cancelled` however the output was doing, so this
            // is the one early return in `compute` that does not go through
            // `run_end` (`check` has the same two, below).
            Outcome::Cancelled => return Ok(Status::cancelled()),
            // The read of a directory ends here, with `Is a directory` (digest.c:1011-1023).
            Outcome::Failed(e) => {
                io.soft_error(Path::new(&name), &e);
            }
            Outcome::Digested(hex) => {
                if emit_digest(io, name.as_encoded_bytes(), &hex, algo, &s) == Flow::Stop
                    && kept.ends_run(io)
                {
                    // A reader that went away, or an `EPIPE` on the process's own
                    // stdout: the run ends there, and `run_end` answers it — 141 for
                    // the pipe, the status the run earned so far otherwise (04 §4, a
                    // gone gvnix reader is never an error). A write that failed is
                    // neither: the loop goes on to the next operand, as GNU's never
                    // checks a stdout it line-buffers — and it is met at the row, which
                    // is where GNU's line-buffered write would have met it.
                    return Ok(kept.run_end(io));
                }
            }
        }
    }
    // Nothing of this run is still in the port's buffer: every row was handed over at
    // itself (`hand_over`), so the failed write — if there was one — has already been
    // met, kept by `Kept`, and answered here, which is `close_stdout`'s position.
    Ok(kept.run_end(io))
}

/// What one checksum list came to, in GNU's counters (digest.c:1136-1140).
#[derive(Clone, Default)]
struct Tally {
    misformatted: u64,
    mismatched: u64,
    open_or_read: u64,
    proper: bool,
    matched: bool,
}

impl Tally {
    /// `return (properly_formatted_lines && matched_checksums && …)` (digest.c:1331-1335).
    fn ok(&self, strict: bool) -> bool {
        self.proper
            && self.matched
            && self.mismatched == 0
            && self.open_or_read == 0
            && (!strict || self.misformatted == 0)
    }
}

/// What `-c` may conclude about the file a checksum line names. Unlike [`Outcome`] this
/// carries no error and no path: the message about a failed open or read is written where
/// those live (`open_and_digest`), and the verdict row names the file from the line.
///
/// That scoping is the memory rule of this applet. Opening a name costs two copies of it
/// — the `OsString` a `Path` must be built from, and the absolute path the core resolves
/// it to (`AuthFs::check` → `resolve`, `crates/gvnix-applet-api/src/fs.rs:364-372`) — and
/// both end with `open_and_digest`, so a line of any length is held at three times at most
/// (the line, the `OsString`, the resolved path), never alongside the row's copy of the
/// name as well. NOTES.md "Check-mode memory" gives the measurements.
enum Found {
    /// `--ignore-missing` and the open's ENOENT (digest.c:990-994, 1236-1240).
    Missing,
    /// The open or the read failed; the message is already reported.
    Failed,
    Digested(Hex),
    Cancelled,
}

/// The digest of the file a checksum line names, or what stopped it. `name` is the line's
/// bytes (or the unescape buffer's); the two copies an open needs live here and end here.
fn open_and_digest(
    name: &[u8],
    dash: &mut Option<Operand>,
    ctx: &RunCtx,
    io: &mut StageIo,
    ignore_missing: bool,
    algo: Algo,
) -> Found {
    let os = os_from_bytes(name);
    let path = Path::new(&os);
    if name == b"-".as_slice() {
        // A list may name `-`, which is the stage input (digest.c:969-984). It is opened
        // when first needed and kept, so a second `-` line hashes what is left of it, as
        // GNU's `stdin` FILE does.
        if dash.is_none() {
            *dash = io.open_operands(ctx, &[]).next().and_then(|r| r.ok());
        }
        let got = match dash {
            Some(d) => digest_input(&mut d.input, ctx, algo, false),
            // The stage has no input port at all: the same answer as an empty one.
            None => Outcome::Digested(Digester::new(algo, false).finish()),
        };
        return found_of(got, path, io);
    }
    match ctx.fs().open_read(path) {
        Ok(h) => found_of(digest_reader(h, ctx, algo, false), path, io),
        Err(e) => {
            // Only the *open*'s ENOENT is the `missing` case, and only with
            // `--ignore-missing` (digest.c:990-994, 1236-1240).
            if ignore_missing && e.kind() == std::io::ErrorKind::NotFound {
                return Found::Missing;
            }
            io.soft_error(path, &e);
            Found::Failed
        }
    }
}

/// One [`Outcome`] of reading a named file as `-c` reads it: the message for a failed
/// open or read is written here, where the path still lives (digest.c:1019-1023).
fn found_of(o: Outcome, path: &Path, io: &mut StageIo) -> Found {
    match o {
        Outcome::Cancelled => Found::Cancelled,
        Outcome::Failed(e) => {
            io.soft_error(path, &e);
            Found::Failed
        }
        Outcome::Digested(hex) => Found::Digested(hex),
    }
}

/// A diagnostic of `-c` that is not itself a failure: GNU's `error (0, 0, …)` writes it to
/// stderr, and the exit status comes from the tally at the end of the list — a list of two
/// good lines and one bad one reports `WARNING: 1 line is improperly formatted` and still
/// exits 0 (measured; `src/digest.c:1331-1335`). `StageIo::err_record` would set status 1,
/// which is right for an I/O error and wrong here, so this is the error port directly.
///
/// stdout goes out first, so the diagnostic follows the output written before it: GNU's
/// stdout is line-buffered (`setvbuf (stdout, nullptr, _IOLBF, 0)`, digest.c:1365) and
/// `err_record` does the same for the records it takes (04 §9).
fn warning(io: &mut StageIo, prog: &str, message: &str) {
    let _ = io.out().flush();
    let _ = io.err().line(format!("{prog}: {message}").as_bytes());
    let _ = io.err().flush();
}

/// `digest_check` for the list operands (digest.c:1133-1336).
fn check(
    p: &Program,
    operands: &[OsString],
    mode: Mode,
    rules: Rules,
    algo: Algo,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // `DIGEST_TYPE_STRING` in the improperly-formatted warning: the program's tag; for
    // `cksum`, the algorithm of the last tagged line read (`algorithm_from_tag` sets the
    // global `cksum_algorithm`), `CRC` before any (measured: `cksum -c -w` on a bad line).
    let mut type_string = algo.type_string();
    let (ignore_missing, strict, report) = match mode {
        Mode::Check {
            ignore_missing,
            strict,
            report,
        } => (ignore_missing, strict, report),
        _ => return Ok(io.status()),
    };
    // `-w` is on only when it is the last of the reporting trio: `--status` and `--quiet`
    // both clear it (digest.c:1410-1433), which `Report::at_least_warning` is.
    let warn = report.at_least_warning();
    let s = slots(io);
    let mut kept = Kept {
        failed: None,
        prog: p.name,
    };
    let ops = io.open_operands(ctx, operands);
    // A list may name `-`, which is the stage input (digest.c:969-984). It is opened when
    // first needed and kept, so a second `-` line hashes what is left of it, as GNU's
    // `stdin` FILE does.
    let mut dash: Option<Operand> = None;

    'lists: for op in ops {
        let op = match op {
            Ok(op) => op,
            Err(e) => {
                io.soft_error(e.path(), e.io());
                continue 'lists;
            }
        };
        let (list_name, mut list) = (op.name, op.input);
        // `checkfile_name = _("standard input")` when the list is `-` (digest.c:1149-1153);
        // the diagnostics quote that name, spaces included.
        let is_stdin = op_is_stdin(list_name.as_os_str());
        let shown: OsString = if is_stdin {
            "standard input".into()
        } else {
            list_name.clone()
        };
        let mut t = Tally::default();
        let mut form = NameForm::Unknown;
        let mut line_number: u64 = 0;
        // One buffer for the names this list gives, as GNU keeps one buffer per list
        // (`digest_check`'s `xmalloc` and `filename_unescape`'s in-place rewrite, digest.c:1174
        // -1183): an escaped name is unescaped into it instead of being copied, and the
        // capacity is kept for the next line. See NOTES.md "Check-mode memory".
        let mut unescaped: Vec<u8> = Vec::new();

        let mut lines = list.lines(b'\n');
        loop {
            // 04 §4: cancellation is checked as the work goes on, not only between files —
            // a list of a million lines is a long loop, and each line may read a file.
            // The status of a cancelled run is the core's, not one of the three
            // answers above: `run_end` has nothing to add to it, so these two
            // early returns (and `Found::Cancelled`) are the only ones that do
            // not go through it.
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
            let line = match lines.next_line() {
                None => break,
                Some(Err(_e)) => {
                    // `error (0, err, err ? "%s" : _("%s: read error"), …)` and the list is
                    // over (digest.c:1284-1290). A read failure is what sets `ferror`, and
                    // then `err` is 0, so GNU's wording is always `<name>: read error` —
                    // the errno it came from appears nowhere in the output.
                    warning(
                        io,
                        p.name,
                        &format!("{}: read error", quote_path(&path_of(&shown))),
                    );
                    io.set_failed(1);
                    continue 'lists;
                }
                Some(Ok(l)) => l,
            };
            line_number += 1;
            // A comment is tested on the raw line, before the terminator is stripped
            // (digest.c:1184-1195); the trailing CR of a CRLF line is stripped with the NL.
            if line.first() == Some(&b'#') || line.is_empty() {
                continue;
            }
            // The line stays where the core's line reader put it: a list line may be any
            // length, so neither it nor anything in it is copied (08 §2, spec card
            // `bounded_memory: true`); the CR of a CRLF line is stepped over, not popped.
            let line = if line.last() == Some(&b'\r') {
                &line[..line.len().saturating_sub(1)]
            } else {
                line
            };
            if line.is_empty() {
                continue;
            }

            // A list read from standard input may not name standard input (digest.c:1200-1201).
            let listed = split_line(&rules, line, &mut form, &mut unescaped)
                .filter(|x| !(is_stdin && name_of(x, line, &unescaped) == b"-".as_slice()));
            let listed = match listed {
                None => {
                    t.misformatted += 1;
                    if warn {
                        // `<list>: <line number>: improperly formatted SHA256 checksum line`
                        // (digest.c:1203-1212).
                        let msg = format!(
                            "{}: {line_number}: improperly formatted {type_string} checksum line",
                            quote_path(&path_of(&shown))
                        );
                        warning(io, p.name, &msg);
                    }
                    continue;
                }
                Some(l) => l,
            };
            if matches!(rules, Rules::Cksum(None)) {
                type_string = listed.algo.type_string();
            }
            t.proper = true;
            // The name the line gives: the line's own bytes, or the buffer the unescape
            // wrote. Either way it is not a copy of the line (`name_of`, `src/line.rs`).
            let name = name_of(&listed, line, &unescaped);
            let outcome = open_and_digest(name, &mut dash, ctx, io, ignore_missing, listed.algo);
            match outcome {
                Found::Cancelled => return Ok(Status::cancelled()),
                Found::Missing => {
                    if emit_verdict(io, name, b"missing", &s) == Flow::Stop && kept.ends_run(io) {
                        return Ok(kept.run_end(io));
                    }
                    continue;
                }
                Found::Failed => {
                    t.open_or_read += 1;
                    if emit_verdict(io, name, b"FAILED open or read", &s) == Flow::Stop
                        && kept.ends_run(io)
                    {
                        return Ok(kept.run_end(io));
                    }
                }
                Found::Digested(hex) => {
                    // `match = d_len == digest_hex_bytes && hex_equal (…)` (digest.c:1249-1255);
                    // `valid_digits` already proved the length.
                    let matches = digest_matches(&listed.digest, hex.as_bytes());
                    if matches {
                        t.matched = true;
                    } else {
                        t.mismatched += 1;
                    }
                    let verdict: &[u8] = if matches { b"OK" } else { b"FAILED" };
                    if emit_verdict(io, name, verdict, &s) == Flow::Stop && kept.ends_run(io) {
                        return Ok(kept.run_end(io));
                    }
                }
            }
        }

        // The end of one list (digest.c:1291-1335), in GNU's order.
        if !t.proper {
            warning(
                io,
                p.name,
                &format!(
                    "{}: no properly formatted checksum lines found",
                    quote_path(&path_of(&shown))
                ),
            );
            io.set_failed(1);
            continue;
        }
        if report.over_status() {
            warn_count(
                io,
                p.name,
                "line is improperly formatted",
                "lines are improperly formatted",
                t.misformatted,
            );
            warn_count(
                io,
                p.name,
                "listed file could not be read",
                "listed files could not be read",
                t.open_or_read,
            );
            warn_count(
                io,
                p.name,
                "computed checksum did NOT match",
                "computed checksums did NOT match",
                t.mismatched,
            );
            if ignore_missing && !t.matched {
                warning(
                    io,
                    p.name,
                    &format!("{}: no file was verified", quote_path(&path_of(&shown))),
                );
            }
        }
        if !t.ok(strict) {
            io.set_failed(1);
        }
    }
    // As in `compute`: the rows are already handed over at themselves, so `close_stdout`
    // has only the kept write left to answer, after the last `WARNING:` line above.
    Ok(kept.run_end(io))
}

/// Whether this operand name is the stage input: `-` on its own (`open_operands`, which is
/// also what it substitutes when there is no operand at all).
fn op_is_stdin(name: &OsStr) -> bool {
    name == "-"
}

/// One of the three end-of-list `WARNING:` lines, singular or plural as `ngettext` picks
/// (digest.c:1299-1328). They carry no path: GNU's text has none.
fn warn_count(io: &mut StageIo, prog: &str, one: &str, many: &str, n: u64) {
    if n == 0 {
        return;
    }
    warning(
        io,
        prog,
        &format!("WARNING: {n} {}", if n == 1 { one } else { many }),
    );
}

/// The name of the list, as a path, for `quote_path`. A list named by bytes that are not
/// valid UTF-8 quotes as the same bytes GNU quotes.
fn path_of(name: &OsStr) -> PathBuf {
    Path::new(&os_from_bytes(name.as_encoded_bytes())).to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_is_gnus() {
        let mut d = Digester::new(Algo::Sha256, false);
        d.update(b"");
        assert_eq!(
            d.finish().as_bytes(),
            b"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let mut d = Digester::new(Algo::Sha256, false);
        d.update(b"abc");
        assert_eq!(
            d.finish().as_bytes(),
            b"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // The hex table covers every nibble.
        let all: Vec<u8> = (0u8..=255).collect();
        let mut d = Digester::new(Algo::Sha256, false);
        d.update(&all);
        let h = d.finish();
        assert_eq!(
            h.as_bytes(),
            b"40aff2e9d2d8922e47afd4648e6967497158785fbd1da870e7110266bf944880"
        );
    }

    #[test]
    fn tally_is_gnus_return() {
        assert!(!Tally::default().ok(false));
        let good = Tally {
            proper: true,
            matched: true,
            ..Tally::default()
        };
        assert!(good.ok(false));
        assert!(good.ok(true));
        let bad_line = Tally {
            misformatted: 1,
            ..good.clone()
        };
        assert!(bad_line.ok(false), "a bad line alone does not fail the run");
        assert!(!bad_line.ok(true), "--strict makes it fail");
        assert!(
            !Tally {
                mismatched: 1,
                ..good.clone()
            }
            .ok(false)
        );
        assert!(
            !Tally {
                open_or_read: 1,
                ..good.clone()
            }
            .ok(false)
        );
        assert!(
            !Tally {
                proper: true,
                matched: false,
                ..Tally::default()
            }
            .ok(false),
            "nothing matched, so the run failed (`--ignore-missing` with no file at all)"
        );
    }

    /// The three answers a stopped stdout gets, and the state that decides which one.
    /// Review round 2's first item: at the tip 30be7a4 a second `Flow::Stop` asked
    /// `take_error` again, got `None`, read as "the reader went away", and the caller
    /// returned `Status::OK`. Measured with the review's own case
    /// (`yes "$(sha256sum a)" | head -20000 > l.sum`, then `sha256sum -c l.sum > /dev/full`):
    /// GNU `write error`, 1; gvnix then nothing at all, 0.
    #[test]
    fn a_stopped_stdout_is_answered_three_ways() {
        // ENOSPC: what `/dev/full` answers, and a full disk.
        let mut k = Kept {
            failed: None,
            prog: "sha256sum",
        };
        assert_eq!(
            k.observe(Some(std::io::Error::from_raw_os_error(28))),
            Stopped::CarryOn,
            "a write that failed: the run carries on, as GNU never checks a stdout",
        );
        assert_eq!(
            k.observe(None),
            Stopped::CarryOn,
            "take_error gave its error away: this Stop is the same closed output",
        );
        assert_eq!(
            k.observe(Some(std::io::Error::from_raw_os_error(13))),
            Stopped::CarryOn,
            "and a second failed write is not a second event either",
        );
        assert_eq!(
            k.failed.as_ref().and_then(|e| e.raw_os_error()),
            Some(28),
            "the first failure is the one kept, since close_stdout reports one error",
        );

        let mut k = Kept {
            failed: None,
            prog: "sha256sum",
        };
        assert_eq!(
            k.observe(None),
            Stopped::EndRun,
            "nothing kept and nothing failed: a gvnix stage stopped reading (04 §4)",
        );

        let mut k = Kept {
            failed: None,
            prog: "sha256sum",
        };
        assert_eq!(
            k.observe(Some(std::io::Error::from(std::io::ErrorKind::BrokenPipe))),
            Stopped::EndPipe,
            "EPIPE on the process's own stdout is GNU's death of SIGPIPE",
        );
    }

    /// Moved from `sha256sum` with `op_is_stdin`.
    #[test]
    fn the_stage_input_is_dash() {
        assert!(op_is_stdin(OsStr::new("-")));
        assert!(!op_is_stdin(OsStr::new("-x")));
        assert!(!op_is_stdin(OsStr::new("./-")));
    }
}
