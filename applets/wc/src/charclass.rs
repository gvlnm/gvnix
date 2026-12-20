//! The character classes GNU `wc` uses, as the reference container's libc defines them.
//!
//! `wc -w`, `-m` and `-L` are locale functions in GNU (coreutils 9.4 `src/wc.c`): a decoded
//! character is counted as a character always; it adds `wcwidth()` to the line column and
//! can start or end a word only when the locale says it is printable, and it ends a word
//! when the locale says it is space (plus, since coreutils 9.x, the four non-breaking
//! spaces of `iswnbspace`, unless `POSIXLY_CORRECT` is set). The reference image pins
//! `LC_ALL=C.UTF-8` (tests/gnu-ref/Dockerfile) and Ubuntu 24.04's glibc 2.39, so those
//! functions have one fixed answer here — the tables below are that answer, not a
//! general Unicode property: glibc's tables come from Unicode 12.1 and its `C.UTF-8`
//! locale, which is not what a newer Unicode (Rust's `char` methods, `unicode-width`)
//! would say for the reserved and unassigned code points.
//!
//! Generated from the reference's own libc (`glibc 2.39`, `LC_ALL=C.UTF-8`) with:
//!
//! ```text
//! python3 -c "…iswprint, iswspace, wcwidth for every code point…"  (see applets/wc/NOTES.md)
//! ```
//!
//! which is the same libc the `cargo xtask gnu-diff wc` and `--record-from-gnu` runs use,
//! and what the `wc-L-*`, `wc-w-*` and `wc-m-*` golden cases re-check against the reference
//! tool itself. `Class::One` is the default and is not listed.
//!
//! Under a single-byte codeset (C/POSIX, `Codeset::SingleByte`) the answer is the trivial
//! one: [`class_byte`] — printable exactly in 0x20..=0x7E, everything else inert (measured
//! against the reference with `LC_ALL=C`, job 329).

/// What GNU's `wc` does with a decoded character outside its named control characters
/// (`\n`, `\r`, `\f`, `\t`, ` `, `\v`, which `wc.c` handles in a switch first).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Class {
    /// Not printable in the reference locale: it counts as a character (with `-m`) and as
    /// bytes, but adds no column and neither starts nor ends a word.
    Inert = 0,
    /// Printable, zero columns (`wcwidth` 0): starts a word, moves nothing.
    Zero = 1,
    /// Printable, one column.
    One = 2,
    /// Printable, two columns (the wide CJK and emoji ranges).
    Wide = 3,
}

impl Class {
    /// The columns this class adds to the line length (`wc -L`).
    pub fn columns(self) -> u64 {
        match self {
            Class::Inert | Class::Zero => 0,
            Class::One => 1,
            Class::Wide => 2,
        }
    }

    /// Whether GNU lets this character start a word (`wc -w`): every printable character
    /// that is not a separator (`wc.c`'s `default:` branch, which is guarded by
    /// `isprint (wide_char)`).
    pub fn starts_word(self) -> bool {
        !matches!(self, Class::Inert)
    }
}

/// One byte under a single-byte codeset (`Codeset::SingleByte`: C, POSIX, or any locale
/// that is not UTF-8), as the pinned reference measures it with `LC_ALL=C` — every byte
/// 0x00..=0xFF alone and between letters, with `wc -lwmcL`, plus the sweep's inputs, CRLF,
/// NUL, DEL, 0x80..=0xFF and a 5000-column line (job 329):
///
/// - every byte is one character: `-m` counts bytes;
/// - a byte is printable only in 0x20..=0x7E (`isprint`); every other byte is inert for
///   `-w` and `-L`: it counts, adds no column, and neither starts nor ends a word
///   (`printf 'a\x01b\x02c\n' | LC_ALL=C wc -wL` → `1` / `3`);
/// - the separators are the C locale's `iswspace` — space, `\t`, `\n`, `\v`, `\f`, `\r` —
///   and `wc.c`'s switch over them is the same one `count.rs`'s byte path already runs.
///
/// So the whole table is printability; the word, line and column handling of the six
/// separators stays in `count.rs`'s `on_byte`, whose 0x21..=0x7E arm and default arm are
/// exactly `Class::One` and `Class::Inert` here.
pub fn class_byte(byte: u8) -> Class {
    if (0x20..=0x7E).contains(&byte) {
        Class::One
    } else {
        Class::Inert
    }
}

