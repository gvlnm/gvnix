use crate::args::{Display, Follow, TailArgs};
use crate::upstream::{Mode, chunks};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{ChunkIter, Output};
use memchr::{memchr_iter, memrchr};
use std::time::Duration;

// `tail`: write the last part of each operand (or the stage input).
//
// The order of headers and errors is GNU's: a header only for an operand that opened,
// `cannot open … for reading` / `error reading …` as each happens, processing continuing
// with the next operand (spec card §7) — except where the reference itself stops, which is
// exactly inside `dump_remainder` (see `Abort`).
//
// The reading itself takes one of two shapes, chosen by what the input can do:
//
// | the input | how the last N units are found |
// |---|---|
// | a regular file — an operand or the stage input | GNU's own backwards walk: `skip_sized` to the end, then `unread` one `BUFSIZ` block at a time (`file_lines`, `tail_bytes`). api-0.19 made `unread` work on an operand's descriptor too. |
// | a pipe, FIFO, socket, character device, `/proc` file, in-process edge | the ring buffer of GNU's `pipe_lines`/`pipe_bytes` (`upstream::chunks`, spec card §7.2) |

/// The block of the backwards walk — GNU's `BUFSIZ` (`file_lines`: "reading 'BUFSIZ' bytes
/// at a time", tail.c:506-507; the reads at 534 and 582). It is also the alignment: GNU's
/// first block is `(end - start) % BUFSIZ` so the rest land on block boundaries; `unread`
/// gives the same by seeking back the same amount each step.
const BUFSIZ: u64 = 8192;

/// The largest chunk a copy asks the input for. GNU's copies read `BUFSIZ`
/// (`dump_remainder`'s `MIN (n_remaining, BUFSIZ)`, tail.c:440; `start_bytes`/
/// `start_lines` at 848, 885), and so do we — but only as a *bound*: the core's own read
/// unit is 128 KiB (`input.rs:16`), and asking it for 8 KiB at a time measured worse
/// (`tail-c-big` 0.92 → 1.15 ms, `tail-1` 0.85 → 0.99 ms in the gate's own run). What
/// must be `BUFSIZ` is the walk above, where one step is a seek and a scan, and where
/// asking for more would read bytes the walk does not need.
const BLOCK: usize = 128 * 1024;

/// Why an operand's read stopped.
enum Abort {
    /// Downstream closed: not an error (04 §4).
    Stopped,
    Cancelled,
    /// A read failure the reference reports with `error (0, …)` and then goes on to the
    /// next file: `pipe_lines` (tail.c:678), `pipe_bytes` (805), `start_lines` (890),
    /// `start_bytes` (853), and `file_lines`' own probe reads (537, 585).
    Io(std::io::Error),
    /// A read failure the reference reports with `error (EXIT_FAILURE, …)`, which ends the
    /// program there and then: `dump_remainder` (tail.c:445-446). Measured in the reference
    /// container: `cargo xtask gnu-run tail -- -c +1 /etc /nope` prints the header and the
    /// `/etc` error and says nothing about `/nope`, while `-c 10 /etc /nope` (which goes
    /// the `pipe_bytes` way) reports both.
    IoFatal(std::io::Error),
}

pub fn run(a: &TailArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version`: print and finish. glibc prints from inside the option loop,
    // so nothing else is looked at. The text is ours — NOTES.md.
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }

    // A diagnostic from inside the option loop (a rejected count, a digit out of context,
    // a bad `-s`/`--pid`/obsolete number): one message, exit 1, no `Try 'tail --help'`
    // line, and nothing read — so it is an error record, not a `UsageError`.
    if let Some(message) = &a.error {
        io.err_record(ErrRecord::new(crate::Tail::META.name, message.clone()));
        return Ok(io.status());
    }

    // The three warnings `parse_options` ends with (tail.c:2237-2254), printed before any
    // file is opened. None of them changes the exit status, so they go to the error port
    // as text, not as error records — and the output is flushed first, as glibc's
    // `error()` does (04 §4). Measured against GNU 9.4: `tail --retry f` warns and exits
    // 0; `tail -f --retry f` warns that --retry only covers the initial open; `tail --pid=1
    // f` warns that the PID is ignored without following.
    if a.retry {
        if !a.follow.on() {
            // `reopen_inaccessible_files = false` with the warning: `--retry` is off.
            warn(
                io,
                "warning: --retry ignored; --retry is useful only when following",
            );
        } else if a.follow == Follow::Descriptor {
            warn(io, "warning: --retry only effective for the initial open");
        }
    }
    if a.pid != 0 && !a.follow.on() {
        warn(
            io,
            "warning: PID ignored; --pid=PID is useful only when following",
        );
    }

    // "Don't read anything if we'll never output anything." (`tail.c` main, before any
    // file is opened or any header is printed: `tail -n 0 missing` exits 0.) With
    // following the test is `! n_units && ! forever && ! from_start`, so `-f -n 0` reads
    // nothing now but still follows (measured: `tail -f -n 0 f` prints what is appended).
    if a.mode.prints_nothing() && !a.follow.on() {
        return Ok(io.status());
    }

    // `tail.c:2357-2358`: with `--follow=name` there must be a name to follow, and it is
    // said before anything is opened or read: `error (EXIT_FAILURE, 0,
    // _("cannot follow %s by name"), quoteaf ("-"))`. The decision is `parse`'s
    // (`TailArgs::name_required`) because it is a check after the option loop: with
    // api-0.80 a cut must not take it, and `parse` is where the cut is known
    // (NOTES.md, "In-loop and post-loop checks").
    if a.name_required {
        io.err_record(ErrRecord::new(
            crate::Tail::META.name,
            format!(
                "cannot follow {} by name",
                quote_name(OsStr::new("-"), QuoteStyle::ShellEscapeAlways)
            ),
        ));
        return Ok(io.status());
    }

    // `parse_options` ends with the `--pid` check that needs the system: where `kill (pid, 0`
    // says ENOSYS, GNU warns once and forgets the pid (tail.c:2248-2254).
    if a.pid != 0 && a.follow.on() && ctx.pid_alive(a.pid).is_none() {
        warn(io, "warning: --pid=PID is not supported on this system");
    }

    let term = if a.zero { 0u8 } else { b'\n' };
    // §7.4: headers with more than one operand, always with `-v`, never with `-q`; the
    // count is of operands, as `tail.c` decides before opening anything.
    let headers = a.verbose || (!a.quiet && a.operands.len() > 1);
    // GNU's `write_header` (tail.c:402-408) keeps `first_file` in a static: the blank line
    // before a header is skipped for the first one *of the run*, including any the follow
    // loop prints. `first` plays that part.
    let mut first = true;
    let mut buf: Vec<u8> = Vec::with_capacity(64);
    let follow_on = a.follow.on();
    let mut specs: Vec<Spec> = Vec::new();
    // Asked before anything is opened: a link that is there later was put there.
    let links = a.follow.on()
        && a.operands.iter().any(|o| {
            o != "-"
                && ctx
                    .fs()
                    .metadata(Path::new(o), false)
                    .is_ok_and(|m| m.kind == FileKind::Symlink)
        });

    for src in io.open_operands(ctx, &a.operands) {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let mut sp = match src {
            Ok(o) => Spec::opened(o),
            Err(e) => {
                cannot_open(io, e.path(), e.io());
                // With following, an operand that did not open stays on the list: with
                // `--retry`/`-F` it is opened again later (tail.c:1959-1971); without it,
                // it is given up on.
                if follow_on {
                    let mut s = Spec::unopened(e.path().as_os_str(), e.io());
                    // tail.c:1957-1968: `f->tailable = !(reopen_inaccessible_files &&
                    // fd == -1)`, and with following `f->ignore = ! reopen_inaccessible_files`.
                    s.tailable = !a.retry;
                    s.ignore = !a.retry;
                    specs.push(s);
                }
                continue;
            }
        };
        if headers {
            let mut hd = Headers {
                first: &mut first,
                buf: &mut buf,
            };
            if !hd.write(io, &sp.label) {
                return Ok(Status::OK);
            }
        }

        let r = one(a, ctx, io, &mut sp, term);
        let ok = match r {
            Ok(()) => true,
            Err(Abort::Stopped) => return Ok(Status::OK),
            Err(Abort::Cancelled) => return Ok(Status::cancelled()),
            Err(Abort::Io(e)) => {
                error_reading(io, &sp.label, sp.path(), &e);
                false
            }
            // `dump_remainder`'s `error (EXIT_FAILURE, …)`: the program ends at this
            // operand, and the remaining operands are never reached.
            Err(Abort::IoFatal(e)) => {
                error_reading(io, &sp.label, sp.path(), &e);
                return Ok(io.status());
            }
        };
        if !follow_on {
            continue;
        }
        // tail.c:1993-2016, the part of `tail_file` that only runs with `-f`/`-F`:
        // `f->errnum = ok - 1`, a descriptor that is not one of the types following works
        // on is refused in GNU's words (`f->ignore = ! reopen_inaccessible_files`, so
        // `--retry` alone is enough to keep the name on the list), and an operand whose
        // read failed is closed.
        sp.errnum = if ok { None } else { Some(-1) };
        if !sp.is_tailable_kind() {
            sp.tailable = false;
            sp.ignore = !a.retry;
            note(
                io,
                &format!(
                    "{}: cannot follow end of this type of file{}",
                    quote_name(
                        crate::platform::os_from_bytes(&sp.label).as_os_str(),
                        QuoteStyle::ShellEscape,
                    ),
                    if sp.ignore {
                        "; giving up on this name"
                    } else {
                        ""
                    }
                ),
            );
        }
        if !ok {
            // `f->ignore = ! reopen_inaccessible_files; close_fd (fd); f->fd = -1;`
            sp.ignore = !a.retry;
            sp.input = None;
        }
        specs.push(sp);
    }

    if follow_on {
        let hd = Headers {
            first: &mut first,
            buf: &mut buf,
        };
        return follow(a, ctx, io, &mut specs, links, headers, hd);
    }
    Ok(io.status())
}

