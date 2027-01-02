//! One header block: its numbers, texts and checksum (`list.c`, `create.c`).
//!
//! The layout is that of the `tar` crate. The numbers are read and written here: GNU tar reads
//! more than the crate does (two's complement, signed checksums, 12 bytes of base 256), and
//! what gvnix writes is to be the same bytes as GNU tar's.

use ::tar::Header;

pub const BLOCK: usize = 512;
/// What a header says of the kind of its member.
pub mod flag {
    pub const OLD_FILE: u8 = 0;
    pub const FILE: u8 = b'0';
    pub const LINK: u8 = b'1';
    pub const SYMLINK: u8 = b'2';
    pub const CHAR: u8 = b'3';
    pub const BLOCK: u8 = b'4';
    pub const DIR: u8 = b'5';
    pub const FIFO: u8 = b'6';
    pub const CONTIGUOUS: u8 = b'7';
    pub const PAX: u8 = b'x';
    pub const PAX_GLOBAL: u8 = b'g';
    pub const PAX_SOLARIS: u8 = b'X';
    pub const DUMPDIR: u8 = b'D';
    pub const LONG_LINK: u8 = b'K';
    pub const LONG_NAME: u8 = b'L';
    pub const MULTIVOLUME: u8 = b'M';
    pub const SPARSE: u8 = b'S';
    pub const VOLUME: u8 = b'V';
}

/// Seconds since 1970 and nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp {
    pub secs: i64,
    pub nanos: u32,
}

impl Stamp {
    /// From nanoseconds since 1970.
    pub fn of(ns: i64) -> Stamp {
        Stamp {
            secs: ns.div_euclid(1_000_000_000),
            nanos: ns.rem_euclid(1_000_000_000) as u32,
        }
    }

    /// In nanoseconds, if the year is one i64 holds.
    pub fn nanos(self) -> Option<i64> {
        self.secs
            .checked_mul(1_000_000_000)?
            .checked_add(i64::from(self.nanos))
    }
}

/// The text of a field: up to its first NUL.
pub fn text(b: &[u8]) -> &[u8] {
    &b[..memchr::memchr(0, b).unwrap_or(b.len())]
}

fn blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// Why a number cannot be read, in GNU's words.
pub fn number(field: &[u8], kind: &str) -> Result<i64, String> {
    // a tar that overflows the field before this one leaves a NUL here
    let mut i = usize::from(field.first() == Some(&0));
    while field.get(i).is_some_and(|b| blank(*b)) {
        i += 1;
    }
    let Some(&first) = field.get(i) else {
        return Err(format!(
            "Blanks in header where numeric {kind} value expected"
        ));
    };
    let octal = |b: u8| (b'0'..=b'7').contains(&b);
    let start = i;
    let too_big = || {
        if field[start] >= 0x80 {
            format!("Archive base-256 value is out of {kind} range")
        } else {
            let digits = String::from_utf8_lossy(text(&field[start..])); // lint: allow(lossy) digits
            format!(
                "Archive octal value {} is out of {kind} range",
                digits.trim_end()
            )
        }
    };
    if octal(first) {
        let mut v: u64 = 0;
        let mut over = false;
        while let Some(&b) = field.get(i).filter(|b| octal(**b)) {
            over |= v >> 61 != 0;
            v = (v << 3) | u64::from(b - b'0');
            i += 1;
        }
        if field.get(i).is_none_or(|b| *b == 0 || blank(*b)) {
            // two's complement in octal, as old tars wrote negative numbers
            if over && b'1' < field[start] {
                let mut n: u64 = 0;
                for b in &field[start..i] {
                    n = (n << 3) | u64::from(7 - (b - b'0'));
                }
                return i64::try_from(n)
                    .ok()
                    .and_then(|n| n.checked_add(1))
                    .map(|n| -n)
                    .ok_or_else(too_big);
            }
            return match i64::try_from(v) {
                Ok(v) if !over => Ok(v),
                _ => Err(too_big()),
            };
        }
    } else if first == 0x80 || first == 0xff {
        // base 256, two's complement; the first bit only says that it is one
        let mut v: i128 = if first == 0xff { -1 } else { 0 };
        for b in &field[i + 1..] {
            v = (v << 8) | i128::from(*b);
            if i64::try_from(v).is_err() {
                return Err(too_big());
            }
        }
        return Ok(v as i64);
    } else if first == 0 {
        return Ok(0);
    }
    let shown = String::from_utf8_lossy(text(field)).into_owned(); // lint: allow(lossy) display only
    let shown: String = shown.chars().flat_map(char::escape_default).collect();
    Err(format!(
        "Archive contains '{shown}' where numeric {kind} value expected"
    ))
}

