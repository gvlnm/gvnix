//! GNU `od`'s format layer: the `-t` type strings (`decode_one_format`), the per-block
//! line layout (`write_block` + the `PRINT_FIELDS` macros), the address lines
//! (`format_address_std`) and the floating-point rendering.
//!
//! Ported from GNU coreutils 9.4 `src/od.c` (the reference for every layout constant
//! here). The floats are done the GNU way: gnulib `lib/ftoastr.c` (`FTOASTR`) formats
//! with the C library's `%*.*Lg` and keeps increasing the precision until the text
//! re-parses to the same value, or the precision hits the type's bound (`FLOAT_DIG` 6/15/18
//! up to `FLOAT_PREC_BOUND` 9/17/21; precision 1 for values below the type's minimum).
//! There is no C library here. `-tf4`/`-tf8` do it natively (`ieee_text_native`):
//! Rust's fixed-precision formatting is exact and correctly rounded with ties-to-even
//! like glibc's printf, and Rust's parse is correctly rounded like `strtof`/`strtod`,
//! so the round trip is a bit-compare — byte-identical to the exact path the
//! comparison tests pin (`native_matches_exact_*`). `-tfL` (no 80-bit float in Rust)
//! keeps the exact way: the exact decimal expansion of the binary value comes from
//! `bignum.rs`, the rounding is the exactly-rounded `%g` (round-half-to-even on the
//! exact expansion, trailing zeros stripped as `%g` does), and the round-trip test is
//! an exact rational comparison — glibc's `strtold` is correctly rounded, so "the
//! parsed text equals x" is exactly "the correctly-rounded encoding of the parsed text
//! equals x's encoding", which is what [`encode_rational`] computes.
//!
//! The C locale is the reference locale: `decimal_point` is `"."` (length 1), which is
//! what `FLT/DBL/LDBL_STRLEN_BOUND_L(1)` uses for the field widths 15/24/29.

use std::cmp::Ordering;

use crate::bignum::{BigUint, divmod_long, pow_table, pow5_dense};

/// The `-t` datum kinds (`enum output_format`, od.c).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Oct,
    Udec,
    Sdec,
    Hex,
    Chr,
    Ann,
    Float,
}

/// The floating-point datum kinds: the float members of `enum size_spec` on x86_64
/// Linux, where `sizeof(long double)` is 16 (80-bit x87 value in a 16-byte slot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FpKind {
    F32,
    F64,
    X87,
}

/// One decoded `-t` spec (`struct tspec`, minus the print-function pointer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    pub kind: Kind,
    /// Bytes the datum occupies in a block: 1 for `a`/`c`, the integral size for
    /// `douxx`, `FpKind`'s size for `f`.
    pub size: usize,
    pub fp: Option<FpKind>,
    /// `field_width` in od.c: the width the value is rendered to before line padding.
    pub field_width: usize,
    /// The `z` suffix: the `>…<` trailer column after this spec's fields.
    pub trailer: bool,
}

// od.c:126-136, indexed by integral size; only 1, 2, 4 and 8 are reachable (the others
// are refused while decoding the type string).
const OCT_DIGITS: [usize; 9] = [0, 3, 6, 8, 11, 14, 16, 19, 22];
const SDEC_DIGITS: [usize; 9] = [0, 4, 6, 8, 11, 13, 16, 18, 20];
const UDEC_DIGITS: [usize; 9] = [0, 3, 5, 8, 10, 13, 15, 17, 20];
const HEX_DIGITS: [usize; 9] = [0, 2, 4, 6, 8, 10, 12, 14, 16];

/// `charname[33][4]` (od.c:169): the `a` names for the low 7 bits.
const CHARNAMES: [&str; 33] = [
    "nul", "soh", "stx", "etx", "eot", "enq", "ack", "bel", "bs", "ht", "nl", "vt", "ff", "cr",
    "so", "si", "dle", "dc1", "dc2", "dc3", "dc4", "nak", "syn", "etb", "can", "em", "sub", "esc",
    "fs", "gs", "rs", "us", "sp",
];

/// Field widths of the three float types: `*_STRLEN_BOUND_L(1)` from gnulib `ftoastr.h`
/// = `1 + PREC_BOUND + 1 + 1 + exponent digits` with the C-locale decimal point —
/// FLT 1+9+1+1+3, DBL 1+17+1+1+4, LDBL 1+21+1+1+5.
pub const FLT_FIELD_WIDTH: usize = 15;
pub const DBL_FIELD_WIDTH: usize = 24;
pub const LDBL_FIELD_WIDTH: usize = 29;

/// The precision floors and bounds of `FTOASTR`, per binary format: `(dig_floor,
/// prec_bound)`. `prec_bound` is `_GL_FLOAT_PREC_BOUND` = `INT_BITS_STRLEN_BOUND(dig) + 1`
/// with `INT_BITS_STRLEN_BOUND(b) = (b * 146 + 484) / 485` (`intprops.h`): FLT 9, DBL 17.
/// LDBL 21 is the x87 case in [`x87_text`].
fn ieee_bounds(fp: FpKind) -> (u32, u32) {
    match fp {
        FpKind::F32 => (6, 9),
        FpKind::F64 => (15, 17),
        FpKind::X87 => (18, 21),
    }
}

/// GNU quoting of a type string in an error message (`quote()` inside `error()`).
fn gnu_quote(s: &str) -> String {
    gvnix_applet_api::quote_name(
        &std::ffi::OsString::from(s),
        gvnix_applet_api::QuoteStyle::Locale,
    )
}

/// One `-t` error, carrying the whole stderr text GNU prints for it (the `<prog>: `
/// prefix is added by the core; the `;\nthis system doesn't provide…` message is one
/// record with an embedded newline, od.c:676 and od.c:810).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecError {
    pub message: String,
}

/// od.c's `integral_type_size[]` on x86_64 Linux: sizes 1 (C), 2 (S), 4 (I) and 8 (L,
/// and `long` == `long long`, so size 8 is `LONG_LONG`). Any other size has no type.
fn integral_size_ok(size: usize) -> bool {
    matches!(size, 1 | 2 | 4 | 8)
}

/// `fp_type_size[]` on x86_64 Linux: 4 (F), 8 (D), 16 (L). Any other size has no type.
fn fp_size_kind(size: usize) -> Option<FpKind> {
    match size {
        4 => Some(FpKind::F32),
        8 => Some(FpKind::F64),
        16 => Some(FpKind::X87),
        _ => None,
    }
}

/// od.c's `simple_strtoi` (od.c:599): ASCII digits only, `i32` overflow ⇒ `None`.
fn simple_strtoi(s: &str) -> Option<(usize, &str)> {
    let mut sum: i64 = 0;
    let mut end = 0;
    for (i, b) in s.bytes().enumerate() {
        if !b.is_ascii_digit() {
            break;
        }
        sum = sum.checked_mul(10)?.checked_add((b - b'0') as i64)?;
        end = i + 1;
    }
    Some((sum as usize, &s[end..]))
}

/// Decode a whole `-t` type string (od.c's `decode_format_string`: it stops at the first
/// bad spec and reports that one error; the caller keeps going with the next `-t`).
pub fn decode_type_string(s: &str) -> Result<Vec<Spec>, SpecError> {
    let mut specs = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        let (spec, used) = decode_one_format(s, rest)?;
        specs.push(spec);
        rest = &rest[used..];
    }
    Ok(specs)
}

/// One spec of a type string: `decode_one_format` (od.c:631). `rest` starts at the spec
/// letter; the result carries how many bytes of `rest` the spec consumed.
fn decode_one_format(s_orig: &str, rest: &str) -> Result<(Spec, usize), SpecError> {
    let first = rest.as_bytes()[0];
    let (kind, size, fp, consumed_head) = match first {
        b'd' | b'o' | b'u' | b'x' => {
            let kind = match first {
                b'd' => Kind::Sdec,
                b'o' => Kind::Oct,
                b'u' => Kind::Udec,
                _ => Kind::Hex,
            };
            let s = &rest[1..];
            let (size, consumed) = match s.as_bytes().first() {
                Some(b'C') => (1, 1),
                Some(b'S') => (2, 1),
                Some(b'I') => (4, 1),
                Some(b'L') => (8, 1),
                _ => {
                    let (value, tail) = simple_strtoi(s).ok_or_else(|| SpecError {
                        message: format!("invalid type string {}", gnu_quote(s_orig)),
                    })?;
                    if tail.len() == s.len() {
                        // No digits: the default, `sizeof(int)`.
                        (4, 0)
                    } else if !integral_size_ok(value) {
                        return Err(SpecError {
                            message: format!(
                                "invalid type string {};\nthis system doesn't provide a \
                                 {}-byte integral type",
                                gnu_quote(s_orig),
                                value
                            ),
                        });
                    } else {
                        (value, s.len() - tail.len())
                    }
                }
            };
            (kind, size, None, 1 + consumed)
        }
        b'f' => {
            let s = &rest[1..];
            let (size, consumed) = match s.as_bytes().first() {
                Some(b'F') => (4, 1),
                Some(b'D') => (8, 1),
                Some(b'L') => (16, 1),
                _ => {
                    let (value, tail) = simple_strtoi(s).ok_or_else(|| SpecError {
                        message: format!("invalid type string {}", gnu_quote(s_orig)),
                    })?;
                    if tail.len() == s.len() {
                        (8, 0)
                    } else if value > 16 {
                        // od.c: `size > MAX_FP_TYPE_SIZE || fp_type_size[size] == NO_SIZE`
                        // — one error message for both, with the requested size.
                        return Err(SpecError {
                            message: format!(
                                "invalid type string {};\nthis system doesn't provide a \
                                 {}-byte floating point type",
                                gnu_quote(s_orig),
                                value
                            ),
                        });
                    } else {
                        (value, s.len() - tail.len())
                    }
                }
            };
            // The fp_type_size lookup for the sizes that have a type; 1/2/… have none.
            let fp = fp_size_kind(size).ok_or_else(|| SpecError {
                message: format!(
                    "invalid type string {};\nthis system doesn't provide a \
                     {}-byte floating point type",
                    gnu_quote(s_orig),
                    size
                ),
            })?;
            (Kind::Float, size, Some(fp), 1 + consumed)
        }
        b'a' => (Kind::Ann, 1, None, 1),
        b'c' => (Kind::Chr, 1, None, 1),
        other => {
            return Err(SpecError {
                message: format!(
                    "invalid character '{}' in type string {}",
                    other as char,
                    gnu_quote(s_orig)
                ),
            });
        }
    };
    let mut consumed = consumed_head;
    let mut trailer = false;
    if rest.as_bytes().get(consumed) == Some(&b'z') {
        trailer = true;
        consumed += 1;
    }
    let field_width = match kind {
        Kind::Oct => OCT_DIGITS[size],
        Kind::Sdec => SDEC_DIGITS[size],
        Kind::Udec => UDEC_DIGITS[size],
        Kind::Hex => HEX_DIGITS[size],
        Kind::Chr | Kind::Ann => 3,
        Kind::Float => match fp {
            Some(FpKind::F32) => FLT_FIELD_WIDTH,
            Some(FpKind::F64) => DBL_FIELD_WIDTH,
            Some(FpKind::X87) => LDBL_FIELD_WIDTH,
            // Every Float spec above carries its `fp`; a missing one would be a bug in
            // this function, reported as a type-string error rather than a panic.
            None => {
                return Err(SpecError {
                    message: format!("invalid type string {}", gnu_quote(s_orig)),
                });
            }
        },
    };
    Ok((
        Spec {
            kind,
            size,
            fp,
            field_width,
            trailer,
        },
        consumed,
    ))
}