/// A `warning:` line from the option loop (GNU's `error (0, 0, _("warning: …"))`): the
/// error port, with the program prefix — which `err_record` would add but also turn the
/// status to 1, and a warning does not (measured: `tail --retry f` exits 0). The output
/// is flushed first, as glibc's `error()` does (04 §4).
fn warn(io: &mut StageIo, text: &str) {
    note(io, text);
}

/// One of GNU's `error (0, …)` diagnostics, which reach the error port but do **not**
/// change the exit status: the option loop's warnings, `f: file truncated`, and every
/// word of `recheck` ("has appeared", "has become inaccessible", …). An `ErrRecord`
/// would set the status to 1 (`StageIo::err_record`) and could be routed by `--err_*`,
/// which is right for the two I/O diagnostics and wrong for these.
fn note(io: &mut StageIo, text: &str) {
    io.out().flush();
    let line = format!("{}: {text}", crate::Tail::META.name);
    if io.err().line(line.as_bytes()) == Flow::Stop {
        return;
    }
    io.err().flush();
}

/// One operand, one mode. `sp` is the operand as opened by the loop in `run`; the same
/// code runs with and without following (spec card §7.1 point 6: "the start (`-n N`) is
/// the same code as without `-f`").
fn one(
    a: &TailArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
    sp: &mut Spec,
    term: u8,
) -> Result<(), Abort> {
    let Some(input) = sp.input.as_mut() else {
        return Ok(()); // no descriptor: the open failed, and `run` said so
    };
    // What the input is decides the way round, exactly as `tail_lines`/`tail_bytes` decide
    // between `file_lines`, `pipe_lines`/`pipe_bytes` and a seek by looking at `fstat`
    // (tail.c:1806-1930): a regular file (or a directory, whose descriptor seeks even
    // though reading it fails) can be walked backwards and seeked into; anything else is
    // read once, keeping only what is asked for.
    let meta = sp.meta.clone();
    let regular = meta.as_ref().is_some_and(|m| m.kind == FileKind::File);
    let seekable = regular || meta.as_ref().is_some_and(|m| m.kind == FileKind::Dir);
    let out = io.out();
    match a.mode {
        // `-n +N`: `start_lines` (skip N−1 lines, printing the part of the block after the
        // last one skipped) and then `dump_remainder`. Nothing is held.
        Mode::FromStartLines(k) => skip_lines_then_copy(&mut input.chunks(), out, term, k, ctx),
        // `-c +N`: `tail_bytes` seeks (`xlseek (fd, n_bytes, SEEK_CUR)`, tail.c:1819-1823)
        // when the descriptor is seekable and then prints the rest; on a pipe it reads the
        // bytes past (`start_bytes`).
        Mode::FromStartBytes(k) if seekable => {
            let mut it = input.chunks();
            // Every read of this path is `dump_remainder`'s, so every read failure ends the
            // run — which is what `-c +1 /etc` does (measured in the container).
            let hi = match end_of_file(&mut it) {
                Ok(h) => h,
                Err(Abort::Io(e)) => return Err(fatal(e)),
                Err(other) => return Err(other),
            };
            if k >= hi {
                return Ok(()); // an empty input, or a start at or past its end
            }
            // `skip_sized` left the descriptor at the end; back up to the byte to start
            // at, which is the same seek as GNU's `lseek (fd, n_bytes, SEEK_CUR)` from the
            // position the read had reached. Everything `end_of_file` counted may be given
            // back, including all of it (`-c +0`, `-c +1`).
            it.unread(hi - k);
            // `dump_remainder` with the exact count left (`tail_bytes` passes
            // COPY_TO_EOF here, but the count is known, and asking the input for no more
            // than the file holds is what GNU's own read size then is).
            copy_n(&mut it, out, hi - k, ctx)
        }
        Mode::FromStartBytes(k) => skip_bytes_then_copy(&mut input.chunks(), out, k, ctx),
        // The last N lines or bytes.
        Mode::LastLines(n) if regular => rewind_lines(input, out, term, n, ctx),
        Mode::LastBytes(n) if regular => rewind_bytes(input, out, n, ctx),
        Mode::LastLines(n) => ring_lines(input, out, term, n, ctx),
        Mode::LastBytes(n) => {
            // A directory's descriptor can be seeked (GNU's `lseek (fd, -n_bytes,
            // SEEK_END)`, tail.c:1841), so its read failure arrives from
            // `dump_remainder` and stops the run — measured against the reference on the
            // file system the tests live on. On the container's own `/etc` (an overlay)
            // that seek fails and GNU takes `pipe_bytes`, which continues; NOTES.md lists
            // both answers. Anywhere else (a pipe, a FIFO, a socket, a device) the ring's
            // read error is `pipe_bytes`' `error (0, …)` and the run goes on.
            let dir = meta.as_ref().is_some_and(|m| m.kind == FileKind::Dir);
            ring_bytes(input, out, n, ctx).map_err(|e| match e {
                Abort::Io(e) if dir => Abort::IoFatal(e),
                other => other,
            })
        }
    }
}

/// Marks a read failure as `dump_remainder`'s: `error (EXIT_FAILURE, errno,
/// _("error reading %s"), …)` (tail.c:445-446) exits, so the run stops at this operand.
fn fatal(e: std::io::Error) -> Abort {
    Abort::IoFatal(e)
}

// ------------------------------------------------------------------------ the ring

fn ring_lines(
    input: &mut Input,
    out: &mut Output,
    term: u8,
    n: u64,
    ctx: &RunCtx,
) -> Result<(), Abort> {
    let mut ring = chunks::LineRing::new(term, n);
    match ring
        .fill(&mut input.chunks(), &|| ctx.cancelled())
        .map_err(Abort::Io)?
    {
        chunks::Filled::Cancelled => return Err(Abort::Cancelled),
        chunks::Filled::Complete => {}
    }
    if ring.write(out) == Flow::Stop {
        return Err(Abort::Stopped);
    }
    Ok(())
}

fn ring_bytes(input: &mut Input, out: &mut Output, n: u64, ctx: &RunCtx) -> Result<(), Abort> {
    let mut ring = chunks::ByteRing::new(n);
    match ring
        .fill(&mut input.chunks(), &|| ctx.cancelled())
        .map_err(Abort::Io)?
    {
        chunks::Filled::Cancelled => return Err(Abort::Cancelled),
        chunks::Filled::Complete => {}
    }
    if ring.write(out) == Flow::Stop {
        return Err(Abort::Stopped);
    }
    Ok(())
}

// ----------------------------------------------- the stage input: rewind and read again

/// The last `n` bytes of a regular file — an operand or the stage input: move to its end
/// by its size (`skip_sized`, the equivalent of `lseek (fd, 0, SEEK_END)`), give back
/// `n` of those bytes, print them. One read of `n` bytes, which is exactly what
/// `tail_bytes` does on a seekable file: `usable_st_size` then `lseek (fd, -n_bytes,
/// SEEK_END)` (tail.c:1839-1841) and `dump_remainder` (1861).
fn rewind_bytes(input: &mut Input, out: &mut Output, n: u64, ctx: &RunCtx) -> Result<(), Abort> {
    let mut it = input.chunks();
    let hi = end_of_file(&mut it)?;
    if n == 0 || hi == 0 || it.unread(n.min(hi)) == 0 {
        return Ok(()); // an empty input, or nothing before this operand's start
    }
    copy_n(&mut it, out, n, ctx)
}

/// The last `n` lines of a regular file, as `file_lines` does it (tail.c:515-590):
/// `BUFSIZ` blocks backwards, each one scanned in place with `memrchr`, stopping at the
/// block that holds the boundary. Nothing is copied and nothing is allocated per block.
///
/// `n` is at least 1: a zero count never reaches here (`Mode::prints_nothing`).
fn rewind_lines(
    input: &mut Input,
    out: &mut Output,
    term: u8,
    n: u64,
    ctx: &RunCtx,
) -> Result<(), Abort> {
    let mut it = input.chunks();
    let hi = end_of_file(&mut it)?;
    if hi == 0 {
        return Ok(()); // an empty operand
    }
    // Offsets are counted from the start of *this operand's* data, which for a shared
    // stdin may begin partway into the file; `hi` is its length. `lo` is the lowest offset
    // examined so far (nothing at first, so `hi`), `pos` where the descriptor sits, and
    // `prev` the length of the block last read. After each round `pos = lo + prev`: the
    // descriptor is at the end of the block just read, which is the top of the examined
    // region — so one more block back is a step of `prev + blk`. That is GNU's
    // `xlseek (fd, pos, SEEK_SET)` with `pos -= BUFSIZ`, and the same alignment of the
    // first, possibly short block ((end - start) % BUFSIZ, tail.c:527).
    let mut lo = hi;
    let mut pos: u64 = hi;
    let mut prev: u64 = 0;
    // Where to start printing. `file_lines` decrements `n_lines` when it *finds* a
    // delimiter and stops at the first one where the count reaches zero, and it subtracts
    // one up front for a file that does not end with the delimiter (tail.c:542-543: "Count
    // the incomplete line on files that don't end with a newline"). So the boundary is the
    // (n+1)-th delimiter from the end when the data ends with its delimiter, and the n-th
    // when it does not.
    let mut want: Option<u64> = None;
    let mut terms: u64 = 0; // delimiters counted, nearest the end first
    let mut from: Option<u64> = None;
    while lo > 0 && from.is_none() {
        if ctx.cancelled() {
            return Err(Abort::Cancelled);
        }
        let blk = BUFSIZ.min(lo);
        let gave = it.unread(prev + blk);
        if gave == 0 {
            break; // nothing to give back
        }
        // `unread` clamps at the start of the data, so `gave` may be less than asked for;
        // the part of it that has not been examined is what follows.
        let base = pos - gave;
        let new = gave - prev;
        if new == 0 {
            break;
        }
        let next = match it.next_chunk_max(new as usize) {
            None => break,
            Some(Err(e)) => return Err(Abort::Io(e)), // `file_lines`' read error: not fatal
            Some(Ok(c)) => c,
        };
        if next.is_empty() {
            break;
        }
        let len = next.len() as u64;
        pos = base + len;
        lo = base;
        let w =
            *want.get_or_insert_with(|| n.saturating_add(u64::from(chunks::ends_with(next, term))));
        // The block's delimiters, nearest the end first, in place.
        let need = w - terms;
        let mut end = next.len();
        let mut seen: u64 = 0;
        let mut hit: Option<usize> = None;
        while let Some(i) = memrchr(term, &next[..end]) {
            seen += 1;
            if seen == need {
                hit = Some(i);
                break;
            }
            if i == 0 {
                break;
            }
            end = i;
        }
        if let Some(i) = hit {
            // `file_lines` writes the part of the block after that newline straight from
            // its buffer (tail.c:559-561) and only then calls `dump_remainder` for what
            // follows the block — the descriptor is already there. No seek, no re-read.
            if out.bytes(&next[i + 1..]) == Flow::Stop {
                return Err(Abort::Stopped);
            }
            from = Some(base + i as u64 + 1);
        }
        terms += seen;
        prev = len;
    }
    // Fewer lines than asked for: print all of the operand's data, which is what
    // `file_lines` does when it reaches `pos == start_pos` (tail.c:570-577).
    // The last line of an unterminated file is one of the n, so `want` is unreachable here
    // only when the whole data is one line or fewer.
    // Two endings, and `file_lines` has the same two. If the boundary was found, its
    // block has been written out to its end and the descriptor sits just after it, so the
    // rest is `dump_remainder (…, end_pos - (pos + bytes_read))` (tail.c:563). If it was
    // never found, the data is shorter than the request: seek back to the start of the
    // data and print `end_pos` bytes (574-576).
    if from.is_none() && pos > 0 {
        it.unread(pos);
    }
    let left = if from.is_some() { hi - pos } else { hi };
    // Both reads are `dump_remainder`'s: fatal.
    copy_n(&mut it, out, left, ctx)
}

