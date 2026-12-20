//! `od`'s data path: read the (concatenated, optionally skipped and limited) input,
//! render every block and write the lines. The structure is `dump`/`dump_strings`/
//! `write_block` from od.c, with the adaptations the playbook requires:
//!
//! * the input is [`Concat`], a lazy walk of [`StageIo::open_operands`]: a file that
//!   fails to open is reported (`od: f: No such file or directory`) and skipped, a file
//!   that fails mid-read is reported where the read failed and treated as EOF, and the
//!   walk moves on — GNU's `open_next_file`/`check_and_close` behavior.
//! * every emitted block checks [`Flow::Stop`], and `ctx.cancelled()` is checked between
//!   blocks (the playbook's contract).
//!
//! Every emitted line goes through [`Sink`]: the bytes a text consumer reads (04 §9.1 —
//! the same bytes the rows path renders, checked by G4/G7 under `GVNIX_TEST_FORCE_ROWS=1`),
//! or the row a rows consumer reads, with exactly the fields the settled mask asks for
//! (spec card §4.1).

use gvnix_applet_api::prelude::*;

use crate::args::{Display, Invocation, OdArgs, Radix};
use crate::odfmt::{self, AddrForm, LineCtx};

/// The chunk size of the skip loop (GNU uses BUFSIZ; any size is equivalent).
const SKIP_CHUNK: usize = 8192;

/// The most a single `-N`-bounded read asks the input for. GNU reads `-N`'s remainder in
/// 16-byte syscalls (measured: coreutils 9.4 `od -N100` issues six 16-byte reads); the
/// final position — the only observable — is the same for any chunk size, and a larger
/// chunk keeps a big `-N` off a syscall cliff.
const READ_CHUNK: u64 = 8192;

pub fn run(a: &OdArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        let _ = io.out().flush();
        return Ok(Status::OK);
    }
    let inv = &a.inv;

    // GNU never reads past `-N` in a normal dump: the run consumes exactly `skip + limit`
    // bytes and stops (measured: coreutils 9.4 `od -N27` on a 35-byte file reads 27;
    // `od -j5 -N3` reads 8). Strings mode is the exception — GNU reads whole buffers and
    // lets the end check halt the scan (measured: `od -S1 -N7` on a 20 KB file reads one
    // 4096-byte buffer, not 7).
    let max_read = if inv.strings.is_some() {
        None
    } else {
        inv.limit.map(|l| inv.skip.saturating_add(l))
    };
    let mut concat = Concat::open(io, ctx, &inv.files, max_read);
    // GNU opens the first input before anything else, and when no operand can be
    // opened it goes straight to cleanup: the open errors are all there is, no dump
    // output, exit 1 (od.c:1909-1912; measured: `od no-such-file` → nothing on stdout).
    if !inv.files.is_empty() && !concat.warm(io) {
        return Ok(io.status());
    }
    if inv.skip > 0 && !concat.skip(io, inv.skip) {
        // `error (EXIT_FAILURE, 0, "cannot skip past end of combined input")` (od.c:1103).
        io.err_record(ErrRecord::new(
            "od",
            "cannot skip past end of combined input",
        ));
        return Ok(io.status());
    }

    // The block geometry (od.c:1919-1965): the lcm decides the default width, `--width`
    // is accepted only when it is a multiple of the lcm.
    let lcm = odfmt::lcm_of(&inv.specs);
    let bytes_per_block = if inv.width_specified {
        if inv.width % lcm as u64 == 0 {
            inv.width as usize
        } else {
            note(
                io,
                format!(
                    "warning: invalid width {}; using {} instead",
                    inv.width, lcm
                ),
            );
            lcm
        }
    } else if lcm < 16 {
        lcm * (16 / lcm)
    } else {
        lcm
    };
    // GNU callocs its pair of block buffers up front: probe that a width is holdable
    // *before* anything is computed from it (review round 1, item 2: `pad_widths`' layout
    // arithmetic wrapped around the probe and panicked on `-w9223372036854775807` with a
    // 1-byte type), and an overflowing layout is the same `memory exhausted`.
    if !width_held(bytes_per_block) {
        io.err_record(ErrRecord::new("od", "memory exhausted"));
        return Ok(io.status());
    }
    let (_, pads) = match odfmt::pad_widths(&inv.specs, bytes_per_block) {
        Some(p) => p,
        None => {
            io.err_record(ErrRecord::new("od", "memory exhausted"));
            return Ok(io.status());
        }
    };

    // The address form: the traditional pseudo-start switches to the paren/label forms
    // (od.c:1145-1167, 1829-1837).
    let address = match &inv.pseudo_start {
        None => match inv.radix {
            Radix::None => AddrForm::None,
            r => AddrForm::Std {
                base: r.base(),
                pad_len: r.pad_len(),
            },
        },
        Some(ps) => {
            let pseudo_offset = ps.wrapping_sub(inv.skip);
            match inv.radix {
                Radix::None => AddrForm::Paren { pad_len: 7 },
                r => AddrForm::Label {
                    base: r.base(),
                    pad_len: r.pad_len(),
                    pseudo_offset,
                },
            }
        }
    };

    // `input_swap` (od.c:1717): `--endian` picks a word order, and the host's word order
    // decides whether a swap is needed (the host is little-endian on every platform
    // gvnix ships; on a big-endian host `big` reads as no swap).
    let swap = match inv.endian_big {
        Some(want_big) => {
            // The host's word order decides whether a swap is needed (od.c:1717): a
            // big-endian host reads `--endian=big` as no swap. A word is big-endian on
            // this host when `[1, 0]` decodes to 0x0100.
            let host_big = u16::from_ne_bytes([1, 0]) == 0x0100;
            want_big != host_big
        }
        None => false,
    };

    let line_ctx = LineCtx {
        specs: &inv.specs,
        pads: &pads,
        bytes_per_block,
        address,
        swap,
    };

    if let Some(string_min) = inv.strings {
        let mut sink = Sink::new(io);
        dump_strings(&mut concat, &mut sink, string_min, inv, &line_ctx.address)?;
        return Ok(io.status());
    }
    let mut sink = Sink::new(io);
    dump(&mut concat, &mut sink, ctx, inv, &line_ctx)?;
    Ok(io.status())
}

