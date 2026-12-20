//! printf-style number formatting: the `-f` format string, and the default format
//! `seq` derives from the operands (spec card §2, §7.2).
//!
//! Fresh code. The equivalent upstream machinery is `uucore`'s `features/format`
//! (`spec.rs`, `num_format.rs`, ~4000 lines), which is generic over `bigdecimal` types
//! and `uucore`'s quoting/translation plumbing and cannot be copied without those crates
//! (04 §1). What follows implements the same rules — the same variants, the same rounding
//! (round-half-even on the exact value, which is what glibc's `printf` does for the exact
//! binary value it holds), the same padding and the same error wording — over
//! [`crate::dec`]'s exact decimals. Every rule here is pinned against the pinned GNU 9.4
//! by `tests/gnu-diff.yaml`. See `UPSTREAM.md`.

use crate::dec::Dec;
use crate::num::Num;
use std::cmp::Ordering;
use std::io;

/// Which conversion: `f`, `e`, `g`, `a`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Decimal,
    Scientific,
    Shortest,
    Hexadecimal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    None,
    Plus,
    Space,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    RightSpace,
    RightZero,
}

/// One float conversion specification: the flags, field width, precision and letter of a
/// single `%…[eEfFgGaA]`, or the default format `seq` builds for itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloatFmt {
    pub variant: Variant,
    /// `E`/`G`/`A` rather than `e`/`g`/`a`.
    pub upper: bool,
    /// The `#` flag: keep the decimal point and the trailing zeros.
    pub force_decimal: bool,
    pub width: usize,
    pub sign: Sign,
    pub align: Align,
    /// `None` is the conversion's own default (6 for `f`/`e`/`g`, 15 hex digits for `a`).
    pub precision: Option<usize>,
}

/// What a bad `-f` costs the user: GNU's message, without the `<prog>: ` prefix. A width
/// or precision beyond what `printf` allows is *not* one of these — that specification is
/// valid and the write fails, which is `FloatFmt::too_large`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FmtError {
    /// `format ‘…’ has no % directive` and friends.
    BadFormat(String),
}

/// What a failed allocation costs: nothing a Rust process may answer. A `Vec` that cannot
/// grow aborts (a core dump, status 134); `run::RowsOut` turns this into the reference's
/// own report and status. Only the row route can meet it — the text route streams every run
/// of padding and never holds a field (`FloatFmt::write_with`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exhausted;

/// Extend `out` with `extra`, asking the allocator for exactly what is missing. A failed
/// reservation is [`Exhausted`], which is an answer; growing without asking is an abort.
///
/// `Vec::try_reserve_exact(n)` takes the **additional** capacity beyond `out.len()`, not a
/// total size: `out.try_reserve_exact(out.len() + extra.len())` asks for the buffer a second
/// time, and a row that this process could hold is answered "memory exhausted". That was the
/// 0.1.2 bug (`seq -f '%.600000000fX'` needed 1.2 GiB for a 600 MB field, while the prefix
/// form of the same request, `X%.600000000f`, built two buffers of 600 MB and succeeded).
fn try_extend(out: &mut Vec<u8>, extra: &[u8]) -> Result<(), Exhausted> {
    if out.try_reserve_exact(extra.len()).is_err() {
        return Err(Exhausted);
    }
    out.extend_from_slice(extra);
    Ok(())
}

/// The parsed `-f`: the literal text around the one conversion, and the conversion.
#[derive(Clone, Debug)]
pub struct ParsedFormat {
    pub prefix: Vec<u8>,
    pub fmt: FloatFmt,
    pub suffix: Vec<u8>,
}

impl ParsedFormat {
    /// One value in this format: `-f 'x%gy'` gives `x1y`. The prefix and suffix are part
    /// of every value, so a format that ends in `\n` puts a newline inside the row's text
    /// and the separator still goes between the rows (pinned against GNU by
    /// `cargo xtask gnu-run seq -- -f '%g\n' 1 3`).
    ///
    /// Test-only: it treats a field this process cannot hold as a panic, which is a fine
    /// thing for a test to assert never happens and a bad thing for a run to do.
    #[cfg(test)]
    pub fn render(&self, v: &Num) -> Vec<u8> {
        let mut hex = HexCtx::new();
        self.try_render_with(v, &mut hex)
            .expect("a field this process can hold")
    }

    /// One value, with the run's hexadecimal state ([`FloatFmt::try_render_with`]). This is
    /// what a row's `line` carries, and it is fallible for the same reason: `-f
    /// '%.2147483646f'` asks for 2 GiB of digits in one buffer, and Rust's answer to a
    /// failed allocation is an abort.
    pub fn try_render_with(&self, v: &Num, hex: &mut HexCtx) -> Result<Vec<u8>, Exhausted> {
        // The row's own buffer is extended, not copied: `-f '%.758580200f'` is a row of
        // 758 MB and joining would double it. Only a prefix has to go in front of the
        // number, which needs a second buffer — reserved, so that needing it is an answer
        // and not an abort.
        let mut out = self.fmt.try_render_with(v, hex)?;
        if !self.suffix.is_empty() {
            try_extend(&mut out, &self.suffix)?;
        }
        if self.prefix.is_empty() {
            return Ok(out);
        }
        let mut s = Vec::new();
        if s.try_reserve_exact(self.prefix.len() + out.len()).is_err() {
            return Err(Exhausted);
        }
        s.extend_from_slice(&self.prefix);
        s.extend_from_slice(&out);
        Ok(s)
    }

    /// One value, streamed to a writer: the prefix, the number with every run of padding
    /// written rather than built, and the suffix. This is the form the text fast path (04
    /// §9.1) goes through — a `-f` precision or a `-w` width is a numeric argument, and the
    /// text it asks for may be longer than the machine (08 §"Don't let memory scale with a
    /// numeric argument"); `render_with` is the in-memory form a row takes instead, because a
    /// row's `line` is that text.
    pub fn write(&self, v: &Num, w: &mut impl io::Write) -> io::Result<()> {
        let mut hex = HexCtx::new();
        self.write_with(v, w, &mut hex)
    }

    /// One value, streamed, with the run's hexadecimal state.
    pub fn write_with(&self, v: &Num, w: &mut impl io::Write, hex: &mut HexCtx) -> io::Result<()> {
        w.write_all(&self.prefix)?;
        self.fmt.write_with(v, w, hex)?;
        w.write_all(&self.suffix)
    }
}

/// GNU's limit: `printf` handles a width or precision up to `INT_MAX`, and reports
/// `EOVERFLOW` ("Value too large for defined data type") above it.
pub const MAX_PRINTF_FIELD: usize = i32::MAX as usize;

impl FloatFmt {
    /// `seq`'s own format for a run with no `-f`: `%.PRECf` (upstream's
    /// `num_format::Float { variant: Decimal, precision, width, RightZero }`), or the
    /// `%g`-like shortest form when the operands give no precision at all — which is
    /// `seq`'s documented behaviour for hexadecimal floats and what GNU does with them
    /// (see the ported `test_precision_corner_cases`).
    pub fn seq_default(precision: Option<usize>, width: usize) -> FloatFmt {
        match precision {
            Some(p) => FloatFmt {
                variant: Variant::Decimal,
                upper: false,
                force_decimal: false,
                width,
                sign: Sign::None,
                align: if width > 0 {
                    Align::RightZero
                } else {
                    Align::Left
                },
                precision: Some(p),
            },
            None => FloatFmt {
                variant: Variant::Shortest,
                upper: false,
                force_decimal: false,
                width: 0,
                sign: Sign::None,
                align: Align::Left,
                precision: None,
            },
        }
    }

    /// Whether `printf` would refuse this specification: glibc handles a width or a
    /// precision up to `INT_MAX` and fails the *write* with `EOVERFLOW` above it, which
    /// GNU `seq` reports as `write error: Value too large for defined data type`. The
    /// specification itself is valid — `seq -f '%.2147483648f' x` reports the bad operand
    /// first — so this is asked at print time, not while parsing.
    pub fn too_large(&self) -> bool {
        self.width > MAX_PRINTF_FIELD || self.precision.is_some_and(|p| p > MAX_PRINTF_FIELD)
    }

    /// The whole field: padding, sign, digits. Test-only, for the reason
    /// [`ParsedFormat::render`] gives.
    #[cfg(test)]
    pub fn render(&self, v: &Num) -> Vec<u8> {
        let mut hex = HexCtx::new();
        self.try_render_with(v, &mut hex)
            .expect("a field this process can hold")
    }

    /// The same, with the run's hexadecimal state: a sequence of values through one
    /// `FloatFmt` shares one [`HexCtx`], which is what keeps a `%a` row from re-folding
    /// the decimal digits of the number.
    ///
    /// Fallible because the field is one buffer of `width` or `precision` bytes, and both
    /// are arguments: a request at [`MAX_PRINTF_FIELD`] is inside what `printf` accepts and
    /// outside what a small process can hold. Aborting on one (Rust's answer: a core dump)
    /// is not an answer a coreutils replacement may give.
    pub fn try_render_with(&self, v: &Num, hex: &mut HexCtx) -> Result<Vec<u8>, Exhausted> {
        let body = self.body(v, hex).try_into_vec()?;
        let sign = self.sign_of(v);
        let align = self.align_of(v);
        let pad = self.width.saturating_sub(sign.len() + body.len());
        if pad == 0 && sign.is_empty() {
            // the field is the number: no second buffer. A `-f '%.758580200f'` row is
            // 758 MB of digits, and copying it to add nothing is another 758 MB.
            return Ok(body);
        }
        let mut out = Vec::new();
        if out
            .try_reserve_exact(sign.len() + body.len() + pad)
            .is_err()
        {
            return Err(Exhausted);
        }
        match align {
            Align::Left => {
                out.extend_from_slice(sign);
                out.extend_from_slice(&body);
                out.extend(std::iter::repeat_n(b' ', pad));
            }
            Align::RightSpace => {
                out.extend(std::iter::repeat_n(b' ', pad));
                out.extend_from_slice(sign);
                out.extend_from_slice(&body);
            }
            Align::RightZero => {
                out.extend_from_slice(sign);
                // a `0x…` stays against the sign; the zeros go after the prefix
                let (pfx, rest) = split_hex_prefix(&body);
                out.extend_from_slice(pfx);
                out.extend(std::iter::repeat_n(b'0', pad));
                out.extend_from_slice(rest);
            }
        }
        Ok(out)
    }

    /// The whole field, with a fresh hexadecimal state. Test-only (see [`render`]).
    #[cfg(test)]
    pub fn render_with(&self, v: &Num, hex: &mut HexCtx) -> Vec<u8> {
        self.try_render_with(v, hex)
            .expect("a field this process can hold")
    }

    /// The sign characters of a value: its own minus, or the `+`/` ` the `+`/` s` flags
    /// ask for.
    fn sign_of(&self, v: &Num) -> &[u8] {
        if v.is_negative() {
            b"-"
        } else {
            match self.sign {
                Sign::None => b"",
                Sign::Plus => b"+",
                Sign::Space => b" ",
            }
        }
    }

    /// Which way the field is padded. `-w` pads with zeros, but only numbers: `inf`/`nan`
    /// are padded with spaces, as GNU's width-aware `%Lf` does (ported
    /// `test_infinite_sequence`).
    fn align_of(&self, v: &Num) -> Align {
        if self.align == Align::RightZero && !matches!(v, Num::Dec(_)) {
            Align::RightSpace
        } else {
            self.align
        }
    }

    /// The same field, streamed: the digits in one piece (they are bounded by the value),
    /// and every run of padding — the fill a precision asks for, the zeros a width asks
    /// for — written without ever being in memory. This is what keeps the text route of
    /// `--format=%01000000000g` or `%.2147483646f` a stream rather than an allocation.
    pub fn write(&self, v: &Num, w: &mut impl io::Write) -> io::Result<()> {
        let mut hex = HexCtx::new();
        self.write_with(v, w, &mut hex)
    }

