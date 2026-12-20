// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// upstream: src/uu/stat/src/stat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69

//! The format engine: `-c`/`--printf` format strings, their tokens, and printing a value
//! with the printf-style flags/width/precision GNU applies.
//!
//! upstream: vendor/uutils-coreutils/src/uu/stat/src/stat.rs @ dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! (the item comments below name each one). The GNU side is coreutils 9.4 `src/stat.c`
//! (`format_code_offset`, `print_it`, `make_format`, `out_*`, `out_epoch_sec`), read at
//! the reference tree; where the two disagree the measurements in
//! `UPSTREAM.md` decide.

use gvnix_applet_api::prelude::*;
use std::io::Write;

/// upstream: `struct Flags` (stat.rs) — verbatim.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub alter: bool,
    pub zero: bool,
    pub left: bool,
    pub space: bool,
    pub sign: bool,
    pub group: bool,
    /// `%Hd`/`%Hr`: the major number.
    pub major: bool,
    /// `%Ld`/`%Lr`: the minor number.
    pub minor: bool,
}

/// upstream: `enum Precision` (stat.rs) — verbatim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precision {
    NotSpecified,
    NoNumber,
    Number(usize),
}

/// upstream: `enum Token` (stat.rs), with the literal kept as one byte: gvnix scans the
/// format as bytes, as GNU does (`// gvnix:`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    /// A byte of the format, printed as it stands.
    Char(u8),
    /// A byte produced by a `\` escape (`--printf`).
    Byte(u8),
    Directive {
        flag: Flags,
        width: usize,
        precision: Precision,
        format: u8,
    },
}

/// The printf flags GNU scans (`static char const printf_flags[] = "'-+ #0I;`).
const PRINTF_FLAGS: &[u8] = b"'-+ #0I";

/// A directive this gvnix does not know, and where it sat in the format (byte indices).
///
/// upstream: `struct DirectiveError` (stat.rs), without the terminal caret rendering
/// (`// gvnix:` the core writes diagnostics itself).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectiveError {
    /// The directive as written, from its `%` (the bytes of the format).
    pub directive: Vec<u8>,
    pub start: usize,
    pub end: usize,
}

/// What a directive renders.
///
/// upstream: `enum OutputType` (stat.rs). `// gvnix:` `Str`/`OsStr` became one byte string:
/// rows hold `Str` or `Bytes` and a path is never lossy-converted.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Bytes(Vec<u8>),
    Integer(i64),
    Unsigned(u64),
    UnsignedHex(u64),
    UnsignedOct(u32),
    /// Seconds and nanoseconds of a time.
    Timestamp(i64, u32),
    Unknown,
}

/// The flags a conversion really allows (`make_format`'s `allowed_flags`, GNU stat.c
/// 684-712): anything else in the directive prefix is dropped, so `%+d` gets no sign and
/// `%010s` pads with spaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conv {
    /// `out_string`: only `-`.
    String,
    /// `out_uint`: `'`, `-`, `0`.
    UInt,
    /// `out_int`: `'`, `-`, `+`, ` `, `0`.
    Int,
    /// `out_uint_o`: `-`, `#`, `0`.
    Oct,
    /// `out_uint_x`: `-`, `#`, `0`.
    Hex,
    /// `out_epoch_sec`: the seconds part is an `out_int`.
    Sec,
}

impl Conv {
    /// Keep the flags this conversion allows (GNU's `make_format`).
    fn allowed(self, f: Flags) -> Flags {
        Flags {
            alter: f.alter && matches!(self, Conv::Oct | Conv::Hex),
            zero: f.zero
                && matches!(
                    self,
                    Conv::UInt | Conv::Int | Conv::Oct | Conv::Hex | Conv::Sec
                ),
            left: f.left,
            space: f.space && matches!(self, Conv::Int | Conv::Sec),
            sign: f.sign && matches!(self, Conv::Int | Conv::Sec),
            // `// gvnix:` the `'` flag is allowed by `out_uint`/`out_int`, and does nothing
            // in the C locale (see `group_num`).
            group: f.group && matches!(self, Conv::UInt | Conv::Int),
            major: f.major,
            minor: f.minor,
        }
    }
}

