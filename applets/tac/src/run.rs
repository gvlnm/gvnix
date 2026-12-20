//! The action: read each operand, print its records in reverse (§6–§8 of the card).
//!
//! The input is read from its end in blocks ([`walk_input`]), as GNU's `tac_seekable`
//! does, so a run holds at most a block plus the record being cut; an input that cannot
//! be seeked — a pipe, a terminal — is copied to an unnamed temporary file in the run's
//! temporary directory first and read back from its end the same way
//! ([`copy_to_temp`], GNU's `tac_nonseekable`).

use std::path::Path;

use gvnix_applet_api::prelude::*;

use crate::args::{Display, TacArgs};
use crate::schema::F_LINE;
use crate::text;

/// upstream: `tac` (`tac.c:213-238`: the operand loop, and `tac_file` for what one
/// operand does).
///
/// [adapted] the bytes come from an [`Input`] rather than a `FILE *`, and each record goes
/// to an output port instead of `stdout`. The input is read from its end in blocks, as the
/// reference's `tac_seekable` does, so a run holds at most a block plus the record being
/// cut; an input that cannot be seeked is copied to an unnamed temporary file in the run's
/// temporary directory first and read back from its end the same way
/// ([`copy_to_temp`], the reference's `tac_nonseekable`). Both are driven by the one record
/// iterator in `src/upstream/tac.rs`, so the walk gives the same bytes however the input
/// got here (card §2, NOTES.md's "memory").
pub fn run(a: &TacArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        // `tac.c:151-163`: the option loop prints these and exits, before an operand is
        // opened, read, or found to be missing.
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        // The text is buffered, so a failure to write it only shows here — and it has to
        // be answered in the reference's words at that point too.
        if io.out().flush() == Flow::Stop {
            return Ok(output_stopped(io));
        }
        return Ok(io.status());
    }

    let separator = a.separator();
    let before = a.before;
    // The fast path 04 §9.1 allows: where the rows would be rendered by this applet's own
    // formatter anyway, the records go out as their bytes and no row is built. Decided
    // once, before the first write, as the contract requires.
    let renders_text = io.out().renders_text();

    for op in io.open_operands(ctx, &a.operands) {
        let op = match op {
            Ok(op) => op,
            // `tac.c:216`: the operand is skipped, the run goes on, the status is 1.
            Err(e) => {
                failed_to_open(io, e.path(), e.io());
                continue;
            }
        };
        // `-` is the stage's one input, shared by every `-` operand (04 §3.4).
        let shares_stdin = op.is_stdin();
        let Operand {
            name, mut input, ..
        } = op;
        // GNU's `tac_file` renames the stage input `-` to "standard input" before it
        // reports anything about it (`tac.c:446-452`), so a read of the stage input is
        // named that way in a diagnostic — the same naming date gives `-f -`
        // (date.c:347-350). A file operand keeps the name it was given.
        let reported = if shares_stdin {
            "standard input".into()
        } else {
            name
        };
        // A directory operand fails at its first read. GNU's `tac_seekable` lseeks the
        // descriptor to its end and reads there; on a directory that read answers `EINVAL`
        // and GNU prints `read error: Invalid argument` (measured: `tac: adir: read error:
        // Invalid argument`, in the reference container and against the host's own GNU,
        // for the plain and `-s`/`-b` forms), where this system's `read` of a directory
        // answers `EISDIR`. The reference's word is printed, with its errno: a directory
        // carries no record, so nothing has gone out when it fails. Only a named operand:
        // a directory redirected as standard input takes the reference's `copy_to_temp`
        // road and answers this system's `EISDIR` there, which is left as it was.
        if !shares_stdin && input.meta().is_some_and(|m| m.kind == FileKind::Dir) {
            read_failed(
                io,
                Path::new(&reported),
                &std::io::Error::from_raw_os_error(EINVAL),
            );
            continue;
        }
        // The way round a GNU `tac_file` takes (`tac.c:441-467`): a regular file is walked
        // from its end in blocks (`tac_seekable`); anything else — a pipe, a terminal, a
        // FIFO — is copied to an unnamed temporary file in the run's temporary directory
        // first and walked the same way from there (`tac_nonseekable`'s `copy_to_temp`).
        let walk = if is_seekable(&mut input) {
            walk_input(io, &mut input, &separator, before, renders_text, ctx)
        } else {
            match copy_to_temp(ctx, io, &mut input) {
                Ok(mut operand) => walk_input(
                    io,
                    &mut operand.input,
                    &separator,
                    before,
                    renders_text,
                    ctx,
                ),
                // No temporary file could be created (a `$TMPDIR` that is not usable): read
                // the input into memory and walk it there, as uutils' `tac` does.
                Err(Fail::NoTemp) => {
                    walk_in_memory(io, &mut input, &separator, before, renders_text, ctx)
                }
                // The reference reports a failed read of an operand the same way, whoever
                // found it (`tac.c:226` and `:284`), and `copy_to_temp` reads the input
                // itself, so a failed read of it is the operand's too.
                Err(Fail::Io(e)) => {
                    read_failed(io, Path::new(&reported), &e);
                    continue;
                }
                // A failed write of the copy is not the input's read error: the reference
                // names the temporary file and says `write error` (measured: `tac:
                // /tmp/cutmpVjC9D8: write error: File too large` on a full filesystem).
                Err(Fail::Write(e, p)) => {
                    write_failed(io, Path::new(&p), &e);
                    continue;
                }
                Err(Fail::Cancelled) => return Ok(Status::cancelled()),
            }
        };
        match walk {
            Walk::Done => {}
            Walk::Stopped => {
                // The consumer went away; the operands after this one would only fail the
                // same way (04 §4).
                break;
            }
            Walk::Io(e) => read_failed(io, Path::new(&reported), &e),
            Walk::Cancelled => return Ok(Status::cancelled()),
        }
        if shares_stdin {
            // `tac - -` reverses the standard input once per `-`: a seekable stdin is given
            // back whole, so the next `-` reads it again, as the reference's `lseek` does
            // (`tac.c:247`); on a pipe the give-back is 0 and the second `-` gets nothing,
            // as it gets nothing from GNU (api-0.19).
            input.chunks().unread(u64::MAX);
        }
    }
    Ok(io.status())
}