/// One emitted line, as the stage's consumer reads it (04 §9.1): when the consumer reads
/// text, the line's bytes plus a newline — the bytes the rows path renders through
/// [`crate::text::OdText`], so both paths agree byte for byte; when it reads rows, the row
/// with exactly the fields the settled mask asks for (spec card §4.1).
struct Sink<'a> {
    io: &'a mut StageIo,
    /// The consumer reads text: write the bytes directly (04 §9.1).
    text: bool,
    /// The output schema's field names and presence mask, in schema order (04 §2.2).
    names: Vec<String>,
    present: Vec<bool>,
    lineno: u64,
    vals: Vec<Value>,
}

impl Sink<'_> {
    fn new(io: &mut StageIo) -> Sink<'_> {
        let text = io.out().renders_text();
        let names = io
            .out()
            .schema()
            .fields
            .iter()
            .map(|f| f.path.to_string())
            .collect();
        let present = io.out().schema().present.clone();
        Sink {
            io,
            text,
            names,
            present,
            lineno: 0,
            vals: Vec::new(),
        }
    }

    /// One line of od's output: its rendered text, the byte offset its address column
    /// prints, and the raw input bytes it dumps — `None` for a line that dumps none (a
    /// `*` line, the final offset line), which the row then carries as `Value::Null`
    /// (a value that really does not exist for this row, output.rs).
    fn emit(&mut self, line: &[u8], offset: u64, bytes: Option<&[u8]>) -> Flow {
        if self.text {
            let mut f = self.io.out().bytes(line);
            if f == Flow::Continue {
                f = self.io.out().bytes(b"\n");
            }
            return f;
        }
        self.lineno += 1;
        self.vals.clear();
        self.vals.resize(self.names.len(), Value::Absent);
        for (i, name) in self.names.iter().enumerate() {
            self.vals[i] = match name.as_str() {
                "line" => Value::from_bytes(line),
                "lineno" => Value::U64(self.lineno),
                "offset" => Value::U64(offset),
                "bytes" => bytes.map_or(Value::Null, Value::from_bytes),
                // A field of some other schema: od has nothing to give it.
                _ => Value::Absent,
            };
        }
        // Only the present fields are set: `RowBuilder::set` debug-asserts on an absent
        // one, and a row carries exactly what the mask asked for.
        let mut b = self.io.out().row();
        for (id, want) in self.present.iter().enumerate() {
            if *want {
                b = b.set(id as FieldId, self.vals[id].clone());
            }
        }
        b.emit()
    }
}