    /// The same, with the run's hexadecimal state ([`FloatFmt::render_with`]).
    pub fn write_with(&self, v: &Num, w: &mut impl io::Write, hex: &mut HexCtx) -> io::Result<()> {
        let body = self.body(v, hex);
        let len = body.head.len() + body.zeros + body.tail.len();
        let sign = self.sign_of(v);
        let pad = self.width.saturating_sub(sign.len() + len);
        match self.align_of(v) {
            Align::Left => {
                if !sign.is_empty() {
                    w.write_all(sign)?;
                }
                self.write_body(&body, w)?;
                write_run(w, b' ', pad)
            }
            Align::RightSpace => {
                write_run(w, b' ', pad)?;
                if !sign.is_empty() {
                    w.write_all(sign)?;
                }
                self.write_body(&body, w)
            }
            Align::RightZero => {
                if !sign.is_empty() {
                    w.write_all(sign)?;
                }
                // a `0x…` stays against the sign; the width's zeros go after the prefix,
                // and the value's own fill stays inside the mantissa
                let (pfx, rest) = split_hex_prefix(&body.head);
                w.write_all(pfx)?;
                write_run(w, b'0', pad)?;
                w.write_all(rest)?;
                write_run(w, b'0', body.zeros)?;
                w.write_all(&body.tail)
            }
        }
    }

    fn write_body(&self, body: &Body, w: &mut impl io::Write) -> io::Result<()> {
        w.write_all(&body.head)?;
        write_run(w, b'0', body.zeros)?;
        if body.tail.is_empty() {
            Ok(())
        } else {
            w.write_all(&body.tail)
        }
    }

    /// The number itself: no sign, no padding.
    fn body(&self, v: &Num, hex: &mut HexCtx) -> Body {
        match v {
            Num::Infinity { .. } | Num::Nan => match (v, self.upper) {
                (Num::Nan, false) => Body::new(b"nan".to_vec()),
                (Num::Nan, true) => Body::new(b"NAN".to_vec()),
                (_, false) => Body::new(b"inf".to_vec()),
                (_, true) => Body::new(b"INF".to_vec()),
            },
            Num::Dec(d) => match self.variant {
                Variant::Decimal => fixed(d, self.precision.unwrap_or(6), self.force_decimal),
                Variant::Scientific => scientific(
                    d,
                    self.precision.unwrap_or(6),
                    self.force_decimal,
                    self.upper,
                ),
                Variant::Shortest => shortest(
                    d,
                    self.precision.unwrap_or(6).max(1),
                    self.force_decimal,
                    self.upper,
                ),
                Variant::Hexadecimal => {
                    hexadecimal(d, self.precision, self.force_decimal, self.upper, hex)
                }
            },
        }
    }
}

/// The digit of `|d|` at place value 10^k (negative `k` is after the decimal point).
/// Places the value has no digits for read as zero.
fn digit_at(d: &Dec, k: i64) -> u8 {
    let pt = d.digits().len() as i64 - d.scale() as i64;
    match pt - 1 - k {
        i if i < 0 || i >= d.digits().len() as i64 => 0,
        i => d.digits()[i as usize],
    }
}

/// Add one to a digit string (most significant first). `false` if it carried past the
/// front (the string was all nines).
fn incr_digits(d: &mut Vec<u8>) -> bool {
    for x in d.iter_mut().rev() {
        if *x == 9 {
            *x = 0;
        } else {
            *x += 1;
            return true;
        }
    }
    d.insert(0, 1);
    false
}

/// Whether to round up, given the first dropped digit, whether anything after it was
/// non-zero, and the last digit kept. Round-half-even, which is what glibc does.
fn rounds_up(guard: u8, sticky: bool, last_kept: u8) -> bool {
    guard > 5 || (guard == 5 && (sticky || last_kept % 2 == 1))
}

/// The same decision for a *binary* rounding, where the first dropped digit is a single
/// bit: `rounds_up` reads its guard as a decimal digit, so `half && …` is the whole of
/// the rule here. `%a` rounds through this.
fn rounds_up_bit(half: u8, sticky: bool, last_kept: u8) -> bool {
    half == 1 && (sticky || last_kept % 2 == 1)
}

/// `n` copies of `fill`, written in runs: a field's width and a precision's padding are
/// numeric arguments, and the text that pads to one may not cost one. The port's writer and
/// the text writer are both `Write`, which is where the two paths share this.
// `inline(never)`: it is the padding path, and inlining its loop into the per-value writer
// is what keeps that writer from inlining at all (`seq-1`, ten million values).
#[inline(never)]
pub(crate) fn write_run(w: &mut impl io::Write, fill: u8, mut n: usize) -> io::Result<()> {
    const RUN: usize = 8 * 1024;
    // static, not a local: a row that pads nothing must not pay for the buffer, and a
    // row that does must not build it again per call (`seq 0 0.1 100000` is one call per
    // value, and 16 KiB of stack initialization per value is the whole cost of that loop)
    static ZEROS: [u8; RUN] = [b'0'; RUN];
    static SPACES: [u8; RUN] = [b' '; RUN];
    if n == 0 {
        return Ok(());
    }
    let pad: &[u8] = if fill == b'0' { &ZEROS } else { &SPACES };
    while n > RUN {
        w.write_all(pad)?;
        n -= RUN;
    }
    w.write_all(&pad[..n])
}

/// The `0x`/`0X` a hexadecimal body starts with, and the rest: a width's zeros go between
/// them, which is where glibc puts them.
fn split_hex_prefix(body: &[u8]) -> (&[u8], &[u8]) {
    if body.starts_with(b"0x") || body.starts_with(b"0X") {
        (&body[..2], &body[2..])
    } else {
        (&b""[..], body)
    }
}

/// A number's text in the only shape that keeps it bounded: the digits the value itself
/// has, how many zeros the *format* asks for after them, and whatever comes after those
/// (an `e±NN` or `p±N` exponent). A precision is a numeric argument, so the middle part
/// can be a billion characters; it stays a count here and becomes a run of bytes at the
/// writer (08 §"Don't let memory scale with a numeric argument").
#[derive(Debug)]
struct Body {
    head: Vec<u8>,
    zeros: usize,
    tail: Vec<u8>,
}

impl Body {
    fn new(head: Vec<u8>) -> Body {
        Body {
            head,
            zeros: 0,
            tail: Vec::new(),
        }
    }

    /// The whole thing in memory: what a test compares against, and what a row costs
    /// (`run::Fmt::row` — the row's `line` *is* this text). `write` above is the form that
    /// does not need it. The reservation is what makes a row of `-f '%.2147483646f'` a
    /// reportable failure instead of an abort: the padding is a *count* here, so the growth
    /// is known before it is asked for.
    fn try_into_vec(mut self) -> Result<Vec<u8>, Exhausted> {
        let extra = self.zeros.saturating_add(self.tail.len());
        if self.head.try_reserve_exact(extra).is_err() {
            return Err(Exhausted);
        }
        self.head.resize(self.head.len() + self.zeros, b'0');
        self.head.extend_from_slice(&self.tail);
        Ok(self.head)
    }
}

/// `%.Pf`: the value with exactly `P` digits after the decimal point.
fn fixed(d: &Dec, p: usize, force_decimal: bool) -> Body {
    let ilen = d.integral_len().max(1) as usize;
    // Past `d.scale()` decimal places the value has no digits, and a precision in the
    // hundreds of millions is mostly that. Nothing is rounded in that case — every
    // dropped digit is a zero — so the places the value itself has are computed and the
    // rest is filled, which is what glibc's `printf` does too.
    let pad = p.saturating_sub(d.scale());
    let frac = p - pad;
    let mut out: Vec<u8> = (0..ilen + frac)
        .map(|i| digit_at(d, ilen as i64 - 1 - i as i64))
        .collect();
    if pad == 0 {
        let guard = digit_at(d, -(p as i64) - 1);
        // `Dec` is normalized, so its last digit is non-zero: something is dropped past
        // place -(P+1) exactly when the scale reaches P+2.
        let sticky = d.scale() >= p + 2;
        if rounds_up(guard, sticky, out.last().copied().unwrap_or(0)) {
            // a carry past the front grows the integer part by one digit, as `printf` does
            incr_digits(&mut out);
        }
    }
    let ilen = out.len() - frac;
    let first = out[..ilen].iter().position(|x| *x != 0).unwrap_or(ilen - 1);
    let mut s = Vec::with_capacity(out.len() + 1);
    s.extend(out[first..ilen].iter().map(|x| b'0' + x));
    if p > 0 || force_decimal {
        s.push(b'.');
        s.extend(out[ilen..].iter().map(|x| b'0' + x));
    }
    // the places past the value's own digits are the fill, and `p` of them can number in
    // the hundreds of millions: a count here, a run at the writer
    Body {
        head: s,
        zeros: pad,
        tail: Vec::new(),
    }
}

/// The significant digits of `|d|` rounded to `n`, and the base-10 exponent of the
/// first one: the value is `d₀.d₁… × 10^exp`. Empty digits mean zero. `n` is never
/// larger than the number of digits the value itself has, so no padding is added here —
/// see [`scientific`] and [`shortest`] for who prints padding and who drops it.
fn round_sig(d: &Dec, n: usize) -> (Vec<u8>, i64) {
    let (mut digits, mut exp) = d.sig_digits_exp();
    if digits.is_empty() {
        return (Vec::new(), 0);
    }
    if digits.len() > n {
        let guard = digits[n];
        let sticky = digits.len() > n + 1;
        digits.truncate(n);
        if rounds_up(guard, sticky, digits[n - 1]) && !incr_digits(&mut digits) {
            // 999… rounded up to 100…: the same value with one more digit is one
            // more decimal exponent
            digits.truncate(n);
            exp += 1;
        }
    }
    (digits, exp)
}

/// The exponent of `%e`/`%g`: a sign and at least two digits.
fn push_exponent(s: &mut Vec<u8>, exp: i64, min_digits: usize) {
    s.push(if exp < 0 { b'-' } else { b'+' });
    let t = exp.abs().to_string();
    s.extend(std::iter::repeat_n(
        b'0',
        min_digits.saturating_sub(t.len()),
    ));
    s.extend(t.into_bytes());
}

/// `%.Pe`: one digit, `P` of fraction, then `e±NN`.
fn scientific(d: &Dec, p: usize, force_decimal: bool, upper: bool) -> Body {
    let ec = if upper { b'E' } else { b'e' };
    // `%e` does print the padding, but past the value's own digits it is zeros: ask for
    // what there is and count the rest, which the writer fills.
    let (digits, exp) = round_sig(d, (p + 1).min(d.digits().len()));
    let mut s = Vec::new();
    let mut tail = Vec::new();
    if digits.is_empty() {
        // `%e` of zero: glibc prints the point and `P` zeros, and a zero exponent.
        s.push(b'0');
        if p > 0 || force_decimal {
            s.push(b'.');
        }
        tail.push(ec);
        push_exponent(&mut tail, 0, 2);
        return Body {
            head: s,
            zeros: if p > 0 { p } else { 0 },
            tail,
        };
    }
    s.push(b'0' + digits[0]);
    if p > 0 || force_decimal {
        s.push(b'.');
        s.extend(digits[1..].iter().map(|x| b'0' + x));
    }
    tail.push(ec);
    push_exponent(&mut tail, exp, 2);
    Body {
        head: s,
        zeros: if p > 0 || force_decimal {
            (p + 1).saturating_sub(digits.len())
        } else {
            0
        },
        tail,
    }
}

