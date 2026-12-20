//! `paste`: merge the lines of the operands side by side (parallel), or concatenate each
//! operand onto its own output line (`-s`).
//!
//! The loops are the reference's `paste_parallel` (`src/paste.c:169-328`) and `paste_serial`
//! (`src/paste.c:336-413`) reproduced against the stage's ports:
//!
//! - Parallel: for every output row the columns are read and written one at a time, in
//!   order — never one input to its end before the others (02 §2.4; proven by
//!   `tests/diamond.rs`). A column that ended still occupies its position: its delimiter
//!   is written like any other, held back until a later column has data or the row ends
//!   with data somewhere (the reference's `delbuf`, `src/paste.c:292-300`, 322-336). The
//!   delimiter cycle restarts at every row (`src/paste.c:221`), so the separator after
//!   column `i` is `delims[i % len]` — `upstream::paste::delimiter_at`.
//! - A read error closes its column and is reported where the reference reports it: during
//!   the same round, after everything written before it (glibc's `error()` flushes the
//!   output; `io.soft_error` does the same, 04 §4). A column whose read failed after a
//!   partial line first delivers that line — the reference had already printed those bytes
//!   — and reports when it touches the column again, as the reference's next round does.
//!   A failed `fopen` is fatal in parallel mode (`error (EXIT_FAILURE, ...)`,
//!   `src/paste.c:197-205`) and soft in serial mode (`src/paste.c:352-357`).
//! - Serial: every line of one operand joins onto one output row, the cycle restarting
//!   per operand (`src/paste.c:364`); the row ends with the line terminator even for an
//!   empty operand or a failing read (`src/paste.c:394-399`) — exactly one terminator per
//!   operand that was opened. On a read error that terminator comes first: the reference
//!   writes it at `src/paste.c:398-399` and reports at 401-410, which `2>&1` shows
//!   (golden `paste-serial-dir-order`).
//! - One operand without `-s`: the reference's output is its input with a final terminator
//!   added when missing; stream it in chunks like upstream's `write_single_input_source`
//!   instead of buffering lines (kept as `paste_one` below).
//!
//! Text output is written as bytes through the 04 §9.1 fast path; a consumer that reads
//! rows gets text-schema rows whose text is the same bytes (`src/text.rs` keeps `-z`'s
//! rows rendering with NUL terminators, like `rev`'s does). On a terminal the bytes of
//! a row are handed over as the row ends (`Em.terminal`, api-0.78), which is where
//! GNU's stdio line-buffering shows them; off a terminal the 64 KiB batching stays.

use crate::args::PasteArgs;
use crate::upstream::paste::delimiter_at;
use gvnix_applet_api::prelude::*;
use std::io;

/// Bytes collected per port write on the text fast path (comm's and `nl`'s size: one
/// write per row is the cost this path exists to avoid).
const BATCH: usize = 1 << 16;

enum Source {
    /// An operand's `Input` (04 §4: a file opened through `ctx.fs()`, or a handle sharing
    /// the stage input for `-`).
    File(Input),
    /// A named port the core wired (a diamond, 02 §2.4, api-0.34): a `-` operand whose
    /// port exists reads that port instead of a second handle on the stage input.
    Port(String),
}

/// One input column: its source, the operand as given (for the reference's message), and
/// the reader state. The buffers are reused across rows (G10: no allocation per line).
struct Col {
    src: Source,
    name: OsString,
    /// Chunk buffer of the fast reader (comm's `Side` pattern: `Input.chunks` hands out
    /// consumed chunks; the bytes the line still needs are kept here).
    buf: Vec<u8>,
    pos: usize,
    /// The line being read, without its terminator.
    cur: Vec<u8>,
    done: bool,
    /// This column shares one stream with another column (`paste - -`): the reference
    /// reads every `-` operand through the same `stdin` handle, so the columns must take
    /// lines alternately; chunk reads would hand a whole chunk to whichever asks first.
    shared: bool,
    /// A read error whose partial line was already delivered: the reference reports it
    /// when it next touches the column (`ferror` survives to the next round).
    pending_err: Option<io::Error>,
    /// The operand was `-`: this column shares the stage input with other such columns.
    from_stdin: bool,
}

/// Where the rows go. Also carries the reference's row state: the delimiters held back
/// for columns that produced nothing, and whether the row has data anywhere.
struct Em {
    /// True: emit rows (`Output.line_with`); false: the bytes fast path.
    rows: bool,
    /// The output is the process's terminal (04 §9.1, api-0.78: read once, next to
    /// `renders_text()`). GNU's stdio line-buffers there, so a row's bytes must reach
    /// the port as the row ends; off a terminal the 64 KiB batching is kept (G10).
    terminal: bool,
    batch: Vec<u8>,
    /// Row path: the row being built (also plays the role of the reference's `delbuf`).
    row: Vec<u8>,
    /// Text path: delimiters held back for columns that produced no data.
    pend: Vec<u8>,
    seen_data: bool,
}