/// Split a format into tokens, up to the first directive this gvnix cannot parse.
///
/// `trailing_newline` is whether the format came from `-c`/`--format` (GNU's
/// `trailing_delim`, stat.c:240,1912): exactly one newline follows the format, however the
/// format itself ends.
///
/// upstream: `Stater::generate_tokens`/`handle_percent_case`/`process_flags` (stat.rs),
/// byte-based; the `H`/`L` modifier follows GNU (`print_it`, 1160-1189).
pub fn generate_tokens(
    format: &[u8],
    use_printf: bool,
    file_mode: bool,
    trailing_newline: bool,
) -> (Vec<Token>, Option<DirectiveError>) {
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < format.len() {
        match format[i] {
            b'%' => {
                // `n` counts the flag/width/precision bytes after the `%`; the conversion
                // character is at `i + 1 + n` (GNU's `format_code_offset` returns `n + 1`).
                let n = format_code_offset(format, i);
                let code = format.get(i + 1 + n).copied();
                match code {
                    // GNU: `case '\0':` and `case '%':` — a lone `%` prints a `%`; a `%`
                    // with flags/width/precision before it is the invalid directive.
                    None | Some(b'%') => {
                        if n > 0 {
                            let end = (i + 2 + n).min(format.len());
                            return (
                                tokens,
                                Some(DirectiveError {
                                    directive: format[i..end].to_vec(),
                                    start: i,
                                    end,
                                }),
                            );
                        }
                        tokens.push(Token::Char(b'%'));
                        i += if code == Some(b'%') { 2 } else { 1 };
                        continue;
                    }
                    Some(c @ (b'H' | b'L')) if file_mode => {
                        let next = format.get(i + 2 + n).copied();
                        if matches!(next, Some(b'd') | Some(b'r')) {
                            let (mut flag, width, precision) =
                                split_prefix(&format[i + 1..i + 1 + n]);
                            // upstream: `Stater::process_flags` leaves `%Hd`/`%Lr` in the
                            // flags; GNU carries `mod` to the conversion.
                            flag.major = c == b'H';
                            flag.minor = c == b'L';
                            tokens.push(Token::Directive {
                                flag,
                                width,
                                precision,
                                format: next.unwrap_or(b'd'),
                            });
                            i += n + 3;
                            continue;
                        }
                        // GNU falls back to treating `H`/`L` as the conversion itself.
                    }
                    _ => {}
                }
                let (flag, width, precision) = split_prefix(&format[i + 1..i + 1 + n]);
                tokens.push(Token::Directive {
                    flag,
                    width,
                    precision,
                    format: code.unwrap_or(b'%'),
                });
                i += n + 2;
                continue;
            }
            b'\\' if use_printf => {
                i += 1;
                match format.get(i) {
                    None => {
                        // GNU: `warning: backslash at end of format` then a `\`.
                        tokens.push(Token::Char(b'\\'));
                        continue;
                    }
                    Some(c) => {
                        i += 1;
                        match c {
                            b'a' => tokens.push(Token::Byte(0x07)),
                            b'b' => tokens.push(Token::Byte(0x08)),
                            b'f' => tokens.push(Token::Byte(0x0c)),
                            b'n' => tokens.push(Token::Byte(0x0a)),
                            b'r' => tokens.push(Token::Byte(0x0d)),
                            b't' => tokens.push(Token::Byte(0x09)),
                            b'v' => tokens.push(Token::Byte(0x0b)),
                            b'e' => tokens.push(Token::Byte(0x1b)),
                            b'\\' => tokens.push(Token::Byte(b'\\')),
                            b'"' => tokens.push(Token::Byte(b'"')),
                            b'\'' => tokens.push(Token::Byte(b'\'')),
                            c @ b'0'..=b'7' => {
                                // GNU takes the first octal digit and up to two more
                                // (`stat.c:1198-1207`). upstream: the octal escape of
                                // `handle_escape_sequences`, accumulating in a wider type as
                                // upstream does (the low byte of `\400` is what GNU prints).
                                let mut value = u32::from(c - b'0');
                                let mut count = 1;
                                while i < format.len() && count < 3 {
                                    match oct_digit(format[i]) {
                                        Some(d) => {
                                            value = value * 8 + d;
                                            i += 1;
                                            count += 1;
                                        }
                                        None => break,
                                    }
                                }
                                tokens.push(Token::Byte(value as u8));
                            }
                            b'x' => {
                                let mut value = 0u32;
                                let mut count = 0;
                                while i < format.len() && count < 2 {
                                    match hex_digit(format[i]) {
                                        Some(d) => {
                                            value = value * 16 + d;
                                            i += 1;
                                            count += 1;
                                        }
                                        None => break,
                                    }
                                }
                                // GNU takes a hex escape only when a hex digit follows
                                // (`stat.c:1216-1241`); with none, `\x` is the ordinary
                                // escape of the character `x` (which also warns).
                                tokens.push(if count == 0 {
                                    Token::Byte(b'x')
                                } else {
                                    Token::Byte(value as u8)
                                });
                            }
                            // upstream: `default: print_esc_char (*b)`, which warns and
                            // prints the character itself.
                            other => tokens.push(Token::Byte(*other)),
                        }
                        continue;
                    }
                }
            }
            other => tokens.push(Token::Char(other)),
        }
        i += 1;
    }
    // GNU: `fputs (trailing_delim, stdout)` after the format — always exactly one newline
    // for `-c` (even after a format that ends in one: `stat -c $'%n\n' f` prints two),
    // none for `--printf`, none for the built-in formats (which end in one themselves).
    // upstream appends a newline only when the format does not end with one
    // (`// gvnix:` see UPSTREAM.md "Upstream bugs found").
    if trailing_newline {
        tokens.push(Token::Char(b'\n'));
    }
    (tokens, None)
}