/// A glibc `error (0, 0, …)` note: one line on stderr with the `<prog>: ` prefix, the
/// status untouched, stdout flushed first (grep's `note`).
fn note(io: &mut StageIo, message: String) {
    let _ = io.out().flush();
    let line = format!("od: {message}");
    let _ = io.err().line(line.as_bytes());
    let _ = io.err().flush();
}

/// The fallible probe of [`dump`]: one width-sized reservation, dropped at once.
/// GNU callocs its pair of block buffers up front (od.c:1370), so a width no machine
/// can hold prints `od: memory exhausted`, exit 1, with no output (measured: coreutils
/// 9.4 at `-w1000000000000` and `-w888888888888888888`); a plain `vec![0u8; width]`
/// would instead let the allocator abort the process (exit 134 — a signal death 05 §G9
/// rejects; fuzz_args found exactly that on `-w+888888888888888888`). Holding the pair
/// is what the deep-stage fuzzer caught next: `-w1340298144` on a tiny input zero-
/// filled 2 × 1.3 GB before a byte was read, and the RSS cap stopped the run — GNU's
/// calloc leaves its pages untouched, so resident memory must too. The probe keeps
/// GNU's failure boundary (the per-calloc size) without holding anything; the real
/// buffers grow only as bytes arrive, so memory follows min(width, input).
fn width_held(bpb: usize) -> bool {
    let mut v: Vec<u8> = Vec::new();
    v.try_reserve_exact(bpb).is_ok()
}

/// The fallible probe of [`dump_strings`]' up-front buffer: GNU `xmalloc`s
/// `MAX (100, string_min + 1)` bytes before reading anything (review round 1, item 3:
/// from `-S1099511627776` upwards on this host it prints `od: memory exhausted`, exit 1,
/// while gvnix exited 0 with no output). Same shape as [`width_held`]: reserve, drop at
/// once — the real buffers below still grow only as bytes arrive, so memory follows the
/// input, not the option.
fn string_buf_held(string_min: usize) -> bool {
    let mut v: Vec<u8> = Vec::new();
    v.try_reserve_exact(std::cmp::max(100, string_min.saturating_add(1)))
        .is_ok()
}

