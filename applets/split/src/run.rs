//! `split`: cut the input into files (spec card §1, §5, §7).
//!
//! The shape is GNU coreutils 9.4's `split.c` — the pinned copy the reference image runs,
//! `src-ref/gnu94/coreutils-9.4/src/split.c`, cited as `split.c:N`. The function ranges
//! are that file's, and the names below are how to read the rest of this file: the output
//! names come from `next_file_name` (362-470: its `ENAMETOOLONG` at 444, "output file
//! suffixes exhausted" at 465), generated here by the core's `gnu::SuffixGen`, which
//! implements GNU's automatic widening, fixed lengths and start values (spec card §7,
//! pitfall 3). Opening a file is `create` (472-559: `creating file` at 477, `failed to
//! stat` at 488, `would overwrite input` at 490, `error truncating` at 496 — the plain
//! create when the name exists, the same-inode test against the input, the truncation).
//! Every write goes through `cwrite` (619-647), which is where `-e` elides an empty piece
//! and where a failed open (629) or write (637) is `error (EXIT_FAILURE, errno, "%s",
//! quotef (outfile))`. The strategies are the reference's own: `bytes_split` (649-723),
//! `lines_split` (726-771), `line_bytes_split` (773-880), `lines_chunk_split` (882-1005),
//! `bytes_chunk_extract` (1008-1073), `lines_rr` (1156-1299); the input's size comes from
//! `input_file_size` (315-360), which spools a non-regular input through `copy_to_tmpfile`
//! (280-313). NOTE: the per-statement numbers in the comments below come from an earlier
//! reading of `split.c` and several of them point elsewhere in this file; the ranges above
//! are the pinned source's. NOTES.md records re-deriving them as an open item.
use gvnix_applet_api::ChunkIter;
use gvnix_applet_api::fs::{ReadHandle, WriteHandle};
use gvnix_applet_api::gnu::SuffixError;
use gvnix_applet_api::prelude::*;
use std::io;
use std::io::Read;

/// A suffix longer than this cannot be a name: a single component holds at most 255 bytes
/// and a path at most `PATH_MAX`, so the open's answer for a longer one is `ENAMETOOLONG`
/// whatever follows. `split.c` spells the suffix out anyway at the first name
/// (`next_file_name`), and so does this applet for any length up to [`SPELL_MAX`]: the name
/// in the diagnostic is then the first `NAME_CAP` bytes of the one that was asked for, and
/// the answer — one `File name too long`, exit 1 — is the reference's. Spelling it out in
/// full is what `split --suffix-length=2147483647` costs 2.1 GiB and 30 s, which the edge
/// gate's bounded-memory property (05 §G9) refuses; NOTES.md records the shortened name.
const NAME_CAP: usize = 4096;
/// …except a length the reference cannot allocate either, whose answer is `memory exhausted`
/// (`next_file_name`'s `xmalloc`, and the core's `SuffixError::MemoryExhausted` for it, the
/// `-a 66542562175252` rows). Above this the length is passed to the core unchanged, so
/// that answer stays reachable; below it, the length is spelled, capped at [`NAME_CAP`].
const SPELL_MAX: usize = 1 << 31;

/// How a write loop ends.
#[derive(Debug, PartialEq)]
enum Step {
    /// Keep going.
    Next,
    /// A diagnostic was reported and the run ends, as GNU's `error (EXIT_FAILURE, …)` does.
    Fail,
    /// The stage's output closed: stop quietly (04 §4).
    Stop,
}

/// The output side of one run: the names, the file being filled, and `cwrite`.
struct Out {
    /// `PREFIX` (`split.c:284`).
    prefix: OsString,
    /// `--additional-suffix`, after the generated suffix (`split.c:286-289`).
    additional: OsString,
    /// The core's generator of the suffix itself (`split.c:211-296`).
    suffix: SuffixGen,
    /// `--verbose`: `creating file %s` before each open (`split.c:297-299`).
    verbose: bool,
    /// `-e`: no file for an empty piece (`split.c:378`).
    elide: bool,
    /// The input's `(dev, ino)`, for `SAME_INODE` (`split.c:324-326`).
    in_ident: Option<(u64, u64)>,
    /// The file being filled, and the name its errors are reported against.
    cur_name: OsString,
    cur: Option<WriteHandle>,
    /// The bytes handed to `cwrite` that have not reached the file yet. The reference
    /// writes through stdio, whose buffer is what stops `split` making a `write (2)` per
    /// line; `WriteHandle` is the file itself, so that buffer is ours (`PIECE` bytes).
    buf: Vec<u8>,
}

impl Out {
    /// `cwrite (new_file_flag, bp, bytes)` (`split.c:372-399`).
    fn cwrite(self: &mut Out, io: &mut StageIo, ctx: &RunCtx, new_file: bool, data: &[u8]) -> Step {
        if new_file {
            // `-e`: an empty piece makes no file.
            if data.is_empty() && self.elide {
                return Step::Next;
            }
            let s = self.close(io);
            if s != Step::Next {
                return s;
            }
            let s = self.open_next(io, ctx);
            if s != Step::Next {
                return s;
            }
        }
        if data.is_empty() {
            return Step::Next;
        }
        // A block as large as the buffer goes to the file directly, which is what glibc's
        // `fwrite` does with one: taking it through the buffer would be a pass over the
        // data for nothing.
        if data.len() >= PIECE {
            let s = self.drain(io);
            if s != Step::Next {
                return s;
            }
            return self.write_now(io, data);
        }
        self.buf.extend_from_slice(data);
        if self.buf.len() >= PIECE {
            return self.drain(io);
        }
        Step::Next
    }

    /// Bytes straight to the file being filled. A failure is answered against its name
    /// (`split.c:393-398`), and the handle goes with the failure, so the run's closing
    /// `close` does not report the same file twice.
    fn write_now(&mut self, io: &mut StageIo, data: &[u8]) -> Step {
        if data.is_empty() {
            return Step::Next;
        }
        if let Some(h) = &mut self.cur
            && let Err(e) = h.write_all(data)
        {
            io.soft_error(Path::new(&self.cur_name), &e);
            self.cur = None;
            return Step::Fail;
        }
        Step::Next
    }

    /// Hands what is buffered to the file being filled. It is empty again afterwards
    /// whichever way this goes, as a failed `fwrite` leaves stdio's buffer unusable too.
    fn drain(&mut self, io: &mut StageIo) -> Step {
        if self.buf.is_empty() {
            return Step::Next;
        }
        let b = std::mem::take(&mut self.buf);
        let s = self.write_now(io, &b);
        self.buf = b;
        self.buf.clear();
        s
    }

    /// Flushes the file being filled; a failure is answered against its name, as `closeout`
    /// does (`split.c:401-415`).
    fn close(self: &mut Out, io: &mut StageIo) -> Step {
        let s = self.drain(io);
        if s == Step::Fail {
            self.cur = None;
            return s;
        }
        if let Some(h) = &mut self.cur
            && let Err(e) = h.flush()
        {
            io.soft_error(Path::new(&self.cur_name), &e);
            self.cur = None;
            return Step::Fail;
        }
        self.cur = None;
        Step::Next
    }

    /// `next_file_name` and `create`, including the `--verbose` line, which glibc writes
    /// before the open.
    fn open_next(&mut self, io: &mut StageIo, ctx: &RunCtx) -> Step {
        match self.open_one(io, ctx, false) {
            Err(s) => s,
            Ok(h) => {
                self.cur = Some(h);
                Step::Next
            }
        }
    }

    /// `next_file_name` and `create` (`split.c:211-336`), returning the file: the single
    /// file being filled and the round robin's table (`ofile_open`, `split.c:748-752`)
    /// both come from this one step. The `--verbose` line is written before the open,
    /// as glibc does.
    fn open_one(
        &mut self,
        io: &mut StageIo,
        ctx: &RunCtx,
        reuse: bool,
    ) -> Result<WriteHandle, Step> {
        let name = self.name_next(io)?;
        self.cur_name = name.clone();
        create_out(io, ctx, &name, &self.in_ident, reuse)
    }

    /// The name on its own, without the open: `next_file_name`, plus the `--verbose`
    /// line. The round robin asks for this rather than for a file, because it keeps the
    /// names and opens each file only for the line it writes — that is `ofile_open`
    /// (`split.c:1076-1147`), which reopens a file in append mode instead of holding one
    /// descriptor per piece.
    fn name_next(&mut self, io: &mut StageIo) -> Result<OsString, Step> {
        // `next_file_name` (`split.c:362-469`): the suffix is allocated here, at the
        // first name — which is where the reference's `xmalloc` fails on an `-a` too large
        // to hold, and why such a run still succeeds when it never names a file
        // (measured: `split -a 66542562175252 </dev/null` exits 0 with no output; with
        // input it is `split: memory exhausted`, exit 1, at once). There is no bound on
        // the number of files: with automatic widening `set_suffix_length` (164-217)
        // lengthens the suffix, so the names do not run out before the input or the
        // number of chunks does.
        match self.make_name() {
            Err(e) => Err(self.suffix_unallocatable(io, e)),
            Ok(None) => Err(self.suffixes_exhausted(io)),
            Ok(Some(name)) => {
                if self.verbose {
                    let line = format!(
                        "creating file {q}\n",
                        q = quote_name(name.as_os_str(), QuoteStyle::ShellEscapeAlways)
                    );
                    if io.out().bytes(line.as_bytes()) == Flow::Stop {
                        return Err(Step::Stop);
                    }
                }
                Ok(name)
            }
        }
    }

    /// `output file suffixes exhausted` and the run ends (`split.c:465-468`).
    fn suffixes_exhausted(&self, io: &mut StageIo) -> Step {
        io.err_record(ErrRecord::new(
            crate::Split::META.name,
            "output file suffixes exhausted",
        ));
        Step::Fail
    }

    /// gnulib's `xalloc_die`: `error (EXIT_FAILURE, errno, "memory exhausted")` — the
    /// suffix of an `-a` too large to hold cannot be allocated (`split.c:211-217`).
    fn suffix_unallocatable(&self, io: &mut StageIo, e: SuffixError) -> Step {
        io.err_record(ErrRecord::new(crate::Split::META.name, e.to_string()));
        Step::Fail
    }

    /// The round robin's names, asked for before anything is written and put down again:
    /// `lines_rr` generates all N of them before it reads a byte (`split.c:1170-1180`) and
    /// opens a file only once it has a line for it (`ofile_open`, `split.c:1076-1147`). The
    /// order is observable: a suffix sequence that runs out is answered inside that loop, so
    /// the reference writes *no* file, while naming each file as it is first written has
    /// already written the earlier pieces (REVIEW round 1, finding 5: `split -n r/3 -a 1
    /// --numeric-suffixes=8 f` is `output file suffixes exhausted` with nothing created —
    /// measured, and it writes neither `x8` nor `x9`).
    ///
    /// The names are asked for, not kept. The reference keeps all N with an allocation each,
    /// and that is what kills it: `-e -n r/4000000000 p` on a two-line input is OOM-killed
    /// (exit 137) after 70 s at 61 GiB, while this answers in milliseconds holding one name
    /// at a time — the same difference NOTES records for the elided tail, and measured here
    /// too (see the cost note below).
    ///
    /// Two questions decide it, and neither walks N names:
    ///
    /// * Can there be too few? Only a sequence of fixed length can run out: without `-a`
    ///   and without a start value the generator lengthens the suffix instead (`make_name`),
    ///   so a run ends when its input or its chunks do. A fixed length `L` over an alphabet
    ///   of `B` characters holds `B^L − start` names, which is the same count the core's
    ///   `required_length` turns a number of files into a width — the helper
    ///   `args::suffix_spec` already uses for the `the suffix length needs to be at least`
    ///   error. Asking it costs nothing; generating the names to count them cost 4 min 20 s
    ///   for `-e -a 9 -d -n r/1000000000` (measured), and a walk that stops at the first
    ///   longer suffix, which is what makes a widening sequence safe, never answers the
    ///   fixed-length case.
    /// * Is the first name impossible? A suffix that cannot be allocated (`-a` too large to
    ///   hold) dies in that same loop, before the reference has read anything, whether or not
    ///   the input is empty — so one name is generated here and put down.
    fn names_ahead(
        &self,
        io: &mut StageIo,
        spec: &crate::args::SuffixSpec,
        n: u64,
    ) -> Result<(), Step> {
        if let Some(len) = spec.length
            && SuffixGen::required_length(spec.alphabet, n, spec.start_value.unwrap_or(0)) > len
        {
            return Err(self.suffixes_exhausted(io));
        }
        let mut first = self.suffix.clone();
        if let Some(Err(e)) = first.next() {
            return Err(self.suffix_unallocatable(io, e));
        }
        Ok(())
    }

    /// The next name from the generator: `prefix + suffix + additional` (`split.c:445-466`),
    /// `Ok(None)` when the names run out (`split.c:465-468`), `Err` when the suffix cannot
    /// be allocated (`SuffixError::MemoryExhausted`, the reference's `xalloc_die`). With
    /// automatic widening they never run out: the generator lengthens the suffix, as
    /// `set_suffix_length` and `next_file_name` do, so a run ends when its input or its
    /// chunks do, not when a count of files does. Shared with the round-robin table, whose
    /// names come in the same order as GNU's `lines_rr` generates them
    /// (`split.c:1156-1299`).
    fn make_name(&mut self) -> Result<Option<OsString>, SuffixError> {
        match self.suffix.next() {
            None => Ok(None),
            Some(Err(e)) => Err(e),
            Some(Ok(suf)) => {
                let mut name = self.prefix.clone();
                name.push(suf);
                name.push(&self.additional);
                Ok(Some(name))
            }
        }
    }
}

/// `create` (`split.c:301-336`): the exclusive create, the plain create when the name
/// exists, the same-inode test, and the truncation. `reuse` is a round-robin reopening of
/// a file this run already created, which appends instead (`split.c:748-752`).
fn create_out(
    io: &mut StageIo,
    ctx: &RunCtx,
    name: &OsString,
    in_ident: &Option<(u64, u64)>,
    reuse: bool,
) -> Result<WriteHandle, Step> {
    let path = Path::new(name);
    let h = match create_open(ctx, name, reuse) {
        Ok(h) => h,
        Err(e) => {
            io.soft_error(path, &e);
            return Err(Step::Fail);
        }
    };
    if reuse {
        return Ok(h);
    }
    finish_open(io, h, name, in_ident)
}