/// `format_code_offset` (GNU stat.c 1112-1123): the length of the directive prefix from
/// the `%`, not counting the conversion character.
fn format_code_offset(format: &[u8], at: usize) -> usize {
    let rest = &format[at + 1..];
    let mut n = 0usize;
    while n < rest.len() && PRINTF_FLAGS.contains(&rest[n]) {
        n += 1;
    }
    while n < rest.len() && rest[n].is_ascii_digit() {
        n += 1;
    }
    if n < rest.len() && rest[n] == b'.' {
        n += 1;
        while n < rest.len() && rest[n].is_ascii_digit() {
            n += 1;
        }
    }
    n
}

/// The flags, width and precision of a directive prefix — the same spans as
/// [`format_code_offset`].
///
/// upstream: `Stater::process_flags` + `handle_percent_case`'s width/precision scan.
fn split_prefix(prefix: &[u8]) -> (Flags, usize, Precision) {
    let mut flag = Flags::default();
    let mut i = 0usize;
    while i < prefix.len() && PRINTF_FLAGS.contains(&prefix[i]) {
        match prefix[i] {
            b'#' => flag.alter = true,
            b'0' => flag.zero = true,
            b'-' => flag.left = true,
            b' ' => flag.space = true,
            // upstream: `'I'` means a space (GNU's undocumented flag; `stat -c "%I5s"`
            // prints "    0").
            b'I' => flag.space = true,
            b'+' => flag.sign = true,
            b'\'' => flag.group = true,
            _ => {}
        }
        i += 1;
    }
    let mut width = 0usize;
    while i < prefix.len() && prefix[i].is_ascii_digit() {
        width = width
            .saturating_mul(10)
            .saturating_add(usize::from(prefix[i] - b'0'));
        i += 1;
    }
    let mut precision = Precision::NotSpecified;
    if i < prefix.len() && prefix[i] == b'.' {
        i += 1;
        let mut p = 0usize;
        let mut any = false;
        while i < prefix.len() && prefix[i].is_ascii_digit() {
            p = p
                .saturating_mul(10)
                .saturating_add(usize::from(prefix[i] - b'0'));
            i += 1;
            any = true;
        }
        precision = if any {
            Precision::Number(p)
        } else {
            Precision::NoNumber
        };
    }
    (flag, width, precision)
}

/// upstream: `pad_and_print`/`write_padded_bytes`/`write_padding` (stat.rs), writing to any
/// `W: Write` instead of stdout (`// gvnix:`).
fn pad_and_write<W: Write>(
    w: &mut W,
    result: &[u8],
    left: bool,
    width: usize,
    padding: u8,
) -> std::io::Result<()> {
    let need = width.saturating_sub(display_cols(result));
    if left {
        w.write_all(result)?;
        write_repeat(w, padding, need)
    } else {
        write_repeat(w, padding, need)?;
        w.write_all(result)
    }
}

/// `// gvnix:` padding is counted in display columns, not bytes, so a `%N` name with
/// multibyte characters is aligned as GNU's printf aligns it in a UTF-8 locale.
fn display_cols(b: &[u8]) -> usize {
    gnu::mbswidth(b)
}

fn oct_digit(b: u8) -> Option<u32> {
    if b.is_ascii_digit() && b <= b'7' {
        Some(u32::from(b - b'0'))
    } else {
        None
    }
}

fn hex_digit(b: u8) -> Option<u32> {
    match b {
        b'0'..=b'9' => Some(u32::from(b - b'0')),
        b'a'..=b'f' => Some(u32::from(b - b'a') + 10),
        b'A'..=b'F' => Some(u32::from(b - b'A') + 10),
        _ => None,
    }
}

/// `// gvnix:` the padding is written in blocks instead of built into a string: a width of
/// two billion is an argument, not a reason to allocate two GiB (G9, G10).
fn write_repeat<W: Write>(w: &mut W, b: u8, n: usize) -> std::io::Result<()> {
    const BLOCK: usize = 8 * 1024;
    let fill = [b; BLOCK];
    let mut left = n;
    while left > 0 {
        let k = left.min(BLOCK);
        w.write_all(&fill[..k])?;
        left -= k;
    }
    Ok(())
}