// ---------------------------------------------------------------- copy and skip

/// `dump_remainder (…, COPY_TO_EOF)`: the rest of the input, byte for byte. A read
/// failure here is `error (EXIT_FAILURE, errno, _("error reading %s"), …)`
/// (tail.c:445-446): the program stops at this operand.
fn copy_to_end(it: &mut ChunkIter, out: &mut Output, ctx: &RunCtx) -> Result<(), Abort> {
    loop {
        if ctx.cancelled() {
            return Err(Abort::Cancelled);
        }
        match it.next_chunk() {
            None => return Ok(()),
            Some(Err(e)) => return Err(fatal(e)),
            Some(Ok(c)) => {
                if out.bytes(c) == Flow::Stop {
                    return Err(Abort::Stopped);
                }
            }
        }
    }
}

/// Copies at most `n` bytes (`dump_remainder` with a byte count): fatal, as above.
fn copy_n(it: &mut ChunkIter, out: &mut Output, n: u64, ctx: &RunCtx) -> Result<(), Abort> {
    let mut left = n;
    while left > 0 {
        if ctx.cancelled() {
            return Err(Abort::Cancelled);
        }
        match it.next_chunk_max(BLOCK.min(left as usize)) {
            None => return Ok(()),
            Some(Err(e)) => return Err(fatal(e)),
            Some(Ok(c)) => {
                left -= c.len() as u64;
                if out.bytes(c) == Flow::Stop {
                    return Err(Abort::Stopped);
                }
            }
        }
    }
    Ok(())
}

/// Skips `n` bytes and copies the rest. The skip is `start_bytes` (its read error is
/// `error (0, …)`, tail.c:853, and the operand is left); the copy is `dump_remainder`
/// (fatal). Only a non-seekable input comes here: `tail_bytes` seeks otherwise.
fn skip_bytes_then_copy(
    it: &mut ChunkIter,
    out: &mut Output,
    n: u64,
    ctx: &RunCtx,
) -> Result<(), Abort> {
    let mut left = n;
    while left > 0 {
        if ctx.cancelled() {
            return Err(Abort::Cancelled);
        }
        // `next_chunk_max` so a pipe is never read past the bytes being skipped, as
        // GNU's `start_bytes` reads BUFSIZ at a time and stops inside one.
        match it.next_chunk_max(BLOCK) {
            None => return Ok(()), // EOF before the count: nothing to print
            Some(Err(e)) => return Err(Abort::Io(e)),
            Some(Ok(c)) => {
                let take = (c.len() as u64).min(left);
                left -= take;
                if take < c.len() as u64 {
                    // "Print extra characters if there are any" (`start_bytes`): the part
                    // of the chunk after the count.
                    if out.bytes(&c[take as usize..]) == Flow::Stop {
                        return Err(Abort::Stopped);
                    }
                    return copy_to_end(it, out, ctx);
                }
            }
        }
    }
    copy_to_end(it, out, ctx)
}

/// Skips `k` lines — moving past the `k`-th delimiter — and copies the rest:
/// `start_lines` (a read error there is `error (0, …)`, tail.c:890) and then
/// `dump_remainder` (fatal). With `k == 0` the whole thing is `dump_remainder`, which is
/// why `-n +1 dir f` stops while `-n +2 dir f` goes on (both measured in the container).
fn skip_lines_then_copy(
    it: &mut ChunkIter,
    out: &mut Output,
    term: u8,
    k: u64,
    ctx: &RunCtx,
) -> Result<(), Abort> {
    if k == 0 {
        return copy_to_end(it, out, ctx);
    }
    let mut left = k;
    loop {
        if ctx.cancelled() {
            return Err(Abort::Cancelled);
        }
        match it.next_chunk() {
            None => return Ok(()), // fewer than k lines: `start_lines` returns EOF
            Some(Err(e)) => return Err(Abort::Io(e)),
            Some(Ok(c)) => {
                for i in memchr_iter(term, c) {
                    if left == 1 {
                        if out.bytes(&c[i + 1..]) == Flow::Stop {
                            return Err(Abort::Stopped);
                        }
                        return copy_to_end(it, out, ctx);
                    }
                    left -= 1;
                }
            }
        }
    }
}

/// for a regular file is at most a block.
fn end_of_file(it: &mut ChunkIter) -> Result<u64, Abort> {
    let mut hi = it.skip_sized();
    while let Some(c) = it.next_chunk() {
        match c {
            Ok(c) => hi += c.len() as u64,
            Err(e) => return Err(Abort::Io(e)),
        }
    }
    Ok(hi)
}

// ---------------------------------------------------------------------- diagnostics

/// `tail.c`: `error (0, errno, _("cannot open %s for reading"), quoteaf (filename))`.
fn cannot_open(io: &mut StageIo, path: &Path, e: &std::io::Error) {
    record(
        io,
        format!(
            "cannot open {} for reading: {}",
            quote_name(path.as_os_str(), QuoteStyle::ShellEscapeAlways),
            error_text(e)
        ),
        Some(path),
        e,
    );
}

/// `tail.c`: `error (0, errno, _("error reading %s"), quoteaf (filename))`. The label is
/// `standard input` for the stage input, which is what GNU quotes there.
fn error_reading(io: &mut StageIo, label: &[u8], path: &Path, e: &std::io::Error) {
    record(
        io,
        format!(
            "error reading {}: {}",
            quote_name(
                crate::platform::os_from_bytes(label).as_os_str(),
                QuoteStyle::ShellEscapeAlways
            ),
            error_text(e)
        ),
        Some(path),
        e,
    );
}

/// One of `tail`'s two diagnostics (api-0.32, 04 §8): `soft_error` prints GNU's
/// `<applet>: <path>: <strerror>` and has no room for `cannot open … for reading` /
/// `error reading …` (head's CONTRACT_REQUEST.md §2, declined), so the message is ours —
/// but the record gets the same `errno`/`code` `soft_error` fills, through
/// `ErrRecordExt::io`, so `--err_Missing="errno = 'ENOENT'"` can route it.
fn record(io: &mut StageIo, message: String, path: Option<&Path>, e: &std::io::Error) -> Flow {
    let mut r = ErrRecord::new(crate::Tail::META.name, message);
    if let Some(p) = path {
        r = r.path(p);
    }
    r = r.io(e);
    io.err_record(r)
}

// ---------------------------------------------------------------- following (M5)

/// The longest single wait between rounds: 04 §8 "Following files" — "Wait in short steps
/// (≤ 200 ms) and between them check `ctx.cancelled()` and `io.out().reader_gone()`".
const STEP: Duration = Duration::from_millis(200);

/// One operand of a following run — `struct File_spec` (tail.c:113-140) with the fields
/// this implementation carries.
///
/// `pos` is how far the operand's data has been accounted for; the descriptor is left
/// there at the end of every read (which is what makes "read what is new" a matter of
/// giving one byte back and re-reading it — see `drain_new`).
struct Spec {
    /// The operand as given (`-` for the stage input).
    name: OsString,
    /// GNU's `pretty_name` (tail.c:183-191): every message and header about the stage
    /// input names it `standard input`.
    label: Vec<u8>,
    /// The operand is the stage input: it has no name to re-open or stat.
    stdin: bool,
    /// The descriptor; `None` is GNU's `f->fd == -1`.
    input: Option<Input>,
    /// What the file was when the descriptor was opened — the `fstat` the core takes at
    /// the open (`Input::meta`): kind, size, `st_dev`, `st_ino`.
    meta: Option<FileMeta>,
    pos: u64,
    /// GNU's `f->tailable` (tail.c:1957: `!(reopen_inaccessible_files && fd == -1)`, and
    /// false for a type following does not work on).
    tailable: bool,
    /// GNU's `f->ignore`: give up on this name.
    ignore: bool,
    /// GNU's `f->errnum`: the errno of the last failed open or read (`None` is 0), with
    /// the one thing GNU branches on kept separate: whether it was "no such file".
    errnum: Option<i32>,
    err_gone: bool,
    /// A link stood in place of the file at the last look, and it was said.
    link_said: bool,
    /// Something not to be followed stood there: the name is looked at until a file is back.
    awaited: bool,
}