/// `%g`: `P` significant digits, whichever spelling is shorter, with trailing zeros
/// (and the point) dropped unless `#` was given.
fn shortest(d: &Dec, p: usize, force_decimal: bool, upper: bool) -> Body {
    // Without `#` the trailing zeros are dropped, so digits past the value's own are
    // never printed — ask for those and no more. glibc's `%g` does the same, which is
    // why `%.200000000g` of 1 is not a two-hundred-million-digit job. The *spelling*
    // still follows the requested precision, so `p` itself is untouched below. With `#`
    // they are printed, and they are the fill: counted, and filled at the writer.
    let n = if force_decimal {
        p
    } else {
        p.min(d.digits().len())
    };
    let (digits, exp) = round_sig(d, n.max(1));
    let mut zeros = 0usize;
    if digits.is_empty() {
        let mut s = vec![b'0'];
        if force_decimal {
            s.push(b'.');
            zeros = p - 1;
        }
        return Body {
            head: s,
            zeros,
            tail: Vec::new(),
        };
    }
    let mut s: Vec<u8> = Vec::new();
    let mut tail: Vec<u8> = Vec::new();
    if exp < -4 || exp >= p as i64 {
        s.push(b'0' + digits[0]);
        // `#` always shows the point, and exactly P significant digits (`round_sig`
        // padded to P only when `#` asked for them): `-f '%#.2g' 1` is `1.0`. Without
        // `#`, the point and the zeros go away again.
        if digits.len() > 1 || force_decimal {
            s.push(b'.');
            s.extend(digits[1..].iter().map(|x| b'0' + x));
            if force_decimal {
                zeros = p.saturating_sub(digits.len());
            }
        }
        if !force_decimal {
            strip_zeros_and_dot(&mut s);
        }
        tail.push(if upper { b'E' } else { b'e' });
        push_exponent(&mut tail, exp, 2);
    } else if exp < 0 {
        s.extend(b"0.");
        // the zeros between the point and the first digit: the value's own places, and
        // there are at most as many as its exponent has digits
        s.extend(std::iter::repeat_n(b'0', (-exp - 1) as usize));
        s.extend(digits.iter().map(|x| b'0' + x));
        if force_decimal {
            zeros = p.saturating_sub(digits.len());
        }
        if !force_decimal {
            strip_zeros_and_dot(&mut s);
        }
    } else {
        // `exp + 1` digits before the decimal point, the rest after it. With `#` the
        // field is exactly P significant digits, which can mean zeros on either side of
        // the point; without it the value's own digits are all anyone sees. The zeros
        // the *value* needs (its own integer places) are spelled out — their count comes
        // from its exponent, and an exponent is bounded by the operand — the ones `#`
        // adds past its last significant digit are the fill, and are counted.
        let mut d2 = digits;
        let ip = exp as usize + 1;
        let want = if force_decimal { p } else { d2.len() };
        d2.resize(ip.max(d2.len()), 0);
        zeros = want.saturating_sub(d2.len());
        s.extend(d2[..ip].iter().map(|x| b'0' + x));
        if d2.len() > ip {
            s.push(b'.');
            s.extend(d2[ip..].iter().map(|x| b'0' + x));
        } else if force_decimal {
            s.push(b'.');
        }
        if !force_decimal {
            strip_zeros_and_dot(&mut s);
        }
    }
    Body {
        head: s,
        zeros,
        tail,
    }
}

/// Drop trailing zeros, and a decimal point left alone — but only digits *after* the
/// point: `%.6g` of 100000 is `100000`, not `1` (C99 7.19.6.1: "trailing zeros are
/// removed from the result of the conversion", meaning the fractional part).
fn strip_zeros_and_dot(s: &mut Vec<u8>) {
    let dot = match s.iter().rposition(|c| *c == b'.') {
        Some(i) => i,
        None => return,
    };
    let mut end = s.len();
    while end > dot + 1 && s[end - 1] == b'0' {
        end -= 1;
    }
    s.truncate(end);
    if s.last() == Some(&b'.') {
        s.pop();
    }
}

/// The hexadecimal digits of an integer, most significant first, no leading zeros: the
/// fold and the nibble read, which is what the bit-level oracle in the tests compares
/// against. Production paths go through [`HexCtx`] (the fold once per run, not per row).
#[cfg(test)]
fn hex_nibbles(int_digits: &[u8]) -> Vec<u8> {
    nibbles_of_limbs(&limbs_of(int_digits))
}

/// The nibbles of a limb array, most significant first, no leading zeros.
fn nibbles_of_limbs(limbs: &[u64]) -> Vec<u8> {
    let top = match limbs.iter().rposition(|l| *l != 0) {
        Some(i) => i,
        None => return Vec::new(), // a zero integer part, which `hexadecimal` spells itself
    };
    let mut out: Vec<u8> = Vec::with_capacity((top + 1) * 16);
    for limb in limbs[..=top].iter().rev() {
        for shift in (0..16).rev() {
            let nib = ((limb >> (4 * shift)) & 0xF) as u8;
            if out.is_empty() && nib == 0 {
                continue; // no leading zeros
            }
            out.push(nib);
        }
    }
    out
}

/// The decimal digits (values, most significant first) as little-endian base-`2^64`
/// limbs — the fold [`HexCtx`]'s seed does, and the bit-level oracle in the tests shares.
///
/// The alternative, dividing the decimal digits by 16 once per nibble, gives the same
/// answer but costs a pass over every decimal digit for every nibble: quadratic in the
/// length of the number, and `1e1666` needs 5545 nibbles. That is what made an
/// astronomical `%a` slow enough for G9 to call it a hang: the fuzzer asked for
/// `seq -f '%A' 1 .3162e1666 66667732e1666`, and the output cap lets a few hundred of
/// those rows through before the sequence is cut short. Twenty-one seconds against
/// libFuzzer's five-second budget became 0.2 s.
///
/// The fold itself is quadratic in the number of digits — nineteen at a time against an
/// array that grows with them — which is why it is a *seed*, not a per-row step: see
/// [`HexCtx`] and NOTES.md "Found while fuzzing" 8.
fn limbs_of(int_digits: &[u8]) -> Vec<u64> {
    /// 10^19 is the largest power of ten a `u64` holds, so nineteen decimal digits fit
    /// in one accumulation step; the leading zeros the padding adds are dropped below.
    const CHUNK: u64 = 10_000_000_000_000_000_000;
    const DIGS: usize = 19;
    // little-endian base-2^64 limbs of the value
    let mut limbs: Vec<u64> = Vec::new();
    let pad = (DIGS - int_digits.len() % DIGS) % DIGS;
    for chunk in std::iter::repeat_n(0u8, pad)
        .chain(int_digits.iter().copied())
        .collect::<Vec<u8>>()
        .chunks(DIGS)
    {
        let mut part = 0u64;
        for d in chunk {
            part = part * 10 + u64::from(*d);
        }
        let mut carry = u128::from(part);
        for limb in limbs.iter_mut() {
            let v = u128::from(*limb) * u128::from(CHUNK) + carry;
            *limb = v as u64;
            carry = v >> 64;
        }
        while carry != 0 {
            limbs.push(carry as u64);
            carry >>= 64;
        }
    }
    trim_limbs(&mut limbs);
    limbs
}

/// Drop the limbs above the most significant non-zero one, so that a comparison of two
/// limb arrays is a comparison of their lengths first.
fn trim_limbs(v: &mut Vec<u64>) {
    while v.last() == Some(&0) {
        v.pop();
    }
}

/// `v` shifted left by `n` bits, in place. A shift never leaves a zero top limb, so no
/// trim is needed.
fn shl_bits(v: &mut Vec<u64>, n: usize) {
    let (words, bits) = (n / 64, (n % 64) as u32);
    if words > 0 {
        // little-endian: multiplying by 2^64 moves every limb one place *up*, so the
        // room is inserted at the bottom, not appended at the top
        v.resize(v.len() + words, 0);
        for i in (words..v.len()).rev() {
            v[i] = v[i - words];
        }
        v[..words].fill(0);
    }
    if bits == 0 {
        return;
    }
    let mut carry = 0u64;
    for w in v.iter_mut() {
        let out = *w >> (64 - bits);
        *w = (*w << bits) | carry;
        carry = out;
    }
    if carry != 0 {
        v.push(carry);
    }
}

/// Limb `i` of `v << (64·words + bits)`, reading `v` — the shift [`cmp_shl`] and
/// [`sub_shl_into`] do without building anything. The low half is not conditional on the
/// high half being there: the top limb of a shifted value is often *only* the overflow of
/// the limb below it.
fn shifted_at(v: &[u64], words: usize, bits: u32, i: usize) -> u64 {
    let hi = i
        .checked_sub(words)
        .and_then(|k| v.get(k))
        .copied()
        .unwrap_or(0);
    let lo = if bits == 0 {
        0
    } else {
        i.checked_sub(words + 1)
            .and_then(|k| v.get(k))
            .map(|x| x >> (64 - bits))
            .unwrap_or(0)
    };
    (hi << bits) | lo
}

/// `a << n` against `b`, without materializing the shift. The bit lengths decide unless
/// they are equal, and then it is a limb-at-a-time comparison from the top down.
fn cmp_shl(a: &[u64], n: usize, b: &[u64]) -> Ordering {
    match (bits_len(a) + n).cmp(&bits_len(b)) {
        Ordering::Equal => {}
        other => return other,
    }
    let (words, bits) = (n / 64, (n % 64) as u32);
    for i in (0..b.len()).rev() {
        match shifted_at(a, words, bits, i).cmp(&b[i]) {
            Ordering::Equal => continue,
            other => return other,
        }
    }
    Ordering::Equal
}

/// `b << n` out of `a`, which must be ≥ it; trims the result.
fn sub_shl_into(a: &mut Vec<u64>, b: &[u64], n: usize) {
    let (words, bits) = (n / 64, (n % 64) as u32);
    let mut borrow = 0u64;
    for (i, x) in a.iter_mut().enumerate() {
        let y = shifted_at(b, words, bits, i);
        let (d, b1) = x.overflowing_sub(y);
        let (d, b2) = d.overflowing_sub(borrow);
        *x = d;
        borrow = u64::from(b1 || b2);
    }
    debug_assert_eq!(borrow, 0, "sub_shl_into needs a >= b << n");
    trim_limbs(a);
}

/// `a += b`, in place; the carry out of the top, which a caller can ignore for a pair of
/// arrays whose sum is known to fit.
fn add_into(a: &mut Vec<u64>, b: &[u64]) {
    let mut carry = 0u64;
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        let (s, c1) = x.overflowing_add(y);
        let (s, c2) = s.overflowing_add(carry);
        if i < a.len() {
            a[i] = s;
        } else {
            a.push(s);
        }
        carry = u64::from(c1 || c2);
    }
    if carry != 0 {
        a.push(carry);
    }
}

/// `v += 1`.
fn add_one(v: &mut Vec<u64>) {
    for x in v.iter_mut() {
        *x = x.wrapping_add(1);
        if *x != 0 {
            return;
        }
    }
    v.push(1);
}

/// `v -= 1`, which must not go below zero.
fn sub_one(v: &mut Vec<u64>) {
    let mut borrow = 1u64;
    for x in v.iter_mut() {
        let (d, b1) = x.overflowing_sub(borrow);
        *x = d;
        borrow = u64::from(b1);
        if borrow == 0 {
            break;
        }
    }
    debug_assert_eq!(borrow, 0, "sub_one needs v > 0");
    trim_limbs(v);
}

/// `v *= 10`, in place. Raising a run's scale is this, once per place the values turn out
/// to need — [`HexCtx`] keeps one scale for the whole run.
fn mul10_limbs(v: &mut Vec<u64>) {
    let mut carry = 0u64;
    for x in v.iter_mut() {
        let p = u128::from(*x) * 10 + u128::from(carry);
        *x = p as u64;
        carry = (p >> 64) as u64;
    }
    if carry != 0 {
        v.push(carry);
    }
}

/// The bit length of a limb array (`0` for zero) — one word's work once the top limb is
/// known.
fn bits_len(v: &[u64]) -> usize {
    match v.last() {
        None => 0,
        Some(top) => 64 * (v.len() - 1) + (64 - top.leading_zeros() as usize),
    }
}

/// `b` out of `a`, which must be ≥ `b`; trims the result.
fn sub_into(a: &mut Vec<u64>, b: &[u64]) {
    let mut borrow = 0u64;
    for (i, x) in a.iter_mut().enumerate() {
        let y = b.get(i).copied().unwrap_or(0);
        let (d, b1) = x.overflowing_sub(y);
        let (d, b2) = d.overflowing_sub(borrow);
        *x = d;
        borrow = u64::from(b1 || b2);
    }
    debug_assert_eq!(borrow, 0, "sub_into needs a >= b");
    trim_limbs(a);
}

