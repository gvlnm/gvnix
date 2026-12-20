//! GNU's text for the rows of `coreutils.seq@1` (04 §9), and the same text written
//! straight to the port when the consumer would only have our formatter render it again
//! (04 §9.1).
//!
//! Two halves, and they are not the same work:
//!
//! - A row's `line` is already the text GNU prints for one value — after `-f` and after
//!   `-w`, without the separator and without the final newline — because `run` formats the
//!   value once when it emits the row (`run::RowsOut`, with the run's `HexCtx`). What a row
//!   cannot carry is what goes *between* the rows and *after* the last one: the separator
//!   before every value but the first, and the single newline that ends the stream.
//!   [`SeqText`] is those rules, and `row()`/`footer()` are the formatter half of them.
//! - The text fast path (04 §9.1) has no rows: it has the numbers. `TextOut` renders each
//!   one with the same `Render` `run` uses — through `write_value`/`write_field` below,
//!   which pad and format as they write, streaming a field's padding instead of building it
//!   — and then hands the bytes to the port. `run` uses it exactly where it would use the
//!   formatter.
//!
//! The core's default row rendering (fields tab-separated, one line per row) is not the text
//! of any `seq` argument vector, which is why an applet supplies its own; `run` and the
//! formatter ask the same `crate::args::Render` for a value's text, and `before_field`/
//! `write_footer` are the one implementation of the rules around it: generic over the
//! `Field`, they are called with the core's `TextWriter` by the formatter, and with
//! `OutWriter` (the stage's `Output`, buffered) or `Vec<u8>` by the fast path. `G4`/`G7` run
//! every case on both paths (`GVNIX_TEST_FORCE_ROWS=1`) and require identical bytes, which is
//! what pins the two forms of one format against each other.
//!
//! Nothing here materializes what a *number* asks for on the text path: padding is written
//! in runs, and so is a `-f` field's zero fill (`numfmt`). A line may be a billion
//! characters long; producing it costs the stream, never the memory (08 §"Don't let memory
//! scale with a numeric argument"). A row does build one, because a row *is* that text.

use crate::args::{Invocation, Render, TextMode};
use crate::num::Num;
use crate::numfmt::{HexCtx, write_run};
use crate::schema::SEQ;
use gvnix_applet_api::Output;
use gvnix_applet_api::prelude::*;
use std::io::{self, Write};

pub struct SeqText {
    mode: TextMode,
    render: Render,
    sep: Vec<u8>,
    written: bool,
    /// The `%a` state of this run, for the text fast path: a sequence of values keeps its
    /// limbs rather than re-folding them from decimal digits per value (numfmt::HexCtx).
    /// The row route keeps its own, in `run::RowsOut` — it is the one that formats there.
    hex: HexCtx,
}

impl SeqText {
    pub fn new(inv: &Invocation) -> SeqText {
        SeqText {
            mode: inv.text_mode(),
            render: inv.render(),
            sep: inv.separator.clone(),
            written: false,
            hex: HexCtx::new(),
        }
    }

    /// One value's text from the number: the separator that belongs *before* it (never
    /// before the first, and never as a line ending — `write_footer` is the only newline
    /// `seq` writes), then its `-f` (or operand-derived) field. The text fast path's route,
    /// which has the number and no row; the row route formats through the same `Render` in
    /// `run`, and its `row()` only adds the separator.
    ///
    /// Not in the hot loop: an invocation that gets here has a format to apply per value,
    /// and that costs more than the call.
    fn write_value<W: Write + Field>(&mut self, v: &Num, w: &mut W) -> io::Result<()> {
        debug_assert!(matches!(self.mode, TextMode::Format));
        self.before_field(w)?;
        // The value is one this run's generator produced. One `HexCtx` for the run is what
        // keeps a `%a` sequence from re-folding its value per row; the state decides from
        // the value itself whether it continues the run (`numfmt::HexCtx::load`).
        self.render.write_text_with(v, w, &mut self.hex)
    }

    /// The separator that belongs before a value, then the value's own digits — the whole of
    /// what an all-integer invocation writes. Only the modes an all-integer run can ask for:
    /// a `-f` field goes through `write_value`, which is not in this loop. One predictable
    /// branch, because this body runs once per value and `seq-1` runs it ten million times.
    ///
    /// Kept free of `io::Write`'s partial-write loop, because it is the body of
    /// `seq 10000000`'s loop: ten million times, and `seq-1` measures the difference at G10.
    #[inline(always)]
    fn write_field<W: Field>(&mut self, line: &[u8], w: &mut W) -> io::Result<()> {
        debug_assert!(!matches!(self.mode, TextMode::Format));
        self.before_field(w)?;
        if let TextMode::Pad(width) = self.mode {
            // `-w` on integers: the same digits, zero-filled to the width of the operands'
            // text. `width` is that width, so the padding costs the field, not a number.
            if line.len() < width {
                w.fill(b'0', width - line.len())?;
            }
        }
        w.put(line)
    }