/// Take a line from one column: true when a line exists (its bytes in `col.cur`, empty
/// for a blank line), false at end of input; a final line with no terminator is still a
/// line. A read error returns with the bytes read so far left in `col.cur` — the caller
/// delivers them like the reference printed them and reports on the next touch.
fn read_line(io: &mut StageIo, col: &mut Col, term: u8) -> Result<bool, io::Error> {
    col.cur.clear();
    if col.shared {
        return read_line_by_line(io, col, term);
    }
    loop {
        let rest = &col.buf[col.pos..];
        if let Some(i) = memchr::memchr(term, rest) {
            col.cur.extend_from_slice(&rest[..i]);
            col.pos += i + 1;
            return Ok(true);
        }
        // What is buffered is the beginning of a line that continues past it.
        col.cur.extend_from_slice(rest);
        col.pos = col.buf.len();
        match fetch(io, col) {
            Err(e) => return Err(e),
            Ok(false) => return Ok(!col.cur.is_empty()),
            Ok(true) => {}
        }
    }
}

/// Drop the bytes already taken and append the next non-empty chunk; false at end of
/// input (comm's `Side.fetch`, same reason: one copy per chunk, not per byte).
fn fetch(io: &mut StageIo, col: &mut Col) -> Result<bool, io::Error> {
    if col.pos >= col.buf.len() {
        col.buf.clear();
    } else if col.pos > 0 {
        col.buf.drain(..col.pos);
    }
    col.pos = 0;
    match &mut col.src {
        Source::File(inp) => push_chunk(&mut col.buf, inp.chunks().next_chunk()),
        Source::Port(p) => push_chunk(
            &mut col.buf,
            io.input_named(p.as_str()).chunks().next_chunk(),
        ),
    }
}

/// Append the next chunk to `buf`; false at end of input.
fn push_chunk(buf: &mut Vec<u8>, got: Option<io::Result<&[u8]>>) -> Result<bool, io::Error> {
    match got {
        None => Ok(false),
        Some(Err(e)) => Err(e),
        Some(Ok(c)) => {
            buf.extend_from_slice(c);
            Ok(true)
        }
    }
}

/// One line at a time, from a stream this column shares with another (`paste - -`:
/// the reference's two `stdin` handles are one stream, and it takes one line at a time
/// from it, so the columns alternate). `Input.lines` keeps any bytes it read beyond the
/// line in the shared `Input`, so alternating per line is correct; `chunks` would hand
/// a whole chunk to whichever column asks first.
fn read_line_by_line(io: &mut StageIo, col: &mut Col, term: u8) -> Result<bool, io::Error> {
    match &mut col.src {
        Source::File(inp) => one_line(inp, term, &mut col.cur),
        Source::Port(p) => one_line(io.input_named(p.as_str()), term, &mut col.cur),
    }
}

fn one_line(inp: &mut Input, term: u8, cur: &mut Vec<u8>) -> Result<bool, io::Error> {
    let mut it = inp.lines(term);
    match it.next_line() {
        None => Ok(false),
        Some(Err(e)) => Err(e),
        Some(Ok(l)) => {
            cur.extend_from_slice(l);
            Ok(true)
        }
    }
}

// --------------------------------------------------------------------------- writer

impl Em {
    fn new(rows: bool, terminal: bool) -> Em {
        Em {
            rows,
            terminal,
            batch: Vec::new(),
            row: Vec::new(),
            pend: Vec::new(),
            seen_data: false,
        }
    }
}

/// Append bytes to the output of the current row. The text path holds at most `BATCH`
/// bytes before handing them to the port; a segment larger than what is left goes to
/// the port itself, so a huge line costs one copy, not two (G9 edge, G10).
fn seg(io: &mut StageIo, em: &mut Em, data: &[u8]) -> Flow {
    if em.rows {
        em.row.extend_from_slice(data);
        return Flow::Continue;
    }
    if !em.batch.is_empty() && em.batch.len() + data.len() > BATCH {
        let f = flush_batch(io, em);
        if f == Flow::Stop {
            return f;
        }
    }
    if data.len() >= BATCH {
        // The segment fills a batch on its own: it goes to the port itself, so reading
        // a long line costs one copy of it (the one in `Col.cur`) and not two.
        return io.out().bytes(data);
    }
    em.batch.extend_from_slice(data);
    if em.batch.len() >= BATCH {
        flush_batch(io, em)
    } else {
        Flow::Continue
    }
}

/// Hand the collected bytes to the port (the reference's stdio buffer does the same at
/// its own size; everything written reaches the output before a later diagnostic, 04 §4).
fn flush_batch(io: &mut StageIo, em: &mut Em) -> Flow {
    if em.batch.is_empty() {
        return Flow::Continue;
    }
    let f = io.out().bytes(em.batch.as_slice());
    em.batch.clear();
    f
}