/// The `%a` state of one run: the value's limbs at one fixed decimal scale, carried from
/// one value of the sequence to the next rather than re-derived from its decimal digits.
///
/// A value in this model is `int + frac ÷ 10^s`, and every value of a sequence shares the
/// *largest* scale its operands spell — a `Dec`'s own scale drops when it normalizes, so
/// `0x8p-16382, 0x10p-16382, …` has scales 16379, 16378, …; the state keeps the maximum
/// and reads the smaller ones against it. Consecutive values then differ by a constant, so
/// the next one is a limb add: `O(limbs)`. Seeding is a full fold, which is quadratic in
/// the number of digits — and `0x8p-16382` has 11 450 of them, which is why folding every
/// row cost 0.4 ms each and an endless sequence never finished inside G9's five seconds
/// (NOTES.md "Found while fuzzing" 8).
///
/// There is one way in, and it decides for itself. A value continues the state only if the
/// decimals say it is the previous one ± the step — a comparison linear in the digits, the
/// same order as the arithmetic the sequence's own generator already does — and the falling
/// direction additionally requires the previous value to be at least the step, because a run
/// crossing zero keeps *falling* in absolute value only until it crosses, and after that the
/// same step moves it away from zero. Anything else re-seeds. Nothing about correctness
/// depends on who the caller is, or on a run being recognised as a run.
pub struct HexCtx {
    /// the one scale this run reads every value at
    scale: usize,
    /// `10^scale`
    den: Vec<u64>,
    /// the last value's integer part and its fraction over `den`, absolute
    int: Vec<u64>,
    frac: Vec<u64>,
    /// the last value as a decimal. Only the second row of a run reads it, to learn the
    /// step; from there the state works from digits and limbs.
    prev: Dec,
    /// the last value and the step, as digits at `scale` least significant first: what the
    /// column check compares ([`eq_sum`]), and what a row hands over instead of copying.
    prev_digits: Vec<u8>,
    step_digits: Vec<u8>,
    /// the step split the same way, for the limb add
    step_int: Vec<u64>,
    step_frac: Vec<u64>,
    /// a digit buffer for one conversion's remainders, kept across the run: a row of a
    /// 16 379-digit value allocates nothing
    scratch: Vec<u64>,
    /// the value being checked, in the same form; on a match it becomes `prev_digits`, so
    /// one row costs one pass over its digits and no copy
    check: Vec<u8>,
    /// how many times this state was folded from a value's digits. A run of one sequence
    /// should only ever do it once, for its first value; `a_sequence_continues_the_state`
    /// is what pins that, because a check that silently fails every row still prints the
    /// right answer and costs the quadratic fold per row.
    #[cfg(test)]
    re_seeded: usize,
    /// whether the absolute value rises, and how much of this is initialized
    rising: bool,
    seeded: bool,
    stepping: bool,
}

impl Default for HexCtx {
    fn default() -> HexCtx {
        HexCtx::new()
    }
}

impl HexCtx {
    pub fn new() -> HexCtx {
        HexCtx {
            scale: 0,
            den: Vec::new(),
            int: Vec::new(),
            frac: Vec::new(),
            prev: Dec::zero(false),
            prev_digits: Vec::new(),
            step_digits: Vec::new(),
            step_int: Vec::new(),
            step_frac: Vec::new(),
            scratch: Vec::new(),
            check: Vec::new(),
            #[cfg(test)]
            re_seeded: 0,
            rising: true,
            seeded: false,
            stepping: false,
        }
    }

    /// Point the state at `d`, deciding from the decimals whether it continues the run.
    /// Correctness never depends on a guess, or on who the caller is: a value that is not
    /// the previous one ± the step — with the step's size compared against the previous
    /// value's, so a run crossing zero cannot be mistaken for one that keeps falling —
    /// re-seeds, which costs the quadratic fold again.
    fn load(&mut self, d: &Dec) {
        if !self.seeded {
            self.seed(d);
            return;
        }
        if !self.stepping {
            // the second value of the run: the step is whatever separates it from the
            // first, and from here the two are enough to know what comes next. The state
            // holds absolute values and the sign comes from the value being rendered, so
            // this is asked about absolute values: a negative operand's decimal is *signed*,
            // and deriving the step from it against an absolute predecessor adds the two
            // instead of subtracting them (`-0x8p-16382` stepped from `0x8p-16382` came out
            // three times too big).
            let a = d.abs();
            let rising = a.cmp_abs(&self.prev) != Ordering::Less;
            let step = if rising {
                a.add(&self.prev.negated())
            } else {
                self.prev.add(&a.negated())
            };
            if step.is_zero() {
                self.seed(d); // the same value twice: nothing to learn from it
                return;
            }
            let step = step.abs();
            self.prev.set_abs_from(d);
            self.take_step(step, rising);
            // and the digits the next row is checked against — after `take_step`, because
            // a step finer than anything seen so far raises the run's scale
            digits_at(d, self.scale, &mut self.prev_digits);
            return;
        }
        if d.scale() > self.scale {
            self.raise(d.scale() - self.scale);
        }
        // Does this value continue the state? Asked of the decimals, exactly, and in the
        // direction the state has: rising asks `|d| = |prev| + step`, falling asks
        // `|prev| = |d| + step` — the same relation, and it carries the guard a crossing
        // needs. A run that goes through zero keeps falling in signed terms while its
        // absolute value first falls (`0.3, -0.2, -0.7`) and only then rises, so a step
        // larger than the value it is stepping has to be refused rather than applied. The
        // first version of this state trusted the direction instead, and printed `-0.8` for
        // `-0.2` (`-f '%a' 1.3 -0.5 -1`).
        digits_at(d, self.scale, &mut self.check);
        let follows = if self.rising {
            eq_sum(&self.check, &self.prev_digits, &self.step_digits)
        } else {
            eq_sum(&self.prev_digits, &self.check, &self.step_digits)
        };
        if follows {
            self.apply_step();
            std::mem::swap(&mut self.prev_digits, &mut self.check);
            return;
        }
        self.seed(d);
    }

    /// A full conversion: the quadratic fold, once.
    fn seed(&mut self, d: &Dec) {
        #[cfg(test)]
        {
            self.re_seeded += 1;
        }
        let (int_digits, frac_digits) = split_digits(d);
        self.scale = d.scale();
        digits_at(d, self.scale, &mut self.prev_digits);
        self.den = pow10_limbs(self.scale);
        self.int = limbs_of(&int_digits);
        self.frac = limbs_of(&frac_digits);
        self.prev.set_abs_from(d);
        self.step_digits.clear();
        self.step_int = Vec::new();
        self.step_frac = Vec::new();
        self.seeded = true;
        self.stepping = false;
    }

    /// Adopt a step: split it at the run's scale, which may mean raising the scale first —
    /// `seq 0.5 0.25 10` starts at scale 1 and the values need 2.
    fn take_step(&mut self, step: Dec, rising: bool) {
        if step.scale() > self.scale {
            self.raise(step.scale() - self.scale);
        }
        let (int_digits, frac_digits) = split_at(&step, self.scale);
        digits_at(&step, self.scale, &mut self.step_digits);
        self.step_int = limbs_of(&int_digits);
        self.step_frac = limbs_of(&frac_digits);
        self.rising = rising;
        self.stepping = true;
        self.apply_step();
    }

    /// Move the limbs to the next value. The fractions are both below `den`, so at most
    /// one whole `den` crosses into the integer part.
    fn apply_step(&mut self) {
        if self.rising {
            add_into(&mut self.frac, &self.step_frac);
            if cmp_shl(&self.frac, 0, &self.den) != Ordering::Less {
                sub_shl_into(&mut self.frac, &self.den, 0);
                add_one(&mut self.int);
            }
            add_into(&mut self.int, &self.step_int);
        } else {
            if cmp_shl(&self.frac, 0, &self.step_frac) == Ordering::Less {
                add_into(&mut self.frac, &self.den);
                sub_one(&mut self.int);
            }
            sub_into(&mut self.frac, &self.step_frac);
            sub_into(&mut self.int, &self.step_int);
        }
        debug_assert!(cmp_shl(&self.frac, 0, &self.den) == Ordering::Less);
    }

    /// Multiply the denominator and both fractions by `10^n`: the same values, read at a
    /// larger scale. `load` only ever raises, because a smaller scale is already a prefix
    /// of this one.
    fn raise(&mut self, n: usize) {
        for _ in 0..n {
            mul10_limbs(&mut self.den);
            mul10_limbs(&mut self.frac);
            mul10_limbs(&mut self.step_frac);
        }
        // Read at a larger scale the same numerators gain `n` zeros below the point, which
        // in least-significant-first order is `n` zeros at the front.
        for v in [&mut self.prev_digits, &mut self.step_digits] {
            v.splice(0..0, std::iter::repeat_n(0u8, n));
        }
        self.scale += n;
    }
}

/// `v`'s digits at the scale `scale`, least significant first: the fractional zeros its
/// spelling leaves out are the low positions of the number read at the wider scale.
fn digits_at(v: &Dec, scale: usize, out: &mut Vec<u8>) {
    let pad = scale - v.scale().min(scale);
    out.clear();
    out.resize(v.digits().len() + pad, 0);
    for (o, d) in out[pad..].iter_mut().zip(v.digits().iter().rev()) {
        *o = *d;
    }
}

/// `a == |b| + |c|`, exactly, read as decimal columns: the same statement
/// `a.cmp_abs(&b.add(c)) == Equal` makes, without building the sum.
///
/// The hexadecimal state asks this of every value it is handed before it steps its limbs, so
/// it costs what its own arithmetic costs — a pass over the digits — and no more than that.
/// All three are least significant first at one scale (`digits_at`), which is what lets the
/// walk read four columns at a time: the chunk size is what the loop is really about, since
/// one division per four digits costs a fraction of one per digit, and past four the packing
/// stops paying for itself. A `Dec` add and a full comparison do the same work with an
/// allocation and a normalization pass on top.
fn eq_sum(a: &[u8], b: &[u8], c: &[u8]) -> bool {
    let n = a.len().max(b.len()).max(c.len());
    // A position past the end of a value reads as the zero its spelling left out.
    let at = |v: &[u8], i: usize| -> u32 {
        let d = |k: usize| u32::from(*v.get(i + k).unwrap_or(&0));
        d(0) + 10 * (d(1) + 10 * (d(2) + 10 * d(3)))
    };
    const BASE: u32 = 10_000;
    let mut carry = 0u32;
    let mut i = 0;
    while i < n {
        let v = at(b, i) + at(c, i) + carry;
        if at(a, i) != v % BASE {
            return false;
        }
        carry = v / BASE;
        i += 4;
    }
    carry == 0
}

/// `10^scale` as limbs: a `1` and `scale` zeros through the same fold.
fn pow10_limbs(scale: usize) -> Vec<u64> {
    if scale == 0 {
        return vec![1];
    }
    let mut digits = vec![1u8];
    digits.resize(scale + 1, 0);
    limbs_of(&digits)
}

/// A value's digits, split at its decimal point.
fn split_digits(d: &Dec) -> (Vec<u8>, Vec<u8>) {
    split_at(d, d.scale())
}

/// The same split at a scale at least the value's own: reading `1.5` at scale 3 is `1` and
/// `500` over 10^3.
fn split_at(d: &Dec, scale: usize) -> (Vec<u8>, Vec<u8>) {
    debug_assert!(
        scale >= d.scale(),
        "split_at reads a value at a larger scale"
    );
    let mut digits = d.digits().to_vec();
    digits.extend(std::iter::repeat_n(0, scale - d.scale()));
    // value = digits ÷ 10^scale, so the point is `scale` places from the right
    let point = digits.len().saturating_sub(scale);
    (digits[..point].to_vec(), digits[point..].to_vec())
}

/// The fractional hexadecimal digits of `frac ÷ den`, most significant first, where `den`
/// is `10^scale` and the limbs come from [`HexCtx`].
///
/// The digits are `⌊frac × 16^j ÷ den⌋ mod 16` for `j = 1, 2, …`, and the expansion ends
/// exactly when the remainder does (a decimal fraction is a binary rational). Getting them
/// by walking from the decimal point down — multiply what is left by `16^15`, take what
/// falls past the point — costs a pass over the decimal digits **per block**, so a row's
/// cost grew with the operand's exponent rather than with its length: `0.2056e-4424` has
/// four significant digits and its first non-zero nibble sits 3674 nibbles below the point,
/// and `seq -f '%A' 0 .2056e-4424 4` paid that for every one of its rows (G9 called it a
/// hang; NOTES.md "Found while fuzzing" 7). So instead: the numerator and the denominator
/// are limbs, the number of leading zero nibbles is *counted* from the two bit lengths
/// ([`first_nibble`]) and paid for as one shift, and each digit is one division whose
/// quotient is below 16.
struct FracHex<'a> {
    den: &'a [u64],
    /// the remainder, little-endian limbs, in the run's scratch buffer; empty once the
    /// expansion is over. A row of a 16 379-digit value allocates nothing.
    rem: &'a mut Vec<u64>,
    /// the zero nibbles between the decimal point and the first non-zero one
    zeros: usize,
}