/// The open of `create` on its own, answer reported by the caller: `if (0 <= fd || errno
/// != EEXIST) return fd;` (`split.c:303-305`), and otherwise the same open without the
/// exclusive flag, whose file `create` then examines (`create_out` does the examining).
/// `open_rr` asks for this rather than for `create_out` because it has to tell `EMFILE`
/// and `ENFILE` — which it recovers from — from the errors that end the run.
fn create_open(ctx: &RunCtx, name: &OsString, reuse: bool) -> Result<WriteHandle, io::Error> {
    let path = Path::new(name);
    if reuse {
        return ctx.fs().open_write(path, WriteOpts::append());
    }
    // A name this process just created cannot be the input it is reading, so the reference
    // takes no look at it — no `stat`, no truncation. Only the name that already exists is
    // examined, which is what makes `split f f` refuse to cut up its own input.
    let excl = WriteOpts {
        create: true,
        exclusive: true,
        ..WriteOpts::default()
    };
    match ctx.fs().open_write(path, excl) {
        Ok(h) => Ok(h),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let plain = WriteOpts {
                create: true,
                ..WriteOpts::default()
            };
            ctx.fs().open_write(path, plain)
        }
        Err(e) => Err(e),
    }
}

/// The `stat`, the same-inode test and the truncation of `create` (`split.c:316-333`).
fn finish_open(
    io: &mut StageIo,
    h: WriteHandle,
    name: &OsString,
    in_ident: &Option<(u64, u64)>,
) -> Result<WriteHandle, Step> {
    let meta = match h.metadata() {
        Err(e) => {
            // `failed to stat %s` (`split.c:487-488`), whose name is quoted by `quoteaf`
            // (always), as `--verbose` names its files: `failed to stat 'name': <reason>`.
            io.err_record(ErrRecord::new(
                crate::Split::META.name,
                format!(
                    "failed to stat {q}",
                    q = quote_name(name.as_os_str(), QuoteStyle::ShellEscapeAlways)
                ),
            ));
            let _ = e;
            return Err(Step::Fail);
        }
        Ok(m) => m,
    };
    // `SAME_INODE (in_stat_buf, out_stat_buf)` (`split.c:324-326`): an output file that
    // is the input itself would be cut up into a piece of itself.
    if let Some(own) = meta.identity()
        && *in_ident == Some(own)
    {
        // `%s would overwrite input; aborting`
        io.err_record(ErrRecord::new(
            crate::Split::META.name,
            format!(
                "{q} would overwrite input; aborting",
                q = quote_name(name.as_os_str(), QuoteStyle::ShellEscapeAlways)
            ),
        ));
        return Err(Step::Fail);
    }
    // A non-empty regular file is truncated to empty, which is the file this piece starts
    // in (`split.c:328-333`); an empty one and anything the file system does not describe
    // are left as they are, as the reference leaves them.
    let regular = meta.kind == FileKind::File;
    if regular
        && meta.size != 0
        && let Err(e) = h.set_len(0)
    {
        // GNU's wording is `error truncating`; the core's is the errno's, on the same
        // file and with the same status — see NOTES.md.
        io.soft_error(Path::new(name), &e);
        return Err(Step::Fail);
    }
    Ok(h)
}

/// GNU's read-error report, `error (EXIT_FAILURE, errno, "%s", quotef (infile))`
/// (`split.c:1043-1045`, 1093-1095, 1147-1149): the input's name and the system's
/// reason. `quotef` is the quote-only-when-necessary style (`system.h:813-815`), which is
/// `QuoteStyle::ShellEscape` — not the always-quoted style the reference reserves for
/// `quoteaf` (`creating file %s`, `%s would overwrite input`).
fn report_read_error(io: &mut StageIo, name: &OsString, e: &io::Error) -> Step {
    io.err_record(ErrRecord::new(
        crate::Split::META.name,
        format!(
            "{q}: {s}",
            q = quote_name(name.as_os_str(), QuoteStyle::ShellEscape),
            s = error_text(e)
        ),
    ));
    Step::Fail
}

/// The input's bytes, in pieces at a known position: from the stage, or from the temporary
/// file an input the file system gives no size for was copied to.
///
/// `split.c` keeps a byte buffer and a seekable input: `input_file_size` (315-356) takes a
/// regular file's size from `stat` and copies anything else to a temporary file
/// (`copy_to_tmpfile`, 279-307), which becomes the input. Here a regular file is streamed
/// and its size comes from its metadata (04 §10); anything else is copied to a file in the
/// run's temporary directory and read back in windows of [`PIECE`] — the same work in the
/// same place, and neither holds the input (08 §2).
struct Bytes<'a> {
    chunks: ChunkIter<'a>,
    /// What is held and not handed out yet: the window of the temporary file read back a
    /// piece at a time. `pos` walks it.
    buf: Vec<u8>,
    /// The temporary file the input was copied to, when it was.
    tmp: Option<ReadHandle>,
    pos: usize,
    /// The position in the input of the next byte to hand out.
    at: u64,
    /// The end of the input was reached.
    eof: bool,
}

/// The largest piece the core hands out at a time; one piece is the memory bound here.
const PIECE: usize = 64 * 1024;

impl Bytes<'_> {
    /// The next piece of input as the core holds it, with no copy: valid until the next
    /// piece is asked for. `None` is the end of the input. A strategy that writes a piece
    /// as it reads it (`bytes_split`, `lines_split`) asks for this, so the input's bytes
    /// are copied once on their way to an output file, which is what the reference does
    /// with its own read buffer (`split.c:657-660`).
    fn next_borrowed(&mut self, max: usize) -> Result<Option<&[u8]>, io::Error> {
        if self.eof {
            return Ok(None);
        }
        if self.tmp.is_some() {
            if self.pos >= self.buf.len() && !self.read_window()? {
                self.eof = true;
                return Ok(None);
            }
            let from = self.pos;
            let take = max.min(self.buf.len() - self.pos);
            self.pos += take;
            self.at += take as u64;
            return Ok(Some(&self.buf[from..self.pos]));
        }
        match self.chunks.next_chunk_max(max) {
            None => {
                self.eof = true;
                Ok(None)
            }
            Some(Err(e)) => Err(e),
            Some(Ok(c)) => {
                self.at += c.len() as u64;
                Ok(Some(c))
            }
        }
    }

    /// The same piece appended to `dst`, which keeps what it already held: a reader that
    /// works over one long-lived buffer ([`Lines`]) asks for this, so each byte of the
    /// input is copied once on its way to an output file. `false` is the end of the input.
    ///
    /// The piece is asked of the core with `next_chunk_max`, which hands out no more than
    /// `max` bytes and keeps the rest of the chunk for the next call — so there is no
    /// buffer of our own to cut pieces out of.
    fn read_into(&mut self, dst: &mut Vec<u8>, max: usize) -> Result<bool, io::Error> {
        if self.eof {
            return Ok(false);
        }
        if let Some(f) = self.tmp.as_mut() {
            // The copy is read straight into the caller's window: one read, no second copy.
            let at = dst.len();
            dst.resize(at + max, 0);
            let n = read_some(f, &mut dst[at..])?;
            dst.truncate(at + n);
            if n == 0 {
                self.eof = true;
                return Ok(false);
            }
            self.at += n as u64;
            return Ok(true);
        }
        match self.chunks.next_chunk_max(max) {
            None => {
                self.eof = true;
                Ok(false)
            }
            Some(Err(e)) => Err(e),
            Some(Ok(c)) => {
                dst.extend_from_slice(c);
                self.at += c.len() as u64;
                Ok(true)
            }
        }
    }

    /// Discards input bytes up to the position `to`: the skip of `bytes_chunk_extract`
    /// (`split.c:1281-1284`).
    fn skip(&mut self, to: u64) -> Result<(), io::Error> {
        while self.at < to {
            let want = PIECE.min((to - self.at) as usize);
            if self.next_borrowed(want)?.is_none() {
                // The input ended before the chunk to extract begins: nothing to write
                // (`split.c:1290-1296`, which copies what the input gives).
                return Ok(());
            }
        }
        Ok(())
    }

    /// One window of the copy: its bytes replace what was held, and `false` is its end.
    fn read_window(&mut self) -> Result<bool, io::Error> {
        let Some(f) = self.tmp.as_mut() else {
            return Ok(false);
        };
        self.buf.clear();
        self.pos = 0;
        self.buf.resize(PIECE, 0);
        let n = read_some(f, &mut self.buf[..])?;
        self.buf.truncate(n);
        if n == 0 {
            return Ok(false);
        }
        Ok(true)
    }
}

