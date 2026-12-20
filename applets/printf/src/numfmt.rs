//! Resolving a conversion specification and rendering the integer conversions.
//!
//! A rendered value is a [`Field`]: a head of sign and base-prefix bytes, then a body of
//! pieces where a piece is bytes or a run of one repeated byte. Nothing here builds a
//! whole field in memory, because one field may be two billion bytes wide — 08 §2: cost
//! memory in proportion to the data, never to a number in the arguments.
//!
//! Fresh code; see UPSTREAM.md. The rules follow glibc as GNU's `print_direc` calls it
//! (coreutils 9.4 src/printf.c:339-480, `print_direc`), each one checked against the pinned reference
//! with `cargo xtask gnu-run` — see NOTES.md for the measurements.

use crate::spec::{Flags, RawSpec};

/// glibc stops writing a single directive's output past this many bytes; `printf` then
/// reports `write error` and exits 1, keeping what it had already written. Measured on
/// coreutils 9.4: `%2147483645d` writes that many bytes, `%2147483646d` fails.
pub const MAX_FIELD: u64 = 2_147_483_645;

/// A conversion specification with its `*` values resolved, exactly as GNU's `print_direc`
/// receives it: `width` may be negative (C's left-justify from `%-*d`), and `precision`
/// is `None` both when absent and when a `*` gave a negative value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    pub flags: Flags,
    pub width: i64,
    pub precision: Option<i64>,
    pub conv: u8,
    pub text: Vec<u8>,
}

impl Spec {
    pub fn resolve(raw: &RawSpec, width: Option<i64>, precision: Option<i64>) -> Spec {
        Spec {
            flags: raw.flags,
            width: match raw.width.as_ref().map(FieldKind::kind) {
                Some(FieldKind::Star) => width.unwrap_or(0),
                _ => raw.width.as_ref().and_then(|w| w.value()).unwrap_or(0),
            },
            precision: match raw.precision.as_ref().map(FieldKind::kind) {
                Some(FieldKind::Star) => precision.filter(|p| *p >= 0),
                _ => raw
                    .precision
                    .as_ref()
                    .and_then(|p| p.value())
                    .filter(|p| *p >= 0),
            },
            conv: raw.conv,
            text: raw.text.clone(),
        }
    }

    /// How many bytes of padding glibc would add for this directive against a field of
    /// `count` bytes, in glibc's own `int` arithmetic: a negative width is negated for
    /// the left-justify (`-INT_MIN` stays `INT_MIN`), and the subtraction wraps. That is
    /// the whole of two measured cases: `printf '%*.*d' -2147483648 0 0` writes nothing
    /// and exits 0, because its padding comes out negative, while `printf '%*d'
    /// -2147483648 7` has `INT_MIN - 1` = `INT_MAX` of padding, which is over the field
    /// limit and is refused. A width the reference's own scan cannot hold in an `int`
    /// (`%100000000000d`) is refused the same way.
    pub fn pad(&self, count: u64) -> i64 {
        let w: i32 = if self.width > i64::from(i32::MAX) || self.width < i64::from(i32::MIN) {
            i32::MAX
        } else if self.width < 0 {
            (self.width as i32).wrapping_neg()
        } else {
            self.width as i32
        };
        let c: i32 = if count > i32::MAX as u64 {
            i32::MAX
        } else {
            count as i32
        };
        i64::from(w.wrapping_sub(c))
    }

    /// Whether the `0` flag pads this directive. Not with `-`, and never for `%c` or
    /// `%s` (the flag makes those directives invalid, `spec::ok_table`). For the integer
    /// conversions it also has no effect once a precision is given — C99 7.21.6.1.6, and
    /// glibc as GNU's `printf` reaches it:
    ///
    /// ```text
    /// %010.2d → "        01"    %010.d → "          "   (space padding)
    /// %010.2a → "0x08.00p-3"    %010.2f → "0000001.00"  (zero padding kept)
    /// ```
    ///
    /// The `a A e E f F g G` keep it because glibc only reads the precision to size the
    /// digits there; `%010x` without a precision keeps it too.
    pub fn zero_pad(&self) -> bool {
        if self.flags.minus {
            return false;
        }
        if self.precision.is_some() && matches!(self.conv, b'd' | b'i' | b'u' | b'o' | b'x' | b'X')
        {
            return false;
        }
        self.flags.zero
    }
}

use crate::spec::FieldKind;

#[derive(Clone, Debug)]
pub enum Piece {
    Bytes(Vec<u8>),
    Repeat(u8, u64),
}

#[derive(Clone, Debug, Default)]
pub struct Field {
    /// sign character and base prefix; a `0` flag pads after this
    pub head: Vec<u8>,
    pub body: Vec<Piece>,
    pub len: u64,
    /// glibc pads `inf` and `nan` with spaces even when the `0` flag is set
    pub no_zero_pad: bool,
}

impl Field {
    pub fn push(&mut self, p: Piece) {
        self.len += match &p {
            Piece::Bytes(b) => b.len() as u64,
            Piece::Repeat(_, n) => *n,
        };
        self.body.push(p);
    }