impl<'a> FracHex<'a> {
    fn new(den: &'a [u64], frac: &[u64], rem: &'a mut Vec<u64>) -> FracHex<'a> {
        rem.clear();
        if den.is_empty() || frac.is_empty() {
            // nothing after the point: an exact integer, or zero
            return FracHex { den, rem, zeros: 0 };
        }
        rem.extend_from_slice(frac);
        let zeros = first_nibble(rem, den) - 1;
        if zeros > 0 {
            shl_bits(rem, 4 * zeros);
        }
        FracHex { den, rem, zeros }
    }

    /// The next digit, or `None` once the value's own expansion has run out.
    fn next_nibble(&mut self) -> Option<u8> {
        if self.rem.is_empty() {
            return None;
        }
        shl_bits(self.rem, 4);
        let mut q = 0u8;
        // The quotient of one step is below 16: subtract `den<<3`, `den<<2`, `den<<1`,
        // `den<<0` wherever they fit. `cmp_shl(den, bit, rem)` is the comparison that asks
        // it — the shift belongs to the denominator, not to the remainder.
        for bit in (0..4).rev() {
            if cmp_shl(self.den, bit, self.rem) != Ordering::Greater {
                sub_shl_into(self.rem, self.den, bit);
                q |= 1 << bit;
            }
        }
        debug_assert!(cmp_shl(self.rem, 0, self.den) == Ordering::Less);
        Some(q)
    }
}

/// The least `j ≥ 1` with `f × 16^j ≥ den`, where `0 < f < den`.
///
/// The bit lengths give it within one nibble — a shift adds exactly four bits' worth of
/// length — so the two correction loops run at most once each; they are comparisons of the
/// numbers themselves, not estimates, so the answer is exact. `cmp_shl` does the shifted
/// comparison without copying either array: `f` is as long as the scale, and copying it per
/// row is what a *value* costs, not what a *digit* costs.
fn first_nibble(f: &[u64], den: &[u64]) -> usize {
    let mut j = bits_len(den).saturating_sub(bits_len(f)).div_ceil(4).max(1);
    while cmp_shl(f, 4 * j, den) == Ordering::Less {
        j += 1;
    }
    while j > 1 && cmp_shl(f, 4 * (j - 1), den) != Ordering::Less {
        j -= 1;
    }
    j
}

/// `%a`: the value in hexadecimal, normalized the way glibc normalizes a `long double`
/// on x86-64: the leading hex digit always carries the value's top bit, so it is in
/// `8..=f`, and the exponent is biased to match (`1` prints as `0x8p-3`). Same shape as
/// upstream's `format_float_hexadecimal`, obtained by extracting the digits instead of
/// shifting a binary bignum.
///
/// `hex` is the run's [`HexCtx`]: the value's limbs, continued from the previous value of
/// the sequence rather than folded out of its decimal digits again.
#[allow(clippy::too_many_arguments)]
fn hexadecimal(
    d: &Dec,
    precision: Option<usize>,
    force_decimal: bool,
    upper: bool,
    hex: &mut HexCtx,
) -> Body {
    let max_prec = precision.unwrap_or(15);
    let (pfx, pc) = if upper {
        (b"0X".as_slice(), b'P')
    } else {
        (b"0x".as_slice(), b'p')
    };
    if d.is_zero() {
        // Zero is the one value glibc prints without any fractional digits, whatever the
        // precision: `seq -f '%a' 0 0` gives `0x0p+0`, `-f '%.3a'` gives `0x0.000p+0`,
        // and `-f '%#a'` gives `0x0.p+0`.
        let zeros = precision.unwrap_or(0);
        let mut s = pfx.to_vec();
        s.push(b'0');
        if zeros > 0 || force_decimal {
            s.push(b'.');
        }
        return Body {
            head: s,
            zeros,
            tail: vec![pc, b'+', b'0'],
        };
    }
    let wanted_nibbles = 1 + max_prec;
    let wanted_bits = 4 * wanted_nibbles;
    hex.load(d);
    // the fields, not the accessors: the remainder goes in the run's scratch buffer while
    // the value's limbs are still being read, and those are separate fields of it
    let mut nib = nibbles_of_limbs(&hex.int);
    let point = nib.len(); // index of the hexadecimal point in `nib`
    let mut frac_gen = FracHex::new(&hex.den, &hex.frac, &mut hex.scratch);
    // enough nibbles past the first non-zero one to cover the wanted bits plus guard.
    // The zero nibbles between the decimal point and the value's first non-zero one are
    // counted and written, not walked: `0.2056e-4424` has 3674 of them, and walking them
    // a block at a time is what made each row of that sequence cost thousands of passes
    // over its own digits (G9: a five-second timeout on `-f '%A' 0 .2056e-4424 4`).
    if frac_gen.zeros > 0 {
        nib.resize(nib.len() + frac_gen.zeros, 0);
    }
    // The first non-zero nibble is known rather than looked for: the integer part's leading
    // nibble is never zero, and `first_nibble` is exactly the position of the fraction's
    // first non-zero one. Scanning is a pass over those zeros for every row.
    let mut lead = if point > 0 {
        Some(0)
    } else if !frac_gen.rem.is_empty() {
        Some(frac_gen.zeros)
    } else {
        None
    };
    while lead.is_none_or(|p| nib.len() < p + wanted_nibbles + 4) {
        let Some(next) = frac_gen.next_nibble() else {
            break; // the value's own expansion has run out
        };
        if lead.is_none() && next != 0 {
            lead = Some(nib.len());
        }
        nib.push(next);
    }
    // the first non-zero nibble, and the top bit inside it
    let first = match lead {
        Some(i) => i,
        None => {
            let mut s = pfx.to_vec();
            s.extend(b"0p+0");
            return Body::new(s);
        }
    };
    let top_bit_in = (0..4)
        .rev()
        .find(|i| nib[first] & (1 << i) != 0)
        .unwrap_or(0);
    let e_top = 4 * (point as i64 - 1 - first as i64) + top_bit_in as i64;
    // The kept field starts at the value's top bit, which sits `sh` bits into the nibble
    // `first`. The digits are pulled two nibbles at a time rather than one bit at a
    // time: a bit-per-entry field costs four times the answer in memory, and a fuzzer
    // that asks for `%.00758580200A` — 758 million hexadecimal digits — turned that into
    // 3 GiB and a five-second timeout.
    let sh = 3 - top_bit_in;
    let at = |i: usize| -> u32 {
        match nib.get(first + i) {
            Some(n) => u32::from(*n),
            None => 0,
        }
    };
    let nib_at = move |i: usize| -> u8 {
        let w = (at(i) << 4) | at(i + 1); // the eight stream bits from nibble `i` on
        (((w << sh) >> 4) & 0xF) as u8
    };
    // `%A` capitalises the digits as well as `0X` and `P`, as glibc does: `-f '%A'
    // 0x1.8p-4 1 0x1p-2` is `0XCP-7`, not `0XcP-7`.
    let hexc = move |n: u8| match n {
        0..=9 => b'0' + n,
        _ if upper => b'A' + n - 10,
        _ => b'a' + n - 10,
    };
    let hexval = |c: u8| -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            c => (c | 0x20) - b'a' + 10,
        }
    };
    // the wanted digits, then the sixteen guard bits that decide rounding: enough unless
    // the value goes on forever in hexadecimal, in which case a real tie cannot happen.
    // Past the value's own expansion every digit is a zero — an operand is a decimal
    // fraction, hence a binary-rational number, so its hexadecimal expansion always
    // ends — so the padding a large precision asks for is filled, not computed.
    let exact_end = (nib.len() - first).min(wanted_nibbles);
    // only the value's own digits are generated: `%.00758580200A` of a long double is
    // two real digits and three quarters of a billion of fill, and a field of nibbles
    // twice the answer is what turned that into 3 GiB and a five-second timeout.
    let mut digits: Vec<u8> = Vec::with_capacity(exact_end + 16);
    for i in 0..exact_end {
        digits.push(hexc(nib_at(i)));
    }
    let mut fill = wanted_nibbles - exact_end;
    // The kept field ends at a bit, not at a nibble: `nib_at(wanted_nibbles)` holds the
    // guard bit in its top bit and the three bits under it — which are below the half, not
    // equal to it, unless they are zero. Reading that nibble as only its top bit made an
    // exact tie out of `%.0a` of 35 (0x2.3, whose dropped part is 0.75 of a nibble) and
    // printed `0x8p+2` where glibc prints `0x9p+2`.
    let guard = nib_at(wanted_nibbles);
    let half = (guard >> 3) & 1;
    let sticky = guard & 0x7 != 0 || (1..4).any(|g| nib_at(wanted_nibbles + g) != 0);
    let mut exp = e_top - (wanted_bits as i64 - 1) + 4 * max_prec as i64;
    // a conversion always asks for at least one nibble
    let last_kept = digits.last().copied().unwrap_or(b'0');
    // the last digit of the field: the fill's when there is a fill
    let field_last = if fill > 0 { b'0' } else { last_kept };
    let mut bump: Option<u8> = None;
    if rounds_up_bit(half, sticky, hexval(field_last)) {
        if fill > 0 {
            // the digit to raise is the last of the fill, so it becomes `1` and stands
            // alone after the zeros — one character in the tail, not a rewrite of them
            fill -= 1;
            bump = Some(hexc(1));
        } else {
            // Carrying through the digits is the same as through the bits; only a carry
            // out of the whole field changes the shape. `0x1.75` at `%.0a` rounds to
            // `0xcp-3` (a carry inside it); `0x1.fff8` at `%.2a` to `0x1p+1` (one past
            // the field).
            let (zero, full) = (hexc(0), hexc(0xF));
            let mut i = digits.len();
            let mut carried = false;
            while i > 0 {
                i -= 1;
                if digits[i] != full {
                    digits[i] = hexc(hexval(digits[i]) + 1);
                    break;
                }
                digits[i] = zero;
                carried = i == 0;
            }
            if carried {
                // the field rounded up to 2^wanted: one in front of the zeros it left,
                // four more exponent — what glibc prints for e.g. `%.2a` of 0xffff…
                digits[0] = hexc(1);
                exp += 4;
            }
        }
    }
    if precision.is_none() {
        // without a precision the exact digits are enough, and glibc prints no trailing
        // zeros — but never the leading digit's worth of them, and never a zero it just
        // rounded up to `1`
        if bump.is_none() {
            fill = 0;
            while digits.len() > 1 && digits[digits.len() - 1] == b'0' {
                digits.pop();
            }
        }
    }
    let kept = digits.len() + fill + usize::from(bump.is_some());
    let mut head = pfx.to_vec();
    if !digits.is_empty() {
        head.push(digits[0]);
    }
    if kept > 1 || force_decimal {
        head.push(b'.');
    }
    head.extend_from_slice(digits.get(1..).unwrap_or(&[]));
    let mut tail = Vec::new();
    if let Some(c) = bump {
        tail.push(c);
    }
    tail.push(pc);
    tail.push(if exp < 0 { b'-' } else { b'+' });
    tail.extend(exp.abs().to_string().into_bytes());
    Body {
        head,
        zeros: fill,
        tail,
    }
}