/// `(first, last, class)` for every code point that is not `Class::One`, in order,
/// disjoint, covering U+0000..U+10FFFF (surrogates are listed as `Inert`: they cannot
/// appear in the input, which is decoded as UTF-8).
#[rustfmt::skip]
const CLASS: &[(u32, u32, Class)] = &[
    (0x00000, 0x0001F, Class::Inert), (0x0007F, 0x0009F, Class::Inert), (0x00300, 0x0036F, Class::Zero),
    (0x00378, 0x00379, Class::Inert), (0x00380, 0x00383, Class::Inert), (0x0038B, 0x0038B, Class::Inert),
    (0x0038D, 0x0038D, Class::Inert), (0x003A2, 0x003A2, Class::Inert), (0x00483, 0x00489, Class::Zero),
    (0x00530, 0x00530, Class::Inert), (0x00557, 0x00558, Class::Inert), (0x0058B, 0x0058C, Class::Inert),
    (0x00590, 0x00590, Class::Inert), (0x00591, 0x005BD, Class::Zero), (0x005BF, 0x005BF, Class::Zero),
    (0x005C1, 0x005C2, Class::Zero), (0x005C4, 0x005C5, Class::Zero), (0x005C7, 0x005C7, Class::Zero),
    (0x005C8, 0x005CF, Class::Inert), (0x005EB, 0x005EE, Class::Inert), (0x005F5, 0x005FF, Class::Inert),
    (0x00610, 0x0061A, Class::Zero), (0x0061C, 0x0061C, Class::Zero), (0x0064B, 0x0065F, Class::Zero),
    (0x00670, 0x00670, Class::Zero), (0x006D6, 0x006DC, Class::Zero), (0x006DF, 0x006E4, Class::Zero),
    (0x006E7, 0x006E8, Class::Zero), (0x006EA, 0x006ED, Class::Zero), (0x0070E, 0x0070E, Class::Inert),
    (0x00711, 0x00711, Class::Zero), (0x00730, 0x0074A, Class::Zero), (0x0074B, 0x0074C, Class::Inert),
    (0x007A6, 0x007B0, Class::Zero), (0x007B2, 0x007BF, Class::Inert), (0x007EB, 0x007F3, Class::Zero),
    (0x007FB, 0x007FC, Class::Inert), (0x007FD, 0x007FD, Class::Zero), (0x00816, 0x00819, Class::Zero),
    (0x0081B, 0x00823, Class::Zero), (0x00825, 0x00827, Class::Zero), (0x00829, 0x0082D, Class::Zero),
    (0x0082E, 0x0082F, Class::Inert), (0x0083F, 0x0083F, Class::Inert), (0x00859, 0x0085B, Class::Zero),
    (0x0085C, 0x0085D, Class::Inert), (0x0085F, 0x0085F, Class::Inert), (0x0086B, 0x0086F, Class::Inert),
    (0x0088F, 0x0088F, Class::Inert), (0x00892, 0x00897, Class::Inert), (0x00898, 0x0089F, Class::Zero),
    (0x008CA, 0x008E1, Class::Zero), (0x008E3, 0x00902, Class::Zero), (0x0093A, 0x0093A, Class::Zero),
    (0x0093C, 0x0093C, Class::Zero), (0x00941, 0x00948, Class::Zero), (0x0094D, 0x0094D, Class::Zero),
    (0x00951, 0x00957, Class::Zero), (0x00962, 0x00963, Class::Zero), (0x00981, 0x00981, Class::Zero),
    (0x00984, 0x00984, Class::Inert), (0x0098D, 0x0098E, Class::Inert), (0x00991, 0x00992, Class::Inert),
    (0x009A9, 0x009A9, Class::Inert), (0x009B1, 0x009B1, Class::Inert), (0x009B3, 0x009B5, Class::Inert),
    (0x009BA, 0x009BB, Class::Inert), (0x009BC, 0x009BC, Class::Zero), (0x009C1, 0x009C4, Class::Zero),
    (0x009C5, 0x009C6, Class::Inert), (0x009C9, 0x009CA, Class::Inert), (0x009CD, 0x009CD, Class::Zero),
    (0x009CF, 0x009D6, Class::Inert), (0x009D8, 0x009DB, Class::Inert), (0x009DE, 0x009DE, Class::Inert),
    (0x009E2, 0x009E3, Class::Zero), (0x009E4, 0x009E5, Class::Inert), (0x009FE, 0x009FE, Class::Zero),
    (0x009FF, 0x00A00, Class::Inert), (0x00A01, 0x00A02, Class::Zero), (0x00A04, 0x00A04, Class::Inert),
    (0x00A0B, 0x00A0E, Class::Inert), (0x00A11, 0x00A12, Class::Inert), (0x00A29, 0x00A29, Class::Inert),
    (0x00A31, 0x00A31, Class::Inert), (0x00A34, 0x00A34, Class::Inert), (0x00A37, 0x00A37, Class::Inert),
    (0x00A3A, 0x00A3B, Class::Inert), (0x00A3C, 0x00A3C, Class::Zero), (0x00A3D, 0x00A3D, Class::Inert),
    (0x00A41, 0x00A42, Class::Zero), (0x00A43, 0x00A46, Class::Inert), (0x00A47, 0x00A48, Class::Zero),
    (0x00A49, 0x00A4A, Class::Inert), (0x00A4B, 0x00A4D, Class::Zero), (0x00A4E, 0x00A50, Class::Inert),
    (0x00A51, 0x00A51, Class::Zero), (0x00A52, 0x00A58, Class::Inert), (0x00A5D, 0x00A5D, Class::Inert),
    (0x00A5F, 0x00A65, Class::Inert), (0x00A70, 0x00A71, Class::Zero), (0x00A75, 0x00A75, Class::Zero),
    (0x00A77, 0x00A80, Class::Inert), (0x00A81, 0x00A82, Class::Zero), (0x00A84, 0x00A84, Class::Inert),
    (0x00A8E, 0x00A8E, Class::Inert), (0x00A92, 0x00A92, Class::Inert), (0x00AA9, 0x00AA9, Class::Inert),
    (0x00AB1, 0x00AB1, Class::Inert), (0x00AB4, 0x00AB4, Class::Inert), (0x00ABA, 0x00ABB, Class::Inert),
    (0x00ABC, 0x00ABC, Class::Zero), (0x00AC1, 0x00AC5, Class::Zero), (0x00AC6, 0x00AC6, Class::Inert),
    (0x00AC7, 0x00AC8, Class::Zero), (0x00ACA, 0x00ACA, Class::Inert), (0x00ACD, 0x00ACD, Class::Zero),
    (0x00ACE, 0x00ACF, Class::Inert), (0x00AD1, 0x00ADF, Class::Inert), (0x00AE2, 0x00AE3, Class::Zero),
    (0x00AE4, 0x00AE5, Class::Inert), (0x00AF2, 0x00AF8, Class::Inert), (0x00AFA, 0x00AFF, Class::Zero),
    (0x00B00, 0x00B00, Class::Inert), (0x00B01, 0x00B01, Class::Zero), (0x00B04, 0x00B04, Class::Inert),
    (0x00B0D, 0x00B0E, Class::Inert), (0x00B11, 0x00B12, Class::Inert), (0x00B29, 0x00B29, Class::Inert),
    (0x00B31, 0x00B31, Class::Inert), (0x00B34, 0x00B34, Class::Inert), (0x00B3A, 0x00B3B, Class::Inert),
    (0x00B3C, 0x00B3C, Class::Zero), (0x00B3F, 0x00B3F, Class::Zero), (0x00B41, 0x00B44, Class::Zero),
    (0x00B45, 0x00B46, Class::Inert), (0x00B49, 0x00B4A, Class::Inert), (0x00B4D, 0x00B4D, Class::Zero),
    (0x00B4E, 0x00B54, Class::Inert), (0x00B55, 0x00B56, Class::Zero), (0x00B58, 0x00B5B, Class::Inert),
    (0x00B5E, 0x00B5E, Class::Inert), (0x00B62, 0x00B63, Class::Zero), (0x00B64, 0x00B65, Class::Inert),
    (0x00B78, 0x00B81, Class::Inert), (0x00B82, 0x00B82, Class::Zero), (0x00B84, 0x00B84, Class::Inert),
    (0x00B8B, 0x00B8D, Class::Inert), (0x00B91, 0x00B91, Class::Inert), (0x00B96, 0x00B98, Class::Inert),
    (0x00B9B, 0x00B9B, Class::Inert), (0x00B9D, 0x00B9D, Class::Inert), (0x00BA0, 0x00BA2, Class::Inert),
    (0x00BA5, 0x00BA7, Class::Inert), (0x00BAB, 0x00BAD, Class::Inert), (0x00BBA, 0x00BBD, Class::Inert),
    (0x00BC0, 0x00BC0, Class::Zero), (0x00BC3, 0x00BC5, Class::Inert), (0x00BC9, 0x00BC9, Class::Inert),
    (0x00BCD, 0x00BCD, Class::Zero), (0x00BCE, 0x00BCF, Class::Inert), (0x00BD1, 0x00BD6, Class::Inert),
    (0x00BD8, 0x00BE5, Class::Inert), (0x00BFB, 0x00BFF, Class::Inert), (0x00C00, 0x00C00, Class::Zero),
    (0x00C04, 0x00C04, Class::Zero), (0x00C0D, 0x00C0D, Class::Inert), (0x00C11, 0x00C11, Class::Inert),
    (0x00C29, 0x00C29, Class::Inert), (0x00C3A, 0x00C3B, Class::Inert), (0x00C3C, 0x00C3C, Class::Zero),
    (0x00C3E, 0x00C40, Class::Zero), (0x00C45, 0x00C45, Class::Inert), (0x00C46, 0x00C48, Class::Zero),
    (0x00C49, 0x00C49, Class::Inert), (0x00C4A, 0x00C4D, Class::Zero), (0x00C4E, 0x00C54, Class::Inert),
    (0x00C55, 0x00C56, Class::Zero), (0x00C57, 0x00C57, Class::Inert), (0x00C5B, 0x00C5C, Class::Inert),
    (0x00C5E, 0x00C5F, Class::Inert), (0x00C62, 0x00C63, Class::Zero), (0x00C64, 0x00C65, Class::Inert),
    (0x00C70, 0x00C76, Class::Inert), (0x00C81, 0x00C81, Class::Zero), (0x00C8D, 0x00C8D, Class::Inert),
    (0x00C91, 0x00C91, Class::Inert), (0x00CA9, 0x00CA9, Class::Inert), (0x00CB4, 0x00CB4, Class::Inert),
    (0x00CBA, 0x00CBB, Class::Inert), (0x00CBC, 0x00CBC, Class::Zero), (0x00CBF, 0x00CBF, Class::Zero),
    (0x00CC5, 0x00CC5, Class::Inert), (0x00CC6, 0x00CC6, Class::Zero), (0x00CC9, 0x00CC9, Class::Inert),
    (0x00CCC, 0x00CCD, Class::Zero), (0x00CCE, 0x00CD4, Class::Inert), (0x00CD7, 0x00CDC, Class::Inert),
    (0x00CDF, 0x00CDF, Class::Inert), (0x00CE2, 0x00CE3, Class::Zero), (0x00CE4, 0x00CE5, Class::Inert),
    (0x00CF0, 0x00CF0, Class::Inert), (0x00CF4, 0x00CFF, Class::Inert), (0x00D00, 0x00D01, Class::Zero),
    (0x00D0D, 0x00D0D, Class::Inert), (0x00D11, 0x00D11, Class::Inert), (0x00D3B, 0x00D3C, Class::Zero),
    (0x00D41, 0x00D44, Class::Zero), (0x00D45, 0x00D45, Class::Inert), (0x00D49, 0x00D49, Class::Inert),
    (0x00D4D, 0x00D4D, Class::Zero), (0x00D50, 0x00D53, Class::Inert), (0x00D62, 0x00D63, Class::Zero),
    (0x00D64, 0x00D65, Class::Inert), (0x00D80, 0x00D80, Class::Inert), (0x00D81, 0x00D81, Class::Zero),
    (0x00D84, 0x00D84, Class::Inert), (0x00D97, 0x00D99, Class::Inert), (0x00DB2, 0x00DB2, Class::Inert),
    (0x00DBC, 0x00DBC, Class::Inert), (0x00DBE, 0x00DBF, Class::Inert), (0x00DC7, 0x00DC9, Class::Inert),
    (0x00DCA, 0x00DCA, Class::Zero), (0x00DCB, 0x00DCE, Class::Inert), (0x00DD2, 0x00DD4, Class::Zero),
    (0x00DD5, 0x00DD5, Class::Inert), (0x00DD6, 0x00DD6, Class::Zero), (0x00DD7, 0x00DD7, Class::Inert),
    (0x00DE0, 0x00DE5, Class::Inert), (0x00DF0, 0x00DF1, Class::Inert), (0x00DF5, 0x00E00, Class::Inert),
    (0x00E31, 0x00E31, Class::Zero), (0x00E34, 0x00E3A, Class::Zero), (0x00E3B, 0x00E3E, Class::Inert),
    (0x00E47, 0x00E4E, Class::Zero), (0x00E5C, 0x00E80, Class::Inert), (0x00E83, 0x00E83, Class::Inert),
    (0x00E85, 0x00E85, Class::Inert), (0x00E8B, 0x00E8B, Class::Inert), (0x00EA4, 0x00EA4, Class::Inert),
    (0x00EA6, 0x00EA6, Class::Inert), (0x00EB1, 0x00EB1, Class::Zero), (0x00EB4, 0x00EBC, Class::Zero),
    (0x00EBE, 0x00EBF, Class::Inert), (0x00EC5, 0x00EC5, Class::Inert), (0x00EC7, 0x00EC7, Class::Inert),
    (0x00EC8, 0x00ECE, Class::Zero), (0x00ECF, 0x00ECF, Class::Inert), (0x00EDA, 0x00EDB, Class::Inert),
    (0x00EE0, 0x00EFF, Class::Inert), (0x00F18, 0x00F19, Class::Zero), (0x00F35, 0x00F35, Class::Zero),
    (0x00F37, 0x00F37, Class::Zero), (0x00F39, 0x00F39, Class::Zero), (0x00F48, 0x00F48, Class::Inert),
    (0x00F6D, 0x00F70, Class::Inert), (0x00F71, 0x00F7E, Class::Zero), (0x00F80, 0x00F84, Class::Zero),
    (0x00F86, 0x00F87, Class::Zero), (0x00F8D, 0x00F97, Class::Zero), (0x00F98, 0x00F98, Class::Inert),
    (0x00F99, 0x00FBC, Class::Zero), (0x00FBD, 0x00FBD, Class::Inert), (0x00FC6, 0x00FC6, Class::Zero),
    (0x00FCD, 0x00FCD, Class::Inert), (0x00FDB, 0x00FFF, Class::Inert), (0x0102D, 0x01030, Class::Zero),
    (0x01032, 0x01037, Class::Zero), (0x01039, 0x0103A, Class::Zero), (0x0103D, 0x0103E, Class::Zero),
    (0x01058, 0x01059, Class::Zero), (0x0105E, 0x01060, Class::Zero), (0x01071, 0x01074, Class::Zero),
    (0x01082, 0x01082, Class::Zero), (0x01085, 0x01086, Class::Zero), (0x0108D, 0x0108D, Class::Zero),
    (0x0109D, 0x0109D, Class::Zero), (0x010C6, 0x010C6, Class::Inert), (0x010C8, 0x010CC, Class::Inert),
    (0x010CE, 0x010CF, Class::Inert), (0x01100, 0x0115F, Class::Wide), (0x01160, 0x011FF, Class::Zero),
    (0x01249, 0x01249, Class::Inert), (0x0124E, 0x0124F, Class::Inert), (0x01257, 0x01257, Class::Inert),
    (0x01259, 0x01259, Class::Inert), (0x0125E, 0x0125F, Class::Inert), (0x01289, 0x01289, Class::Inert),
    (0x0128E, 0x0128F, Class::Inert), (0x012B1, 0x012B1, Class::Inert), (0x012B6, 0x012B7, Class::Inert),
    (0x012BF, 0x012BF, Class::Inert), (0x012C1, 0x012C1, Class::Inert), (0x012C6, 0x012C7, Class::Inert),
    (0x012D7, 0x012D7, Class::Inert), (0x01311, 0x01311, Class::Inert), (0x01316, 0x01317, Class::Inert),
    (0x0135B, 0x0135C, Class::Inert), (0x0135D, 0x0135F, Class::Zero), (0x0137D, 0x0137F, Class::Inert),
    (0x0139A, 0x0139F, Class::Inert), (0x013F6, 0x013F7, Class::Inert), (0x013FE, 0x013FF, Class::Inert),
    (0x0169D, 0x0169F, Class::Inert), (0x016F9, 0x016FF, Class::Inert), (0x01712, 0x01714, Class::Zero),
    (0x01716, 0x0171E, Class::Inert), (0x01732, 0x01733, Class::Zero), (0x01737, 0x0173F, Class::Inert),
    (0x01752, 0x01753, Class::Zero), (0x01754, 0x0175F, Class::Inert), (0x0176D, 0x0176D, Class::Inert),
    (0x01771, 0x01771, Class::Inert), (0x01772, 0x01773, Class::Zero), (0x01774, 0x0177F, Class::Inert),
    (0x017B4, 0x017B5, Class::Zero), (0x017B7, 0x017BD, Class::Zero), (0x017C6, 0x017C6, Class::Zero),
    (0x017C9, 0x017D3, Class::Zero), (0x017DD, 0x017DD, Class::Zero), (0x017DE, 0x017DF, Class::Inert),
    (0x017EA, 0x017EF, Class::Inert), (0x017FA, 0x017FF, Class::Inert), (0x0180B, 0x0180F, Class::Zero),
    (0x0181A, 0x0181F, Class::Inert), (0x01879, 0x0187F, Class::Inert), (0x01885, 0x01886, Class::Zero),
    (0x018A9, 0x018A9, Class::Zero), (0x018AB, 0x018AF, Class::Inert), (0x018F6, 0x018FF, Class::Inert),
    (0x0191F, 0x0191F, Class::Inert), (0x01920, 0x01922, Class::Zero), (0x01927, 0x01928, Class::Zero),
    (0x0192C, 0x0192F, Class::Inert), (0x01932, 0x01932, Class::Zero), (0x01939, 0x0193B, Class::Zero),
    (0x0193C, 0x0193F, Class::Inert), (0x01941, 0x01943, Class::Inert), (0x0196E, 0x0196F, Class::Inert),
    (0x01975, 0x0197F, Class::Inert), (0x019AC, 0x019AF, Class::Inert), (0x019CA, 0x019CF, Class::Inert),
    (0x019DB, 0x019DD, Class::Inert), (0x01A17, 0x01A18, Class::Zero), (0x01A1B, 0x01A1B, Class::Zero),
    (0x01A1C, 0x01A1D, Class::Inert), (0x01A56, 0x01A56, Class::Zero), (0x01A58, 0x01A5E, Class::Zero),
    (0x01A5F, 0x01A5F, Class::Inert), (0x01A60, 0x01A60, Class::Zero), (0x01A62, 0x01A62, Class::Zero),
    (0x01A65, 0x01A6C, Class::Zero), (0x01A73, 0x01A7C, Class::Zero), (0x01A7D, 0x01A7E, Class::Inert),
    (0x01A7F, 0x01A7F, Class::Zero), (0x01A8A, 0x01A8F, Class::Inert), (0x01A9A, 0x01A9F, Class::Inert),
    (0x01AAE, 0x01AAF, Class::Inert), (0x01AB0, 0x01ACE, Class::Zero), (0x01ACF, 0x01AFF, Class::Inert),
    (0x01B00, 0x01B03, Class::Zero), (0x01B34, 0x01B34, Class::Zero), (0x01B36, 0x01B3A, Class::Zero),
    (0x01B3C, 0x01B3C, Class::Zero), (0x01B42, 0x01B42, Class::Zero), (0x01B4D, 0x01B4F, Class::Inert),
    (0x01B6B, 0x01B73, Class::Zero), (0x01B7F, 0x01B7F, Class::Inert), (0x01B80, 0x01B81, Class::Zero),
    (0x01BA2, 0x01BA5, Class::Zero), (0x01BA8, 0x01BA9, Class::Zero), (0x01BAB, 0x01BAD, Class::Zero),
    (0x01BE6, 0x01BE6, Class::Zero), (0x01BE8, 0x01BE9, Class::Zero), (0x01BED, 0x01BED, Class::Zero),
    (0x01BEF, 0x01BF1, Class::Zero), (0x01BF4, 0x01BFB, Class::Inert), (0x01C2C, 0x01C33, Class::Zero),
    (0x01C36, 0x01C37, Class::Zero), (0x01C38, 0x01C3A, Class::Inert), (0x01C4A, 0x01C4C, Class::Inert),
    (0x01C89, 0x01C8F, Class::Inert), (0x01CBB, 0x01CBC, Class::Inert), (0x01CC8, 0x01CCF, Class::Inert),
    (0x01CD0, 0x01CD2, Class::Zero), (0x01CD4, 0x01CE0, Class::Zero), (0x01CE2, 0x01CE8, Class::Zero),
    (0x01CED, 0x01CED, Class::Zero), (0x01CF4, 0x01CF4, Class::Zero), (0x01CF8, 0x01CF9, Class::Zero),
    (0x01CFB, 0x01CFF, Class::Inert), (0x01DC0, 0x01DFF, Class::Zero), (0x01F16, 0x01F17, Class::Inert),
    (0x01F1E, 0x01F1F, Class::Inert), (0x01F46, 0x01F47, Class::Inert), (0x01F4E, 0x01F4F, Class::Inert),
    (0x01F58, 0x01F58, Class::Inert), (0x01F5A, 0x01F5A, Class::Inert), (0x01F5C, 0x01F5C, Class::Inert),
    (0x01F5E, 0x01F5E, Class::Inert), (0x01F7E, 0x01F7F, Class::Inert), (0x01FB5, 0x01FB5, Class::Inert),
    (0x01FC5, 0x01FC5, Class::Inert), (0x01FD4, 0x01FD5, Class::Inert), (0x01FDC, 0x01FDC, Class::Inert),
    (0x01FF0, 0x01FF1, Class::Inert), (0x01FF5, 0x01FF5, Class::Inert), (0x01FFF, 0x01FFF, Class::Inert),
    (0x0200B, 0x0200F, Class::Zero), (0x02028, 0x02029, Class::Inert), (0x0202A, 0x0202E, Class::Zero),
    (0x02060, 0x02064, Class::Zero), (0x02065, 0x02065, Class::Inert), (0x02066, 0x0206F, Class::Zero),
    (0x02072, 0x02073, Class::Inert), (0x0208F, 0x0208F, Class::Inert), (0x0209D, 0x0209F, Class::Inert),
    (0x020C1, 0x020CF, Class::Inert), (0x020D0, 0x020F0, Class::Zero), (0x020F1, 0x020FF, Class::Inert),
    (0x0218C, 0x0218F, Class::Inert), (0x0231A, 0x0231B, Class::Wide), (0x02329, 0x0232A, Class::Wide),
    (0x023E9, 0x023EC, Class::Wide), (0x023F0, 0x023F0, Class::Wide), (0x023F3, 0x023F3, Class::Wide),
    (0x02427, 0x0243F, Class::Inert), (0x0244B, 0x0245F, Class::Inert), (0x025FD, 0x025FE, Class::Wide),
    (0x02614, 0x02615, Class::Wide), (0x02648, 0x02653, Class::Wide), (0x0267F, 0x0267F, Class::Wide),
    (0x02693, 0x02693, Class::Wide), (0x026A1, 0x026A1, Class::Wide), (0x026AA, 0x026AB, Class::Wide),
    (0x026BD, 0x026BE, Class::Wide), (0x026C4, 0x026C5, Class::Wide), (0x026CE, 0x026CE, Class::Wide),
    (0x026D4, 0x026D4, Class::Wide), (0x026EA, 0x026EA, Class::Wide), (0x026F2, 0x026F3, Class::Wide),
    (0x026F5, 0x026F5, Class::Wide), (0x026FA, 0x026FA, Class::Wide), (0x026FD, 0x026FD, Class::Wide),
    (0x02705, 0x02705, Class::Wide), (0x0270A, 0x0270B, Class::Wide), (0x02728, 0x02728, Class::Wide),
    (0x0274C, 0x0274C, Class::Wide), (0x0274E, 0x0274E, Class::Wide), (0x02753, 0x02755, Class::Wide),
    (0x02757, 0x02757, Class::Wide), (0x02795, 0x02797, Class::Wide), (0x027B0, 0x027B0, Class::Wide),
    (0x027BF, 0x027BF, Class::Wide), (0x02B1B, 0x02B1C, Class::Wide), (0x02B50, 0x02B50, Class::Wide),
    (0x02B55, 0x02B55, Class::Wide), (0x02B74, 0x02B75, Class::Inert), (0x02B96, 0x02B96, Class::Inert),
    (0x02CEF, 0x02CF1, Class::Zero), (0x02CF4, 0x02CF8, Class::Inert), (0x02D26, 0x02D26, Class::Inert),
    (0x02D28, 0x02D2C, Class::Inert), (0x02D2E, 0x02D2F, Class::Inert), (0x02D68, 0x02D6E, Class::Inert),
    (0x02D71, 0x02D7E, Class::Inert), (0x02D7F, 0x02D7F, Class::Zero), (0x02D97, 0x02D9F, Class::Inert),
    (0x02DA7, 0x02DA7, Class::Inert), (0x02DAF, 0x02DAF, Class::Inert), (0x02DB7, 0x02DB7, Class::Inert),
    (0x02DBF, 0x02DBF, Class::Inert), (0x02DC7, 0x02DC7, Class::Inert), (0x02DCF, 0x02DCF, Class::Inert),
    (0x02DD7, 0x02DD7, Class::Inert), (0x02DDF, 0x02DDF, Class::Inert), (0x02DE0, 0x02DFF, Class::Zero),
    (0x02E5E, 0x02E7F, Class::Inert), (0x02E80, 0x02E99, Class::Wide), (0x02E9A, 0x02E9A, Class::Inert),
    (0x02E9B, 0x02EF3, Class::Wide), (0x02EF4, 0x02EFF, Class::Inert), (0x02F00, 0x02FD5, Class::Wide),
    (0x02FD6, 0x02FEF, Class::Inert), (0x02FF0, 0x03029, Class::Wide), (0x0302A, 0x0302D, Class::Zero),
    (0x0302E, 0x0303E, Class::Wide), (0x03040, 0x03040, Class::Inert), (0x03041, 0x03096, Class::Wide),
    (0x03097, 0x03098, Class::Inert), (0x03099, 0x0309A, Class::Zero), (0x0309B, 0x030FF, Class::Wide),
    (0x03100, 0x03104, Class::Inert), (0x03105, 0x0312F, Class::Wide), (0x03130, 0x03130, Class::Inert),
    (0x03131, 0x0318E, Class::Wide), (0x0318F, 0x0318F, Class::Inert), (0x03190, 0x031E3, Class::Wide),
    (0x031E4, 0x031EE, Class::Inert), (0x031EF, 0x0321E, Class::Wide), (0x0321F, 0x0321F, Class::Inert),
    (0x03220, 0x0A48C, Class::Wide), (0x0A48D, 0x0A48F, Class::Inert), (0x0A490, 0x0A4C6, Class::Wide),
    (0x0A4C7, 0x0A4CF, Class::Inert), (0x0A62C, 0x0A63F, Class::Inert), (0x0A66F, 0x0A672, Class::Zero),
    (0x0A674, 0x0A67D, Class::Zero), (0x0A69E, 0x0A69F, Class::Zero), (0x0A6F0, 0x0A6F1, Class::Zero),
    (0x0A6F8, 0x0A6FF, Class::Inert), (0x0A7CB, 0x0A7CF, Class::Inert), (0x0A7D2, 0x0A7D2, Class::Inert),
    (0x0A7D4, 0x0A7D4, Class::Inert), (0x0A7DA, 0x0A7F1, Class::Inert), (0x0A802, 0x0A802, Class::Zero),
    (0x0A806, 0x0A806, Class::Zero), (0x0A80B, 0x0A80B, Class::Zero), (0x0A825, 0x0A826, Class::Zero),
    (0x0A82C, 0x0A82C, Class::Zero), (0x0A82D, 0x0A82F, Class::Inert), (0x0A83A, 0x0A83F, Class::Inert),
    (0x0A878, 0x0A87F, Class::Inert), (0x0A8C4, 0x0A8C5, Class::Zero), (0x0A8C6, 0x0A8CD, Class::Inert),
    (0x0A8DA, 0x0A8DF, Class::Inert), (0x0A8E0, 0x0A8F1, Class::Zero), (0x0A8FF, 0x0A8FF, Class::Zero),
    (0x0A926, 0x0A92D, Class::Zero), (0x0A947, 0x0A951, Class::Zero), (0x0A954, 0x0A95E, Class::Inert),
    (0x0A960, 0x0A97C, Class::Wide), (0x0A97D, 0x0A97F, Class::Inert), (0x0A980, 0x0A982, Class::Zero),
    (0x0A9B3, 0x0A9B3, Class::Zero), (0x0A9B6, 0x0A9B9, Class::Zero), (0x0A9BC, 0x0A9BD, Class::Zero),
    (0x0A9CE, 0x0A9CE, Class::Inert), (0x0A9DA, 0x0A9DD, Class::Inert), (0x0A9E5, 0x0A9E5, Class::Zero),
    (0x0A9FF, 0x0A9FF, Class::Inert), (0x0AA29, 0x0AA2E, Class::Zero), (0x0AA31, 0x0AA32, Class::Zero),
    (0x0AA35, 0x0AA36, Class::Zero), (0x0AA37, 0x0AA3F, Class::Inert), (0x0AA43, 0x0AA43, Class::Zero),
    (0x0AA4C, 0x0AA4C, Class::Zero), (0x0AA4E, 0x0AA4F, Class::Inert), (0x0AA5A, 0x0AA5B, Class::Inert),
    (0x0AA7C, 0x0AA7C, Class::Zero), (0x0AAB0, 0x0AAB0, Class::Zero), (0x0AAB2, 0x0AAB4, Class::Zero),
    (0x0AAB7, 0x0AAB8, Class::Zero), (0x0AABE, 0x0AABF, Class::Zero), (0x0AAC1, 0x0AAC1, Class::Zero),
    (0x0AAC3, 0x0AADA, Class::Inert), (0x0AAEC, 0x0AAED, Class::Zero), (0x0AAF6, 0x0AAF6, Class::Zero),
    (0x0AAF7, 0x0AB00, Class::Inert), (0x0AB07, 0x0AB08, Class::Inert), (0x0AB0F, 0x0AB10, Class::Inert),
    (0x0AB17, 0x0AB1F, Class::Inert), (0x0AB27, 0x0AB27, Class::Inert), (0x0AB2F, 0x0AB2F, Class::Inert),
    (0x0AB6C, 0x0AB6F, Class::Inert), (0x0ABE5, 0x0ABE5, Class::Zero), (0x0ABE8, 0x0ABE8, Class::Zero),
    (0x0ABED, 0x0ABED, Class::Zero), (0x0ABEE, 0x0ABEF, Class::Inert), (0x0ABFA, 0x0ABFF, Class::Inert),
    (0x0AC00, 0x0D7A3, Class::Wide), (0x0D7A4, 0x0D7AF, Class::Inert), (0x0D7B0, 0x0D7C6, Class::Zero),
    (0x0D7C7, 0x0D7CA, Class::Inert), (0x0D7CB, 0x0D7FB, Class::Zero), (0x0D7FC, 0x0DFFF, Class::Inert),
    (0x0F900, 0x0FA6D, Class::Wide), (0x0FA6E, 0x0FA6F, Class::Inert), (0x0FA70, 0x0FAD9, Class::Wide),
    (0x0FADA, 0x0FAFF, Class::Inert), (0x0FB07, 0x0FB12, Class::Inert), (0x0FB18, 0x0FB1C, Class::Inert),
    (0x0FB1E, 0x0FB1E, Class::Zero), (0x0FB37, 0x0FB37, Class::Inert), (0x0FB3D, 0x0FB3D, Class::Inert),
    (0x0FB3F, 0x0FB3F, Class::Inert), (0x0FB42, 0x0FB42, Class::Inert), (0x0FB45, 0x0FB45, Class::Inert),
    (0x0FBC3, 0x0FBD2, Class::Inert), (0x0FD90, 0x0FD91, Class::Inert), (0x0FDC8, 0x0FDCE, Class::Inert),
    (0x0FDD0, 0x0FDEF, Class::Inert), (0x0FE00, 0x0FE0F, Class::Zero), (0x0FE10, 0x0FE19, Class::Wide),
    (0x0FE1A, 0x0FE1F, Class::Inert), (0x0FE20, 0x0FE2F, Class::Zero), (0x0FE30, 0x0FE52, Class::Wide),
    (0x0FE53, 0x0FE53, Class::Inert), (0x0FE54, 0x0FE66, Class::Wide), (0x0FE67, 0x0FE67, Class::Inert),
    (0x0FE68, 0x0FE6B, Class::Wide), (0x0FE6C, 0x0FE6F, Class::Inert), (0x0FE75, 0x0FE75, Class::Inert),
    (0x0FEFD, 0x0FEFE, Class::Inert), (0x0FEFF, 0x0FEFF, Class::Zero), (0x0FF00, 0x0FF00, Class::Inert),
    (0x0FF01, 0x0FF60, Class::Wide), (0x0FFBF, 0x0FFC1, Class::Inert), (0x0FFC8, 0x0FFC9, Class::Inert),
    (0x0FFD0, 0x0FFD1, Class::Inert), (0x0FFD8, 0x0FFD9, Class::Inert), (0x0FFDD, 0x0FFDF, Class::Inert),
    (0x0FFE0, 0x0FFE6, Class::Wide), (0x0FFE7, 0x0FFE7, Class::Inert), (0x0FFEF, 0x0FFF8, Class::Inert),
    (0x0FFF9, 0x0FFFB, Class::Zero), (0x0FFFE, 0x0FFFF, Class::Inert), (0x1000C, 0x1000C, Class::Inert),
    (0x10027, 0x10027, Class::Inert), (0x1003B, 0x1003B, Class::Inert), (0x1003E, 0x1003E, Class::Inert),
    (0x1004E, 0x1004F, Class::Inert), (0x1005E, 0x1007F, Class::Inert), (0x100FB, 0x100FF, Class::Inert),
    (0x10103, 0x10106, Class::Inert), (0x10134, 0x10136, Class::Inert), (0x1018F, 0x1018F, Class::Inert),
    (0x1019D, 0x1019F, Class::Inert), (0x101A1, 0x101CF, Class::Inert), (0x101FD, 0x101FD, Class::Zero),
    (0x101FE, 0x1027F, Class::Inert), (0x1029D, 0x1029F, Class::Inert), (0x102D1, 0x102DF, Class::Inert),
    (0x102E0, 0x102E0, Class::Zero), (0x102FC, 0x102FF, Class::Inert), (0x10324, 0x1032C, Class::Inert),
    (0x1034B, 0x1034F, Class::Inert), (0x10376, 0x1037A, Class::Zero), (0x1037B, 0x1037F, Class::Inert),
    (0x1039E, 0x1039E, Class::Inert), (0x103C4, 0x103C7, Class::Inert), (0x103D6, 0x103FF, Class::Inert),
    (0x1049E, 0x1049F, Class::Inert), (0x104AA, 0x104AF, Class::Inert), (0x104D4, 0x104D7, Class::Inert),
    (0x104FC, 0x104FF, Class::Inert), (0x10528, 0x1052F, Class::Inert), (0x10564, 0x1056E, Class::Inert),
    (0x1057B, 0x1057B, Class::Inert), (0x1058B, 0x1058B, Class::Inert), (0x10593, 0x10593, Class::Inert),
    (0x10596, 0x10596, Class::Inert), (0x105A2, 0x105A2, Class::Inert), (0x105B2, 0x105B2, Class::Inert),
    (0x105BA, 0x105BA, Class::Inert), (0x105BD, 0x105FF, Class::Inert), (0x10737, 0x1073F, Class::Inert),
    (0x10756, 0x1075F, Class::Inert), (0x10768, 0x1077F, Class::Inert), (0x10786, 0x10786, Class::Inert),
    (0x107B1, 0x107B1, Class::Inert), (0x107BB, 0x107FF, Class::Inert), (0x10806, 0x10807, Class::Inert),
    (0x10809, 0x10809, Class::Inert), (0x10836, 0x10836, Class::Inert), (0x10839, 0x1083B, Class::Inert),
    (0x1083D, 0x1083E, Class::Inert), (0x10856, 0x10856, Class::Inert), (0x1089F, 0x108A6, Class::Inert),
    (0x108B0, 0x108DF, Class::Inert), (0x108F3, 0x108F3, Class::Inert), (0x108F6, 0x108FA, Class::Inert),
    (0x1091C, 0x1091E, Class::Inert), (0x1093A, 0x1093E, Class::Inert), (0x10940, 0x1097F, Class::Inert),
    (0x109B8, 0x109BB, Class::Inert), (0x109D0, 0x109D1, Class::Inert), (0x10A01, 0x10A03, Class::Zero),
    (0x10A04, 0x10A04, Class::Inert), (0x10A05, 0x10A06, Class::Zero), (0x10A07, 0x10A0B, Class::Inert),
    (0x10A0C, 0x10A0F, Class::Zero), (0x10A14, 0x10A14, Class::Inert), (0x10A18, 0x10A18, Class::Inert),
    (0x10A36, 0x10A37, Class::Inert), (0x10A38, 0x10A3A, Class::Zero), (0x10A3B, 0x10A3E, Class::Inert),
    (0x10A3F, 0x10A3F, Class::Zero), (0x10A49, 0x10A4F, Class::Inert), (0x10A59, 0x10A5F, Class::Inert),
    (0x10AA0, 0x10ABF, Class::Inert), (0x10AE5, 0x10AE6, Class::Zero), (0x10AE7, 0x10AEA, Class::Inert),
    (0x10AF7, 0x10AFF, Class::Inert), (0x10B36, 0x10B38, Class::Inert), (0x10B56, 0x10B57, Class::Inert),
    (0x10B73, 0x10B77, Class::Inert), (0x10B92, 0x10B98, Class::Inert), (0x10B9D, 0x10BA8, Class::Inert),
    (0x10BB0, 0x10BFF, Class::Inert), (0x10C49, 0x10C7F, Class::Inert), (0x10CB3, 0x10CBF, Class::Inert),
    (0x10CF3, 0x10CF9, Class::Inert), (0x10D24, 0x10D27, Class::Zero), (0x10D28, 0x10D2F, Class::Inert),
    (0x10D3A, 0x10E5F, Class::Inert), (0x10E7F, 0x10E7F, Class::Inert), (0x10EAA, 0x10EAA, Class::Inert),
    (0x10EAB, 0x10EAC, Class::Zero), (0x10EAE, 0x10EAF, Class::Inert), (0x10EB2, 0x10EFC, Class::Inert),
    (0x10EFD, 0x10EFF, Class::Zero), (0x10F28, 0x10F2F, Class::Inert), (0x10F46, 0x10F50, Class::Zero),
    (0x10F5A, 0x10F6F, Class::Inert), (0x10F82, 0x10F85, Class::Zero), (0x10F8A, 0x10FAF, Class::Inert),
    (0x10FCC, 0x10FDF, Class::Inert), (0x10FF7, 0x10FFF, Class::Inert), (0x11001, 0x11001, Class::Zero),
    (0x11038, 0x11046, Class::Zero), (0x1104E, 0x11051, Class::Inert), (0x11070, 0x11070, Class::Zero),
    (0x11073, 0x11074, Class::Zero), (0x11076, 0x1107E, Class::Inert), (0x1107F, 0x11081, Class::Zero),
    (0x110B3, 0x110B6, Class::Zero), (0x110B9, 0x110BA, Class::Zero), (0x110C2, 0x110C2, Class::Zero),
    (0x110C3, 0x110CC, Class::Inert), (0x110CE, 0x110CF, Class::Inert), (0x110E9, 0x110EF, Class::Inert),
    (0x110FA, 0x110FF, Class::Inert), (0x11100, 0x11102, Class::Zero), (0x11127, 0x1112B, Class::Zero),
    (0x1112D, 0x11134, Class::Zero), (0x11135, 0x11135, Class::Inert), (0x11148, 0x1114F, Class::Inert),
    (0x11173, 0x11173, Class::Zero), (0x11177, 0x1117F, Class::Inert), (0x11180, 0x11181, Class::Zero),
    (0x111B6, 0x111BE, Class::Zero), (0x111C9, 0x111CC, Class::Zero), (0x111CF, 0x111CF, Class::Zero),
    (0x111E0, 0x111E0, Class::Inert), (0x111F5, 0x111FF, Class::Inert), (0x11212, 0x11212, Class::Inert),
    (0x1122F, 0x11231, Class::Zero), (0x11234, 0x11234, Class::Zero), (0x11236, 0x11237, Class::Zero),
    (0x1123E, 0x1123E, Class::Zero), (0x11241, 0x11241, Class::Zero), (0x11242, 0x1127F, Class::Inert),
    (0x11287, 0x11287, Class::Inert), (0x11289, 0x11289, Class::Inert), (0x1128E, 0x1128E, Class::Inert),
    (0x1129E, 0x1129E, Class::Inert), (0x112AA, 0x112AF, Class::Inert), (0x112DF, 0x112DF, Class::Zero),
    (0x112E3, 0x112EA, Class::Zero), (0x112EB, 0x112EF, Class::Inert), (0x112FA, 0x112FF, Class::Inert),
    (0x11300, 0x11301, Class::Zero), (0x11304, 0x11304, Class::Inert), (0x1130D, 0x1130E, Class::Inert),
    (0x11311, 0x11312, Class::Inert), (0x11329, 0x11329, Class::Inert), (0x11331, 0x11331, Class::Inert),
    (0x11334, 0x11334, Class::Inert), (0x1133A, 0x1133A, Class::Inert), (0x1133B, 0x1133C, Class::Zero),
    (0x11340, 0x11340, Class::Zero), (0x11345, 0x11346, Class::Inert), (0x11349, 0x1134A, Class::Inert),
    (0x1134E, 0x1134F, Class::Inert), (0x11351, 0x11356, Class::Inert), (0x11358, 0x1135C, Class::Inert),
    (0x11364, 0x11365, Class::Inert), (0x11366, 0x1136C, Class::Zero), (0x1136D, 0x1136F, Class::Inert),
    (0x11370, 0x11374, Class::Zero), (0x11375, 0x113FF, Class::Inert), (0x11438, 0x1143F, Class::Zero),
    (0x11442, 0x11444, Class::Zero), (0x11446, 0x11446, Class::Zero), (0x1145C, 0x1145C, Class::Inert),
    (0x1145E, 0x1145E, Class::Zero), (0x11462, 0x1147F, Class::Inert), (0x114B3, 0x114B8, Class::Zero),
    (0x114BA, 0x114BA, Class::Zero), (0x114BF, 0x114C0, Class::Zero), (0x114C2, 0x114C3, Class::Zero),
    (0x114C8, 0x114CF, Class::Inert), (0x114DA, 0x1157F, Class::Inert), (0x115B2, 0x115B5, Class::Zero),
    (0x115B6, 0x115B7, Class::Inert), (0x115BC, 0x115BD, Class::Zero), (0x115BF, 0x115C0, Class::Zero),
    (0x115DC, 0x115DD, Class::Zero), (0x115DE, 0x115FF, Class::Inert), (0x11633, 0x1163A, Class::Zero),
    (0x1163D, 0x1163D, Class::Zero), (0x1163F, 0x11640, Class::Zero), (0x11645, 0x1164F, Class::Inert),
    (0x1165A, 0x1165F, Class::Inert), (0x1166D, 0x1167F, Class::Inert), (0x116AB, 0x116AB, Class::Zero),
    (0x116AD, 0x116AD, Class::Zero), (0x116B0, 0x116B5, Class::Zero), (0x116B7, 0x116B7, Class::Zero),
    (0x116BA, 0x116BF, Class::Inert), (0x116CA, 0x116FF, Class::Inert), (0x1171B, 0x1171C, Class::Inert),
    (0x1171D, 0x1171F, Class::Zero), (0x11722, 0x11725, Class::Zero), (0x11727, 0x1172B, Class::Zero),
    (0x1172C, 0x1172F, Class::Inert), (0x11747, 0x117FF, Class::Inert), (0x1182F, 0x11837, Class::Zero),
    (0x11839, 0x1183A, Class::Zero), (0x1183C, 0x1189F, Class::Inert), (0x118F3, 0x118FE, Class::Inert),
    (0x11907, 0x11908, Class::Inert), (0x1190A, 0x1190B, Class::Inert), (0x11914, 0x11914, Class::Inert),
    (0x11917, 0x11917, Class::Inert), (0x11936, 0x11936, Class::Inert), (0x11939, 0x1193A, Class::Inert),
    (0x1193B, 0x1193C, Class::Zero), (0x1193E, 0x1193E, Class::Zero), (0x11943, 0x11943, Class::Zero),
    (0x11947, 0x1194F, Class::Inert), (0x1195A, 0x1199F, Class::Inert), (0x119A8, 0x119A9, Class::Inert),
    (0x119D4, 0x119D7, Class::Zero), (0x119D8, 0x119D9, Class::Inert), (0x119DA, 0x119DB, Class::Zero),
    (0x119E0, 0x119E0, Class::Zero), (0x119E5, 0x119FF, Class::Inert), (0x11A01, 0x11A0A, Class::Zero),
    (0x11A33, 0x11A38, Class::Zero), (0x11A3B, 0x11A3E, Class::Zero), (0x11A47, 0x11A47, Class::Zero),
    (0x11A48, 0x11A4F, Class::Inert), (0x11A51, 0x11A56, Class::Zero), (0x11A59, 0x11A5B, Class::Zero),
    (0x11A8A, 0x11A96, Class::Zero), (0x11A98, 0x11A99, Class::Zero), (0x11AA3, 0x11AAF, Class::Inert),
    (0x11AF9, 0x11AFF, Class::Inert), (0x11B0A, 0x11BFF, Class::Inert), (0x11C09, 0x11C09, Class::Inert),
    (0x11C30, 0x11C36, Class::Zero), (0x11C37, 0x11C37, Class::Inert), (0x11C38, 0x11C3D, Class::Zero),
    (0x11C3F, 0x11C3F, Class::Zero), (0x11C46, 0x11C4F, Class::Inert), (0x11C6D, 0x11C6F, Class::Inert),
    (0x11C90, 0x11C91, Class::Inert), (0x11C92, 0x11CA7, Class::Zero), (0x11CA8, 0x11CA8, Class::Inert),
    (0x11CAA, 0x11CB0, Class::Zero), (0x11CB2, 0x11CB3, Class::Zero), (0x11CB5, 0x11CB6, Class::Zero),
    (0x11CB7, 0x11CFF, Class::Inert), (0x11D07, 0x11D07, Class::Inert), (0x11D0A, 0x11D0A, Class::Inert),
    (0x11D31, 0x11D36, Class::Zero), (0x11D37, 0x11D39, Class::Inert), (0x11D3A, 0x11D3A, Class::Zero),
    (0x11D3B, 0x11D3B, Class::Inert), (0x11D3C, 0x11D3D, Class::Zero), (0x11D3E, 0x11D3E, Class::Inert),
    (0x11D3F, 0x11D45, Class::Zero), (0x11D47, 0x11D47, Class::Zero), (0x11D48, 0x11D4F, Class::Inert),
    (0x11D5A, 0x11D5F, Class::Inert), (0x11D66, 0x11D66, Class::Inert), (0x11D69, 0x11D69, Class::Inert),
    (0x11D8F, 0x11D8F, Class::Inert), (0x11D90, 0x11D91, Class::Zero), (0x11D92, 0x11D92, Class::Inert),
    (0x11D95, 0x11D95, Class::Zero), (0x11D97, 0x11D97, Class::Zero), (0x11D99, 0x11D9F, Class::Inert),
    (0x11DAA, 0x11EDF, Class::Inert), (0x11EF3, 0x11EF4, Class::Zero), (0x11EF9, 0x11EFF, Class::Inert),
    (0x11F00, 0x11F01, Class::Zero), (0x11F11, 0x11F11, Class::Inert), (0x11F36, 0x11F3A, Class::Zero),
    (0x11F3B, 0x11F3D, Class::Inert), (0x11F40, 0x11F40, Class::Zero), (0x11F42, 0x11F42, Class::Zero),
    (0x11F5A, 0x11FAF, Class::Inert), (0x11FB1, 0x11FBF, Class::Inert), (0x11FF2, 0x11FFE, Class::Inert),
    (0x1239A, 0x123FF, Class::Inert), (0x1246F, 0x1246F, Class::Inert), (0x12475, 0x1247F, Class::Inert),
    (0x12544, 0x12F8F, Class::Inert), (0x12FF3, 0x12FFF, Class::Inert), (0x13430, 0x13440, Class::Zero),
    (0x13447, 0x13455, Class::Zero), (0x13456, 0x143FF, Class::Inert), (0x14647, 0x167FF, Class::Inert),
    (0x16A39, 0x16A3F, Class::Inert), (0x16A5F, 0x16A5F, Class::Inert), (0x16A6A, 0x16A6D, Class::Inert),
    (0x16ABF, 0x16ABF, Class::Inert), (0x16ACA, 0x16ACF, Class::Inert), (0x16AEE, 0x16AEF, Class::Inert),
    (0x16AF0, 0x16AF4, Class::Zero), (0x16AF6, 0x16AFF, Class::Inert), (0x16B30, 0x16B36, Class::Zero),
    (0x16B46, 0x16B4F, Class::Inert), (0x16B5A, 0x16B5A, Class::Inert), (0x16B62, 0x16B62, Class::Inert),
    (0x16B78, 0x16B7C, Class::Inert), (0x16B90, 0x16E3F, Class::Inert), (0x16E9B, 0x16EFF, Class::Inert),
    (0x16F4B, 0x16F4E, Class::Inert), (0x16F4F, 0x16F4F, Class::Zero), (0x16F88, 0x16F8E, Class::Inert),
    (0x16F8F, 0x16F92, Class::Zero), (0x16FA0, 0x16FDF, Class::Inert), (0x16FE0, 0x16FE3, Class::Wide),
    (0x16FE4, 0x16FE4, Class::Zero), (0x16FE5, 0x16FEF, Class::Inert), (0x16FF0, 0x16FF1, Class::Wide),
    (0x16FF2, 0x16FFF, Class::Inert), (0x17000, 0x187F7, Class::Wide), (0x187F8, 0x187FF, Class::Inert),
    (0x18800, 0x18CD5, Class::Wide), (0x18CD6, 0x18CFF, Class::Inert), (0x18D00, 0x18D08, Class::Wide),
    (0x18D09, 0x1AFEF, Class::Inert), (0x1AFF0, 0x1AFF3, Class::Wide), (0x1AFF4, 0x1AFF4, Class::Inert),
    (0x1AFF5, 0x1AFFB, Class::Wide), (0x1AFFC, 0x1AFFC, Class::Inert), (0x1AFFD, 0x1AFFE, Class::Wide),
    (0x1AFFF, 0x1AFFF, Class::Inert), (0x1B000, 0x1B122, Class::Wide), (0x1B123, 0x1B131, Class::Inert),
    (0x1B132, 0x1B132, Class::Wide), (0x1B133, 0x1B14F, Class::Inert), (0x1B150, 0x1B152, Class::Wide),
    (0x1B153, 0x1B154, Class::Inert), (0x1B155, 0x1B155, Class::Wide), (0x1B156, 0x1B163, Class::Inert),
    (0x1B164, 0x1B167, Class::Wide), (0x1B168, 0x1B16F, Class::Inert), (0x1B170, 0x1B2FB, Class::Wide),
    (0x1B2FC, 0x1BBFF, Class::Inert), (0x1BC6B, 0x1BC6F, Class::Inert), (0x1BC7D, 0x1BC7F, Class::Inert),
    (0x1BC89, 0x1BC8F, Class::Inert), (0x1BC9A, 0x1BC9B, Class::Inert), (0x1BC9D, 0x1BC9E, Class::Zero),
    (0x1BCA0, 0x1BCA3, Class::Zero), (0x1BCA4, 0x1CEFF, Class::Inert), (0x1CF00, 0x1CF2D, Class::Zero),
    (0x1CF2E, 0x1CF2F, Class::Inert), (0x1CF30, 0x1CF46, Class::Zero), (0x1CF47, 0x1CF4F, Class::Inert),
    (0x1CFC4, 0x1CFFF, Class::Inert), (0x1D0F6, 0x1D0FF, Class::Inert), (0x1D127, 0x1D128, Class::Inert),
    (0x1D167, 0x1D169, Class::Zero), (0x1D173, 0x1D182, Class::Zero), (0x1D185, 0x1D18B, Class::Zero),
    (0x1D1AA, 0x1D1AD, Class::Zero), (0x1D1EB, 0x1D1FF, Class::Inert), (0x1D242, 0x1D244, Class::Zero),
    (0x1D246, 0x1D2BF, Class::Inert), (0x1D2D4, 0x1D2DF, Class::Inert), (0x1D2F4, 0x1D2FF, Class::Inert),
    (0x1D357, 0x1D35F, Class::Inert), (0x1D379, 0x1D3FF, Class::Inert), (0x1D455, 0x1D455, Class::Inert),
    (0x1D49D, 0x1D49D, Class::Inert), (0x1D4A0, 0x1D4A1, Class::Inert), (0x1D4A3, 0x1D4A4, Class::Inert),
    (0x1D4A7, 0x1D4A8, Class::Inert), (0x1D4AD, 0x1D4AD, Class::Inert), (0x1D4BA, 0x1D4BA, Class::Inert),
    (0x1D4BC, 0x1D4BC, Class::Inert), (0x1D4C4, 0x1D4C4, Class::Inert), (0x1D506, 0x1D506, Class::Inert),
    (0x1D50B, 0x1D50C, Class::Inert), (0x1D515, 0x1D515, Class::Inert), (0x1D51D, 0x1D51D, Class::Inert),
    (0x1D53A, 0x1D53A, Class::Inert), (0x1D53F, 0x1D53F, Class::Inert), (0x1D545, 0x1D545, Class::Inert),
    (0x1D547, 0x1D549, Class::Inert), (0x1D551, 0x1D551, Class::Inert), (0x1D6A6, 0x1D6A7, Class::Inert),
    (0x1D7CC, 0x1D7CD, Class::Inert), (0x1DA00, 0x1DA36, Class::Zero), (0x1DA3B, 0x1DA6C, Class::Zero),
    (0x1DA75, 0x1DA75, Class::Zero), (0x1DA84, 0x1DA84, Class::Zero), (0x1DA8C, 0x1DA9A, Class::Inert),
    (0x1DA9B, 0x1DA9F, Class::Zero), (0x1DAA0, 0x1DAA0, Class::Inert), (0x1DAA1, 0x1DAAF, Class::Zero),
    (0x1DAB0, 0x1DEFF, Class::Inert), (0x1DF1F, 0x1DF24, Class::Inert), (0x1DF2B, 0x1DFFF, Class::Inert),
    (0x1E000, 0x1E006, Class::Zero), (0x1E007, 0x1E007, Class::Inert), (0x1E008, 0x1E018, Class::Zero),
    (0x1E019, 0x1E01A, Class::Inert), (0x1E01B, 0x1E021, Class::Zero), (0x1E022, 0x1E022, Class::Inert),
    (0x1E023, 0x1E024, Class::Zero), (0x1E025, 0x1E025, Class::Inert), (0x1E026, 0x1E02A, Class::Zero),
    (0x1E02B, 0x1E02F, Class::Inert), (0x1E06E, 0x1E08E, Class::Inert), (0x1E08F, 0x1E08F, Class::Zero),
    (0x1E090, 0x1E0FF, Class::Inert), (0x1E12D, 0x1E12F, Class::Inert), (0x1E130, 0x1E136, Class::Zero),
    (0x1E13E, 0x1E13F, Class::Inert), (0x1E14A, 0x1E14D, Class::Inert), (0x1E150, 0x1E28F, Class::Inert),
    (0x1E2AE, 0x1E2AE, Class::Zero), (0x1E2AF, 0x1E2BF, Class::Inert), (0x1E2EC, 0x1E2EF, Class::Zero),
    (0x1E2FA, 0x1E2FE, Class::Inert), (0x1E300, 0x1E4CF, Class::Inert), (0x1E4EC, 0x1E4EF, Class::Zero),
    (0x1E4FA, 0x1E7DF, Class::Inert), (0x1E7E7, 0x1E7E7, Class::Inert), (0x1E7EC, 0x1E7EC, Class::Inert),
    (0x1E7EF, 0x1E7EF, Class::Inert), (0x1E7FF, 0x1E7FF, Class::Inert), (0x1E8C5, 0x1E8C6, Class::Inert),
    (0x1E8D0, 0x1E8D6, Class::Zero), (0x1E8D7, 0x1E8FF, Class::Inert), (0x1E944, 0x1E94A, Class::Zero),
    (0x1E94C, 0x1E94F, Class::Inert), (0x1E95A, 0x1E95D, Class::Inert), (0x1E960, 0x1EC70, Class::Inert),
    (0x1ECB5, 0x1ED00, Class::Inert), (0x1ED3E, 0x1EDFF, Class::Inert), (0x1EE04, 0x1EE04, Class::Inert),
    (0x1EE20, 0x1EE20, Class::Inert), (0x1EE23, 0x1EE23, Class::Inert), (0x1EE25, 0x1EE26, Class::Inert),
    (0x1EE28, 0x1EE28, Class::Inert), (0x1EE33, 0x1EE33, Class::Inert), (0x1EE38, 0x1EE38, Class::Inert),
    (0x1EE3A, 0x1EE3A, Class::Inert), (0x1EE3C, 0x1EE41, Class::Inert), (0x1EE43, 0x1EE46, Class::Inert),
    (0x1EE48, 0x1EE48, Class::Inert), (0x1EE4A, 0x1EE4A, Class::Inert), (0x1EE4C, 0x1EE4C, Class::Inert),
    (0x1EE50, 0x1EE50, Class::Inert), (0x1EE53, 0x1EE53, Class::Inert), (0x1EE55, 0x1EE56, Class::Inert),
    (0x1EE58, 0x1EE58, Class::Inert), (0x1EE5A, 0x1EE5A, Class::Inert), (0x1EE5C, 0x1EE5C, Class::Inert),
    (0x1EE5E, 0x1EE5E, Class::Inert), (0x1EE60, 0x1EE60, Class::Inert), (0x1EE63, 0x1EE63, Class::Inert),
    (0x1EE65, 0x1EE66, Class::Inert), (0x1EE6B, 0x1EE6B, Class::Inert), (0x1EE73, 0x1EE73, Class::Inert),
    (0x1EE78, 0x1EE78, Class::Inert), (0x1EE7D, 0x1EE7D, Class::Inert), (0x1EE7F, 0x1EE7F, Class::Inert),
    (0x1EE8A, 0x1EE8A, Class::Inert), (0x1EE9C, 0x1EEA0, Class::Inert), (0x1EEA4, 0x1EEA4, Class::Inert),
    (0x1EEAA, 0x1EEAA, Class::Inert), (0x1EEBC, 0x1EEEF, Class::Inert), (0x1EEF2, 0x1EFFF, Class::Inert),
    (0x1F004, 0x1F004, Class::Wide), (0x1F02C, 0x1F02F, Class::Inert), (0x1F094, 0x1F09F, Class::Inert),
    (0x1F0AF, 0x1F0B0, Class::Inert), (0x1F0C0, 0x1F0C0, Class::Inert), (0x1F0CF, 0x1F0CF, Class::Wide),
    (0x1F0D0, 0x1F0D0, Class::Inert), (0x1F0F6, 0x1F0FF, Class::Inert), (0x1F18E, 0x1F18E, Class::Wide),
    (0x1F191, 0x1F19A, Class::Wide), (0x1F1AE, 0x1F1E5, Class::Inert), (0x1F200, 0x1F202, Class::Wide),
    (0x1F203, 0x1F20F, Class::Inert), (0x1F210, 0x1F23B, Class::Wide), (0x1F23C, 0x1F23F, Class::Inert),
    (0x1F240, 0x1F248, Class::Wide), (0x1F249, 0x1F24F, Class::Inert), (0x1F250, 0x1F251, Class::Wide),
    (0x1F252, 0x1F25F, Class::Inert), (0x1F260, 0x1F265, Class::Wide), (0x1F266, 0x1F2FF, Class::Inert),
    (0x1F300, 0x1F320, Class::Wide), (0x1F32D, 0x1F335, Class::Wide), (0x1F337, 0x1F37C, Class::Wide),
    (0x1F37E, 0x1F393, Class::Wide), (0x1F3A0, 0x1F3CA, Class::Wide), (0x1F3CF, 0x1F3D3, Class::Wide),
    (0x1F3E0, 0x1F3F0, Class::Wide), (0x1F3F4, 0x1F3F4, Class::Wide), (0x1F3F8, 0x1F43E, Class::Wide),
    (0x1F440, 0x1F440, Class::Wide), (0x1F442, 0x1F4FC, Class::Wide), (0x1F4FF, 0x1F53D, Class::Wide),
    (0x1F54B, 0x1F54E, Class::Wide), (0x1F550, 0x1F567, Class::Wide), (0x1F57A, 0x1F57A, Class::Wide),
    (0x1F595, 0x1F596, Class::Wide), (0x1F5A4, 0x1F5A4, Class::Wide), (0x1F5FB, 0x1F64F, Class::Wide),
    (0x1F680, 0x1F6C5, Class::Wide), (0x1F6CC, 0x1F6CC, Class::Wide), (0x1F6D0, 0x1F6D2, Class::Wide),
    (0x1F6D5, 0x1F6D7, Class::Wide), (0x1F6D8, 0x1F6DB, Class::Inert), (0x1F6DC, 0x1F6DF, Class::Wide),
    (0x1F6EB, 0x1F6EC, Class::Wide), (0x1F6ED, 0x1F6EF, Class::Inert), (0x1F6F4, 0x1F6FC, Class::Wide),
    (0x1F6FD, 0x1F6FF, Class::Inert), (0x1F777, 0x1F77A, Class::Inert), (0x1F7DA, 0x1F7DF, Class::Inert),
    (0x1F7E0, 0x1F7EB, Class::Wide), (0x1F7EC, 0x1F7EF, Class::Inert), (0x1F7F0, 0x1F7F0, Class::Wide),
    (0x1F7F1, 0x1F7FF, Class::Inert), (0x1F80C, 0x1F80F, Class::Inert), (0x1F848, 0x1F84F, Class::Inert),
    (0x1F85A, 0x1F85F, Class::Inert), (0x1F888, 0x1F88F, Class::Inert), (0x1F8AE, 0x1F8AF, Class::Inert),
    (0x1F8B2, 0x1F8FF, Class::Inert), (0x1F90C, 0x1F93A, Class::Wide), (0x1F93C, 0x1F945, Class::Wide),
    (0x1F947, 0x1F9FF, Class::Wide), (0x1FA54, 0x1FA5F, Class::Inert), (0x1FA6E, 0x1FA6F, Class::Inert),
    (0x1FA70, 0x1FA7C, Class::Wide), (0x1FA7D, 0x1FA7F, Class::Inert), (0x1FA80, 0x1FA88, Class::Wide),
    (0x1FA89, 0x1FA8F, Class::Inert), (0x1FA90, 0x1FABD, Class::Wide), (0x1FABE, 0x1FABE, Class::Inert),
    (0x1FABF, 0x1FAC5, Class::Wide), (0x1FAC6, 0x1FACD, Class::Inert), (0x1FACE, 0x1FADB, Class::Wide),
    (0x1FADC, 0x1FADF, Class::Inert), (0x1FAE0, 0x1FAE8, Class::Wide), (0x1FAE9, 0x1FAEF, Class::Inert),
    (0x1FAF0, 0x1FAF8, Class::Wide), (0x1FAF9, 0x1FAFF, Class::Inert), (0x1FB93, 0x1FB93, Class::Inert),
    (0x1FBCB, 0x1FBEF, Class::Inert), (0x1FBFA, 0x1FFFF, Class::Inert), (0x20000, 0x2A6DF, Class::Wide),
    (0x2A6E0, 0x2A6FF, Class::Inert), (0x2A700, 0x2B739, Class::Wide), (0x2B73A, 0x2B73F, Class::Inert),
    (0x2B740, 0x2B81D, Class::Wide), (0x2B81E, 0x2B81F, Class::Inert), (0x2B820, 0x2CEA1, Class::Wide),
    (0x2CEA2, 0x2CEAF, Class::Inert), (0x2CEB0, 0x2EBE0, Class::Wide), (0x2EBE1, 0x2EBEF, Class::Inert),
    (0x2EBF0, 0x2EE5D, Class::Wide), (0x2EE5E, 0x2F7FF, Class::Inert), (0x2F800, 0x2FA1D, Class::Wide),
    (0x2FA1E, 0x2FFFF, Class::Inert), (0x30000, 0x3134A, Class::Wide), (0x3134B, 0x3134F, Class::Inert),
    (0x31350, 0x323AF, Class::Wide), (0x323B0, 0xE0000, Class::Inert), (0xE0001, 0xE0001, Class::Zero),
    (0xE0002, 0xE001F, Class::Inert), (0xE0020, 0xE007F, Class::Zero), (0xE0080, 0xE00FF, Class::Inert),
    (0xE0100, 0xE01EF, Class::Zero), (0xE01F0, 0xEFFFF, Class::Inert), (0xFFFFE, 0xFFFFF, Class::Inert),
    (0x10FFFE, 0x10FFFF, Class::Inert),
];

