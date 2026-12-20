//! `run()`: the order of `shuf.c:368-603` — prepare the input, get the random source,
//! permute or draw, then write. The algorithms are the reference's and upstream's
//! (`src/upstream/`); the messages are GNU's, as recorded from the reference container
//! (spec card §7, NOTES.md "Messages").

use std::io::{self, BufReader, BufWriter, Write};
use std::ops::RangeInclusive;

use gvnix_applet_api::fs::{ReadHandle, WriteHandle};
use gvnix_applet_api::prelude::*;

use crate::args::{Display, NO_HEAD_COUNT, ShufArgs};
use crate::rand::{Rand, RandErr, RngSource};
use crate::randperm::{PermError, rand_perm, randperm_bound};
use crate::schema::SHUF;
use crate::upstream::{RandomSourceAdapter, split_seps};

/// `RESERVOIR_MIN_INPUT` (`shuf.c:44`): at or below this size the input is read whole
/// rather than sampled, because reservoir sampling costs CPU on a small input.
const RESERVOIR_MIN_INPUT: u64 = 8192 * 1024;

pub fn run(a: &ShufArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version`: glibc prints and exits from inside the option loop, so
    // nothing after it is looked at (shuf.c:478-479). The text is ours (NOTES.md).
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }

    // A value `shuf.c` refused *inside* its option loop: one record, exit 1, and nothing
    // opened. Not a `UsageError`, because the `Try 'shuf --help'` line belongs only to the
    // checks after that loop; `args.rs` kept the two apart (NOTES.md "In-loop and
    // post-loop checks").
    if let Some(message) = &a.error {
        io.err_record(ErrRecord::new(crate::Shuf::META.name, message.clone()));
        return Ok(io.status());
    }

    let term = if a.zero { 0_u8 } else { b'\n' }; // `eolbyte` (shuf.c:474)
    let head = a.head_count; // `head_lines`: `SIZE_MAX` with no `-n` (shuf.c:373)

    // ---- the input: `shuf.c:499-537`, before any randomness ----
    let mut p = Prepared::default();
    let mut operand = None;
    if let Err(status) = prepare(a, ctx, io, term, head, &mut p, &mut operand) {
        return Ok(status);
    }
    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }

    // `ahead_lines` (`shuf.c:539-541`). While the reservoir is unread `n_lines` is
    // `SIZE_MAX` (`shuf.c:556`), which is what makes `ahead_lines` the `-n` count there.
    let mut ahead = if a.repeat || head < p.n { head } else { p.n };

    // ---- the random source: `shuf.c:543-548` ----
    //
    // `randint_all_new` is `randread_new (name, bytes_bound)`, and `randread.c:174-176`
    // returns a source with *nothing opened* when `bytes_bound` is 0. That bound is
    // `randperm_bound (ahead_lines, n_lines)` (`randperm.c:48-59`) — 0 exactly when no
    // random number will be drawn — or `SIZE_MAX` for `-r` and for the reservoir
    // (`shuf.c:543-546`). So `shuf -n 0 --random-source=MISSING` and `shuf -e
    // --random-source=MISSING` open nothing and exit 0 (measured), while `shuf -r -e
    // --random-source=MISSING` names the file.
    let bound = if a.repeat || p.kind == Kind::Reservoir {
        u64::MAX
    } else {
        randperm_bound(ahead, p.n)
    };
    let mut src = match source(a, ctx, bound) {
        Ok(s) => s,
        Err(r) => return Ok(die(io, *r)),
    };

    // ---- the reservoir: `shuf.c:550-557`, once the source exists ----
    if p.kind == Kind::Reservoir {
        match operand.as_mut() {
            // `prepare` opened the input and left it for here, as the reference leaves it
            // open on `stdin`.
            Some(op) => {
                if let Err(r) = fill_reservoir(a, &mut p, op, &mut src, term, ahead) {
                    return Ok(die(io, *r));
                }
                ahead = p.n; // `shuf.c:556`: `ahead_lines = n_lines`
            }
            None => {
                p.kind = Kind::Nothing;
                p.n = 0;
            }
        }
    }
    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }

    // ---- the permutation: `shuf.c:567`, `randperm_new (source, ahead, n)` ----
    let perm = if a.repeat {
        Vec::new()
    } else {
        match rand_perm(&mut src, ahead, p.n) {
            Ok(v) => v,
            Err(PermError::Rand(e)) => return Ok(die(io, rand_err(a, &e))),
            // `xalloc_die` for the reference's `xnmalloc (n, sizeof *v)` (`randperm.c:219`,
            // reached from `shuf.c:567`): no path, no `Try` line, exit 1 — measured on
            // `shuf -i 1-18446744073709551614`. NOTES.md says where we stop and the
            // reference does not.
            Err(PermError::Memory) => {
                return Ok(die(
                    io,
                    ErrRecord::new(crate::Shuf::META.name, "memory exhausted"),
                ));
            }
        }
    };

    // ---- `-o`: `shuf.c:569-570`, `freopen (outfile, "w", stdout)` ----
    //
    // After the input is read and the permutation drawn, so the name may be the input's
    // own; and it is opened even when nothing will be written — `shuf -n 0 -o f` leaves an
    // empty `f` behind (measured).
    let file = match &a.outfile {
        None => None,
        Some(name) => match ctx.fs().open_write(Path::new(name), WriteOpts::truncate()) {
            Ok(h) => Some(BufWriter::new(h)),
            Err(e) => {
                // `shuf.c:569-570`: `error (EXIT_FAILURE, errno, "%s", quotef (outfile))`.
                let mut r = ErrRecord::new(
                    crate::Shuf::META.name,
                    format!(
                        "{}: {}",
                        quote_name(name.as_os_str(), QuoteStyle::ShellEscape),
                        error_text(&e)
                    ),
                )
                .path(Path::new(name));
                r = r.io(&e);
                return Ok(die(io, r));
            }
        },
    };

    // `shuf.c`'s `line`: the input lines in input order (its `line[]`, built by
    // `read_input`/`line_split` at `shuf.c:281-285` or by `input_from_argv`), each with
    // the position in the input it came from — the `index` field, which only reservoir
    // sampling moves.
    let refs: Vec<&[u8]> = match p.kind {
        // `input_from_argv` (`shuf.c:113-130`): each operand is one line.
        Kind::Args => a.operands.iter().map(|o| o.as_encoded_bytes()).collect(),
        // `read_input` (`shuf.c:281-285`): the buffer, cut at `eolbyte`. That cut was made
        // as offsets in `prepare`; only an input over 4 GiB arrives here as slices.
        Kind::Bytes if p.spans.is_none() => split_seps(&p.buf, term),
        Kind::Bytes => Vec::new(),
        Kind::Reservoir => p.res.iter().map(|l| l.as_slice()).collect(),
        Kind::Nothing | Kind::Range => Vec::new(),
    };
    let lines = Lines {
        kind: p.kind,
        refs: &refs,
        spans: p.spans.as_deref().map(|s| (s, p.buf.as_slice())),
        // The reference has no need of the position (its output is text); the field does.
        pos: if p.kind == Kind::Reservoir {
            Some(&p.res_pos)
        } else {
            None
        },
        n: p.n,
        lo: p.lo,
    };

    let mut w = Writer {
        file,
        slots: Slots::of(io),
        term,
        buf: Vec::new(),
    };
    let mut scratch: Vec<u8> = Vec::new();

    // ---- the result: `shuf.c:572-598` ----
    if a.repeat {
        // `shuf.c:574-587`. `-r -n 0` writes nothing and is not an error even with no
        // input; `-r` with no lines to repeat is an error, and only after the random
        // source was opened and `-o` created — which is where the reference is.
        if head != 0 {
            if lines.n == 0 {
                return Ok(die(
                    io,
                    ErrRecord::new(crate::Shuf::META.name, "no lines to repeat"),
                ));
            }
            // `write_random_numbers` (`shuf.c:330-341`) draws one number of the range per
            // line, `write_random_lines` (`shuf.c:344-356`) one line index; both draw
            // `randint_choose (source, n)`, our `choose_from_range (0..=n - 1)`.
            let mut drawn: u64 = 0;
            while drawn < ahead {
                if ctx.cancelled() {
                    return Ok(Status::cancelled());
                }
                let j = match src.choose_from_range(0..=lines.n - 1) {
                    Ok(j) => j,
                    Err(e) => return Ok(die(io, rand_err(a, &e))),
                };
                let bytes = lines.at(j, &mut scratch);
                match w.line(io, bytes, lines.index(j), lines.number(j)) {
                    // The reader went away: `-r` without `-n` is endless, and `Flow::Stop`
                    // is how the core says so (04 §4). `shuf -r -e a | head -3` ends
                    // (spec card §7.4).
                    Ok(true) => break,
                    Err(e) => return Ok(die(io, write_error(&e))),
                    Ok(false) => {}
                }
                drawn += 1;
            }
        }
    } else {
        // `shuf.c:589-597`: the first `ahead_lines` of the permutation, in its order.
        for &j in &perm {
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
            let bytes = lines.at(j, &mut scratch);
            match w.line(io, bytes, lines.index(j), lines.number(j)) {
                Ok(true) => break,
                Err(e) => return Ok(die(io, write_error(&e))),
                Ok(false) => {}
            }
        }
    }

    // Flush, and report what the reference reports when it closes stdout at exit
    // (`closeout.c:116-129`): `write error: <strerror>`, exit 1. On the stage port the
    // core does this itself (04 §4), so only a `-o` file is ours to flush.
    if let Some(f) = w.file.as_mut()
        && let Err(e) = f.flush()
    {
        return Ok(die(io, write_error(&e)));
    }
    Ok(io.status())
}