    pub fn text(&mut self, s: &[u8]) {
        if !s.is_empty() {
            self.push(Piece::Bytes(s.to_vec()));
        }
    }

    pub fn bytes(b: Vec<u8>) -> Field {
        let len = b.len() as u64;
        Field {
            head: Vec::new(),
            body: if b.is_empty() {
                Vec::new()
            } else {
                vec![Piece::Bytes(b)]
            },
            len,
            no_zero_pad: false,
        }
    }

    /// The sign character for a value, honouring `-`, `+` and ` `.
    pub fn sign(&mut self, flags: Flags, neg: bool) {
        let c = if neg {
            b'-'
        } else if flags.plus {
            b'+'
        } else if flags.space {
            b' '
        } else {
            return;
        };
        self.head.push(c);
        self.len += 1;
    }

    /// A base prefix (`0x`, `0X`) in front of the digits. It goes in `head` with the sign
    /// because a `0` flag pads after it: glibc gives `%010a` of 1 as `0x00008p-3`, not
    /// `00000x8p-3`.
    pub fn prefix(&mut self, p: &[u8]) {
        self.head.extend_from_slice(p);
        self.len += p.len() as u64;
    }

    /// The bytes of the field with the width applied. For tests: the engine writes a
    /// field piece by piece instead, so that a huge field costs nothing.
    #[cfg(test)]
    pub fn to_bytes(&self, spec: &Spec) -> Vec<u8> {
        let pad = spec.pad(self.len).max(0) as usize;
        let left = spec.flags.minus || spec.width < 0;
        let zero = spec.zero_pad() && !self.no_zero_pad;
        let mut out = Vec::new();
        if !left && !zero {
            out.extend(std::iter::repeat_n(b' ', pad));
        }
        out.extend_from_slice(&self.head);
        if !left && zero {
            out.extend(std::iter::repeat_n(b'0', pad));
        }
        for p in &self.body {
            match p {
                Piece::Bytes(b) => out.extend_from_slice(b),
                Piece::Repeat(c, n) => out.extend(std::iter::repeat_n(*c, *n as usize)),
            }
        }
        if left {
            out.extend(std::iter::repeat_n(b' ', pad));
        }
        out
    }
}

/// The digits of an integer in base 8, 10 or 16, most significant first.
fn radix_digits(mut v: u64, radix: u32, upper: bool) -> Vec<u8> {
    if v == 0 {
        return b"0".to_vec();
    }
    let mut d = Vec::new();
    while v != 0 {
        let c = char::from_digit((v % u64::from(radix)) as u32, radix).unwrap_or('0');
        d.push(c as u8);
        v /= u64::from(radix);
    }
    d.reverse();
    if upper {
        for c in &mut d {
            *c = c.to_ascii_uppercase();
        }
    }
    d
}

/// `%d %i %o %u %x %X` of an integer argument.
pub fn render_int(spec: &Spec, v: crate::value::IntValue) -> Field {
    let mut f = Field::default();
    let (neg, bits) = match spec.conv {
        b'd' | b'i' => {
            let s = v.signed64();
            (s < 0, s.unsigned_abs())
        }
        _ => (false, v.unsigned64()),
    };
    let radix = match spec.conv {
        b'o' => 8,
        b'x' | b'X' => 16,
        _ => 10,
    };
    let mut digits = radix_digits(bits, radix, spec.conv == b'X');
    if let Some(p) = spec.precision {
        if p == 0 && bits == 0 {
            digits.clear();
        } else if (digits.len() as i64) < p {
            f.push(Piece::Repeat(b'0', (p - digits.len() as i64) as u64));
        }
    }
    if matches!(spec.conv, b'd' | b'i') {
        f.sign(spec.flags, neg);
    }
    if spec.flags.hash {
        match spec.conv {
            b'o' => {
                // C99: `#` forces a leading zero in octal — but only when the digits that
                // would print, precision padding included, do not already start with one.
                // The value zero always keeps its single `0`, even at precision 0.
                let padded_zero = spec.precision.is_some_and(|p| p as usize > digits.len());
                if bits == 0 {
                    if digits.is_empty() {
                        digits.push(b'0');
                    }
                } else if !(padded_zero || digits.first() == Some(&b'0')) {
                    f.prefix(b"0");
                }
            }
            b'x' | b'X' => {
                if bits != 0 {
                    f.prefix(if spec.conv == b'X' { b"0X" } else { b"0x" });
                }
            }
            _ => {}
        }
    }
    f.text(&digits);
    f
}