/// The address line: `format_address_std` (od.c:1107) — the offset in `base`, zero-padded
/// on the left to `pad_len` digits, then the terminator character `c` (`0` for none).
pub fn format_address_std(address: u64, base: u8, pad_len: usize, c: u8) -> String {
    let mut digits: Vec<u8> = Vec::new();
    let mut address = address;
    match base {
        8 => loop {
            digits.push(b'0' + (address & 7) as u8);
            address >>= 3;
            if address == 0 {
                break;
            }
        },
        10 => loop {
            digits.push(b'0' + (address % 10) as u8);
            address /= 10;
            if address == 0 {
                break;
            }
        },
        _ => loop {
            digits.push(b"0123456789abcdef"[(address & 15) as usize]);
            address >>= 4;
            if address == 0 {
                break;
            }
        },
    }
    let mut out = Vec::with_capacity(pad_len + digits.len() + 1);
    out.resize(pad_len.saturating_sub(digits.len()), b'0');
    digits.reverse();
    out.extend_from_slice(&digits);
    if c != 0 {
        out.push(c);
    }
    // Every byte pushed above is ASCII by construction; the lossy path keeps the
    // impossible failure typed instead of panicking.
    match String::from_utf8(out) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

/// The whole address prefix: `format_address` (od.c:1130-1167) with its `c` — `0` prints
/// no trailing character (the block lines), `'\n'` ends the final offset line.
pub fn format_address(form: AddrForm, address: u64, c: u8) -> Vec<u8> {
    match form {
        AddrForm::Std { base, pad_len } => {
            format_address_std(address, base, pad_len, c).into_bytes()
        }
        AddrForm::None => Vec::new(),
        AddrForm::Paren { pad_len } => {
            let mut out = vec![b'('];
            out.extend_from_slice(format_address_std(address, 8, pad_len, b')').as_bytes());
            if c != 0 {
                out.push(c);
            }
            out
        }
        AddrForm::Label {
            base,
            pad_len,
            pseudo_offset,
        } => {
            let mut out = format_address_std(address, base, pad_len, b' ').into_bytes();
            out.push(b'(');
            out.extend_from_slice(
                format_address_std(address.wrapping_add(pseudo_offset), base, pad_len, b')')
                    .as_bytes(),
            );
            if c != 0 {
                out.push(c);
            }
            out
        }
    }
}

/// The least common multiple of the specs' datum widths (od.c `get_lcm`).
pub fn lcm_of(specs: &[Spec]) -> usize {
    let mut lcm = 1usize;
    for s in specs {
        let d = s.size;
        lcm = lcm / gcd(lcm as u64, d as u64) as usize * d;
    }
    lcm
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// The two layout numbers `main` computes per spec once `bytes_per_block` is known
/// (od.c:1937-1963): `width_per_block` is the widest line's full width (padding
/// included); a spec's `pad_width` is the padding its fields share.
///
/// The arithmetic is checked: with a width near `usize::MAX` the reference's calloc has
/// already failed (`memory exhausted`) before it computes anything, and the caller runs
/// [`crate::run`]'s width probe first — a `None` here means the same `memory exhausted`
/// (review round 1, item 2: an overflow panic instead).
pub fn pad_widths(specs: &[Spec], bytes_per_block: usize) -> Option<(usize, Vec<usize>)> {
    let mut width_per_block = 0usize;
    for s in specs {
        let fpb = bytes_per_block / s.size;
        let w = (s.field_width + 1).checked_mul(fpb)?;
        width_per_block = width_per_block.max(w);
    }
    let mut pads = Vec::with_capacity(specs.len());
    for s in specs {
        let fpb = bytes_per_block / s.size;
        pads.push(width_per_block.checked_sub(s.field_width.checked_mul(fpb)?)?);
    }
    Some((width_per_block, pads))
}

/// How the offset is rendered: `-A`'s four forms plus the traditional pseudo-start's two
/// (`format_address_paren`/`format_address_label`, od.c:1148/1159).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddrForm {
    /// `format_address_std`.
    Std { base: u8, pad_len: usize },
    /// `format_address_none` (`-An`).
    None,
    /// `format_address_paren`: `(addr)`, with the default octal form's digits.
    Paren { pad_len: usize },
    /// `format_address_label`: `addr (addr+pseudo_offset)`, the default radix form.
    Label {
        base: u8,
        pad_len: usize,
        pseudo_offset: u64,
    },
}

/// Everything one block line needs.
pub struct LineCtx<'a> {
    pub specs: &'a [Spec],
    pub pads: &'a [usize],
    pub bytes_per_block: usize,
    pub address: AddrForm,
    /// `input_swap` (od.c:441): reverse each datum's bytes (od's `--endian`).
    pub swap: bool,
}

/// Render one block's lines: `write_block`'s body (od.c:1176). `n_bytes` is the real byte
/// count of the block (the caller zero-padded `block` to a multiple of the lcm). Returns
/// one `Vec<u8>` per spec, **without** trailing newlines.
pub fn render_block(ctx: &LineCtx, block: &[u8], n_bytes: usize, address: u64) -> Vec<Vec<u8>> {
    let mut lines = Vec::with_capacity(ctx.specs.len());
    for (i, spec) in ctx.specs.iter().enumerate() {
        let fields_per_block = ctx.bytes_per_block / spec.size;
        let blank_fields = (ctx.bytes_per_block - n_bytes) / spec.size;
        let mut line: Vec<u8> = Vec::new();
        // The address prints only on the first spec's line of the block (od.c:1195).
        if i == 0 {
            match ctx.address {
                AddrForm::Std { base, pad_len } => {
                    line.extend_from_slice(
                        format_address_std(address, base, pad_len, 0).as_bytes(),
                    );
                }
                AddrForm::None => {}
                AddrForm::Paren { pad_len } => {
                    line.push(b'(');
                    line.extend_from_slice(
                        format_address_std(address, 8, pad_len, b')').as_bytes(),
                    );
                }
                AddrForm::Label {
                    base,
                    pad_len,
                    pseudo_offset,
                } => {
                    line.extend_from_slice(
                        format_address_std(address, base, pad_len, b' ').as_bytes(),
                    );
                    line.push(b'(');
                    line.extend_from_slice(
                        format_address_std(
                            address.wrapping_add(pseudo_offset),
                            base,
                            pad_len,
                            b')',
                        )
                        .as_bytes(),
                    );
                }
            }
        } else {
            let pad_len = match ctx.address {
                AddrForm::Std { pad_len, .. } | AddrForm::Paren { pad_len } => pad_len,
                AddrForm::Label { pad_len, .. } => pad_len,
                AddrForm::None => 0,
            };
            line.extend(std::iter::repeat_n(b' ', pad_len));
        }
        render_spec_fields(
            &mut line,
            spec,
            ctx.pads[i],
            block,
            fields_per_block,
            blank_fields,
            ctx.swap,
        );
        if spec.trailer {
            // od.c:1207: space-pad out to the full line width, then the trailer.
            let pad = ctx.pads[i] * blank_fields / fields_per_block;
            line.extend(std::iter::repeat_n(
                b' ',
                blank_fields * spec.field_width + pad,
            ));
            render_trailer(&mut line, block, n_bytes);
        }
        lines.push(line);
    }
    lines
}

/// One spec's fields on the line: the `PRINT_FIELDS` macro (od.c:424). The last `blank`
/// fields are not printed — they are the zero padding of a short tail, but the *partial*
/// field that holds the tail's last odd byte **is** printed (od.c pads the block). Each
/// printed field takes `next_pad = pad * (i - 1) / fields` of the shared padding.
fn render_spec_fields(
    out: &mut Vec<u8>,
    spec: &Spec,
    pad: usize,
    block: &[u8],
    fields: usize,
    blank: usize,
    swap: bool,
) {
    let mut pad_remaining = pad;
    // GNU's `for (i = fields; blank < i; i--)` with `p` starting at the block's head:
    // the *first* `fields - blank` fields print, each field one datum further in.
    let n_print = fields - blank;
    for k in 0..n_print {
        let i = fields - k; // GNU's descending counter, for the pad split
        let next_pad = pad * (i - 1) / fields;
        let adjusted = pad_remaining - next_pad + spec.field_width;
        let start = k * spec.size;
        // The caller zero-pads the tail block, so `start + size` is always in range.
        let field = &block[start..start + spec.size];
        let text = if swap && spec.size > 1 {
            let mut rev = field.to_vec();
            rev.reverse();
            render_field(spec, &rev)
        } else {
            render_field(spec, field)
        };
        out.extend(std::iter::repeat_n(
            b' ',
            adjusted.saturating_sub(text.len()),
        ));
        out.extend_from_slice(text.as_bytes());
        pad_remaining = next_pad;
    }
}

/// One field's text: the `print_*` functions (od.c:480-560). Little-endian on x86_64
/// (`WORDS_BIGENDIAN` false); `--endian` reverses the bytes in the caller.
fn render_field(spec: &Spec, b: &[u8]) -> String {
    match spec.kind {
        Kind::Oct => format!("{:0width$o}", read_uint(b), width = spec.field_width),
        // Decimals print space-padded in GNU (measured: `-D` on `ffff 0001` is
        // `65535       1`); zero-padding belongs to octal, hex and the char forms.
        Kind::Udec => format!("{:width$}", read_uint(b), width = spec.field_width),
        Kind::Sdec => format!("{:width$}", read_int(b), width = spec.field_width),
        Kind::Hex => format!("{:0width$x}", read_uint(b), width = spec.field_width),
        Kind::Chr => print_ascii(b[0]),
        Kind::Ann => print_named_ascii(b[0]),
        Kind::Float => match spec.fp {
            Some(fp) => float_text(fp, b),
            // decode_type_string always sets `fp` with Kind::Float; an unset one would
            // be a bug in this module, so the field renders empty rather than panicking.
            None => String::new(),
        },
    }
}

fn read_uint(b: &[u8]) -> u64 {
    // Host order: little-endian on every platform gvnix ships (`WORDS_BIGENDIAN` false);
    // `--endian` reverses the field in the caller, so this never swaps itself.
    let mut v = 0u64;
    for &byte in b.iter().rev() {
        v = (v << 8) | byte as u64;
    }
    v
}

fn read_int(b: &[u8]) -> i64 {
    // Sign-extend from the field's own width: a 2-byte field is an `int16_t`, not a
    // zero-extended 16-bit number (measured: `-t d2` on `ca fe` is -614, not 65022).
    let bits = (b.len() * 8) as u32;
    let v = read_uint(b);
    if bits >= 64 {
        v as i64
    } else {
        (v << (64 - bits)) as i64 >> (64 - bits)
    }
}

/// `print_ascii` (od.c:532): the C escapes, else the printable char, else `%03o`.
fn print_ascii(c: u8) -> String {
    match c {
        0 => "\\0".into(),
        7 => "\\a".into(),
        8 => "\\b".into(),
        12 => "\\f".into(),
        10 => "\\n".into(),
        13 => "\\r".into(),
        9 => "\\t".into(),
        11 => "\\v".into(),
        // C-locale `isprint`: a space prints as a space (not `%040`).
        _ if (0x20..=0x7e).contains(&c) => (c as char).to_string(),
        _ => format!("{:03o}", c),
    }
}

/// `print_named_ascii` (od.c:501): high bit ignored; `127` is `del`, `<= 040` is the
/// `charname`, else the character.
fn print_named_ascii(c: u8) -> String {
    let masked = c & 0x7f;
    match masked {
        127 => "del".into(),
        m if m <= 0o40 => CHARNAMES[m as usize].into(),
        m => (m as char).to_string(),
    }
}

/// `dump_hexl_mode_trailer` (od.c:487): `  >…<` with the non-printables as `.`.
fn render_trailer(out: &mut Vec<u8>, block: &[u8], n_bytes: usize) {
    out.extend_from_slice(b"  >");
    for &c in &block[..n_bytes] {
        // C-locale `isprint` (od.c:497): a space prints, `.` is anything else.
        out.push(if (0x20..=0x7e).contains(&c) { c } else { b'.' });
    }
    out.push(b'<');
}

// ---------------------------------------------------------------------------
// The floats: `FTOASTR` on exact arithmetic.

/// An exact rational `m * 2**e2` (m ≥ 0; the sign is carried separately by the callers).
#[derive(Clone, Debug)]
struct Rat {
    m: BigUint,
    e2: i64,
}

impl Rat {
    fn zero() -> Rat {
        Rat {
            m: BigUint::zero(),
            e2: 0,
        }
    }

    fn is_zero(&self) -> bool {
        self.m.is_zero()
    }

    /// Exact equality: `m1 * 2^e1 == m2 * 2^e2`.
    fn eq_r(&self, o: &Rat) -> bool {
        if self.is_zero() || o.is_zero() {
            return self.is_zero() && o.is_zero();
        }
        // Same "top-bit position" (bit_len + e2) is necessary; then compare after a
        // bounded shift (the exponents of a parsed text and its source agree to within
        // the format's width, but stay safe with an early-out anyway).
        let t1 = self.m.bit_len() as i64 + self.e2;
        let t2 = o.m.bit_len() as i64 + o.e2;
        if t1 != t2 {
            return false;
        }
        match (self.e2 - o.e2).cmp(&0) {
            Ordering::Equal => self.m == o.m,
            Ordering::Greater => {
                let d = self.e2 - o.e2;
                d <= 64 && {
                    let mut s = self.m.clone();
                    s.shl_bits(d as u64);
                    s == o.m
                }
            }
            Ordering::Less => {
                let d = o.e2 - self.e2;
                d <= 64 && {
                    let mut s = o.m.clone();
                    s.shl_bits(d as u64);
                    self.m == s
                }
            }
        }
    }

    /// `self < other`, both positive.
    fn lt_r(&self, o: &Rat) -> bool {
        if self.is_zero() {
            return !o.is_zero();
        }
        if o.is_zero() {
            return false;
        }
        let t1 = self.m.bit_len() as i64 + self.e2;
        let t2 = o.m.bit_len() as i64 + o.e2;
        if t1 != t2 {
            return t1 < t2;
        }
        match (self.e2 - o.e2).cmp(&0) {
            Ordering::Equal => self.m < o.m,
            Ordering::Greater => {
                let d = self.e2 - o.e2;
                d > 64 || {
                    let mut s = self.m.clone();
                    s.shl_bits(d as u64);
                    s < o.m
                }
            }
            Ordering::Less => {
                let d = o.e2 - self.e2;
                d <= 64 && {
                    let mut s = o.m.clone();
                    s.shl_bits(d as u64);
                    self.m < s
                }
            }
        }
    }
}

/// The first `N` bytes of `b`, zero-padded when shorter. Callers pass exactly the
/// spec's field width, so the padding branch is unreachable; it keeps the function
/// total instead of panicking.
fn take<const N: usize>(b: &[u8]) -> [u8; N] {
    let mut out = [0u8; N];
    if let Some(part) = b.get(..N) {
        out.copy_from_slice(part);
    }
    out
}

/// The float datum's text: exactly what `FTOASTR` returns for it.
pub fn float_text(kind: FpKind, b: &[u8]) -> String {
    match kind {
        FpKind::F32 => {
            let bits = u32::from_le_bytes(take(b)) as u64;
            // Byte-identical to `ieee_text` (see the comparison tests); the exact
            // rational path was 4.5x GNU on 1 MiB of random floats (review round 2).
            let (dig_floor, prec_bound) = ieee_bounds(FpKind::F32);
            ieee_text_native(bits, 32, 23, dig_floor, prec_bound)
        }
        FpKind::F64 => {
            let bits = u64::from_le_bytes(take(b));
            let (dig_floor, prec_bound) = ieee_bounds(FpKind::F64);
            ieee_text_native(bits, 64, 52, dig_floor, prec_bound)
        }
        FpKind::X87 => {
            let mant = u64::from_le_bytes(take(b));
            let expsign = u16::from_le_bytes(take(b.get(8..).unwrap_or(&[])));
            x87_text(mant, expsign)
        }
    }
}