/// Reports `r` and answers with the status that follows from it: the reference's
/// `error (EXIT_FAILURE, …)` is one diagnostic and exit 1, and here the status follows the
/// record (`StageIo::err_record`, 04 §8).
fn die(io: &mut StageIo, r: ErrRecord) -> Status {
    io.err_record(r);
    io.status()
}

/// `randread_error` (lib/randread.c:104-110) for this run's source: `‘<file>’: end of
/// file` when the bytes ran out (the reference's errno is 0 there), `‘<file>’: read
/// error: <strerror>` when a read failed. `quote`, not `quotef` — the reference's own
/// choice at that point, so the name comes back ‘quoted’ (measured with
/// `--random-source=/dev/null`).
fn rand_err(a: &ShufArgs, e: &RandErr) -> ErrRecord {
    // `randread.c:176-186` keeps NAME for the handler, and `shuf.c:547-548` names
    // `getrandom` when there was no `--random-source` file.
    let name = a
        .random_source
        .clone()
        .unwrap_or_else(|| OsString::from("getrandom"));
    let (text, err) = match e {
        RandErr::Eof => ("end of file".to_string(), None),
        RandErr::Read(e) => (format!("read error: {}", error_text(e)), Some(e)),
    };
    let mut r = ErrRecord::new(
        crate::Shuf::META.name,
        format!(
            "{}: {}",
            quote_name(name.as_os_str(), QuoteStyle::Locale),
            text
        ),
    );
    if let Some(p) = a.random_source.as_ref() {
        r = r.path(Path::new(p));
    }
    if let Some(e) = err {
        r = r.io(e);
    }
    r
}

/// `close_stdout`'s message (`closeout.c:116-129`): `write error: <strerror>`, with no
/// file name — the reference never calls `close_stdout_set_file`. Measured with
/// `shuf -e a -o /dev/full`.
fn write_error(e: &io::Error) -> ErrRecord {
    ErrRecord::new(
        crate::Shuf::META.name,
        format!("write error: {}", error_text(e)),
    )
}

// ------------------------------------------------------------------ the input

/// Which of the reference's inputs this is (`shuf.c:499-537` picks exactly one).
#[derive(PartialEq, Eq, Clone, Copy, Debug, Default)]
enum Kind {
    /// nothing at all: `-n 0` (`shuf.c:500-504`), or an input with no lines
    #[default]
    Nothing,
    /// `-e` (`shuf.c:505-514`, `input_from_argv`): each operand is one line
    Args,
    /// `-i LO-HI` (`shuf.c:515-518`): the numbers `LO`..=`HI`
    Range,
    /// the input read whole (`shuf.c:526-529`, `read_input`)
    Bytes,
    /// the input sampled (`shuf.c:530-536`, `read_input_reservoir_sampling`)
    Reservoir,
}

/// The input as `shuf.c` holds it: `line`/`n_lines`, `lo_input`, or the reservoir.
#[derive(Default)]
struct Prepared {
    kind: Kind,
    /// the input read whole (`read_input`'s `buf`, `shuf.c:266`)
    buf: Vec<u8>,
    /// `line[]` for that buffer, as offsets: `None` when the input is too big for a `u32`,
    /// and the slices are cut at `run` instead (`Lines::spans`).
    spans: Option<Vec<Line>>,
    /// the reservoir's lines, and the input position each one came from
    res: Vec<Vec<u8>>,
    res_pos: Vec<u64>,
    /// `n_lines`: the number of input lines, `SIZE_MAX` while the reservoir is unread
    n: u64,
    /// `lo_input`, for `-i`
    lo: u64,
}

/// `shuf.c:499-537`: which input this is, and reading it now if reading now is what the
/// reference does. `Err(status)` is an open or read error already recorded.
///
/// `operand` keeps the opened input for the reservoir path, which reads it only after the
/// random source exists (`shuf.c:550-557`); the reference leaves it open on `stdin`.
fn prepare(
    a: &ShufArgs,
    ctx: &RunCtx,
    io: &mut StageIo,
    term: u8,
    head: u64,
    p: &mut Prepared,
    operand: &mut Option<Operand>,
) -> Result<(), Status> {
    // `shuf.c:500-504`: with `-n 0` there is no input at all — no FILE is opened and the
    // stage input is not read (`shuf -n 0 MISSING` exits 0, measured).
    if head == 0 {
        return Ok(());
    }

    // `shuf.c:505-514`: `-e`, whose arguments are the input.
    if a.echo {
        p.kind = Kind::Args;
        p.n = a.operands.len() as u64;
        return Ok(());
    }

    // `shuf.c:515-518`: `-i LO-HI`. The count is the reference's wrapping `size_t`
    // arithmetic (`shuf.c:517`): `LO = HI + 1` is its empty input, which is why
    // `parse_range` accepts `-i 5-4` and why that run exits 0 printing nothing (measured).
    if let Some((lo, hi)) = a.range {
        p.kind = Kind::Range;
        p.lo = lo;
        p.n = hi.wrapping_sub(lo).wrapping_add(1);
        return Ok(());
    }

    // `shuf.c:519-537`: the FILE operand (the reference `freopen`s it onto `stdin`) or,
    // with none, the stage input. At most one operand gets here: a second is `extra
    // operand` (`args.rs`, shuf.c:493-497).
    let mut ops = io.open_operands(ctx, &a.operands);
    let mut op = match ops.next() {
        None => return Ok(()), // no operand and no stage input: `n_lines = 0`
        Some(Err(e)) => {
            // `shuf.c:523`: `error (EXIT_FAILURE, errno, "%s", quotef (operand[0]))`.
            let mut r = ErrRecord::new(
                crate::Shuf::META.name,
                format!(
                    "{}: {}",
                    quote_name(e.path().as_os_str(), QuoteStyle::ShellEscape),
                    error_text(e.io())
                ),
            )
            .path(e.path());
            r = r.io(e.io());
            return Err(die(io, r));
        }
        Some(Ok(op)) => op,
    };
    drop(ops);

    // `input_size ()` (`shuf.c:146-166`): `st_size` of a regular file from where the read
    // stands, `OFF_T_MAX` for anything else — `usable_st_size` is `S_ISREG`.
    let size = match op.input.meta() {
        Some(m) if m.kind == FileKind::File => m.size,
        _ => u64::MAX,
    };

    // `shuf.c:526-529`: `-r`, or no `-n`, or an input of at most 8 MiB is read whole;
    // anything larger with `-n K` is sampled. The reference holds every line in the first
    // case, so that is not the memory escape the card §6 describes — the reservoir is, and
    // it is the reference's own (`shuf.c:51-58`, quoted in the card).
    if a.repeat || head == NO_HEAD_COUNT || size <= RESERVOIR_MIN_INPUT {
        p.buf = match read_whole(&mut op, ctx) {
            Ok(b) => b,
            Err(e) => {
                // `read_input` (`shuf.c:269`) → `error (EXIT_FAILURE, errno, _("read
                // error"))`, with no file name, because the reference reads through
                // `stdin`. Measured on a directory operand: `read error: Is a directory`.
                let mut r = ErrRecord::new(
                    crate::Shuf::META.name,
                    format!("read error: {}", error_text(&e)),
                );
                r = r.io(&e);
                return Err(die(io, r));
            }
        };
        // `read_input` counts the lines first (`shuf.c:272-279`): the buffer gets the
        // terminator it may be missing, then the separators are counted, then `line[]` is
        // built. `line_offsets` is that cut recorded as offsets, and its length is the
        // count; it answers the same lines as `split_seps`, which the unit case
        // `the_offsets_are_the_references_cut` checks. Above 4 GiB an offset would not fit,
        // and the reference's own cut is used for that input instead.
        p.spans = line_offsets(&p.buf, term);
        p.n = match &p.spans {
            Some(s) => s.len() as u64,
            None => split_seps(&p.buf, term).len() as u64,
        };
        p.kind = Kind::Bytes;
        return Ok(());
    }

    p.kind = Kind::Reservoir;
    p.n = u64::MAX; // `shuf.c:556`: unknown until it has been sampled
    *operand = Some(op);
    Ok(())
}