/// Parse a `-f` format string: exactly one float conversion, as GNU's `seq` insists.
/// The scan follows GNU's, including which of its errors wins (see the ported
/// `test_invalid_format` and `NOTES.md`).
pub fn parse_format(spec: &[u8]) -> Result<ParsedFormat, FmtError> {
    let mut prefix: Vec<u8> = Vec::new();
    let mut suffix: Vec<u8> = Vec::new();
    let mut fmt: Option<FloatFmt> = None;
    let mut i = 0;
    let mut n_specs = 0usize;
    while i < spec.len() {
        if spec[i] != b'%' {
            // text before the directive is a prefix, text after it a suffix
            if fmt.is_none() {
                prefix.push(spec[i]);
            } else {
                suffix.push(spec[i]);
            }
            i += 1;
            continue;
        }
        if i + 1 < spec.len() && spec[i + 1] == b'%' {
            if fmt.is_none() {
                prefix.push(b'%');
            } else {
                suffix.push(b'%');
            }
            i += 2;
            continue;
        }
        n_specs += 1;
        if n_specs > 1 {
            return Err(FmtError::BadFormat(format!(
                "format {} has too many % directives",
                quote_format(spec)
            )));
        }
        let mut j = i + 1;
        let (mut left, mut zero_pad, mut plus, mut space, mut hash) =
            (false, false, false, false, false);
        while j < spec.len() && b"-+ #0".contains(&spec[j]) {
            match spec[j] {
                b'-' => left = true,
                b'0' => zero_pad = true,
                b'+' => plus = true,
                b' ' => space = true,
                _ => hash = true,
            }
            j += 1;
        }
        let mut width = 0usize;
        while j < spec.len() && spec[j].is_ascii_digit() {
            // Saturating, and the value is only ever compared against `MAX_PRINTF_FIELD`
            // below: a digit string longer than any machine integer must not panic here
            // (the fuzzer found `%554140541405414101101`), and the answer for it is GNU's,
            // which is the "ends in %"/"invalid conversion" check that follows.
            width = width
                .saturating_mul(10)
                .saturating_add((spec[j] - b'0') as usize);
            j += 1;
        }
        let mut precision = None;
        if j < spec.len() && spec[j] == b'.' {
            j += 1;
            let mut p = 0usize;
            while j < spec.len() && spec[j].is_ascii_digit() {
                p = p
                    .saturating_mul(10)
                    .saturating_add((spec[j] - b'0') as usize);
                j += 1;
            }
            precision = Some(p);
        }
        if j >= spec.len() {
            return Err(FmtError::BadFormat(format!(
                "format {} ends in %",
                quote_format(spec)
            )));
        }
        let c = spec[j];
        let (variant, upper) = match c {
            b'f' | b'F' => (Variant::Decimal, c == b'F'),
            b'e' | b'E' => (Variant::Scientific, c == b'E'),
            b'g' | b'G' => (Variant::Shortest, c == b'G'),
            b'a' | b'A' => (Variant::Hexadecimal, c == b'A'),
            _ => {
                return Err(FmtError::BadFormat(format!(
                    "format {} has unknown %{} directive",
                    quote_format(spec),
                    c as char
                )));
            }
        };
        let f = FloatFmt {
            variant,
            upper,
            force_decimal: hash,
            width,
            sign: if plus {
                Sign::Plus
            } else if space {
                Sign::Space
            } else {
                Sign::None
            },
            align: if left {
                Align::Left
            } else if zero_pad {
                Align::RightZero
            } else {
                Align::RightSpace
            },
            precision,
        };
        // A width or precision beyond `MAX_PRINTF_FIELD` is still a valid specification:
        // the *write* is what fails, with EOVERFLOW. See `FloatFmt::too_large`.
        fmt = Some(f);
        i = j + 1;
    }
    let fmt = match fmt {
        Some(f) => f,
        None => {
            return Err(FmtError::BadFormat(format!(
                "format {} has no % directive",
                quote_format(spec)
            )));
        }
    };
    Ok(ParsedFormat {
        prefix,
        fmt,
        suffix,
    })
}