/// `FTOASTR`'s precision loop for an IEEE binary format, done the native way for
/// `F32`/`F64` (G12 review round 2, item 1): the same loop (precision from
/// `FLOAT_DIG` up to `FLOAT_PREC_BOUND`, 1 below the type's minimum) but the text of
/// each precision comes from Rust's own formatting and the round trip from Rust's
/// parse, both exact and correctly rounded:
/// - `format!("{:.*e}", p - 1, v)` rounds exact ties to even as glibc's printf does
///   (0.125 at 2 -> `1.2e-1`, 2.5 at 1 -> `2`), and an f32 is formatted as `v as f64`
///   (exact; printf promotes too), so [`g_format_native`] re-derives C's `%.*g` rule
///   from it;
/// - `text.parse::<f32>()`/`parse::<f64>()` is correctly rounded like
///   `strtof`/`strtod`, so the round trip is a bit-compare against the source datum
///   (the zeros by bits too, which keeps `-0` from round-tripping as `0`).
///
/// The exact-rational loop ([`ieee_text`]) stays as the reference for the comparison
/// tests and is the path `-tfL` keeps (Rust has no 80-bit float; see NOTES.md).
fn ieee_text_native(
    bits: u64,
    width: u32,
    mant_dig: u32,
    dig_floor: u32,
    prec_bound: u32,
) -> String {
    let sign_bit = 1u64 << (width - 1);
    let sign = bits & sign_bit != 0;
    let exp_width = width - 1 - mant_dig;
    let exp_bits = (bits >> mant_dig) & ((1u64 << exp_width) - 1);
    let frac = bits & ((1u64 << mant_dig) - 1);
    let exp_max = (1u64 << exp_width) - 1;
    if exp_bits == exp_max {
        return if frac != 0 {
            if sign { "-nan".into() } else { "nan".into() }
        } else if sign {
            "-inf".into()
        } else {
            "inf".into()
        };
    }
    // printf promotes an f32 to an f64 (exact); format that value.
    let v = if width == 32 {
        f32::from_bits(bits as u32) as f64
    } else {
        f64::from_bits(bits)
    };
    // FTOASTR: precision starts at 1 when `abs_x < FLOAT_MIN` (denormals and zero:
    // `exp_bits == 0`), else at FLOAT_DIG.
    let mut prec = if exp_bits == 0 { 1 } else { dig_floor };
    loop {
        let text = g_format_native(v, prec as usize, sign);
        if prec >= prec_bound {
            return text;
        }
        let ok = if width == 32 {
            text.parse::<f32>().map(|p| p.to_bits() as u64) == Ok(bits & 0xffff_ffff)
        } else {
            text.parse::<f64>().map(f64::to_bits) == Ok(bits)
        };
        if ok {
            return text;
        }
        prec += 1;
    }
}

/// C's `%.*g` for an f64 in Rust: Rust's fixed-precision formatting is exact and
/// correctly rounded (ties-to-even, like glibc's printf), so the C rule can be
/// re-derived from it. `v` is non-negative; `sign` adds the `-`. With `X` the style-E
/// exponent, fixed style with `prec - 1 - X` decimals when `-4 <= X < prec`, else
/// `d.ddde±XX` with the exponent at least two digits; trailing zeros (and a bare
/// point) are stripped, as `%g` does without the `#` flag.
fn g_format_native(v: f64, prec: usize, sign: bool) -> String {
    use std::fmt::Write as _;
    let neg = if sign { "-" } else { "" };
    if v == 0.0 {
        return format!("{neg}0");
    }
    let prec = prec.max(1);
    let v = v.abs();
    let sci = format!("{:.*e}", prec - 1, v);
    // Both fallbacks are unreachable: Rust's `e` format always has an exponent, and
    // its exponent is always an integer. `0` stands for "no datum", which callers
    // never render.
    let Some((mant, exp_s)) = sci.split_once('e') else {
        return format!("{neg}0");
    };
    let Ok(x) = exp_s.parse::<i32>() else {
        return format!("{neg}0");
    };
    let mut out = String::new();
    out.push_str(neg);
    if x >= -4 && x < prec as i32 {
        let _ = write!(out, "{:.*}", (prec as i64 - 1 - i64::from(x)) as usize, v);
        if out.contains('.') {
            let end = out.trim_end_matches('0').trim_end_matches('.').len();
            out.truncate(end);
        }
    } else {
        // `d[.ddd]e±XX`: the mantissa's trailing zeros (and a bare point) go, the
        // exponent's never; the exponent gets at least two digits.
        out.push_str(mant.trim_end_matches('0').trim_end_matches('.'));
        out.push('e');
        out.push(if x < 0 { '-' } else { '+' });
        let _ = write!(out, "{:02}", x.unsigned_abs());
    }
    out
}

/// `ieee_text`: the `FTOASTR` loop for an IEEE binary format on exact rationals.
/// Production takes the native path ([`ieee_text_native`]); this stays as the
/// reference for its comparison tests. `width` is 32 or 64, the
/// exponent field holds `width - 1 - mant_dig - 1` bits with bias `bias`; normals are
/// `(2^mant_dig + frac) * 2**(exp - bias - mant_dig)`, denormals `frac * 2**eden`.
#[allow(dead_code)] // the reference implementation for the comparison tests
fn ieee_text(bits: u64, width: u32, mant_dig: u32, bias: i64, emin: i64, eden: i64) -> String {
    let sign_bit = 1u64 << (width - 1);
    let sign = bits & sign_bit != 0;
    let exp_width = width - 1 - mant_dig;
    let exp_bits = ((bits >> mant_dig) & ((1u64 << exp_width) - 1)) as i64;
    let frac = bits & ((1u64 << mant_dig) - 1);
    let exp_max = (1i64 << exp_width) - 1;
    if exp_bits == exp_max {
        return if frac != 0 {
            if sign { "-nan".into() } else { "nan".into() }
        } else if sign {
            "-inf".into()
        } else {
            "inf".into()
        };
    }
    let (m, e2) = if exp_bits == 0 {
        (frac, eden)
    } else {
        (frac | (1u64 << mant_dig), exp_bits - bias - mant_dig as i64)
    };
    let value = Rat {
        m: BigUint::from_u64(m),
        e2,
    };
    let (dig_floor, prec_bound) = ieee_bounds(match mant_dig {
        23 => FpKind::F32,
        _ => FpKind::F64,
    });
    // The largest binade of a finite value: `exp_max - 1 - bias`.
    let max_e2 = (exp_max - 1) - bias;
    // FTOASTR: precision starts at 1 when `abs_x < FLOAT_MIN`, else at FLOAT_DIG.
    let min = Rat {
        m: BigUint::from_u64(1),
        e2: emin,
    };
    let mut prec = if value.is_zero() || value.lt_r(&min) {
        1
    } else {
        dig_floor
    };
    loop {
        let text = g_format(&value, prec as i64, sign);
        if prec >= prec_bound
            || parse_decimal_to_rat(&text).is_some_and(|p| {
                encode_rational(&p, mant_dig, emin, eden, max_e2).is_some_and(|e| e.eq_r(&value))
            })
        {
            return text;
        }
        prec += 1;
    }
}

/// The x87 80-bit datum: 15-bit biased exponent (bias 16383) and a 64-bit mantissa with
/// an explicit integer bit. GNU's rules (measured, coreutils 9.4):
/// - exp 0x7fff: inf when the mantissa is exactly 2**63, otherwise nan (a zero mantissa
///   is nan too, not inf);
/// - 1..=0x7ffe: finite `(mant) * 2**(exp - 16446)` when the integer bit is set, else nan;
/// - exp 0 (pseudo-zero/denormal): the loop compares and starts against the
///   *hardware* value `mant * 2**-16445` (the FPU reads the set integer bit as part of
///   the significand), but glibc's `printf("%.*Lg")` *renders* a denormal-scale operand
///   from its fraction alone: gvnix prints `frac * 2**-16445` when `frac != 0`, and the
///   full `mant * 2**-16445` when `frac == 0` (review round 1, item 5; measured against
///   GNU 9.4 and glibc 2.39 printf/strtold). Rendering and comparing with one value
///   cannot match both `0x8000`/`0xfca6ff0a72ba952d` (`-3.27417177742438203987e-4932`)
///   and `0x8000`/`0x0000000000000000` (`3.3621031431120935063e-4932`, round-trips at
///   prec 20 because there the two readings coincide).
fn x87_text(mant: u64, expsign: u16) -> String {
    let sign = expsign & 0x8000 != 0;
    let exp = (expsign & 0x7fff) as i64;
    let neg = if sign { "-" } else { "" };
    if exp == 0x7fff {
        return if mant == 1u64 << 63 {
            format!("{neg}inf")
        } else {
            format!("{neg}nan")
        };
    }
    let (m, e2) = if exp == 0 {
        (mant, -16445i64)
    } else if mant >> 63 == 1 {
        (mant, exp - 16446)
    } else {
        return format!("{neg}nan");
    };
    let value = Rat {
        m: BigUint::from_u64(m),
        e2,
    };
    // The rendered value: glibc prints the fraction of a denormal-scale operand, not
    // the integer bit (unless the fraction is zero, where nothing else would print).
    let frac = mant & ((1u64 << 63) - 1);
    let repr = if exp == 0 && frac != 0 {
        Rat {
            m: BigUint::from_u64(frac),
            e2: -16445,
        }
    } else {
        value.clone()
    };
    let mut prec = if value.is_zero()
        || value.lt_r(&Rat {
            m: BigUint::from_u64(1),
            e2: -16382,
        }) {
        1
    } else {
        18 // LDBL_DIG
    };
    loop {
        let text = g_format(&repr, prec as i64, sign);
        if prec >= 21
            || parse_decimal_to_rat(&text).is_some_and(|p| {
                // `mant_dig` is the fraction width: the x87 mantissa is 64 bits
                // *including* the explicit integer bit, so 63. Encoding at 64 would
                // round the re-parse at one extra bit of precision and reject texts
                // that GNU's `strtold` accepts (measured: coreutils 9.4 stops one
                // significant digit earlier on denormal-scale long doubles).
                encode_rational(&p, 63, -16382, -16445, 16383).is_some_and(|e| e.eq_r(&value))
            })
        {
            return text;
        }
        prec += 1;
    }
}