/// One read of a file, retrying what the system interrupted.
fn read_some(f: &mut ReadHandle, b: &mut [u8]) -> Result<usize, io::Error> {
    loop {
        match f.read(b) {
            Ok(n) => return Ok(n),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// A range of the input, by position in it. `Lines` hands these out instead of bytes: a
/// strategy writes the bytes a range names out of the window the input was read into, so
/// cutting a line costs no allocation and no copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    from: u64,
    to: u64,
}

/// The input's lines, assembled across pieces: `line_bytes_split` (548-660),
/// `lines_chunk_split` (968-1058) and `lines_rr` (1132-1270) all work a line at a time,
/// the reference through its hold buffer (`split.c:636-652`), so memory is bounded by one
/// line — plus, here, the piece being scanned and what has been scanned but not written
/// yet.
///
/// Lines come from `Bytes`, which is why the `--io=bytes` case works too: the cut
/// is made at the separator byte, never at a frame boundary.
///
/// A range names bytes of the window until the next scan that fills it; a strategy writes
/// what it scanned before scanning on, which is the order that keeps that true.
struct Lines<'a> {
    src: Bytes<'a>,
    /// The window: the bytes of the input from `base` to `base + buf.len()`.
    buf: Vec<u8>,
    /// The position in the input of `buf[0]`.
    base: u64,
    /// Where the bytes not yet taken start: the window position of [`Lines::at`]. A scan
    /// starts here, and the window never drops what is at or after it.
    cut: usize,
    term: u8,
}

impl Lines<'_> {
    /// The position in the input of the next line's first byte: `bp` in the reference's
    /// loops over the input (`split.c:918`, moved on at 965). It does not move when the
    /// window slides.
    fn at(&self) -> u64 {
        self.base + self.cut as u64
    }

    /// The input has been read to the end and every byte of it has been taken: a scan can
    /// find no more lines. A chunk that asks for a position the input has already passed
    /// is not this — it is a chunk of no lines, which `lines_chunk_split` answers with an
    /// empty file (`split.c:983-987`).
    fn exhausted(&self) -> bool {
        self.src.eof && self.cut >= self.buf.len()
    }

    /// A reader over `src`'s lines, cut at `term`.
    fn new(src: Bytes<'_>, term: u8) -> Lines<'_> {
        Lines {
            src,
            buf: Vec::new(),
            base: 0,
            cut: 0,
            term,
        }
    }

    /// The bytes a range names.
    fn get(&self, s: Span) -> &[u8] {
        &self.buf[((s.from - self.base) as usize)..((s.to - self.base) as usize)]
    }

    /// Takes the input up to `to`: the next line starts there. The caller asks for this
    /// once it has written the ranges that end at or before `to`.
    fn commit(&mut self, to: u64) {
        self.cut = (to - self.base) as usize;
    }

    /// The next line, without taking it: its range, with its separator, or up to the end
    /// of the input when it has none. `None` when the input is exhausted.
    fn scan_line(&mut self) -> Result<Option<Span>, io::Error> {
        let from = self.at();
        match self.line_end(self.cut)? {
            None => Ok(None),
            Some(e) => Ok(Some(Span {
                from,
                to: self.base + e as u64,
            })),
        }
    }

    /// The next bytes up to the position `stop`, a buffer at a time. No line boundary is
    /// looked for: everything before `stop` is wanted, which is what lets a chunk be cut
    /// without walking its lines. `None` when the current position is at or past it, or the
    /// input ends here.
    fn scan_to(&mut self, stop: u64) -> Result<Option<Span>, io::Error> {
        let from = self.at();
        if from >= stop {
            return Ok(None);
        }
        let want = PIECE.min((stop - from) as usize);
        self.fill(want)?;
        let to = (self.base + self.buf.len() as u64).min(from + want as u64);
        if to == from {
            return Ok(None);
        }
        Ok(Some(Span { from, to }))
    }

    /// The end of the line at the current position, looking for its separator no earlier
    /// than `from`: the first one at or after `from` ends the line. That is what
    /// `lines_chunk_split` does — one `memchr` from `chunk_end - 1`, and everything before
    /// it written in one call (`split.c:942-963`) — and it is why a chunk costs a search
    /// rather than one per line.
    fn line_end_at(&mut self, from: u64) -> Result<u64, io::Error> {
        // Clamped to the window: `from` can name a position the input never reached, and
        // the search starts at what is actually held.
        let i = self
            .cut
            .max(from.saturating_sub(self.base) as usize)
            .min(self.buf.len());
        match self.line_end(i)? {
            None => Ok(self.at()),
            Some(e) => Ok(self.base + e as u64),
        }
    }

    /// Makes the window hold `want` bytes that have not been taken yet, reading the input
    /// as needed. What has been taken goes first, as in `line_end`.
    fn fill(&mut self, want: usize) -> Result<(), io::Error> {
        if self.cut >= PIECE {
            self.buf.drain(..self.cut);
            self.base += self.cut as u64;
            self.cut = 0;
        }
        while self.buf.len() - self.cut < want {
            if !self.src.read_into(&mut self.buf, PIECE)? {
                break;
            }
        }
        Ok(())
    }

    /// The window position just past the end of the line that starts at window position
    /// `i`: just past its separator, or the end of the input when it has no separator.
    /// `None` when `i` is the end of the input. Each byte of the line is looked at once:
    /// a search starts where the one before it in this call stopped.
    fn line_end(&mut self, i: usize) -> Result<Option<usize>, io::Error> {
        let mut done = i;
        loop {
            if let Some(k) = find_byte(&self.buf[done..], self.term) {
                return Ok(Some(done + k + 1));
            }
            // The separator is not in what is held here. The bytes before `cut` have been
            // written and are of no use, so they go first; then one more piece of the
            // input is read. `PIECE` of them goes at a time, which is what makes this a
            // move of the window every 64 KiB rather than every line.
            if self.cut >= PIECE {
                self.buf.drain(..self.cut);
                self.base += self.cut as u64;
                done -= self.cut;
                self.cut = 0;
            }
            if !self.src.read_into(&mut self.buf, PIECE)? {
                if done >= self.buf.len() {
                    return Ok(None);
                }
                return Ok(Some(self.buf.len()));
            }
        }
    }
}

/// The separator search: the reference cuts at the byte, in its own buffer, which is what
/// the core's `memchr` does here.
fn find_byte(b: &[u8], term: u8) -> Option<usize> {
    memchr::memchr(term, b)
}

/// `copy_to_tmpfile` (`split.c:279-307`): an input the file system gives no size for is
/// copied to a temporary file in the run's temporary directory, which becomes the input. Its
/// name is removed as soon as it is open, so nothing is left behind on exit, cancel or
/// panic — the same shape as `sort`'s `TmpFile` (applets/sort/src/engine.rs:589-594) — and
/// the bytes are read back a window at a time, which is what keeps a pipe of any length
/// inside the memory bound (08 §2) rather than in memory.
fn copy_to_tmpfile(src: &mut Bytes, ctx: &RunCtx) -> Result<u64, io::Error> {
    // A name no other process in the directory can predict, as `tmpfile`'s is not one
    // either; `temp_stream` takes the first name the system offers, this writes in the
    // run's own temporary directory.
    let rng = ctx.rng();
    let mut draw = || ctx.secure_u64().unwrap_or_else(|_| rng.next_u64());
    let mut made = None;
    for _ in 0..16 {
        let p = ctx.tmp_dir().join(format!(
            "split{}",
            gvnix_applet_api::gnu::mktemp_suffix(6, &mut draw)
        ));
        let o = WriteOpts {
            exclusive: true,
            mode: Some(0o600),
            ..WriteOpts::truncate()
        };
        match ctx.fs().open_write(&p, o) {
            Ok(h) => {
                made = Some((h, p));
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    let Some((mut w, p)) = made else {
        return Err(io::Error::other("no unique temporary name"));
    };
    // The copy, and its count: `ckd_add` answers `EOVERFLOW` for a copy too large to
    // count (`split.c:292-296`).
    let mut copied: u64 = 0;
    while let Some(chunk) = src.chunks.next_chunk() {
        let c = chunk?;
        w.write_all(c)?;
        copied = copied
            .checked_add(c.len() as u64)
            .ok_or_else(|| io::Error::other("input too large to count"))?;
    }
    // `fclose (tmp)` (`split.c:304`): a delayed write error — a full disk — is answered
    // here and not lost. The read handle comes first, while the name is still there; the
    // name goes next, and the file stays open until the input is done with it.
    w.flush()?;
    let r = ctx.fs().open_read(&p)?;
    let _ = ctx.fs().remove_file(&p);
    w.close()?;
    src.tmp = Some(r);
    src.buf.clear();
    src.pos = 0;
    src.at = 0;
    src.eof = false;
    Ok(copied)
}

/// `-l N`: `lines_split` (`split.c:726-766`). A file holds `N` lines, and the separators
/// between two file boundaries are only counted, never written separately: the reference
/// walks them with `rawmemchr` (`split.c:743`) and writes the whole region from one
/// boundary to the next in one call (`split.c:758`). A line that runs past the end of a
/// piece is written as it stands to the file being filled (`split.c:744-753`, which is what
/// the reference's `*eob = eolchar` sentinel at 740 achieves): the boundary between files is
/// always a separator or the end of the input.
fn strat_lines(
    a: &crate::args::SplitArgs,
    src: &mut Bytes,
    out: &mut Out,
    io: &mut StageIo,
    ctx: &RunCtx,
) -> Step {
    // `n` and `new_file_flag` of the reference: the lines counted in the file being filled,
    // and whether the next write opens a file.
    let mut counted: u64 = 0;
    let mut fresh = true;
    loop {
        if ctx.cancelled() {
            return Step::Stop;
        }
        let c = match src.next_borrowed(PIECE) {
            Err(e) => return report_read_error(io, &a.input, &e),
            Ok(None) => return Step::Next,
            Ok(Some(c)) => c,
        };
        // `bp_out` and `bp` (`split.c:729`, 738): what is not placed yet, and where the
        // separator search is.
        let mut bp_out = 0usize;
        let mut bp = 0usize;
        loop {
            // `bp = rawmemchr (bp, eolchar)` (`split.c:743`). The reference's buffer holds
            // a sentinel — `*eob = eolchar` (`split.c:739`) — so a separator that is the
            // last byte of a piece is still found at `eob - 1` and not taken for the
            // sentinel; `found` is what keeps the two apart here.
            let (to, found) = match find_byte(&c[bp..], a.eol) {
                Some(p) => (bp + p + 1, true),
                None => (c.len(), false),
            };
            bp = to;
            if !found {
                // `bp == eob` (`split.c:744-752`): the piece ends in the middle of a line,
                // which belongs to the file being filled — never written as zero bytes.
                if c.len() > bp_out {
                    let s = out.cwrite(io, ctx, fresh, &c[bp_out..]);
                    if s != Step::Next {
                        return s;
                    }
                    fresh = false;
                }
                break;
            }
            // `++n >= n_lines` (`split.c:756`): the count is only taken at a separator.
            counted += 1;
            if counted >= a.n_units {
                // A file is full at a separator: this region is all of it (`split.c:755-762`).
                let s = out.cwrite(io, ctx, fresh, &c[bp_out..bp]);
                if s != Step::Next {
                    return s;
                }
                bp_out = bp;
                fresh = true;
                counted = 0;
            }
        }
    }
}

/// `-b N`: `bytes_split` (`split.c:441-501`). A file holds exactly `N` bytes; the last
/// one may be short, and no empty file is written for an input that ends on a boundary
/// (`split.c:494-497`).
fn strat_bytes(
    a: &crate::args::SplitArgs,
    src: &mut Bytes,
    out: &mut Out,
    io: &mut StageIo,
    ctx: &RunCtx,
) -> Step {
    // The bytes still to write in the file being filled: GNU's `left_in_split`.
    let mut remaining = a.n_units;
    loop {
        if ctx.cancelled() {
            return Step::Stop;
        }
        let c = match src.next_borrowed(PIECE) {
            Err(e) => return report_read_error(io, &a.input, &e),
            Ok(None) => return Step::Next,
            Ok(Some(c)) => c,
        };
        let mut i = 0;
        while i < c.len() {
            let take = remaining.min((c.len() - i) as u64) as usize;
            let s = out.cwrite(io, ctx, remaining == a.n_units, &c[i..(i + take)]);
            if s != Step::Next {
                return s;
            }
            remaining -= take as u64;
            if remaining == 0 {
                remaining = a.n_units;
            }
            i += take;
        }
    }
}

/// The size of the input, for the strategies that need it before reading it: a regular
/// file's size comes from its metadata (`input_file_size`, `split.c:315-356`), anything
/// else is copied to a temporary file and its length is the copy (`copy_to_tmpfile`,
/// `split.c:279-307`).
///
/// A `stat` gives the length of the file, which is the size of the input only if its
/// descriptor stands at the start. A file named by an operand is opened by the core at 0,
/// so it does; an inherited standard input need not be — `{ read -r x; split -n 3; } < f`
/// leaves the descriptor 3 bytes into a file 20 bytes long — and the reference sizes such
/// an input by what its descriptor can still give (`size + (end - cur)`, `split.c:337-345`,
/// where `cur` is where its own descriptor has got to). The core's input API gives an
/// `Input` no position and no seek (04 §5), so this applet cannot ask where the input
/// stands; what it can do is what the reference does for every input it cannot size by
/// `stat`: read it and count, which is right in whatever state the descriptor is in.
fn input_size(
    src: &mut Bytes,
    meta: Option<FileMeta>,
    ctx: &RunCtx,
    from_stdin: bool,
) -> Result<u64, io::Error> {
    match stat_size(meta, from_stdin) {
        Some(size) => Ok(size),
        None => copy_to_tmpfile(src, ctx),
    }
}

/// What the file system says an input's size is, where saying so is correct: a regular file
/// this run opened itself. `None` for an inherited input, whose descriptor may stand
/// anywhere in the file, and for anything a `stat` does not size (`split.c:337-345`).
fn stat_size(meta: Option<FileMeta>, from_stdin: bool) -> Option<u64> {
    if from_stdin {
        return None;
    }
    let m = meta?;
    (m.kind == FileKind::File).then_some(m.size)
}

/// A size the input did not answer, as `main` says it (`split.c:1640-1642`): every failure
/// of `input_file_size`, its read, its copy or its seek, is reported this way.
fn report_size_error(io: &mut StageIo, name: &OsString, e: &io::Error) -> Step {
    io.err_record(ErrRecord::new(
        crate::Split::META.name,
        format!(
            "{q}: cannot determine file size: {s}",
            q = quote_name(name.as_os_str(), QuoteStyle::ShellEscape),
            s = error_text(e)
        ),
    ));
    Step::Fail
}

/// `-C N`: `line_bytes_split` (`split.c:773-870`), in the reference's own shape. The input
/// is read a buffer at a time, and each output file is filled by searching *backwards*
/// from the room that is left (`memrchr`, `split.c:795-805`) — so a file costs one search
/// however many lines it holds, which is what keeps this linear in the input rather than in
/// its lines. A line that does not fit in what is left of the file moves to the next one
/// (`split.c:795-805`, the reason `-C 5` on `ab\ncdef…` starts a new file after `ab\n`
/// rather than filling it); a line longer than a buffer is carried in `hold` from one buffer
/// to the next (`split.c:843-855`), and a line longer than `N` is cut at `N` bytes. The
/// last line of the input, when it has no terminator, is written as it stands
/// (`split.c:866-868`: `-C 3` on `3\n4` gives `3\n` and `4`, measured against GNU 9.4).
fn strat_line_bytes(
    a: &crate::args::SplitArgs,
    src: &mut Bytes,
    out: &mut Out,
    io: &mut StageIo,
    ctx: &RunCtx,
) -> Step {
    // `n_out`, `split_line` and `hold` of the reference: how much of the file being filled
    // is written, whether a line ended in it, and the bytes of a line that runs past the
    // end of a buffer.
    let n_bytes = a.n_units;
    let mut hold: Vec<u8> = Vec::new();
    let mut n_out: u64 = 0;
    let mut split_line = false;
    loop {
        if ctx.cancelled() {
            return Step::Stop;
        }
        let buf = match src.next_borrowed(PIECE) {
            Err(e) => return report_read_error(io, &a.input, &e),
            Ok(None) => break,
            Ok(Some(c)) => c,
        };
        // `sob` and `n_left` (`split.c:787-788`): the part of the buffer not placed yet.
        let mut sob = 0usize;
        let mut n_left = buf.len();
        while n_left > 0 {
            // `eoc` is the reference's pointer to the end of this file's last byte; it is
            // only ever tested for being there, so it is a flag here.
            let mut split_rest: u64 = 0;
            let mut eoc = false;
            let room = n_bytes
                .saturating_sub(n_out)
                .saturating_sub(hold.len() as u64);
            let eol = if room <= n_left as u64 {
                split_rest = room;
                eoc = true;
                // Have enough for the file: look for the last line end in the room left.
                memchr::memrchr(a.eol, &buf[sob..(sob + room as usize)]).map(|k| sob + k)
            } else {
                // Not enough in this buffer: look for the last line end in what there is.
                memchr::memrchr(a.eol, &buf[sob..(sob + n_left)]).map(|k| sob + k)
            };
            // Output the held line if it can go in a file now (`split.c:807-817`): never
            // into a file that has nothing in it yet, unless there is no line end to fill
            // the file up to.
            if !hold.is_empty() && (eol.is_some() || n_out == 0) {
                let s = out.cwrite(io, ctx, n_out == 0, &hold[..]);
                if s != Step::Next {
                    return s;
                }
                n_out += hold.len() as u64;
                // A line longer than a buffer made `hold` that long; the reference shrinks
                // it back (`split.c:814-815`), so the run does not keep a line's worth.
                hold.clear();
                if hold.capacity() > PIECE {
                    hold = Vec::new();
                }
            }
            // Output up to and including that line end (`split.c:818-830`).
            if let Some(e) = eol {
                split_line = true;
                let n_write = e - sob + 1;
                let s = out.cwrite(io, ctx, n_out == 0, &buf[sob..(sob + n_write)]);
                if s != Step::Next {
                    return s;
                }
                n_out += n_write as u64;
                n_left -= n_write;
                sob += n_write;
                if eoc {
                    split_rest -= n_write as u64;
                }
            }
            // Output to the end of the file or of the buffer (`split.c:831-842`).
            if n_left > 0 && !split_line {
                let n_write = if eoc { split_rest as usize } else { n_left };
                let s = out.cwrite(io, ctx, n_out == 0, &buf[sob..(sob + n_write)]);
                if s != Step::Next {
                    return s;
                }
                n_out += n_write as u64;
                n_left -= n_write;
                sob += n_write;
                if eoc {
                    split_rest -= n_write as u64;
                }
            }
            // Keep what is left of the line for the next file (`split.c:843-855`).
            if (eoc && split_rest > 0) || (!eoc && n_left > 0) {
                let n_buf = if eoc { split_rest as usize } else { n_left };
                hold.extend_from_slice(&buf[sob..(sob + n_buf)]);
                n_left -= n_buf;
                sob += n_buf;
            }
            // A file is full: the next write opens one (`split.c:856-861`).
            if eoc {
                n_out = 0;
                split_line = false;
            }
        }
    }
    // What a last line with no terminator left behind (`split.c:866-868`).
    if !hold.is_empty() {
        let s = out.cwrite(io, ctx, n_out == 0, &hold[..]);
        if s != Step::Next {
            return s;
        }
    }
    Step::Next
}

/// `-n N`: `bytes_split` at the sizes `main` works out for `type_chunk_bytes`
/// (`split.c:1666-1672`; the function itself is 648-723). The input is cut into `N`
/// pieces of `size/N` bytes, the first `size%N` of them one byte longer; when the input
/// ends early the remaining pieces are empty files, which `-e` elides
/// (`split.c:715-719`: "Ensure NUMBER files are created").
fn strat_chunk_bytes(
    a: &crate::args::SplitArgs,
    src: &mut Bytes,
    out: &mut Out,
    io: &mut StageIo,
    ctx: &RunCtx,
    size: u64,
) -> Step {
    let n = a.n_units;
    let q = size / n;
    let rem = size % n;
    for i in 0..n {
        if ctx.cancelled() {
            return Step::Stop;
        }
        let want = q + (if i < rem { 1 } else { 0 });
        let mut wrote = 0;
        while wrote < want {
            let c = match src.next_borrowed(PIECE.min((want - wrote) as usize)) {
                Err(e) => return report_read_error(io, &a.input, &e),
                Ok(None) => break,
                Ok(Some(c)) => c,
            };
            let s = out.cwrite(io, ctx, wrote == 0, c);
            if s != Step::Next {
                return s;
            }
            wrote += c.len() as u64;
        }
        // A chunk with no bytes still makes an empty file, which `-e` elides: with
        // `-n NUMBER` larger than the input's size, `chunk_bytes` calls `cwrite` with a
        // zero-length piece for every chunk after the input ends
        // (`split.c:715-719`, "Ensure NUMBER files are created").
        if want == 0 || wrote < want {
            if wrote == 0 {
                let s = out.cwrite(io, ctx, true, &[]);
                if s != Step::Next {
                    return s;
                }
            }
            // Every later chunk is empty too. With `-e` an empty chunk does nothing at all
            // (`cwrite`'s first lines), so the reference's remaining iterations are no-ops
            // and this one stops: the same files, the same exit, and `-e -n 10¹⁹` does not
            // turn 10¹⁹ no-ops into half a minute (measured on 9.4: `-e -n 1000000` on a
            // 4-byte file answers at once with the four one-byte files). Without `-e` the
            // loop is what creates the empty files, and it runs to chunk `N`, as the
            // reference's does: `split -n 1000000000` on a 4-byte file makes a billion
            // empty files there too (NOTES.md, and `fuzz/fuzz_targets/args_clamp.rs`
            // bounds the harness for the same reason).
            if !out.elide {
                for _j in (i + 1)..n {
                    let s = out.cwrite(io, ctx, true, &[]);
                    if s != Step::Next {
                        return s;
                    }
                }
            }
            return Step::Next;
        }
    }
    Step::Next
}

/// `-n K/N`: `bytes_chunk_extract` (`split.c:1265-1300`). The input is cut as `-n N` is,
/// and only chunk `K` is written — to standard output, which is what the reference
/// writes with `STDOUT_FILENO` — while the bytes before it are only skipped over
/// (`split.c:1281-1284`), never written.
fn strat_extract(
    a: &crate::args::SplitArgs,
    src: &mut Bytes,
    io: &mut StageIo,
    _ctx: &RunCtx,
    size: u64,
) -> Step {
    let n = a.n_units;
    // `K` is the reference's 1-based chunk number (`split.c:1456-1462`), so the 0-based
    // index of the chunk to extract is one below it.
    let kk = a.k_units - 1;
    let q = size / n;
    let rem = size % n;
    let start = q * kk + rem.min(kk);
    let want = q + (if kk < rem { 1 } else { 0 });
    if let Err(e) = src.skip(start) {
        return report_read_error(io, &a.input, &e);
    }
    let mut wrote = 0;
    while wrote < want {
        let c = match src.next_borrowed(PIECE.min((want - wrote) as usize)) {
            Err(e) => return report_read_error(io, &a.input, &e),
            Ok(None) => break,
            Ok(Some(c)) => c,
        };
        if io.out().bytes(c) == Flow::Stop {
            return Step::Stop;
        }
        wrote += c.len() as u64;
    }
    if io.out().flush() == Flow::Stop {
        return Step::Stop;
    }
    Step::Next
}

/// `-n r/N`: `lines_rr` (`split.c:1132-1270`). The lines go to the files in turn; the
/// names are generated in that same order, and a file reached again is reopened in
/// append mode, which is what the reference's descriptor rotation does (`split.c:748-752`,
/// 1163-1183). The files are kept open while the run lasts — that is what `ofile_open`
/// returns to `lines_rr` — and only given back when the system has no descriptor for the
/// next one (`split.c:1090-1140`), after which each file is opened for the line it gets.
/// A line longer than the reference's block size is written whole: `lines_rr` puts no limit
/// on a file's size, only on what a line holds.
fn strat_rr(
    a: &crate::args::SplitArgs,
    ln: &mut Lines,
    out: &mut Out,
    io: &mut StageIo,
    ctx: &RunCtx,
) -> Step {
    let n = a.n_units;
    // The names first, as `lines_rr` takes them, and only then the input: a run whose
    // names run out has written nothing (`names_ahead`).
    if let Err(s) = out.names_ahead(io, &a.suffix, n) {
        return s;
    }
    // The table `lines_rr`'s `files` (`split.c:1146-1182`). The names come as GNU
    // generates them, up to the one the rotation has reached.
    let mut files: Vec<RRFile> = Vec::new();
    // `file_limit`: once a descriptor has been refused, every file is opened for the lines
    // it gets and given back again (`split.c:1229`, 1247-1253).
    let mut file_limit = false;
    let mut seen = 0u64;
    loop {
        if ctx.cancelled() {
            return Step::Stop;
        }
        let span = match ln.scan_line() {
            Err(e) => return report_read_error(io, &a.input, &e),
            Ok(v) => v,
        };
        let span = match span {
            None => break,
            Some(s) => s,
        };
        let i = (seen % n) as usize;
        while files.len() <= i {
            match out.name_next(io) {
                Err(s) => return s,
                Ok(name) => files.push(RRFile {
                    name,
                    h: None,
                    buf: Vec::new(),
                    append: false,
                }),
            }
        }
        // `ofile_open`: the file stays open, so a line costs no `open (2)`; the answer
        // says whether the system is short of descriptors.
        if files[i].h.is_none() {
            match open_rr(io, ctx, out, &mut files, i) {
                Err(s) => return s,
                Ok(limit) => file_limit |= limit,
            }
        }
        // `fwrite` into the file's buffer, which is handed to the file when it is full
        // (`split.c:1226-1240`).
        let s = write_rr(io, &mut files[i], ln.get(span));
        if s != Step::Next {
            return s;
        }
        if file_limit {
            let s = close_rr(io, &mut files[i]);
            if s != Step::Next {
                return s;
            }
        }
        ln.commit(span.to);
        seen += 1;
    }
    // The files this run opened are closed one by one, which is what `closeout` does for
    // each of them (`split.c:1288-1299`).
    for f in files.iter_mut() {
        let s = close_rr(io, f);
        if s != Step::Next {
            return s;
        }
    }
    // `Ensure NUMBER files are created` (`split.c:1270-1287`): the files that got no line
    // are still there, empty, unless `-e` says otherwise. Under `-e` there is nothing left
    // to do at all, so the loop is not run — see `strat_chunk_bytes` for the same case.
    if !out.elide {
        for _j in files.len() as u64..n {
            let s = out.cwrite(io, ctx, true, &[]);
            if s != Step::Next {
                return s;
            }
        }
    }
    Step::Next
}

/// One of the round robin's files, as `lines_rr` keeps its `files[]`: the name
/// (`of_name`), the open file (`ofile`, `ofd >= 0`) or the reason it is not open,
/// `OFD_NEW` before its first line and `OFD_APPEND` after its descriptor was given back.
struct RRFile {
    name: OsString,
    /// The file, while it is open.
    h: Option<WriteHandle>,
    /// The lines for this file that have not reached it: what the reference's stdio buffer
    /// is, and the reason a line costs no `write (2)`. It is emptied when the descriptor
    /// is given back, so a run under descriptor pressure holds nothing.
    buf: Vec<u8>,
    /// `OFD_APPEND`: the file has been written, so it is reopened in append mode.
    append: bool,
}

/// A file's buffer is handed to the file when it holds this much, as stdio's is; it grows
/// past it for a single line longer than that, which is what the reference's `fwrite` of a
/// whole line does too.
const RR_BUF: usize = 8 * 1024;

/// `fwrite (bp, to_write, 1, files[i_file].ofile)` (`split.c:1236-1240`).
fn write_rr(io: &mut StageIo, f: &mut RRFile, data: &[u8]) -> Step {
    f.buf.extend_from_slice(data);
    if f.buf.len() < RR_BUF {
        return Step::Next;
    }
    flush_rr(io, f)
}

/// What stdio does when it hands a buffer to the file; a failure is answered against the
/// file's name, as `cwrite`'s is (`split.c:393-398`).
fn flush_rr(io: &mut StageIo, f: &mut RRFile) -> Step {
    if f.buf.is_empty() {
        return Step::Next;
    }
    let mut failed = false;
    if let Some(h) = &mut f.h
        && let Err(e) = h.write_all(&f.buf)
    {
        io.soft_error(Path::new(&f.name), &e);
        failed = true;
    }
    f.buf.clear();
    if failed {
        f.h = None;
        return Step::Fail;
    }
    Step::Next
}

/// The end of a file: its buffer to the file, and the descriptor given back — `fclose`
/// followed by `closeout` (`split.c:401-415`, 1247-1253). The file is marked `append`, so
/// a later line to it finds the bytes already written.
fn close_rr(io: &mut StageIo, f: &mut RRFile) -> Step {
    let s = flush_rr(io, f);
    if let Some(mut h) = f.h.take()
        && let Err(e) = h.flush()
    {
        io.soft_error(Path::new(&f.name), &e);
        return Step::Fail;
    }
    f.append = true;
    f.buf = Vec::new();
    s
}

/// `ofile_open` (`split.c:1075-1146`): the round robin's open of file `i`, trying again
/// after taking a descriptor back from another of this run's files, which is reopened in
/// append mode when its line comes. The answer is the reference's: whether the system
/// refused a descriptor, after which every file is opened for the lines it gets.
fn open_rr(
    io: &mut StageIo,
    ctx: &RunCtx,
    out: &mut Out,
    files: &mut [RRFile],
    i: usize,
) -> Result<bool, Step> {
    let mut limit = false;
    // `Another process could have opened a file in between the calls to close and open, so
    // we should keep trying until open succeeds or we've closed all of our files.`
    loop {
        let name = files[i].name.clone();
        let reuse = files[i].append;
        match create_open(ctx, &name, reuse) {
            Ok(h) => {
                // The first open is `create`, which looks at the name it is about to cut up
                // (`split.c:1080`); a reopen does not (`split.c:1100-1103`).
                let h = if reuse {
                    h
                } else {
                    finish_open(io, h, &name, &out.in_ident)?
                };
                files[i].h = Some(h);
                return Ok(limit);
            }
            Err(e) => {
                if !is_fd_limit(&e) {
                    // `error (EXIT_FAILURE, errno, "%s", quotef (files[i_check].of_name))`.
                    io.soft_error(Path::new(&name), &e);
                    return Err(Step::Fail);
                }
                limit = true;
                // `Search backwards for an open file to close` (`split.c:1120-1131`).
                let mut j = if i > 0 { i - 1 } else { files.len() - 1 };
                while files[j].h.is_none() {
                    j = if j > 0 { j - 1 } else { files.len() - 1 };
                    if j == i {
                        // `No more open files to close, exit with E[NM]FILE.`
                        io.soft_error(Path::new(&name), &e);
                        return Err(Step::Fail);
                    }
                }
                let s = close_rr(io, &mut files[j]);
                if s != Step::Next {
                    return Err(s);
                }
            }
        }
    }
}

/// The two errors of a system with no descriptor to give, which `ofile_open` recovers from
/// (`split.c:1088`).
fn is_fd_limit(e: &io::Error) -> bool {
    match e.raw_os_error() {
        Some(c) => c == super::platform::EMFILE || c == super::platform::ENFILE,
        None => false,
    }
}

/// `-n r/K/N`: the same rotation with the `K` field set (`split.c:1212-1225`): the lines
/// congruent to `K` modulo `N` go to standard output, and no file is created at all. Like
/// `lines_rr` it walks the separators in the buffer as it was read (`split.c:1196-1210`),
/// which is why a line that runs to the end of a buffer is written in parts and is not
/// counted until its separator is found (`split.c:1223-1224`).
fn strat_rr_extract(
    a: &crate::args::SplitArgs,
    src: &mut Bytes,
    io: &mut StageIo,
    ctx: &RunCtx,
) -> Step {
    let n = a.n_units;
    // `K` is 1-based: the first line of the rotation is number 1, and `line_no` counts them
    // and wraps at `n` (`split.c:1163-1166`, 1223-1224).
    let k = a.k_units;
    let mut line_no: u64 = 1;
    // What is selected and has not reached standard output yet: the reference's `fwrite` to
    // `stdout` is buffered too (`split.c:1219-1222`).
    let mut hold: Vec<u8> = Vec::new();
    loop {
        if ctx.cancelled() {
            return Step::Stop;
        }
        let buf = match src.next_borrowed(PIECE) {
            Err(e) => return report_read_error(io, &a.input, &e),
            Ok(None) => break,
            Ok(Some(c)) => c,
        };
        // `bp` walks the buffer (`split.c:1196-1210`, 1266): a line that reaches the end of
        // it is written there and then, and is not counted as a line until its separator is
        // found.
        let mut bp = 0usize;
        while bp < buf.len() {
            let (end, found) = match memchr::memchr(a.eol, &buf[bp..]) {
                Some(p) => (bp + p + 1, true),
                None => (buf.len(), false),
            };
            if line_no == k {
                hold.extend_from_slice(&buf[bp..end]);
                if hold.len() >= PIECE {
                    if io.out().bytes(&hold[..]) == Flow::Stop {
                        return Step::Stop;
                    }
                    hold.clear();
                }
            }
            if found {
                line_no = if line_no == n { 1 } else { line_no + 1 };
            }
            bp = end;
        }
    }
    if !hold.is_empty() && io.out().bytes(&hold[..]) == Flow::Stop {
        return Step::Stop;
    }
    if io.out().flush() == Flow::Stop {
        return Step::Stop;
    }
    Step::Next
}

/// `-n l/N`: `lines_chunk_split` (`split.c:882-1005`), which moves the end of a chunk to
/// the first line end at or after it (`split.c:942-951`). A chunk is therefore at least its
/// nominal size and can be longer; one whose lines were all taken by the previous chunk is
/// written empty (`split.c:969-990`), which `-e` elides.
fn strat_line_chunks(
    a: &crate::args::SplitArgs,
    ln: &mut Lines,
    out: &mut Out,
    io: &mut StageIo,
    ctx: &RunCtx,
    size: u64,
) -> Step {
    let n = a.n_units;
    let q = size / n;
    let rem = size % n;
    // `chunk_size`, `rem_bytes` and `chunk_end` (`split.c:887-890`, advanced at 981-982):
    // the first `rem` chunks are a byte longer, and the last chunk ends with the input.
    let mut cursor = 0;
    for i in 0..n {
        if ctx.cancelled() {
            return Step::Stop;
        }
        let target = q * (i + 1) + rem.min(i + 1);
        // The chunk the way `lines_chunk_split` cuts it (`split.c:942-963`): the bytes up
        // to its nominal end, then up to the first line end at or after that. Nothing
        // before the nominal end needs a line boundary, so the lines are never walked and
        // the whole chunk costs one search.
        let mut started = false;
        if ln.at() < target {
            loop {
                let span = match ln.scan_to(target - 1) {
                    Err(e) => return report_read_error(io, &a.input, &e),
                    Ok(v) => v,
                };
                let span = match span {
                    None => break,
                    Some(s) => s,
                };
                let s = out.cwrite(io, ctx, !started, ln.get(span));
                if s != Step::Next {
                    return s;
                }
                started = true;
                cursor = span.to;
                ln.commit(span.to);
            }
            let end = match ln.line_end_at(target - 1) {
                Err(e) => return report_read_error(io, &a.input, &e),
                Ok(v) => v,
            };
            if end > ln.at() {
                let span = Span {
                    from: ln.at(),
                    to: end,
                };
                let s = out.cwrite(io, ctx, !started, ln.get(span));
                if s != Step::Next {
                    return s;
                }
                started = true;
                cursor = span.to;
                ln.commit(span.to);
            }
        }
        if !started {
            // The chunk got no line: an empty file, which `-e` elides
            // (`split.c:983-987`).
            let s = out.cwrite(io, ctx, true, &[]);
            if s != Step::Next {
                return s;
            }
            // A chunk that got nothing from an input that is fully read means every later
            // chunk gets nothing either; with `-e` that is nothing at all, so the loop
            // stops. See `strat_chunk_bytes` for the same case.
            if cursor >= size && out.elide {
                return Step::Next;
            }
        }
    }
    Step::Next
}

/// `-n l/K/N`: that split, with only chunk `K` written, to standard output. The reference
/// seeks to the byte before chunk `K` when the input allows it (`split.c:895-914`) and
/// writes only when the chunk number is `K` (`split.c:954-961`); the bytes before it are of
/// no use either way, and reading past them is what an unseekable input leaves.
fn strat_line_extract(
    a: &crate::args::SplitArgs,
    ln: &mut Lines,
    io: &mut StageIo,
    ctx: &RunCtx,
    size: u64,
) -> Step {
    let n = a.n_units;
    // `K` is 1-based: the chunks before the one to write are `k - 1` (`split.c:885`, 895).
    let k = a.k_units - 1;
    let q = size / n;
    let rem = size % n;
    // The bytes of the chunks before `K` are read and dropped; the reference skips to them
    // with a seek when it can (`split.c:895-914`).
    for i in 0..n {
        if ctx.cancelled() {
            return Step::Stop;
        }
        let target = q * (i + 1) + rem.min(i + 1);
        let want = i == k;
        // The chunk is cut as `strat_line_chunks` cuts one — to its nominal end and then
        // to the first line end after it — and only chunk `K`'s parts are written out.
        if ln.at() < target {
            loop {
                let span = match ln.scan_to(target - 1) {
                    Err(e) => return report_read_error(io, &a.input, &e),
                    Ok(v) => v,
                };
                let span = match span {
                    None => break,
                    Some(s) => s,
                };
                if want && io.out().bytes(ln.get(span)) == Flow::Stop {
                    return Step::Stop;
                }
                ln.commit(span.to);
            }
            let end = match ln.line_end_at(target - 1) {
                Err(e) => return report_read_error(io, &a.input, &e),
                Ok(v) => v,
            };
            if end > ln.at() {
                let span = Span {
                    from: ln.at(),
                    to: end,
                };
                if want && io.out().bytes(ln.get(span)) == Flow::Stop {
                    return Step::Stop;
                }
                ln.commit(span.to);
            }
            if ln.exhausted() {
                // The input ended before this chunk's end, so no later chunk has anything
                // either: the reference's loop over the input ends there too
                // (`split.c:916`, `932-933`).
                return Step::Next;
            }
        }
        if i == k {
            // Chunk `K` is the last thing this mode writes: the chunks after it are empty,
            // and reading the rest of the input to find that out is what hung
            // `-n l/1/9999999999`. The reference returns at the end of chunk `K`
            // (`split.c:979-980`), and writes nothing for the chunks after it.
            break;
        }
    }
    if io.out().flush() == Flow::Stop {
        return Step::Stop;
    }
    Step::Next
}

/// The generator for this invocation's suffix. The parameters are the core's `SuffixGen`
/// ones, which the argument layer collected exactly (`split.c:1481-1521`); a start value
/// the alphabet cannot hold is reported with the core's message, which is the reference's
/// (`split.c:1512-1518`).
fn make_gen(a: &crate::args::SplitArgs) -> Result<SuffixGen, String> {
    // The parameters are the core's, and an absent start value stays absent. The start
    // value is borrowed by the generator, so it is named here rather than mapped.
    let mut start: Option<&str> = None;
    if let Some(s) = &a.suffix.start {
        start = Some(s.as_str());
    }
    // A suffix longer than any name can be is asked of the generator at `NAME_CAP` instead
    // (see the constants): the first name is the same characters, shorter, and the open
    // refuses it either way. Above `SPELL_MAX` the reference's own allocation fails, and
    // that answer — `memory exhausted` — is left to the core.
    let length = match a.suffix.length {
        Some(l) if l > NAME_CAP && l <= SPELL_MAX => Some(NAME_CAP),
        l => l,
    };
    match SuffixGen::new(a.suffix.alphabet, length, start) {
        Ok(g) => Ok(g),
        Err(e) => Err(e.to_string()),
    }
}

/// `split`: cut the input into files (spec card §7).
pub fn run(
    a: &crate::args::SplitArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // `--help`/`--version` print and succeed: glibc exits from its option loop, so nothing
    // is opened and no record is made. The text is ours — see NOTES.md.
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

    // The one operand that is read: no operand, or `-`, is the stage input (04 §4), and a
    // file operand is opened and authorized here (04 §10). GNU opens `INPUT` before
    // anything else and dies there: `cannot open %s for reading` (`split.c:1026-1031`).
    let files = if a.input == "-" {
        Vec::new()
    } else {
        vec![a.input.clone()]
    };
    let mut op = match io.open_operands(ctx, &files).next() {
        Some(Ok(o)) => o,
        Some(Err(e)) => {
            io.err_record(ErrRecord::new(
                crate::Split::META.name,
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
    // The input's identity, for `create`'s same-inode test (`split.c:324-326`), and its
    // size where the file system gives one — which it does only for a file this run opened
    // (`input_size`).
    let in_meta = op.input.meta();
    let from_stdin = op.is_stdin();
    let in_ident = match &in_meta {
        None => None,
        Some(m) => m.identity(),
    };
    // A name longer than any supported file system accepts (`-a 300`, say) is not treated
    // here: it is asked for at the first file, where the reference asks the operating
    // system and is told `File name too long` (`create`, `split.c:301-311`, reported by
    // its `error (EXIT_FAILURE, errno, "%s", quotef (outfile))`); `create_out` answers the
    // same way, and a run that names no file never pays for it — which is what makes
    // `split -a 300 </dev/null` exit 0 (measured).
    let sgen = match make_gen(a) {
        Err(msg) => {
            io.err_record(ErrRecord::new(crate::Split::META.name, msg));
            return Ok(io.status());
        }
        Ok(g) => g,
    };
    // The files this run writes, and the input as pieces.
    let mut out = Out {
        prefix: a.prefix.clone(),
        additional: match &a.suffix.additional {
            None => OsString::new(),
            Some(s) => s.clone(),
        },
        suffix: sgen,
        verbose: a.verbose,
        elide: a.elide,
        in_ident,
        cur_name: OsString::new(),
        cur: None,
        buf: Vec::new(),
    };
    let mut src = Bytes {
        chunks: op.input.chunks(),
        buf: Vec::new(),
        tmp: None,
        pos: 0,
        at: 0,
        eof: false,
    };

    // The strategy: the reference's own dispatch (`split.c:1017-1023`).
    let mut stop = Step::Next;
    if a.strat == crate::args::Strat::Lines {
        stop = strat_lines(a, &mut src, &mut out, io, ctx);
    } else if a.strat == crate::args::Strat::Bytes {
        stop = strat_bytes(a, &mut src, &mut out, io, ctx);
    } else if a.strat == crate::args::Strat::LineBytes {
        stop = strat_line_bytes(a, &mut src, &mut out, io, ctx);
    } else if a.strat == crate::args::Strat::Number {
        match a.number {
            crate::args::NumberType::Chunks => {
                let size = match input_size(&mut src, in_meta, ctx, from_stdin) {
                    Err(e) => {
                        stop = report_size_error(io, &a.input, &e);
                        0
                    }
                    Ok(v) => v,
                };
                if stop == Step::Next {
                    stop = strat_chunk_bytes(a, &mut src, &mut out, io, ctx, size);
                }
            }
            crate::args::NumberType::LineChunks => {
                let size = match input_size(&mut src, in_meta, ctx, from_stdin) {
                    Err(e) => {
                        stop = report_size_error(io, &a.input, &e);
                        0
                    }
                    Ok(v) => v,
                };
                let mut ln = Lines::new(src, a.eol);
                if stop == Step::Next {
                    stop = strat_line_chunks(a, &mut ln, &mut out, io, ctx, size);
                }
            }
            crate::args::NumberType::KthChunks => {
                let size = match input_size(&mut src, in_meta, ctx, from_stdin) {
                    Err(e) => {
                        stop = report_size_error(io, &a.input, &e);
                        0
                    }
                    Ok(v) => v,
                };
                if stop == Step::Next {
                    stop = strat_extract(a, &mut src, io, ctx, size);
                }
            }
            crate::args::NumberType::KthLineChunks => {
                let size = match input_size(&mut src, in_meta, ctx, from_stdin) {
                    Err(e) => {
                        stop = report_size_error(io, &a.input, &e);
                        0
                    }
                    Ok(v) => v,
                };
                let mut ln = Lines::new(src, a.eol);
                if stop == Step::Next {
                    stop = strat_line_extract(a, &mut ln, io, ctx, size);
                }
            }
            crate::args::NumberType::RoundRobin => {
                let mut ln = Lines::new(src, a.eol);
                stop = strat_rr(a, &mut ln, &mut out, io, ctx);
            }
            crate::args::NumberType::KthRoundRobin => {
                stop = strat_rr_extract(a, &mut src, io, ctx);
            }
        }
    } else {
        stop = strat_lines(a, &mut src, &mut out, io, ctx);
    }
    // The file being filled is flushed last, as `closeout` does (`split.c:401-415`); a
    // failure there is answered against its name, and the run ends failed. A closed
    // output ends quietly (04 §4).
    let s = out.close(io);
    if stop == Step::Stop || s == Step::Stop {
        return Ok(Status::OK);
    }
    Ok(io.status())
}

// -----------------------------------------------------------------------------
// G3: the strategies and the error exits, in process (05 §G3)
// -----------------------------------------------------------------------------

/// Every expectation below is the reference's, measured on GNU coreutils 9.4 in the
/// reference image with `cargo xtask gnu-run split -- <args>` (and `docker run …
/// gvnix-gnu-ref sh`, for the cases that need a shell to set the input up), in an
/// otherwise empty directory; `cat -A` was used to read the pieces back, which is how a
/// piece that ends without a terminator is told from one that ends with one. The
/// `===== <command> =====` header of each case names the run it was taken from.
#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    // The inputs, each one named as in the measured transcript.
    const NUM10: &[u8] = b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"; // 21 bytes
    const WORDS: &[u8] = b"aa\nbbb\ncccc\nddd\neeeeee\n"; // 23 bytes
    const LONG10: &[u8] = b"abcdefghij\n"; // 11 bytes, one line
    const COLONS: &[u8] = b"a:b:c:d:e:f:"; // 12 bytes, `-t :` records
    const NOEOF: &[u8] = b"a\nb\nc\nd\ne"; // 9 bytes, no terminator on the last line
    const THREE: &[u8] = b"1\n2\n3\n"; // 6 bytes
    const TWO: &[u8] = b"1\n2\n"; // 4 bytes

    /// `seq 1 30`: 30 lines, enough to use up an `-a 1` alphabet (26 names).
    fn num30() -> Vec<u8> {
        let mut v = Vec::new();
        for n in 1..=30u32 {
            v.extend(format!("{n}\n").as_bytes());
        }
        v
    }

    /// A scratch directory, one per test (`cargo test` runs them in parallel), with a
    /// `Drop` guard, so the gate's `note: tests left N entries in TMPDIR` never names
    /// `split` (`applets/rm/src/run.rs`'s `Scratch` is the model). Every file an in-
    /// process run writes goes under here; the inputs sit in its `in/` subdirectory, so
    /// the pieces a run creates are the only entries left at its top.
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

        /// The path to use as an output prefix, as an argument.
        fn prefix(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        /// The pieces the run left at the top of the scratch directory, by name, as
        /// `(name, bytes)`. A name the run could not create is not here, which is what
        /// makes a failed run's answer checkable too.
        fn pieces(&self) -> Vec<(String, Vec<u8>)> {
            let mut v: Vec<(String, Vec<u8>)> = Vec::new();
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
        let d = std::env::temp_dir().join(format!("gvnix-split-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("mkdir");
        Scratch(d)
    }

    /// A path as an argument: every scratch path here is plain ASCII.
    fn arg(p: &std::path::Path) -> &str {
        p.to_str().expect("a utf-8 scratch path")
    }

    fn text(b: &[u8]) -> String {
        String::from_utf8_lossy(b).to_string()
    }

    /// A run that succeeded: exit 0, nothing on stderr, and exactly these pieces.
    fn ok_run(out: &gvnix_applet_api::testing::RunOutput, d: &Scratch, pieces: &[(&str, &[u8])]) {
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(out.stderr, b"", "the reference printed nothing on stderr");
        assert_eq!(out.stdout, b"", "the reference printed nothing on stdout");
        assert_eq!(d.pieces(), Scratch::want(pieces), "the pieces");
    }

    /// A run the reference ended in failure: exit 1 and this one diagnostic.
    fn failed_run(out: &gvnix_applet_api::testing::RunOutput, d: &Scratch, msg: &str) {
        assert_eq!(out.code, 1, "stderr: {}", text(&out.stderr));
        assert_eq!(text(&out.stderr), format!("split: {msg}\n"));
        assert_eq!(out.stdout, b"");
        assert_eq!(d.pieces(), Vec::new(), "no piece was written");
    }

    /// `-C NUMBER` (`line_bytes_split`, `split.c:548-660`): a file holds at most NUMBER
    /// bytes, and the cut is moved to a line end where one is reachable.
    ///
    /// `===== split -C 5 WORDS =====`: `aa\n`, `bbb\n`, `cccc\n`, `ddd\n`, `eeeee`, `e\n`
    /// — the last line does not fit in the 5 bytes left after `eeeee` was written, so it
    /// starts the next file whole.
    #[test]
    fn line_bytes_cuts_at_a_line_end_when_the_next_line_does_not_fit() {
        let d = scratch("C-words");
        let inp = d.file("in/WORDS", WORDS);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-C", "5", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[
                ("paa", b"aa\n"),
                ("pab", b"bbb\n"),
                ("pac", b"cccc\n"),
                ("pad", b"ddd\n"),
                ("pae", b"eeeee"),
                ("paf", b"e\n"),
            ],
        );
    }

    /// A line longer than `-C NUMBER` is cut at NUMBER bytes (`split.c:585-598`, measured
    /// as `===== split -C 4 LONG10 =====`: `abcd`, `efgh`, `ij\n`).
    #[test]
    fn line_bytes_cuts_a_line_longer_than_its_limit() {
        let d = scratch("C-long");
        let inp = d.file("in/LONG10", LONG10);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-C", "4", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[("paa", b"abcd"), ("pab", b"efgh"), ("pac", b"ij\n")],
        );
    }

    /// The last line of the input, when it has no terminator, is counted as though it had
    /// one (`split.c:585-598`; measured as `===== split -C 3 NOEOF =====`, which ends a
    /// file at every line end and leaves the last piece without a terminator).
    #[test]
    fn line_bytes_counts_an_unterminated_last_line_as_terminated() {
        let d = scratch("C-noeof");
        let inp = d.file("in/NOEOF", NOEOF);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-C", "3", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[
                ("paa", b"a\n"),
                ("pab", b"b\n"),
                ("pac", b"c\n"),
                ("pad", b"d\n"),
                ("pae", b"e"),
            ],
        );
    }

    /// `-C` cuts at `-t`'s separator, not at a newline (measured as
    /// `===== split -C 5 -t : COLONS =====`: `a:b:`, `c:d:`, `e:f:`).
    #[test]
    fn line_bytes_cuts_at_the_separator_that_t_sets() {
        let d = scratch("C-sep");
        let inp = d.file("in/COLONS", COLONS);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-C", "5", "-t", ":", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[("paa", b"a:b:"), ("pab", b"c:d:"), ("pac", b"e:f:")],
        );
    }

    /// `-n l/N` (`lines_chunk_split`, `split.c:968-1058`): the end of a chunk moves to
    /// the first line end at or after it, so a chunk is at least its nominal size and may
    /// be longer. Measured as `===== split -n l/3 WORDS =====`.
    #[test]
    fn line_chunks_never_split_a_line() {
        let d = scratch("n-l-words");
        let inp = d.file("in/WORDS", WORDS);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-n", "l/3", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[
                ("paa", b"aa\nbbb\ncccc\n"),
                ("pab", b"ddd\n"),
                ("pac", b"eeeeee\n"),
            ],
        );
    }

    /// A chunk of `-n l/N` that no line reaches is written empty; `-e` elides it. The
    /// input is 6 bytes and `N` is 4, so the fourth chunk has nothing in it
    /// (`split.c:997-1002`; measured as `===== X7: -n l/4 without -e on a 3-line file
    /// =====` and `===== X6: -n l/2 -e on a 3-line file =====`).
    #[test]
    fn line_chunks_write_the_files_they_could_not_fill_empty_unless_e_says_otherwise() {
        let d = scratch("n-l-empty");
        let inp = d.file("in/THREE", THREE);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-n", "l/4", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[
                ("paa", b"1\n"),
                ("pab", b"2\n"),
                ("pac", b"3\n"),
                ("pad", b""),
            ],
        );
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-e", "-n", "l/4", arg(&inp), arg(&d.prefix("q"))],
            b"",
        );
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(
            d.pieces(),
            Scratch::want(&[
                ("paa", b"1\n"),
                ("pab", b"2\n"),
                ("pac", b"3\n"),
                ("pad", b""),
                ("qaa", b"1\n"),
                ("qab", b"2\n"),
                ("qac", b"3\n"),
            ]),
            "the `-e` run left no fourth file"
        );
    }

    /// `-n l/K/N` writes only chunk `K`, to the stage output, and creates no file
    /// (`nl_extract`, `split.c:1302-1360`; measured as `===== split -n l/2/3 WORDS =====`
    /// printing `ddd\n`).
    #[test]
    fn the_kth_line_chunk_goes_to_the_stage_output() {
        let d = scratch("n-l-k");
        let inp = d.file("in/WORDS", WORDS);
        let out = gvnix_applet_api::testing::run::<crate::Split>(&["-n", "l/2/3", arg(&inp)], b"");
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(out.stderr, b"");
        assert_eq!(out.stdout, b"ddd\n");
        assert_eq!(d.pieces(), Vec::new(), "no file is written");
    }

    /// `-n r/N` (`lines_rr`, `split.c:1132-1270`) gives each file every Nth line. The
    /// names are generated in the order the lines are dealt out, and a file reached again
    /// is reopened in append mode, so the run needs no more descriptors than `-n r/40`
    /// with nine available (see the note on `strat_rr`). Measured as
    /// `===== split -n r/3 WORDS =====`.
    #[test]
    fn round_robin_gives_each_file_every_nth_line() {
        let d = scratch("n-r-words");
        let inp = d.file("in/WORDS", WORDS);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-n", "r/3", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[
                ("paa", b"aa\nddd\n"),
                ("pab", b"bbb\neeeeee\n"),
                ("pac", b"cccc\n"),
            ],
        );
    }

    /// The round robin creates the files it got no line for (`split.c:1176-1181`,
    /// "Ensure NUMBER files are created"), and `-e` elides exactly those
    /// (measured as `===== X9: -n r/5 on a 2-line file (no -e) =====` and
    /// `===== Z1: -e -n r/5 on two lines =====`).
    #[test]
    fn round_robin_creates_the_files_it_got_no_line_for() {
        let d = scratch("n-r-empty");
        let inp = d.file("in/TWO", TWO);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-n", "r/5", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[
                ("paa", b"1\n"),
                ("pab", b"2\n"),
                ("pac", b""),
                ("pad", b""),
                ("pae", b""),
            ],
        );
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-e", "-n", "r/5", arg(&inp), arg(&d.prefix("q"))],
            b"",
        );
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(
            d.pieces(),
            Scratch::want(&[
                ("paa", b"1\n"),
                ("pab", b"2\n"),
                ("pac", b""),
                ("pad", b""),
                ("pae", b""),
                ("qaa", b"1\n"),
                ("qab", b"2\n"),
            ]),
            "`-e` left no third, fourth or fifth file"
        );
    }

    /// `-n r/K/N` writes only the lines that would reach file K, to the stage output, and
    /// creates no file (`split.c:1252-1263`; measured as
    /// `===== split -n r/2/3 WORDS =====`).
    #[test]
    fn the_kth_round_robin_chunk_goes_to_the_stage_output() {
        let d = scratch("n-r-k");
        let inp = d.file("in/WORDS", WORDS);
        let out = gvnix_applet_api::testing::run::<crate::Split>(&["-n", "r/2/3", arg(&inp)], b"");
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(out.stderr, b"");
        assert_eq!(out.stdout, b"bbb\neeeeee\n");
        assert_eq!(d.pieces(), Vec::new(), "no file is written");
    }

    /// The round robin cuts records at `-t`'s separator (measured as
    /// `===== X5: -n r/2 -t : =====`: `a:c:e:`, `b:d:f:`).
    #[test]
    fn round_robin_cuts_at_the_separator_that_t_sets() {
        let d = scratch("n-r-sep");
        let inp = d.file("in/COLONS", COLONS);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-n", "r/2", "-t", ":", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(&out, &d, &[("paa", b"a:c:e:"), ("pab", b"b:d:f:")]);
    }

    /// `-n N` (`bytes_chunk_split`, `split.c:1445-1474`) cuts the input into N pieces of
    /// `size/N` bytes, the first `size%N` one byte longer. Measured as
    /// `===== split -n 3 WORDS =====`: a 23-byte input gives 8, 8 and 7 bytes.
    #[test]
    fn chunks_of_the_input_by_size() {
        let d = scratch("n-chunks");
        let inp = d.file("in/WORDS", WORDS);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-n", "3", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[
                ("paa", b"aa\nbbb\nc"),
                ("pab", b"ccc\nddd\n"),
                ("pac", b"eeeeee\n"),
            ],
        );
    }

    /// `-n K/N` writes only chunk K, to the stage output (`bytes_chunk_extract`,
    /// `split.c:1265-1300`; measured as `===== split -n 2/3 WORDS =====`).
    #[test]
    fn the_kth_chunk_by_size_goes_to_the_stage_output() {
        let d = scratch("n-k-chunks");
        let inp = d.file("in/WORDS", WORDS);
        let out = gvnix_applet_api::testing::run::<crate::Split>(&["-n", "2/3", arg(&inp)], b"");
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(out.stderr, b"");
        assert_eq!(out.stdout, b"ccc\nddd\n");
        assert_eq!(d.pieces(), Vec::new(), "no file is written");
    }

    /// `-n N` on an input whose size the file system does not give (here the stage
    /// input, `-`): the reference copies it to a temporary file (`copy_to_tmpfile`,
    /// split.c:279-307, through `input_file_size` 315-356) and cuts the copied bytes; that
    /// is byte chunks, which may split a line. Measured as
    /// `===== W1: cat NUM10 | split -n 3 - P/p =====`.
    #[test]
    fn a_non_regular_input_is_copied_to_a_temp_file_for_n_number() {
        let d = scratch("n-pipe");
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-n", "3", "-", arg(&d.prefix("p"))],
            NUM10,
        );
        ok_run(
            &out,
            &d,
            &[
                ("paa", b"1\n2\n3\n4"),
                ("pab", b"\n5\n6\n7\n"),
                ("pac", b"8\n9\n10\n"),
            ],
        );
    }

    /// The same for `-n l/N` (`===== W2: cat NUM10 | split -n l/3 - P/p =====`): the
    /// size comes from what was read, and the ends still move to line ends.
    #[test]
    fn a_non_regular_input_is_read_whole_for_n_line_chunks() {
        let d = scratch("n-l-pipe");
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-n", "l/3", "-", arg(&d.prefix("p"))],
            NUM10,
        );
        ok_run(
            &out,
            &d,
            &[
                ("paa", b"1\n2\n3\n4\n"),
                ("pab", b"5\n6\n7\n"),
                ("pac", b"8\n9\n10\n"),
            ],
        );
    }

    /// Where a `stat` may answer for the size of an input (the review's finding 3): a
    /// regular file this run opened itself, which is at 0, and nothing else. An inherited
    /// standard input may have been read from already — `{ read -r x; split -n 3; } < f`
    /// leaves the descriptor inside the file — and the core's input API has no position to
    /// ask, so `stat_size` declines and the run reads the input and counts it. With 17 of a
    /// 20-byte file left, the reference cuts 17: sizing by the length of the file cuts 20.
    #[test]
    fn a_stat_sizes_only_a_file_this_run_opened() {
        let file = || gvnix_applet_api::fs::FileMeta {
            kind: gvnix_applet_api::fs::FileKind::File,
            size: 20,
            ..Default::default()
        };
        let fifo = || gvnix_applet_api::fs::FileMeta {
            kind: gvnix_applet_api::fs::FileKind::Fifo,
            size: 20,
            ..Default::default()
        };
        // an operand the core opened: its descriptor stands at 0, and the length of the
        // file is the size the strategies want
        assert_eq!(super::stat_size(Some(file()), false), Some(20));
        // the stage input: what its descriptor can still give is not the file's length
        assert_eq!(super::stat_size(Some(file()), true), None);
        // a pipe, a socket, a terminal: nothing to ask, whoever opened it
        assert_eq!(super::stat_size(Some(fifo()), false), None);
        assert_eq!(super::stat_size(Some(fifo()), true), None);
        // and an input the file system cannot describe at all
        assert_eq!(super::stat_size(None, false), None);
        assert_eq!(super::stat_size(None, true), None);
    }

    /// `-b NUMBER` (`bytes_split`, `split.c:441-501`) writes exactly NUMBER bytes per
    /// file. Measured as `===== split -b 3 WORDS =====`, which cuts through every line
    /// end and ends with an 8th piece of 2 bytes.
    #[test]
    fn bytes_writes_exactly_that_many_bytes_per_file() {
        let d = scratch("b-words");
        let inp = d.file("in/WORDS", WORDS);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-b", "3", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[
                ("paa", b"aa\n"),
                ("pab", b"bbb"),
                ("pac", b"\ncc"),
                ("pad", b"cc\n"),
                ("pae", b"ddd"),
                ("paf", b"\nee"),
                ("pag", b"eee"),
                ("pah", b"e\n"),
            ],
        );
    }

    /// `-l NUMBER` on an input whose last line has no terminator: the boundary between
    /// files is a separator or the end of the input (`split.c:1131-1160`; measured as
    /// `===== X10: -l 3 on a file with no trailing newline =====`).
    #[test]
    fn lines_leaves_an_unterminated_last_line_whole() {
        let d = scratch("l-noeof");
        let inp = d.file("in/NOEOF", NOEOF);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-l", "2", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[("paa", b"a\nb\n"), ("pab", b"c\nd\n"), ("pac", b"e")],
        );
    }

    /// `-t SEP` makes SEP the record separator (`eolchar`, `split.c:1560-1568`; measured
    /// as `===== split -l 2 -t : COLONS =====` on a 4-record input, which gives `a:b:` and
    /// `c:d:`; the 6-record input below adds the third file).
    #[test]
    fn the_separator_that_t_sets_cuts_the_records() {
        let d = scratch("l-sep");
        let inp = d.file("in/COLONS", COLONS);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-l", "2", "-t", ":", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[("paa", b"a:b:"), ("pab", b"c:d:"), ("pac", b"e:f:")],
        );
    }

    /// `--verbose` writes `creating file %s` before each open (`split.c:297-299`), with
    /// the name quoted by `quotemeta` — single quotes here, since nothing in it needs
    /// escaping (measured as `===== split -l 2 --verbose NUM10 =====`).
    #[test]
    fn verbose_names_every_file_it_creates() {
        let d = scratch("verbose-lines");
        let inp = d.file("in/NUM10", NUM10);
        let p = d.prefix("p");
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-l", "2", "--verbose", arg(&inp), arg(&p)],
            b"",
        );
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(out.stderr, b"");
        let want: String = ["aa", "ab", "ac", "ad", "ae"]
            .iter()
            .map(|s| format!("creating file '{p}{s}'\n", p = p.display()))
            .collect();
        assert_eq!(text(&out.stdout), want, "the --verbose lines");
        assert_eq!(
            d.pieces(),
            Scratch::want(&[
                ("paa", b"1\n2\n"),
                ("pab", b"3\n4\n"),
                ("pac", b"5\n6\n"),
                ("pad", b"7\n8\n"),
                ("pae", b"9\n10\n"),
            ])
        );
    }

    /// The round robin's `--verbose` lines come from the same `next_file_name`, in the
    /// order the names are generated (`split.c:297-299`, 1148-1160; measured as
    /// `===== Z3: -n r/3 --verbose with a path prefix =====`: three names, then the
    /// lines dealt out to them).
    #[test]
    fn verbose_names_the_files_of_the_round_robin() {
        let d = scratch("verbose-rr");
        let inp = d.file("in/WORDS", WORDS);
        let p = d.prefix("p");
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-n", "r/3", "--verbose", arg(&inp), arg(&p)],
            b"",
        );
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        let want: String = ["aa", "ab", "ac"]
            .iter()
            .map(|n| format!("creating file '{p}{n}'\n", p = p.display()))
            .collect();
        assert_eq!(text(&out.stdout), want);
        assert_eq!(
            d.pieces(),
            Scratch::want(&[
                ("paa", b"aa\nddd\n"),
                ("pab", b"bbb\neeeeee\n"),
                ("pac", b"cccc\n"),
            ])
        );
    }

    /// `--verbose` with `-a` and `--additional-suffix` names what it actually opens
    /// (`next_file_name` builds prefix + suffix + additional, `split.c:283-290`; measured
    /// as `===== split --verbose -a 1 -l 4 --additional-suffix=.txt NUM10 =====`).
    #[test]
    fn verbose_names_the_suffix_length_and_additional_suffix_it_used() {
        let d = scratch("verbose-add");
        let inp = d.file("in/NUM10", NUM10);
        let p = d.prefix("p");
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &[
                "--verbose",
                "-a",
                "1",
                "-l",
                "4",
                "--additional-suffix=.txt",
                arg(&inp),
                arg(&p),
            ],
            b"",
        );
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        let want: String = ['a', 'b', 'c']
            .iter()
            .map(|c| format!("creating file '{p}{c}.txt'\n", p = p.display()))
            .collect();
        assert_eq!(text(&out.stdout), want);
        assert_eq!(
            d.pieces(),
            Scratch::want(&[
                ("pa.txt", b"1\n2\n3\n4\n"),
                ("pb.txt", b"5\n6\n7\n8\n"),
                ("pc.txt", b"9\n10\n"),
            ])
        );
    }

    /// An output that cannot be created ends the run at the first name:
    /// `error (EXIT_FAILURE, errno, "%s", quotef (outfile))` (`create`, `split.c:301-311`,
    /// reported by `cwrite`). Measured as `===== split -l 2 NUM10 nosuchdir/x =====`:
    /// `split: nosuchdir/xaa: No such file or directory`, exit 1.
    #[test]
    fn an_output_that_cannot_be_created_ends_the_run() {
        let d = scratch("out-missing-dir");
        let inp = d.file("in/NUM10", NUM10);
        let p = d.prefix("nosuchdir/x");
        let out =
            gvnix_applet_api::testing::run::<crate::Split>(&["-l", "2", arg(&inp), arg(&p)], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            text(&out.stderr),
            format!(
                "split: {}aa: No such file or directory\n",
                p.display() // the name is the prefix with its suffix, not a path inside it
            )
        );
        assert_eq!(d.pieces(), Vec::new());
    }

    /// An output name that is a directory: `open` answers `EISDIR` (measured as
    /// `===== E2: a directory as the output =====`, with `mkdir xaa` in the directory the
    /// run works in): `split: xaa: Is a directory`, exit 1.
    #[test]
    fn an_output_that_is_a_directory_is_refused() {
        let d = scratch("out-is-dir");
        let inp = d.file("in/NUM10", NUM10);
        let taken = d.dir("paa");
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-l", "2", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        assert_eq!(out.code, 1);
        assert_eq!(
            text(&out.stderr),
            format!("split: {}: Is a directory\n", taken.display())
        );
        assert_eq!(d.pieces(), Vec::new());
    }

    /// An output directory that does not allow writing: `EACCES`, in the same one step
    /// (measured as `===== E3: an unwritable directory =====`: `split: ro/xaa: Permission
    /// denied`, exit 1). A process that cannot be refused (it runs as root) has nothing to
    /// check, which is what `platform::refuse_writes` reports.
    #[test]
    fn an_output_in_an_unwritable_directory_is_refused() {
        let d = scratch("out-readonly");
        let inp = d.file("in/NUM10", NUM10);
        let ro = d.dir("ro");
        let p = ro.join("x");
        if !crate::platform::test_setup::refuse_writes(&ro) {
            return;
        }
        let out =
            gvnix_applet_api::testing::run::<crate::Split>(&["-l", "2", arg(&inp), arg(&p)], b"");
        assert_eq!(out.code, 1, "stderr: {}", text(&out.stderr));
        assert_eq!(
            text(&out.stderr),
            format!("split: {}aa: Permission denied\n", p.display())
        );
        assert_eq!(d.pieces(), Vec::new());
    }

    /// An input that cannot be read is reported with the input's name and the system's
    /// reason, as `error (EXIT_FAILURE, errno, "%s", quotef (infile))` does
    /// (`split.c:1043-1045`). An open of a directory succeeds, so the failure is the
    /// read's: measured as `===== E4: the input is a directory =====`:
    /// `split: adir: Is a directory`, exit 1, with no file created.
    #[test]
    fn an_input_that_cannot_be_read_is_reported_by_name() {
        let d = scratch("in-is-dir");
        let adir = d.dir("adir");
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-l", "2", arg(&adir), arg(&d.prefix("p"))],
            b"",
        );
        assert_eq!(out.code, 1);
        assert_eq!(
            text(&out.stderr),
            format!("split: {}: Is a directory\n", adir.display())
        );
        assert_eq!(d.pieces(), Vec::new(), "no piece was written");
    }

    /// A name longer than any supported file system accepts (`-a 300`) is asked for at the
    /// first file and answered by the operating system (`create`, `split.c:301-311`;
    /// measured as `===== X3: a name too long =====`, whose stderr is `split: xaaa…:
    /// File name too long`, exit 1, with no file created).
    #[test]
    fn a_name_the_file_system_cannot_hold_is_reported() {
        let d = scratch("name-too-long");
        let inp = d.file("in/NUM10", NUM10);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-a", "300", "-l", "2", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        assert_eq!(out.code, 1);
        let name = format!("p{}", "a".repeat(300));
        assert_eq!(
            text(&out.stderr),
            format!("split: {}: File name too long\n", d.prefix(&name).display())
        );
        assert_eq!(d.pieces(), Vec::new());
    }

    /// An output file that is the input itself would be cut up into a piece of itself:
    /// the `SAME_INODE` test of `create` (`split.c:316-333`) answers
    /// `%s would overwrite input; aborting` and leaves the input as it was. Measured as
    /// `===== X2: an output that is the input =====` (`split -l 2 xaa`, whose first
    /// generated name is the input's own): `split: 'xaa' would overwrite input; aborting`,
    /// exit 1 — quoted, where the errno reports above are not.
    #[test]
    fn an_output_that_is_the_input_is_refused_before_anything_is_written() {
        let d = scratch("same-inode");
        let inp = d.file("xaa", &num30());
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-l", "2", arg(&inp), arg(&d.prefix("x"))],
            b"",
        );
        assert_eq!(out.code, 1);
        assert_eq!(
            text(&out.stderr),
            format!(
                "split: '{}' would overwrite input; aborting\n",
                inp.display()
            )
        );
        assert_eq!(out.stdout, b"");
        assert_eq!(
            std::fs::read(&inp).expect("the input is still there"),
            num30(),
            "the input was neither truncated nor overwritten"
        );
        // the only file at the top of the scratch directory is the input itself: no piece
        // was created before the run was refused
        assert_eq!(d.pieces(), Scratch::want(&[("xaa", &num30())]));
    }

    /// A name that already exists is opened without truncating, examined, and only then
    /// truncated (`split.c:316-333`). Measured as
    /// `===== E6: an existing output file is truncated =====`, where `xaa` holds a longer
    /// line before the run and `1\n2\n` after it.
    #[test]
    fn an_existing_output_file_is_truncated_and_replaced() {
        let d = scratch("truncate");
        let inp = d.file("in/NUM10", NUM10);
        std::fs::write(d.prefix("paa"), b"OLD CONTENT LONGER THAN THE PIECE\n").expect("seed paa");
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-l", "2", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[
                ("paa", b"1\n2\n"),
                ("pab", b"3\n4\n"),
                ("pac", b"5\n6\n"),
                ("pad", b"7\n8\n"),
                ("pae", b"9\n10\n"),
            ],
        );
    }

    /// `-n NUMBER` larger than the input's size still makes NUMBER files: after the input
    /// ends, `chunk_bytes` calls `cwrite` with a zero-length piece for each remaining
    /// chunk (`split.c:715-719`, "Ensure NUMBER files are created"), and `-e` elides
    /// exactly those. A 6-byte input with `-n 9` gives six one-byte pieces and three empty
    /// files (measured as `===== A1: -n 9 on a 6-byte file =====` and
    /// `===== A2: -e -n 9 on a 6-byte file =====`).
    #[test]
    fn number_chunks_make_the_files_the_input_did_not_reach() {
        let d = scratch("n-past-end");
        let inp = d.file("in/THREE", THREE);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-n", "9", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        ok_run(
            &out,
            &d,
            &[
                ("paa", b"1"),
                ("pab", b"\n"),
                ("pac", b"2"),
                ("pad", b"\n"),
                ("pae", b"3"),
                ("paf", b"\n"),
                ("pag", b""),
                ("pah", b""),
                ("pai", b""),
            ],
        );
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-e", "-n", "9", arg(&inp), arg(&d.prefix("q"))],
            b"",
        );
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(
            d.pieces(),
            Scratch::want(&[
                ("paa", b"1"),
                ("pab", b"\n"),
                ("pac", b"2"),
                ("pad", b"\n"),
                ("pae", b"3"),
                ("paf", b"\n"),
                ("pag", b""),
                ("pah", b""),
                ("pai", b""),
                ("qaa", b"1"),
                ("qab", b"\n"),
                ("qac", b"2"),
                ("qad", b"\n"),
                ("qae", b"3"),
                ("qaf", b"\n"),
            ]),
            "`-e` left no seventh, eighth or ninth file"
        );
    }

    /// A chunk count no loop would finish, with `-e`: the chunks the input did not reach
    /// are elided, so there is nothing left to do and the run stops. Measured on 9.4 with a
    /// 4-byte input (`a\nb\n`) and 4 000 000 000 chunks:
    ///
    /// ===== split -e -n 4000000000 in =====   (exit 0, 5.8 s)
    /// xaaaaaaa = "a"    xaaaaaab = "\n"    xaaaaaac = "b"    xaaaaaad = "\n"
    /// ===== split -e -n l/4000000000 in =====  (no exit in 60 s; these two files, no more)
    /// xaaaaaaa = "a\n"   xaaaaaab = "b\n"
    /// ===== split -e -n r/4000000000 in =====  (no exit in 70 s, 61 GiB resident)
    ///
    /// and the two shapes the reference does not reach at 4·10⁹ agree with it at a count it
    /// does reach:
    ///
    /// ===== split -e -n 1000000 in =====      (exit 0)
    /// xaaaaa = "a"    xaaaab = "\n"    xaaaac = "b"    xaaaad = "\n"
    /// ===== split -e -n r/1000000 in =====    (exit 0)
    /// xaaaaa = "a\n"   xaaaab = "b\n"
    ///
    /// The suffix widths — 7 characters at 4·10⁹, 6 at 10⁶ — are the reference's
    /// (`set_suffix_length`, `split.c:166-208`). The first three runs are timed here as
    /// well: they took tens of seconds before the elided tail of the ensure loop was cut
    /// short, which is what G9's edge and fuzz budgets refuse.
    #[test]
    fn an_elided_run_past_a_huge_number_of_chunks_stops_when_the_input_ends() {
        use std::time::Instant;
        // (option, prefix, the pieces): each run gets its own directory, so the pieces
        // compared are only that run's.
        type Piece<'a> = (&'a str, &'a [u8]);
        type Case<'a> = (&'a str, &'a str, &'a [Piece<'a>]);
        let cases: [Case<'_>; 5] = [
            (
                "4000000000",
                "b",
                &[
                    ("baaaaaaa", b"a"),
                    ("baaaaaab", b"\n"),
                    ("baaaaaac", b"b"),
                    ("baaaaaad", b"\n"),
                ],
            ),
            (
                "l/4000000000",
                "l",
                &[("laaaaaaa", b"a\n"), ("laaaaaab", b"b\n")],
            ),
            (
                "r/4000000000",
                "r",
                &[("raaaaaaa", b"a\n"), ("raaaaaab", b"b\n")],
            ),
            (
                "1000000",
                "y",
                &[
                    ("yaaaaa", b"a"),
                    ("yaaaab", b"\n"),
                    ("yaaaac", b"b"),
                    ("yaaaad", b"\n"),
                ],
            ),
            ("r/1000000", "z", &[("zaaaaa", b"a\n"), ("zaaaab", b"b\n")]),
        ];
        let started = Instant::now();
        for (n, p, want) in cases {
            let d = scratch(&format!("n-huge-elided-{p}"));
            let inp = d.file("in/BYTES", b"a\nb\n");
            let out = gvnix_applet_api::testing::run::<crate::Split>(
                &["-e", "-n", n, arg(&inp), arg(&d.prefix(p))],
                b"",
            );
            assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
            assert_eq!(out.stdout, b"");
            assert_eq!(d.pieces(), Scratch::want(want), "-e -n {n}");
        }
        // Five runs, none of them turning 4·10⁹ elided chunks into a loop.
        assert!(
            started.elapsed().as_secs() < 5,
            "the elided tail was still being walked: {:?}",
            started.elapsed()
        );
    }

    /// An input that cannot be opened is reported as `error (EXIT_FAILURE, errno,
    /// "cannot open %s for reading", quoteaf (infile))` (`split.c:1613-1614`), with the
    /// name always quoted, and the run ends before a name is generated (exit 1).
    /// Measured as the `split-err-missing-file` golden case of the `errors` suite, which
    /// `cargo xtask gnu-run split -- nosuch.txt` recorded:
    /// `split: cannot open 'nosuch.txt' for reading: No such file or directory`.
    #[test]
    fn an_input_that_cannot_be_opened_is_reported_and_nothing_is_written() {
        let d = scratch("in-missing");
        let missing = d.prefix("nofile");
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-l", "2", arg(&missing), arg(&d.prefix("p"))],
            b"",
        );
        assert_eq!(out.code, 1);
        assert_eq!(
            text(&out.stderr),
            format!(
                "split: cannot open '{}' for reading: No such file or directory\n",
                missing.display()
            )
        );
        assert_eq!(out.stdout, b"");
        assert_eq!(d.pieces(), Vec::new(), "no piece was written");
    }

    /// The names running out ends the run with `output file suffixes exhausted` and exit
    /// 1 (`next_file_name`, `split.c:294`; spec card §7 pitfall 1). Measured as
    /// `===== X1: the names run out (30 lines, -a 1) =====`: the 26 files `xa` … `xz` are
    /// written, then the message. (Without `-a`, the names widen and never run out.)
    #[test]
    fn the_names_running_out_ends_the_run() {
        let d = scratch("exhausted");
        let inp = d.file("in/NUM30", &num30());
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-a", "1", "-l", "1", arg(&inp), arg(&d.prefix("x"))],
            b"",
        );
        assert_eq!(out.code, 1, "stderr: {}", text(&out.stderr));
        assert_eq!(text(&out.stderr), "split: output file suffixes exhausted\n");
        assert_eq!(out.stdout, b"");
        let want: Vec<(String, Vec<u8>)> = (b'a'..=b'z')
            .map(|c| (format!("x{}", c as char), vec![c]))
            .collect();
        // the pieces are the lines themselves, in name order: `1\n`, `2\n`, … `26\n`
        let want: Vec<(String, Vec<u8>)> = want
            .iter()
            .enumerate()
            .map(|(i, (n, _))| (n.clone(), format!("{}\n", i + 1).into_bytes()))
            .collect();
        assert_eq!(d.pieces(), want, "26 files, one line each");
    }

    /// `-n l/N` with more chunks than the input has **bytes** still makes exactly N files.
    /// The reference's chunk loop cannot advance: its chunk is `file_size / n_chunks` bytes
    /// (`split.c:905-915`), which is 0 here, and past `rem_bytes` the step is 0 as well, so
    /// `while (next || chunk_end <= n_written)` (`split.c:967-988`) turns for ever, creating
    /// an empty file each turn until the names run out. Measured on 9.4 with a 5-line,
    /// 15-byte input: `-n l/15` is 15 files and exit 0 — the boundary is the input's *size*,
    /// not its line count — `-n l/16` is 676 files (every two-character name, the width
    /// `set_suffix_length` fixed for the run) and `output file suffixes exhausted` with exit
    /// 1, `-n l/1000` the same at three characters, and `-e -n l/16` never reaches an exit at
    /// all (killed at a 60 s timeout, still with only the five files that hold a line). This
    /// applet keeps the boundary arithmetic and stops at N. Approved as a deliberate
    /// deviation (REVIEW round 1, finding 6b); NOTES records it, and no golden row does
    /// because there is nothing to record from the reference.
    #[test]
    fn more_line_chunks_than_the_input_has_bytes_still_makes_exactly_that_many_files() {
        let d = scratch("n-l-runaway");
        let inp = d.file("in/FIVE", b"l1\nl2\nl3\nl4\nl5\n");
        // The boundary the reference agrees at first: 15 bytes, 15 chunks, one byte each
        // snapped to the next line end.
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-n", "l/15", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(d.pieces().len(), 15, "one file per chunk");

        // Past it: 20 chunks of a 15-byte input, in a directory of its own.
        let e = scratch("n-l-runaway-20");
        let inp2 = e.file("in/FIVE", b"l1\nl2\nl3\nl4\nl5\n");
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-n", "l/20", arg(&inp2), arg(&e.prefix("q"))],
            b"",
        );
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        // A chunk ending at byte 1, 2, 3 … takes the rest of the line it lands in, so the
        // lines fall every third file; the other 15 files are empty and exist anyway.
        let lines: [&[u8]; 5] = [b"l1\n", b"l2\n", b"l3\n", b"l4\n", b"l5\n"];
        let want: Vec<(String, Vec<u8>)> = (0..20)
            .map(|i| {
                let name = format!(
                    "q{}{}",
                    (b'a' + (i / 26) as u8) as char,
                    (b'a' + (i % 26) as u8) as char,
                );
                let content = if i % 3 == 0 && i / 3 < 5 {
                    lines[i / 3].to_vec()
                } else {
                    Vec::new()
                };
                (name, content)
            })
            .collect();
        assert_eq!(
            e.pieces(),
            want,
            "exactly 20 files, the lines every third one — the reference makes 676"
        );

        // `-e` elides the empty ones and compacts the names, as it does at `-n l/4` where
        // the reference does reach an answer. Here it does not: `-e -n l/16` on the same
        // input is still running after 60 s.
        let f = scratch("n-l-runaway-elided");
        let inp3 = f.file("in/FIVE", b"l1\nl2\nl3\nl4\nl5\n");
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-e", "-n", "l/20", arg(&inp3), arg(&f.prefix("r"))],
            b"",
        );
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(
            f.pieces(),
            Scratch::want(&[
                ("raa", b"l1\n" as &[u8]),
                ("rab", b"l2\n"),
                ("rac", b"l3\n"),
                ("rad", b"l4\n"),
                ("rae", b"l5\n"),
            ]),
            "five files, named densely, and no 676"
        );
    }

    /// `--hex-suffixes=FROM` with a letter goes on counting in hex. The reference reads the
    /// option's value as a *decimal* number (`split.c:184`, `xstrtoimax (…, 10, …)`) and then
    /// builds the first suffix from the option's own characters with
    /// `*--sufindex_end = numeric_suffix_start[i] - '0'` (`split.c:432`): for `a`–`f` that is
    /// 49…54, outside the 0…15 the carry step works in, so every name after the first is
    /// something else. Measured on 9.4 with a 5-line input and `-l 1`:
    /// `--hex-suffixes=fe -a 2` writes `pfe pf2 pf3 pf4 pf5` and exits 0,
    /// `--hex-suffixes=0a -a 2` writes `p0a p0e p10 p11 p12`, `--hex-suffixes=f -a 1` writes
    /// `pf p3 p4 p5 p6`. The core validates the start value against the alphabet
    /// (`SuffixGen`, 04 §"the suffix sequence") and counts it in that alphabet, so `fe` is
    /// 254 and a two-character hex sequence holds exactly `fe` and `ff`; `0a` is followed by
    /// `0b`, `0c`, `0d`, `0e`. A start value that is not hex at all is refused by both,
    /// word for word (`--hex-suffixes=ag`, in the G4 cases), and `-x` with no start value is
    /// byte-identical. Approved as a deliberate deviation (REVIEW round 1, finding 6a);
    /// NOTES records it.
    #[test]
    fn a_hex_start_value_counts_in_hex_and_not_in_gnu_s_broken_arithmetic() {
        let d = scratch("hex-start");
        let inp = d.file("in/FIVE", b"l1\nl2\nl3\nl4\nl5\n");
        // A start at the end of the sequence: the two names it holds, then the reference's
        // own exhaustion message.
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &[
                "-a",
                "2",
                "--hex-suffixes=fe",
                "-l",
                "1",
                arg(&inp),
                arg(&d.prefix("p")),
            ],
            b"",
        );
        assert_eq!(out.code, 1);
        assert_eq!(
            text(&out.stderr),
            "split: output file suffixes exhausted\n",
            "not the reference's `pf2 pf3 …`"
        );
        assert_eq!(
            d.pieces(),
            Scratch::want(&[("pfe", b"l1\n" as &[u8]), ("pff", b"l2\n")]),
            "fe, ff, and no sixth name"
        );
        // A start with a letter inside the width: the hex successor each time, where the
        // reference jumps from `0a` to `0e` to `p10`.
        let e = scratch("hex-start-mid");
        let inp2 = e.file("in/FIVE", b"l1\nl2\nl3\nl4\nl5\n");
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &[
                "-a",
                "2",
                "--hex-suffixes=0a",
                "-l",
                "1",
                arg(&inp2),
                arg(&e.prefix("q")),
            ],
            b"",
        );
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(
            e.pieces(),
            Scratch::want(&[
                ("q0a", b"l1\n" as &[u8]),
                ("q0b", b"l2\n"),
                ("q0c", b"l3\n"),
                ("q0d", b"l4\n"),
                ("q0e", b"l5\n"),
            ]),
        );
    }

    /// A separator that is the last byte of a read chunk still ends a file. The
    /// reference's buffer carries a sentinel one past what was read — `*eob = eolchar`
    /// (`split.c:739`) — so `rawmemchr` answers that separator at `eob - 1`, a line end,
    /// and not the `bp == eob` that means the buffer ends mid-line (`split.c:743-753`).
    /// Treating the end of a piece as the second of those merges the next line into the
    /// file being filled. The lines here are 4096 bytes, so every edge of an 8 KiB read is
    /// a line end: 6 lines, 6 files, one line each.
    #[test]
    fn a_separator_at_the_end_of_a_read_chunk_ends_a_file() {
        let d = scratch("chunk-edge");
        let line = format!("{}\n", "A".repeat(4095));
        let mut input: Vec<u8> = Vec::new();
        for _ in 0..6 {
            input.extend_from_slice(line.as_bytes());
        }
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-l", "1", "-", arg(&d.prefix("p"))],
            &input,
        );
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(out.stderr, b"");
        let pieces = d.pieces();
        assert_eq!(pieces.len(), 6, "one file per line");
        for (name, bytes) in &pieces {
            assert_eq!(bytes.as_slice(), line.as_bytes(), "{name} holds one line");
        }
    }

    /// There is no bound on the number of files. The reference widens the suffix as it
    /// goes (`set_suffix_length`, `split.c:164-217`), so past a fixed `-a`'s 26 names and
    /// past any count of our choosing the names keep coming: `seq 300000 | split -l 1 -a 4`
    /// writes 300 000 files and exits 0, first name `xaaaa` and last `xrbul`, measured in
    /// the reference image. A 0.1.0 stopped at 262 144 files with a false `output file
    /// suffixes exhausted`, exit 1; the review did not approve that bound, and the names
    /// available at `-a 4` are 26⁴ = 456 976.
    #[test]
    fn the_number_of_files_is_not_bounded() {
        let d = scratch("many-pieces");
        let mut input: Vec<u8> = Vec::new();
        for i in 1..=300_000u32 {
            input.extend_from_slice(format!("{i}\n").as_bytes());
        }
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-l", "1", "-a", "4", "-", arg(&d.prefix("x"))],
            &input,
        );
        assert_eq!(out.code, 0, "stderr: {}", text(&out.stderr));
        assert_eq!(
            out.stderr, b"",
            "the reference prints nothing when the names widen"
        );
        let mut names: Vec<String> = std::fs::read_dir(&d.0)
            .expect("read the scratch directory")
            .map(|e| {
                e.expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .to_string()
            })
            .collect();
        names.sort();
        assert_eq!(names.len(), 300_000, "every line is its own file");
        assert_eq!(names.first().map(String::as_str), Some("xaaaa"));
        assert_eq!(names.last().map(String::as_str), Some("xrbul"));
        assert_eq!(
            std::fs::read(d.prefix("xaaaa")).expect("the first piece"),
            b"1\n"
        );
        assert_eq!(
            std::fs::read(d.prefix("xrbul")).expect("the last piece"),
            b"300000\n"
        );
    }

    /// `-a` with a length the machine cannot allocate is fatal only where a name is asked
    /// for (`make_name` → `SuffixError::MemoryExhausted`, the reference's `xalloc_die`);
    /// see `lib.rs`'s test of the two runs, which is this case end to end. Here the
    /// message comes from the first `next_file_name` of a real run, and no file is left.
    #[test]
    fn a_suffix_that_cannot_be_allocated_is_reported_at_the_first_name() {
        let d = scratch("suffix-memory");
        let inp = d.file("in/NUM10", NUM10);
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["-a", "66542562175252", arg(&inp), arg(&d.prefix("p"))],
            b"",
        );
        failed_run(&out, &d, "memory exhausted");
    }

    /// A suffix no name can hold. Measured on 9.4:
    ///
    /// ===== split --suffix-length=300 in =====   (input `a\nb\n`, exit 1)
    /// split: xaaa…aaa (300 of them): File name too long
    /// ===== split --suffix-length=2147483647 in =====
    /// split: xaaa…aaa (2 147 483 647 of them): File name too long
    ///
    /// so the reference spells the name out before the open refuses it, and 2^31 of it costs
    /// 30 s and 2 GiB. The answer here is the same refusal with the name cut at `NAME_CAP`
    /// (see the constant, and NOTES.md): byte-exact for a length a name could conceivably
    /// have, and the same errno and status beyond it.
    #[test]
    fn a_suffix_no_name_can_hold_is_refused_at_the_first_name() {
        let d = scratch("suffix-name-too-long");
        let inp = d.file("in/NUM10", NUM10);
        let pre = d.prefix("x");
        // The name the diagnostic carries is the prefix and the suffix; only the suffix's
        // length is what the option asks for, so the expectation is spelled from the prefix.
        let name = |n: usize| format!("{}{}", pre.display(), "a".repeat(n));
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["--suffix-length", "300", arg(&inp), arg(&pre)],
            b"",
        );
        failed_run(&out, &d, &format!("{}: File name too long", name(300)));
        // The same run at 2^31 answers at once, naming the first NAME_CAP bytes of the
        // suffix it was asked for.
        let out = gvnix_applet_api::testing::run::<crate::Split>(
            &["--suffix-length", "2147483647", arg(&inp), arg(&pre)],
            b"",
        );
        failed_run(
            &out,
            &d,
            &format!("{}: File name too long", name(super::NAME_CAP)),
        );
    }
}