/// GNU quotes the format with ‘…’ (a UTF-8 locale).
fn quote_format(spec: &[u8]) -> String {
    let s = String::from_utf8_lossy(spec); // lint: allow(lossy) echoing the user's text back
    format!("\u{2018}{s}\u{2019}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(s: &str) -> Dec {
        // Values come from the applet's own operand parser, so a test can write `1e5`.
        crate::upstream::numberparse::parse_operand(s)
            .expect("value")
            .number
            .decimal()
            .expect("a decimal, not an infinity")
            .clone()
    }

    fn f(s: &str) -> Num {
        Num::Dec(dec(s))
    }

    fn render(spec: &str, v: &Num) -> Vec<u8> {
        let pf = parse_format(spec.as_bytes()).expect("format parses");
        pf.fmt.render(v)
    }

    #[test]
    fn fixed_notation() {
        assert_eq!(render("%.3f", &f("1")), b"1.000");
        assert_eq!(render("%f", &f("0.1")), b"0.100000");
        assert_eq!(render("%.0f", &f("0.5")), b"0"); // half-even, as glibc
        assert_eq!(render("%.0f", &f("1.5")), b"2");
        assert_eq!(render("%.1f", &f("0.25")), b"0.2");
        assert_eq!(render("%.2f", &f("0.125")), b"0.12");
        assert_eq!(render("%.20f", &f("0.1")), b"0.10000000000000000000");
        assert_eq!(render("%5.2f", &f("1")), b" 1.00");
        assert_eq!(render("%05.2f", &f("1")), b"01.00");
        // `%d` is not one of seq's directives: GNU rejects the whole format
        // (`seq: format ‘%d’ has unknown %d directive`), so nothing is rendered.
        assert!(matches!(parse_format(b"%+d"), Err(FmtError::BadFormat(_))));
    }

    #[test]
    fn rounding_carries() {
        assert_eq!(render("%.1f", &f("9.99")), b"10.0");
        assert_eq!(render("%.2e", &f("9.999")), b"1.00e+01");
        assert_eq!(render("%g", &f("0.00001")), b"1e-05");
        assert_eq!(render("%g", &f("0.0001")), b"0.0001");
        assert_eq!(render("%.2f", &f("999.999")), b"1000.00");
    }

    #[test]
    fn scientific_and_shortest() {
        assert_eq!(render("%e", &f("1")), b"1.000000e+00");
        assert_eq!(render("%E", &f("0.7")), b"7.000000E-01");
        assert_eq!(render("%e", &f("0")), b"0.000000e+00");
        assert_eq!(render("%g", &f("0.987654321")), b"0.987654");
        assert_eq!(render("%g", &f("100000")), b"100000");
        assert_eq!(render("%g", &f("1000000")), b"1e+06");
        assert_eq!(render("%010g", &f("1e5")), b"0000100000");
        assert_eq!(render("%010g", &f("1e6")), b"000001e+06");
        assert_eq!(render("%.2g", &f("10")), b"10");
        assert_eq!(render("%g", &f("0.0625")), b"0.0625");
        assert_eq!(render("%g", &f("4095.953125")), b"4095.95");
        assert_eq!(render("%g", &f("5.330078125")), b"5.33008");
        assert_eq!(render("%g", &f("0")), b"0");
        assert_eq!(render("%#g", &f("1")), b"1.00000");
        assert_eq!(render("%.0g", &f("1.5")), b"2");
        assert_eq!(render("%.3g", &f("0.0009999")), b"0.001");
        // `#` with `%g`: exactly P significant digits, point always shown. Every one of
        // these is the pinned GNU's (`cargo xtask gnu-run seq -- -f FMT v v`).
        assert_eq!(render("%#.4g", &f("1")), b"1.000");
        assert_eq!(render("%#.2g", &f("1")), b"1.0");
        assert_eq!(render("%#.0g", &f("1")), b"1.");
        assert_eq!(render("%#g", &f("0.0001")), b"0.000100000");
        assert_eq!(render("%#.4g", &f("0.0001")), b"0.0001000");
        assert_eq!(render("%#.2g", &f("0.0001")), b"0.00010");
        assert_eq!(render("%#g", &f("0.00001")), b"1.00000e-05");
        assert_eq!(render("%#.4g", &f("0.00001")), b"1.000e-05");
        assert_eq!(render("%#g", &f("1000000")), b"1.00000e+06");
        assert_eq!(render("%#.4g", &f("1000000")), b"1.000e+06");
        assert_eq!(render("%#.2g", &f("1000000")), b"1.0e+06");
        assert_eq!(render("%#g", &f("123.456")), b"123.456");
        assert_eq!(render("%#.4g", &f("123.456")), b"123.5");
        assert_eq!(render("%#.2g", &f("123.456")), b"1.2e+02");
        assert_eq!(render("%#g", &f("0.5")), b"0.500000");
        assert_eq!(render("%#.4g", &f("0.5")), b"0.5000");
        // without `#` the same values lose the point and the zeros
        assert_eq!(render("%.4g", &f("1")), b"1");
        // A precision past the end of the value's own digits is padding: `%e` and `%f`
        // print it, `%g` prints it only with `#`. Those digits are filled rather than
        // computed, so each shape needs its own case. Every expectation here is the
        // pinned GNU's (`cargo xtask gnu-run seq -- -f FMT v v`).
        assert_eq!(render("%.25e", &f("1")), b"1.0000000000000000000000000e+00");
        assert_eq!(render("%.25f", &f("2")), b"2.0000000000000000000000000");
        assert_eq!(render("%#.20g", &f("1")), b"1.0000000000000000000");
        assert_eq!(render("%.20g", &f("1")), b"1");
        assert_eq!(render("%#.6g", &f("1000")), b"1000.00");
        assert_eq!(render("%.20g", &f("1000")), b"1000");
        assert_eq!(render("%#.4g", &f("1e20")), b"1.000e+20");
        assert_eq!(render("%#.4e", &f("0.0001")), b"1.0000e-04");
        assert_eq!(render("%#e", &f("1")), b"1.000000e+00");
        assert_eq!(render("%#.0e", &f("1")), b"1.e+00");
        assert_eq!(render("%#.0f", &f("1")), b"1.");
    }

    #[test]
    fn signs_and_special_values() {
        assert_eq!(render("%+.4f", &f("1")), b"+1.0000");
        assert_eq!(render("% .4f", &f("1")), b" 1.0000");
        assert_eq!(render("%.4f", &f("-0.00001")), b"-0.0000");
        assert_eq!(render("%10g", &f("1")), b"         1");
        assert_eq!(render("%-10e", &f("1")), b"1.000000e+00");
        assert_eq!(
            FloatFmt::seq_default(None, 0).render(&Num::Infinity { neg: true }),
            b"-inf".to_vec()
        );
        // `-w` pads an infinity with spaces, not zeros (ported test_infinite_sequence)
        let mut fmt = FloatFmt::seq_default(Some(3), 5);
        fmt.align = Align::RightZero;
        assert_eq!(fmt.render(&Num::Infinity { neg: false }), b"  inf".to_vec());
        assert_eq!(fmt.render(&f("1")), b"1.000".to_vec());
    }

    #[test]
    fn hex_notation_keeps_glibc_s_shape() {
        assert_eq!(render("%a", &f("1")), b"0x8p-3");
        assert_eq!(render("%a", &f("2")), b"0x8p-2");
        assert_eq!(render("%a", &f("3")), b"0xcp-2");
        assert_eq!(render("%a", &f("0.5")), b"0x8p-4");
        assert_eq!(render("%a", &f("0")), b"0x0p+0");
        assert_eq!(render("%.3a", &f("1")), b"0x8.000p-3");
        assert_eq!(render("%a", &f("0.0625")), b"0x8p-7");
        // recorded from the pinned GNU: `-f '%#a' 0 1`, `-f '%.3a' 0 1`, `-f '%A' 0 1`
        assert_eq!(render("%#a", &f("0")), b"0x0.p+0");
        assert_eq!(render("%.3a", &f("0")), b"0x0.000p+0");
        assert_eq!(render("%A", &f("0")), b"0X0P+0");
        assert_eq!(render("%#a", &f("1")), b"0x8.p-3");
        assert_eq!(render("%A", &f("1")), b"0X8P-3");
        // `%A` capitalises the digits too, and the width does not stop at one limb
        assert_eq!(render("%A", &f("0x1.8p-4")), b"0XCP-7");
        assert_eq!(render("%.4A", &f("0x1.abcdefp10")), b"0XD.5E6FP+7");
        assert_eq!(render("%A", &f("0x1p128")), b"0X8P+125");
        // Dropping past the requested nibbles rounds half-even in *bits*: the decimal
        // guard rule in `rounds_up` would truncate here. Recorded from the pinned GNU
        // (`seq -f '%.2a' 0x1.5555 0x1.5555 0x1p1`, and the same in `text.yaml`).
        assert_eq!(render("%.2a", &f("0x1.5555")), b"0xa.abp-3");
        // an exact tie goes to the even last bit, which the decimal rule also got right
        assert_eq!(render("%.1a", &f("0x1.18")), b"0x8.cp-3");
        // A precision past the end of the value's own expansion is padding: the digits
        // are filled, not computed. Recorded from the pinned GNU (`-f '%.30a' 0x1.8`).
        assert_eq!(
            render("%.30a", &f("0x1.8")),
            b"0xc.000000000000000000000000000000p-3"
        );
        assert_eq!(render("%.3a", &f("0x1.fff8")), b"0xf.ffcp-3"); // a carry inside it
        assert_eq!(render("%.2a", &f("0x1.fff8")), b"0x1.00p+1"); // …and one out of it
        assert_eq!(render("%a", &f("-1.5")), b"-0xcp-3");
        assert_eq!(render("%.3a", &f("1")), b"0x8.000p-3");
    }

    /// The decimal digits of 2^n, most significant first, built by doubling in decimal.
    /// The inputs of the test below are therefore never typed by hand either.
    fn pow2_digits(n: usize) -> Vec<u8> {
        let mut d = vec![1u8]; // least significant digit first
        for _ in 0..n {
            let mut carry = 0u8;
            for x in d.iter_mut() {
                let v = *x * 2 + carry;
                *x = v % 10;
                carry = v / 10;
            }
            if carry > 0 {
                d.push(carry);
            }
        }
        d.reverse();
        d
    }

    /// The decimal digits of a sum of powers of two.
    fn sum_pow2_digits(bits: &[usize]) -> Vec<u8> {
        let mut acc = vec![0u8]; // most significant first, as `pow2_digits` returns
        for &b in bits {
            let add = pow2_digits(b);
            let mut out: Vec<u8> = Vec::new(); // built least significant first
            let (mut i, mut j, mut carry) = (acc.len(), add.len(), 0u8);
            while i > 0 || j > 0 || carry > 0 {
                let x = if i > 0 {
                    i -= 1;
                    acc[i]
                } else {
                    0
                };
                let y = if j > 0 {
                    j -= 1;
                    add[j]
                } else {
                    0
                };
                let v = x + y + carry;
                out.push(v % 10);
                carry = v / 10;
            }
            out.reverse();
            acc = out;
        }
        acc
    }

    /// The same value read off its bit pattern: the oracle for `hex_nibbles`, which is
    /// not allowed to see bits. Bits are numbered from the bottom, as `n` nibbles hold
    /// the value with no leading zeros.
    fn want_nibbles(bits: &[usize]) -> Vec<u8> {
        let top = *bits.iter().max().unwrap();
        let n = (top + 4) / 4;
        let mut out = vec![0u8; n];
        for &b in bits {
            out[n - 1 - b / 4] |= 1 << (b % 4);
        }
        out
    }

    #[test]
    fn hex_digits_span_more_than_one_limb() {
        // `hex_nibbles` folds the decimal digits into base-2^64 limbs, so what can go
        // wrong is at the limb boundaries and in a limb of zeros between two that are
        // not — none of which a one-nibble-at-a-time division ever exercised.
        let cases: &[&[usize]] = &[
            &[0],
            &[1],
            &[3],
            &[62],
            &[63],
            &[64],    // the second limb appears
            &[64, 0], // …with a set bit in it
            &[127],
            &[128],     // the third limb
            &[128, 64], // a limb of zeros between two that are not
            &[192, 191],
            &[255, 4, 0],
            &[2000, 1000], // a five-hundred-nibble answer
        ];
        for bits in cases {
            let digits = sum_pow2_digits(bits);
            assert_eq!(hex_nibbles(&digits), want_nibbles(bits), "bits {bits:?}");
        }
        assert!(hex_nibbles(&[]).is_empty());
        assert!(hex_nibbles(&[0, 0, 0]).is_empty());
    }

    /// The shape G9's fuzzer called a hang (NOTES.md "Found while fuzzing" 7): an operand
    /// with four significant digits sitting 4424 places below the point. The rule it broke
    /// is that a row's cost may follow the *length* of the operand, never the size of its
    /// exponent. A length is not something a wall clock can decide, so this test carries the
    /// hang and [`the_first_non_zero_nibble_is_counted_exactly`] carries the shape: the one
    /// says 2001 rows of that sequence do not take minutes, the other that the position of
    /// the first digit is computed rather than walked.
    ///
    /// Measured on the reference host with these same 2001 rows: 0.58 s in a debug build, 36 ms in a
    /// release one; the walk this replaces took 6.2 s and 1.19 s. The bound below is a hang
    /// guard — five times the debug measurement, so a loaded machine does not fail it, and
    /// under what the old shape cost in a debug build, which is also what G9 would find
    /// again on its own (the corpus keeps that input).
    #[test]
    fn a_deep_scale_does_not_make_a_row_expensive() {
        use std::time::Instant;
        let step = dec(".2056e-4424");
        let pf = parse_format(b"%A").expect("format parses");
        let start = Instant::now();
        let mut v = Dec::zero(false);
        let mut rows: Vec<Vec<u8>> = Vec::new();
        // one `HexCtx` for the run, as `SeqText` holds one: the point is that the limbs
        // carry from one value to the next
        let mut hex = HexCtx::new();
        for _ in 0..=2000 {
            rows.push(pf.fmt.render_with(&Num::Dec(v.clone()), &mut hex));
            v = v.add(&step);
        }
        let dt = start.elapsed();
        assert_eq!(rows.len(), 2001);
        // the first rows, byte for byte as the pinned GNU prints them; from the fourth
        // row on the last nibble parts way, which is NOTES.md "Known differences from
        // GNU" 1 (GNU rounds the operand to a `long double`, the port keeps the decimal
        // operand exact) — as it did before this test existed.
        assert_eq!(rows[0], b"0X0P+0");
        assert_eq!(rows[1], b"0XB.6074A86D35B4446P-14702");
        assert_eq!(rows[2], b"0XB.6074A86D35B4446P-14701");
        assert!(
            dt < std::time::Duration::from_secs(3),
            "2001 rows of %A at scale 4428 took {dt:?}"
        );
    }

    /// `first_nibble` is the count that replaced the walk, so it is checked against the
    /// definition and not against a table of numbers: for the fraction `digits ÷ 10^scale`
    /// it must return the first exponent with `digits × 16^j ≥ 10^scale`, which is the
    /// position of the first hexadecimal digit that is not a zero. Both sides are built with
    /// `Dec`'s own decimal arithmetic, so nothing here shares code with the limb comparison
    /// under test — including its off-by-one, which the second assertion is for.
    #[test]
    fn the_first_non_zero_nibble_is_counted_exactly() {
        let cases: &[(&[u8], usize)] = &[
            (&[5], 1),                  // 0.5: the shortest case there is
            (&[1], 1),                  // 0.1: endless in binary
            (&[1, 2, 5], 3),            // 0.125: exact, and its first digit is at the point
            (&[2], 3),                  // 0.002: two zero nibbles first
            (&[9, 9, 9], 3),            // just under 1
            (&[1], 4),                  // 0.0001
            (&[0, 0, 0, 5, 2, 6], 448), // find 6's shape
            (&[2, 0, 5, 6], 4428),      // find 7's
            (&[1, 7], 4000),            // two digits, four thousand places down
        ];
        for (digits, scale) in cases {
            let mut den_digits = vec![1u8];
            den_digits.resize(scale + 1, 0);
            let j = first_nibble(&limbs_of(digits), &limbs_of(&den_digits));
            let mut den = Dec::from_parts(false, vec![1], 0);
            den.mul_pow(10, *scale);
            let reaches = |e: usize| {
                let mut num = Dec::from_parts(false, digits.to_vec(), 0);
                num.mul_pow(16, e);
                num.cmp_abs(&den) != Ordering::Less
            };
            assert!(j >= 1, "0.{digits:?} over 10^{scale}: j must be at least 1");
            assert!(
                reaches(j),
                "j = {j} for 0.{digits:?} over 10^{scale} does not reach the denominator"
            );
            assert!(
                j == 1 || !reaches(j - 1),
                "j = {j} for 0.{digits:?} over 10^{scale}: {j}-1 reaches it too"
            );
        }
    }

    /// The three bits under the guard bit are sticky. A `%a` field ends at a *bit*, not at
    /// a nibble — the glibc shape puts the value's top bit at bit 3 of the first nibble,
    /// and at `%.0a` of a number like 35 (`0x2.3`) the guard nibble is `0xc`: half=1 and
    /// three more ones under it. Taking the guard on its own read that as an exact tie,
    /// and ties go to even, so the answer came out `0x8p+2` (32) where glibc gives
    /// `0x9p+2` (36). Every expectation here is the pinned GNU's, as it is in the golden
    /// cases `seq-f-a-rounds-under-the-guard-bit`, `-wide` and `-hex`.
    #[test]
    fn the_bits_under_the_guard_bit_are_sticky() {
        let cases: &[(&str, &str, &[u8])] = &[
            // 32…48 at one nibble: v/4 rounded half-to-even
            ("%.0a", "32", b"0x8p+2"), // exact
            ("%.0a", "33", b"0x8p+2"), // 8.25 down
            ("%.0a", "34", b"0x8p+2"), // 8.5, a tie, to even
            ("%.0a", "35", b"0x9p+2"), // 8.75 up: the find
            ("%.0a", "38", b"0xap+2"), // 9.5, a tie, to even
            ("%.0a", "43", b"0xbp+2"), // 10.75 up: the find again
            ("%.0a", "46", b"0xcp+2"), // 11.5, a tie, to even
            ("%.0a", "47", b"0xcp+2"), // 11.75 up
            // ten-bit values at two nibbles: v ÷ 2^7, rounded half-to-even
            ("%.1a", "1023", b"0x1.0p+10"),
            ("%.1a", "1028", b"0x8.0p+7"), // the dropped nibble is exactly half; 0 is even
            ("%.1a", "1029", b"0x8.1p+7"), // …and one bit more, so it rounds up
            ("%.1a", "1030", b"0x8.1p+7"),
            // a hexadecimal operand whose every dropped bit is set: the rounding carries out
            // of the field, and the exponent moves, as it does for glibc
            ("%.1a", "0x1.ffffp0", b"0x1.0p+1"),
            ("%.2a", "0x1.ffffp0", b"0x1.00p+1"),
            ("%.3a", "0x1.ffffp0", b"0x1.000p+1"),
        ];
        for (spec, value, want) in cases {
            assert_eq!(&render(spec, &f(value))[..], *want, "{spec} of {value}");
        }
    }

    /// The state is a cache of the exact value, so stepping it along a sequence must answer
    /// the same bytes as folding each value from its decimal digits again. Deep scales,
    /// hexadecimal operands stepped up and down, runs that cross zero: every row is rendered
    /// twice, through one state and through a fresh `HexCtx::new()` conversion.
    #[test]
    fn a_stepped_run_agrees_with_a_fresh_conversion() {
        for (start, step_txt, rows, fmt) in [
            ("0", ".2056e-4424", 30, "%A"),
            ("0x8p-16382", "0x8p-16382", 30, "%A"),
            ("0x1p-100", "0x1p-100", 60, "%a"),
            ("-0x8p-16382", "-0x8p-16382", 20, "%a"),
            ("18446744073709551617", "-1", 12, "%a"),
        ] {
            let pf = parse_format(fmt.as_bytes()).expect("format parses");
            let step = dec(step_txt);
            let how = format!("{fmt} of {start} + {step_txt}");
            let mut hex = HexCtx::new();
            let mut v = dec(start);
            for i in 0..rows {
                let got = pf.fmt.render_with(&Num::Dec(v.clone()), &mut hex);
                let want = pf.fmt.render(&Num::Dec(v.clone()));
                assert_eq!(got, want, "{how}, row {i} of {rows}");
                v = v.add(&step);
            }
        }
    }

    /// The same invariant on the shape where it was at risk: a run that **crosses zero**.
    /// The state holds absolute values and takes its direction from whether they rise or
    /// fall, and a value that has crossed keeps moving the same way in signed terms while
    /// its absolute value first falls (0.3 → −0.2) and only then rises — so a step larger
    /// than the value it is stepping cannot be applied to an absolute fraction without
    /// underflowing it. Found in review, not by the fuzzer or the sweep, because nothing in
    /// either crossed zero through `%a`.
    #[test]
    fn stepping_across_zero_never_changes_an_answer() {
        for (start, step_txt, rows, fmt) in [
            ("1.3", "-0.5", 8, "%a"), // the three vectors from the review
            ("0.7", "-0.25", 8, "%a"),
            ("-1.3", "0.5", 8, "%A"),
            ("0.6", "-0.2", 7, "%a"), // a run that lands exactly on zero
            ("0.3", "-0.5", 6, "%a"), // a step larger than the value it steps
            ("0.25", "-0.375", 6, "%.3a"),
            ("-0.3", "0.5", 6, "%A"),
            ("-0.25", "0.375", 6, "%a"),
            ("1", "-1.5", 6, "%a"),
            ("-1", "1.5", 6, "%.20A"),
            ("0x1.8", "-0x2.8", 6, "%a"),
        ] {
            let pf = parse_format(fmt.as_bytes()).expect("format parses");
            let step = dec(step_txt);
            let how = format!("{fmt} of {start} + {step_txt}");
            let mut hex = HexCtx::new();
            let mut v = dec(start);
            for i in 0..rows {
                let got = pf.fmt.render_with(&Num::Dec(v.clone()), &mut hex);
                let want = pf.fmt.render(&Num::Dec(v.clone()));
                assert_eq!(got, want, "{how}: row {i} of {rows}");
                v = v.add(&step);
            }
        }
    }

    /// The other half of the invariant: the state must actually *be* carried along a run.
    /// A check that fails every row prints the right bytes — it just folds each value from
    /// its digits again, which is the cost that finding 8 is about. So count the folds:
    /// a sequence of one increment and one scale re-folds once, for its first value.
    #[test]
    fn a_sequence_continues_the_state() {
        for (start, step_txt, rows, fmt) in [
            ("0x8p-16382", "0x8p-16382", 200, "%A"),
            ("0", ".2056e-4424", 200, "%A"),
            ("1", "0.5", 200, "%a"),
            ("18446744073709551617", "-1", 200, "%.20A"),
            ("-0x1p-1000", "-0x1p-1000", 200, "%a"),
        ] {
            let pf = parse_format(fmt.as_bytes()).expect("format parses");
            let step = dec(step_txt);
            let how = format!("{fmt} of {start} + {step_txt}");
            let mut hex = HexCtx::new();
            let mut v = dec(start);
            for _ in 0..rows {
                pf.fmt.render_with(&Num::Dec(v.clone()), &mut hex);
                v = v.add(&step);
            }
            assert_eq!(
                hex.re_seeded, 1,
                "{how}: folded {}/{} times",
                hex.re_seeded, rows
            );
        }
    }

    /// A caller that is *not* a sequence — jumps, repeats, turns around — goes through
    /// [`HexCtx::load`], which decides from the decimals. Every one of these must be the
    /// same answer as a conversion that never shared any state.
    #[test]
    fn a_caller_that_jumps_re_seeds() {
        let pf = parse_format(b"%A").expect("format parses");
        let jumps = [
            "0x1p-100",
            "0.5",
            "0x1p-100",
            "-0.25",
            "18446744073709551617",
            "0.2056e-4424",
            "1",
            "1",
            "0",
            "-0",
        ];
        let mut hex = HexCtx::new();
        for text in jumps {
            let v = dec(text);
            assert_eq!(
                pf.fmt.render_with(&Num::Dec(v.clone()), &mut hex),
                pf.fmt.render(&Num::Dec(v.clone())),
                "jump to {text}"
            );
        }
    }

    #[test]
    fn literals_around_the_directive() {
        let pf = parse_format(b"x%gy").expect("parses");
        assert_eq!(pf.prefix, b"x");
        assert_eq!(pf.suffix, b"y");
        let pf = parse_format(b"%g%%g").expect("parses");
        assert_eq!(pf.suffix, b"%g");
    }

    #[test]
    fn format_errors_are_gnu_s() {
        let e = |s: &str| match parse_format(s.as_bytes()) {
            Err(FmtError::BadFormat(m)) => Some(m),
            // a too-large width or precision is not a format error (see
            // `field_sizes_are_capped_where_printf_is`) — it prints nothing
            Ok(_) => None,
        };
        let q = |s: &str| format!("\u{2018}{s}\u{2019}");
        assert_eq!(
            e("%d").as_deref(),
            Some(&*format!("format {} has unknown %d directive", q("%d")))
        );
        assert_eq!(
            e("%*g").as_deref(),
            Some(&*format!("format {} has unknown %* directive", q("%*g")))
        );
        assert_eq!(
            e("x").as_deref(),
            Some(&*format!("format {} has no % directive", q("x")))
        );
        assert_eq!(
            e("%%g").as_deref(),
            Some(&*format!("format {} has no % directive", q("%%g")))
        );
        assert_eq!(
            e("%").as_deref(),
            Some(&*format!("format {} ends in %", q("%")))
        );
        assert_eq!(
            e("%-").as_deref(),
            Some(&*format!("format {} ends in %", q("%-")))
        );
        assert_eq!(
            e("%.5").as_deref(),
            Some(&*format!("format {} ends in %", q("%.5")))
        );
        assert_eq!(
            e("%%%").as_deref(),
            Some(&*format!("format {} ends in %", q("%%%")))
        );
        assert_eq!(
            e("%%g%").as_deref(),
            Some(&*format!("format {} ends in %", q("%%g%")))
        );
        assert_eq!(
            e("%g%").as_deref(),
            Some(&*format!("format {} has too many % directives", q("%g%")))
        );
        assert_eq!(
            e("%g%c").as_deref(),
            Some(&*format!("format {} has too many % directives", q("%g%c")))
        );
        assert_eq!(
            e("%c%g").as_deref(),
            Some(&*format!("format {} has unknown %c directive", q("%c%g")))
        );
        assert_eq!(
            e("%#%").as_deref(),
            Some(&*format!("format {} has unknown %% directive", q("%#%")))
        );
        assert_eq!(e("%.9999999999999999999a"), None);
        // Past any machine integer the digit counter saturates rather than overflows (the
        // fuzzer found `%554140541405414101101` panicking), and the report is still GNU's:
        // the digits are a width, and what follows them decides which error it is.
        assert_eq!(
            e("%554140541405414101101").as_deref(),
            Some(&*format!(
                "format {} ends in %",
                q("%554140541405414101101")
            ))
        );
        assert_eq!(
            e("%554140541405414101101d").as_deref(),
            Some(&*format!(
                "format {} has unknown %d directive",
                q("%554140541405414101101d")
            ))
        );
        assert_eq!(e("%99999999999999999999f"), None);
    }

    #[test]
    fn field_sizes_are_capped_where_printf_is() {
        // GNU 9.4 prints up to INT_MAX; above it the *write* fails (EOVERFLOW), which is
        // not a format error: `seq -f '%.2147483648f' x 3` reports the bad operand first.
        let ok = parse_format(b"%.2147483647f").expect("parses");
        assert!(!ok.fmt.too_large());
        for s in [
            &b"%.2147483648f"[..],
            &b"%2147483648g"[..],
            &b"%.9999999999999999999a"[..],
            // past any machine integer: the digit counter saturates rather than overflowing
            // (the fuzzer found `%554140541405414101101` panicking), and the answer is
            // still GNU's — a write error at print time
            &b"%99999999999999999999f"[..],
            &b"%.99999999999999999999f"[..],
            &b"%9999999999999999999999999999g"[..],
            &b"%.9999999999999999999999999999e"[..],
        ] {
            let pf = parse_format(s).expect("a valid specification");
            assert!(pf.fmt.too_large(), "{s:?}");
        }
        assert!(!parse_format(b"%1000000g").expect("parses").fmt.too_large());
    }

    /// A field the process cannot hold is an answer, not an abort. The row route builds one
    /// buffer per value (`run::Fmt::row`), and both of the sizes that fill it are arguments:
    /// at [`MAX_PRINTF_FIELD`] the request is 2 GiB — which is the review's
    /// `-f %.2147483646f 1 1 --sql "SELECT length(line)"`. Rust's allocator does not fail,
    /// it aborts the process (a core dump, status 134), so the builder reserves and says `no`.
    ///
    /// The sizes here are past any valid format, because a reservation that turned on the
    /// machine's free memory would make this test turn on the machine too; `ulimit -v` puts a
    /// real format on the same path, and what the run makes of a `no` is
    /// `run::tests::a_row_that_cannot_be_reserved_stops_the_rows_and_marks_the_run`.
    #[test]
    fn a_field_that_cannot_be_reserved_is_an_answer_not_an_abort() {
        let one = Num::Dec(dec("1"));
        let f = FloatFmt {
            variant: Variant::Decimal,
            upper: false,
            force_decimal: false,
            width: 0,
            sign: Sign::None,
            align: Align::Left,
            precision: Some(usize::MAX),
        };
        // The zeros a precision asks for are a count in `Body`, so this is the reservation of
        // them — `try_into_vec`, before a byte of the fill exists.
        assert_eq!(
            f.try_render_with(&one, &mut HexCtx::new()),
            Err(Exhausted),
            "a precision's fill"
        );
        // The zeros a width asks for are the second buffer: sign, digits, pad.
        let wide = FloatFmt {
            width: usize::MAX,
            align: Align::RightZero,
            ..f.clone()
        };
        assert_eq!(
            wide.try_render_with(&one, &mut HexCtx::new()),
            Err(Exhausted),
            "a width's padding"
        );
        // And the buffers a prefix or a suffix add around a field are reserved for the same
        // reason — `out` can arrive with exactly the field's capacity (`Body`'s buffer is
        // handed straight back when no padding is needed), so appending is growth. A prefix
        // or suffix big enough to fail on its own is not one an argument can spell (Linux
        // caps an argv string far below a field of 2 GiB), so what is checked here is that
        // the reserved path still produces the joined text.
        let pf = ParsedFormat {
            prefix: b"x".to_vec(),
            fmt: FloatFmt {
                precision: Some(5),
                ..f.clone()
            },
            suffix: b"y".to_vec(),
        };
        assert_eq!(
            pf.try_render_with(&one, &mut HexCtx::new()).expect("fits"),
            b"x1.00000y"
        );
        // What does fit is still printed exactly: the reservation refuses nothing that fits.
        let small = FloatFmt {
            precision: Some(40),
            ..f
        };
        assert_eq!(
            small
                .try_render_with(&one, &mut HexCtx::new())
                .expect("fits"),
            b"1.0000000000000000000000000000000000000000"
        );
    }

    /// The suffix branch extends the field's own buffer, and `Vec::try_reserve_exact(n)` takes
    /// the **additional** capacity beyond `len()` — so it asks for `suffix.len()`, not for
    /// `out.len() + suffix.len()`. The 0.1.2 line asked for the latter, which is the field a
    /// second time: measured on that tip, `(ulimit -v 1500000; seq -f '%.600000000fX' 1 1
    /// --sql "SELECT length(line)")` answered `seq: memory exhausted` with status 1 although
    /// one 600 MB buffer fits, while the prefix form `X%.600000000f` — two buffers of the same
    /// total, and a correct reservation — printed `600000003` with status 0.
    ///
    /// Asserted on the capacity the row's buffer ends with, so the field is 100 KB rather than
    /// 600 MB: the mistake is arithmetic, not size, and `2 * len + 1` is what this catches. A
    /// suffix big enough to fail its own reservation is not one an argument can spell (see the
    /// test above), so the refusal arm stays with the paths that do reach it.
    #[test]
    fn a_suffix_does_not_ask_for_the_field_twice() {
        let one = Num::Dec(dec("1"));
        let alone = parse_format(b"%.100000f")
            .expect("a valid specification")
            .try_render_with(&one, &mut HexCtx::new())
            .expect("100 KB of digits fits any test process");
        assert_eq!(alone.len(), 100_002, "\"1.\" plus the requested digits");
        let row = parse_format(b"%.100000fX")
            .expect("a valid specification")
            .try_render_with(&one, &mut HexCtx::new())
            .expect("one more byte does not need a second field");
        assert_eq!(row.len(), alone.len() + 1);
        assert_eq!(&row[..alone.len()], &alone[..], "the field is unchanged");
        assert_eq!(&row[row.len() - 1..], b"X");
        assert!(
            row.capacity() < 2 * alone.len(),
            "the suffix asked for another field: capacity {} for a {} byte row",
            row.capacity(),
            row.len()
        );
        // The same row through the prefix path builds a second buffer of the whole field and
        // is unchanged by this — the bug was one branch, not the join.
        let both = parse_format(b"X%.100000fY")
            .expect("a valid specification")
            .try_render_with(&one, &mut HexCtx::new())
            .expect("fits");
        assert_eq!(both.len(), alone.len() + 2);
        assert_eq!(&both[..1], b"X");
        assert_eq!(&both[1..alone.len() + 1], &alone[..]);
        assert_eq!(&both[both.len() - 1..], b"Y");
    }
}