/// A row is finished: hand its bytes to the port now when the output is a terminal
/// (04 §9.1, api-0.78 — "hand them over after every row when `is_terminal()`"; on
/// GNU's terminal stdio, `interactive.py` shows a row appearing while the input is
/// still open). Off a terminal this does nothing, so G10's batching is unchanged.
fn row_end(io: &mut StageIo, em: &mut Em) -> Flow {
    if !em.terminal {
        return Flow::Continue;
    }
    flush_batch(io, em)
}

/// `<applet>: <operand>: <strerror>` for an input that failed, after everything
/// already written reached the output (the reference's `error (0, err, ...)`).
fn report(io: &mut StageIo, em: &mut Em, path: &Path, e: &io::Error) -> Flow {
    let f = flush_batch(io, em);
    if f == Flow::Stop {
        return f;
    }
    io.soft_error(path, e)
}

/// Append one byte directly to the current output (a delimiter after a column that
/// produced data, or the row terminator): the reference's `xputchar`.
fn raw_byte(io: &mut StageIo, em: &mut Em, b: u8) -> Flow {
    if em.rows {
        em.row.push(b);
        return Flow::Continue;
    }
    em.batch.push(b);
    if em.batch.len() >= BATCH {
        flush_batch(io, em)
    } else {
        Flow::Continue
    }
}

/// Write the delimiters held back for columns that produced nothing (the reference flushes
/// `delbuf` at `src/paste.c:330-334` when the row ends with data).
fn pend_flush(io: &mut StageIo, em: &mut Em) -> Flow {
    if em.rows || em.pend.is_empty() {
        return Flow::Continue;
    }
    em.batch.extend(&em.pend);
    em.pend.clear();
    if em.batch.len() >= BATCH {
        flush_batch(io, em)
    } else {
        Flow::Continue
    }
}

/// What a merge loop tells its caller.
enum Pctl {
    /// The merge finished; the stage answers `io.status()`.
    Continue,
    /// The output closed (04 §4): stop all work, `Status::OK`.
    Stop,
    /// `ctx.cancelled()`: `Status::cancelled()`.
    Cancelled,
}

// --------------------------------------------------------------------------- parallel

fn paste_parallel(
    ctx: &RunCtx,
    io: &mut StageIo,
    cols: &mut [Col],
    em: &mut Em,
    delims: &[u8],
    term: u8,
) -> Pctl {
    let n = cols.len();
    while cols.iter().any(|c| !c.done) {
        if ctx.cancelled() {
            return Pctl::Cancelled;
        }
        em.seen_data = false;
        em.pend.clear();
        em.row.clear();
        for (i, col) in cols.iter_mut().enumerate() {
            // The reference's close-and-report path (`src/paste.c:252-270`): a column
            // that carries an error from the previous round gets it reported now, then
            // the column is closed for good.
            if let Some(e) = col.pending_err.take() {
                let name = col.name.clone();
                if report(io, em, Path::new(&name), &e) == Flow::Stop {
                    return Pctl::Stop;
                }
                col.done = true;
            }
            let got = if col.done {
                false
            } else {
                match read_line(io, col, term) {
                    Err(e) => {
                        if col.cur.is_empty() {
                            let name = col.name.clone();
                            if report(io, em, Path::new(&name), &e) == Flow::Stop {
                                return Pctl::Stop;
                            }
                            col.done = true;
                            false
                        } else {
                            // The partial line reaches the output first (the reference
                            // had already printed those bytes); the error is reported
                            // when the column is touched next.
                            col.pending_err = Some(e);
                            true
                        }
                    }
                    Ok(false) => {
                        col.done = true;
                        false
                    }
                    Ok(true) => true,
                }
            };
            if got {
                em.seen_data = true;
                if pend_flush(io, em) == Flow::Stop {
                    return Pctl::Stop;
                }
                if seg(io, em, &col.cur) == Flow::Stop {
                    return Pctl::Stop;
                }
                if i + 1 < n {
                    let d = delimiter_at(delims, i);
                    if d != 0 && raw_byte(io, em, d) == Flow::Stop {
                        return Pctl::Stop;
                    }
                }
            } else if i + 1 < n {
                // A closed column still occupies its position (the reference saves its
                // delimiter for a later column or the row end).
                let d = delimiter_at(delims, i);
                if d != 0 {
                    if em.rows {
                        em.row.push(d);
                    } else {
                        em.pend.push(d);
                    }
                }
            }
        }
        if em.seen_data {
            if em.rows {
                if io.out().line_with(&em.row, term) == Flow::Stop {
                    return Pctl::Stop;
                }
            } else {
                if pend_flush(io, em) == Flow::Stop {
                    return Pctl::Stop;
                }
                if raw_byte(io, em, term) == Flow::Stop {
                    return Pctl::Stop;
                }
                if row_end(io, em) == Flow::Stop {
                    return Pctl::Stop;
                }
            }
        }
    }
    Pctl::Continue
}