/// `dump` (od.c:1363): the block loop with `-N`'s limit, the zero-padded final block and
/// the trailing offset line.
fn dump(
    concat: &mut Concat,
    sink: &mut Sink,
    ctx: &mut RunCtx,
    inv: &Invocation,
    line_ctx: &LineCtx,
) -> Result<(), RunError> {
    let bpb = line_ctx.bytes_per_block;
    // GNU callocs its pair of block buffers up front; a width no machine can hold
    // reports `memory exhausted` and exits 1 with no output (see `width_held`). We
    // probe that boundary but hold nothing: the buffers below start empty and grow
    // only as bytes are read ([`Concat::read`]), capped at the width, so resident
    // memory follows min(width, input) — GNU's calloc leaves its pages untouched and
    // so do we. Nothing has been written when the probe fires, matching GNU's bare
    // message.
    if !width_held(bpb) {
        sink.io.err_record(ErrRecord::new("od", "memory exhausted"));
        return Ok(());
    }
    let mut blocks: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
    let mut idx = 0usize;
    let mut current_offset = inv.skip;
    let mut first = true;
    let mut prev_pair_equal = false;
    let end_offset = inv.limit.map(|l| inv.skip + l);

    // The bytes the last full block read: the loop ends with the count that block read,
    // or with 0 when the limit was reached with nothing read (od.c:1381-1385 — the
    // final-block code below must not reprint the last full block).
    let n_bytes_read = match end_offset {
        Some(end) => loop {
            if current_offset >= end {
                break 0;
            }
            let n_needed = std::cmp::min(end - current_offset, bpb as u64) as usize;
            let n = match concat.read(sink.io, &mut blocks[idx], n_needed) {
                Some(n) => n,
                None => {
                    // Even the growth failed: GNU's `memory exhausted`.
                    sink.io.err_record(ErrRecord::new("od", "memory exhausted"));
                    return Ok(());
                }
            };
            if n < bpb {
                break n;
            }
            if write_block(
                sink,
                line_ctx,
                bpb,
                current_offset,
                &blocks[1 - idx],
                &blocks[idx],
                n,
                &mut first,
                &mut prev_pair_equal,
                inv.duplicates,
            ) || ctx.cancelled()
            {
                return Ok(());
            }
            current_offset += n as u64;
            idx = 1 - idx;
        },
        None => loop {
            let n = match concat.read(sink.io, &mut blocks[idx], bpb) {
                Some(n) => n,
                None => {
                    sink.io.err_record(ErrRecord::new("od", "memory exhausted"));
                    return Ok(());
                }
            };
            if n < bpb {
                break n;
            }
            if write_block(
                sink,
                line_ctx,
                bpb,
                current_offset,
                &blocks[1 - idx],
                &blocks[idx],
                n,
                &mut first,
                &mut prev_pair_equal,
                inv.duplicates,
            ) || ctx.cancelled()
            {
                return Ok(());
            }
            current_offset += n as u64;
            idx = 1 - idx;
        },
    };

    // The final, short block, zero-padded up to the smallest multiple of the lcm
    // (od.c:1424-1436).
    if n_bytes_read > 0 {
        let to_write = lcm_pad(line_ctx, n_bytes_read);
        // The buffer holds only what was read (plus stale bytes from an earlier
        // block): extend to to_write — the extension is zero — and clear the tail.
        blocks[idx].resize(to_write, 0);
        blocks[idx][n_bytes_read..to_write].fill(0);
        write_block(
            sink,
            line_ctx,
            bpb,
            current_offset,
            &blocks[1 - idx],
            &blocks[idx],
            n_bytes_read,
            &mut first,
            &mut prev_pair_equal,
            inv.duplicates,
        );
        current_offset += n_bytes_read as u64;
    }

    // `format_address (current_offset, '\n')` (od.c:1438): the final offset line, which
    // dumps no input bytes (`bytes` is Null in a row). Under `-A n` the address form is
    // None, the line is empty, and GNU prints no final line at all — then there is
    // nothing to emit, not even the newline.
    let line = odfmt::format_address(line_ctx.address, current_offset, 0);
    if !line.is_empty() {
        sink.emit(&line, current_offset, None);
    }
    let _ = sink.io.out().flush();
    Ok(())
}

/// One `write_block` (od.c:1176): the `*` abbreviation for a block equal to its
/// predecessor (unless `-v`), else the spec lines. Returns true when the output stopped.
#[allow(clippy::too_many_arguments)]
fn write_block(
    sink: &mut Sink,
    line_ctx: &LineCtx,
    bpb: usize,
    address: u64,
    prev: &[u8],
    curr: &[u8],
    n_bytes: usize,
    first: &mut bool,
    prev_pair_equal: &mut bool,
    duplicates: bool,
) -> bool {
    let mut stop = false;
    if !*first && !duplicates && n_bytes == bpb && prev[..bpb] == curr[..bpb] {
        if !*prev_pair_equal {
            // The `*` line dumps no input bytes: its row carries `bytes` as Null.
            if sink.emit(b"*", address, None) == Flow::Stop {
                stop = true;
            }
            *prev_pair_equal = true;
        }
        // else: two equal predecessors already printed the `*`; print nothing.
    } else {
        *prev_pair_equal = false;
        for line in odfmt::render_block(line_ctx, curr, n_bytes, address) {
            if sink.emit(&line, address, Some(&curr[..n_bytes])) == Flow::Stop {
                stop = true;
                break;
            }
        }
    }
    *first = false;
    stop
}