/// glibc's `read_int`, which parses a printf width or precision, stops above `INT_MAX`
/// and the conversion then writes nothing at all. Measured with GNU 9.4:
/// `stat -c 'x%2147483648n y' f` → `x y`, `stat -c '[%2147483648i]' f` → `[]`, while
/// `%2147483647n` pads to that width (2 GiB of spaces, streamed). `Out::Unknown`'s `?` is
/// written by `stat` itself, not by printf, so it is not affected: `%2147483648q` → `?`.
const MAX_PRINTF_NUMBER: usize = i32::MAX as usize;

/// upstream: `print_it` + the `print_*` family (stat.rs), taking a `Write` (`// gvnix:`).
pub fn print_out<W: Write>(
    w: &mut W,
    out: &Out,
    flag: Flags,
    width: usize,
    precision: Precision,
    conv: Conv,
) -> std::io::Result<()> {
    let flag = conv.allowed(flag);
    match out {
        // A directive this gvnix does not know is answered before the range check below:
        // GNU writes `?` itself, whatever the width said.
        Out::Unknown => w.write_all(b"?"),
        _ if width > MAX_PRINTF_NUMBER
            || matches!(precision, Precision::Number(p) if p > MAX_PRINTF_NUMBER) =>
        {
            Ok(()) // glibc's `read_int` overflow: the conversion writes nothing
        }
        Out::Bytes(b) => {
            let b: &[u8] = match precision {
                // upstream: `write_padded_bytes` cuts a string at `precision` bytes.
                Precision::Number(p) => b.get(..p).unwrap_or(b),
                _ => b,
            };
            pad_and_write(w, b, flag.left, width, b' ')
        }
        Out::Integer(n) => {
            let (sign, digits) = numeric(*n, false, flag);
            pad_number(w, &sign, &digits, precision, flag, width)
        }
        Out::Unsigned(n) => {
            let (sign, digits) = numeric(*n as i64, true, flag);
            pad_number(w, &sign, &digits, precision, flag, width)
        }
        Out::UnsignedOct(n) => pad_number(
            w,
            if flag.alter { "0" } else { "" },
            &format!("{n:o}"),
            precision,
            flag,
            width,
        ),
        Out::UnsignedHex(n) => pad_number(
            w,
            if flag.alter { "0x" } else { "" },
            &format!("{n:x}"),
            precision,
            flag,
            width,
        ),
        Out::Timestamp(sec, nsec) => {
            let (text, zeros) = epoch_sec_text(*sec, *nsec, precision, flag);
            pad_seconds(w, &text, zeros, flag, width)
        }
    }
}

/// printf's `[flags][width][.precision]` for an integer: the precision is a minimum digit
/// count (C99 7.21.6.1: "the digits … as many as the precision … a precision 0 with a
/// value 0 prints nothing"), the field is filled to `width`, and the `0` flag fills after
/// the sign or the `#` prefix — but a precision makes the `0` flag do nothing
/// (`printf(3)`: "if the 0 and - flags are both present, the 0 flag is ignored … a precision
/// overrides the 0 flag for d,i,o,u,x,X"). Measured with GNU 9.4 on a file `f` (device
/// 66309, a regular file's major number 0):
///   stat -c '[%08.3D] [%08.6D] [%.0t] [%#020.5D]' f
///   → [   10305] [  010305] [] [             0x10305]
fn pad_number<W: Write>(
    w: &mut W,
    head: &str,
    digits: &str,
    precision: Precision,
    flag: Flags,
    width: usize,
) -> std::io::Result<()> {
    let (min_digits, precision_given) = match precision {
        Precision::Number(p) => (p, true),
        // `%.d` is a precision of nothing, which C reads as 0: measured
        // `stat -c '[%.t]' f` → `[]` for a value of 0, `[%.D]` → the plain digits.
        Precision::NoNumber => (0, true),
        Precision::NotSpecified => (0, false),
    };
    let mut digits = digits;
    if precision_given && digits.chars().all(|c| c == '0') {
        digits = "";
    }
    let pad_digits = min_digits.saturating_sub(digits.len());
    let len = head.len() + pad_digits + digits.len();
    if flag.left {
        w.write_all(head.as_bytes())?;
        write_repeat(w, b'0', pad_digits)?;
        w.write_all(digits.as_bytes())?;
        write_repeat(w, b' ', width.saturating_sub(len))
    } else {
        // `determine_padding_char` (stat.rs): `0` pads unless `-` overrides it, and never
        // when a precision is given.
        if flag.zero && !precision_given {
            w.write_all(head.as_bytes())?;
            write_repeat(w, b'0', width.saturating_sub(len))?;
            w.write_all(digits.as_bytes())
        } else {
            write_repeat(w, b' ', width.saturating_sub(len))?;
            w.write_all(head.as_bytes())?;
            write_repeat(w, b'0', pad_digits)?;
            w.write_all(digits.as_bytes())
        }
    }
}