// --------------------------------------------------------------------------- serial

fn paste_serial(ctx: &RunCtx, io: &mut StageIo, a: &PasteArgs, em: &mut Em, term: u8) -> Pctl {
    let wired = io.input_names().to_vec();
    let ops = io.open_operands(ctx, &a.operands);
    let mut k = 0;
    for op in ops {
        if ctx.cancelled() {
            return Pctl::Cancelled;
        }
        let mut col = match op {
            Err(e) => {
                // A failed `fopen` in serial mode: report and go on (the reference's
                // `error (0, ...)` then `continue`, `src/paste.c:352-357`) — without
                // even the terminator this operand contributes nothing at all.
                let f = report(io, em, e.path(), e.io());
                if f == Flow::Stop {
                    return Pctl::Stop;
                }
                continue;
            }
            Ok(o) => {
                // The same port mapping as the parallel merge (a `-` operand whose port
                // the core wired reads that port; see `run` below).
                let stdin = o.is_stdin();
                let src: Source = if stdin && k > 0 && k < wired.len() {
                    Source::Port(wired[k].clone())
                } else {
                    Source::File(o.input)
                };
                Col {
                    src,
                    name: o.name,
                    buf: Vec::new(),
                    pos: 0,
                    cur: Vec::new(),
                    done: false,
                    shared: false,
                    pending_err: None,
                    from_stdin: stdin,
                }
            }
        };
        k += 1;
        // The reference concatenates the whole operand onto one row: every line
        // terminator inside it becomes a delimiter, the cycle restarting per operand
        // (`src/paste.c:364`); a line of the file that has no terminator still gets one
        // on the row, and an operand with no content at all gets the terminator too
        // (`src/paste.c:394-399`), so exactly one terminator per opened operand, always.
        // Each opened operand is exactly one output row (04 §9.1: on the rows path
        // `em.row` is the row buffer; it starts empty for every operand).
        em.row.clear();
        let mut lines = 0;
        let mut failed: Option<io::Error> = None;
        loop {
            match read_line(io, &mut col, term) {
                Err(e) => {
                    if !col.cur.is_empty() {
                        if lines > 0 {
                            let d = delimiter_at(&a.delims, lines - 1);
                            if d != 0 && raw_byte(io, em, d) == Flow::Stop {
                                return Pctl::Stop;
                            }
                        }
                        if seg(io, em, &col.cur) == Flow::Stop {
                            return Pctl::Stop;
                        }
                    }
                    failed = Some(e);
                    break;
                }
                Ok(false) => break,
                Ok(true) => {
                    if lines > 0 {
                        let d = delimiter_at(&a.delims, lines - 1);
                        if d != 0 && raw_byte(io, em, d) == Flow::Stop {
                            return Pctl::Stop;
                        }
                    }
                    if seg(io, em, &col.cur) == Flow::Stop {
                        return Pctl::Stop;
                    }
                    lines += 1;
                }
            }
            if ctx.cancelled() {
                return Pctl::Cancelled;
            }
        }
        // The reference closes the row first and only then reports (`xputchar (line_delim)`
        // at `src/paste.c:398-399`, the `error (0, saved_errno, ...)` at 401-410): with
        // `2>&1` the operand's terminator reaches the output BEFORE its diagnostic —
        // golden `paste-serial-dir-order`, `paste-serial-dir-mid`.
        if em.rows {
            if io.out().line_with(&em.row, term) == Flow::Stop {
                return Pctl::Stop;
            }
        } else {
            if raw_byte(io, em, term) == Flow::Stop {
                return Pctl::Stop;
            }
            if row_end(io, em) == Flow::Stop {
                return Pctl::Stop;
            }
        }
        if let Some(e) = failed.take() {
            let name = col.name.clone();
            if report(io, em, Path::new(&name), &e) == Flow::Stop {
                return Pctl::Stop;
            }
        }
    }
    Pctl::Continue
}

// --------------------------------------------------------------------------- single stream

/// One operand without `-s`: the reference streams its input through, adding the
/// terminator only when the input had data and none at the end. Upstream's
/// `write_single_input_source` (marked adapted; see UPSTREAM.md) — chunks go to the port
/// as they come, so memory stays bounded even for `/dev/zero`-like inputs (G9 edge).
fn paste_one(ctx: &RunCtx, io: &mut StageIo, col: &mut Col, term: u8) -> Pctl {
    let mut has_data = false;
    let mut last = term;
    loop {
        if ctx.cancelled() {
            return Pctl::Cancelled;
        }
        let more: bool = match &mut col.src {
            Source::File(inp) => {
                let mut it = inp.chunks();
                match it.next_chunk() {
                    None => false,
                    Some(Err(e)) => {
                        // A read error ends this operand; the reference reports and closes it.
                        let name = col.name.clone();
                        io.soft_error(Path::new(&name), &e);
                        false
                    }
                    Some(Ok(c)) => {
                        if !c.is_empty() {
                            if io.out().bytes(c) == Flow::Stop {
                                return Pctl::Stop;
                            }
                            has_data = true;
                            last = c[c.len() - 1];
                        }
                        true
                    }
                }
            }
            // `paste_one` runs for a file/stdin operand only (see `run`); a port cannot
            // be borrowed here while the stage's output is written, so this arm ends the
            // input and never happens.
            Source::Port(_) => false,
        };
        if !more {
            break;
        }
    }
    if has_data && last != term && io.out().bytes(&[term]) == Flow::Stop {
        return Pctl::Stop;
    }
    Pctl::Continue
}