impl Spec {
    /// An operand the loop opened. `pos` starts at 0; the first read (the `-n N` pass) is
    /// what moves it, in `drain_new` for the follow phase only — the initial pass leaves
    /// the descriptor at the end of the data, which `pos` follows by the size the core
    /// reported for it.
    fn opened(op: Operand) -> Spec {
        let mut s = Spec {
            name: op.name.clone(),
            label: if op.is_stdin() {
                b"standard input".to_vec()
            } else {
                op.name.as_encoded_bytes().to_vec()
            },
            stdin: op.is_stdin(),
            input: Some(op.input),
            meta: None,
            pos: 0,
            tailable: true,
            ignore: false,
            errnum: None,
            err_gone: false,
            link_said: false,
            awaited: false,
        };
        s.meta = s.input.as_mut().and_then(|i| i.meta());
        // Where the first pass leaves the descriptor: at the end of what the file held
        // then. `tail.c` keeps the same number (`f->size`, set by `record_open_fd`).
        s.pos = s.meta.as_ref().map_or(0, |m| m.size);
        s
    }

    /// An operand whose open failed (tail.c:1959-1971).
    fn unopened(name: &OsStr, e: &std::io::Error) -> Spec {
        Spec {
            name: name.to_os_string(),
            label: name.as_encoded_bytes().to_vec(),
            stdin: name == "-",
            input: None,
            meta: None,
            pos: 0,
            tailable: true,
            ignore: false,
            errnum: raw_errno(e),
            err_gone: e.kind() == std::io::ErrorKind::NotFound,
            link_said: false,
            awaited: false,
        }
    }
    fn path(&self) -> &Path {
        Path::new(&self.name)
    }

    /// GNU's `f->fd != -1`.
    fn open(&self) -> bool {
        self.input.is_some()
    }

    /// The name of this operand in a message, quoted as the reference quotes it.
    fn quoted(&self, style: QuoteStyle) -> String {
        quote_name(
            crate::platform::os_from_bytes(&self.label).as_os_str(),
            style,
        )
    }

    /// `S_ISREG` (tail.c:2001, 1398): the size comparisons are about a regular file.
    fn is_regular(&self) -> bool {
        self.meta.as_ref().is_some_and(|m| m.kind == FileKind::File)
    }

    /// `IS_TAILABLE_FILE_TYPE` (tail.c:100-101): regular, FIFO, socket or character
    /// device. An input with no metadata at all is the core's own in-process edge, which
    /// is a pipe — and `S_ISFIFO` is in that set, so the answer is GNU's.
    fn is_tailable_kind(&self) -> bool {
        match self.meta.as_ref().map(|m| m.kind) {
            None => true,
            Some(k) => Spec::is_tailable(k),
        }
    }

    /// `IS_TAILABLE_FILE_TYPE` (tail.c:100-101).
    fn is_tailable(k: FileKind) -> bool {
        matches!(
            k,
            FileKind::File | FileKind::Fifo | FileKind::Socket | FileKind::Char
        )
    }
}

/// The errno of an I/O error, as `tail.c` keeps one (`f->errnum`), for the comparisons
/// that decide whether a change is worth reporting.
fn raw_errno(e: &std::io::Error) -> Option<i32> {
    e.raw_os_error()
}

/// `f->ino != new_stats.st_ino || f->dev != new_stats.st_dev` (tail.c:1045-1055): the
/// name now stands for a different file.
fn replaced(now: Option<&FileMeta>, was: Option<&FileMeta>) -> bool {
    match (now, was) {
        (Some(n), Some(w)) => match (n.inode, w.inode, n.dev, w.dev) {
            (Some(a), Some(b), Some(c), Some(d)) => a != b || c != d,
            _ => false,
        },
        _ => false,
    }
}

/// GNU's `write_header` (tail.c:402-408): a blank line before every header but the first
/// of the run — the `first_file` flag is a static there, so it spans the first pass and
/// the follow loop. False means the output is closed.
struct Headers<'a> {
    first: &'a mut bool,
    buf: &'a mut Vec<u8>,
}

impl Headers<'_> {
    fn write(&mut self, io: &mut StageIo, label: &[u8]) -> bool {
        if !*self.first && io.out().bytes(b"\n") == Flow::Stop {
            return false;
        }
        self.buf.clear();
        self.buf.extend_from_slice(b"==> ");
        self.buf.extend_from_slice(label);
        self.buf.extend_from_slice(b" <==\n");
        if io.out().bytes(self.buf) == Flow::Stop {
            return false;
        }
        *self.first = false;
        true
    }
}

/// Whether two `st_mtime`s say the same thing — `timespec_cmp (f[i].mtime,
/// get_stat_mtime (&stats)) == 0` (tail.c:1177). A platform that reports no mtime never
/// answers "unchanged", so the read is attempted.
fn same_time(now: Option<i64>, was: Option<i64>) -> bool {
    matches!((now, was), (Some(a), Some(b)) if a == b)
}

/// Opens one operand by name the way the operand loop in `run` does, so the authorization,
/// the metadata and the error are the core's. Returns the descriptor and the `fstat` taken
/// at the open.
fn open_operand(
    ctx: &RunCtx,
    io: &mut StageIo,
    path: &Path,
) -> Result<(Input, Option<FileMeta>), std::io::Error> {
    let name = path.as_os_str().to_os_string();
    let mut ops = io.open_operands(ctx, std::slice::from_ref(&name));
    match ops.next() {
        Some(Ok(mut op)) => {
            let meta = op.input.meta();
            Ok((op.input, meta))
        }
        Some(Err(e)) => Err(match e.io().raw_os_error() {
            Some(r) => std::io::Error::from_raw_os_error(r),
            None => std::io::Error::other(e.io().to_string()),
        }),
        None => Err(std::io::Error::other("no operand")),
    }
}

/// GNU's `recheck` (tail.c:946-1073): open the name again, look at what it is now, and
/// say what changed. Reached every round while following by *name* (`-F`,
/// `--follow=name`), and while following a descriptor that was lost and `--retry` keeps
/// on the list. Every message here is an `error (0, …)`: none of them changes the exit
/// status, so they go through `note`, not `record`.
///
/// `no_links`: no operand was a link at the start (GNU's inotify case). A link that stands
/// there now was put there in place of the file, and is not followed: its target may be
/// anything (CVE-2026-35345 is uutils' version of this).
fn recheck(a: &TailArgs, io: &mut StageIo, ctx: &RunCtx, sp: &mut Spec, no_links: bool) {
    let name_mode = a.follow == Follow::Name;
    let was_tailable = sp.tailable;
    let prev_errnum = sp.errnum;
    let prev_gone = sp.err_gone;
    // Looked at before it is opened: the open of a FIFO, or of a link to one, waits for a
    // writer, and every other operand with it. GNU opens with O_NONBLOCK.
    let standing = ctx.fs().metadata(sp.path(), false);
    if no_links {
        if matches!(&standing, Ok(m) if m.kind == FileKind::Symlink) {
            // GNU sets `ignore` too, but its next event for the name looks again: the name is
            // followed once more when a file is back (measured, `-F` and `--follow=name`).
            let dangling = a.retry && ctx.fs().metadata(sp.path(), true).is_err();
            if dangling
                && !matches!(ctx.fs().metadata(sp.path(), false), Ok(m) if m.kind == FileKind::Symlink)
            {
                // The link went away between the two calls, so it was not its target that is
                // missing. The next round looks once more, and says what became of the name.
                return;
            }
            sp.tailable = !dangling;
            sp.errnum = Some(-1);
            sp.err_gone = false;
            sp.input = None;
            sp.awaited = true;
            if !sp.link_said {
                sp.link_said = true;
                note(
                    io,
                    &format!(
                        "{} has been replaced with an untailable symbolic link",
                        sp.quoted(QuoteStyle::ShellEscapeAlways)
                    ),
                );
            }
            return;
        }
        sp.link_said = false;
    }
    if sp.is_regular()
        && ctx
            .fs()
            .metadata(sp.path(), true)
            .is_ok_and(|m| m.kind == FileKind::Fifo)
    {
        // GNU follows it. Here its reads could wait too, so a FIFO in place of a file is
        // said once and left alone until something else stands there.
        sp.tailable = false;
        sp.errnum = Some(-1);
        sp.err_gone = false;
        sp.input = None;
        sp.awaited = true;
        if was_tailable || prev_errnum != Some(-1) {
            note(
                io,
                &format!(
                    "{} has been replaced with an untailable file",
                    sp.quoted(QuoteStyle::ShellEscapeAlways)
                ),
            );
        }
        return;
    }
    let opened = open_operand(ctx, io, sp.path());
    if no_links
        && let Ok(now) = ctx.fs().metadata(sp.path(), false)
        && let Ok((_, meta)) = &opened
        && (now.kind == FileKind::Symlink || replaced(meta.as_ref(), Some(&now)))
    {
        // The name changed between the two calls, so what was opened may have come through a
        // link. The next round looks once more.
        return;
    }
    if standing.is_ok() {
        sp.awaited = false;
    }
    let (input, meta) = match opened {
        Ok(v) => v,
        Err(e) => {
            // `f->tailable = !(reopen_inaccessible_files && fd == -1)`; the two messages
            // are GNU's, and only when the change is worth telling (tail.c:977-1001).
            sp.errnum = raw_errno(&e);
            sp.err_gone = e.kind() == std::io::ErrorKind::NotFound;
            sp.tailable = !a.retry;
            if !sp.tailable {
                if was_tailable {
                    note(
                        io,
                        &format!(
                            "{} has become inaccessible: {}",
                            sp.quoted(QuoteStyle::ShellEscapeAlways),
                            error_text(&e)
                        ),
                    );
                }
            } else if prev_errnum != sp.errnum {
                note(
                    io,
                    &format!("{}: {}", sp.quoted(QuoteStyle::ShellEscape), error_text(&e)),
                );
            }
            // `close_fd (fd); close_fd (f->fd); f->fd = -1;` (tail.c:1024-1029).
            sp.input = None;
            return;
        }
    };
    sp.tailable = true;
    let untailable = !matches!(
        meta.as_ref().map(|m| m.kind),
        None | Some(FileKind::File)
            | Some(FileKind::Fifo)
            | Some(FileKind::Socket)
            | Some(FileKind::Char)
    );
    if untailable {
        sp.tailable = false;
        sp.errnum = Some(-1);
        sp.ignore = !(a.retry && name_mode);
        if was_tailable || prev_errnum != Some(-1) {
            note(
                io,
                &format!(
                    "{} has been replaced with an untailable file{}",
                    sp.quoted(QuoteStyle::ShellEscapeAlways),
                    if sp.ignore {
                        "; giving up on this name"
                    } else {
                        ""
                    }
                ),
            );
        }
        sp.input = None;
        return;
    }
    sp.errnum = None;
    sp.err_gone = false;
    // The cases of tail.c:1031-1063, in its order: a name that was unreadable for a
    // reason other than "it is not there" and now opens, a name that was not there and
    // now is, and a name that now stands for a different file.
    let new_file = if prev_errnum.is_some() && !prev_gone {
        note(
            io,
            &format!(
                "{} has become accessible",
                sp.quoted(QuoteStyle::ShellEscapeAlways)
            ),
        );
        true
    } else if !sp.open() {
        note(
            io,
            &format!(
                "{} has appeared;  following new file",
                sp.quoted(QuoteStyle::ShellEscapeAlways)
            ),
        );
        true
    } else if replaced(meta.as_ref(), sp.meta.as_ref()) {
        // A log rotated under the same name: the old descriptor is closed, and the new
        // file is followed from its beginning.
        note(
            io,
            &format!(
                "{} has been replaced;  following new file",
                sp.quoted(QuoteStyle::ShellEscapeAlways)
            ),
        );
        true
    } else {
        // "No changes detected, so close new fd." (tail.c:1061)
        false
    };
    if new_file {
        // `record_open_fd (f, fd, 0, &new_stats, …)` then `xlseek (fd, 0, SEEK_SET)`: the
        // new file is followed from its first byte, and the byte stream restarts there
        // (04 §8) so a record decoder after us drops what the rotation cut short.
        sp.input = Some(input);
        sp.meta = meta;
        sp.pos = 0;
        io.out().boundary();
    }
}