/// What a block is, seen alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sum {
    Good,
    Zero,
    Bad,
}

/// Checks the checksum. Some old tars summed signed bytes.
pub fn check(h: &Header) -> Sum {
    let b = h.as_bytes();
    let unsigned: i64 = b.iter().map(|x| i64::from(*x)).sum();
    if unsigned == 0 {
        return Sum::Zero;
    }
    let signed: i64 = b.iter().map(|x| i64::from(*x as i8)).sum();
    let c = &h.as_old().cksum;
    let blanks = 8 * i64::from(b' ');
    let u = unsigned - c.iter().map(|x| i64::from(*x)).sum::<i64>() + blanks;
    let s = signed - c.iter().map(|x| i64::from(*x as i8)).sum::<i64>() + blanks;
    // the sum itself is never in base 256
    let octal = c.iter().all(|x| *x < 0x80);
    match number(c, "int") {
        Ok(n) if octal && (n == u || n == s) => Sum::Good,
        _ => Sum::Bad,
    }
}

/// Fills in the checksum: six digits, a NUL, a blank.
pub fn seal(h: &mut Header) {
    h.as_old_mut().cksum = [b' '; 8];
    let sum: u32 = h.as_bytes().iter().map(|b| u32::from(*b)).sum();
    octal(u64::from(sum), &mut h.as_old_mut().cksum[..7]);
}

/// The largest number `digits` octal digits hold.
pub fn octal_limit(field: usize) -> u64 {
    (1u64 << (3 * (field as u32 - 1)).min(63)) - 1
}

fn octal(mut v: u64, to: &mut [u8]) {
    let n = to.len() - 1;
    to[n] = 0;
    for b in to[..n].iter_mut().rev() {
        *b = b'0' + (v & 7) as u8;
        v >>= 3;
    }
}

/// Writes a number: octal digits and a NUL, or with `wide` in base 256 when they do not hold
/// it. False: it does not fit.
pub fn put(v: i64, wide: bool, to: &mut [u8]) -> bool {
    if let Ok(u) = u64::try_from(v)
        && u <= octal_limit(to.len())
    {
        octal(u, to);
        return true;
    }
    if !wide {
        return false;
    }
    let bits = 8 * (to.len() as u32 - 1);
    if bits < 64 {
        let limit = 1i128 << bits;
        let m = i128::from(v);
        if m >= limit || m < -limit {
            return false;
        }
    }
    let mut x = i128::from(v);
    for b in to[1..].iter_mut().rev() {
        *b = x as u8;
        x >>= 8;
    }
    to[0] = if v < 0 { 0xff } else { 0x80 };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_gnu_reads_them() {
        for (f, want) in [
            (&b"0000644\0"[..], 0o644),
            (b"   644 \0", 0o644),
            (b"\0    10\0", 8),
            (b"\0\0\0\0\0\0\0\0", 0),
            (b"77777777", 0o77777777),
            (b"\x80\0\0\0\0\0\x01\x02", 258),
            (b"\xff\xff\xff\xff\xff\xff\xff\xfe", -2),
            (b"\x80\0\0\0\x7f\xff\xff\xff\xff\xff\xff\xff", i64::MAX),
        ] {
            assert_eq!(number(f, "off_t"), Ok(want), "{f:?}");
        }
        for f in [
            &b"        "[..],
            b"12x4567\0",
            b"\x80\0\0\0\x80\0\0\0\0\0\0\0",
            b"\x80\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff\xff",
            b"zz\0",
        ] {
            assert!(number(f, "off_t").is_err(), "{f:?}");
        }
    }

    #[test]
    fn a_number_written_is_read_again() {
        for v in [0, 1, 0o7777777, 0o10000000, -1, i64::MAX, i64::MIN, 1 << 40] {
            let mut f = [0u8; 12];
            assert!(put(v, true, &mut f));
            assert_eq!(number(&f, "x"), Ok(v), "{v} {f:?}");
        }
        let mut f = [0u8; 8];
        assert!(!put(0o10000000, false, &mut f));
        assert!(!put(-1, false, &mut f));
        assert!(put(0o10000000, true, &mut f));
        assert!(!put(1 << 60, true, &mut f));
    }

    #[test]
    fn the_checksum() {
        let mut h = Header::new_gnu();
        h.as_old_mut().name[..3].copy_from_slice(b"\xffbc");
        seal(&mut h);
        assert_eq!(check(&h), Sum::Good);
        assert_eq!(h.as_old().cksum[6..], [0, b' ']);
        h.as_old_mut().name[0] = 1;
        assert_eq!(check(&h), Sum::Bad);
        assert_eq!(check(&Header::new_old()), Sum::Bad);
    }
}