/// One record, on its way to whichever consumer is listening.
///
/// The distinction is 04 §9.1: a row comes back from the text boundary with a separator
/// put there by [`crate::text::Rows`]; raw bytes come back as they are. So only a record
/// that carries no separator of its own — the first of a `-b` run, or the last of a run
/// whose input did not end in its separator, or nothing at all — may go out raw.
///
/// [`piece_of`] builds one from a record and [`out_piece`] sends it to the sink; the block
/// walk in [`walk_input`] uses both, so every record takes the same road however the input
/// got here.
enum Piece<'a> {
    /// A record to be rendered as a row: the `line` field, the formatter adding the
    /// separator.
    ///
    /// A `Value` and not a slice of the input, because a row outlives the step it was
    /// cut from: the record's bytes are copied into the value here, so the window can
    /// give them up by the time the sink sees this one.
    Row(Value),
    /// The same record where the consumer takes text: its bytes, and the separator's.
    Text {
        content: &'a [u8],
        separator: &'a [u8],
        before: bool,
    },
    /// The bytes of a record that carries no separator.
    Raw(&'a [u8]),
}

/// Give back the part of the input buffer that the walk has handed out.
///
/// `Vec` cannot shrink an allocation in place, so a buffer that has lost half of
/// what it has allocated to the rows is reallocated down to what it still owes:
/// at most one realloc per halving of the bytes, which is amortized linear in the
/// input the way `Vec`'s growth is. Below [`RELEASE_MIN`] that is not worth a
/// `realloc`: `tac`'s inputs are mostly small, and pages are not what they are
/// short of there.
///
/// The whole-buffer walk this belongs to is [`emit`] — the memory fallback [`walk_in_memory`]
/// makes when no temporary file can be created, and the reference the unit tests drive;
/// the production block walk [`walk_input`] never holds the whole input.
fn release_handed_over(data: &mut Vec<u8>, keep: usize) {
    if keep >= data.len() {
        return;
    }
    data.truncate(keep);
    if data.capacity() >= RELEASE_MIN && data.len() * 2 <= data.capacity() {
        data.shrink_to_fit();
    }
}

/// The smallest buffer worth reallocating to give its tail back.
const RELEASE_MIN: usize = 1 << 20;

/// Walk the records of `data` in reverse and hand each one to `sink`, holding `data`
/// whole: the memory fallback [`walk_in_memory`] makes when no temporary file could be
/// created, and the reference the unit tests below drive to check [`walk_input`], the
/// production block walk, against.
///
/// Factored out over a sink so the byte-level answer can be computed — and tested —
/// without a stage running: every case the tests check is also run end to end through
/// [`walk_input`].
///
/// In rows mode the buffer gives up its tail as the walk passes it, at
/// [`Reverser::handed_over`](crate::upstream::tac::Reverser::handed_over). A record
/// that has become a row exists as that row's value: keeping the buffer's copy of
/// those bytes as well holds the input twice over, so one 64 MiB record costs
/// 128 MiB (G7's `tac-long-line`). The copy into the value is what the core's row
/// representation asks for and no applet can decline; the second hold is the one
/// being given back here, and NOTES.md ("Memory") has both numbers. In text mode
/// the sink is handed slices of the buffer, so the buffer stays whole until the walk
/// is through with it.
fn emit(
    data: &mut Vec<u8>,
    separator: &[u8],
    before: bool,
    renders_text: bool,
    sink: &mut dyn FnMut(Piece<'_>) -> Flow,
) -> Flow {
    let mut scan = crate::upstream::tac::Reverser::new(separator, before, data.len());
    loop {
        let Some(rec) = scan.next(&data[..]) else {
            break;
        };
        if !rec.terminated {
            let keep = scan.handed_over();
            if sink(Piece::Raw(rec.content)) == Flow::Stop {
                return Flow::Stop;
            }
            // The record went out as the bytes it is, so they are spent; in rows mode
            // the buffer gives them back with the rest of the tail.
            if !renders_text {
                release_handed_over(data, keep);
            }
            continue;
        }
        if renders_text {
            let piece = Piece::Text {
                content: rec.content,
                separator,
                before,
            };
            if sink(piece) == Flow::Stop {
                return Flow::Stop;
            }
            continue;
        }
        // The record's bytes are copied into the value here, once; the borrow of the
        // buffer ends with `rec`, so the tail goes back before the row is emitted.
        let piece = Piece::Row(Value::from_bytes(rec.content));
        let keep = scan.handed_over();
        release_handed_over(data, keep);
        if sink(piece) == Flow::Stop {
            return Flow::Stop;
        }
    }
    Flow::Continue
}

/// The piece a record becomes, by the 04 §9.1 decision: raw bytes where the record
/// carries no separator of its own, a rendered row where the consumer takes rows, the
/// record's bytes and the separator's where it takes text.
fn piece_of<'a>(
    rec: crate::upstream::tac::Record<'a>,
    separator: &'a [u8],
    before: bool,
    renders_text: bool,
) -> Piece<'a> {
    if !rec.terminated {
        Piece::Raw(rec.content)
    } else if renders_text {
        Piece::Text {
            content: rec.content,
            separator,
            before,
        }
    } else {
        // The record's bytes are copied into the value here, once; the borrow of the
        // window ends with `rec`.
        Piece::Row(Value::from_bytes(rec.content))
    }
}