/// `read_input`'s `fread_file` (`shuf.c:268`): all of the input, in memory. The
/// reference does the same on this path; only the reservoir avoids it (`prepare`).
fn read_whole(op: &mut Operand, ctx: &RunCtx) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut it = op.input.chunks();
    while let Some(c) = it.next_chunk() {
        buf.extend_from_slice(c?);
        if ctx.cancelled() {
            // The reference has no interrupted read to report; `run` checks
            // `ctx.cancelled()` when this returns and answers `Status::cancelled`.
            return Err(io::Error::from_raw_os_error(4)); // EINTR
        }
    }
    Ok(buf)
}

/// `read_input_reservoir_sampling (in, eolbyte, k, s, &rsrv)` (`shuf.c:171-235`) for `k`
/// lines, keeping with each sampled line the input position it came from. The reference
/// does not need that (its output is text); the `index` field does (spec card §4), and
/// `Lines::pos` is where the answer is kept.
fn fill_reservoir(
    a: &ShufArgs,
    p: &mut Prepared,
    op: &mut Operand,
    src: &mut dyn Rand,
    term: u8,
    k: u64, // `ahead_lines`, as the call at `shuf.c:551-553` passes it
) -> Result<(), Box<ErrRecord>> {
    // boxed: the record is wider than a Result's arm
    let mut it = op.input.lines(term);
    let mut n: u64 = 0;

    // `shuf.c:184-198`: fill the first `k` slots, in input order. The loop ends either
    // because the input did (`line = nullptr` in the reference) or because `k` were read.
    while n < k {
        match it.next_line() {
            None => break,
            Some(Err(e)) => return Err(Box::new(read_error(&e))), // `shuf.c:229-230`
            Some(Ok(l)) => {
                p.res.push(l.to_vec());
                p.res_pos.push(n);
                n += 1;
            }
        }
    }

    // `shuf.c:201` (`if (line != nullptr)`) is entered only when the loop above stopped at
    // `k`, never at the input: an end of input leaves `line` null. So from here on the
    // count is never below the number of slots, and every slot is a line — there are no
    // holes, which is why the reference's output is `MIN (k, n_lines)` of them.
    if n == k {
        // Each step draws in `[0, n_lines]` — one outcome more than there are slots, and
        // the extra ones go to the reference's `dummy` buffer (`shuf.c:217-218`) — and then
        // reads the next line into whatever the draw chose (`shuf.c:220`). The draw happens
        // before the read that may fail: with `--random-source` that byte is part of GNU's
        // consumption, so it is spent here too.
        loop {
            // `randint_choose (s, n_lines + 1)` (`shuf.c:217`) is `[0, n_lines]`.
            let j = match src.choose_from_range(0..=n) {
                Ok(j) => j,
                Err(e) => return Err(Box::new(rand_err(a, &e))),
            };
            let slot = if j < k { Some(j as usize) } else { None };
            match it.next_line() {
                None => break,
                Some(Err(e)) => return Err(Box::new(read_error(&e))),
                Some(Ok(l)) => {
                    // `shuf.c:220` (`n_lines++`) counts the line the read took. The
                    // reference's `too many input lines` (`shuf.c:222-223`, `EOVERFLOW`)
                    // needs its `randint` (`intmax_t`) to wrap: 2⁶³ lines of input.
                    if let Some(i) = slot {
                        p.res[i] = l.to_vec();
                        p.res_pos[i] = n;
                    }
                    n += 1;
                }
            }
        }
    }

    // `shuf.c:234`: `return MIN (k, n_lines)`.
    p.n = k.min(n);
    p.res.truncate(p.n as usize);
    p.res_pos.truncate(p.n as usize);
    Ok(())
}

/// `read_input_reservoir_sampling`'s and `read_input`'s `ferror (in)` case: `read error`,
/// no file name (`shuf.c:229-230`, `shuf.c:269`).
fn read_error(e: &io::Error) -> ErrRecord {
    let mut r = ErrRecord::new(
        crate::Shuf::META.name,
        format!("read error: {}", error_text(e)),
    );
    r = r.io(e);
    r
}

/// One input line as a place in the buffer: `line[]`'s pointer without the pointer's
/// other half. A whole permutation reads these in its own order, so the size of this
/// array is paid for in cache misses: 8 bytes a line costs half of what a `&[u8]` does
/// (`NOTES.md`, measured at 1M lines).
#[derive(Clone, Copy)]
struct Line {
    start: u32,
    end: u32,
}

/// `read_input`' cut (`shuf.c:272-285`: count the separators, then build `line[]`) with
/// the lines recorded as offsets instead of slices. `None` when an offset would not fit an
/// input over 4 GiB, whose lines stay `split_seps`' slices.
///
/// `the_offsets_are_the_references_cut` checks this against `split_seps` — upstream's
/// verbatim copy of the reference's cut, with its own tests — over both terminators and
/// every input shape that is one byte wide: an empty input, a bare separator, blank lines,
/// a final line with no terminator, and a trailing separator that is not a line. What the
/// two answers are made of is the same; only where it is kept differs.
fn line_offsets(data: &[u8], sep: u8) -> Option<Vec<Line>> {
    if !offsets_fit(data.len()) {
        return None;
    }
    // The reference's own two steps: count, then fill. `c-ctype`-simple work; a byte at a
    // time costs less than the reallocation and the second pass a wrong guess would cause.
    let n = data.iter().filter(|&&b| b == sep).count() + usize::from(unterminated_tail(data, sep));
    let mut out: Vec<Line> = Vec::with_capacity(n);
    let mut start = 0u32;
    for (i, &b) in data.iter().enumerate() {
        if b == sep {
            out.push(Line {
                start,
                end: i as u32,
            });
            start = i as u32 + 1;
        }
    }
    // The buffer's last byte is not a separator, and the buffer is not empty: that tail is
    // a line (`shuf.c:274-277` adds the terminator it was missing).
    if (start as usize) < data.len() {
        out.push(Line {
            start,
            end: data.len() as u32,
        });
    }
    Some(out)
}

/// Whether every place in a buffer this long fits the `u32` an offset is. Asked once per
/// input, and the answer decides which of the two cuts it gets.
fn offsets_fit(len: usize) -> bool {
    len <= u32::MAX as usize
}

/// Whether the tail of the buffer, after its last separator, is a line of its own.
fn unterminated_tail(data: &[u8], sep: u8) -> bool {
    matches!(data.last(), Some(&b) if b != sep)
}

/// The input lines, indexable the way `shuf.c`'s `line[]` is.
struct Lines<'a> {
    kind: Kind,
    refs: &'a [&'a [u8]],
    /// `line[]` as offsets into the buffer, for the one input that is one buffer
    /// (`line_offsets`); `refs` is empty for it. `Args` and the reservoir keep slices,
    /// whose lines are not in one buffer, and so does an input over 4 GiB.
    spans: Option<(&'a [Line], &'a [u8])>,
    /// the input position of each line, present only where reservoir sampling moved one
    pos: Option<&'a [u64]>,
    /// `n_lines`
    n: u64,
    /// `lo_input`
    lo: u64,
}

impl<'a> Lines<'a> {
    /// The bytes of input line `j`. An input range has no lines, only numbers: its
    /// decimal text goes into `scratch` (`printf ("%ju", lo_input + j)`, `shuf.c:334`),
    /// which is why the answer lives as long as `scratch` does (`'a: 'b` is the line's own
    /// lifetime, which outlives it).
    fn at<'b>(&self, j: u64, scratch: &'b mut Vec<u8>) -> &'b [u8]
    where
        'a: 'b,
    {
        if self.kind == Kind::Range {
            scratch.clear();
            // `shuf.c:334` prints `%ju` of `lo_input + j` in wrapping `size_t`.
            let _ = write!(scratch, "{}", self.lo.wrapping_add(j));
            return &scratch[..];
        }
        match self.spans {
            None => self.refs[j as usize],
            Some((spans, buf)) => {
                let l = spans[j as usize];
                &buf[l.start as usize..l.end as usize]
            }
        }
    }

    /// `index`: the 1-based position of the line in the input — a line number, an `-e`
    /// argument number, or the number of `-i`'s value (spec card §4).
    fn index(&self, j: u64) -> u64 {
        match self.pos {
            None => j + 1,
            Some(p) => p[j as usize] + 1,
        }
    }

    /// `n`: the number, which only an input range is (spec card §4.1).
    fn number(&self, j: u64) -> Option<u64> {
        (self.kind == Kind::Range).then(|| self.lo.wrapping_add(j))
    }
}

// ------------------------------------------------------------- the random source