/// Reads what the operand holds beyond where the last round stopped, and writes it —
/// `dump_remainder (…, COPY_TO_EOF)` (tail.c:430-470), whose read failure is the fatal
/// `error (EXIT_FAILURE, errno, _("error reading %s"), …)` of tail.c:445-446: in the
/// follow loop too, that one ends the program.
///
/// The contract's input latches an end of stream and only a seek clears it, so the
/// descriptor is first moved back one byte with `unread` and that byte is dropped from the
/// output. A stream that cannot seek (a pipe, an in-process edge) gives back 0 and reading
/// simply continues where it was — which is also what GNU's blocking read does.
/// Reads what the operand holds beyond where the last round stopped, and writes it —
/// `dump_remainder (…, COPY_TO_EOF)` (tail.c:430-470), whose read failure is the fatal
/// `error (EXIT_FAILURE, errno, _("error reading %s"), …)` of tail.c:445-446: in the
/// follow loop too, that one ends the program.
///
/// Two shapes, because the contract's input latches an end of stream and only a seek
/// clears it:
///
/// * a regular file whose *name* still stands for the file we opened is read through a
///   fresh descriptor positioned at `pos` with `skip_sized`/`unread` — the same file,
///   sought the way `tail.c` seeks its descriptor (`xlseek`, tail.c:1408);
/// * anything else — the stage input, a name that has been moved or unlinked away
///   (following a *descriptor* keeps that file), a pipe, a FIFO, a device — keeps its
///   descriptor, which is moved back one byte with `unread` and that byte dropped; a
///   stream that cannot seek gives back 0 and reading simply continues where it was, as
///   GNU's blocking read does.
fn drain_new(
    sp: &mut Spec,
    io: &mut StageIo,
    ctx: &RunCtx,
    reopen: bool,
    header: bool,
    hd: &mut Headers<'_>,
) -> Result<u64, Abort> {
    if reopen {
        // A fresh descriptor on the same file, only when there is something to read: it
        // can have gone away between the stat and here, and then the old descriptor and
        // its position are simply kept.
        let (input, meta) = match open_operand(ctx, io, sp.path()) {
            Ok(v) => v,
            Err(_) => return Ok(0),
        };
        if replaced(meta.as_ref(), sp.meta.as_ref()) {
            // Another file since the stat: the next round says so, or refuses it.
            return Ok(0);
        }
        if meta.as_ref().map_or(0, |m| m.size) <= sp.pos {
            return Ok(0);
        }
        sp.input = Some(input);
        sp.meta = meta;
    }
    let Some(input) = sp.input.as_mut() else {
        return Ok(0);
    };
    let mut it = input.chunks();
    let mut skip = if reopen {
        // Move to the end by the size the open reported, then give back what lies beyond
        // `pos`. A size that is a whole number of pages is only trusted part of the way
        // (`skip_sized`'s rule, the same one GNU's `wc` uses), and the few bytes left are
        // then read and dropped.
        let moved = it.skip_sized();
        if moved < sp.pos {
            let left = sp.pos - moved;
            let mut got = 0u64;
            while got < left {
                match it.next_chunk_max(BLOCK) {
                    None => return Ok(0),
                    Some(Err(e)) => return Err(fatal(e)),
                    Some(Ok(c)) => got += c.len() as u64,
                }
            }
            0
        } else {
            // The descriptor is now at the end; giving back what lies beyond `pos` leaves
            // it *at* `pos`, and every byte from there is new output — nothing to drop.
            it.unread(moved - sp.pos);
            0
        }
    } else {
        it.unread(1)
    };
    let mut written = 0u64;
    let mut header = header;
    loop {
        if ctx.cancelled() {
            return Err(Abort::Cancelled);
        }
        match it.next_chunk() {
            None => break,
            Some(Err(e)) => return Err(fatal(e)),
            Some(Ok(c)) => {
                let drop_ = (skip as usize).min(c.len());
                skip -= drop_ as u64;
                if drop_ < c.len() {
                    // `dump_remainder` writes the header only when there are bytes to
                    // write after it (tail.c:449-451): a file that merely *exists* next to
                    // the one being written to gets no header of its own.
                    if header {
                        header = false;
                        if !hd.write(io, &sp.label) {
                            return Err(Abort::Stopped);
                        }
                    }
                    written += (c.len() - drop_) as u64;
                    if io.out().bytes(&c[drop_..]) == Flow::Stop {
                        return Err(Abort::Stopped);
                    }
                }
            }
        }
    }
    sp.pos = sp.pos.saturating_add(written);
    Ok(written)
}

/// GNU's `any_live_files` (tail.c:1099-1120): with `--retry` and following by name the
/// run never gives up on a name; otherwise a descriptor that is gone and ignored ends it.
fn any_live(specs: &[Spec], a: &TailArgs) -> bool {
    let name_mode = a.follow == Follow::Name;
    if a.retry && name_mode {
        return true;
    }
    specs
        .iter()
        .any(|s| s.open() || s.awaited || (!s.ignore && a.retry))
}