/// Decimal digit count of `d` (so `10^(n-1) <= d < 10^n`), by binary search over the
/// cached power-of-10 table.
fn dec_len(d: &BigUint) -> usize {
    if d.is_zero() {
        return 0;
    }
    // A valid upper bound for the binary search: `d < 2^bit_len`, and
    // `2^(3k) = 8^k < 10^k`, so `bit_len <= 3k + 2` gives
    // `d < 2^(3k+2) <= 4 * 8^k < 10^(k+1) <= 10^(bit_len/3 + 2)`.
    let mut lo = 0usize;
    let mut hi = d.bit_len() as usize / 3 + 2;
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if d.cmp(&pow_table(10, mid as u64)) == Ordering::Less {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    lo + 1
}

/// `floor(num / den)` with an exact "the remainder is nonzero" flag, for a quotient
/// known to be small (here `D < 10^(prec+2) < 2^78`): estimate from the leading 160
/// bits of both operands, then finish with one long division whose dividend is only
/// ~`nb - db` bits wider than the divisor — a couple of dozen steps instead of the
/// thousands a full-width dividend costs. Falls back to plain `divmod_long` outside
/// that regime.
fn div_lead(num: &BigUint, den: &BigUint) -> (BigUint, bool) {
    const T: u64 = 160;
    const MAX_Q_BITS: u64 = 96;
    let nb = num.bit_len();
    let db = den.bit_len();
    if num.is_zero() {
        return (BigUint::zero(), false);
    }
    if nb < db || db < 2 * T || nb - db > MAX_Q_BITS {
        let (q, r) = divmod_long(num, den);
        return (q, !r.is_zero());
    }
    // Stage 1: the top-bits ratio, scaled back. Its floor can undershoot the true
    // quotient by a whole `2^(nb-db)`, so stage 2 divides the residual exactly.
    let t1 = nb - T;
    let t2 = db - T;
    let mut nhi = num.clone();
    nhi.shr_bits(t1);
    let mut dhi = den.clone();
    dhi.shr_bits(t2);
    let (q1, _) = divmod_long(&nhi, &dhi);
    let mut q = q1;
    q.shl_bits(t1 - t2);
    // The estimate can overshoot by at most 2; walk it down to `q * den <= num`.
    let one = BigUint::from_u64(1);
    while q.mul_big(den) > *num {
        q = q.sub(&one);
    }
    // Stage 2: the residual is `< 2^(nb-db+1) * den`, so dividing it is short.
    let r = num.sub(&q.mul_big(den));
    let (q2, r2) = divmod_long(&r, den);
    let mut q = q.add(&q2);
    // Stage 3: exactness — at most a couple of steps either way.
    let mut prod = q.mul_big(den);
    while (q.add(&one)).mul_big(den) <= *num {
        q = q.add(&one);
        prod = q.mul_big(den);
    }
    debug_assert!(prod <= *num);
    let _ = &r2;
    (q, prod < *num)
}

/// `log10(2)` to full f64 precision; see [`g_format`] for why f64 is enough here.
const LOG10_2: f64 = std::f64::consts::LOG10_2;

/// The C library's `%.*g` for an exact value (glibc rounds the exact value, ties-to-even;
/// `%g` uses exponent form when `X < -4 || X > prec`, and strips trailing zeros — the
/// `#` flag FTOASTR never sets). `value` is exact and positive; `sign` adds `-`.
fn g_format(value: &Rat, prec: i64, sign: bool) -> String {
    if value.is_zero() {
        return if sign { "-0".into() } else { "0".into() };
    }
    let prec = prec.max(1) as usize;
    // The leading `prec + 2` digits of `v = m * 2^e2` (m < 2^64, so bit_len >= 1) and
    // the exact "the discarded tail is nonzero" flag, without expanding v in full: an
    // x87 value's exact decimal expansion runs to over 11000 digits, and expanding it
    // dominated float formatting (review round 1, item 4). With `x` the leading-digit
    // position (`v = 0.D * 10^x`),
    //
    //     D = floor(v * 10^(prec+2-x)) = floor(m * 5^p * 2^(e2+p)),   p = prec+2-x,
    //
    // and D is a plain integer: `p >= 0` gives `m * 5^p` shifted by `e2 + p` (a right
    // shift floors, and the shifted-out bits are exactly the discarded tail); `p < 0`
    // means `x > prec+2`, hence `v >= 10^(x-1) >= 10^(prec+2) >= 10^3` and `e2 >= 0`,
    // so D is the quotient of `m << e2` by `10^-p = 5^-p << -p` — both operands share
    // the ~3.32*(x-20)-bit scale of v, so the long division runs for a couple of words.
    // `x` itself comes from an f64 estimate, self-corrected: log10(v) is never within
    // f64 error of an integer unless v is a power of ten (m*2^e2 = 10^n forces n = 0,
    // v = 1), and a wrong estimate shows up as the wrong digit count of D.
    let mut x = (((value.e2 as f64 + (value.m.bit_len() - 1) as f64) * LOG10_2 - 0.5 * LOG10_2
        + 1.0)
        .floor()) as i64;
    let (head, rem_nonzero): (Vec<u8>, bool) = loop {
        let p = prec as i64 + 2 - x;
        let mut d = value.m.clone();
        let out;
        if p >= 0 {
            match pow5_dense(p as u64) {
                Some(f) => d = d.mul_big(f),
                None => d.mul_pow5(p as u64),
            };
            let sh = value.e2 + p;
            if sh >= 0 {
                d.shl_bits(sh as u64);
                out = (false, 0i64);
            } else {
                out = (d.nonzero_low((-sh) as u64), -sh);
            }
        } else {
            // p < 0: divide by 10^-p = 5^-p * 2^-p; m * 2^e2 / (5^r * 2^r) is
            // m * 2^(e2-r) / 5^r when e2 > r, else m / (5^r * 2^(r-e2)).
            let r = (-p) as u64;
            let mut den = BigUint::from_u64(1);
            match pow5_dense(r) {
                Some(f) => den = den.mul_big(f),
                None => den.mul_pow5(r),
            };
            let (num, den) = if value.e2 > r as i64 {
                let mut num = d.clone();
                num.shl_bits((value.e2 - r as i64) as u64);
                (num, den)
            } else {
                den.shl_bits((r as i64 - value.e2) as u64);
                (d.clone(), den)
            };
            let (q, rnz) = div_lead(&num, &den);
            d = q;
            out = (rnz, 0i64);
        }
        let (rnz, drop_bits) = out;
        if drop_bits > 0 {
            d.shr_bits(drop_bits as u64);
        }
        let n = dec_len(&d);
        if n == prec + 2 {
            break (d.to_decimal().bytes().map(|b| b - b'0').collect(), rnz);
        }
        // The estimate was off by one: a short D means the power of ten was too small
        // (x too big), a long one too big (x too small).
        x += if n < prec + 2 { -1 } else { 1 };
    };
    // Round to `prec` significant digits, exactly, ties-to-even. C's `%g` switches on
    // `X` (the style-E exponent); with `x` the leading-digit position (`v = 0.S * 10**x`)
    // the rules read: fixed style when `prec - 1 >= X` i.e. `prec >= x`, and
    // `X >= -4` i.e. `x >= -3`; the fraction then has `prec - 1 - X = prec - x` digits.
    let digits: Vec<u8> = {
        let mut digits: Vec<u8> = head[..prec].to_vec();
        // Compare the discarded tail against exactly half. Its first digit is
        // `head[prec]`; the rest is `head[prec+1..]` followed by the zero-padded
        // remainder digits, which are non-zero exactly when `rem_nonzero` is set.
        let t0 = head[prec];
        let rest_nonzero = head[prec + 1..].iter().any(|&b| b != 0) || rem_nonzero;
        let up = if t0 > 5 {
            true
        } else if t0 < 5 {
            false
        } else if !rest_nonzero {
            // An exact tie: round the last kept digit to even.
            digits[prec - 1] % 2 == 1
        } else {
            true
        };
        if up {
            let mut i = prec;
            while i > 0 && digits[i - 1] == 9 {
                digits[i - 1] = 0;
                i -= 1;
            }
            if i == 0 {
                digits.insert(0, 1);
                x += 1;
            } else {
                digits[i - 1] += 1;
            }
        }
        digits
    };
    // %g strips trailing zeros.
    let mut end = digits.len();
    while end > 1 && digits[end - 1] == 0 {
        end -= 1;
    }
    let digits = &digits[..end];
    let mut out = String::new();
    if sign {
        out.push('-');
    }
    if (prec as i64) >= x && x >= -3 {
        // Fixed style; `%g` then strips trailing zeros.
        let mut full: Vec<u8> = digits.to_vec();
        full.resize((prec + 4).max(full.len()), 0);
        let digit = |i: usize| (b'0' + *full.get(i).unwrap_or(&0)) as char;
        if x <= 0 {
            // The integer part is a plain 0; the fraction may lead with zeros.
            out.push('0');
            out.push('.');
            for _ in 0..(-x) {
                out.push('0');
            }
            for i in 0..prec {
                out.push(digit(i));
            }
        } else {
            let xs = x as usize;
            for i in 0..xs {
                out.push(digit(i));
            }
            let frac = (prec as i64) - x;
            if frac > 0 {
                out.push('.');
                for i in 0..frac {
                    out.push(digit(xs + i as usize));
                }
            }
        }
        strip_zeros(&mut out);
    } else {
        // Exponent style: d[.ddd]e±XX with `prec - 1` fraction digits; the fraction's
        // trailing zeros (and the point when they all go) are stripped, the exponent's
        // never are.
        out.push((b'0' + digits[0]) as char);
        let frac = prec - 1;
        if frac > 0 {
            let mant: String = (1..=frac)
                .map(|i| (b'0' + *digits.get(i).unwrap_or(&0)) as char)
                .collect();
            let trimmed = mant.trim_end_matches('0');
            if !trimmed.is_empty() {
                out.push('.');
                out.push_str(trimmed);
            }
        }
        let exp = x - 1;
        out.push('e');
        out.push(if exp < 0 { '-' } else { '+' });
        let mag = exp.unsigned_abs();
        if mag < 10 {
            out.push('0');
        }
        let mut mag = mag;
        let mut edigits = Vec::new();
        while mag > 0 {
            edigits.push(b'0' + (mag % 10) as u8);
            mag /= 10;
        }
        for &d in edigits.iter().rev() {
            out.push(d as char);
        }
    }
    out
}

fn strip_zeros(s: &mut String) {
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
}

/// Parse a decimal text exactly (the subset `%g` produces: optional sign, digits, `.`,
/// optional `e±XX`). `None` for inf/nan text — those never re-parse equal to a finite
/// value, so the round-trip test fails for them exactly as glibc's would.
pub struct Dec {
    pub d: BigUint,
    pub e10: i64,
}

fn parse_decimal_to_rat(text: &str) -> Option<Dec> {
    let mut t = text;
    if let Some(rest) = t.strip_prefix('-') {
        t = rest;
    } else if let Some(rest) = t.strip_prefix('+') {
        t = rest;
    }
    if t.eq_ignore_ascii_case("inf") || t.eq_ignore_ascii_case("nan") {
        return None;
    }
    let (mantis, exp10) = match t.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i64>().ok()?),
        None => (t, 0),
    };
    let (int_part, frac_part) = match mantis.split_once('.') {
        Some((i, f)) => (i, f),
        None => (mantis, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    let digits = format!("{int_part}{frac_part}");
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Dec {
        d: BigUint::from_decimal(&digits),
        e10: exp10 - frac_part.len() as i64,
    })
}

/// glibc's correctly-rounded `strtod`/`strtof`/`strtold` specialised to the round-trip
/// test: encode the exact decimal value into the binary format with `mant_dig`
/// significant bits, normals from `2^emin`, denormals down to `2^eden`, ties-to-even;
/// overflow to infinity is `None` (the text re-parses to inf, which equals a finite
/// original only if… it never does). The result is the *parsed* value as an exact
/// rational, so comparing it with the original is the round-trip test.
///
/// This also gives the non-canonical-datum behaviour for free: the parsed value is
/// always canonical (normal mantissas have the integer bit set), so it can never equal
/// a datum whose exponent is normal but whose mantissa lacks the integer bit — which is
/// exactly the bitwise comparison glibc's `STRTOF (buf) == x` makes.
fn encode_rational(dec: &Dec, mant_dig: u32, emin: i64, eden: i64, max_e2: i64) -> Option<Rat> {
    if dec.d.is_zero() {
        return Some(Rat::zero());
    }
    // The value as `n * 2^p` when `e10 >= 0` (n = d * 5^e10, p = e10), else as
    // `d / (5^-e10 * 2^-e10)`.
    let (n, p, den0): (BigUint, i64, BigUint) = if dec.e10 >= 0 {
        let mut n = dec.d.clone();
        n.mul_pow5(dec.e10 as u64);
        (n, dec.e10, BigUint::from_u64(1))
    } else {
        // 10**-t = 1 / (5**t * 2**t).
        let e = (-dec.e10) as u64;
        let mut den = pow5(e);
        den.shl_bits(e);
        (dec.d.clone(), 0, den)
    };
    // Compare `value = n * 2^p / den0` against `2^e2` exactly: `n * 2^p` against
    // `den0 * 2^e2` (shifts are linear, so this stays cheap for the
    // thousands-of-digits `den0` of a tiny decimal).
    let cmp_pow2 = |e2: i64| -> Ordering {
        let mut lhs = n.clone();
        let mut rhs = den0.clone();
        let d = e2 - p;
        if d >= 0 {
            rhs.shl_bits(d as u64);
        } else {
            lhs.shl_bits((-d) as u64);
        }
        lhs.cmp(&rhs)
    };
    // Binade search: the largest e2 with 2^e2 <= value.
    let mut lo = eden - 64;
    let mut hi = max_e2 + 2;
    let mut found = lo;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        // cmp_pow2(mid) == Greater means 2^mid <= value: mid is a valid lower bound.
        if cmp_pow2(mid) != Ordering::Greater {
            hi = mid - 1;
        } else {
            found = mid;
            lo = mid + 1;
        }
    }
    let mut e2 = found;
    // round(num * 2^scale / den), ties-to-even.
    let round_scaled = |num0: &BigUint, den0: &BigUint, scale: i64| -> BigUint {
        // Factor out the two's so the division runs on the odd parts: for the tiny
        // decimals od meets, `den0` alone is thousands of digits, and the schoolbook
        // division is linear in its dividend's bit length.
        let (ns, n_odd) = odd_parts(num0);
        let (ds, d_odd) = odd_parts(den0);
        let s = ns - ds + scale;
        let mut num = n_odd;
        let mut den = d_odd;
        if s >= 0 {
            num.shl_bits(s as u64);
        } else {
            den.shl_bits((-s) as u64);
        };
        // Fast path: far below one half, the result is zero.
        let mut twice = num.clone();
        twice.shl_bits(1);
        if twice.cmp(&den) == Ordering::Less {
            return BigUint::zero();
        }
        let (q, r) = divmod_long(&num, &den);
        let mut r2 = r;
        r2.shl_bits(1);
        let up = match r2.cmp(&den) {
            Ordering::Greater => true,
            Ordering::Equal => q.bit(0),
            Ordering::Less => false,
        };
        if up { q.add(&BigUint::from_u64(1)) } else { q }
    };
    if e2 < emin {
        // Denormal: the value rounds to a multiple of 2^eden (or to zero).
        let m = round_scaled(&n, &den0, p - eden);
        return Some(Rat { m, e2: eden });
    }
    // Normal: M = round(value * 2^(mant_dig - e2)) in [2^mant_dig, 2^(mant_dig+1)).
    let mut m = round_scaled(&n, &den0, p + mant_dig as i64 - e2);
    if m.bit_len() > mant_dig as u64 + 1 {
        // Rounded up to exactly 2**(mant_dig+1): shift back into the binade below.
        let mut half = m.clone();
        half.shr_bits(1);
        m = half;
        e2 += 1;
    }
    if e2 > max_e2 {
        // Overflow to infinity: the text re-parses to inf, which never equals a finite
        // value.
        return None;
    }
    // The encoded mantissa M is scaled: value = M * 2**(e2 - mant_dig).
    Some(Rat {
        m,
        e2: e2 - mant_dig as i64,
    })
}

/// `(x / 2^zeros, x's odd part)`: the number of trailing zero bits and the odd part.
fn odd_parts(x: &BigUint) -> (i64, BigUint) {
    let zeros = x.trailing_zeros() as i64;
    let mut odd = x.clone();
    odd.shr_bits(zeros as u64);
    (zeros, odd)
}