/// `l_c_m * ((n + l_c_m - 1) / l_c_m)` (od.c:1431), the lcm from the specs.
fn lcm_pad(line_ctx: &LineCtx, n: usize) -> usize {
    let lcm = odfmt::lcm_of(line_ctx.specs);
    lcm * n.div_ceil(lcm)
}

/// `dump_strings` (od.c:1450): a string constant is a run of at least `string_min`
/// printable (C-locale) characters terminated by a NUL. Every character printed sits
/// between `buf[..i]`; the run's start address is `address - i - 1`.
fn dump_strings(
    concat: &mut Concat,
    sink: &mut Sink,
    string_min: u64,
    inv: &Invocation,
    address_form: &AddrForm,
) -> Result<(), RunError> {
    let string_min = std::cmp::min(string_min, usize::MAX as u64) as usize;
    let string_min = string_min.max(1);
    // The reference's up-front `MAX (100, string_min + 1)` allocation (see
    // `string_buf_held`): a `-S` no allocation can hold is `memory exhausted`, exit 1,
    // with no output — before any byte is read.
    if !string_buf_held(string_min) {
        sink.io.err_record(ErrRecord::new("od", "memory exhausted"));
        return Ok(());
    }
    let end_offset = inv.limit.map(|l| inv.skip + l);
    let mut address = inv.skip;
    let mut buf: Vec<u8> = Vec::new();
    'outer: loop {
        // `tryline:` (od.c:1466).
        let scanned = 'tryline: loop {
            if let Some(end) = end_offset
                && (end < string_min as u64 || end - string_min as u64 <= address)
            {
                break 'tryline false; // nothing more can start a string in the range
            }
            buf.clear();
            for _ in 0..string_min {
                match concat.read_byte(sink.io) {
                    None => break 'outer, // EOF: `return ok` (od.c:1475)
                    Some(c) => {
                        address += 1;
                        if !isprint(c) {
                            continue 'outer; // a non-printing: try the next character
                        }
                        buf.push(c);
                    }
                }
            }
            // A full run of printables; look for the NUL terminator.
            while end_offset.is_none_or(|end| address < end) {
                let c = match concat.read_byte(sink.io) {
                    None => break 'outer, // EOF: `return ok` (od.c:1493)
                    Some(c) => {
                        address += 1;
                        c
                    }
                };
                if c == 0 {
                    break; // terminated: print this string
                }
                if !isprint(c) {
                    continue 'outer; // give up on this string
                }
                buf.push(c);
            }
            // All printable and null-terminated (or the `-N` range ran out): print it,
            // with the escapes GNU puts in string constants (od.c:1512-1541). The start
            // wraps when `-N` cut the string mid-run: GNU's release build lets
            // `address - len - 1` underflow to `u64::MAX` and prints it (`-S1 -N3` on
            // `foo` prints offset `1777777777777777777777`, measured) — so we wrap too.
            let start = address.wrapping_sub(buf.len() as u64).wrapping_sub(1);
            let mut line = odfmt::format_address(*address_form, start, b' ');
            for &c in &buf {
                match c {
                    7 => line.extend_from_slice(b"\\a"),
                    8 => line.extend_from_slice(b"\\b"),
                    12 => line.extend_from_slice(b"\\f"),
                    10 => line.extend_from_slice(b"\\n"),
                    13 => line.extend_from_slice(b"\\r"),
                    9 => line.extend_from_slice(b"\\t"),
                    11 => line.extend_from_slice(b"\\v"),
                    c => line.push(c),
                }
            }
            // The string's raw bytes are what the line dumps: a row carries them.
            if sink.emit(&line, start, Some(&buf)) == Flow::Stop
                || sink.io.out().flush() == Flow::Stop
            {
                return Ok(());
            }
            continue 'tryline;
        };
        if !scanned {
            break;
        }
    }
    Ok(())
}