    #[inline(always)]
    fn before_field<W: Field>(&mut self, w: &mut W) -> io::Result<()> {
        // The separator goes *between* values: never before the first, never as a line
        // ending — `write_footer` is the only newline `seq` writes.
        if self.written && !self.sep.is_empty() {
            w.put(&self.sep)?;
        }
        self.written = true;
        Ok(())
    }

    /// The line terminator, and nothing at all when no value was printed: `seq 5 1` writes
    /// an empty stream, exit 0 (spec card §7.3).
    pub fn write_footer<W: Write>(&mut self, w: &mut W) -> io::Result<()> {
        if self.written {
            w.write_all(b"\n")
        } else {
            Ok(())
        }
    }
}

impl TextFormatter for SeqText {
    /// A row's `line` is the text GNU prints for that value, which `run` formatted when it
    /// emitted the row (spec card §4). What is left for a formatter is exactly what a row
    /// cannot carry: the separator before every row but the first, and the newline that ends
    /// the stream (`footer`). Nothing here looks at the number again — formatting a second
    /// time would be the same work twice, and for `%a` a second run state to keep in step.
    ///
    /// A row that survived `--sql`'s `WHERE`/`ORDER BY`/`LIMIT` is rendered the same as one
    /// that did not: the separator rule counts the rows actually written (04 §2.2).
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let line: &[u8] = r.get(SEQ::LINE).as_bytes().unwrap_or(b"");
        self.before_field(w)?;
        w.put(line)
    }

    fn footer(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
        self.write_footer(w)
    }
}

/// Somewhere a field's bytes are appended to: the text route's buffer, or the core's text
/// writer. `io::Write::write_all` loops over partial writes and retries on interruption,
/// which is right for a file and is ~13 ms of the 70 `seq-1` measures when it is done twice
/// per value at ten million values. Neither can happen here: the buffer is ours, and the
/// core's writer takes the whole field or reports the port closed. `put`/`fill` say that
/// directly, and the two implementations are one line each.
pub trait Field {
    fn put(&mut self, b: &[u8]) -> io::Result<()>;
    fn fill(&mut self, byte: u8, n: usize) -> io::Result<()>;
}

impl Field for Vec<u8> {
    #[inline(always)]
    fn put(&mut self, b: &[u8]) -> io::Result<()> {
        // A separator is a byte or two; `extend_from_slice` is a reserve + a copy + a length
        // update, and this runs once per value (`seq-1`: ten million of them).
        match b {
            [a] => self.push(*a),
            _ => self.extend_from_slice(b),
        }
        Ok(())
    }

    #[inline(always)]
    fn fill(&mut self, byte: u8, n: usize) -> io::Result<()> {
        self.resize(self.len() + n, byte);
        Ok(())
    }
}

/// The core's text writer: a real sink, so the padding streams in runs as it does
/// everywhere else, and a closed port is an error.
impl Field for TextWriter<'_> {
    #[inline]
    fn put(&mut self, b: &[u8]) -> io::Result<()> {
        self.write_all(b)
    }

    #[inline]
    fn fill(&mut self, byte: u8, n: usize) -> io::Result<()> {
        write_run(self, byte, n)
    }
}

/// The text route's state (04 §9.1): the same `SeqText` that owns this stage's rules for
/// what goes between and after its values, plus the text not yet handed to the port. `run`
/// uses it exactly where it would use the formatter — one value at a time, then the end of
/// the stream.
pub struct TextOut<'a> {
    sink: SeqText,
    buf: Vec<u8>,
    out: &'a mut Output,
}