/// Send one record's piece to the sink: the bytes a row becomes, the rendered text, or
/// the row itself. `Flow::Stop` means the consumer went away.
fn out_piece(io: &mut StageIo, piece: Piece<'_>) -> Flow {
    match piece {
        Piece::Raw(b) => io.out().bytes(b),
        Piece::Text {
            content,
            separator,
            before,
        } => {
            for piece in text::record_writes(content, separator, before) {
                if io.out().bytes(piece) == Flow::Stop {
                    return Flow::Stop;
                }
            }
            Flow::Continue
        }
        Piece::Row(value) => io.out().row().set(F_LINE, value).emit(),
    }
}

/// `EINVAL` (POSIX), as `applets/cp/src/run.rs` defines it: the applets take no `libc`.
const EINVAL: i32 = 22;

// ---------------------------------------------------------------- diagnostics

/// `tac.c:216`: `error (0, errno, _("failed to open %s for reading"), quoteaf
/// (filename))` — the operand always quoted, and named as it was given.
fn failed_to_open(io: &mut StageIo, path: &Path, e: &std::io::Error) {
    record(
        io,
        format!(
            "failed to open {} for reading: {}",
            quote_name(path.as_os_str(), QuoteStyle::ShellEscapeAlways),
            error_text(e)
        ),
        Some(path),
        e,
    );
}

/// The reference's own words for a read that fails, measured in the reference image:
/// `tac: /etc: read error: Invalid argument` (a directory, job 338) and
/// `tac: "we ird'dir": read error: Invalid argument` — the name quoted only where it
/// needs it, which is gnulib's `quoteaf_m`.
fn read_failed(io: &mut StageIo, path: &Path, e: &std::io::Error) {
    record(
        io,
        format!(
            "{}: read error: {}",
            quote_name(path.as_os_str(), QuoteStyle::ShellEscape),
            error_text(e)
        ),
        Some(path),
        e,
    );
}

/// The reference's words for a write that fails on its temporary file, measured in the
/// reference image with a full filesystem: `tac: /tmp/cutmpVjC9D8: write error: File too
/// large` — the temporary file's own name and `write error`, never the input's `read
/// error` (the input was read fine; the copy is what failed).
fn write_failed(io: &mut StageIo, path: &Path, e: &std::io::Error) {
    record(io, write_error_text(path, e), Some(path), e);
}

/// The message [`write_failed`] records, apart so a unit test can pin the wording.
fn write_error_text(path: &Path, e: &std::io::Error) -> String {
    format!(
        "{}: write error: {}",
        quote_name(path.as_os_str(), QuoteStyle::ShellEscape),
        error_text(e)
    )
}

fn record(io: &mut StageIo, message: String, path: Option<&Path>, e: &std::io::Error) {
    let mut r = ErrRecord::new("tac", message);
    if let Some(p) = path {
        r = r.path(p);
    }
    io.err_record(r.io(e));
}