/// The bytes behind the reference's `randint_source`: `ctx.rng()`, or `--random-source=F`
/// read as `randread.c` reads it. The three cases are `randread_new`'s three answers
/// (lib/randread.c:173-205): a source with nothing in it (`bytes_bound == 0`), the ISAAC
/// generator seeded by `get_nonce` (`name == NULL`), and a fully buffered file.
enum Source {
    /// `randread.c:174-176`, `simple_new (nullptr, nullptr)`: no file, no generator.
    /// `shuf.c` never draws from it — a `bytes_bound` of 0 is its no-draw case — and a
    /// draw from it would read the reference's unseeded ISAAC state, so the honest answer
    /// here is that the bytes ran out.
    Null,
    Core(RngSource),
    File(RandomSourceAdapter<BufReader<ReadHandle>>),
}

impl Rand for Source {
    fn choose_from_range(&mut self, range: RangeInclusive<u64>) -> Result<u64, RandErr> {
        match self {
            Source::Null => Err(RandErr::Eof),
            Source::Core(s) => s.choose_from_range(range),
            Source::File(s) => s.choose_from_range(range),
        }
    }
}

/// `randint_all_new (random_source, bound)` (`shuf.c:543-548`), for the `bound` the
/// reference would pass. `Source::Null` is its `bytes_bound == 0` case: nothing opened.
fn source(a: &ShufArgs, ctx: &RunCtx, bound: u64) -> Result<Source, Box<ErrRecord>> {
    // boxed: the record is wider than a Result's arm
    if bound == 0 {
        return Ok(Source::Null);
    }
    match &a.random_source {
        // `getrandom` (`randread.c:190-202`): the core's random source for this stage,
        // which `--seed N`/`GVNIX_SEED` makes reproducible (api-0.37).
        None => Ok(Source::Core(RngSource::new(ctx.rng()))),
        Some(name) => match ctx.fs().open_read(Path::new(name)) {
            Err(e) => {
                // `shuf.c:547-548`: `error (EXIT_FAILURE, errno, "%s", quotef
                // (random_source))`.
                let mut r = ErrRecord::new(
                    crate::Shuf::META.name,
                    format!(
                        "{}: {}",
                        quote_name(name.as_os_str(), QuoteStyle::ShellEscape),
                        error_text(&e)
                    ),
                )
                .path(Path::new(name));
                r = r.io(&e);
                Err(Box::new(r))
            }
            // `setvbuf (source, s->buf.c, _IOFBF, …)` (`randread.c:188-189`): the file is
            // fully buffered, so a byte at a time is a buffered read and not a syscall
            // each. GNU sizes its buffer by `MIN (sizeof s->buf.c, bytes_bound)`; the size
            // changes no byte of the drawn sequence, so a `BufReader`'s default is used
            // (NOTES.md).
            Ok(h) => Ok(Source::File(RandomSourceAdapter::new(BufReader::new(h)))),
        },
    }
}

// ---------------------------------------------------------------------- output

/// Which of the port's fields the run may set: `RowBuilder` refuses one that is not
/// present in the settled schema (04 §2.2, `Output::schema()`), and the text path prints
/// `line` only (`text.rs`).
struct Slots {
    /// the port takes rows, not our text (`Output::renders_text`, 04 §9.1)
    rows: bool,
    line: bool,
    n: bool,
    index: bool,
}

impl Slots {
    fn of(io: &mut StageIo) -> Slots {
        let rows = !io.out().renders_text();
        let s = io.out().schema().clone();
        Slots {
            rows,
            line: s.is_present(SHUF::LINE),
            n: s.is_present(SHUF::N),
            index: s.is_present(SHUF::INDEX),
        }
    }
}

/// Where the result goes. `-o FILE` gets the bytes, as `freopen (outfile, "w", stdout)`
/// did (shuf.c:569): the reference has no way to write a row to a file, and a decoder
/// after the stage reads that file (`--in text,at=output`, 04 §8), so it holds exactly
/// what GNU would have written there — the line and the delimiter, nothing else. Without
/// `-o` the run writes to the stage port: our text bytes when the port renders text
/// (04 §9.1), rows otherwise.
struct Writer {
    file: Option<BufWriter<WriteHandle>>,
    slots: Slots,
    term: u8,
    /// the line + delimiter, built once per line and reused: the same bytes the
    /// `TextFormatter` writes, which is what G4's `[rows path]` repeat of every case
    /// compares
    buf: Vec<u8>,
}