fn isprint(c: u8) -> bool {
    (0x20..=0x7e).contains(&c)
}

/// The concatenation of the input files, opened lazily as GNU opens them
/// (`open_next_file`, od.c:892): open errors are reported and the file skipped, read
/// errors are reported where they happen and end that file's contribution.
struct Concat {
    pending: std::vec::IntoIter<Result<Operand, OperandError>>,
    cur: Option<Operand>,
    buf: Vec<u8>,
    pos: usize,
    opened: bool,
    /// The total bytes `-N` lets the whole run read (`skip + limit`), or `None` when
    /// there is no limit (no `-N`, or strings mode, which GNU reads greedily).
    max_read: Option<u64>,
    /// Bytes read from the inputs so far (skipped and dumped alike).
    consumed: u64,
}

impl Concat {
    fn open(
        io: &mut StageIo,
        ctx: &mut RunCtx,
        files: &[OsString],
        max_read: Option<u64>,
    ) -> Concat {
        let pending = io.open_operands(ctx, files).collect::<Vec<_>>().into_iter();
        Concat {
            pending,
            cur: None,
            buf: Vec::new(),
            pos: 0,
            opened: false,
            max_read,
            consumed: 0,
        }
    }

    /// The current file's name as GNU would print it (`standard input` for stdin).
    fn cur_name(&self) -> &OsStr {
        match &self.cur {
            Some(op) if op.is_stdin() => OsStr::new("standard input"),
            Some(op) => &op.name,
            None => OsStr::new("standard input"),
        }
    }

    /// Advances to the next operand, reporting errors as GNU's `check_and_close` +
    /// `open_next_file` do. Returns false when the input is exhausted.
    fn advance(&mut self, io: &mut StageIo) -> bool {
        self.cur = None;
        self.buf = Vec::new();
        self.pos = 0;
        for r in self.pending.by_ref() {
            match r {
                Err(e) => {
                    io.soft_error(e.path(), e.io());
                }
                Ok(op) => {
                    self.cur = Some(op);
                    self.opened = true;
                    return true;
                }
            }
        }
        false
    }

    /// GNU's main opens the first input before anything else (od.c:1909); `warm`
    /// reproduces that step: the first operand that opens, or false when none can.
    fn warm(&mut self, io: &mut StageIo) -> bool {
        if self.cur.is_some() {
            return true;
        }
        self.advance(io)
    }

    /// The next chunk of the current file, advancing past clean EOFs and reporting read
    /// errors. `Err(false)` when the input is exhausted.
    fn next_chunk(&mut self, io: &mut StageIo) -> Result<(), bool> {
        if self.cur.is_none() && !self.advance(io) {
            return Err(false);
        }
        let input = match &mut self.cur {
            Some(op) => &mut op.input,
            None => return Err(false),
        };
        let (chunk, consumed) = read_chunk(input, self.max_read, self.consumed);
        self.consumed = consumed;
        match chunk {
            Some(Ok(chunk)) => {
                self.buf = chunk;
                self.pos = 0;
                Ok(())
            }
            // Clean EOF: close this file and move on.
            None => {
                self.advance(io);
                self.next_chunk(io)
            }
            Some(Err(e)) => {
                io.soft_error(Path::new(self.cur_name()), &e);
                // `check_and_close` reports it; the walk moves on (od.c:935).
                self.advance(io);
                self.next_chunk(io)
            }
        }
    }

    /// One byte, or None at the end of the whole input.
    fn read_byte(&mut self, io: &mut StageIo) -> Option<u8> {
        loop {
            if self.pos < self.buf.len() {
                let c = self.buf[self.pos];
                self.pos += 1;
                return Some(c);
            }
            match self.next_chunk(io) {
                Ok(()) => {}
                Err(_) => return None,
            }
        }
    }