/// `iswspace` in the reference locale. `wc.c` tests it only for printable characters, so
/// U+2028/U+2029 — space to the locale, but not printable — never separate words.
#[rustfmt::skip]
const WSPACE: &[(u32, u32)] = &[
(0x0009, 0x000D), (0x0020, 0x0020), (0x1680, 0x1680), (0x2000, 0x2006), (0x2008, 0x200A),
(0x2028, 0x2029), (0x205F, 0x205F), (0x3000, 0x3000),
];

/// GNU's `iswnbspace` (coreutils 9.4 `wc.c`): the spaces the locale does not call space
/// but `wc` treats as separators unless `POSIXLY_CORRECT` is set.
const NBSD: [u32; 4] = [0x00A0, 0x2007, 0x202F, 0x2060];

/// The class of a code point, as the reference locale defines it. A code point above
/// U+10FFFF — which the reference's decoder does produce, from an `F5`..`F7` lead byte
/// (see `upstream::utf8`) — is not printable, like every other code point it does not name.
pub fn class(cp: u32) -> Class {
    if cp > 0x10_FFFF {
        return Class::Inert;
    }
    let mut lo = 0usize;
    let mut hi = CLASS.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let (a, b, c) = CLASS[mid];
        if cp < a {
            hi = mid;
        } else if cp > b {
            lo = mid + 1;
        } else {
            return c;
        }
    }
    Class::One
}