/// The same field for the seconds of a time, which `out_epoch_sec` prints as a floating
/// number: there the precision is the number of fractional digits (already rendered) and
/// the `0` flag pads the field after the sign. Measured with GNU 9.4 on a file dated
/// 1969-12-31 23:59:59.123456789: `stat -c '[%020.5Y] [%020Y] [%-20.5Y] [%20.5Y]' n`
/// → `[-0000000000000.87654] [-0000000000000000001] [-0.87654            ]
/// [            -0.87654]`.
fn pad_seconds<W: Write>(
    w: &mut W,
    text: &str,
    extra_zeros: usize,
    flag: Flags,
    width: usize,
) -> std::io::Result<()> {
    let (head, digits) = match text.strip_prefix(['-', '+', ' ']) {
        Some(rest) => (&text[..1], rest),
        None => ("", text),
    };
    let len = head.len() + digits.len() + extra_zeros;
    if flag.left {
        w.write_all(head.as_bytes())?;
        w.write_all(digits.as_bytes())?;
        write_repeat(w, b'0', extra_zeros)?;
        write_repeat(w, b' ', width.saturating_sub(len))
    } else if flag.zero {
        w.write_all(head.as_bytes())?;
        write_repeat(w, b'0', width.saturating_sub(len))?;
        w.write_all(digits.as_bytes())?;
        write_repeat(w, b'0', extra_zeros)
    } else {
        write_repeat(w, b' ', width.saturating_sub(len))?;
        w.write_all(head.as_bytes())?;
        w.write_all(digits.as_bytes())?;
        write_repeat(w, b'0', extra_zeros)
    }
}

/// upstream: `group_num` (stat.rs) — verbatim, but only used when the locale groups.
///
/// `// gvnix:` gvnix runs in the C/POSIX locale (`docs/02 §11.1`), where glibc's `%'`
/// grouping inserts nothing — measured: `stat -c "%'%i" f` prints the plain number. So the
/// `'` flag is accepted and has no effect; `group_num` is kept for a locale that groups.
#[allow(dead_code)]
fn group_num(s: &str) -> String {
    let is_negative = s.starts_with('-');
    if s.len() < 4 {
        return s.to_string();
    }
    let mut res = String::new();
    let digits = if is_negative {
        res.push('-');
        &s[1..]
    } else {
        s
    };
    let mut alone = (digits.len() - 1) % 3 + 1;
    res.push_str(&digits[..alone]);
    while alone != digits.len() {
        res.push(',');
        res.push_str(&digits[alone..alone + 3]);
        alone += 3;
    }
    res
}

fn sign_prefix(flag: Flags) -> &'static str {
    if flag.sign {
        "+"
    } else if flag.space {
        " "
    } else {
        ""
    }
}

/// The sign a numeric conversion prints, and its digits without any padding:
/// `out_int`/`out_uint` + printf's `%[flags][width][.precision]d`.
fn numeric(n: i64, unsigned: bool, flag: Flags) -> (String, String) {
    let mag = n.unsigned_abs().to_string();
    let digits = if flag.group { group_num(&mag) } else { mag };
    let sign = if n < 0 && !unsigned {
        String::from("-")
    } else {
        // `out_uint` allows `'-0` only: a `+` or a space is dropped, so `sign_prefix` is
        // empty there (`Conv::allowed`).
        sign_prefix(flag).to_string()
    };
    (sign, digits)
}

/// `out_epoch_sec` (GNU stat.c 727-828): the seconds of a time, with `.PRECISION`
/// fractional digits truncated (not rounded).
///
/// upstream: `format_timestamp`/`format_scaled_decimal` (stat.rs) round the fraction of a
/// time below the epoch the wrong way (`%.1X` of 1969-12-31 23:59:59.123456789 gives
/// `-0.9`); GNU truncates and gives `-0.8` (measured with
/// `cargo xtask gnu-run stat -- -c '%.1X %.3X %.9X' n`; see UPSTREAM.md "Upstream bugs
/// found"). This is GNU's arithmetic.
///
/// The text and, separately, the number of zeros a precision deeper than the nanoseconds a
/// file system reports asks for: `// gvnix:` those are counted, not built, so `%.2000000Y`
/// writes them instead of allocating a string of them.
pub fn epoch_sec_text(sec: i64, nsec: u32, precision: Precision, flag: Flags) -> (String, usize) {
    let p = match precision {
        Precision::NotSpecified => {
            let (sign, digits) = numeric(sec, false, flag);
            return (format!("{sign}{digits}"), 0);
        }
        Precision::NoNumber => 9,
        Precision::Number(p) => p,
    };
    let digits = p.min(9);
    let div = 10u32.pow(9 - digits as u32);
    let mut sec = sec;
    let mut frac = nsec / div;
    let mut minus_zero = false;
    if sec < 0 && nsec != 0 {
        // GNU: `stat.c:800-816` — the fraction is taken from the other side of the
        // second, and the seconds part moves up by one when anything is left.
        frac = 10u32.pow(digits as u32) - frac - u32::from(nsec % div != 0);
        sec += i64::from(frac != 0);
        minus_zero = sec == 0;
    }
    let whole = if minus_zero {
        // GNU's `out_minus_zero`: `-0` for a value between -1 and 0 (`stat.c:712`).
        String::from("-0")
    } else {
        let (sign, digits) = numeric(sec, false, flag);
        format!("{sign}{digits}")
    };
    let mut s = whole;
    let mut zeros = 0usize;
    if p > 0 {
        s.push('.');
        if digits > 0 {
            s.push_str(&format!("{frac:0>digits$}"));
        }
        // a precision deeper than the nanoseconds the file system reports: zeros
        zeros = p.saturating_sub(digits);
    }
    (s, zeros)
}