impl<'a> TextOut<'a> {
    pub fn new(inv: &Invocation, out: &'a mut Output) -> TextOut<'a> {
        // Room for a buffer plus the longest field the modes that append straight to it can
        // produce, so appending never reallocates and never grows past a bound: for those
        // modes a field is a value's digits, zero-filled to the width of the operands' text
        // (`args::Invocation::padding`), which is bounded by the operands, not by a numeric
        // argument. A `-f` field is not bounded that way, and that mode writes through
        // `OutWriter` instead.
        let sink = SeqText::new(inv);
        let field = match sink.mode {
            TextMode::Format => 0,
            TextMode::Verbatim => sink.sep.len() + 64,
            TextMode::Pad(width) => sink.sep.len() + width,
        };
        TextOut {
            buf: Vec::with_capacity(CHUNK + field),
            sink,
            out,
        }
    }

    /// One value's text, from the number: the `-f` (or operand-derived) mode. Buffered
    /// nothing at a time: a `-f` field's width is a numeric argument and may be a billion
    /// characters, so the field is written through `OutWriter`, which hands the buffer over
    /// as it fills and never builds a run of padding in memory.
    #[inline(always)]
    pub fn value(&mut self, v: &Num) -> Flow {
        // `w` borrows `out` and `buf`, so it lives only as long as the field: the tuple is
        // the block's value and `w` is gone before the port is looked at.
        let (r, stopped) = {
            let mut w = OutWriter::new(self.out, &mut self.buf);
            let r = self.sink.write_value(v, &mut w);
            (r, w.stopped)
        };
        if r.is_err() || stopped || self.out.is_closed() {
            Flow::Stop
        } else {
            Flow::Continue
        }
    }

    /// One value's text, from its digits: the integer fast path's modes, whose text is
    /// bounded by the value itself (its digits, plus `-w`'s zeros). The buffer is emptied
    /// *before* appending and the field is appended straight to it — `TextOut::new` reserved
    /// room for a whole field past a full buffer, so the only test here is whether the
    /// buffer is full. `write_field` is the same function the formatter would call for these
    /// modes; `Vec<u8>` is its cheapest `Field`.
    #[inline(always)]
    pub fn digits(&mut self, line: &[u8]) -> Flow {
        let _ = self.sink.write_field(line, &mut self.buf);
        if self.buf.len() >= CHUNK {
            self.pump()
        } else {
            Flow::Continue
        }
    }

    /// Hands the buffer over, if it is full, and reports whether the port is open.
    #[inline]
    fn pump(&mut self) -> Flow {
        if self.buf.is_empty() {
            return if self.out.is_closed() {
                Flow::Stop
            } else {
                Flow::Continue
            };
        }
        let f = self.out.bytes(&self.buf);
        self.buf.clear();
        f
    }

    /// The terminator and whatever is still buffered.
    pub fn finish(&mut self) -> Flow {
        let _ = self.sink.write_footer(&mut self.buf);
        self.pump()
    }
}

/// The stage's `Output` as a `Write`, for the text fast path (04 §9.1): the bytes this
/// module's `write_value`/`write_footer` produce go to the port as they would through the
/// formatter, and nothing else.
///
/// Values accumulate and reach the core a buffer at a time. One `bytes()` call per number
/// is what cost this loop 1.9× GNU's at G10 (`seq-1`, ten million rows); a buffer of
/// 32 KiB is neither a memory concern (`seq-bounded-mem`: the buffer, not the sequence)
/// nor an early-close concern (`seq-early-close`: the text after the last value the
/// downstream wanted is dropped either way). The zero runs a huge field is padded with
/// stream through here as they do through the formatter, so a buffer stays a buffer.
pub struct OutWriter<'a> {
    out: &'a mut Output,
    buf: &'a mut Vec<u8>,
    stopped: bool,
}

/// How much text to hand the core at a time.
const CHUNK: usize = 32 * 1024;

impl<'a> OutWriter<'a> {
    fn new(out: &'a mut Output, buf: &'a mut Vec<u8>) -> OutWriter<'a> {
        if buf.capacity() < CHUNK {
            buf.reserve(CHUNK);
        }
        OutWriter {
            out,
            buf,
            stopped: false,
        }
    }

    fn pump(&mut self) {
        if self.buf.is_empty() || self.stopped {
            return;
        }
        if self.out.bytes(self.buf) == Flow::Stop {
            self.stopped = true;
        }
        self.buf.clear();
    }
}

impl Field for OutWriter<'_> {
    #[inline]
    fn put(&mut self, b: &[u8]) -> io::Result<()> {
        self.write(b).map(|_| ())
    }

    #[inline]
    fn fill(&mut self, byte: u8, n: usize) -> io::Result<()> {
        write_run(self, byte, n)
    }
}

impl Write for OutWriter<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.stopped {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        self.buf.extend_from_slice(b);
        if self.buf.len() >= CHUNK {
            self.pump();
        }
        Ok(b.len())
    }

    fn write_all(&mut self, b: &[u8]) -> io::Result<()> {
        self.write(b).map(|_| ())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.pump();
        Ok(())
    }
}