/// `5**k`, via the bignum table.
fn pow5(k: u64) -> BigUint {
    let mut x = BigUint::from_u64(1);
    if k > 0 {
        x.mul_pow5(k);
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_addresses() {
        assert_eq!(format_address_std(0, 8, 7, 0), "0000000");
        assert_eq!(format_address_std(19, 8, 7, b'\n'), "0000023\n");
        assert_eq!(format_address_std(16, 16, 6, 0), "000010");
        assert_eq!(format_address_std(10, 10, 7, 0), "0000010");
        assert_eq!(format_address_std(1, 8, 7, b'\n'), "0000001\n");
    }

    #[test]
    fn decode_type_strings() {
        // The default type string "oS" is ONE spec: octal short (2 bytes), width 6.
        let s = decode_type_string("oS").unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].kind, Kind::Oct);
        assert_eq!(s[0].size, 2);
        assert_eq!(s[0].field_width, OCT_DIGITS[2]);
        // A bare letter is a spec of its own; "c" is char.
        let c = decode_type_string("c").unwrap();
        assert_eq!(c[0].kind, Kind::Chr);
        assert_eq!(c[0].size, 1);
        assert_eq!(c[0].field_width, 3);

        // "-tS" alone errors (od.c: 'S' only follows d/o/u/x).
        let e = decode_type_string("S").unwrap_err();
        assert_eq!(e.message, "invalid character 'S' in type string ‘S’");
        let e = decode_type_string("q1").unwrap_err();
        assert_eq!(e.message, "invalid character 'q' in type string ‘q1’");
        let e = decode_type_string("f2").unwrap_err();
        assert_eq!(
            e.message,
            "invalid type string ‘f2’;\nthis system doesn't provide a 2-byte floating point type"
        );
        let e = decode_type_string("o3").unwrap_err();
        assert_eq!(
            e.message,
            "invalid type string ‘o3’;\nthis system doesn't provide a 3-byte integral type"
        );
        // dI is sizeof(int) = 4; fL is 16; bare f is 8.
        assert_eq!(decode_type_string("dI").unwrap()[0].size, 4);
        assert_eq!(decode_type_string("fL").unwrap()[0].size, 16);
        assert_eq!(decode_type_string("f").unwrap()[0].size, 8);
        // "oS" + "a": two specs across the string.
        let two = decode_type_string("oSa").unwrap();
        assert_eq!(two.len(), 2);
        assert_eq!(two[1].kind, Kind::Ann);
        // x2z carries the trailer.
        let z = decode_type_string("x2z").unwrap();
        assert!(z[0].trailer);
    }

    #[test]
    fn floats_match_gnu() {
        // Measured with GNU coreutils 9.4 (`od -t f…`), the exact strings FTOASTR gives.
        assert_eq!(float_text(FpKind::F32, &1.0f32.to_le_bytes()), "1");
        assert_eq!(float_text(FpKind::F64, &0.1f64.to_le_bytes()), "0.1");
        assert_eq!(
            float_text(FpKind::F64, &(1.0f64 / 3.0).to_le_bytes()),
            "0.3333333333333333"
        );
        assert_eq!(float_text(FpKind::F64, &f64::INFINITY.to_le_bytes()), "inf");
        assert_eq!(
            float_text(FpKind::F32, &f32::NEG_INFINITY.to_le_bytes()),
            "-inf"
        );
        assert_eq!(float_text(FpKind::F64, &f64::NAN.to_le_bytes()), "nan");
        assert_eq!(float_text(FpKind::F32, &(-0.0f32).to_le_bytes()), "-0");
        assert_eq!(float_text(FpKind::F64, &1e300f64.to_le_bytes()), "1e+300");
    }

    /// G12 review round 2, item 1: the native formatter (`-tfF`/`-tfD`'s speed) must
    /// be byte-identical to the exact-rational `FTOASTR` port. Both paths are called
    /// directly (not through `float_text`), so the test holds before and after the
    /// dispatch switches.
    fn assert_native_matches_exact_f32(bits: u32) {
        assert_eq!(
            ieee_text_native(bits as u64, 32, 23, 6, 9),
            ieee_text(bits as u64, 32, 23, 127, -126, -149),
            "f32 {bits:#010x}"
        );
    }

    fn assert_native_matches_exact_f64(bits: u64) {
        assert_eq!(
            ieee_text_native(bits, 64, 52, 15, 17),
            ieee_text(bits, 64, 52, 1023, -1022, -1074),
            "f64 {bits:#018x}"
        );
    }

    /// Every f32 sign/exponent combination on a deterministic mantissa stride (about
    /// 130k values; the exact path is slow, so the sample is wide but bounded).
    #[test]
    fn native_matches_exact_f32() {
        let mut n = 0;
        for sign in 0..2u32 {
            for exp in 0..256u32 {
                for frac in (0..(1u32 << 23)).step_by(32749) {
                    assert_native_matches_exact_f32(sign << 31 | exp << 23 | frac);
                    n += 1;
                }
            }
        }
        assert!(n > 100_000, "only {n} f32 values compared");
    }

    /// Random f64 (a fixed LCG walk over the whole bit space), the extremes of every
    /// exponent regime, and the hand-made edge files (the review's f32edge.bin and
    /// f64edge.bin, copied into tests/fixtures).
    #[test]
    fn native_matches_exact_f64() {
        let mut state = 0x243F6A8885A308D3u64;
        let mut n = 0;
        for _ in 0..20_000 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            assert_native_matches_exact_f64(state);
            n += 1;
        }
        // Structure of every regime: denormals, the smallest normals, powers of ten,
        // values near the fixed/sci boundary, the extremes of both signs.
        let edges: &[u64] = &[
            0,
            1,
            u64::MAX >> 1,
            1 << 51,
            0x000fffffffffffff,
            0x0010000000000000, // largest/smallest f64 denormal
            0x000ccccccccccccd,
            0x0010000000000000, // smallest normal
            0x3FF0000000000000,
            0x4059000000000000,
            0x43372037A0000000, // 1, 100, 1e10
            0x3EB0C6F7A0B5ED8D,
            0x3EA0000000000000, // around 1e-5, 1e-5 itself
            0x4340000000000000,
            0x434fffffffffffff,
            0x52b502f9a01fe340, // 2**65.., 1e100-ish
            0x7E37E43C8800759C,
            0x7FEFFFFFFFFFFFFF, // DBL_MAX below, DBL_MAX
            0x8000000000000000,
            0x7FF0000000000000,
            0x7FF8000000000000,
            0xFFF0000000000000,
            0xFFF8000000000001, // -0, inf, -inf, quiet nan, signaling
        ];
        for &bits in edges {
            assert_native_matches_exact_f64(bits);
            n += 1;
        }
        let f32e =
            std::fs::read("tests/fixtures/f32edge.bin").expect("the review's f32edge.bin fixture");
        for chunk in f32e.chunks_exact(4) {
            assert_native_matches_exact_f32(u32::from_le_bytes(chunk.try_into().unwrap()));
            n += 1;
        }
        let f64e =
            std::fs::read("tests/fixtures/f64edge.bin").expect("the review's f64edge.bin fixture");
        for chunk in f64e.chunks_exact(8) {
            assert_native_matches_exact_f64(u64::from_le_bytes(chunk.try_into().unwrap()));
            n += 1;
        }
        assert!(n > 20_100, "only {n} f64 values compared");
    }

    /// The exact-tie renderings the review checked (Rust and glibc round ties to
    /// even, so the native formatter must give the same digits), and one value whose
    /// 17-digit exact rounding differs from its shortest form (1e23).
    #[test]
    fn native_ties_and_boundaries() {
        // The exact ties the review checked, as Rust's `{:.*e}` renders them: ties
        // round to even (1.25 -> 1.2, 3.75 -> 3.8), as glibc does.
        for (v, prec, want) in [
            (0.125f64, 1, "1.2e-1"),
            (0.375, 1, "3.8e-1"),
            (2.5, 0, "2e0"),
            (3.5, 0, "4e0"),
            (12.5, 1, "1.2e1"),
        ] {
            assert_eq!(format!("{:.*e}", prec, v), want, "{{:.{prec}e}} of {v}");
        }
        // …and the same ties through C's `%.*g` rule (fixed style, ties to even).
        for (v, prec, want) in [
            (0.125f64, 2, "0.12"),
            (0.375, 2, "0.38"),
            (2.5, 1, "2"),
            (3.5, 1, "4"),
            (12.5, 2, "12"),
            (0.0001, 6, "0.0001"),
            (100.0, 3, "100"),
            (100.0, 2, "1e+02"),
            (0.5, 1, "0.5"),
            (1.5, 1, "2"),
        ] {
            assert_eq!(g_format_native(v, prec, false), want, "%.{prec}g of {v}");
        }
        // 1e23's exact value is 99999999999999991611392: at precision 17 it renders
        // down, and at 16 up (the shortest form 1e+23 comes from the loop stopping).
        assert_eq!(g_format_native(1e23, 17, false), "9.9999999999999992e+22");
        assert_eq!(g_format_native(1e23, 15, false), "1e+23");
        // The sign of negative zero survives.
        assert_eq!(g_format_native(-0.0, 1, true), "-0");
    }

    #[test]
    fn g_format_fixed_and_sci() {
        let v = Rat {
            m: BigUint::from_u64(3),
            e2: -2,
        }; // 0.75
        assert_eq!(g_format(&v, 1, false), "0.8");
        assert_eq!(g_format(&v, 3, false), "0.75");
        let big = Rat {
            m: BigUint::from_u64(15),
            e2: 0,
        }; // 15
        assert_eq!(g_format(&big, 1, false), "2e+01");
        assert_eq!(g_format(&big, 2, false), "15");
    }

    /// GNU coreutils 9.4 corpus: 512 f64 values through `od -tf`, captured 2026-12-07.
    #[test]
    fn f64_corpus_match_gnu() {
        let vectors: &[(u64, &str)] = &[
            (0x7afa16e527e10807, "2.4247143561442366e+284"),
            (0x762dd3bf313ddb65, "1.834415934086816e+261"),
            (0x59a2e67285a4e2a7, "6.247040042089152e+123"),
            (0xac8c809694963048, "-4.2700330585146003e-94"),
            (0xe033fa22bed4432e, "-2.678490215600151e+155"),
            (0x7bdf8899ca002493, "4.801637517436063e+288"),
            (0xc000a3f12ed57310, "-2.0800498637094123"),
            (0x64c28a76341d7ccc, "2.34788857185807e+177"),
            (0xa224f1b585d97545, "-3.354558468001682e-144"),
            (0xd2c14b7b7eea39f1, "-4.403779757920666e+90"),
            (0xca4d8f1fc4442bec, "-8.640128316626155e+49"),
            (0x9c92cf8d4d2df4f6, "-4.867529355706459e-171"),
            (0x219a28d9a663b8dc, "8.183380472832789e-147"),
            (0xb7b31b1afadd154f, "-2.1932475111625974e-40"),
            (0x692af44fee289428, "4.029729892122816e+198"),
            (0x0db1f1216fe0fd53, "1.051071677658307e-242"),
            (0x13f373ea674f7819, "1.4445916171202025e-212"),
            (0x44e57fc37678d961, "8.122121377230667e+23"),
            (0x1054ccc23b10b817, "5.358994224620254e-230"),
            (0x01ac1cf45a2fe3f4, "1.3118468359261886e-300"),
            (0xf365ecce86ba9a2e, "-7.664901401249876e+247"),
            (0xe8515d48c9871748, "-3.1689602752456986e+194"),
            (0x0bdb08f5d5f5cc2f, "1.4749932269415181e-251"),
            (0x419c07187a95f59d, "117556766.64644475"),
            (0x4fd5d2b65edb5d88, "3.9483465516096103e+76"),
            (0x6eea2dadfdd7c089, "1.9379852176726584e+226"),
            (0xcdcf253dd87e1f2e, "-6.560002682095332e+66"),
            (0x43e4997924b956a2, "1.1874806006644281e+19"),
            (0xf240bff1b2e2c213, "-2.233755733210852e+242"),
            (0x52b31dccb507bf57, "2.4338002739643704e+90"),
            (0xe6ce24c5b8a79e9e, "-1.639468390558567e+187"),
            (0xade81a5253b49ceb, "-1.5145342697500995e-87"),
            (0x441ace5ab2a2a83e, "1.2362118486196063e+20"),
            (0xa8929796b0582145, "-3.019889777043485e-113"),
            (0xe70a2970aef3ca92, "-2.276649554349244e+188"),
            (0x22b7f84f99dd59aa, "1.965664704454526e-141"),
            (0xa6a1546bad85aacc, "-1.3107640541291096e-122"),
            (0x3f7e16d43c54ec9f, "0.007345990224446513"),
            (0xa194689a0187f9b2, "-6.384330147780908e-147"),
            (0x957069c6f42daba4, "-2.044918560954378e-205"),
            (0x70eccaa95fb42c27, "9.154468409566116e+235"),
            (0x9cbd149147ca98da, "-3.009968631983681e-170"),
            (0xc37e1d1f13cfd9f3, "-1.3562029783840338e+17"),
            (0x383e0559af6cbf63, "8.822349512260874e-38"),
            (0xe7ce64362555ffec, "-1.0832749326826857e+192"),
            (0x3c9fcf00b4cbd511, "1.1035826601965026e-16"),
            (0x93b8402ab22c4e58, "-1.1255544195082818e-213"),
            (0xb2229b6a94c89c3c, "-3.450877570263909e-67"),
            (0xb1007cc2bc1cc699, "-1.1664384220147e-72"),
            (0xe8f69aef375391d1, "-4.22440715700577e+197"),
            (0x63f56dc175b9eb7a, "3.312485742944105e+173"),
            (0xf357cb6196f4a319, "-4.15922358498493e+247"),
            (0x62423a217814edfa, "2.0992519946814474e+165"),
            (0x8bb42c598106c826, "-2.7515620638896406e-252"),
            (0x2e9f478df395acf4, "4.0253269462453802e-84"),
            (0x774d3195c0524656, "4.70668562106105e+266"),
            (0xdc8349d556ee529a, "-4.486260623128693e+137"),
            (0xb5bc3f16fee4a7e0, "-7.549610040914745e-50"),
            (0x4635dc2947600d19, "1.7319280179787027e+30"),
            (0xabd194eeb4a67dbc, "-1.2861272581279508e-97"),
            (0x0e1ebd398b47d025, "1.1524854817038281e-240"),
            (0xd8d2ff667fd82951, "-7.665109289335637e+119"),
            (0x286e8407b740b891, "6.1957744145595975e-114"),
            (0x83ba4751ea1d956e, "-1.0533345194301694e-290"),
            (0x9bf154e482c76d8e, "-4.3796708006060925e-174"),
            (0xccff4b77b63b34ea, "-8.046207572476982e+62"),
            (0x7de5cf6342961d65, "2.8527488780367157e+298"),
            (0xb2957ad4e3b79e0f, "-5.099074997790725e-65"),
            (0x8d6fa999d428b36b, "-5.7964057134391685e-244"),
            (0x1c7a4823cb768a08, "1.7001902574644934e-171"),
            (0x742a132a7c6bca06, "3.733778058542404e+251"),
            (0x0bfce8a92670cf7e, "6.3089074369097795e-251"),
            (0x17e2d5d3bc53bfd9, "1.2901032349135262e-193"),
            (0x137af4a2bf88672e, "7.819378613230944e-215"),
            (0xf3d90616e33ccc4c, "-1.1197716000927897e+250"),
            (0x7068d50920178587, "3.084191516784965e+233"),
            (0x100a25852f37e3d1, "2.1051738151267985e-231"),
            (0x84c35f28f8a5bba1, "-1.0177527452182556e-285"),
            (0x5d69e3585afbdd15, "9.865238703700032e+141"),
            (0x2a3cf02544203acd, "3.1543586329267365e-105"),
            (0x6744fca024ab2adf, "2.922092089178999e+189"),
            (0xf843f5f5ddfa89c8, "-2.1090344869902796e+271"),
            (0xa2ea2330029d0302, "-1.7147281229166024e-140"),
            (0x80d15d3669ef92d4, "-9.890926249307847e-305"),
            (0x76b4a694eac8c323, "6.502662330135353e+263"),
            (0x8ab991a05d0e3270, "-5.321510965659229e-257"),
            (0xb816f9e16c01b26a, "-1.6880169345194196e-38"),
            (0x6293d7bbb5a0fa55, "7.313050222998951e+166"),
            (0x1d784e343914ae45, "1.0304494480158134e-166"),
            (0x473c35d7b0d7e9af, "1.464763685332936e+35"),
            (0x97da2982e121d4fa, "-8.95975815911524e-194"),
            (0xad31d8a10921ac78, "-5.475543699476723e-91"),
            (0x45cd39376f02c105, "1.8088471668961272e+28"),
            (0xf4bb1eddef85f172, "-1.988360991012726e+254"),
            (0xc2f9161899e6cf36, "-441323083427059.4"),
            (0xb0ef9aafc2e840f7, "-5.5898026340756995e-73"),
            (0x2dcbcf2dd9630e2a, "4.368589448725572e-88"),
            (0x59a47a16c26db7a8, "6.768191716953365e+123"),
            (0x7fdc3ea570a4a602, "7.933644485064439e+307"),
            (0x7e80ed5ee5b877d2, "2.2672089821380624e+301"),
            (0xf1e43880cd430df0, "-4.213500683147859e+240"),
            (0x6ded873c2ddccfae, "3.3355289638142807e+221"),
            (0x9fe476e69c7abdf9, "-4.769715260157625e-155"),
            (0x1172e723a5646290, "1.2767074622386356e-224"),
            (0xf68479e612a67749, "-8.059626059961971e+262"),
            (0x14338c3b2d24a427, "2.3226322386391217e-211"),
            (0xe976940fc5357ad6, "-1.0801638534969965e+200"),
            (0xe81426fce9117a21, "-2.2985914144303067e+193"),
            (0xbd5b6636ecc3f8be, "-3.893671246676966e-13"),
            (0xd69e6cddf9240f70, "-1.7863755874619207e+109"),
            (0x02bf85e8007efb04, "1.9280255782195886e-295"),
            (0xb0d3ec331217a2f5, "-1.7618473000739036e-73"),
            (0x3bcfb2eef2c37a68, "1.3425031147676483e-20"),
            (0xc7176f5a76f7e985, "-3.0420335641467814e+34"),
            (0x26b7d49ab600b078, "3.604911963102299e-122"),
            (0x02e3d0c193bbc7d8, "9.695680041202369e-295"),
            (0x6ca9185323b4dbec, "2.7034257065722965e+215"),
            (0x7bee33d55cf8762b, "9.19789365879033e+288"),
            (0x37378d7a5164c655, "1.0561372485102947e-42"),
            (0xaa7599fe15933f56, "-3.7674377682723025e-104"),
            (0xd73ef12aaa6df93e, "-1.8603197213419268e+112"),
            (0x559857740402c2e8, "2.1807600796746884e+104"),
            (0xc79b2809105a401a, "-9.024257899450575e+36"),
            (0x1541ab687712d7df, "2.7518121366180113e-206"),
            (0xa5dc4b2cd5298c2c, "-2.612346917109156e-126"),
            (0xda557f7da4a70e98, "-1.4552461753294833e+127"),
            (0xdec8ffd36ee93597, "-3.9957294520609415e+148"),
            (0x7863f0b9b8b7a359, "8.427495472789223e+271"),
            (0x6e29a8433d30ea36, "4.6372163537463566e+222"),
            (0xfa0c9f686225a834, "-8.118137133122255e+279"),
            (0xc71c9f78883e76c9, "-3.7154691177733296e+34"),
            (0x82bf6aa230164330, "-1.9215097051308927e-295"),
            (0x2fef56cef54aec87, "8.457803453357e-78"),
            (0x373524ec6251b8fe, "9.481401516526293e-43"),
            (0xd6dd6e641fb21897, "-2.764818492798196e+110"),
            (0xf891c047d16757d6, "-6.0017963917454e+272"),
            (0x0f9522f778c1ace1, "1.3295303884165036e-233"),
            (0x2aa150de843bbf20, "2.415997318635683e-103"),
            (0xc3fc7983fc6920f7, "-3.282905960580379e+19"),
            (0x75b3103e3b0c235b, "9.159626778877958e+258"),
            (0xda17db5d5326867d, "-1.0093274473431285e+126"),
            (0xe5d51c506bfe21ae, "-3.503950889933903e+182"),
            (0x830f5b750f92fd15, "-6.137228343826092e-294"),
            (0xa9fa33fadc601f96, "-1.7851443205578068e-106"),
            (0x2f51b25bea68ee6e, "9.328113635197142e-81"),
            (0x6dce97438b4821a1, "8.638905628844688e+220"),
            (0x67fd88ca3963228c, "8.421790799602012e+192"),
            (0x83b24b661580db11, "-7.333062205742658e-291"),
            (0x63dbb53196a04431, "1.0707778605288114e+173"),
            (0x25fa54548ff63582, "9.723957146391109e-126"),
            (0x42330c969e1e221b, "81815576094.13322"),
            (0xf9d2cff7c4fe8bf3, "-6.66959734922949e+278"),
            (0xa98cf824801fbb50, "-1.5418768199943397e-108"),
            (0x26c5e2a0d58fb24c, "6.621305205230034e-122"),
            (0x4463e7b407d816d8, "2.9374729259498267e+21"),
            (0x5a6c5a7e4e276453, "3.838616298636514e+127"),
            (0x976c0f1cbb7d21ac, "-7.5073302047333775e-196"),
            (0xc3ea1cd0f37459f8, "-1.5052867907053666e+19"),
            (0x151481c9102572e3, "3.992129101514217e-207"),
            (0xd3043f9a9e96a0ed, "-8.249365468087469e+91"),
            (0x5e5604591a7e901b, "2.749259591720578e+146"),
            (0xa53edd8a11d90272, "-2.783002614063912e-129"),
            (0x0b34598a9bf95f56, "1.0842344665333007e-254"),
            (0xe67134ba51fa31a6, "-2.924397862124989e+185"),
            (0x89c424352b36f785, "-1.2792758860793042e-261"),
            (0x2e5b4340cb7d6c9a, "2.1927555718696758e-85"),
            (0x012056a8e7cb6c53, "2.9781526242790866e-303"),
            (0x34c187c013461bd8, "1.4298797385412606e-54"),
            (0xfd5faa57dbf6ecbf, "-8.089483260883708e+295"),
            (0x9d10cb338fba9e56, "-1.1124750080117066e-168"),
            (0x25712b894b10e287, "2.4770442313830227e-128"),
            (0xd6c98b617e3cbbe4, "-1.1998448710975222e+110"),
            (0x096384da3faaf18b, "1.9370925471475624e-263"),
            (0x40dc5d782a202beb, "29045.87757114686"),
            (0xb130a4588abd5b70, "-9.419024642664268e-72"),
            (0x5889b48beddf5668, "3.241084223070261e+118"),
            (0x6d376c93f1ffdfb4, "1.291993692488758e+218"),
            (0xc6315d63db54bc84, "-1.375781588073391e+30"),
            (0xba08d49f20b006ed, "-3.9175705184573e-29"),
            (0x2540f8b1c63db14c, "3.060491240217693e-129"),
            (0x520e6a272d30fd0b, "1.890739660991365e+87"),
            (0xa17c402e9a5b20e7, "-2.2093855909953358e-147"),
            (0x367df6f99741aa0c, "3.280433788227872e-46"),
            (0xe1b2d0698e66f728, "-4.2321530991708154e+162"),
            (0x80d54adbf9e5049c, "-1.2128564494421326e-304"),
            (0xf94e38549e57fc53, "-2.0925752913604601e+276"),
            (0x39c651698bc8bf9b, "2.2007263624751386e-30"),
            (0xe7ebd42cffea2e39, "-3.967728142763879e+192"),
            (0x4fe9bdf61c9b9b9c, "9.314763128553609e+76"),
            (0x3aa37fd08f3a51a4, "3.1502779611884734e-26"),
            (0xba53be84232bcdb8, "-9.968275486870146e-28"),
            (0x49480a8ba10e7461, "1.072273041907629e+45"),
            (0x3c614b2a3f54ae8e, "7.499909284737906e-18"),
            (0xe0c7ff43a1e28028, "-1.6473541261574797e+158"),
            (0x8c78424bb02ab22e, "-1.3553014446974639e-248"),
            (0xab54deda310549a2, "-5.963684398808697e-100"),
            (0xb7244f3d5f7e49f7, "-4.553554163139843e-43"),
            (0xcd5c857a79f76e61, "-4.693209383262868e+64"),
            (0xe1bc94cf40691de1, "-6.429237409396929e+162"),
            (0x086b8c6bcb92b8e2, "4.171691085291145e-268"),
            (0x5ff0c93dc5c05751, "1.406654930701447e+154"),
            (0x1e4bca5dfee0f73a, "9.651807785056721e-163"),
            (0x121856fbfdffb156, "1.6833712076871006e-221"),
            (0xc5f035ce1242e050, "-8.02689019189904e+28"),
            (0x6cb7eb917de9dc2b, "5.153728256842558e+215"),
            (0xaafb6a3ddbdf1508, "-1.2240236967733002e-101"),
            (0x6c2d55d336fb27b2, "1.2344593875102201e+213"),
            (0x6fe0e97f08ccf9fb, "8.20510403390681e+230"),
            (0xb3c3844ac151f928, "-2.429062619171824e-59"),
            (0xd637cdea129984a0, "-2.18381001862825e+107"),
            (0x58958cf16327fad6, "5.434465477239133e+118"),
            (0x32e567cae5bbbaec, "1.6260544238031868e-63"),
            (0xd54065afdd955c69, "-4.590696939070957e+102"),
            (0xb16aefb13c8593d1, "-1.2196323586805645e-70"),
            (0x92a7aa9c52e20c4c, "-8.380428764640817e-219"),
            (0x0582c078646e9ec8, "4.0353191808915704e-282"),
            (0xff965291e4a3a6b6, "-3.9188549304760926e+306"),
            (0xdebb316c3ecb0c68, "-2.1731811637515022e+148"),
            (0xf930dfd025d6abbc, "-5.842262078216199e+275"),
            (0xa50f2adefdf8612b, "-3.5127995451307558e-130"),
            (0xce64a1ae02ede760, "-4.449806371656932e+69"),
            (0x3ba9160bae8b1529, "2.656095819889277e-21"),
            (0xef6b38182d1a0a1f, "-5.158468572693679e+228"),
            (0x8b6d1f2963c28e5d, "-1.2412828782918507e-253"),
            (0x5791b90f4a918f21, "6.819505907325163e+113"),
            (0x019b7c0b2bb7c518, "6.41258158547131e-301"),
            (0x336e80bba0ec7edc, "5.9318681992627576e-61"),
            (0x58e78496a131f97c, "1.8977860906415913e+120"),
            (0x5fcc86ce3f50058c, "2.988116929712241e+153"),
            (0x5e9134ea7406a288, "3.437759903916592e+147"),
            (0x2ea9f3f8fbfabadb, "6.679732725605235e-84"),
            (0xa9481f6cca12bf85, "-8.024509114935555e-110"),
            (0xe1888b50cd35a850, "-6.901390470922725e+161"),
            (0x2c2a941cd65b696e, "6.221611970437854e-96"),
            (0x8989cd9d072d0047, "-1.0242995470849764e-262"),
            (0x110e3fd56742fd0c, "1.5961338978891715e-226"),
            (0xdd561c0f68884cca, "-4.212685749304471e+141"),
            (0xa4bf1eec556fd4e8, "-1.0961060428341449e-131"),
            (0x4ab83a1c88091ec2, "9.064396040163667e+51"),
            (0x4a2457a036ccaebe, "1.4865143918312406e+49"),
            (0x61f6f325d6eb01bc, "8.25993235320661e+163"),
            (0x2f4a88b40041a1a3, "6.9931661088467725e-81"),
            (0x520cc7b9110bdfb3, "1.7891307645182076e+87"),
            (0x12f4f50843f9af01, "2.3747369726508385e-217"),
            (0x27bd53cfac02e76d, "2.907468902272566e-117"),
            (0x0778425161c453aa, "1.1210830941900726e-272"),
            (0x9a567005291c0b7a, "-8.448869803221175e-182"),
            (0x97020425775c944e, "-7.531751315701681e-198"),
            (0xed36e421e93e4ca9, "-1.2625958161755977e+218"),
            (0xae107059263e6818, "-8.26366993748703e-87"),
            (0x2c1acd49604a9d99, "3.136945640386914e-96"),
            (0x9dd82427dc420782, "-6.550309737025522e-165"),
            (0xbec9c8060c07ad45, "-3.0733754956457036e-06"),
            (0xc918e9829180d9cf, "-1.3888986937540647e+44"),
            (0xda9f4be4e76b0d77, "-3.389638690077447e+128"),
            (0xe554401cc0430267, "-1.3129611044739847e+180"),
            (0x332c79a4e9198bc1, "3.460965508548019e-62"),
            (0x6518700ad01a9df6, "9.902780405351189e+178"),
            (0x427c2453a4f34a54, "1933896732468.6455"),
            (0xc088730e36bc3639, "-782.3819403366134"),
            (0xeedcb154a70073e7, "-1.0620577972516264e+226"),
            (0x7b36ca3c77c2b34d, "3.388909328524772e+285"),
            (0xeaa213a5ed657794, "-4.534061661483354e+205"),
            (0xd12a9906c3268d7e, "-1.0091921846979022e+83"),
            (0x4b539d611a9c0b78, "7.514884184633373e+54"),
            (0x88b2f4f4296d0109, "-9.186076082739663e-267"),
            (0x49ba02f465d892f4, "1.4849965158597957e+47"),
            (0x25866e1b4b462f75, "6.471770949581272e-128"),
            (0xed37f0ca6c29466b, "-1.3204796236616094e+218"),
            (0x4bf95ce46d0e4516, "9.950328480304754e+57"),
            (0x0ebe26e4b938fec8, "1.1575999915674205e-237"),
            (0x3c6b6a6ee068adf8, "1.1889688167434629e-17"),
            (0x5181d57c8d398668, "4.33067805641959e+84"),
            (0x496200801effff19, "3.211656087380533e+45"),
            (0x3e96cda7c3239cc2, "3.397962614740552e-07"),
            (0x15a05fc8ec8a88f1, "1.632044409610023e-204"),
            (0xaf511628366c2448, "-9.006490190737252e-81"),
            (0x90a63641b3258b33, "-1.8313012479566153e-228"),
            (0x53601cc2f0c383ec, "4.201143770658314e+93"),
            (0xdb60ebf40a4483fd, "-1.5013844475548045e+132"),
            (0x080e11ccbe2254ec, "7.1147647296302706e-270"),
            (0x3e05a73bc5eb5cc5, "6.301926860897011e-10"),
            (0x149a1284432ed70f, "1.9826355176031557e-209"),
            (0x51fb459cbaf7319a, "8.476850557914511e+86"),
            (0x5997c78653657226, "3.92987748507901e+123"),
            (0x959813a3e59fd740, "-1.1998867911422282e-204"),
            (0x66d47a1fa619d3c7, "2.2274328176041667e+187"),
            (0xa85b846d8591932b, "-2.7934918879169008e-114"),
            (0x0264707d3baad942, "3.90663343746138e-297"),
            (0x18094ae71c4b8827, "6.929566619754534e-193"),
            (0x07c37a5b3b0e612c, "2.88042959198633e-271"),
            (0x1df37a6bd987c825, "2.114031132988292e-164"),
            (0x85a558f935f5f1cc, "-1.837562655968584e-281"),
            (0xb8493de13e213a56, "-1.4835748563267865e-37"),
            (0x26499b6d4f9ce970, "3.026305864247872e-124"),
            (0x556f194de5f96455, "3.482673715869307e+103"),
            (0x4cec2749a51b15e0, "3.619270238057414e+62"),
            (0x51faf47d06f5477f, "8.378352582131633e+86"),
            (0xf9542e3d6d847816, "-2.794799424883796e+276"),
            (0x662e84a5a6b3dc1e, "1.6209350335796184e+184"),
            (0xd2b856788dd60ed7, "-3.098557959430911e+90"),
            (0xbf99eb58f55f9e67, "-0.025311841942225046"),
            (0xfbec1642e317bf8e, "-8.553632077003532e+288"),
            (0xbfb42dcd0b75017c, "-0.07882386712754469"),
            (0x1df8c93e0083d033, "2.690113564935869e-164"),
            (0xbc0b92f760a40954, "-1.8684928266308427e-19"),
            (0xb7a3cd5e72464780, "-1.1365918237398053e-40"),
            (0x156fd0ad731d397b, "1.981923555483547e-205"),
            (0xdfc9dfc35ef04deb, "-2.710270517636711e+153"),
            (0xe92166653a2258f8, "-2.6013330666795827e+198"),
            (0xfc1185a8cd55b9ca, "-4.268960862997145e+289"),
            (0x2ac6faeb523d3bb8, "1.2825207703648245e-102"),
            (0xa3b69ad68f17e21c, "-1.2148519234673963e-136"),
            (0x6131c4a9a6095933, "1.561282449471519e+160"),
            (0xf1fc273c6dab14de, "-1.1732898923813048e+241"),
            (0x76ae56038758df7d, "4.776221014096888e+263"),
            (0x37584d79c0839e2c, "4.3590720977008984e-42"),
            (0x250c8feecadc1ff7, "3.2191714782316198e-130"),
            (0x6cf9fa50fe11622d, "8.955281390104422e+216"),
            (0x16ab2a4b24c8bdfa, "1.7744588636411167e-199"),
            (0xfdc812b757390c06, "-7.87187030887542e+297"),
            (0xa45c00db4198faa1, "-1.5411036670817654e-133"),
            (0x6dca8d92a478ac51, "7.498609584000885e+220"),
            (0x86969c402856e4cc, "-6.377513096467528e-277"),
            (0x9acfdb2909b566c6, "-1.5354127203633976e-179"),
            (0xed13a9f51834d781, "-2.711480325101231e+217"),
            (0x6d673b8cf3377464, "1.0251444015824523e+219"),
            (0x0adee2a5112384e6, "2.5712006318157652e-256"),
            (0x5d602bccd2b03829, "6.162364449064609e+141"),
            (0xfa7ab8a209c60680, "-9.700905684125648e+281"),
            (0xba932e46b5343b82, "-1.5494099719812588e-26"),
            (0xdf84ccd2543a672d, "-1.3617360161482128e+152"),
            (0x783b7394be93d9d2, "1.4502471198583572e+271"),
            (0xb9d1307803e5d334, "-3.389997859803985e-30"),
            (0x9889522eac83167c, "-1.775963476321221e-190"),
            (0x4c4a6fa3326ad358, "3.3188397672460156e+59"),
            (0x411b3eda86e4fe65, "446390.63173291675"),
            (0x24636c98eae95425, "2.137938740847889e-133"),
            (0xd2ee91a5c606e072, "-3.1135010944084918e+91"),
            (0x9ba4b9010ba22e32, "-1.636433244916904e-175"),
            (0xfa2cb90650523f38, "-3.258607388285375e+280"),
            (0x260671327e768c30, "1.657665102873396e-125"),
            (0x2235eb6d36712123, "7.021588974800633e-144"),
            (0x659dc19f454a6806, "3.0868595423436567e+181"),
            (0x4cf7a74dede076a4, "6.081561892215143e+62"),
            (0x3f3b4b435ac35395, "0.00041647333524724137"),
            (0xf89517231982f566, "-7.130836517553714e+272"),
            (0xdc6a48e1b78447fd, "-1.528378686088562e+137"),
            (0x8d4d983df8d50525, "-1.354463828309606e-244"),
            (0xccb72ff6217fd0d4, "-3.7260633910562395e+61"),
            (0x409ce036bce1310b, "1848.0534548937019"),
            (0x335f21d4819db7e5, "3.027122466527453e-61"),
            (0x4f2654e542bdbe88, "1.9728281487354576e+73"),
            (0x176ca9a76376bf18, "7.668847242979642e-196"),
            (0x230d8359befc9cf4, "7.744737103530839e-140"),
            (0x95dff29e4a5537f9, "-2.5474338513531093e-203"),
            (0x181f0adb04718738, "1.7009758066634555e-192"),
            (0xadd7c4b5e35e783f, "-7.467603139212828e-88"),
            (0x00115bf000f79a23, "2.4140842756171897e-308"),
            (0xa53a2ae988c7f65a, "-2.359425106254686e-129"),
            (0x04348bf0fb5436a6, "2.1083615998122785e-288"),
            (0x5952c090e8ff1ba2, "1.9369157985787076e+122"),
            (0xaf00e700b341f520, "-2.784186971188603e-82"),
            (0x629f6183997ccf62, "1.15654679125497e+167"),
            (0x1ebd368961f7958b, "1.2986705292655411e-160"),
            (0xec0d50f45c85d991, "-3.0841469373781167e+212"),
            (0x2080b795d8ce6c6a, "3.989825706235485e-152"),
            (0x2304f20019cd7798, "5.496407216447992e-140"),
            (0x8f697d9f011ea334, "-2.0042656130271658e-234"),
            (0x0cd3ec5213339cb0, "7.123625429258266e-247"),
            (0x564611b3e12fb703, "4.0492453811214685e+107"),
            (0xb050038674d29505, "-5.531904811936806e-76"),
            (0xdbcbbd411c2c2a1a, "-1.5751546150422016e+134"),
            (0xaaef8f8d500bd45e, "-7.0456131486875925e-102"),
            (0x32bdfa86bf4f14dc, "2.8466400365670474e-64"),
            (0x96905214f0f4293a, "-5.330400747366806e-200"),
            (0x5eba4447c8e62445, "2.0991512619417387e+148"),
            (0xd4172acc5dc7bf19, "-1.237119950607466e+97"),
            (0xf524b6a2fa699229, "-1.943829773582073e+256"),
            (0xf4f08273c12cbad4, "-1.9366553201357267e+255"),
            (0x6b2e575dde9d1fcd, "1.9482328569311214e+208"),
            (0x265460c919e16beb, "4.816646944739598e-124"),
            (0xb0023b08a91ec9eb, "-1.9680317779851053e-77"),
            (0x643602124231c923, "5.443270008335106e+174"),
            (0x033815289a4d2550, "3.7707567777951943e-293"),
            (0x6659e5d8d8607e8e, "1.1004261424048485e+185"),
            (0x88add36b9ac894a1, "-7.226480571496097e-267"),
            (0xae7b632391ee69f9, "-8.811094113683142e-85"),
            (0xf1baad5e375193e2, "-6.948596893635424e+239"),
            (0x1b60d44c84b8d489, "8.306124083469767e-177"),
            (0x4e08e1904364e06e, "8.38491665123958e+67"),
            (0x7900f5e76daf8af7, "7.34017327078266e+274"),
            (0xf564e816d6aae9c9, "-3.139132799716619e+257"),
            (0x42ea94570fe08d9c, "233795345122412.88"),
            (0x680a653db3097da8, "1.5053472100296707e+193"),
            (0xdb0deed8ebaab380, "-4.1497157435352784e+130"),
            (0xa78600b6b5bdb30f, "-2.726650196814441e-118"),
            (0xe234257498af3a0c, "-1.1601473745126495e+165"),
            (0x26e61c2175b98736, "2.675705126443786e-121"),
            (0xb42f262a81cb8bfc, "-2.4811678556945435e-57"),
            (0x29403fe9053828b9, "5.405496436298808e-110"),
            (0x10f6602df353b5b2, "5.903369008098603e-227"),
            (0xeb03bd60e0c2eabf, "-3.1687566401456806e+207"),
            (0xf7655c5a9ec931ef, "-1.3775355838730873e+267"),
            (0x95e8b7b8ced65fdd, "-3.9418523646445243e-203"),
            (0x8a4c0ffd0f616fbf, "-4.5628837691861425e-259"),
            (0x4fcaf3f760f20695, "2.4382370489793786e+76"),
            (0x01da1190ba687997, "9.73155584624519e-300"),
            (0x4f26ceaaffe26b4a, "2.0148502655637258e+73"),
            (0xb932d1e880607592, "-3.624591284679812e-33"),
            (0x17e69cf9d4aa14a6, "1.548868591497317e-193"),
            (0x83c6753ad44a5e69, "-1.8003788223719084e-290"),
            (0xb34b5b568d639ff6, "-1.3300134265368626e-61"),
            (0xf23a35bf18768ccb, "-1.7476830579336364e+242"),
            (0x1112ce2f58810808, "1.9845684115224976e-226"),
            (0xc2067ead5fadbde9, "-12076821493.71773"),
            (0x4b514d65d8d53dbc, "6.628937928031549e+54"),
            (0xf79cb3fb0a4e9ef6, "-1.4808265608289089e+268"),
            (0x0a99c69416bcbbcc, "1.3411400774942885e-257"),
            (0x913898befdb339f8, "-1.0382919200814085e-225"),
            (0x6723a5121a4382ee, "6.838094142388547e+188"),
            (0xef412c019eddf3c3, "-8.135890199857772e+227"),
            (0xa8ef04553bcaff67, "-1.6121682543859397e-111"),
            (0x75daa1350a023100, "5.118029765909188e+259"),
            (0xc43ba83c1a61ed6f, "-5.1018468329503005e+20"),
            (0xdaaa5c58cc820e6c, "-5.710124772148123e+128"),
            (0xd87fabe677613dba, "-1.9966721015530517e+118"),
            (0xd1580ffbf472ecef, "-7.303960986024913e+83"),
            (0x05614bf2c4cd1477, "9.305434529278357e-283"),
            (0x7f04fbfd46d126de, "7.195166048644602e+303"),
            (0x4cc0e72f734f01b7, "5.432436538007303e+61"),
            (0x314089a1323fd501, "1.8719917801383303e-71"),
            (0x080b326262473000, "6.435049985444067e-270"),
            (0x8d6713516d3b9277, "-4.224389120464015e-244"),
            (0x1137d4199da5831b, "1.0058662913825108e-225"),
            (0xcc86652b23a3b9e5, "-4.498460252436897e+60"),
            (0x0a8fad198acb2cf7, "8.240743628079765e-258"),
            (0x072f73769c612b5a, "4.542017596674407e-274"),
            (0x4e618067211aca50, "3.774731932916864e+69"),
            (0x9f8c114c4bbba936, "-1.0221557801703773e-156"),
            (0x17660e7c10678efd, "5.9013451532333715e-196"),
            (0xc26da3b106e513de, "-1018402715432.6208"),
            (0x8c0a020053af7d28, "-1.1351611763005995e-250"),
            (0x5cbe6101c37f023a, "5.652629766245456e+138"),
            (0xdd3db97db52e2545, "-1.4159034276603244e+141"),
            (0xfa0a3569ccdea42a, "-7.433452454779655e+279"),
            (0x72d071bcefe4d720, "1.1228237591717662e+245"),
            (0xd69277af6b205889, "-1.0842939528099612e+109"),
            (0xabf607f96c94a44e, "-6.446419526982303e-97"),
            (0xffa06aebc39bc293, "-5.764436450555523e+306"),
            (0xc126e6208a23edb5, "-750352.269805363"),
            (0xa56a79280c9adbcc, "-1.909586807906339e-128"),
            (0xfe7aa16efabe08f7, "-1.7834322970364586e+301"),
            (0x2404afd614f594a1, "3.557677186259404e-135"),
            (0x6af2b676e14cdbe6, "1.501947262623891e+207"),
            (0xcb8669401a8de7f0, "-6.868992705296674e+55"),
            (0x3587991ddca4a18f, "7.884025090974198e-51"),
            (0x72d43169a8ab340a, "1.3787887477077297e+245"),
            (0x66c5d4f9459a183e, "1.1874065130555416e+187"),
            (0x043f04ecb2386208, "3.1829899642727892e-288"),
            (0x39386f75a1f4cb59, "4.706084676475714e-33"),
            (0x59319442d5c87ae9, "4.539374457488991e+121"),
            (0x22acfd4f209c69b3, "1.1886461980743098e-141"),
            (0xe0643d9499ddca3d, "-2.1710511172824114e+156"),
            (0x73d91d220accba3c, "1.1237995704084737e+250"),
            (0x797936e0c8d348a9, "1.3967674493109722e+277"),
            (0xff6a726a16893d8f, "-5.803645848517711e+305"),
            (0x81cdf722d6cf37c8, "-5.593118926250437e-300"),
            (0x9dea7985c99a3f24, "-1.436691062504345e-164"),
            (0xbc8d07141c8884a3, "-5.035494699423705e-17"),
            (0xbbc1fc76356ace03, "-7.617442985955331e-21"),
            (0x2ae0f9a2bf09f69f, "3.789525484973204e-102"),
            (0xe2b13eb6476fe235, "-2.5422603314749565e+167"),
            (0xda7ed0d4e1893d34, "-8.343934710007499e+127"),
            (0x26033753470e91a2, "1.4193757917644103e-125"),
            (0xe6bb0081704f2f23, "-7.342988720634104e+186"),
            (0x7034f3c8e2fea023, "3.252880004362533e+232"),
            (0xb9198a87618f6cef, "-1.2297605928282326e-33"),
            (0xc664ef28543e52f5, "-1.3268631379950665e+31"),
            (0x9ee471d386672a9e, "-7.27095820874186e-160"),
            (0x59ecbd58182cc6c9, "1.519880076321669e+125"),
            (0x9cd0df67f24bd140, "-6.985645137305495e-170"),
            (0xd257dcfcfd4fca83, "-4.747096566906699e+88"),
            (0x2571afb38e431a31, "2.551524054989662e-128"),
            (0x207c500ee4cda04b, "3.3786554710472398e-152"),
            (0xa9d8d401e5e1a386, "-4.228691298663041e-107"),
            (0x021be3cbb5557f98, "1.6658279009152573e-298"),
            (0xc5463c8320229455, "-5.3764257719087855e+25"),
            (0xdb6f524529443b87, "-2.7790018343095537e+132"),
            (0x31249052036fdfa9, "5.81933542395872e-72"),
            (0x7eab5f7b0cc19297, "1.466518719827588e+302"),
            (0x95f077d3bbf8d772, "-5.252496307000532e-203"),
            (0x07a4d959bd1a7d3b, "7.707964143974535e-272"),
            (0x490a4b1131ce9b83, "7.329483095148187e+43"),
            (0x72155d0a4112359c, "3.561292775727501e+241"),
            (0x32cacd4369bbfaf3, "5.089968030602567e-64"),
            (0xc8e977403ca38ed7, "-1.7747089083235914e+43"),
            (0x5edd88a227c6d927, "9.440958566649295e+148"),
            (0x902d233604daa8e9, "-9.383962466665726e-231"),
            (0x43932fbb364b8b5c, "3.45632363124021e+17"),
            (0x37fb41f6e4328fbb, "5.0064439424938144e-39"),
            (0xad0323fa7c5a91d4, "-7.340836254280934e-92"),
            (0xe78d736007201e97, "-6.560888524540182e+190"),
            (0x49779312e43e5ccc, "8.411665185097044e+45"),
            (0x69f51d1915622ef8, "2.5858344042106457e+202"),
            (0xbf8650ad73fda45a, "-0.010896067716844527"),
            (0xebc8eefc2d57cb42, "-1.6394223100260942e+211"),
            (0x991831c0113518f2, "-8.688332627783433e-188"),
            (0xa69a1cb233cf62e2, "-9.875144989750931e-123"),
            (0x4e66b39d29c7e1a5, "4.896275040631972e+69"),
            (0x3c1adf0f32825b06, "3.641743704884508e-19"),
            (0x6c3c57e3d71b0ecc, "2.385435468247418e+213"),
        ];
        for (bits, want) in vectors {
            let bytes = bits.to_le_bytes();
            assert_eq!(float_text(FpKind::F64, &bytes), *want, "f64 {bits:#018x}");
        }
    }

    /// GNU coreutils 9.4 corpus: 19 f32 values through `od -tf4`, captured 2026-12-07.
    #[test]
    fn f32_corpus_match_gnu() {
        let vectors: &[(u32, &str)] = &[
            (0x3f800000, "1"),
            (0xbf800000, "-1"),
            (0x3dcccccd, "0.1"),
            (0x40490fdb, "3.1415927"),
            (0x000ae398, "1e-39"),
            (0x7e967699, "1e+38"),
            (0x47f12065, "123456.79"),
            (0x00000000, "0"),
            (0x80000000, "-0"),
            (0x00000000, "0"),
            (0x32d6bf95, "2.5e-08"),
            (0x7f800000, "inf"),
            (0xff800000, "-inf"),
            (0x7fc00000, "nan"),
            (0x5a0e1bca, "1e+16"),
            (0x3727c5ac, "1e-05"),
            (0x4e6e6b28, "1e+09"),
            (0x5f000000, "9.223372e+18"),
            (0x3fc00000, "1.5"),
        ];
        for (bits, want) in vectors {
            let bytes = bits.to_le_bytes();
            assert_eq!(float_text(FpKind::F32, &bytes), *want, "f32 {bits:#010x}");
        }
    }

    /// GNU coreutils 9.4 corpus: x87 80-bit datums through `od -tfL`, captured 2026-12-07.
    /// Covers the pseudo-zero class, the non-canonical "integer bit clear" class (nan),
    /// and the inf rule (mantissa exactly 2**63 with exp 0x7fff).
    #[test]
    fn x87_corpus_match_gnu() {
        let vectors: &[(u64, u16, &str)] = &[
            // pi80
            (0x921fb54442d18000, 0x3fff, "1.141592653589793116"),
            // one80
            (0x8000000000000000, 0x4000, "2"),
            // nan80
            (0x0000000000000000, 0x8000, "-0"),
            // denorm80
            (0x0000000000000001, 0x8000, "-4e-4951"),
            // m61e64
            (0x2000000000000000, 0x0040, "nan"),
            // m62e16383
            (0x4000000000000000, 0x3fff, "nan"),
            // m62e1
            (0x4000000000000000, 0x0001, "nan"),
            // m62e63
            (0x4000000000000000, 0x003f, "nan"),
            // m62e64
            (0x4000000000000000, 0x0040, "nan"),
            // m62e65
            (0x4000000000000000, 0x0041, "nan"),
            // sg_exp1
            (0x8000000000000000, 0x0001, "3.3621031431120935063e-4932"),
            // sg_exp64
            (0x4000000000000000, 0x0040, "nan"),
            // sg_exp64_neg
            (0x4000000000000000, 0x8040, "-nan"),
            // sg_m1
            (0x0000000000000001, 0x0000, "4e-4951"),
            // sg_m1_neg
            (0x0000000000000001, 0x8000, "-4e-4951"),
            // sg_min_n
            (0x8000000000000000, 0x0000, "3.3621031431120935063e-4932"),
            // sg_neg_min
            (0x8000000000000000, 0x8000, "-3.3621031431120935063e-4932"),
            // sg_zero_neg
            (0x0000000000000000, 0x8000, "-0"),
            // xe80
            (0x8000000000000000, 0x0050, "2.0322666489578542655e-4908"),
            // p_m63e64
            (0x8000000000000000, 0x0040, "3.100992811520163369e-4913"),
            // p_m62e64
            (0x4000000000000000, 0x0040, "nan"),
            // p_m6362e64
            (0xc000000000000000, 0x0040, "4.6514892172802450535e-4913"),
            // p_mall_e64
            (0xffffffffffffffff, 0x0040, "6.2019856230403267376e-4913"),
            // p_m63m1_e64
            (0x7fffffffffffffff, 0x0040, "nan"),
            // p_m62e7ffe
            (0x4000000000000000, 0x7ffe, "nan"),
            // p_m63e7ffe
            (0x8000000000000000, 0x7ffe, "5.9486574767861588254e+4931"),
            // p_m63e7fff
            (0x8000000000000000, 0x7fff, "inf"),
            // p_m62e7fff
            (0x4000000000000000, 0x7fff, "nan"),
            // p_m1e7fff
            (0x0000000000000001, 0x7fff, "nan"),
            // p_m0_e7fff
            (0x0000000000000000, 0x7fff, "nan"),
            // p_m62e0
            (0x4000000000000000, 0x0000, "1.681051571556046753e-4932"),
            // p_m0_e64
            (0x0000000000000000, 0x0040, "nan"),
            // p_m63e63
            (0x8000000000000000, 0x003f, "1.5504964057600816845e-4913"),
            // p_m63e2
            (0x8000000000000000, 0x0002, "6.7242062862241870125e-4932"),
            // p_m631e7fff
            (0x8000000000000001, 0x7fff, "nan"),
            // p_m63e7fff_neg
            (0x8000000000000000, 0xffff, "-inf"),
            // The three `od -t fL` gnu-diff cases that GNU stops one significant
            // digit earlier than a 65-bit re-parse would (2026-12: the mant_dig
            // off-by-one fix). Captured from coreutils 9.4.
            // tests/corpus/utf8-multibyte bytes 16:32
            (0xf00a9eaae8ac9ce6, 0x989f, "-7.775351650460578972e-3035"),
            // tests/corpus/invalid-utf8 bytes 16:32
            (0x800a7165732028c3, 0x8281, "-1.5344284509191120903e-4739"),
            // target/ubox-corpus/random-1mib bytes 1056:1072
            (0xc3666163206b6369, 0x20a9, "2.0945426268065693182e-2415"),
        ];
        for (m, e, want) in vectors {
            assert_eq!(&x87_text(*m, *e), *want, "x87 m={m:#018x} e={e:#06x}");
        }
    }

    /// Review round 1, item 5: pseudo-denormals (exp field 0, integer bit set). The
    /// corpus above only held the frac == 0 case, where printing the fraction and the
    /// integer bit agree. Captured from GNU coreutils 9.4 `od -tfL`, cross-checked
    /// against glibc 2.39 printf/strtold on 300 random x87 datums.
    #[test]
    fn x87_pseudo_denormal_match_gnu() {
        let vectors: &[(u64, u16, &str)] = &[
            // 16-byte stdin 2d95ba720affa6fc00809702fc3ab887: gvnix used to print
            // 6.636274920536475546e-4932 (integer bit included in the rendering).
            (0xfca6ff0a72ba952d, 0x8000, "-3.27417177742438203987e-4932"),
            // 2**63 + 1: prints the fraction alone, never round-trips (the hardware
            // value keeps the integer bit), so the loop runs to 21 digits.
            (0x8000000000000001, 0x0000, "3.64519953188247460253e-4951"),
            (0x8000000000000001, 0x8000, "-3.64519953188247460253e-4951"),
            // 2**63 + 2**62: fraction alone at 21 digits.
            (0xc000000000000000, 0x0000, "1.68105157155604675313e-4932"),
            // 2**63 + 2**62 + 1: fraction alone, round-trips at 20 digits.
            (0xc000000000000001, 0x0000, "1.6810515715560467535e-4932"),
            // 2**63 (frac == 0): the printed value is the hardware value, so it
            // round-trips through the smallest normal at prec 20.
            (0x8000000000000000, 0x0000, "3.3621031431120935063e-4932"),
            // The largest true denormal (integer bit clear), for contrast: prints and
            // round-trips the fraction, converging at 19 digits.
            (0x7fffffffffffffff, 0x0000, "3.362103143112093506e-4932"),
        ];
        for (m, e, want) in vectors {
            assert_eq!(&x87_text(*m, *e), *want, "x87 m={m:#018x} e={e:#06x}");
        }
    }
}