    /// Fills `dst` with up to `want` bytes across file boundaries (od's `read_block`,
    /// od.c:1290); returns how many were read. `dst` grows only as bytes arrive —
    /// extended with zeros in step with each copy — so a width larger than the input
    /// never allocates a width-sized buffer. `None` when even that growth fails:
    /// GNU's `memory exhausted`.
    fn read(&mut self, io: &mut StageIo, dst: &mut Vec<u8>, want: usize) -> Option<usize> {
        let mut got = 0;
        while got < want {
            if self.pos < self.buf.len() {
                let n = std::cmp::min(want - got, self.buf.len() - self.pos);
                let end = got + n;
                if end > dst.len() {
                    dst.try_reserve_exact(end - dst.len()).ok()?;
                    dst.resize(end, 0);
                }
                dst[got..end].copy_from_slice(&self.buf[self.pos..self.pos + n]);
                self.pos += n;
                got = end;
                continue;
            }
            if self.next_chunk(io).is_err() {
                break;
            }
        }
        Some(got)
    }

    /// `-j`'s skip (od.c:1001): discard bytes across the whole input; false when the
    /// input is shorter than the skip.
    fn skip(&mut self, io: &mut StageIo, n: u64) -> bool {
        let mut left = n;
        let mut discard = vec![0u8; SKIP_CHUNK];
        while left > 0 {
            // GNU positions a seekable special file with lseek instead of reading it
            // (uutils' multifile_reader mirrors this): `/dev/null` can be skipped
            // past its empty end (measured: `od -j1 /dev/null` prints `0000001`,
            // exit 0). Reading would hit EOF first, so when the current input is a
            // char/block device and the remainder fits in an off_t, this file
            // satisfies the whole skip without reading — the position GNU's lseek
            // would leave. The one place this emulation can differ from GNU is a
            // block device's data after the skipped range (GNU reads from the seek
            // position; the stage's `Input` has no public forward seek, so the dump
            // starts at the device's beginning) — see NOTES.md.
            if self.cur.is_none() && !self.warm(io) {
                break; // nothing left anywhere
            }
            let seekable_special = match &mut self.cur {
                Some(op) => matches!(
                    op.input.meta().map(|m| m.kind),
                    Some(FileKind::Char) | Some(FileKind::Block)
                ),
                None => false,
            };
            if seekable_special && i64::try_from(left).is_ok() {
                self.consumed = self.consumed.saturating_add(left);
                return true;
            }
            let want = std::cmp::min(left, SKIP_CHUNK as u64) as usize;
            let got = self.read(io, &mut discard, want).unwrap_or(0);
            if got == 0 {
                break; // no more input anywhere
            }
            left -= got as u64;
        }
        left == 0
    }
}