// --------------------------------------------------------------------------- entry

pub fn run(a: &PasteArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version`: print and finish, exit 0 — the reference prints from inside
    // its option loop and exits (`case_GETOPT_HELP_CHAR`, `src/paste.c:484-486`), so it
    // beats even a delimiter-list that would fail afterwards.
    if let Some(d) = a.display {
        let text = match d {
            crate::args::Display::Help => crate::args::help_text(),
            crate::args::Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }
    let term = if a.zero { 0u8 } else { b'\n' };
    // 04 §9.1: both decisions about the output are made once, here, before any write.
    let mut em = Em::new(!io.out().renders_text(), io.out().is_terminal());

    let ctl: Pctl;
    if a.serial {
        ctl = paste_serial(ctx, io, a, &mut em, term);
    } else {
        // The reference opens every operand before reading anything (`src/paste.c:225-247`),
        // so a missing operand is reported before any output exists, and the first
        // failure ends the run (its `error (EXIT_FAILURE, ...)`).
        let wired = io.input_names().to_vec();
        let mut cols: Vec<Col> = Vec::new();
        let mut stdin_cols = 0;
        let ops = io.open_operands(ctx, &a.operands);
        for op in ops {
            match op {
                Err(e) => {
                    // The reference's `error (EXIT_FAILURE, ...)` for a failed `fopen`
                    // in column-paste (`src/paste.c:197-205`): one report, nothing read,
                    // the run ends with status 1.
                    report(io, &mut em, e.path(), e.io());
                    return Ok(io.status());
                }
                Ok(o) => {
                    let k = cols.len();
                    let stdin = o.is_stdin();
                    let src: Source = if stdin && k > 0 && k < wired.len() {
                        Source::Port(wired[k].clone())
                    } else {
                        if stdin {
                            stdin_cols += 1;
                        }
                        Source::File(o.input)
                    };
                    cols.push(Col {
                        src,
                        name: o.name,
                        buf: Vec::new(),
                        pos: 0,
                        cur: Vec::new(),
                        done: false,
                        shared: false,
                        pending_err: None,
                        from_stdin: stdin,
                    });
                }
            }
        }
        // Two or more `-` operands share the stage input: take lines alternately, like
        // the reference's handles on one `stdin` (its pitfall §7.2 for `paste - -`).
        if stdin_cols > 1 {
            for c in cols.iter_mut() {
                if c.from_stdin {
                    c.shared = true;
                }
            }
        }
        if cols.is_empty() {
            ctl = Pctl::Continue;
        } else if !em.rows && cols.len() == 1 {
            // Single operand, no `-s`: stream it (upstream's `write_single_input_source`).
            if match cols[0].src {
                Source::File(_) => true,
                Source::Port(_) => false,
            } {
                ctl = paste_one(ctx, io, &mut cols[0], term);
            } else {
                ctl = paste_parallel(ctx, io, &mut cols, &mut em, &a.delims, term);
            }
        } else {
            ctl = paste_parallel(ctx, io, &mut cols, &mut em, &a.delims, term);
        }
    }

    match ctl {
        Pctl::Stop => {
            flush_batch(io, &mut em);
            return Ok(Status::OK);
        }
        Pctl::Cancelled => {
            return Ok(Status::cancelled());
        }
        Pctl::Continue => {}
    }
    // Everything written reaches the output before the stage ends.
    let f = flush_batch(io, &mut em);
    if f == Flow::Stop {
        return Ok(Status::OK);
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::{RunOutput, run, run_env};
    use gvnix_applet_api::{InputSource, OutputTarget, Registration};
    use std::os::unix::fs::PermissionsExt;

    // Every expected byte below is the reference's: measured with
    // `cargo xtask gnu-run paste -- …` in the scratch directory (GNU coreutils 9.4 in
    // the pinned container), and recorded again as golden cases in `tests/golden/`.

    struct Fix {
        dir: PathBuf,
    }

    // Tests run in parallel, so each fixture directory is unique and removed with it.
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    impl Drop for Fix {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Fix {
        fn new(name: &str, files: &[(&str, &[u8])]) -> Fix {
            let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "gvnix-paste-unit-{name}-{}-{n}",
                std::process::id()
            ));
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
            run_env::<crate::Paste>(&argv, stdin, env)
        }

        // The two output ports of one stage in a single buffer, which is what `sh`'s
        // `2>&1` makes them: the reference writes the operand's terminator (`src/paste.c:398-399`)
        // and reports the read error after it (401-410), so the merged bytes fix the order
        // of the two. `gvnix run` has no descriptor duplication yet (CONTRACT_REQUEST.md §1),
        // so the golden pipeline cases for that order cannot run; the order is pinned here,
        // at the stage. Operands are named relative to the fixture: `RunCtx::new` roots
        // `ctx.fs()` at the fixture directory, which is also what the message quotes back.
        fn merged(&self, args: &[&str]) -> (Vec<u8>, u8) {
            let (mut io, buf) = stage(false);
            let mut ctx = RunCtx::new(
                self.dir.clone(),
                std::collections::BTreeMap::new(),
                1_767_225_600_000_000_000,
                Arc::new(std::sync::atomic::AtomicBool::new(false)),
            );
            let mut argv: Vec<OsString> = vec![OsString::from("paste")];
            argv.extend(args.iter().map(OsString::from));
            let code = Registration::new::<crate::Paste>()
                .applet()
                .main(argv, &mut ctx, &mut io);
            (taken(buf), code)
        }
    }

    /// A stage whose two output ports share one buffer (the `2>&1` shape the tests below
    /// read). With `terminal`, the output port is what `Output::is_terminal()` reports
    /// (`eager` and `sigpipe`: 04 §9.1, api-0.78) — the batching rule under test.
    fn stage(terminal: bool) -> (StageIo, Shared) {
        let buf = Shared(Arc::new(std::sync::Mutex::new(Vec::<u8>::new())));
        let mut io = if terminal {
            StageIo::wire(
                "paste",
                vec![("in".into(), InputSource::Empty)],
                OutputTarget::Writer {
                    w: Box::new(buf.clone()),
                    eager: true,
                    meta: None,
                    probe: None,
                    sigpipe: true,
                },
                OutputTarget::Writer {
                    w: Box::new(buf.clone()),
                    eager: true,
                    meta: None,
                    probe: None,
                    sigpipe: false,
                },
            )
        } else {
            StageIo::new(
                Box::new(std::io::Cursor::new(Vec::<u8>::new())),
                Box::new(buf.clone()),
                Box::new(buf.clone()),
            )
        };
        io.set_applet("paste");
        (io, buf)
    }

    /// What a `stage` buffer holds so far.
    fn taken(s: Shared) -> Vec<u8> {
        s.0.lock().map(|v| v.clone()).unwrap_or_default()
    }

    // One buffer for both output ports of `stage`; the two share it, so what reaches
    // it and in which order is exactly what those tests assert (04 §4: the core flushes
    // the output port before an error line, as glibc's `error()` does).
    #[derive(Clone, Default)]
    struct Shared(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Shared {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            let mut v = self.0.lock().expect("poisoned");
            v.extend_from_slice(b);
            Ok(b.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    #[test]
    fn merges_two_files_line_by_line() {
        let f = Fix::new("basic", &[("a", b"1\n2\n3\n"), ("b", b"x\ny\n")]);
        let r = f.run(&[], &["a", "b"], &[]);
        assert_eq!(r.code, 0);
        // The reference keeps the separator for the finished last column too
        // (measured: `paste a3 b1` -> "x\tb\ny\t\nz\t\n").
        assert_eq!(r.stdout, b"1\tx\n2\ty\n3\t\n");
    }

    #[test]
    fn a_finished_column_keeps_its_position() {
        // Measured: `paste xy n3 xy` -> "x\t1\tx", "y\t2\ty", "\t3\t".
        let f = Fix::new(
            "uneven",
            &[("a", b"x\ny\n"), ("b", b"1\n2\n3\n"), ("c", b"x\ny\n")],
        );
        let r = f.run(&[], &["a", "b", "c"], &[]);
        assert_eq!(r.stdout, b"x\t1\tx\ny\t2\ty\n\t3\t\n");
    }

    #[test]
    fn delimiters_cycle_by_column_and_restart_every_row() {
        // Measured: `paste -d ',;' n3 xy` -> "1,x", "2,y", "3,".
        let f = Fix::new("cycle", &[("a", b"1\n2\n3\n"), ("b", b"x\ny\n")]);
        let r = f.run(&["-d", ",;"], &["a", "b"], &[]);
        assert_eq!(r.stdout, b"1,x\n2,y\n3,\n");
    }

    #[test]
    fn the_nul_delimiter_writes_nothing_but_occupies_its_slot() {
        // Pitfall 3, measured with `-d '\0z'`: columns 0/1 glued, 1/2 separated by 'z'.
        let f = Fix::new("d0", &[("a", b"1\n2\n3\n"), ("b", b"x\ny\n")]);
        let r = f.run(&["-d", r"\0z"], &["a", "b"], &[]);
        assert_eq!(r.stdout, b"1x\n2y\n3\n");
    }

    #[test]
    fn reads_stdin_twice_alternating() {
        // Pitfall 2, measured: `printf '1\n2\n3\n4\n' | paste - -`.
        let r = run::<crate::Paste>(&["-", "-"], b"1\n2\n3\n4\n");
        assert_eq!(r.code, 0);
        assert_eq!(r.stdout, b"1\t2\n3\t4\n");
        // Three `-`: still one alternating stream (measured).
        let r = run::<crate::Paste>(&["-", "-", "-"], b"1\n2\n3\n4\n");
        assert_eq!(r.stdout, b"1\t2\t3\n4\t\t\n");
    }

    #[test]
    fn serial_joins_each_operand_onto_one_row() {
        // Measured: `paste -s -d+ n3` -> "1+2+3\n".
        let f = Fix::new("serial", &[("a", b"1\n2\n3\n")]);
        let r = f.run(&["-s", "-d", "+"], &["a"], &[]);
        assert_eq!(r.stdout, b"1+2+3\n");
    }

    #[test]
    fn serial_restarts_the_delimiter_cycle_per_operand() {
        // The upstream test of this name, at the reference's bytes (measured).
        let f = Fix::new(
            "serial-reset",
            &[("f1", b"a\nb\n"), ("f2", b"c\nd\ne\n"), ("f3", b"f\ng\n")],
        );
        let r = f.run(&["-d", ":|", "-s"], &["f1", "f2", "f3"], &[]);
        assert_eq!(r.stdout, b"a:b\nc:d|e\nf:g\n");
    }

    #[test]
    fn empty_operands_and_missing_terminators() {
        // Measured: `paste nonl xl` -> "1\tx"; `paste -s z z` with `z` empty -> "\n\n"
        // (the reference answers the terminator even for an operand with no content,
        // `src/paste.c:394-399`); one operand streams and gains a final terminator.
        let f = Fix::new("nonl", &[("a", b"1"), ("b", b"x\n"), ("z", b"")]);
        let r = f.run(&[], &["a", "b"], &[]);
        assert_eq!(r.stdout, b"1\tx\n");
        let r = f.run(&["-s"], &["z", "z"], &[]);
        assert_eq!(r.stdout, b"\n\n");
        let r = f.run(&[], &["a"], &[]);
        assert_eq!(r.stdout, b"1\n");
        let r = f.run(&[], &["z"], &[]);
        assert_eq!(r.stdout, b"");
    }

    #[test]
    fn zero_terminated_rows() {
        // Measured: `printf '1\n2\n' | paste -z -` -> "1\n2\n\0".
        let r = run::<crate::Paste>(&["-z"], b"1\n2\n");
        assert_eq!(r.stdout, b"1\n2\n\0");
        let f = Fix::new("z", &[("a", b"1\x002\x00"), ("b", b"x\0")]);
        let r = f.run(&["-z"], &["a", "b"], &[]);
        assert_eq!(r.stdout, b"1\tx\x002\t\x00");
    }

    #[test]
    fn a_missing_operand_is_fatal_in_parallel_mode() {
        // Measured: `paste n3 nope` -> one message, exit 1, no output at all
        // (the reference opens every operand before reading: `src/paste.c:197-205`).
        let f = Fix::new("missing", &[("a", b"1\n")]);
        let r = f.run(&[], &["a", "nope"], &[]);
        assert_eq!(r.code, 1);
        assert_eq!(r.stdout, b"");
        let s = String::from_utf8(r.stderr).expect("stderr");
        assert!(s.contains("nope: No such file or directory"), "{}", s);
    }

    #[test]
    fn a_missing_operand_continues_the_serial_merge() {
        // Measured: `paste -s x1 nope x1` -> both copies, then the message, exit 1.
        let f = Fix::new("serial-missing", &[("a", b"x\n")]);
        let r = f.run(&["-s"], &["a", "nope", "a"], &[]);
        assert_eq!(r.stdout, b"x\nx\n");
        assert_eq!(r.code, 1);
        let s = String::from_utf8(r.stderr).expect("stderr");
        assert!(s.contains("nope: No such file or directory"), "{}", s);
    }

    #[test]
    fn a_read_error_closes_the_column_and_the_run_continues() {
        // An unreadable operand (mode 000): the reference reports and exits 1, and a
        // column that fails is closed like one that ended (its position stays).
        let f = Fix::new("perm", &[("locked", b"a\n"), ("b", b"x\ny\n")]);
        let p = f.dir.join("locked");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        let r = f.run(&[], &["locked", "b"], &[]);
        assert_eq!(r.code, 1);
        // Parallel mode: the reference `fopen`s every operand first and exits on the
        // first failure (`src/paste.c:197-205`), so nothing is read and nothing printed.
        assert_eq!(r.stdout, b"");
        let s = String::from_utf8(r.stderr).expect("stderr");
        assert!(s.contains("Permission denied"), "{}", s);
    }

    #[test]
    fn the_unescaped_backslash_answer_is_the_reference_message() {
        // Measured: `paste -d '\' a b` -> exit 1, no "Try" line, nothing read.
        let r = run::<crate::Paste>(&["-d", "\\"], b"");
        assert_eq!(r.code, 1);
        assert_eq!(r.stdout, b"");
        let s = String::from_utf8(r.stderr).expect("stderr");
        assert!(
            s.contains("delimiter list ends with an unescaped backslash: \\"),
            "{}",
            s
        );
        assert!(!s.contains("Try"), "{}", s);
    }

    #[test]
    fn help_and_version_print_and_exit_zero() {
        let r = run::<crate::Paste>(&["--help"], b"");
        assert_eq!(r.code, 0);
        let s = String::from_utf8(r.stdout).expect("help");
        assert!(s.contains("Usage: paste [OPTION]... [FILE]..."), "{}", s);
        let r = run::<crate::Paste>(&["--version"], b"");
        assert_eq!(r.code, 0);
        assert!(
            String::from_utf8(r.stdout)
                .expect("utf-8")
                .starts_with("paste (gvnix, GNU coreutils compatible) 9.4\n"),
            "{}",
            r.code
        );
    }

    #[test]
    fn a_read_error_follows_the_terminator_written_for_its_operand() {
        // Measured against the host's GNU 9.4: `paste -s dir 2>&1 | cat -A` answers
        //     $
        //     paste: dir: Is a directory$
        // — the operand's terminator comes first (`src/paste.c:398-399`) and only then
        // the diagnostic (401-410). `tests/rows.rs` runs the same through the row path.
        let f = Fix::new("order", &[("a", b"a\nb\n"), ("b", b"q\n")]);
        std::fs::create_dir(f.dir.join("dir")).expect("mkdir");
        let (out, code) = f.merged(&["-s", "dir"]);
        assert_eq!(out, b"\npaste: dir: Is a directory\n");
        assert_eq!(code, 1);
        // `-s a dir b`: the failed row is closed before its message, the operands after
        // it follow the message (`-s dir dir` twice in a row, as measured too).
        let (out, code) = f.merged(&["-s", "a", "dir", "b"]);
        assert_eq!(out, b"a\tb\n\npaste: dir: Is a directory\nq\n");
        assert_eq!(code, 1);
        let (out, code) = f.merged(&["-s", "dir", "dir"]);
        assert_eq!(
            out,
            b"\npaste: dir: Is a directory\n\npaste: dir: Is a directory\n",
        );
        assert_eq!(code, 1);
    }

    #[test]
    fn a_line_that_fills_a_batch_goes_straight_to_the_port() {
        // `seg`'s own rule (the review's REQUIRED 3: memory is bounded by the longest
        // line per column): a segment of BATCH bytes or more is handed to the port itself,
        // so a long line exists once — in `Col.cur` — instead of being copied again
        // into the output batch. A shorter one stays collected, as G10 measures.
        let (mut io, buf) = stage(false);
        let mut em = Em::new(false, false);
        let line: Vec<u8> = (0..BATCH + 1).map(|_| b'x').collect();
        assert_eq!(seg(&mut io, &mut em, line.as_slice()), Flow::Continue);
        assert!(
            em.batch.is_empty(),
            "the line must not be copied into the batch"
        );
        assert_eq!(taken(buf).len(), line.len(), "it reached the port once");
        assert_eq!(seg(&mut io, &mut em, b"ab"), Flow::Continue);
        assert_eq!(em.batch, b"ab", "a short segment stays collected");
        let _ = io;
    }

    #[test]
    fn a_row_reaches_a_terminal_as_the_row_ends() {
        // 04 §9.1 (api-0.78) on `Em` itself: with the terminal flag the batch is empty
        // once a row ended (its bytes reached the port); without it the bytes are still
        // held, which is the batching G10 measures. The port is made to report a
        // terminal the way the runner does: `eager` and `sigpipe` (`output.rs:179`).
        let (mut io, buf) = stage(true);
        assert!(io.out().is_terminal(), "the port must read as a terminal");
        let mut em = Em::new(false, true);
        seg(&mut io, &mut em, b"a");
        raw_byte(&mut io, &mut em, b'\n');
        assert!(row_end(&mut io, &mut em) == Flow::Continue);
        assert!(em.batch.is_empty(), "the row must have been handed over");
        assert_eq!(taken(buf), b"a\n");

        let (mut io, buf) = stage(false);
        assert!(!io.out().is_terminal(), "a pipe is not a terminal");
        let mut em = Em::new(false, false);
        seg(&mut io, &mut em, b"a");
        raw_byte(&mut io, &mut em, b'\n');
        row_end(&mut io, &mut em);
        assert_eq!(em.batch, b"a\n", "off a terminal the bytes stay collected");
        assert!(taken(buf).is_empty(), "nothing reached the port");
    }
}