/// `tail_forever` (tail.c:1122-1291) and `tail_forever_inotify` (1431-1806) as one loop:
/// check every operand, then wait in steps of at most [`STEP`], waking early on a kernel
/// watch event when there is one (04 §8, spec card §6). Where the reference splits the
/// two by what the files are (a stdin, a symlink, a device, nothing open, `---disable-
/// inotify`), we do not: the round is the same either way, and watching only makes it
/// start sooner.
fn follow(
    a: &TailArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
    specs: &mut [Spec],
    links: bool,
    headers: bool,
    mut hd: Headers<'_>,
) -> Result<Status, RunError> {
    // tail.c:2262-2286 `ignore_fifo_and_pipe`: with `-f`, a `-` operand that is a pipe or
    // FIFO is not followed. It *counts* every other member, even one already given up on,
    // so with no member but a pipe stdin GNU skips the loop entirely (measured:
    // `printf x | tail -f` prints `x` and exits 0) and otherwise enters it (measured:
    // `tail -f nope` adds `no files remaining` and exits 1).
    for sp in specs.iter_mut().filter(|s| s.stdin) {
        if !sp.is_regular() {
            sp.input = None;
            sp.ignore = true;
        }
    }
    if specs.iter().all(|s| s.stdin && !s.is_regular()) {
        return Ok(io.status());
    }
    // A watch set is an optimisation: with one, a round starts as soon as the kernel says
    // something moved; without one the rounds are driven by `ctx.sleep`, as GNU's polling
    // loop is. GNU picks the same two paths once, before the loop (tail.c:2419-2437):
    // inotify only when some operand is actually open, no operand is the stage input, no
    // `---disable-inotify`. The choice matters for what is *printed*: with nothing open
    // (`-F` on a name that does not exist yet) the reference rounds come a whole `-s`
    // apart, so a file created and written inside one interval is only read on the next.
    let any_open = specs.iter().any(|s| s.open());
    let stdin_tailable = specs.iter().any(|s| s.stdin && !s.ignore);
    let name_mode = a.follow == Follow::Name;
    let mut watcher: Option<FileWatcher> = None;
    // A name that was a link when it was opened may lead somewhere else later, as a log's often
    // does. With one of those, or something that is neither a file nor a FIFO, GNU polls and
    // follows links everywhere (tail.c:2444-2450). It also polls, and follows them, on file
    // systems it does not know as local (overlayfs, NFS); we refuse a planted link there too.
    let no_links = !a.disable_inotify
        && any_open
        && !stdin_tailable
        && !links
        && !specs.iter().any(|s| {
            s.open()
                && !matches!(
                    s.meta.as_ref().map(|m| m.kind),
                    None | Some(FileKind::File | FileKind::Fifo)
                )
        });
    let watching = if a.disable_inotify || !any_open || stdin_tailable {
        false
    } else {
        match ctx.watcher() {
            Ok(w) => {
                watcher = Some(w);
                true
            }
            // `inotify cannot be used, reverting to polling` (tail.c:2468) — the reference
            // says so and polls; we say nothing and poll.
            Err(_) => false,
        }
    };
    // `-s N`, default 1.0 (tail.c:2300). Whole intervals are counted in `STEP` units;
    // `-s 0` means "every step" (tail.c:1620: `sleep_interval <= 0` → `delay = 0`). An
    // infinite interval (`-s inf`, accepted by GNU — see `args::c_double`) never expires.
    let interval = a.sleep_interval.unwrap_or(1.0);
    let steps_per_interval: u64 = if !interval.is_finite() {
        u64::MAX
    } else if interval > 0.0 {
        ((interval * 1000.0) / STEP.as_millis() as f64).ceil() as u64
    } else {
        1
    };
    // Without a kernel watch, a round is one whole `-s` apart, as `tail_forever` is.
    let gap = if watching {
        1
    } else {
        steps_per_interval.max(1)
    };
    // GNU's `prev_fspec` / `last` start at the **last** file (tail.c:1548, 1236), so the
    // first file to have new data gets no header when that file is the last one.
    let mut prev = specs.len() - 1;
    let watch_pid = a.pid != 0 && ctx.pid_alive(a.pid).is_some();
    let mut steps = 0u64;
    let mut writer_dead = false;

    loop {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        // `tail -f log | head -1` ends when the reader does, even while the log is quiet
        // (04 §8; GNU's `check_output_alive`/`die_pipe`, tail.c:340-356).
        if io.out().reader_gone() {
            return Ok(Status::OK);
        }
        for (i, sp) in specs.iter_mut().enumerate() {
            if sp.ignore {
                continue;
            }
            // A closed descriptor: `recheck`, and the round moves on (tail.c:1152-1156
            // `if (f[i].fd < 0) { recheck (&f[i], blocking); continue; }`). A name that
            // has just appeared is read on the *next* round, exactly as there.
            if !sp.open() {
                if !sp.stdin {
                    recheck(a, io, ctx, sp, no_links);
                }
                continue;
            }
            // `check_fspec` (tail.c:1394-1408) and the stat that decides whether there is
            // anything to read (`tail_forever`, tail.c:1173-1210: mode, size and mtime
            // unchanged means "continue"). The stat is by name, so a name that now stands
            // for a different file is left to its descriptor — which is what following by
            // descriptor means (measured: `tail -f f` after `mv f f.1` says nothing and
            // reads nothing of the new `f`).
            let mut reopen = false;
            let mut read_now = true;
            if sp.is_regular() && !sp.stdin {
                match ctx.fs().metadata(sp.path(), true) {
                    Ok(st) => {
                        if replaced(Some(&st), sp.meta.as_ref()) {
                            if name_mode {
                                recheck(a, io, ctx, sp, no_links);
                                continue;
                            }
                        } else {
                            if st.size < sp.pos {
                                note(
                                    io,
                                    &format!(
                                        "{}: file truncated",
                                        sp.quoted(QuoteStyle::ShellEscape)
                                    ),
                                );
                                // The stream restarts here (04 §8) and the file is followed
                                // from its beginning — GNU's `xlseek (fd, 0, SEEK_SET)`.
                                io.out().boundary();
                                sp.pos = 0;
                            } else if st.size == sp.pos
                                && same_time(st.mtime, sp.meta.as_ref().and_then(|m| m.mtime))
                            {
                                // Nothing happened to it (tail.c:1398-1400).
                                read_now = false;
                            }
                            reopen = true;
                        }
                    }
                    Err(_) => {
                        if name_mode {
                            recheck(a, io, ctx, sp, no_links);
                            continue;
                        }
                    }
                }
            }
            if !read_now {
                continue;
            }
            match drain_new(sp, io, ctx, reopen, headers && i != prev, &mut hd) {
                Ok(0) => {}
                Ok(_) => prev = i,
                Err(Abort::Stopped) => return Ok(Status::OK),
                Err(Abort::Cancelled) => return Ok(Status::cancelled()),
                Err(Abort::Io(e)) => {
                    error_reading(io, &sp.label, sp.path(), &e);
                }
                Err(Abort::IoFatal(e)) => {
                    error_reading(io, &sp.label, sp.path(), &e);
                    return Ok(io.status());
                }
            }
        }
        if !any_live(specs, a) {
            // `error (0, 0, _("no files remaining"))` in the polling loop (tail.c:1288)
            // and `error (EXIT_FAILURE, …)` in the inotify one (tail.c:1594): the words
            // are the same, the exit status is 1 only where the kernel watch was used.
            note(io, "no files remaining");
            if watcher.is_some() {
                io.set_failed(1);
            }
            break;
        }
        if writer_dead {
            // `--pid`: the writer is gone, the round above has read what it left, and the
            // reference exits 0 (measured: `tail -f --pid=<dying> f` ends with 0).
            break;
        }
        if watch_pid {
            steps += 1;
            if steps >= steps_per_interval.max(1) {
                steps = 0;
                if ctx.pid_alive(a.pid) == Some(false) {
                    writer_dead = true;
                }
            }
        }
        // Flush before waiting, as `tail_forever` does (tail.c:1267), so what is written
        // is visible before the wait that follows it.
        let _ = io.out().flush();
        for _ in 0..gap {
            match &mut watcher {
                Some(w) => {
                    for sp in specs.iter().filter(|s| s.open() && !s.stdin) {
                        let _ = w.add(sp.path(), WatchOn::File);
                        if name_mode {
                            // GNU watches the parent directory with `--follow=name`
                            // (tail.c:1481-1491) so a recreated name is seen at once.
                            if let Some(dir) = sp.path().parent() {
                                let _ = w.add(dir, WatchOn::Dir);
                            }
                        }
                    }
                    let _ = w.wait(STEP);
                }
                None => {
                    if ctx.sleep(STEP) == Flow::Stop {
                        return Ok(Status::cancelled());
                    }
                }
            }
        }
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use gvnix_applet_api::testing::run as in_process;

    fn go(argv: &[&str], stdin: &[u8]) -> gvnix_applet_api::testing::RunOutput {
        in_process::<crate::Tail>(argv, stdin)
    }

    fn lines(n: u64) -> Vec<u8> {
        (1..=n)
            .flat_map(|k| format!("l{k}\n").into_bytes())
            .collect()
    }

    /// The same bytes with the final newline removed.
    fn lines_no_nl(n: u64) -> Vec<u8> {
        let mut v = lines(n);
        v.pop();
        v
    }

    /// A test's scratch: one directory under `temp_dir()`, removed when the test ends —
    /// the shape of `struct Scratch` in `applets/rm/src/run.rs` (its tests module). A
    /// failing assertion must not leave an `gvnix-tail-…` directory behind either:
    /// `cargo xtask` reports what tests leave in its private TMPDIR (`note: tests left
    /// N entries in TMPDIR`, G9), and tail must not be named there.
    struct Scratch(PathBuf);

    impl Scratch {
        /// `<TMPDIR>/gvnix-tail-<pid>-<tag>`, fresh. The pid keeps the name unique
        /// between concurrent test binaries; a reused pid's leftovers are removed first.
        fn new(tag: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("gvnix-tail-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("scratch dir");
            Scratch(dir)
        }
    }

    impl AsRef<Path> for Scratch {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn out(o: &gvnix_applet_api::testing::RunOutput) -> String {
        String::from_utf8_lossy(&o.stdout).into_owned() // lint: allow(lossy) test output
    }

    #[test]
    fn default_is_ten_lines() {
        let o = go(&[], &lines(30));
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(
            out(&o),
            (21..=30).map(|n| format!("l{n}\n")).collect::<String>()
        );
    }

    #[test]
    fn last_lines_and_bytes() {
        assert_eq!(out(&go(&["-n", "2"], b"a\nb\nc\n")), "b\nc\n");
        assert_eq!(out(&go(&["-c", "3"], b"abcdef")), "def");
        assert_eq!(out(&go(&["-n", "5"], b"a\nb\nc\n")), "a\nb\nc\n");
        assert_eq!(out(&go(&["-c", "99"], b"abc")), "abc");
        // an unterminated last line counts as one of the n (`file_lines`, `pipe_lines`)
        assert_eq!(out(&go(&["-n", "1"], b"a\nb")), "b");
        assert_eq!(out(&go(&["-n", "2"], b"a\nb")), "a\nb");
        assert_eq!(out(&go(&["-n", "1"], b"a\nb\n")), "b\n");
        assert_eq!(out(&go(&["-n", "2"], b"a\nb\n")), "a\nb\n");
        assert_eq!(out(&go(&["-n", "1"], b"a\nb\n")), "b\n");
        assert_eq!(out(&go(&["-n", "1"], b"no-newline")), "no-newline");
        // empty inputs
        assert_eq!(out(&go(&["-n", "3"], b"")), "");
        assert_eq!(out(&go(&["-c", "3"], b"")), "");
        assert_eq!(out(&go(&["-n", "3"], b"\n")), "\n");
        assert_eq!(out(&go(&["-n", "1"], b"\n")), "\n");
    }

    #[test]
    fn the_unterminated_last_line_across_chunks() {
        // The ring keeps whole chunks; when the input's last line has no delimiter, the
        // count of the dropped chunks must not gain a phantom line from the boundary
        // (`pipe_lines` counts a line only at its delimiter, plus the unterminated tail
        // once, at the end).
        let big = lines_no_nl(400_000); // ~3 MB, so tens of 128 KiB chunks
        assert!(big.len() > 1 << 20);
        assert_eq!(out(&go(&["-n", "2"], &big)), "l399999\nl400000");
        assert_eq!(out(&go(&["-n", "1"], &big)), "l400000");
        // the same through the from-start path
        assert_eq!(out(&go(&["-n", "+400000"], &big)), "l400000");
        assert_eq!(out(&go(&["-n", "+400001"], &big)), "");
    }

    #[test]
    fn zero_count_reads_nothing() {
        let o = go(&["-n", "0"], b"a\nb\n");
        assert_eq!(o.code, 0);
        assert_eq!(o.stdout, b"");
        let o = go(&["-c", "0"], b"a\nb\n");
        assert_eq!(o.code, 0);
        assert_eq!(o.stdout, b"");
        // `tail.c` returns before opening anything, so a missing operand is not an error
        let o = go(&["-n", "0", "no-such-file-xyz"], b"");
        assert_eq!(o.code, 0);
        assert_eq!(o.stderr, b"");
    }

    #[test]
    fn from_start_counts() {
        assert_eq!(out(&go(&["-n", "+2"], b"l1\nl2\nl3\n")), "l2\nl3\n");
        assert_eq!(out(&go(&["-n", "+1"], b"l1\nl2")), "l1\nl2");
        assert_eq!(out(&go(&["-n", "+0"], b"l1\nl2")), "l1\nl2");
        assert_eq!(out(&go(&["-n", "+9"], b"l1\nl2\n")), "");
        assert_eq!(out(&go(&["-n", "+3"], b"a\nb\nc")), "c");
        assert_eq!(out(&go(&["-c", "+3"], b"abcdef")), "cdef");
        assert_eq!(out(&go(&["-c", "+1"], b"abcdef")), "abcdef");
        assert_eq!(out(&go(&["-c", "+0"], b"abcdef")), "abcdef");
        assert_eq!(out(&go(&["-c", "+9"], b"abc")), "");
        assert_eq!(out(&go(&["-c", "+9"], b"")), "");
    }

    #[test]
    fn nul_delimiter() {
        assert_eq!(out(&go(&["-z", "-n", "2"], b"a\0b\0c")), "b\0c");
        assert_eq!(out(&go(&["-z", "-n", "1"], b"a\0b\0")), "b\0");
        assert_eq!(out(&go(&["-z", "-n", "+2"], b"a\0b\0c")), "b\0c");
        // without -z a NUL is ordinary data
        assert_eq!(out(&go(&["-n", "1"], b"a\nb\0c")), "b\0c");
    }

    #[test]
    fn state_carried_across_the_chunk_boundary() {
        // The core reads 128 KiB at a time: the line count, the byte ring and the
        // from-start skip all carry state between those chunks.
        let big = lines(60_000);
        let o = go(&["-n", "3"], &big);
        assert_eq!(
            out(&o),
            "l59998\nl59999\nl60000\n",
            "the count spans chunks"
        );
        let o = go(&["-c", "131072"], &big);
        assert_eq!(o.stdout, &big[big.len() - 131072..], "bytes span chunks");
        let o = go(&["-n", "+59998"], &big);
        assert_eq!(out(&o), "l59998\nl59999\nl60000\n");
        let o = go(&["-c", "+131072"], &big);
        assert_eq!(o.stdout, &big[131071..]);
        // a line longer than one chunk
        let mut one = vec![b'x'; 200_000];
        one.extend_from_slice(b"\nend\n");
        assert_eq!(out(&go(&["-n", "1"], &one)), "end\n");
        assert_eq!(
            out(&go(&["-n", "2"], &one)),
            format!("{}\nend\n", "x".repeat(200_000))
        );
        assert_eq!(out(&go(&["-n", "+2"], &one)), "end\n");
        // an unterminated line longer than one chunk
        let two = format!("{}\n{}", "y".repeat(150_000), "z".repeat(120_000));
        assert_eq!(out(&go(&["-n", "1"], two.as_bytes())), "z".repeat(120_000));
        // a delimiter exactly at the chunk boundary
        let mut at = vec![b'a'; 131071];
        at.extend_from_slice(b"\nlast\n");
        assert_eq!(out(&go(&["-n", "1"], &at)), "last\n");
        let mut at2 = vec![b'b'; 131072];
        at2.extend_from_slice(b"\nlast\n");
        assert_eq!(out(&go(&["-n", "1"], &at2)), "last\n");
    }

    #[test]
    fn huge_counts_stream_instead_of_allocating() {
        // `08 §2`: memory may not scale with a numeric argument. These counts are far
        // above the input, and the answer is the whole input.
        assert_eq!(
            out(&go(&["-n", "18446744073709551615"], b"a\nb\n")),
            "a\nb\n"
        );
        assert_eq!(
            out(&go(&["-c", "18446744073709551615"], b"a\nb\n")),
            "a\nb\n"
        );
        assert_eq!(out(&go(&["-n", "+0"], b"a\nb\n")), "a\nb\n");
        assert_eq!(out(&go(&["-c", "+0"], b"a\nb\n")), "a\nb\n");
        // a count beyond `u64` is the option loop's own error, not a panic
        let o = go(&["-n", "116265256266241262252526"], b"a\n");
        assert_eq!(o.code, 1);
        assert!(o.stderr.starts_with(b"tail: invalid number of lines: "));
    }

    #[test]
    fn the_stage_input_twice() {
        // `tail - -` over one stream: the first operand reads to the end, so the second
        // prints nothing (its own header still appears).
        let o = go(&["-n", "1", "-", "-"], b"a\nb\n");
        assert_eq!(o.code, 0);
        assert_eq!(
            out(&o),
            "==> standard input <==\nb\n\n==> standard input <==\n"
        );
        let o = go(&["-c", "+2", "-"], b"abcdef");
        assert_eq!(out(&o), "bcdef");
    }

    #[test]
    fn headers_and_their_order() {
        // `-q` and `-v` win in argument order, as `header_mode` does.
        let o = go(&["-q", "-n", "1", "-"], b"a\nb\n");
        assert_eq!(out(&o), "b\n");
        let o = go(&["-v", "-n", "1", "-"], b"a\nb\n");
        assert_eq!(out(&o), "==> standard input <==\nb\n");
    }

    #[test]
    fn warnings_do_not_change_the_status() {
        let o = go(&["--retry", "-n", "1"], b"a\nb\n");
        assert_eq!(o.code, 0);
        assert_eq!(o.stdout, b"b\n");
        assert_eq!(
            o.stderr,
            b"tail: warning: --retry ignored; --retry is useful only when following\n"
        );
        let o = go(&["--pid=1", "--retry", "-n", "1"], b"a\nb\n");
        assert_eq!(o.code, 0);
        let e = String::from_utf8_lossy(&o.stderr).into_owned(); // lint: allow(lossy) test
        assert_eq!(
            e,
            "tail: warning: --retry ignored; --retry is useful only when following\n\
             tail: warning: PID ignored; --pid=PID is useful only when following\n"
        );
        // `--pid=0` is GNU's "no pid" and warns not
        assert_eq!(go(&["--pid=0", "-n", "1"], b"a\nb\n").stderr, b"");
        // the warnings come before any output, and even when nothing will be printed
        let o = go(&["--retry", "-n", "0"], b"a\n");
        assert_eq!(o.code, 0);
        assert!(o.stdout.is_empty());
        assert!(o.stderr.starts_with(b"tail: warning: --retry ignored"));
    }

    #[test]
    fn option_loop_errors_read_nothing() {
        let o = go(&["-c", "x"], b"ignored\n");
        assert_eq!(o.code, 1);
        assert_eq!(o.stdout, b"");
        assert_eq!(
            o.stderr,
            b"tail: invalid number of bytes: \xe2\x80\x98x\xe2\x80\x99\n"
        );
        let o = go(&["a.txt", "-1"], b"");
        assert_eq!(o.code, 1);
        assert_eq!(
            o.stderr, b"tail: option used in invalid context -- 1\n",
            "no `Try` line, unlike a usage error"
        );
        let o = go(&["-x"], b"a\n");
        assert_eq!(o.code, 1);
        assert!(
            o.stderr
                .starts_with(b"tail: invalid option -- 'x'\nTry 'tail --help'")
        );
    }

    #[test]
    fn help_and_version_print_and_exit_zero() {
        let o = go(&["--help"], b"ignored\n");
        assert_eq!(o.code, 0);
        assert!(o.stdout.starts_with(b"Usage: tail [OPTION]... [FILE]..."));
        assert_eq!(o.stderr, b"");
        let o = go(&["--version"], b"ignored\n");
        assert_eq!(o.code, 0);
        assert!(
            o.stdout
                .starts_with(b"tail (gvnix, GNU coreutils compatible) 9.4\n")
        );
    }

    /// A file above `HELD_MAX`, written into the test's scratch for the two-pass path:
    /// an operand the stage opened cannot be seeked back (CONTRACT_REQUEST.md §2), so the
    /// run reads it twice.
    fn big_fixture(dir: &Path, name: &str, bytes: usize) -> PathBuf {
        let p = dir.join(name);
        let mut body = String::with_capacity(bytes);
        let mut n = 0;
        while body.len() < bytes {
            body.push_str(&format!("line {n}\n"));
            n += 1;
        }
        std::fs::write(&p, body.as_bytes()).expect("write fixture");
        p
    }

    /// A file operand bigger than any block: the walk goes back over many `BUFSIZ`
    /// blocks, including a count that needs more than one of them.
    #[test]
    fn a_big_file_operand_is_walked_backwards() {
        let s = Scratch::new("big-lines");
        let p = big_fixture(s.as_ref(), "big-lines.txt", 9 << 20);
        let name = p.to_str().unwrap_or("").to_string(); // lint: allow(lossy) a temp path
        let all = std::fs::read(&p).expect("read fixture");
        // the last two lines, found the way the test states them rather than the way the
        // applet does
        let ends: Vec<usize> = all
            .iter()
            .enumerate()
            .filter(|(_, b)| **b == b'\n')
            .map(|(i, _)| i + 1)
            .collect();
        let want = &all[ends[ends.len() - 3]..]; // two lines: after the third-from-last \n
        let o = go(&["-n", "2", &name], b"");
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(o.stdout, want);
        // a count that needs many blocks (each is 8 KiB of ~14-byte lines)
        let many = ends[ends.len() - 5001].to_owned(); // the last 5000 lines start here
        let o = go(&["-n", "5000", &name], b"");
        assert_eq!(o.stdout, &all[many..]);
        let o = go(&["-c", "17", &name], b"");
        assert_eq!(o.stdout, &all[all.len() - 17..]);
        let o = go(&["-n", "+1", &name], b"");
        assert_eq!(o.stdout, all);
        // the fixture and its directory go with `s`'s Drop
    }

    #[test]
    fn a_big_file_operand_with_one_long_line() {
        // the shape the reviewer measures: one line with no terminator before it, longer
        // than any block. The walk reaches the start of the data and prints all of it,
        // holding one block at a time.
        let s = Scratch::new("long");
        let p = s.as_ref().join("long.txt");
        {
            let mut body = vec![b'q'; 9 << 20];
            body.extend_from_slice(b"\n");
            std::fs::write(&p, &body).expect("write fixture");
        }
        let name = p.to_str().unwrap_or("").to_string(); // lint: allow(lossy) a temp path
        let o = go(&["-c", "8", &name], b"");
        assert_eq!(o.stdout, &b"qqqqqqq\n"[..]);
        let o = go(&["-n", "1", &name], b"");
        assert_eq!(o.stdout.len(), (9 << 20) + 1);
        assert!(o.stdout.starts_with(b"qqq"));
    }

    /// Which read errors stop the run is the reference's function, not the mode:
    /// `dump_remainder` (tail.c:445-446) exits, `start_lines`/`pipe_lines`/
    /// `file_lines`' probe (890, 678, 537) report and go on. A directory is the way to
    /// make a read fail in the middle of a run; the four rows are recorded from the
    /// reference container in `tests/golden/errors.yaml`
    /// (`tail-err-dir-bytes-*-stops`, `tail-err-dir-lines-*`).
    #[test]
    fn a_dump_remainder_read_error_ends_the_run() {
        let dir = Scratch::new("fatal");
        let _ = std::fs::create_dir_all(dir.as_ref().join("d"));
        let good = dir.join("good.txt");
        std::fs::write(&good, "one\ntwo\n").expect("write fixture");
        let d = dir.join("d").to_str().unwrap_or("").to_string(); // lint: allow(lossy)
        let g = good.to_str().unwrap_or("").to_string(); // lint: allow(lossy)
        // `-c +1 d g`: the skip is a seek of 0 bytes, so the first read is
        // `dump_remainder`'s → the run stops and `g` is never mentioned.
        let o = go(&["-c", "+1", &d, &g], b"");
        assert_eq!(o.code, 1);
        assert_eq!(out(&o), format!("==> {d} <==\n"));
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            format!("tail: error reading '{d}': Is a directory\n") // lint: allow(lossy)
        );
        // `-n +2 d g`: the failing read is `start_lines`' → the run goes on.
        let o = go(&["-n", "+2", &d, &g], b"");
        assert_eq!(o.code, 1);
        assert_eq!(out(&o), format!("==> {d} <==\n\n==> {g} <==\ntwo\n"));
        // `-n 1 d g`: `pipe_lines` (a directory is not a regular file) → goes on.
        let o = go(&["-n", "1", &d, &g], b"");
        assert_eq!(o.code, 1);
        assert!(out(&o).ends_with("two\n"));
    }

    // ------------------------------------------------------------------ following
    //
    // The in-process harness feeds the stage input as a reader, which is what `-f` on a
    // pipe stdin is for the reference: `ignore_fifo_and_pipe` (tail.c:2262-2286) marks it
    // not-followable and the run ends. Real following of files is the golden suite's
    // (`tail-follow-*`, `tail-F-*`), recorded from the reference container with `during:`
    // steps; what follows here is the part that needs no clock.

    #[test]
    fn following_a_pipe_stdin_is_ignored() {
        let o = go(&["-f"], b"one\ntwo\n");
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(o.stdout, b"one\ntwo\n");
        assert_eq!(String::from_utf8_lossy(&o.stderr), "");
        // the same with the operand spelled out, and with `-z`
        let o = go(&["-f", "-"], b"a\0b\0");
        assert_eq!(o.stdout, b"a\0b\0");
        assert_eq!(o.code, 0);
    }

    #[test]
    fn follow_by_name_needs_a_name() {
        // `tail.c:2352-2354`, before any file is opened: one message, exit 1, nothing read.
        for argv in [vec!["-F"], vec!["-F", "-"], vec!["--follow=name", "-"]].into_iter() {
            let o = go(&argv, b"x\n");
            assert_eq!(o.code, 1, "{argv:?}");
            assert_eq!(o.stdout, b"", "{argv:?}");
            assert_eq!(
                String::from_utf8_lossy(&o.stderr),
                "tail: cannot follow '-' by name\n",
                "{argv:?}"
            );
        }
    }

    #[test]
    fn following_a_name_that_is_not_there_gives_up() {
        // Without `--retry` the operand is `.ignore`d where it fails to open
        // (tail.c:1961-1968), no file is live, and the loop says `no files remaining`
        // and the run exits 1 (measured against GNU 9.4).
        let o = go(&["-f", "/no-such-file-gvnix-tail-follow"], b"");
        assert_eq!(o.code, 1);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(
            err.contains("cannot open '/no-such-file-gvnix-tail-follow' for reading"),
            "{err}"
        );
        assert!(err.contains("no files remaining"), "{err}");
    }

    #[test]
    fn a_directory_is_not_a_followable_type() {
        // tail.c:2001-2012: `IS_TAILABLE_FILE_TYPE` covers regular files, FIFOs, sockets
        // and character devices; a directory gets `cannot follow end of this type of
        // file` and, without `--retry`, `; giving up on this name`.
        let dir = Scratch::new("follow-dir");
        let p = dir.to_str().unwrap_or("").to_string();
        let o = go(&["-f", &p], b"");
        assert_eq!(o.code, 1);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(
            err.contains(&format!("{p}: cannot follow end of this type of file")),
            "{err}"
        );
        assert!(err.contains("; giving up on this name"), "{err}");
        // with `-F` the same words come without the giving-up part, and the run waits
        let o = go(&["-F", "-s", "0", "--pid=999999", &p], b"");
        assert_eq!(o.code, 1);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(
            err.contains("cannot follow end of this type of file"),
            "{err}"
        );
        assert!(!err.contains("giving up on this name"), "{err}");
    }

    #[test]
    fn follow_ends_when_the_pid_is_gone() {
        // `--pid=PID` of a process that is not there: read what there is once, exit 0
        // (tail.c:1274-1290; measured: `tail -f --pid=999999 f` prints the tail and 0).
        let dir = Scratch::new("follow-pid");
        let f = dir.join("f");
        std::fs::write(&f, "p1\np2\n").expect("write");
        let p = f.to_str().unwrap_or("").to_string();
        let o = go(&["-f", "-s", "0", "--pid=999999", &p], b"");
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(String::from_utf8_lossy(&o.stdout), "p1\np2\n");
        // `--pid` without following warns and reads normally (tail.c:2248).
        let o = go(&["--pid=999999", &p], b"");
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stderr)
                .contains("warning: PID ignored; --pid=PID is useful only when following"),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
    }

    /// The whole shape of a following run over a file that is written to and truncated
    /// while it runs, ended by `--pid` of a child that exits. The same behaviour is in
    /// the golden suite (`tail-follow-append`, `-truncate`), recorded from the reference;
    /// this one is here so `cargo test` covers the loop without the golden harness.
    #[test]
    fn follow_reads_appends_then_a_truncation() {
        use std::io::Write as _;
        let dir = Scratch::new("follow-append");
        let f = dir.join("f");
        std::fs::write(&f, "l1\nl2\n").expect("write");
        let p = f.to_str().unwrap_or("").to_string();
        // a child to watch: it outlives the appends and is killed after the last one, which
        // ends the run (tail reads what the dead writer left, then exits). It is waited for
        // on its own thread, because a *zombie* is still a process as far as `kill (pid, 0)`
        // is concerned, and `--pid` would then never fire.
        //
        // Ordered by events, not by a fixed timeline (it was 300/700/1000 ms against a
        // 1.4 s child, and under load tail could exit before the truncation, F16 ci-full):
        // the truncation waits until tail has read `a1` (a read after an append moves the
        // access time past the modification time on a `relatime` mount; 10 s at most, for
        // `noatime`), and the child dies only after `z` is written.
        let (pid_tx, pid_rx) = std::sync::mpsc::channel();
        let reaper = std::thread::spawn(move || {
            let mut c = std::process::Command::new("sleep")
                .arg("60")
                .spawn()
                .expect("sleep");
            let _ = pid_tx.send(c.id());
            let _ = c.wait();
        });
        let pid = pid_rx.recv().unwrap_or(1).to_string();
        let later = f.clone();
        let kill_pid = pid.clone();
        let writer = std::thread::spawn(move || {
            let read_since_write = |path: &std::path::Path| {
                let start = std::time::Instant::now();
                while start.elapsed() < std::time::Duration::from_secs(10) {
                    if let Ok(m) = std::fs::metadata(path)
                        && let (Ok(a), Ok(w)) = (m.accessed(), m.modified())
                        && a >= w
                    {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            };
            // tail has read the first lines, then the append
            std::thread::sleep(std::time::Duration::from_millis(300));
            if let Ok(mut a) = std::fs::OpenOptions::new().append(true).open(&later) {
                let _ = a.write_all(b"a1\n");
            }
            read_since_write(&later);
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .open(&later)
                .and_then(|x| x.set_len(0));
            std::thread::sleep(std::time::Duration::from_millis(300));
            if let Ok(mut a) = std::fs::OpenOptions::new().append(true).open(&later) {
                let _ = a.write_all(b"z\n");
            }
            let _ = std::process::Command::new("kill").arg(&kill_pid).status();
        });
        let o = go(&["-f", "-s", "0.1", "--pid", &pid, &p], b"");
        let _ = writer.join();
        let _ = reaper.join();
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        let out = String::from_utf8_lossy(&o.stdout).into_owned();
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!(out, "l1\nl2\na1\nz\n", "{out} / {err}");
        // the truncation is reported between the lines around it (2>&1 order, lesson 1)
        assert_eq!(err, format!("tail: {p}: file truncated\n"), "{err}");
    }
}