/// One chunk from an input, or `None` at EOF (owned: [`Input::chunks`] is a lending
/// iterator that borrows itself, so the chunk outlives the call). With a `max_read`, the
/// chunk never asks the OS for more than the `-N` budget left, so a run that stops at `-N`
/// leaves the input position there, as GNU does (measured: `od -N27` on a 35-byte file
/// reads exactly 27; an unbounded `next_chunk` would pull the whole buffer). Returns the
/// chunk and the new `consumed` total.
fn read_chunk(
    input: &mut Input,
    max_read: Option<u64>,
    consumed: u64,
) -> (Option<std::io::Result<Vec<u8>>>, u64) {
    let mut it = input.chunks();
    let got = match max_read {
        None => it.next_chunk(),
        Some(max) => {
            let left = max.saturating_sub(consumed);
            if left == 0 {
                return (None, consumed);
            }
            it.next_chunk_max(std::cmp::min(left, READ_CHUNK) as usize)
        }
    };
    match got {
        Some(Ok(c)) => {
            let v = c.to_vec();
            let n = v.len() as u64;
            (Some(Ok(v)), consumed.saturating_add(n))
        }
        other => (other.map(|r| r.map(|c| c.to_vec())), consumed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::{Feed, run, run_rows};

    /// Review round 1, item 2: `-w9223372036854775807` with a 1-byte type wrapped in
    /// `pad_widths`' `(field_width + 1) * fpb` **before** the width probe ran (a panic,
    /// exit 70). The reference prints `od: memory exhausted`, exit 1: the probe must fire
    /// before anything is computed from the width, for every type.
    #[test]
    fn huge_width_reports_memory_exhausted_not_panic() {
        for t in ["-tx1", "-c", "-tx1z"] {
            let out = run::<crate::Od>(&[t, "-w9223372036854775807"], &[0x41]);
            assert_eq!(out.code, 1, "{t}: {:?}", out.stderr);
            assert!(out.stdout.is_empty(), "{t}");
            assert!(
                String::from_utf8_lossy(&out.stderr).contains("od: memory exhausted"),
                "{t}: {:?}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    /// Review round 1, item 3: `-S` with a value no allocation can hold. GNU allocates
    /// `MAX (100, string_min + 1)` bytes up front (`dump_strings`) and prints
    /// `od: memory exhausted`, exit 1 (measured on this host from `-S1099511627776`
    /// upwards). gvnix exited 0 with no output; probe the same reservation, dropped at
    /// once — memory must still follow the input, not the option.
    #[test]
    fn huge_strings_min_reports_memory_exhausted() {
        let out = run::<crate::Od>(
            &["-S1099511627776"],
            &std::iter::repeat_n(b'a', 64).collect::<Vec<u8>>(),
        );
        assert_eq!(out.code, 1, "{:?}", out.stderr);
        assert!(out.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("od: memory exhausted"),
            "{:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The rows a consumer reads (04 §9.1): one row per line od prints, `line` the
    /// rendered line — the same bytes the text path writes, minus the terminator.
    #[test]
    fn rows_carry_the_lines() {
        let out = run_rows::<crate::Od>(&["-t", "x1"], Feed::Bytes(&[0x61, 0x62]), &[], None);
        let rows: Vec<(String, Vec<Value>)> = out
            .rows
            .iter()
            .map(|(s, r)| {
                let id = s.field_id("line").expect("line field");
                let line = match &r[id as usize] {
                    v @ (Value::Str(_) | Value::Bytes(_)) => {
                        String::from_utf8_lossy(v.as_bytes().expect("text")).into_owned()
                    }
                    v => panic!("line is {v:?}"),
                };
                (line, r.clone())
            })
            .collect();
        let texts: Vec<&str> = rows.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(texts, ["0000000 61 62", "0000002"]);
        // No rows requested: the text schema's `line` only, `lineno` absent (§4.1).
        for (_, r) in &rows {
            assert!(r[0].as_bytes().is_some());
            assert!(
                matches!(r.get(1), Some(Value::Absent)),
                "lineno not present"
            );
        }
    }

    /// A consumer that closed early (`… | head -1`): the reader drops its end after the
    /// row it took, the run sees the closed output as `Flow::Stop` and ends there — one
    /// row, no panic, the rest of the input unread (the playbook's contract, G7.2).
    #[test]
    fn an_early_close_stops_the_run() {
        let out = run_rows::<crate::Od>(&["-c"], Feed::Bytes(&vec![b'x'; 1024]), &[], Some(1));
        assert_eq!(out.rows.len(), 1, "the run stopped at the closed output");
    }

    #[test]
    fn isprint_is_the_c_locale_range() {
        assert!(isprint(b' '));
        assert!(isprint(0x7e));
        assert!(!isprint(0x7f));
        assert!(!isprint(0x0a));
        assert!(!isprint(0x80));
    }

    #[test]
    fn lcm_pad_rounds_up() {
        let specs = crate::odfmt::decode_type_string("oS").unwrap();
        let ctx = LineCtx {
            specs: &specs,
            pads: &[0; 2],
            bytes_per_block: 16,
            address: AddrForm::None,
            swap: false,
        };
        assert_eq!(lcm_pad(&ctx, 0), 0);
        assert_eq!(lcm_pad(&ctx, 1), 2);
        assert_eq!(lcm_pad(&ctx, 2), 2);
        assert_eq!(lcm_pad(&ctx, 3), 4);
        assert_eq!(lcm_pad(&ctx, 16), 16);
    }
}