/// `%s` and `%b`: the argument's bytes, cut to the precision.
pub fn render_bytes(spec: &Spec, b: &[u8]) -> Field {
    let n = match spec.precision {
        Some(p) => b.len().min(p as usize),
        None => b.len(),
    };
    Field::bytes(b[..n].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::IntValue;

    fn spec(s: &str) -> Spec {
        let raw = crate::spec::scan(s.as_bytes(), 1);
        Spec::resolve(&raw, None, None)
    }

    fn iv(v: i128) -> IntValue {
        IntValue {
            neg: v < 0,
            mag: if v < 0 { -v } else { v } as u128,
        }
    }

    fn out(s: &str, v: IntValue) -> Vec<u8> {
        let sp = spec(s);
        let f = render_int(&sp, v);
        f.to_bytes(&sp)
    }

    #[test]
    fn integer_conversions() {
        assert_eq!(out("%d", iv(42)), b"42");
        assert_eq!(out("%d", iv(-42)), b"-42");
        assert_eq!(out("%x", iv(-1)), b"ffffffffffffffff");
        assert_eq!(out("%#x", iv(42)), b"0x2a");
        assert_eq!(out("%#X", iv(42)), b"0X2A");
        assert_eq!(out("%#o", iv(8)), b"010");
        assert_eq!(out("%#o", iv(0)), b"0");
        assert_eq!(out("%#.1o", iv(0)), b"0");
        assert_eq!(out("%.0d", iv(0)), b"");
        assert_eq!(out("%+.0d", iv(0)), b"+");
        assert_eq!(out("%.4i", iv(11)), b"0011");
        assert_eq!(out("%X", iv(30)), b"1E");
        assert_eq!(out("% u", iv(123)), b"123");
        assert_eq!(out("%+6u", iv(11)), b"    11");
        assert_eq!(out("%#15.6o", iv(0)), b"         000000");
        assert_eq!(out("%#x", iv(0)), b"0");
        assert_eq!(out("%08x", iv(42)), b"0000002a");
        assert_eq!(out("%#010x", iv(5)), b"0x00000005");
        assert_eq!(out("%-5d", iv(1)), b"1    ");
    }

    #[test]
    fn a_huge_field_is_only_a_number() {
        let sp = spec("%2147483647d");
        let f = render_int(&sp, iv(0));
        assert_eq!(f.len, 1);
        let sp = spec("%20d");
        let f = render_int(&sp, iv(7));
        assert_eq!(f.to_bytes(&sp), b"                   7");
    }

    /// The padding is glibc's `int` arithmetic (see `Spec::pad`): `-INT_MIN` stays
    /// negative, and `width - count` wraps. Expectations from
    /// `cargo xtask gnu-run printf -- '%*.*d' -2147483648 0 0` and its neighbours.
    #[test]
    fn padding_is_int_arithmetic() {
        let pad = |spec: &str, args: &[(i64, u64)]| -> Vec<i64> {
            let raw = crate::spec::scan(spec.as_bytes(), 1);
            let sp = Spec::resolve(&raw, Some(args[0].0), args.get(1).map(|a| a.0));
            args.iter().map(|(_, count)| sp.pad(*count)).collect()
        };
        // a negative width is negated for the left-justify; INT_MIN stays INT_MIN, so an
        // empty field gets no padding and no refusal
        assert_eq!(pad("%*.*d", &[(-2147483648, 0)]), vec![-2147483648]);
        // one byte of field turns it into INT_MAX of padding — over the field limit
        assert_eq!(pad("%*.*d", &[(-2147483648, 1)]), vec![2147483647]);
        assert_eq!(pad("%*.*d", &[(-2147483648, 2)]), vec![2147483646]);
        // an ordinary width, in both directions
        assert_eq!(pad("%*.*d", &[(-100, 2)]), vec![98]);
        assert_eq!(pad("%*.*d", &[(100, 2)]), vec![98]);
        assert_eq!(pad("%*.*d", &[(2147483647, 1)]), vec![2147483646]);
        // a width the reference's own scan cannot hold in an int is over any limit
        assert_eq!(pad("%99999999999d", &[(0, 1)]), vec![2147483646]);
        assert_eq!(pad("%-99999999999d", &[(0, 1)]), vec![2147483646]);
    }

    #[test]
    fn a_precision_ends_the_zero_flag_for_the_integer_conversions() {
        // C99 7.21.6.1.6 as glibc applies it. `.` and `.0` are a precision like any other.
        assert_eq!(out("%010.2d", iv(1)), b"        01");
        assert_eq!(out("%010.2i", iv(1)), b"        01");
        assert_eq!(out("%010.2x", iv(1)), b"        01");
        assert_eq!(out("%010.2X", iv(1)), b"        01");
        assert_eq!(out("%010.2o", iv(1)), b"        01");
        assert_eq!(out("%010.d", iv(0)), b"          ");
        assert_eq!(out("%05.0d", iv(5)), b"    5");
        assert_eq!(out("%#010.2x", iv(1)), b"      0x01");
        // without a precision, and for the floating conversions, the flag still pads
        assert_eq!(out("%010x", iv(1)), b"0000000001");
        assert_eq!(out("%010o", iv(1)), b"0000000001");
        // `-` wins over both
        assert_eq!(out("%-010.2x", iv(1)), b"01        ");
    }

    #[test]
    fn zero_padding_goes_after_the_sign_and_prefix() {
        let sp = spec("%05d");
        let f = render_int(&sp, iv(-3));
        assert_eq!(f.to_bytes(&sp), b"-0003");
    }
}