impl Writer {
    /// One line of the result: its bytes, the input position it came from, and the number
    /// it is when the input was a range. `Ok(true)` is the reader going away.
    fn line(
        &mut self,
        io: &mut StageIo,
        bytes: &[u8],
        index: u64,
        number: Option<u64>,
    ) -> Result<bool, io::Error> {
        if let Some(f) = self.file.as_mut() {
            crate::text::write_line(f, bytes, self.term)?;
            return Ok(false);
        }
        if self.slots.rows {
            let mut b = io.out().row();
            if self.slots.line {
                b = b.set(SHUF::LINE, Value::from_bytes(bytes));
            }
            if self.slots.n {
                b = b.set(SHUF::N, number.map_or(Value::Null, Value::from));
            }
            if self.slots.index {
                b = b.set(SHUF::INDEX, Value::from(index));
            }
            return Ok(b.emit() == Flow::Stop);
        }
        self.buf.clear();
        crate::text::push_line(&mut self.buf, bytes, self.term);
        Ok(io.out().bytes(&self.buf) == Flow::Stop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::{RunOutput, run, run_env};

    fn go(argv: &[&str], stdin: &[u8]) -> RunOutput {
        run::<crate::Shuf>(argv, stdin)
    }

    fn text(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    /// The output lines, owned: a test that keeps them past the run needs that.
    fn lines_of(o: &RunOutput) -> Vec<String> {
        text(o).lines().map(str::to_string).collect()
    }

    fn out(argv: &[&str], stdin: &[u8]) -> (String, u8) {
        let r = go(argv, stdin);
        (text(&r), r.code)
    }

    fn err(argv: &[&str], stdin: &[u8]) -> (String, u8) {
        let r = go(argv, stdin);
        (String::from_utf8_lossy(&r.stderr).into_owned(), r.code)
    }

    /// A seeded run: gvnix's own order, but the same order every time, which is what the
    /// `skip_gnu` goldens `shuf-seeded` and `shuf-i-sql` depend on (spec card §7.1).
    fn seeded(argv: &[&str], seed: &str, stdin: &[u8]) -> RunOutput {
        run_env::<crate::Shuf>(argv, stdin, &[("GVNIX_SEED", seed)])
    }

    /// Spec card §7.3: `-n 0` answers nothing, exits 0, and never opens the operand.
    #[test]
    fn head_count_zero_reads_nothing() {
        assert_eq!(out(&["-n", "0", "/nonexistent"], b""), (String::new(), 0));
        assert_eq!(out(&["-n", "0"], b"a\nb\n"), (String::new(), 0));
        assert_eq!(out(&["-n", "0", "-e", "a"], b""), (String::new(), 0));
        assert_eq!(out(&["-n", "0", "-i", "1-9"], b""), (String::new(), 0));
        // The `-o` file is still created, as the reference's `freopen` is (measured).
        let d = Scratch::new();
        let f = d.path("o");
        assert_eq!(out(&["-n", "0", "-o", &f], b"a\n"), (String::new(), 0));
        assert_eq!(std::fs::metadata(&f).map(|m| m.len()).unwrap_or(9), 0);
    }

    /// Spec card §7.1: an unseeded run is a permutation of the input, and a seeded one is
    /// reproducible.
    #[test]
    fn a_permutation_of_the_input() {
        let r = go(&["-i", "1-20"], b"");
        assert_eq!(r.code, 0);
        let mut v = lines_of(&r);
        assert_eq!(v.len(), 20, "{r:?}");
        v.sort_unstable();
        v.dedup();
        assert_eq!(v.len(), 20, "not a permutation: {}", text(&r));

        let a = text(&seeded(&["-i", "1-20"], "7", b""));
        let b = text(&seeded(&["-i", "1-20"], "7", b""));
        assert_eq!(a, b, "the same seed must give the same order");
    }

    /// Spec card §7.6: a huge `-i` range answers from the sparse permutation, needing only
    /// the drawn count.
    #[test]
    fn a_huge_range_needs_only_the_drawn_count() {
        let r = seeded(&["-i", "1-4000000000", "-n", "5"], "7", b"");
        assert_eq!(r.code, 0, "{}", text(&r));
        assert_eq!(text(&r).lines().count(), 5);
        for l in text(&r).lines() {
            let n: u64 = l.parse().expect("a number in the range");
            assert!((1..=4000000000).contains(&n), "{n}");
        }
    }

    /// The reference's `xalloc_die` for a range whose permutation is a `Vec` of it
    /// (measured on `shuf -i 1-18446744073709551614`): the message, exit 1, no path.
    #[test]
    fn a_range_too_large_to_permute() {
        assert_eq!(
            err(&["-i", "1-18446744073709551614"], b""),
            ("shuf: memory exhausted\n".to_string(), 1)
        );
        // The same range with a count is the sparse path, and answers.
        let r = seeded(&["-i", "1-18446744073709551614", "-n", "3"], "7", b"");
        assert_eq!(r.code, 0, "{}", text(&r));
        assert_eq!(text(&r).lines().count(), 3);
    }

    /// G9's finding at `541d0697`, kept as a case: the fuzz mutation `-i99-90229499` —
    /// thirteen bytes asking for the whole permutation of `99..=90229499`, 90,229,401
    /// values. That array is 715 MB and its draw alone measured 3 s here, past the 5 s a
    /// single fuzz input may take, so it is the range the port refuses (see
    /// `randperm::MAX_DENSE`): the reference's own `xalloc_die` words, and no draw at all.
    #[test]
    fn the_fuzz_range_that_asked_for_ninety_million_values() {
        assert_eq!(
            err(&["-i99-90229499"], b""),
            ("shuf: memory exhausted\n".to_string(), 1)
        );
        // The same range below the budget answers, and its output is a permutation of the
        // values it names. `n` is under `MAX_DENSE`, so this is the dense path.
        let r = seeded(&["-i", "1-100000"], "7", b"");
        assert_eq!(r.code, 0, "{}", text(&r));
        let mut v: Vec<u64> = text(&r)
            .lines()
            .map(|l| l.parse().expect("a number"))
            .collect();
        assert_eq!(v.len(), 100_000, "one line per value in the range");
        v.sort_unstable();
        assert_eq!(v, (1..=100_000).collect::<Vec<u64>>(), "not a permutation");
        // The same range above the count is the sparse path, and answers: what the
        // reference answers for it too.
        let r = seeded(&["-i99-90229499", "-n", "3"], "7", b"");
        assert_eq!(r.code, 0, "{}", text(&r));
        for l in text(&r).lines() {
            let n: u64 = l.parse().expect("a number in the range");
            assert!((99..=90229499).contains(&n), "{n}");
        }
        assert_eq!(text(&r).lines().count(), 3);
    }

    /// `shuf.c:580-582`, measured: `-r` with no lines to repeat, after the random source
    /// was opened and the `-o` file made.
    #[test]
    fn repeat_with_no_input_names_it() {
        assert_eq!(
            err(&["-r", "-n", "3"], b""),
            ("shuf: no lines to repeat\n".to_string(), 1)
        );
        assert_eq!(
            err(&["-r", "-e"], b""),
            ("shuf: no lines to repeat\n".to_string(), 1)
        );
        let d = Scratch::new();
        let f = d.path("o");
        let e = d.path("empty");
        std::fs::write(&e, b"").expect("write");
        assert_eq!(
            err(&["-r", "-n", "3", "-o", &f, &e], b""),
            ("shuf: no lines to repeat\n".to_string(), 1)
        );
        assert_eq!(std::fs::metadata(&f).map(|m| m.len()).unwrap_or(9), 0);
        // `-r -n 0` is not an error: `shuf.c:575` never enters the loop.
        assert_eq!(out(&["-r", "-n", "0", "-e", "a"], b""), (String::new(), 0));
    }

    /// Spec card §7.4: `-r` with a count answers that many lines, each one of the input.
    #[test]
    fn repeat_draws_the_count() {
        let r = seeded(&["-r", "-n", "40", "-e", "a", "b"], "7", b"");
        assert_eq!(r.code, 0, "{}", text(&r));
        assert_eq!(text(&r).lines().count(), 40);
        let mut seen = lines_of(&r);
        seen.sort();
        seen.dedup();
        assert_eq!(seen, vec!["a", "b"], "every line is one of the input");
        for l in text(&r).lines() {
            assert!(l == "a" || l == "b", "{l}");
        }
    }

    /// The random source is opened only when a byte is needed (`randread.c:174-176`), and
    /// the name is quoted the reference's way when it cannot be opened (`shuf.c:547-548`).
    ///
    /// The name asks for two components, `NO_SOURCE` below, and not for a bare
    /// `/nonexistent`: whatever someone else has left at `/` then still cannot be opened, so
    /// the answer stays ENOENT. A CI host had a `/nonexistent` of its own once, and this
    /// test's first assertion that needs a byte answered `no lines to repeat` instead — the
    /// source opened, it simply had no bytes (the two assertions above it, which never read
    /// from it, passed). See `NOTES.md`.
    #[test]
    fn the_random_source_is_opened_only_when_bytes_are_needed() {
        const NO_SOURCE: &str = "--random-source=/nonexistent-gvnix-shuf/no-such";
        const MISSING: &str = "shuf: /nonexistent-gvnix-shuf/no-such: No such file or directory\n";
        assert_eq!(out(&["-n", "0", NO_SOURCE], b""), (String::new(), 0));
        assert_eq!(out(&["-e", NO_SOURCE], b""), (String::new(), 0));
        assert_eq!(err(&["-r", "-e", NO_SOURCE], b""), (MISSING.to_string(), 1));
        assert_eq!(err(&["-e", "a", NO_SOURCE], b""), (MISSING.to_string(), 1));
    }

    /// Spec card §7.1: with `--random-source` the bytes are the reference's — the same
    /// file gives the same answer, and the golden cases compare that answer to GNU's.
    #[test]
    fn a_random_source_file_is_the_reference_bytes() {
        let d = Scratch::new();
        let rs = d.path("rs");
        std::fs::write(&rs, [7_u8; 512]).expect("write");
        let args = [
            "--random-source".to_string(),
            rs.clone(),
            "-n".to_string(),
            "3".to_string(),
            "-i".to_string(),
            "1-20".to_string(),
        ];
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        let (o1, c1) = out(&a, b"");
        let (o2, c2) = out(&a, b"");
        assert_eq!((c1, c2), (0, 0));
        assert_eq!(o1, o2, "the same bytes must give the same result");
        assert_eq!(o1.lines().count(), 3);
    }

    /// A `--random-source` with too few bytes ends the run with `end of file` and the
    /// ‘quoted’ name (spec card §8, `shuf-random-source-short`); measured against GNU.
    #[test]
    fn a_short_random_source_ends_the_run() {
        let d = Scratch::new();
        let rs = d.path("rs");
        std::fs::write(&rs, [1_u8; 2]).expect("write");
        let r = go(&["--random-source", &rs, "-i", "1-100", "-n", "5"], b"");
        assert_eq!(text(&r), "");
        assert_eq!(r.code, 1);
        let e = String::from_utf8_lossy(&r.stderr).into_owned();
        assert_eq!(
            e,
            format!("shuf: ‘{rs}’: end of file\n"),
            "the reference quotes the name here"
        );
    }

    /// Spec card §7.5: a last line without a terminator is a line and gets one.
    #[test]
    fn an_unterminated_last_line_is_a_line() {
        let d = Scratch::new();
        let f = d.path("in");
        std::fs::write(&f, b"a\nb").expect("write");
        let r = go(&[&f], b"");
        assert_eq!(r.code, 0, "{}", String::from_utf8_lossy(&r.stderr));
        let mut got = lines_of(&r);
        assert_eq!(got.len(), 2, "{got:?}");
        got.sort_unstable();
        assert_eq!(got, vec!["a", "b"]);
    }

    /// `-o` writes the result to the file, as `freopen` did; a name that cannot be opened
    /// is the reference's message with the path quoted (`shuf.c:569-570`).
    #[test]
    fn output_file() {
        let d = Scratch::new();
        let f = d.path("o");
        let r = go(&["-e", "b", "a", "-o", &f], b"");
        assert_eq!(r.code, 0, "{}", String::from_utf8_lossy(&r.stderr));
        assert_eq!(text(&r), "", "nothing goes to the port with -o");
        let mut got = std::fs::read(&f).expect("read back");
        // The order is the shuffle's, so the bytes are compared as a multiset.
        got.sort();
        let mut want = b"a\nb\n".to_vec();
        want.sort();
        assert_eq!(got, want);

        // A directory as the name: `shuf: <name>: Is a directory`, exit 1.
        let dir = d.path("");
        let (o, e, code) = one(&["-o", &dir, "-e", "a"]);
        assert_eq!(o, "");
        assert_eq!(e, format!("shuf: {dir}: Is a directory\n"));
        assert_eq!(code, 1);
    }

    /// A directory operand is the reference's `read error` (`shuf.c:269`), with no file
    /// name: the reference reads it through `stdin`.
    #[test]
    fn a_directory_operand_is_a_read_error() {
        let d = Scratch::new();
        let dir = d.sub("in");
        let (_o, e, code) = one(&[&dir]);
        assert_eq!(e, "shuf: read error: Is a directory\n");
        assert_eq!(code, 1);
    }

    /// `-z` changes the delimiter, as `eolbyte` does (`shuf.c:474`).
    #[test]
    fn zero_terminated() {
        let r = go(&["-z", "-e", "a", "b", "c"], b"");
        assert_eq!(r.code, 0);
        // The delimiter is NUL, not a newline; the order is the shuffle's.
        let mut got = r.stdout.clone();
        got.sort();
        let mut want = b"a\0b\0c\0".to_vec();
        want.sort();
        assert_eq!(got, want, "{r:?}");
    }

    /// `-e` arguments are the input lines, in argument order for `index`.
    #[test]
    fn echo_arguments_are_lines() {
        let r = go(&["-e", "x", "y", "z"], b"ignored");
        assert_eq!(r.code, 0);
        let mut v = lines_of(&r);
        v.sort_unstable();
        assert_eq!(v, vec!["x", "y", "z"]);
        // The reference's `input_from_argv` puts the arguments in order and nothing else:
        // with no arguments there is no line at all (measured: exit 0, no output).
        assert_eq!(out(&["-e"], b"a\nb\n"), (String::new(), 0));
    }

    /// `-i 5-4` is the reference's empty input (wrapping `size_t`, `shuf.c:517`), and
    /// `-i 0-0` is one line (measured).
    #[test]
    fn the_empty_and_single_value_ranges() {
        assert_eq!(out(&["-i", "5-4"], b""), (String::new(), 0));
        assert_eq!(out(&["-i", "0-0"], b""), ("0\n".to_string(), 0));
        assert_eq!(
            out(&["-i", "18446744073709551615-18446744073709551615"], b""),
            ("18446744073709551615\n".to_string(), 0)
        );
    }

    /// The rows carry the fields the plan describes (spec card §4): `line` is the text of
    /// the number, `n` is the number, `index` is its 1-based position in the input.
    #[test]
    fn rows_carry_the_fields() {
        let out = gvnix_applet_api::testing::run_rows::<crate::Shuf>(
            &["-i", "1-3"],
            gvnix_applet_api::testing::Feed::Bytes(b""),
            &[("GVNIX_SEED", "7")],
            None,
        );
        assert_eq!(
            out.run.code,
            0,
            "{}",
            String::from_utf8_lossy(&out.run.stderr)
        );
        assert_eq!(out.rows.len(), 3, "{out:?}");
        let mut got: Vec<(u64, u64, String)> = Vec::new();
        for (schema, row) in &out.rows {
            let names = schema.present_names();
            let field = |name: &str| -> Option<Value> {
                let i = names.iter().position(|n| *n == name)?;
                row.get(i).cloned()
            };
            // `-i`: all three fields are present, and `line` is the text of `n`.
            let n = field("n").and_then(|v| v.as_u64()).expect("n: a number");
            let index = field("index")
                .and_then(|v| v.as_u64())
                .expect("index: a number");
            let line = field("line")
                .and_then(|v| v.as_str().map(str::to_string))
                .expect("line: text");
            assert_eq!(line, n.to_string(), "an input range's line is its number");
            got.push((n, index, line));
        }
        got.sort();
        // A permutation of `1..=3` of the range, each with the position it came from.
        assert_eq!(
            got.iter().map(|(n, _, _)| *n).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert_eq!(
            got.iter().map(|(_, i, _)| *i).collect::<Vec<_>>(),
            vec![1, 2, 3],
            "the position of a permutation is its own"
        );
    }

    /// `line_offsets` is the reference's cut (`read_input`: count the separators, build
    /// `line[]`) recorded as places in the buffer instead of pointers. It must answer the
    /// same lines, in the same order, as `split_seps` — upstream's verbatim copy of that
    /// cut, with its own tests — for every input shape that is one byte wide: nothing, a
    /// bare separator, blank lines, a last line with no terminator, a trailing separator
    /// that is not a line, and the NUL and CRLF terminators.
    #[test]
    fn the_offsets_are_the_references_cut() {
        let mut inputs: Vec<Vec<u8>> = [
            b"".as_slice(),
            b"\n".as_slice(),
            b"\n\n".as_slice(),
            b"a".as_slice(),
            b"a\n".as_slice(),
            b"a\nb".as_slice(),
            b"a\n\n".as_slice(),
            b"\n a \n".as_slice(),
            b"\r\n".as_slice(),
            b"a\r\nb\r\n".as_slice(),
            b"a\0b\0".as_slice(),
            b"a\0b".as_slice(),
            b"\0".as_slice(),
        ]
        .into_iter()
        .map(|b| b.to_vec())
        .collect();
        // a many-line buffer, in the shape the corpus has: same lengths, then varying ones
        let mut many = Vec::new();
        for i in 0..5000u32 {
            many.extend_from_slice(format!("line {i}\n").as_bytes());
        }
        inputs.push(many.clone());
        inputs.push({
            let mut m = many.clone();
            m.extend_from_slice(b"no terminator");
            m
        });
        inputs.push({
            let mut m: Vec<u8> = Vec::new();
            for i in 0..2000u32 {
                m.extend_from_slice(format!("l{i}\0").as_bytes());
            }
            m
        });

        for term in [b'\n', 0] {
            for data in &inputs {
                let spans = line_offsets(data, term).expect("these inputs are under 4 GiB");
                let cut: Vec<&[u8]> = spans
                    .iter()
                    .map(|l| &data[l.start as usize..l.end as usize])
                    .collect();
                assert_eq!(cut, split_seps(data, term), "term {term:?}");
            }
        }
    }

    /// The one question the offsets ask: an input over 4 GiB keeps the reference's cut, so
    /// that an index never wraps. The sizes around the boundary, and nothing bigger.
    #[test]
    fn an_input_over_four_gib_does_not_get_offsets() {
        assert!(offsets_fit(u32::MAX as usize));
        assert!(!offsets_fit(u32::MAX as usize + 1));
        assert!(line_offsets(&[b'x'; 3], b'\n').is_some());
    }

    /// `Lines` answers the reference's indexing without a stage: `-i`'s wrapping
    /// (`shuf.c:334`), the 1-based `index`, and the position the reservoir kept.
    #[test]
    fn lines_answer_the_reference_indexing() {
        let refs: Vec<&[u8]> = vec![b"a", b"b"];
        let mut s = Vec::new();

        let l = Lines {
            kind: Kind::Bytes,
            refs: &refs,
            spans: None,
            pos: None,
            n: 2,
            lo: 0,
        };
        assert_eq!(l.at(1, &mut s), b"b");
        assert_eq!(l.index(0), 1);
        assert_eq!(l.number(0), None);

        let r = Lines {
            kind: Kind::Range,
            refs: &[],
            spans: None,
            pos: None,
            n: 3,
            lo: u64::MAX - 1,
        };
        assert_eq!(r.at(0, &mut s), b"18446744073709551614");
        assert_eq!(r.at(2, &mut s), b"0", "wrapping size_t (shuf.c:334)");
        assert_eq!(r.number(2), Some(0));
        assert_eq!(r.index(2), 3);

        let pos: Vec<u64> = vec![7, 2];
        let l = Lines {
            kind: Kind::Reservoir,
            refs: &refs,
            spans: None,
            pos: Some(&pos),
            n: 2,
            lo: 0,
        };
        assert_eq!(l.index(0), 8, "the input position the reservoir kept");
    }

    /// `prepare`'s choice of input, in the reference's order (`shuf.c:499-537`): `-n 0`
    /// first, then `-e`, then `-i`, then the operand — and the reservoir only for a big
    /// file with `-n` (the reference's condition at `shuf.c:526-529`).
    #[test]
    fn the_input_kind_follows_the_arguments() {
        // `-i` ignores the stage input completely.
        assert_eq!(out(&["-i", "7-7"], b"a\nb\n"), ("7\n".to_string(), 0));
        // With no operand and no stage input, there is no line: exit 0, no output.
        assert_eq!(out(&[], b""), (String::new(), 0));
        // An input above the reference's 8 MiB threshold with `-n` is sampled: the answer
        // is still a subset of its lines, and the `index` values say where they came from.
        let d = Scratch::new();
        let f = d.path("big");
        {
            let mut w = std::fs::File::create(&f).expect("create");
            for i in 0..400_000_u64 {
                writeln!(w, "line-{i}-xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx").expect("write");
            }
        }
        let r = seeded(&["-n", "3", &f], "7", b"");
        assert_eq!(r.code, 0, "{}", String::from_utf8_lossy(&r.stderr));
        assert_eq!(text(&r).lines().count(), 3);
        for l in text(&r).lines() {
            assert!(l.starts_with("line-"), "{l}");
        }
    }

    /// `-o` holds exactly what the port would have printed — the line and its delimiter,
    /// and nothing of the row fields (04 §8, `--in text,at=output`). The seed makes both
    /// runs the same order, so this compares bytes.
    #[test]
    fn the_output_file_holds_what_the_port_would_print() {
        let d = Scratch::new();
        let f = d.path("o");
        let to_port = seeded(&["-e", "a", "b", "c", "d"], "7", b"");
        let to_file = seeded(&["-e", "a", "b", "c", "d", "-o", &f], "7", b"");
        assert_eq!(
            to_port.code,
            0,
            "{}",
            String::from_utf8_lossy(&to_port.stderr)
        );
        assert_eq!(
            to_file.code,
            0,
            "{}",
            String::from_utf8_lossy(&to_file.stderr)
        );
        assert_eq!(
            std::fs::read(&f).expect("read back"),
            to_port.stdout,
            "the same bytes by either route"
        );
        assert_eq!(to_file.stdout, Vec::<u8>::new());
    }

    /// `-r` with a count into an `-o` file: the count is what reaches the file, in order,
    /// with the delimiter. The shape is the one `fuzz_args` used to decline, before
    /// api-0.96 put a size cap on the files a sandboxed stage writes (the case below is the
    /// cap itself); this run has no cap, and `-n 0` beside it answers with an empty file
    /// and no error.
    #[test]
    fn a_repeat_written_to_a_file_holds_the_count() {
        let d = Scratch::new();
        let f = d.path("o");
        let r = go(&["-r", "-n", "6", "-e", "a", "b", "-o", &f], b"");
        assert_eq!(r.code, 0, "{}", String::from_utf8_lossy(&r.stderr));
        assert_eq!(r.stdout, Vec::<u8>::new(), "nothing to the port");
        let got = String::from_utf8(std::fs::read(&f).expect("read back")).expect("utf-8");
        assert_eq!(got.lines().count(), 6, "{got:?}");
        assert!(
            got.lines().all(|l| l == "a" || l == "b"),
            "every line is one of the two: {got:?}"
        );

        let empty = d.path("e");
        let r = go(&["-r", "-n", "0", "-e", "a", "-o", &empty], b"");
        assert_eq!(r.code, 0, "{}", String::from_utf8_lossy(&r.stderr));
        assert_eq!(std::fs::read(&empty).expect("read back"), Vec::<u8>::new());
    }

    /// What that cap (api-0.96, the answer to `CONTRACT_REQUEST.md` §2) does to the shape:
    /// under the fuzz runner's own environment — `GVNIX_TEST_CWD`, plus
    /// `GVNIX_TEST_MAX_FILE_BYTES`, which `testing::sandboxed` turns into
    /// `gvnix_sys::limit_file_size` — an astronomical repeat into an `-o` file stops at the
    /// cap, and what shuf answers is its ordinary write error: `write_error`
    /// (`closeout.c:116-129`) prints `write error: <strerror>` and exits 1, and `EFBIG`'s
    /// `strerror` is `File too large`. The run is over in milliseconds, which is why
    /// `fuzz_args` can run this vector instead of declining it.
    ///
    /// An rlimit cannot be undone and every case of this binary shares one process, so the
    /// capped run happens in a child: this test binary again, `--exact` on this case, with
    /// the runner's two variables set (the shape of
    /// `crates/gvnix-sys/tests/file_size.rs`). The parent asserts on the child's status.
    ///
    /// Unix only, and the `cfg` is on a block rather than on the case: `limit_file_size` is
    /// an `Ok(())` no-op elsewhere, and a repeat with no cap to stop it is the disk-filling
    /// shape this case exists to pin down; `lint-applet` counts a platform `#[cfg]` on an
    /// item outside `src/platform/` as a finding, while no gate compiles tests for a cross
    /// target (the note on `applets/split/src/actions.rs`'s byte-name test; `mkdir` and
    /// `mv` carry theirs the same way).
    #[test]
    fn a_write_past_the_test_file_cap_is_the_ordinary_write_error() {
        #[cfg(unix)]
        {
            // the full path libtest filters on: a bare name matches nothing, and a child that
            // ran no test would exit 0 and make this case pass without measuring anything
            const CASE: &str =
                "run::tests::a_write_past_the_test_file_cap_is_the_ordinary_write_error";
            // 1 MiB of the 16 MiB `xtask/src/tools.rs` sets for G9, and the count §2 measured:
            // two bytes a line, so the cap answers it 524288 lines in.
            const CAP: u64 = 1048576;
            const HUGE: &str = "5551555555555";

            if let Some(d) = std::env::var_os("GVNIX_SHUF_FSIZE_CHILD") {
                let dir = std::path::Path::new(&d);
                // A count that costs 4 MB with no cap and 1 MiB with one, run first: if the cap
                // never reached this process the child says so where a wrong filter says so,
                // instead of starting an uncapped repeat of its own.
                let probe = go(&["-r", "-n", "2000000", "-e", "a", "-o", "probe"], b"");
                let plen = std::fs::metadata(dir.join("probe"))
                    .map(|m| m.len())
                    .unwrap_or(0);
                assert!(
                    probe.code == 1 && plen <= CAP,
                    "the cap did not reach the run: a probe repeat wrote {plen} bytes past \
                     {CAP} and exited {}; set GVNIX_TEST_MAX_FILE_BYTES and GVNIX_TEST_CWD \
                     (see this case's comment)",
                    probe.code
                );

                let out = dir.join("out");
                let started = std::time::Instant::now();
                // `-o out` is relative: under `GVNIX_TEST_CWD` that is the scratch dir, and the
                // confined `Authz` would refuse a path outside it.
                let r = go(&["-r", "-n", HUGE, "-e", "a", "-o", "out"], b"");
                let ms = started.elapsed().as_millis();
                let e = String::from_utf8_lossy(&r.stderr).into_owned();
                assert_eq!(
                    (r.code, e.as_str()),
                    (1, "shuf: write error: File too large\n"),
                    "EFBIG answers with the reference's write error ({} ms, stdout {:?})",
                    ms,
                    String::from_utf8_lossy(&r.stdout)
                );
                let got = std::fs::read(&out).expect("the file the run did make");
                assert!(
                    !got.is_empty() && got.len() as u64 <= CAP,
                    "the file stops at the cap, not past it: {} bytes",
                    got.len()
                );
                assert!(
                    got.chunks(2).all(|c| c == b"a\n") && got.len() % 2 == 0,
                    "what reached it is the repeat, whole lines only: first {:?} of {} bytes",
                    &got[..got.len().min(24)],
                    got.len()
                );
                println!(
                    "capped repeat: {} bytes in {ms} ms, exit {}",
                    got.len(),
                    r.code
                );
                return;
            }

            let d = Scratch::new();
            let r = std::process::Command::new(std::env::current_exe().expect("this test binary"))
                .args(["--exact", CASE, "--nocapture"])
                .env("GVNIX_SHUF_FSIZE_CHILD", &d.0)
                .env("GVNIX_TEST_CWD", &d.0)
                .env("GVNIX_TEST_MAX_FILE_BYTES", CAP.to_string())
                .output()
                .expect("run this case again in a child");
            let stdout = String::from_utf8_lossy(&r.stdout).into_owned();
            assert!(
                stdout.contains("1 passed"),
                "the child did not report one passing case (its filter is `{CASE}`):\n{stdout}{}",
                String::from_utf8_lossy(&r.stderr)
            );
            assert!(
                r.status.success(),
                "child: {:?}\n{stdout}{}",
                r.status,
                String::from_utf8_lossy(&r.stderr)
            );
        }
    }

    /// One run, with its stderr as text: the reference's order puts a diagnostic after the
    /// output already written, so tests read both.
    fn one(argv: &[&str]) -> (String, String, u8) {
        let r = go(argv, b"");
        (
            text(&r),
            String::from_utf8_lossy(&r.stderr).into_owned(),
            r.code,
        )
    }

    /// The byte strings a `--random-source` row draws from, by name (`zeros`, `asc`, `hi`,
    /// `mix`), each long enough for the widest draw sequence in `DRAWS`.
    fn rs_bytes(name: &str) -> Vec<u8> {
        match name {
            "zeros" => vec![0_u8; 128],
            "asc" => (0_u8..128).collect(),
            "hi" => vec![0xff_u8; 128],
            "mix" => {
                const M: &[u8] =
                    b"\xd1\xfd\xb9\x9a\xf5\x81\x71\x42\xf9\x7a\x59\x79\xd4\x9c\x8c\x7d";
                M.repeat(8)
            }
            other => panic!("no such byte string: {other}"),
        }
    }

    /// (the byte string, the input as stage input or `None`, the arguments, the reference's
    /// exit code, stdout, stderr). `{rs}` is the random-source file and `{in}` the input as
    /// a FILE operand instead of the stage input.
    type Draw = (
        &'static str,
        Option<&'static str>,
        &'static [&'static str],
        u8,
        &'static str,
        &'static str,
    );

    /// The draws themselves, pinned to the reference's answers (spec card §9 (b)): one row
    /// per byte string and input shape. Every row was recorded from GNU 9.4 in the reference
    /// container with these exact bytes in a `--random-source` file, with the same command
    /// the row makes; the byte strings are what make each draw visible:
    ///
    /// * `zeros` — 128 `0x00`: every draw answers the first value of its range, so a whole
    ///   permutation stays the identity (`randint_uintmax (r, i, n - 1)` = `i`) while the
    ///   reservoir answers `j = 0` and overwrites its first slot with the last line. The two
    ///   permutation paths are told apart by one byte string, and so is the array path a
    ///   FILE input takes from the reservoir a pipe takes at the same `-n`.
    /// * `asc` — `0x00 .. 0x7f`: the values the reference splits out of those bytes rise, so
    ///   the order is neither the identity nor a constant, and the bit-level consumption of
    ///   `lib/randint.c` (a draw takes the bits it needs, not a whole byte) is what decides
    ///   it.
    /// * `hi` — 128 `0xff`: no value is acceptable, so every draw is rejected and the run
    ///   ends where the source ends (`lib/randread.c:105-111`, `shuf.c:607`).
    /// * `mix` — the 16 bytes upstream's `test_gnu_compat_*` record as GNU's, repeated. The
    ///   `-e 1..7` and `-i 1-10` rows answer what upstream records for the same bytes, so
    ///   this recording and upstream's check each other.
    ///
    /// The shapes are the ones the port chooses a different path for: a whole permutation of
    /// 1, 2, 3 and 10 lines; `-n` on a pipe (the reservoir) and on a FILE (the array);
    /// `-n 0`; `-r -n 5`; `-i 1-10` (a permutation of a range) and `-i 1-1000 -n 40` (the
    /// sparse map); `-e a b c`; and `-z`, which makes the input one NUL-terminated record.
    #[test]
    fn the_draws_of_a_byte_string_are_the_references_permutation() {
        #[rustfmt::skip]
        const DRAWS: &[Draw] = &[
        ("zeros", Some("1\n"), &["{rs}"], 0, "1\n", ""),
        ("zeros", Some("1\n2\n"), &["{rs}"], 0, "1\n2\n", ""),
        ("zeros", Some("1\n2\n3\n"), &["{rs}"], 0, "1\n2\n3\n", ""),
        ("zeros", Some("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"), &["{rs}"], 0, "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n", ""),
        ("zeros", Some("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"), &["{rs}", "-n", "1"], 0, "10\n", ""),
        ("zeros", Some("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"), &["{rs}", "-n", "2"], 0, "10\n2\n", ""),
        ("zeros", Some("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"), &["{rs}", "-n", "2", "{in}"], 0, "1\n2\n", ""),
        ("zeros", Some("1\n2\n3\n"), &["{rs}", "-n", "1", "{in}"], 0, "1\n", ""),
        ("zeros", Some("1\n2\n3\n"), &["{rs}", "-r", "-n", "5"], 0, "1\n1\n1\n1\n1\n", ""),
        ("zeros", None, &["{rs}", "-r", "-n", "5", "-e", "a", "b", "c"], 0, "a\na\na\na\na\n", ""),
        ("zeros", None, &["{rs}", "-i", "1-10"], 0, "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n", ""),
        ("zeros", None, &["{rs}", "-i", "1-10", "-n", "5"], 0, "1\n2\n3\n4\n5\n", ""),
        ("zeros", None, &["{rs}", "-i", "1-1000", "-n", "40"], 0, "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13\n14\n15\n16\n17\n18\n19\n20\n21\n22\n23\n24\n25\n26\n27\n28\n29\n30\n31\n32\n33\n34\n35\n36\n37\n38\n39\n40\n", ""),
        ("zeros", None, &["{rs}", "-e", "a", "b", "c"], 0, "a\nb\nc\n", ""),
        ("zeros", Some("1\n2\n3\n"), &["{rs}", "-z"], 0, "1\n2\n3\n\u{0}", ""),
        ("asc", Some("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"), &["{rs}"], 0, "1\n2\n4\n3\n5\n8\n7\n6\n9\n10\n", ""),
        ("asc", Some("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"), &["{rs}", "-n", "2"], 0, "10\n6\n", ""),
        ("asc", Some("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"), &["{rs}", "-n", "3", "{in}"], 0, "1\n2\n4\n", ""),
        ("asc", Some("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"), &["{rs}", "-z"], 0, "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n\u{0}", ""),
        ("asc", None, &["{rs}", "-i", "1-10"], 0, "1\n2\n4\n3\n5\n8\n7\n6\n9\n10\n", ""),
        ("asc", None, &["{rs}", "-i", "1-1000", "-n", "40"], 0, "2\n4\n6\n8\n295\n269\n15\n17\n596\n534\n24\n26\n905\n799\n33\n35\n238\n337\n298\n44\n567\n606\n307\n53\n904\n875\n316\n62\n277\n429\n581\n71\n634\n702\n590\n80\n999\n975\n599\n89\n", ""),
        ("asc", None, &["{rs}", "-r", "-n", "5", "-e", "a", "b", "c"], 0, "a\na\na\na\na\n", ""),
        ("hi", Some("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"), &["{rs}"], 1, "", "shuf: \u{2018}{rs}\u{2019}: end of file\n"),
        ("hi", Some("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"), &["{rs}", "-n", "2"], 1, "", "shuf: \u{2018}{rs}\u{2019}: end of file\n"),
        ("hi", None, &["{rs}", "-i", "1-10"], 1, "", "shuf: \u{2018}{rs}\u{2019}: end of file\n"),
        ("hi", None, &["{rs}", "-i", "1-1000", "-n", "40"], 1, "", "shuf: \u{2018}{rs}\u{2019}: end of file\n"),
        ("hi", None, &["{rs}", "-e", "a", "b", "c"], 1, "", "shuf: \u{2018}{rs}\u{2019}: end of file\n"),
        ("hi", Some("1\n2\n3\n"), &["{rs}", "-r", "-n", "5"], 1, "", "shuf: \u{2018}{rs}\u{2019}: end of file\n"),
        ("mix", Some("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"), &["{rs}"], 0, "10\n2\n8\n7\n3\n9\n6\n5\n1\n4\n", ""),
        ("mix", Some("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"), &["{rs}", "-n", "2"], 0, "4\n1\n", ""),
        ("mix", Some("1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n"), &["{rs}", "-n", "5", "{in}"], 0, "10\n2\n8\n7\n3\n", ""),
        ("mix", None, &["{rs}", "-i", "1-10"], 0, "10\n2\n8\n7\n3\n9\n6\n5\n1\n4\n", ""),
        ("mix", None, &["{rs}", "-i", "1-1000", "-n", "40"], 0, "758\n768\n491\n241\n311\n516\n445\n609\n7\n174\n219\n649\n418\n205\n795\n44\n290\n126\n50\n953\n262\n757\n199\n723\n170\n529\n19\n273\n158\n143\n97\n913\n346\n305\n225\n3\n13\n146\n402\n64\n", ""),
        ("mix", None, &["{rs}", "-e", "1", "2", "3", "4", "5", "6", "7"], 0, "7\n1\n2\n5\n3\n4\n6\n", ""),
        ("mix", Some("1\n2\n3\n"), &["{rs}", "-z"], 0, "1\n2\n3\n\u{0}", ""),
        ("mix", Some("1\n2\n"), &["{rs}", "-n", "0"], 0, "", ""),

        ];
        for &(rs_name, input, args, code, want_out, want_err) in DRAWS {
            let d = Scratch::new();
            let rs = d.path("rs");
            std::fs::write(&rs, rs_bytes(rs_name)).expect("write the byte string");
            let mut argv: Vec<String> = args
                .iter()
                .map(|a| {
                    if *a == "{rs}" {
                        format!("--random-source={rs}")
                    } else {
                        (*a).to_string()
                    }
                })
                .collect();
            let mut input_path = String::new();
            if let Some(i) = argv.iter().position(|a| a == "{in}") {
                argv.remove(i);
                input_path = d.path("in");
                std::fs::write(&input_path, input.expect("a {in} row names an input"))
                    .expect("write the input");
                argv.push(input_path.clone());
            }
            let stdin = input.map(str::as_bytes).unwrap_or(b"");
            let r = go(&argv.iter().map(String::as_str).collect::<Vec<_>>(), stdin);
            let want = |s: &str| s.replace("{rs}", &rs).replace("{in}", &input_path);
            let (out, err) = (text(&r), String::from_utf8_lossy(&r.stderr).into_owned());
            let shape = format!("{rs_name} {} {:?}", input.unwrap_or("<operand>"), args);
            assert_eq!(
                (r.code, out.as_str()),
                (code, want_out),
                "the reference's answer for {shape}"
            );
            assert_eq!(
                err.as_str(),
                want(want_err),
                "the reference's stderr for {shape}"
            );
        }
    }

    /// A test-only scratch tree, removed when the test ends: `rm`'s `Scratch` guard, so
    /// the gate does not name this applet in `note: tests left N entries in TMPDIR`.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Scratch {
            static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let p = std::env::temp_dir().join(format!(
                "gvnix-shuf-test-{}-{n}-{stamp}",
                std::process::id()
            ));
            std::fs::create_dir_all(&p).expect("scratch");
            Scratch(p)
        }

        fn path(&self, name: &str) -> String {
            self.0.join(name).to_string_lossy().into_owned()
        }

        fn sub(&self, name: &str) -> String {
            let p = self.0.join(name);
            std::fs::create_dir_all(&p).expect("sub");
            p.to_string_lossy().into_owned()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