/// Whether the reference locale calls this a space (`wc -w`'s separator), before GNU's
/// non-breaking-space rule.
pub fn locale_space(cp: u32) -> bool {
    let mut lo = 0usize;
    let mut hi = WSPACE.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let (a, b) = WSPACE[mid];
        if cp < a {
            hi = mid;
        } else if cp > b {
            lo = mid + 1;
        } else {
            return true;
        }
    }
    false
}

/// `iswnbspace` of GNU's `wc.c` — verbatim but for the flag, which is the environment's.
pub fn nbsp_space(cp: u32) -> bool {
    NBSD.contains(&cp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_ordered_and_disjoint() {
        let mut prev_end = None;
        for &(a, b, c) in CLASS {
            assert!(a <= b, "{a:#x}..{b:#x}");
            assert!(
                !matches!(c, Class::One),
                "{a:#x}: the default must not be listed"
            );
            if let Some((e, pc)) = prev_end {
                assert!(a > e, "{a:#x}..{b:#x} overlaps the range before it");
                // Adjacent ranges of the same class would be one range: the table is a
                // partition, not a list of accidents.
                assert!(
                    a > e + 1 || pc != c,
                    "{a:#x} continues the previous range of the same class"
                );
            }
            prev_end = Some((b, c));
        }
        assert_eq!(CLASS.last().map(|r| r.1), Some(0x10_FFFF));
        let mut prev_end = None;
        for &(a, b) in WSPACE {
            assert!(a <= b);
            if let Some(e) = prev_end {
                assert!(a > e + 1, "U+{a:04X} continues the previous range");
            }
            prev_end = Some(b);
        }
    }

    /// The classes the reference tool itself was asked about (the runs of
    /// `wc -L`/`-w`/`-m` recorded in `tests/golden/text.yaml` as `wc-*-table`).
    #[test]
    fn the_classes_match_the_reference_on_every_probe() {
        let cases: &[(u32, Class)] = &[
            // ASCII: controls inert, the rest one column.
            (0x00, Class::Inert),
            (0x01, Class::Inert),
            (0x1F, Class::Inert),
            (0x7F, Class::Inert),
            (0x20, Class::One),
            (0x21, Class::One),
            (0x7E, Class::One),
            // C1 controls and the Latin-1 ranges, as glibc's C.UTF-8 names them.
            (0x80, Class::Inert),
            (0x9F, Class::Inert),
            (0xA0, Class::One),
            (0xAD, Class::One),
            (0xE9, Class::One),
            // combining marks are printable and take no column
            (0x300, Class::Zero),
            (0x301, Class::Zero),
            (0x36F, Class::Zero),
            (0x378, Class::Inert), // unassigned
            (0x4DC0, Class::Wide), // Yijing hexagrams: wide in glibc's table
            (0x1680, Class::One),
            (0x2000, Class::One),
            (0x2028, Class::Inert),
            (0x2029, Class::Inert),
            (0x202F, Class::One),
            (0x205F, Class::One),
            (0x2060, Class::Zero),
            (0x2061, Class::Zero),
            (0x20DD, Class::Zero),
            (0x2E80, Class::Wide),
            (0x3000, Class::Wide),
            (0x3001, Class::Wide),
            (0x4E00, Class::Wide),
            (0x9FFF, Class::Wide),
            (0xAC00, Class::Wide),
            (0xD800, Class::Inert),
            (0xF8FF, Class::One),
            (0xFB00, Class::One),
            (0xFE00, Class::Zero),
            (0xFF01, Class::Wide),
            (0xFF60, Class::Wide),
            (0xFF61, Class::One),
            (0xFFF9, Class::Zero),
            (0xFFFD, Class::One),
            (0x1F300, Class::Wide),
            (0x1F600, Class::Wide),
            (0xE0001, Class::Zero),
            (0xF0000, Class::One),
            (0x10FFFF, Class::Inert),
            (0x11_0000, Class::Inert),
            (0x1F_FFFF, Class::Inert),
        ];
        for (cp, want) in cases {
            assert_eq!(class(*cp), *want, "U+{cp:04X}");
        }
    }

    #[test]
    fn separators_are_the_locales_plus_gnus_four() {
        // The locale's own space class.
        for cp in [
            0x09u32, 0x0A, 0x0B, 0x0C, 0x0D, 0x20, 0x1680, 0x2000, 0x2006, 0x2008, 0x200A, 0x2028,
            0x2029, 0x205F, 0x3000,
        ] {
            assert!(locale_space(cp), "U+{cp:04X}");
        }
        // GNU adds these four (and only these four).
        for cp in NBSD {
            assert!(nbsp_space(cp), "U+{cp:04X}");
            assert!(!locale_space(cp), "U+{cp:04X}: not the locale's");
        }
        // Everything else is not a separator, including the controls GNU's help calls
        // whitespace-adjacent and the format characters.
        for cp in [
            0x00u32, 0x1C, 0x1D, 0x1E, 0x1F, 0x85, 0x200B, 0x200C, 0x202E, 0xFEFF,
        ] {
            assert!(!locale_space(cp) && !nbsp_space(cp), "U+{cp:04X}");
        }
    }

    /// The two properties must not disagree with what GNU's `wc.c` guards: `wc.c` only
    /// reaches the space test for a printable character, and the only locale spaces that
    /// are not printable are U+2028 and U+2029 — which must therefore be `Inert`.
    #[test]
    fn unprintable_spaces_do_not_separate() {
        for &(a, b) in WSPACE {
            let mut cp = a;
            while cp <= b {
                if class(cp) == Class::Inert {
                    assert!(
                        matches!(cp, 0x09..=0x0D | 0x20 | 0x2028 | 0x2029),
                        "U+{cp:04X}"
                    );
                }
                cp += 1;
            }
        }
    }
}