/// The warnings GNU's `--printf` writes while it reads a format: an unknown escape
/// (`print_esc_char`, stat.c:1092-1109 and 1241-1246) or a `\` at the end of it
/// (1225-1231). `-c` interprets no escapes, so it warns about none.
///
/// `// gvnix:` the value of an escape is decided while the format is tokenized; these
/// messages are collected separately so `run()` can write them before the record they
/// belong to. uutils warns from inside the tokenizer (`show_warning!`), which writes to the
/// process's stderr at the point the token is *parsed* — the same set of messages.
pub fn escape_warnings(format: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < format.len() {
        match format[i] {
            b'\\' => {
                i += 1;
                if i >= format.len() {
                    out.push("warning: backslash at end of format".to_string());
                    break;
                }
                let c = format[i];
                i += 1;
                match c {
                    b'a' | b'b' | b'f' | b'n' | b'r' | b't' | b'v' | b'e' | b'\\' | b'"'
                    | b'\'' => {}
                    b'0'..=b'7' => {
                        while i < format.len() && format[i].is_ascii_digit() && format[i] <= b'7' {
                            i += 1;
                        }
                    }
                    b'x' => {
                        let mut hex = 0usize;
                        while i < format.len() && hex < 2 && (format[i] as char).is_ascii_hexdigit()
                        {
                            i += 1;
                            hex += 1;
                        }
                        if hex == 0 {
                            // GNU: no hex digit follows, so the `x` itself is printed and
                            // `print_esc_char` warns (`stat.c:1216-1240`)
                            out.push("warning: unrecognized escape '\\x'".to_string());
                        }
                    }
                    other => {
                        out.push(format!(
                            "warning: unrecognized escape '\\{}'",
                            other as char
                        ));
                    }
                }
            }
            _ => i += 1,
        }
    }
    out
}