/// A write that stopped during `--help` or `--version`: the reference dies at once, with
/// status 1 on an error and with the signal status of `SIGPIPE` on a closed pipe (`die`,
/// `die_pipe`). A failure of the process's own stdout already becomes 141 in the core
/// (04 §9), so only the plain error is answered here.
fn output_stopped(io: &mut StageIo) -> Status {
    match io.out().take_error() {
        None => Status::OK,
        Some(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {
            io.set_failed(141);
            io.status()
        }
        Some(_) => {
            io.err_record(ErrRecord::new("tac", "write error"));
            io.status()
        }
    }
}

// ---------------------------------------------------------------- the walk

/// The block size of the backward walk: GNU's `INITIAL_READSIZE` (`tac.c:26`), the size
/// `tac_seekable` reads and `copy_to_temp` copies in. A record longer than the block
/// grows the block, doubling it as GNU grows its buffer (`tac.c:241-248`), so only a
/// single record longer than the buffer grows memory, as the card says.
const BLOCK: usize = 8192;

/// Why copying an input to its temporary file failed.
enum Fail {
    /// An I/O error reading the input: reported with the input's own name, as the
    /// reference reports a failed read of an operand (`tac.c:226`, `:284`), and the run
    /// goes on with the next operand.
    Io(std::io::Error),
    /// A write of the copy failed (a full filesystem, a file-size limit): reported with
    /// the temporary file's own name and `write error`, as the reference does (measured:
    /// `tac: /tmp/cutmpVjC9D8: write error: File too large`), and the run goes on with
    /// the next operand. Not the input's `read error`: the input was read fine.
    Write(std::io::Error, std::path::PathBuf),
    /// The run was cancelled: the stage stops at once, as the reference dies on a signal.
    Cancelled,
    /// The temporary file could not be created — `$TMPDIR` names a directory that is not
    /// there or is not writable. The run falls back to reading the input into memory
    /// ([`walk_in_memory`]), the degradation uutils' `tac` makes and the ported
    /// `test_stdin_bad_tmpdir_fallback` pins; GNU, which has no such fallback, fails here.
    NoTemp,
}

/// What walking one operand ended in.
enum Walk {
    /// Every record was written.
    Done,
    /// The consumer went away (`Flow::Stop`); the operands after this one would only fail
    /// the same way (04 §4).
    Stopped,
    /// A read of the input failed: reported with the input's own name, and the run goes on
    /// with the next operand, as `tac.c:226` and `:284` do.
    Io(std::io::Error),
    /// The run was cancelled: the stage stops at once.
    Cancelled,
}

/// Copy one non-seekable input to an unnamed temporary file in the run's temporary
/// directory ([`RunCtx::tmp_dir`], the core's `$TMPDIR`-following rule: `$TMPDIR` when it
/// is an absolute path, else `/tmp`), and open that file as an [`Operand`]: GNU's
/// `copy_to_temp` (`tac.c:383-418`), which `tac_nonseekable` calls before walking the copy
/// from its end, and mkstemp's in the same directory.
///
/// The file is opened for writing, the same file is opened for reading, and the name is
/// removed at once — before the first byte is copied, as the `sort` applet's spill file
/// does (`engine.rs`'s `mk_temp`) — so a run that dies at any point of the copy, an error,
/// a cancelled run, a panic, a signal, leaves no name behind, and the file itself goes when
/// the two descriptors close. The copy is written in the pieces `Input` hands out and read
/// back through the read handle opened here, so memory stays at the read buffer however
/// large the input is.
fn copy_to_temp(ctx: &mut RunCtx, io: &mut StageIo, input: &mut Input) -> Result<Operand, Fail> {
    let dir = ctx.tmp_dir().to_path_buf();
    let mut draw = || ctx.secure_u64().unwrap_or_else(|_| ctx.rng().next_u64());
    // GNU's `mkstemp` retries on a name collision; the same, with a bound.
    let mut made = None;
    for _ in 0..16 {
        let p = dir.join(format!("tac{}", gnu::mktemp_suffix(6, &mut draw)));
        let o = WriteOpts {
            exclusive: true,
            mode: Some(0o600),
            ..WriteOpts::truncate()
        };
        match ctx.fs().open_write(&p, o) {
            Ok(w) => {
                // Open the copy for reading while the name is still there (the second
                // open is the one that runs out of descriptors first, as sort's spill
                // file notes), then remove the name at once: from here the file is
                // unnamed, and the read handle below is how the walk gets the copy.
                let name = p.as_os_str().to_owned();
                let operand = match io.open_files(ctx, std::slice::from_ref(&name)).next() {
                    Some(Ok(op)) => op,
                    // The read open failed: the file the write open made is removed here
                    // too, so even this failure leaves nothing behind, and the run falls
                    // back to the memory walk.
                    _ => {
                        drop(w);
                        let _ = ctx.fs().remove_file(&p);
                        return Err(Fail::NoTemp);
                    }
                };
                let _ = ctx.fs().remove_file(&p);
                made = Some((w, operand, p));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            // The temporary file could not be created: the directory is not there or not
            // writable. Fall back to reading the input into memory rather than failing the
            // operand (uutils' `tac` does the same; `test_stdin_bad_tmpdir_fallback`).
            Err(_) => return Err(Fail::NoTemp),
        }
    }
    let Some((mut w, operand, p)) = made else {
        return Err(Fail::NoTemp);
    };
    // The copy: the input in the pieces `Input` hands out, as `copy_to_temp` does with
    // its `G_buffer`.
    let mut it = input.chunks();
    while let Some(c) = it.next_chunk() {
        let b = match c {
            Ok(b) => b,
            Err(e) => return Err(Fail::Io(e)),
        };
        if let Err(e) = w.write_all(b) {
            return Err(Fail::Write(e, p));
        }
        if ctx.cancelled() {
            return Err(Fail::Cancelled);
        }
    }
    if let Err(e) = w.flush() {
        return Err(Fail::Write(e, p));
    }
    if let Err(e) = w.close() {
        return Err(Fail::Write(e, p));
    }
    Ok(operand)
}

/// Walk one operand's records in reverse with the whole input held in memory: the fallback
/// for when no temporary file could be created (a `$TMPDIR` that is not usable). uutils'
/// `tac` makes the same degradation ("Falls back to reading directly into memory if temp
/// file creation fails"), and the ported `test_stdin_bad_tmpdir_fallback` pins it. Memory is
/// then no longer bounded by the read buffer — the input is held whole, as `tac` held it
/// before the block walk — but the run still succeeds; GNU, which has no such fallback,
/// fails the operand instead.
///
/// The records are cut by [`emit`], the same whole-buffer walk the unit tests drive, so the
/// fallback gives the bytes the block walk would.
fn walk_in_memory(
    io: &mut StageIo,
    input: &mut Input,
    separator: &[u8],
    before: bool,
    renders_text: bool,
    ctx: &RunCtx,
) -> Walk {
    let mut data = Vec::new();
    let mut it = input.chunks();
    while let Some(c) = it.next_chunk() {
        if ctx.cancelled() {
            return Walk::Cancelled;
        }
        match c {
            Ok(b) => data.extend_from_slice(b),
            Err(e) => return Walk::Io(e),
        }
    }
    match emit(&mut data, separator, before, renders_text, &mut |piece| {
        out_piece(io, piece)
    }) {
        Flow::Stop => Walk::Stopped,
        Flow::Continue => Walk::Done,
    }
}

/// Whether an input can be walked from its end: GNU's `tac_file` asks `lseek` whether the
/// descriptor is seekable and whether it is a terminal (`tac.c:441-467`); an [`Input`]
/// answers the same from its metadata — a regular file can be positioned, a pipe, a FIFO or
/// a terminal cannot.
fn is_seekable(input: &mut Input) -> bool {
    input.meta().is_some_and(|m| m.kind == FileKind::File)
}

/// Walk one operand's records in reverse and write each one, reading the input from its end
/// in blocks: GNU's `tac_seekable` (`tac.c:176-370`).
///
/// The window is the part of the input read so far; a block is read below it and prepended,
/// and the walk's offsets shift up with it ([`Reverser::rebase`](crate::upstream::tac::Reverser::rebase)).
/// Records are cut from the window with
/// [`next_step`](crate::upstream::tac::Reverser::next_step) and the leading piece is cut
/// once the window reaches the start of the input
/// ([`finish`](crate::upstream::tac::Reverser::finish)), so the bytes are the same ones the
/// whole-buffer walk cuts — the unit tests in `src/upstream/tac.rs` check that over the
/// reference's own arithmetic.
///
/// Memory stays at the block plus the record being cut: a record longer than the block
/// doubles the block, as GNU's buffer does (`tac.c:241-248`), so only a single record longer
/// than the buffer grows memory, as the card says.
fn walk_input(
    io: &mut StageIo,
    input: &mut Input,
    separator: &[u8],
    before: bool,
    renders_text: bool,
    ctx: &RunCtx,
) -> Walk {
    let mut it = input.chunks();
    // The top of the input: the size where the source states one, else every chunk read.
    let mut hi = it.skip_sized();
    loop {
        if ctx.cancelled() {
            return Walk::Cancelled;
        }
        match it.next_chunk() {
            None => break,
            Some(Ok(c)) => hi += c.len() as u64,
            Some(Err(e)) => return Walk::Io(e),
        }
    }
    if hi == 0 {
        return Walk::Done;
    }
    // The walk bookkeeping, in offsets from the start of the input.
    let mut lo = hi; // the lowest offset examined
    let mut pos = hi; // the input is positioned here
    let mut prev = 0u64; // bytes already read at `pos`, given back by the next unread
    let mut block = BLOCK;
    let mut win: Vec<u8> = Vec::new();
    let mut scan: Option<crate::upstream::tac::Reverser<'_>> = None;
    loop {
        if ctx.cancelled() {
            return Walk::Cancelled;
        }
        // Read a block below the window: the first round reads the top of the input.
        let blk = (block as u64).min(lo);
        let gave = it.unread(prev + blk);
        if gave == 0 {
            // The input gave nothing back: it ended where the walk says it does.
            break;
        }
        let base = pos - gave;
        // The block below the window, read in pieces: one `next_chunk_max` reads at most the
        // input's read buffer, and a record longer than the buffer grows the block past it, so
        // the walk asks again until the block is whole or the input ends. Reading it as one
        // chunk would silently drop the tail of every block past the buffer.
        let mut want = (gave - prev) as usize;
        let mut block_buf: Vec<u8> = Vec::new();
        while want > 0 {
            match it.next_chunk_max(want) {
                None => break,
                Some(Err(e)) => return Walk::Io(e),
                Some(Ok(c)) => {
                    if c.is_empty() {
                        break;
                    }
                    want -= c.len();
                    block_buf.extend_from_slice(c);
                }
            }
        }
        if block_buf.is_empty() {
            break;
        }
        // Prepend the block to the window, keeping only what the walk has not handed out:
        // the records below the boundary are spent, the bytes of the record straddling it
        // are not.
        match scan.as_mut() {
            None => win.extend_from_slice(&block_buf),
            Some(scan) => {
                let keep = scan.handed_over();
                let mut wider = Vec::with_capacity(block_buf.len() + keep);
                wider.extend_from_slice(&block_buf);
                wider.extend_from_slice(&win[..keep]);
                win = wider;
                scan.rebase(block_buf.len());
            }
        }
        pos = base + block_buf.len() as u64;
        lo = base;
        prev = block_buf.len() as u64;
        // The reverser is created with the first block and reused from there on;
        // `get_or_insert_with` hands back the `&mut` directly, so there is no panic
        // path for the lint to flag.
        let scan = scan.get_or_insert_with(|| {
            crate::upstream::tac::Reverser::new(separator, before, win.len())
        });
        // Drain the records the window holds.
        loop {
            let Some(rec) = scan.next_step(&win) else {
                break;
            };
            if out_piece(io, piece_of(rec, separator, before, renders_text)) == Flow::Stop {
                return Walk::Stopped;
            }
        }
        if base == 0 {
            // The window holds the whole input: the leading piece is the last record.
            if let Some(rec) = scan.finish(&win) {
                let flow = if !rec.terminated {
                    out_piece(io, Piece::Raw(rec.content))
                } else if renders_text {
                    out_piece(
                        io,
                        Piece::Text {
                            content: rec.content,
                            separator,
                            before,
                        },
                    )
                } else {
                    // The record's bytes are copied into the value here, and the borrow of
                    // the window ends with `rec.content`, so the window is given back before
                    // the value is serialized into the output frame. Holding the window, the
                    // value and the frame at once is what pushed one record longer than the
                    // read buffer past the bound (G7 `tac-long-line`, rows path): in text and
                    // raw modes the piece borrows the window, so there it stays until the
                    // walk ends and gives it back with the rest of the stack.
                    let value = Value::from_bytes(rec.content);
                    win.truncate(0);
                    win.shrink_to_fit();
                    out_piece(io, Piece::Row(value))
                };
                if flow == Flow::Stop {
                    return Walk::Stopped;
                }
            }
            return Walk::Done;
        }
        // A record that outgrew the block grows the block, as GNU's buffer does.
        if scan.handed_over() >= block {
            block *= 2;
        }
    }
    // The walk ended: for a regular file with a stated size, `hi` is the whole input and
    // every byte of it has been walked; the give-back gave nothing only because the input
    // ended where the walk says it does.
    Walk::Done
}

// ---------------------------------------------------------------- unit tests
//
// 08 §8.3: every golden case has a unit twin here. Two layers: `reversed` and
// `reversed_rows` on the record walk and the byte/row decision, where the reference's
// arithmetic lives, and `testing::run` end to end, where the operands, the statuses and
// the messages live. `tests/golden/*.yaml` repeats both against GNU.
#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::run;
    use std::path::PathBuf;

    fn args_for(argv: &[&str]) -> TacArgs {
        crate::args::parse(&crate::args::matches_for(argv), &crate::args::ctx_for(argv))
            .expect("parses")
    }

    /// What `tac` writes for these bytes on the path that writes bytes: the records,
    /// rendered as the reference renders them.
    fn reversed(data: &[u8], argv: &[&str]) -> Vec<u8> {
        let a = args_for(argv);
        let sep = a.separator();
        let mut out = Vec::new();
        let mut buf = data.to_vec();
        let f = emit(&mut buf, &sep, a.before, true, &mut |p| {
            match p {
                Piece::Raw(b) => out.extend_from_slice(b),
                Piece::Text {
                    content,
                    separator,
                    before,
                } => {
                    for piece in text::record_writes(content, separator, before) {
                        out.extend_from_slice(piece);
                    }
                }
                Piece::Row(_) => panic!("the byte path builds no row"),
            }
            Flow::Continue
        });
        assert_eq!(f, Flow::Continue);
        assert_eq!(
            &buf[..],
            data,
            "the byte path hands out slices of its buffer, so it keeps it whole"
        );
        out
    }

    /// The same through the row path: what the rows plus this applet's [`text::Rows`]
    /// render, which is G4's question and must have the same answer.
    fn reversed_rows(data: &[u8], argv: &[&str]) -> Vec<u8> {
        let a = args_for(argv);
        let sep = a.separator();
        let mut out = Vec::new();
        let mut buf = data.to_vec();
        let f = emit(&mut buf, &sep, a.before, false, &mut |p| {
            match p {
                Piece::Raw(b) => out.extend_from_slice(b),
                Piece::Row(value) => {
                    // The value `emit` built from the record is the row's `line` field;
                    // `lineno` plays no part in this applet's rendering, so the row is
                    // one field here rather than two.
                    text::row_bytes(std::slice::from_ref(&value), &sep, a.before, &mut out);
                }
                Piece::Text { .. } => panic!("the row path renders no text piece"),
            }
            Flow::Continue
        });
        assert_eq!(f, Flow::Continue);
        assert!(
            buf.is_empty(),
            "the rows path gives its buffer back as the rows take the bytes: {} left",
            buf.len()
        );
        out
    }

    /// Every case is one of the reference's answers, measured with
    /// `cargo xtask gnu-run tac -- …` in the pinned container (NOTES.md), and repeated as
    /// a golden row in `tests/golden/`.
    const CASES: &[(&[u8], &[&str], &[u8])] = &[
        // Card §2 and §7.3: an unterminated final line moves without gaining a newline.
        (b"a\nb\nc\n", &[], b"c\nb\na\n"),
        (b"a\nb\nc", &[], b"cb\na\n"),
        (b"a\nbb\nccc", &[], b"cccbb\na\n"),
        // §7.2: an input that ends in a newline still ends in one, blank lines included.
        (b"a\nb\n", &[], b"b\na\n"),
        (b"a\n", &[], b"a\n"),
        (b"", &[], b""),
        (b"a\n\nb\n", &[], b"b\n\na\n"),
        (b"a\n\n\nb\n", &[], b"b\n\n\na\n"),
        (b"\n", &[], b"\n"),
        (b"\n\n", &[], b"\n\n"),
        // §7.4: `-b` moves the separator to the other side of the record.
        (b"a\nb\n", &["-b"], b"\n\nba"),
        (b"a\nb", &["-b"], b"\nba"),
        (b"\n", &["-b"], b"\n"),
        (b"", &["-b"], b""),
        (b"\na", &["-b"], b"\na"),
        (b"a\n\nb\n", &["-b"], b"\n\nb\na"),
        // §7.5: the separator is literal bytes, matched whole, never a pattern.
        (b"a,b,c,", &["-s", ","], b"c,b,a,"),
        (b"a,b,c", &["-s", ","], b"cb,a,"),
        (b",,", &["-s", ","], b",,"),
        (b"", &["-s", ","], b""),
        (b"abc", &["-s", ","], b"abc"),
        (b"a,,b", &["-s", ","], b"b,a,"),
        (b"a.b.c.", &["-s", "."], b"c.b.a."),
        (b"axbxcx", &["-s", "x"], b"cxbxax"),
        (b"a,b,c", &["-b", "-s", ","], b",c,ba"),
        (b"a,b,c,", &["-b", "-s", ","], b",,c,ba"),
        // A separator of more than one byte is written back whole, once.
        (b"abXabYab", &["-s", "ab"], b"YabXabab"),
        (b"ab", &["-s", "abcd"], b"ab"),
        (b"a\n\nb\n\n", &["-s", "\n\n"], b"b\n\na\n\n"),
        (b"a\n\nb", &["-s", "\n\n"], b"ba\n\n"),
        (b"a-b-c-", &["-s", "-"], b"c-b-a-"),
        (b"a b c", &["-s", " "], b"cb a "),
        (b"a][b][", &["-s", "]["], b"b][a]["),
        // Overlapping candidates: a separator may not straddle its neighbour, which for
        // these two leaves an order that looks untouched (measured; the walk itself is
        // checked byte for byte against upstream's in `src/upstream/tac.rs`).
        (b"aaaa", &["-s", "aa"], b"aaaa"),
        (b"aaaa", &["-b", "-s", "aa"], b"aaaa"),
        (b"abababab", &["-s", "ab"], b"abababab"),
        (b"abababab", &["-b", "-s", "ab"], b"abababab"),
        // §7.6: an empty separator is the NUL byte, not the empty string.
        (b"a\nb\n", &["-s", ""], b"a\nb\n"),
        (b"a\0b\0", &["-s", ""], b"b\0a\0"),
        (b"a\0b", &["-s", ""], b"ba\0"),
        (b"a\0b\0", &["-b", "-s", ""], b"\0\0ba"),
        // §7.8: the bytes are data; only the separator's own bytes are special.
        (b"\xff\xfe\n\x80\n", &[], b"\x80\n\xff\xfe\n"),
        (b"a\r\nb\r\n", &[], b"b\r\na\r\n"),
        (b"\xff\r\n\x80\r\n", &[], b"\x80\r\n\xff\r\n"),
        (b"a\x00b\x00c", &[], b"a\x00b\x00c"),
    ];

    #[test]
    fn the_reference_s_answers() {
        for (input, argv, want) in CASES {
            assert_eq!(&reversed(input, argv), want, "{input:?} {argv:?}");
        }
    }

    #[test]
    fn the_row_path_prints_the_same_bytes_as_the_byte_path() {
        // G4, stated as a test: with the rows forced, every case comes back the same,
        // because the formatter puts the separator where the record had it.
        for (input, argv, want) in CASES {
            assert_eq!(
                &reversed_rows(input, argv),
                want,
                "{input:?} {argv:?}: rows"
            );
        }
    }

    #[test]
    fn the_output_is_the_input_s_bytes_reordered() {
        // §7.1's two invariants, run over every case above: the bytes are the input's,
        // nothing added and nothing dropped, and the input's first record — the one the
        // walk prints last — ends the output.
        for (input, argv, want) in CASES {
            let a = args_for(argv);
            let sep = a.separator();
            let out = reversed(input, argv);
            assert_eq!(&out, want, "{input:?} {argv:?}");
            let (mut sorted_in, mut sorted_out) = (input.to_vec(), out.clone());
            sorted_in.sort();
            sorted_out.sort();
            assert_eq!(
                sorted_in, sorted_out,
                "{input:?} {argv:?}: the bytes are reordered"
            );
            let head_end = match input.windows(sep.len()).position(|w| w == sep) {
                // With `-b` the separator belongs to the record *after* this one, so the
                // first record is the bytes before it; without, the record carries it.
                Some(p) if a.before => p,
                Some(p) => p + sep.len(),
                None => input.len(),
            };
            assert!(
                out.ends_with(&input[..head_end]),
                "{input:?} {argv:?}: §7.1"
            );
        }
    }

    #[test]
    fn empty_input_prints_nothing_however_it_is_cut() {
        for argv in [
            &[][..],
            &["-b"],
            &["-s", ","],
            &["-s", ""],
            &["-b", "-s", ""],
        ] {
            assert_eq!(reversed(b"", argv), b"", "{argv:?}");
            assert_eq!(reversed_rows(b"", argv), b"", "{argv:?}");
        }
    }

    #[test]
    fn a_consumer_that_goes_away_stops_the_walk() {
        // 04 §4: the walk stops at the sink's first `Flow::Stop` rather than pushing records
        // into a closed port; `run` then leaves the remaining operands alone.
        let mut n = 0;
        let f = emit(&mut b"a\nb\nc\n".to_vec(), b"\n", false, true, &mut |_| {
            n += 1;
            Flow::Stop
        });
        assert_eq!(f, Flow::Stop);
        assert_eq!(n, 1, "the sink was asked {n} times");
    }

    // ---- end to end, through the applet's own `main` ----

    /// `tac` of these bytes on stdin, as the reference's text and status.
    fn tac(argv: &[&str], stdin: &[u8]) -> (Vec<u8>, Vec<u8>, u8) {
        let o = run::<crate::Tac>(argv, stdin);
        (o.stdout, o.stderr, o.code)
    }

    #[test]
    fn stdin_is_reversed_and_dash_names_it() {
        let (out, err, code) = tac(&[], b"one\ntwo\n");
        assert_eq!((code, &err[..]), (0u8, &b""[..]));
        assert_eq!(out, b"two\none\n".to_vec());
        // `-` is the stage input, not a file called `-`.
        let (out, _, code) = tac(&["-"], b"one\ntwo\n");
        assert_eq!(code, 0);
        assert_eq!(out, b"two\none\n".to_vec());
        // Card §8 `tac-two-dash`: the same stream read twice, so the second read is at end
        // of input (measured: `printf 'x\ny\n' | tac - -` prints the records once).
        let (out, _, code) = tac(&["-", "-"], b"x\ny\n");
        assert_eq!(code, 0);
        assert_eq!(out, b"y\nx\n".to_vec());
    }

    #[test]
    fn every_case_holds_end_to_end_on_stdin() {
        for (input, argv, want) in CASES {
            let (out, err, code) = tac(argv, input);
            assert_eq!(code, 0, "{input:?} {argv:?}");
            assert_eq!(&out, want, "{input:?} {argv:?}");
            assert_eq!(err, b"", "{input:?} {argv:?}");
        }
    }

    /// A single record far larger than the read buffer must come out whole. The block walk
    /// grows its block as such a record is read, and a block past the input's read buffer is
    /// read in pieces; reading it as one chunk dropped the tail of every oversized block and
    /// printed a truncated record (the bug this guards).
    #[test]
    fn a_record_longer_than_the_read_buffer_is_not_truncated() {
        // 4 MiB plus the separator: the block doubles past the 128 KiB read buffer several
        // times while a full buffer of input still lies below it, so an oversized block read
        // as one chunk would drop its tail.
        let rec = vec![b'x'; 4_194_304];
        let mut input = rec.clone();
        input.push(b'\n');
        let (out, err, code) = tac(&[], &input);
        assert_eq!(code, 0);
        assert_eq!(err, b"");
        // One record: `tac` prints it unchanged, so the output is the input byte for byte.
        assert_eq!(out, input);
    }

    #[test]
    fn operands_are_printed_in_order_each_reversed() {
        let fix = fixture("operands", &[("a.txt", b"1\n2\n"), ("b.txt", b"x\ny")]);
        let o = run::<crate::Tac>(&[&fix.path("a.txt"), &fix.path("b.txt")], b"");
        assert_eq!(o.code, 0);
        // Each operand on its own, in the order given: `b.txt`'s unterminated last line
        // is the only thing printed without a newline, and `a.txt` ends in one.
        assert_eq!(o.stdout, b"2\n1\nyx\n".to_vec());
        assert_eq!(o.stderr, b"");
        // `-b` and `-s` apply to every operand of the run.
        let o = run::<crate::Tac>(&["-b", &fix.path("a.txt")], b"");
        assert_eq!(o.stdout, b"\n\n21".to_vec());
    }

    #[test]
    fn an_operand_that_cannot_be_opened_is_reported_and_skipped() {
        // The reference: `tac: failed to open 'x' for reading: No such file or directory`,
        // the operands after it printed, and exit 1.
        let fix = fixture("missing", &[("good.txt", b"a\nb\n")]);
        let o = run::<crate::Tac>(&["missing.txt", &fix.path("good.txt")], b"");
        assert_eq!(o.code, 1);
        assert_eq!(o.stdout, b"b\na\n".to_vec());
        assert_eq!(
            String::from_utf8_lossy(&o.stderr).trim_end(),
            "tac: failed to open 'missing.txt' for reading: No such file or directory"
        );
    }

    #[test]
    fn help_and_version_print_and_exit_0_before_any_operand() {
        for (argv, needle) in [
            (vec!["--help"], "Usage: tac [OPTION]... [FILE]..."),
            (
                vec!["--version"],
                "tac (gvnix, GNU coreutils compatible) 9.4\n",
            ),
        ] {
            let o = run::<crate::Tac>(&argv, b"a\nb\n");
            assert_eq!(o.code, 0, "{argv:?}");
            assert_eq!(o.stderr, b"", "{argv:?}");
            let text = String::from_utf8(o.stdout.clone()).expect("utf-8");
            assert!(text.contains(needle), "{argv:?}: {text}");
            // No record of the input is printed: the reference exits from its loop.
            assert!(!text.contains("a\nb\n"), "{argv:?}: {text}");
        }
        // `-r` is refused after the loop, so `--help` still wins over it (glibc prints from
        // inside the option loop).
        let o = run::<crate::Tac>(&["-r", "--help"], b"");
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stdout).contains("Usage: tac "),
            "help won"
        );
    }

    #[test]
    fn regex_is_refused_as_an_unsupported_option() {
        // Step 1 is the literal separator; step 2 replaces this (NOTES.md).
        for argv in [vec!["-r"], vec!["--regex"], vec!["-s", ",", "-r"]] {
            let (out, err, code) = tac(&argv, b"a\nb\n");
            assert_eq!(out, b"".to_vec(), "{argv:?}");
            assert_eq!(code, 1, "{argv:?}: a usage error, the reference's exit");
            let msg = String::from_utf8_lossy(&err);
            assert!(
                msg.contains("option '-r' is not supported by gvnix yet"),
                "{argv:?}: {msg}"
            );
        }
    }

    #[test]
    fn a_bad_option_is_the_core_s_getopt_message() {
        // The core replays glibc's getopt, so these are the reference's words already.
        for (argv, needle) in [
            (vec!["-x"], "invalid option -- 'x'"),
            (vec!["--bogus"], "unrecognized option '--bogus'"),
            (vec!["-s"], "option requires an argument -- 's'"),
        ] {
            let (out, err, code) = tac(&argv, b"a\nb\n");
            assert_eq!(out, b"".to_vec(), "{argv:?}");
            assert_eq!(code, 1, "{argv:?}");
            assert!(
                String::from_utf8_lossy(&err).contains(needle),
                "{argv:?}: {}",
                String::from_utf8_lossy(&err)
            );
        }
    }

    #[test]
    fn a_temp_write_error_names_the_temp_file_and_says_write_error() {
        // Measured in the reference image with a full filesystem: GNU 9.4 prints
        // `tac: /tmp/cutmpVjC9D8: write error: File too large` — the temporary file's
        // own name, and `write error`, not the input's `read error`. The golden pipeline
        // can only pin the status (the name is random), so the wording is pinned here.
        let e = std::io::Error::from_raw_os_error(28 /* ENOSPC */);
        assert_eq!(
            write_error_text(Path::new("/tmp/cutmpVjC9D8"), &e),
            "/tmp/cutmpVjC9D8: write error: No space left on device"
        );
        // A name that needs quoting is quoted as `read_failed` quotes it.
        let e = std::io::Error::from_raw_os_error(28);
        assert_eq!(
            write_error_text(Path::new("/tmp/tac ab"), &e),
            "'/tmp/tac ab': write error: No space left on device"
        );
    }

    /// A fixture directory of regular files, deleted when the last handle is dropped.
    /// Tests run in parallel, so every name is made unique.
    struct Fixture(PathBuf);

    impl Fixture {
        fn path(&self, name: &str) -> String {
            self.0.join(name).to_string_lossy().into_owned()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fixture(name: &str, files: &[(&str, &[u8])]) -> Fixture {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("gvnix-tac-unit-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        for (n, c) in files {
            std::fs::write(dir.join(n), c).expect("write");
        }
        Fixture(dir)
    }
}
