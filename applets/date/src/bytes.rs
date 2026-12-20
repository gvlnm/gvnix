//! One `str` for every byte string, and back.
//!
//! The core's `gnu::format_gnu_time` takes a `str`, and `+FORMAT` is bytes: GNU walks it
//! byte by byte and copies whatever is not a conversion literally, so a byte string that
//! is not valid UTF-8 is not an error there — `date -u +%$(printf '\377')` prints
//! `%\377` (measured; see the golden case `date-fmt-invalid-utf8`). Converting it with
//! `to_string_lossy` would replace those bytes with U+FFFD, which 04 §7 forbids.
//!
//! So each byte that no UTF-8 decoding can account for is mapped to its own code point in
//! the Private Use Area (U+E000 for 0x80 … U+E07F for 0xFF), the string is handed to the
//! core, and the result is mapped back. Nothing is dropped: a byte maps to one code point,
//! and the core treats a code point as one character — which is what the C.UTF-8 locale
//! does with an invalid byte, as the core's own tests against GNU show (`%5é` is padded as
//! the three bytes `%5\xc3`; `%5` + an invalid byte is padded the same way, and that is
//! exactly what `date +%5$(printf '\377')` does).
//!
//! The one thing that could collide is a *valid* text containing U+E000..U+E07F; those
//! bytes are only read back when the input was not valid UTF-8 at all, and `to_text`
//! returns a valid string unchanged, so a format that is valid UTF-8 is never re-encoded.

/// The code point standing for the byte 0x80; 0x81 … 0xFF follow it.
const FIRST: u32 = 0xE000;

/// `s` as a string that maps back to exactly `s`'s bytes.
pub fn to_text(b: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_owned();
    }
    let mut out = String::with_capacity(b.len());
    for chunk in b.utf8_chunks() {
        out.push_str(chunk.valid());
        for &x in chunk.invalid() {
            // An ASCII byte is always valid on its own, so `x` is 0x80..=0xFF and the
            // code point exists. `unwrap_or` only keeps this total.
            out.push(char::from_u32(FIRST + u32::from(x) - 0x80).unwrap_or('\u{fffd}'));
        }
    }
    out
}

/// The bytes `to_text` produced `s` from.
pub fn to_bytes(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        let u = u32::from(c);
        if (FIRST..FIRST + 0x80).contains(&u) {
            out.push((u - FIRST + 0x80) as u8);
        } else {
            out.extend_from_slice(c.encode_utf8(&mut [0u8; 4]).as_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every byte string round-trips.
    #[test]
    fn every_byte_string_round_trips() {
        let cases: &[&[u8]] = &[
            b"",
            b"plain",
            b"%Y-%m-%d",
            "\u{e0}.".as_bytes(),
            &[0x80],
            &[0xff],
            b"a\xff\xfe b",
            b"%\xc3",        // a truncated two-byte sequence
            b"%\xc3\xa9",    // a valid `é`: never mapped
            b"\xed\xa0\xbd", // a UTF-8-encoded surrogate: invalid
            "\u{10ffff}".as_bytes(),
            &[0xe0, 0x80, 0x80, b'x'],
        ];
        for &b in cases {
            let t = to_text(b);
            assert_eq!(to_bytes(&t), b, "{b:?}");
            assert_eq!(
                t.chars().count(),
                String::from_utf8_lossy(b).chars().count()
            );
        }
    }

    /// Valid UTF-8 is left exactly as it is, private-use characters included.
    #[test]
    fn valid_utf8_is_unchanged() {
        for s in ["", "é", "\u{e000}", "\u{e07f}", "%-N\u{e000}"] {
            assert_eq!(to_text(s.as_bytes()), s);
        }
    }

    /// Each invalid byte becomes one code point, and that code point is a character the
    /// core's formatter treats as one unit.
    #[test]
    fn invalid_bytes_become_one_char_each() {
        assert_eq!(to_text(b"a\xff").chars().count(), 2);
        assert_eq!(
            to_text(b"a\xff").chars().nth(1).unwrap() as u32,
            FIRST + 0x7f
        );
        assert_eq!(to_text(&[0x80]).chars().next().unwrap() as u32, FIRST);
    }
}