/// The default formats of GNU stat.c (`default_format`, 1661-1742) and the
/// `fmt_terse_*` strings (186-189).
///
/// `// gvnix:` the English of GNU's `_()` messages: the C locale gvnix runs in is the one
/// they describe. uutils builds the same strings from `translate!` (stat.rs 1449-1494).
pub fn default_format(show_fs: bool, terse: bool, device: bool) -> Vec<u8> {
    if show_fs {
        if terse {
            b"%n %i %l %t %s %S %b %f %a %c %d\n".to_vec()
        } else {
            concat!(
                "  File: \"%n\"\n",
                "    ID: %-8i Namelen: %-7l Type: %T\n",
                "Block size: %-10s Fundamental block size: %S\n",
                "Blocks: Total: %-10b Free: %-10f Available: %a\n",
                "Inodes: Total: %-10c Free: %d\n"
            )
            .as_bytes()
            .to_vec()
        }
    } else if terse {
        // GNU's `fmt_terse_selinux` adds ` %C`, which prints nothing where SELinux is
        // off: gvnix has no SELinux support (card §3).
        b"%n %s %b %f %u %g %D %i %h %t %T %X %Y %Z %W %o\n".to_vec()
    } else if device {
        concat!(
            "  File: %N\n",
            "  Size: %-10s\tBlocks: %-10b IO Block: %-6o %F\n",
            "Device: %Hd,%Ld\tInode: %-10i  Links: %-5h Device type: %Hr,%Lr\n",
            "Access: (%04a/%10.10A)  Uid: (%5u/%8U)   Gid: (%5g/%8G)\n",
            "Access: %x\nModify: %y\nChange: %z\n Birth: %w\n"
        )
        .as_bytes()
        .to_vec()
    } else {
        concat!(
            "  File: %N\n",
            "  Size: %-10s\tBlocks: %-10b IO Block: %-6o %F\n",
            "Device: %Hd,%Ld\tInode: %-10i  Links: %h\n",
            "Access: (%04a/%10.10A)  Uid: (%5u/%8U)   Gid: (%5g/%8G)\n",
            "Access: %x\nModify: %y\nChange: %z\n Birth: %w\n"
        )
        .as_bytes()
        .to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `generate_tokens` would hand `print_out` for a directive with that prefix,
    /// rendered to bytes.
    fn render(out: &Out, prefix: &str, conv: Conv) -> Vec<u8> {
        let (flag, width, precision) = split_prefix(prefix.as_bytes());
        let mut w = Vec::new();
        print_out(&mut w, out, flag, width, precision, conv).expect("a Vec always accepts bytes");
        w
    }

    /// Counts instead of keeping the bytes: a padding of `INT_MAX` is not worth storing.
    #[derive(Default)]
    struct Count(usize);

    impl std::io::Write for Count {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0 += b.len();
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// glibc's `read_int` stops counting above `INT_MAX` and the conversion then writes
    /// nothing. Measured with GNU 9.4 on a file `f`:
    ///   stat -c 'x%2147483648n y' f → `x y`     stat -c '[%2147483648i]' f → `[]`
    ///   stat -c '%2147483648s' f → the empty string, `%2147483647n` → 2147483647 spaces
    /// `?` for a directive stat does not know is written by stat itself: `%2147483648q` → `?`.
    #[test]
    fn a_width_or_precision_above_int_max_prints_nothing() {
        let mut c = Count::default();
        let (flag, width, precision) = split_prefix(b"2147483647n");
        print_out(
            &mut c,
            &Out::Bytes(b"f".to_vec()),
            flag,
            width,
            precision,
            Conv::String,
        )
        .expect("a Count always accepts bytes");
        assert_eq!(c.0, 2_147_483_647, "`%2147483647n` pads to that width");

        let (flag, width, precision) = split_prefix(b"2147483648n");
        let mut out = Vec::new();
        print_out(
            &mut out,
            &Out::Bytes(b"f".to_vec()),
            flag,
            width,
            precision,
            Conv::String,
        )
        .expect("a Vec always accepts bytes");
        assert_eq!(
            out, b"",
            "`%2147483648n`: one above, and nothing is printed"
        );

        // the same for a precision, and for a value conversion
        assert_eq!(
            render(&Out::Unsigned(4096), "02147483650d", Conv::UInt),
            b"",
            "`stat -c '%02147483650d' f` prints an empty string"
        );
        assert_eq!(
            render(
                &Out::Bytes(b"f".to_vec()),
                ".99999999999999999999s",
                Conv::String
            ),
            b""
        );
        // a directive stat does not know is answered whatever the width says
        assert_eq!(render(&Out::Unknown, "2147483648q", Conv::String), b"?");
    }

    /// `--printf` interprets the escapes GNU's `print_esc` does (stat.c:1178-1250): the
    /// letter escapes, an octal run of at most three digits that wraps above 255, and a
    /// hex run. Without a digit `\x` is an ordinary escape, which `print_esc_char` warns
    /// about and prints as `x`.
    #[test]
    fn the_escapes_of_printf() {
        let (tokens, bad) = generate_tokens(b"\\a\\b\\f\\n\\r\\t\\v\\e\\\\", true, true, false);
        assert_eq!(bad, None);
        assert_eq!(bytes(&tokens), vec![7, 8, 12, 10, 13, 9, 11, 27, b'\\']);
        let (tokens, _) = generate_tokens(b"\\012\\377\\400", true, true, false);
        assert_eq!(bytes(&tokens), vec![0x0A, 0xFF, 0x00]);
        let (tokens, _) = generate_tokens(b"\\x41\\x1B", true, true, false);
        assert_eq!(bytes(&tokens), vec![b'A', 0x1B]);
        let (tokens, _) = generate_tokens(b"\\x", true, true, false);
        assert_eq!(bytes(&tokens), b"x");
        // `-c` does not interpret them at all (stat.c:1911 keeps the text as it stands)
        let (tokens, _) = generate_tokens(b"a\\tb", false, true, false);
        assert_eq!(bytes(&tokens), b"a\\tb");
        assert_eq!(
            escape_warnings(b"\\x\\q"),
            [
                "warning: unrecognized escape '\\x'",
                "warning: unrecognized escape '\\q'"
            ]
        );
    }

    fn bytes(tokens: &[Token]) -> Vec<u8> {
        tokens
            .iter()
            .map(|t| match t {
                Token::Char(c) | Token::Byte(c) => *c,
                Token::Directive { .. } => b'%',
            })
            .collect()
    }

    /// printf's number rules (C99 7.21.6.1, and `printf(3)` on the `0` flag): a precision
    /// is a minimum digit count, a precision of nothing on a value of 0 prints no digits,
    /// and a precision makes the `0` flag pad the field with spaces instead. Measured with
    /// GNU 9.4 on a file `f` (its device in hex is 10305, its major number 0):
    ///   stat -c '[%#08D] [%08.3D] [%08.6D] [%.0t] [%.t] [%-08.3D]' f
    ///   → [0x010305] [   10305] [  010305] [] [] [10305   ]
    #[test]
    fn the_precision_and_the_zero_flag_of_a_number() {
        let hex = &Out::UnsignedHex(0x10305);
        assert_eq!(render(hex, "#08", Conv::Hex), b"0x010305");
        assert_eq!(render(hex, "#020.5", Conv::Hex), b"             0x10305");
        assert_eq!(
            render(&Out::Unsigned(10305), "08.3", Conv::UInt),
            b"   10305"
        );
        assert_eq!(
            render(&Out::Unsigned(10305), "08.6", Conv::UInt),
            b"  010305"
        );
        assert_eq!(render(&Out::Unsigned(0), "08", Conv::UInt), b"00000000");
        assert_eq!(render(&Out::Unsigned(0), ".0", Conv::UInt), b"");
        assert_eq!(render(&Out::Unsigned(0), ".", Conv::UInt), b"");
        assert_eq!(
            render(&Out::Unsigned(10305), "-08.3", Conv::UInt),
            b"10305   "
        );
    }

    /// A time is printed as a floating-point number (`out_epoch_sec`), where the precision
    /// counts the digits after the point and the `0` flag pads after the sign. Measured
    /// with GNU 9.4 on a file dated 1969-12-31 23:59:59.123456789:
    ///   stat -c '[%020.5Y] [%020Y] [% .5Y] [%20.5Y] [%-20.5Y]' n
    ///   → [-0000000000000.87654] [-0000000000000000001] [-0.87654]
    ///     [            -0.87654] [-0.87654            ]
    #[test]
    fn the_precision_and_the_zero_flag_of_a_time() {
        let ts = &Out::Timestamp(-1, 123_456_789);
        let render_ts = |out: &Out, prefix: &str| -> Vec<u8> {
            let (flag, width, precision) = split_prefix(prefix.as_bytes());
            let mut w = Vec::new();
            print_out(&mut w, out, flag, width, precision, Conv::Sec)
                .expect("a Vec always accepts bytes");
            w
        };
        assert_eq!(render_ts(ts, "020.5"), b"-0000000000000.87654");
        assert_eq!(render_ts(ts, "020"), b"-0000000000000000001");
        assert_eq!(render_ts(ts, " .5"), b"-0.87654");
        assert_eq!(render_ts(ts, "20.5"), b"            -0.87654");
        assert_eq!(render_ts(ts, "-20.5"), b"-0.87654            ");
        assert_eq!(render_ts(ts, ".0"), b"-1");
        // a precision deeper than the nanoseconds a file system reports: the zeros are
        // written, not built into a string of them
        assert_eq!(
            render_ts(&Out::Timestamp(0, 0), ".1000000").len(),
            2 + 1_000_000
        );
    }

    /// The flags each conversion allows (`make_format`'s `allowed_flags`, stat.c:684-712):
    /// `%+d` on a string gets no sign, `%010s` pads with spaces, `%#x` prints `0x`.
    #[test]
    fn the_flags_a_conversion_does_not_allow_are_dropped() {
        assert_eq!(
            render(&Out::Bytes(b"42".to_vec()), "-10", Conv::String),
            *b"42        "
        );
        assert_eq!(
            render(&Out::Bytes(b"42".to_vec()), "010", Conv::String),
            *b"        42"
        );
        assert_eq!(
            render(&Out::Unsigned(74), "010", Conv::UInt),
            *b"0000000074"
        );
        assert_eq!(render(&Out::Integer(-7), "+8", Conv::Int), *b"      -7");
        assert_eq!(render(&Out::Integer(7), " 8", Conv::Int), *b"       7");
        assert_eq!(
            render(&Out::UnsignedHex(0xef53), "#x", Conv::Hex),
            b"0xef53"
        );
        assert_eq!(render(&Out::UnsignedOct(0o664), "#o", Conv::Oct), b"0664");
        assert_eq!(
            render(&Out::Bytes(b"file".to_vec()), ".2", Conv::String),
            b"fi"
        );
    }

    /// The offset in a bad-directive message counts bytes, as GNU's does: a multibyte
    /// character before the directive does not move what is named (stat.c:1112-1123 scans
    /// bytes with `strspn`).
    #[test]
    fn a_bad_directive_is_named_by_its_bytes() {
        for (fmt, want) in [
            ("€%-", "%-"),
            ("ä%0", "%0"),
            ("%.3", "%.3"),
            ("x%9%", "%9%"),
        ] {
            let (_, bad) = generate_tokens(fmt.as_bytes(), false, true, false);
            let bad = bad.expect("the directive is bad");
            assert_eq!(bad.directive, want.as_bytes(), "{fmt}");
            assert!(fmt.as_bytes()[bad.start..bad.end] == *want.as_bytes());
        }
    }
}
