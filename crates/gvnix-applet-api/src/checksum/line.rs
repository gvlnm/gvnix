//! One line of a checksum list, read the way GNU reads it: `split_3` and its helpers in
//! `src/digest.c` (9.4), ported byte for byte.
//!
//! Fresh rather than copied for one reason, recorded in UPSTREAM.md with the measurement:
//! the vendored upstream parses a checksum line with three parsers of its own
//! (`vendor/uutils-coreutils/src/uucore/src/lib/features/checksum/validate.rs:246-450`),
//! written for `cksum`, which *does* accept base64 digests and any algorithm's tag.
//! `sha256sum` 9.4 accepts neither, and its own rules — the 66-byte minimum line length
//! (digest.c:160-163), `SHA256` only, the `bsd_reversed` one-format-per-file rule
//! (digest.c:885-901), and the strict file-name unescaping (digest.c:586-632) — are what
//! G5 compares against. Porting GNU's function is the reuse here; it is the reference
//! implementation this applet is specified against.
//!
//! C strings are the awkward part: GNU modifies the line in place, NUL-terminates it, and
//! then uses both `s_len` (for the bounds) and the NUL (for the digest and name fields).
//! Two rules follow, and both are tested:
//!
//!   * a byte past `s_len` reads as `0` (`at`), and
//!   * the file name a *non*-escaped line gives is the bytes from its start to the first
//!     NUL (a C string), while an escaped line with a NUL anywhere in its name is
//!     improperly formatted (`filename_unescape`, digest.c:613-616).

//!
//! api-0.110: moved here from `sha256sum` and parameterized by [`Rules`] for the whole
//! family; `sha256sum`'s path (`Rules::Fixed`) is unchanged.

use super::algo::{Algo, from_base64, to_hex};

/// What a program accepts in a checksum line (api-0.110): `digest.c` as each program is
/// compiled. `sha256sum`'s (`Fixed`) is the port this file started as; `Blake2b` and
/// `Cksum` are the `#if HASH_ALGO_BLAKE2 || HASH_ALGO_CKSUM` parts of `split_3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rules {
    /// `md5sum` … `sha512sum`: one tag, a digest of `algo.hex_len()` hex digits.
    Fixed(Algo),
    /// `b2sum`: `BLAKE2b` or `BLAKE2b-BITS` tags, and an untagged digest's length from its
    /// own hex digits (2..=128, even).
    Blake2b,
    /// `cksum`: with `-a` (`Some`) that algorithm's tag, base64 or hex digests; without it,
    /// tagged lines only, each naming its algorithm (`algorithm_from_tag`).
    Cksum(Option<Algo>),
}

impl Rules {
    /// `MIN_DIGEST_LINE_LENGTH` (digest.c:160-168): digest hex + blank + one name byte, or
    /// 3 (`-l 8`) where the length is not known before the line.
    fn min_line(self) -> usize {
        match self {
            Rules::Fixed(a) => a.hex_len() + 1 + 1,
            Rules::Blake2b | Rules::Cksum(_) => 3,
        }
    }

    fn blake2_or_cksum(self) -> bool {
        !matches!(self, Rules::Fixed(_))
    }
}

/// `algorithm_tags`' match (`algorithm_from_tag`, digest.c): the word up to a blank, `-` or
/// `(`, compared exactly.
fn algorithm_from_tag(s: &[u8]) -> Option<Algo> {
    let end = s
        .iter()
        .position(|&c| iswhite(c) || c == b'-' || c == b'(' || c == 0)
        .unwrap_or(s.len());
    let word = std::str::from_utf8(&s[..end]).ok()?;
    super::algo::CKSUM_NAMES
        .iter()
        .filter_map(|n| Algo::from_cksum_name(n))
        .find(|a| a.type_string() == word)
}

/// What the name in a line is, after its escaping (if any) was undone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// The name to open, never copied out of the line: a list line may be any length and
    /// `run()` must hold it once (spec card `bounded_memory: true`, 08 §2, and the review's
    /// measurement in NOTES.md "Check-mode memory"). This is GNU's shape too: one buffer
    /// per list, `filename_unescape` writing into it in place (digest.c:577-632). The
    /// name's bytes are [`name_of`]'s result.
    pub name: Name,
    /// The digest field as hex: as written for a hex field (any case), decoded from
    /// base64 for one of `cksum`'s.
    pub digest: Vec<u8>,
    /// The algorithm this line checks with: the program's, a `BLAKE2b-BITS` tag's length or
    /// an untagged BLAKE2b digest's, `cksum`'s tag's.
    pub algo: Algo,
    /// A BSD (`SHA256 (name) = digest`) line: GNU always treats it as text mode, and it is
    /// the one form `--tag` writes.
    pub tagged: bool,
}

/// Where the name one line gives is. Both forms point at bytes the caller already holds,
/// so a long file name costs no more than the line it is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Name {
    /// `start..end` in the line `split_line` was given: the bytes as the line holds them,
    /// up to its first NUL. A C string, which is why the name can be shorter than the rest
    /// of the line.
    InLine(usize, usize),
    /// `0..len` in the buffer `split_line` was given to unescape into: the line's
    /// `\`-escapes undone, as GNU does in place.
    InBuf(usize),
}

/// The name's bytes, whichever way the line spelled it. Both arguments outlive the result
/// (one lifetime for both): the name is a slice of the line, or of the buffer an unescape
/// wrote, and nothing here copies either.
pub fn name_of<'a>(l: &Listed, line: &'a [u8], buf: &'a [u8]) -> &'a [u8] {
    match l.name {
        Name::InLine(start, end) => &line[start..end],
        Name::InBuf(len) => &buf[..len],
    }
}

/// Whether the file names seen so far were the plain or the "BSD reversed" form, so that
/// the two cannot be mixed (digest.c:885-901, on the global `bsd_reversed` at 201). GNU keeps it
/// starts at `-1` and is *per input file* (`digest_check` runs one file at a time).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NameForm {
    /// `bsd_reversed == -1`: nothing decided yet.
    #[default]
    Unknown,
    /// `bsd_reversed == 0`: `<digest> <marker><name>`, the form this program writes.
    Standard,
    /// `bsd_reversed == 1`: `<digest><whitespace><name>`, with no marker byte.
    Reversed,
}

/// `#define ISWHITE(c) ((c) == ' ' || (c) == '\t')` (digest.c:575).
fn iswhite(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

/// `s[i]` with C's rule that a position at or past the end of a NUL-terminated string
/// reads as `0`.
fn at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

/// `problematic_chars` (digest.c:563-573): a name that needs `\`-escaping when printed.
pub fn problematic_chars(name: &[u8]) -> bool {
    name.iter().any(|&c| c == b'\\' || c == b'\n' || c == b'\r')
}

/// `print_filename` with `escape` true (digest.c:914-941): `'\n'` → `\n`, `'\r'` → `\r`,
/// `'\\'` → `\\`. It stops at a NUL, like the C loop it comes from.
pub fn escape_name(name: &[u8], out: &mut Vec<u8>) {
    for &c in name {
        match c {
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\\' => out.extend_from_slice(b"\\\\"),
            // The name of a real file never holds a NUL; one in a checksum line ends the
            // name, as it ends every C string that reads it.
            0 => break,
            _ => out.push(c),
        }
    }
}

/// `filename_unescape` (digest.c:577-632), writing into the caller's buffer as GNU modifies
/// the one buffer it holds for the list, in place. `out` is cleared first; the length written
/// is returned, so the name is `out[..n]`. It answers `nullptr` — "this line is not properly
/// formatted" — for a name that ends with an odd backslash, holds a backslash before anything
/// but `\`, `n` or `r`, or holds a NUL; here that is `None`.
fn filename_unescape(s: &[u8], out: &mut Vec<u8>) -> Option<usize> {
    out.clear();
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            b'\\' => {
                i += 1;
                if i >= s.len() {
                    // "File name ends with an unescaped backslash: invalid."
                    return None;
                }
                match s[i] {
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b'\\' => out.push(b'\\'),
                    _ => return None, // "Only '\', 'n' or 'r' may follow a backslash."
                }
                i += 1;
            }
            0 => return None, // "The file name may not contain a NUL."
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    Some(out.len())
}

/// `valid_digits` for a non-`cksum` build (digest.c:634-672): the field must be exactly
/// `digest_hex_bytes` hexadecimal digits. `cksum`'s base64 branch is `#if HASH_ALGO_CKSUM`,
/// which `sha256sum` is not compiled with — measured: `cargo xtask gnu-run sha256sum -- -c`
/// on a line with a 44-character base64 digest reports it improperly formatted.
///
/// api-0.110: `cksum` (`base64` true) also takes the base64 of the digest, answered as hex.
fn valid_digits(s: &[u8], hex_len: usize, base64: bool) -> Option<Vec<u8>> {
    let bytes = hex_len / 2;
    if base64 && s.len() == bytes.div_ceil(3) * 4 && s.len() != hex_len {
        return from_base64(s)
            .filter(|d| d.len() == bytes)
            .map(|d| to_hex(&d));
    }
    (s.len() == hex_len
        && s.iter()
            .all(|&c| c.is_ascii_digit() || matches!(c, b'a'..=b'f') || matches!(c, b'A'..=b'F')))
    .then(|| s.to_vec())
}

/// `hex_equal` (digest.c:1109-1128): compare the field with the digest this run computed,
/// ignoring the case of the hex digits. `digest` is already known to be `HEX_BYTES` long of
/// hex digits, so this is that comparison with the same tolerance.
pub fn digest_matches(digest: &[u8], computed_hex: &[u8]) -> bool {
    digest.len() == computed_hex.len()
        && digest
            .iter()
            .zip(computed_hex)
            .all(|(&a, &b)| a.eq_ignore_ascii_case(&b))
}

/// `bsd_split_3` (digest.c:674-717), on the bytes after `SHA256 (`. `from` is where those
/// bytes start in the line, so the name it finds is a place in the line rather than a copy
/// of it (`Name`, read with `name_of`); a line that escaped its name has it unescaped into
/// `out`, as GNU unescapes the one buffer of the list in place.
fn bsd_split(
    line: &[u8],
    from: usize,
    escaped: bool,
    out: &mut Vec<u8>,
    hex_len: usize,
    base64: bool,
) -> Option<(Name, Vec<u8>)> {
    let s = &line[from..];
    if s.is_empty() {
        return None;
    }
    // "Find end of filename": the LAST ')' on the line, so a name may hold one.
    let mut i = s.len() - 1;
    while i > 0 && s[i] != b')' {
        i -= 1;
    }
    if s[i] != b')' {
        return None;
    }
    // The name is the bytes before that ')': a range of the line, or the unescaped form
    // in `out`.
    let name = if escaped {
        Name::InBuf(filename_unescape(&s[..i], out)?)
    } else {
        Name::InLine(from, from + i)
    };
    let mut i = i + 1; // s[i++] = '\0' ends the name
    while iswhite(at(s, i)) {
        i += 1;
    }
    if at(s, i) != b'=' {
        return None;
    }
    i += 1;
    while iswhite(at(s, i)) {
        i += 1;
    }
    let digest = valid_digits(&s[i.min(s.len())..], hex_len, base64)?;
    Some((name, digest))
}

/// `split_3` (digest.c:758-912) for the program `rules` describes.
///
/// `None` is GNU's "this line is improperly formatted"; `Some(x)` is a line that names a
/// file. `form` is the per-list `bsd_reversed` state, updated as GNU updates it —
/// including on a line that is then rejected, which is how a file that starts with a
/// reversed line keeps accepting them and one that starts with a plain line never does.
/// `out` is the buffer an escaped name is unescaped into; the caller keeps one per list, as
/// GNU keeps one buffer per list, and reads the name with [`name_of`].
pub fn split_line(
    rules: &Rules,
    line: &[u8],
    form: &mut NameForm,
    out: &mut Vec<u8>,
) -> Option<Listed> {
    let rules = *rules;
    let base64 = matches!(rules, Rules::Cksum(_));
    let s_len = line.len();
    let mut i = 0;
    while iswhite(at(line, i)) {
        i += 1;
    }
    let mut escaped = false;
    if at(line, i) == b'\\' {
        i += 1;
        escaped = true;
    }

    // The algorithm of the line. `cksum` without `-a` reads tagged lines only and takes it
    // from the tag; the three checksums are not checkable (`algorithm_from_tag` in
    // `split_3`).
    let mut algo = match rules {
        Rules::Fixed(a) | Rules::Cksum(Some(a)) => a,
        Rules::Blake2b => Algo::Blake2b {
            bits: Algo::BLAKE2B_MAX_BITS,
        },
        Rules::Cksum(None) => {
            let a = algorithm_from_tag(&line[i.min(s_len)..])?;
            if a.is_checksum() {
                return None;
            }
            a
        }
    };
    let tag = algo.type_string().as_bytes();

    // A BSD-style line: `TAG (name) = digest`, with or without the space before the
    // parenthesis (digest.c:774-778, 797-841).
    if line.len() > i && line[i..].starts_with(tag) {
        i += tag.len();
        let mut hex_len = algo.hex_len();
        if rules.blake2_or_cksum() {
            // `#if HASH_ALGO_BLAKE2 || HASH_ALGO_CKSUM`: the byte after the tag is consumed
            // (`s[i++] = '\0'`) unless it is the `(` of the OpenSSL form, and a `-BITS`
            // length may follow, at most the algorithm's own.
            let length_specified = at(line, i) == b'-';
            if at(line, i) != b'(' {
                i += 1;
            }
            if length_specified {
                let digits = line[i.min(s_len)..]
                    .iter()
                    .take_while(|c| c.is_ascii_digit())
                    .count();
                let n: usize = std::str::from_utf8(&line[i..i + digits])
                    .ok()?
                    .parse()
                    .ok()?;
                if !(0 < n && n <= algo.bits() && n % 8 == 0) {
                    return None;
                }
                i += digits;
                hex_len = n / 4;
                if let Algo::Blake2b { bits } = &mut algo {
                    *bits = n as u16;
                }
            }
        }
        // The fixed programs do not compile that block, so no `-BITS` tag: `SHA256-256 (a)
        // = …` is not a `SHA256` followed by `(`, and the line is improper.
        if at(line, i) == b' ' {
            i += 1;
        }
        if at(line, i) == b'(' {
            i += 1;
            return bsd_split(line, i.min(line.len()), escaped, out, hex_len, base64).map(
                |(name, digest)| Listed {
                    name,
                    digest,
                    tagged: true,
                    algo,
                },
            );
        }
        return None;
    }
    if matches!(rules, Rules::Cksum(None)) {
        // "We only support tagged format without -a."
        return None;
    }

    // "Each line must have at least `min_digest_line_length` … more characters to contain
    // correct message digest information." (digest.c:843-848)
    let extra = usize::from(at(line, i) == b'\\');
    if s_len.saturating_sub(i) < rules.min_line() + extra {
        return None;
    }

    let digest_start = i;
    // BLAKE2b: the length is the run of hex digits the line starts with (digest.c:852-866).
    let mut hex_len = algo.hex_len();
    if let Algo::Blake2b { bits } = &mut algo {
        let n = line[i..]
            .iter()
            .take_while(|c| c.is_ascii_hexdigit())
            .count();
        if n < 2 || n % 2 != 0 || usize::from(Algo::BLAKE2B_MAX_BITS) / 4 < n {
            return None;
        }
        hex_len = n;
        *bits = (n * 4) as u16;
    }
    while at(line, i) != 0 && !iswhite(at(line, i)) {
        i += 1;
    }
    // "The digest must be followed by at least one whitespace character." (digest.c:875-877)
    if i == s_len {
        return None;
    }
    let field = &line[digest_start..i];
    i += 1; // s[i++] = '\0': the separator byte is consumed, whatever it was
    let digest = valid_digits(field, hex_len, base64)?;

    // "Don't allow mixing bsd and standard formats, to minimize security issues with
    // attackers renaming files with leading spaces." (digest.c:885-901)
    let mut binary = false;
    let mut name_from = i;
    if s_len.saturating_sub(i) == 1 || !matches!(at(line, i), b' ' | b'*') {
        if *form == NameForm::Standard {
            return None;
        }
        *form = NameForm::Reversed;
    } else if *form != NameForm::Reversed {
        *form = NameForm::Standard;
        binary = at(line, i) == b'*';
        name_from = i + 1;
    }
    let _ = binary; // the marker only decides the mode, and the digest is the same either way

    let rest = &line[name_from.min(s_len)..];
    let name = if escaped {
        // `filename_unescape (&s[i], s_len - i)`: the whole remainder must unescape, and a
        // NUL anywhere in it makes the line improper. It is unescaped into `out`.
        Name::InBuf(filename_unescape(rest, out)?)
    } else {
        // The name is a C string from here: it ends at the first NUL, and it is the
        // line's own bytes up to there.
        let end = rest.iter().position(|&c| c == 0).unwrap_or(rest.len());
        Name::InLine(name_from, name_from + end)
    };
    Some(Listed {
        name,
        digest,
        tagged: false,
        algo,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Rules = Rules::Fixed(Algo::Sha256);

    const H: &[u8] = b"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    /// The line as GNU would see it, with `X` standing for a valid 64-digit digest.
    fn l(line: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        for b in line {
            if *b == b'X' {
                v.extend_from_slice(H);
            } else {
                v.push(*b);
            }
        }
        v
    }

    fn show(line: &[u8]) -> String {
        String::from_utf8_lossy(line).into_owned()
    }

    /// A line that must parse, with the name it must give. The name is a place in the
    /// line or in the buffer the unescape wrote (`Name`, read with `name_of`), so the
    /// helper holds one buffer exactly as `run()` does — a test of one line keeps the one
    /// `digest_check` would keep for that list.
    fn good(line: &[u8], want: &[u8], form: NameForm) {
        let mut f = NameForm::Unknown;
        let mut buf = Vec::new();
        let got = split_line(&R, line, &mut f, &mut buf)
            .unwrap_or_else(|| panic!("parsed nothing: {}", show(line)));
        assert_eq!(name_of(&got, line, &buf), want, "{}", show(line));
        assert_eq!(got.digest, H, "{}", show(line));
        assert_eq!(f, form, "{}", show(line));
    }

    /// A line that must be "improperly formatted".
    fn bad(line: &[u8]) {
        assert_eq!(
            split_line(&R, line, &mut NameForm::Unknown, &mut Vec::new()),
            None,
            "{}",
            show(line),
        );
    }

    /// The plain form this program writes, and the one-byte variants of it. Each is
    /// measured with `cargo xtask gnu-run sha256sum -- -c <file>`: three spaces name
    /// ` a.txt`, `*` is a marker and not part of the name, leading blanks are skipped.
    #[test]
    fn plain_lines() {
        for (line, name) in [
            (l(b"X  a.txt"), b"a.txt".to_vec()),
            (l(b"X *a.txt"), b"a.txt".to_vec()),
            (l(b"X   a.txt"), b" a.txt".to_vec()),
            (l(b"\t  X   a"), b" a".to_vec()),
            // the `*` is a marker only in `X *a`, where it follows the separator byte
            // directly; `X  *a` names the file `*a` (measured: `sha256sum: '*a.txt': No
            // such file or directory`).
            (l(b"X  *a"), b"*a".to_vec()),
            (l(b"X  a "), b"a ".to_vec()),
        ] {
            good(&line, &name, NameForm::Standard);
        }
    }

    /// GNU's minimum line length: 64 digest bytes + 1 blank + 1 name byte (digest.c:160).
    #[test]
    fn minimum_length() {
        bad(&l(b"X ")); // 65 bytes: no name at all
        bad(&l(b"X")); // and no separator either
        good(&l(b"X x"), b"x", NameForm::Reversed);
        // 66 bytes of digest and blanks: the name is the one space left over, and GNU's
        // `s_len - i == 1` test is exactly this line (measured: `sha256sum -c` on it reports
        // ` : FAILED open or read`).
        good(&l(b"X  "), b" ", NameForm::Reversed);
    }

    /// The digest field must be exactly 64 hex digits — not 63, not 128, not base64.
    /// `cksum`'s base64 branch is `#if HASH_ALGO_CKSUM` (digest.c:640-658).
    #[test]
    fn digest_field() {
        bad(&l(b"X  a")[..65]);
        let mut long = H.to_vec();
        long.extend_from_slice(H);
        bad(&[long.as_slice(), b"  a"].concat());
        bad(b"b21lbGV0dGUgZHUgZnJvbWFnZSBiYXNlNjQgdGhhdCBpcyBsb25nIGVub3VnaA==  a");
        bad(b"notadigestatallbutlongenoughtothreeethecorrectsixtyfourbitsx  a");
        // upper case is a valid field, and compares equal (hex_equal, digest.c:1109-1128)
        let upper: Vec<u8> = H.iter().map(|c| c.to_ascii_uppercase()).collect();
        let mut buf = Vec::new();
        let got = split_line(
            &R,
            &[upper.as_slice(), b"  a"].concat(),
            &mut NameForm::Unknown,
            &mut buf,
        )
        .expect("line");
        assert_eq!(got.digest, upper, "the field is kept as it was written");
        assert!(digest_matches(&got.digest, H));
    }

    /// A line that is nothing but a digest has no separator after it.
    #[test]
    fn digest_must_be_followed_by_whitespace() {
        bad(H);
    }

    /// A single space between the digest and the name is the reversed form: GNU consumes
    /// that space as the separator and then finds a name byte where it expected ` ` or `*`
    /// (digest.c:886). Measured: a list of one such line checks the file (`a.txt: OK`), and
    /// a list that starts with one reads a later `  name` line as the name ` name`.
    #[test]
    fn one_space_is_the_reversed_form() {
        good(&l(b"X a.txt"), b"a.txt", NameForm::Reversed);
        good(&l(b"X *a.txt"), b"a.txt", NameForm::Standard);
    }

    /// One format per list: `bsd_reversed` (digest.c:885-901), measured with the lists in
    /// NOTES.md ("Check-mode line forms").
    #[test]
    fn formats_do_not_mix() {
        // The line stays alive while its name is read out of it, as in `run()`.
        let one = l(b"X\ta.txt");
        let two = l(b"X  b.txt");
        let mut f = NameForm::Unknown;
        let mut buf = Vec::new();
        let got = split_line(&R, &one, &mut f, &mut buf).expect("line");
        assert_eq!(name_of(&got, &one, &buf), b"a.txt");
        assert_eq!(f, NameForm::Reversed);
        let got = split_line(&R, &two, &mut f, &mut buf).expect("line");
        assert_eq!(
            name_of(&got, &two, &buf),
            b" b.txt",
            "the marker byte is part of the name once reversed",
        );

        let mut f = NameForm::Unknown;
        assert!(split_line(&R, &l(b"X  a"), &mut f, &mut Vec::new()).is_some());
        assert_eq!(f, NameForm::Standard);
        assert_eq!(split_line(&R, &l(b"X\ta"), &mut f, &mut Vec::new()), None);
    }

    /// The BSD form, with and without the space before the parenthesis, the last `)`
    /// winning, and the shapes GNU refuses.
    #[test]
    fn tagged_lines() {
        for (line, name) in [
            (l(b"SHA256 (a.txt) = X"), b"a.txt".to_vec()),
            (l(b"SHA256(a.txt)= X"), b"a.txt".to_vec()),
            (l(b"SHA256 (a.txt) =X"), b"a.txt".to_vec()),
            (l(b"SHA256 (a)) = X"), b"a)".to_vec()),
            (l(b"  SHA256 (a) = X"), b"a".to_vec()),
            (l(b"SHA256 (a\\nb) = X"), b"a\\nb".to_vec()),
            (l(b"\\SHA256 (a\\nb) = X"), b"a\nb".to_vec()),
        ] {
            let mut f = NameForm::Unknown;
            let mut buf = Vec::new();
            let got = split_line(&R, &line, &mut f, &mut buf)
                .unwrap_or_else(|| panic!("{}", show(&line)));
            assert!(got.tagged, "{}", show(&line));
            assert_eq!(name_of(&got, &line, &buf), name, "{}", show(&line));
            assert_eq!(got.digest, H);
            assert_eq!(f, NameForm::Unknown, "a BSD line decides nothing");
        }
        for line in [
            l(b"SHA256  (a) = X"),
            l(b"SHA256 (a) = X extra"),
            l(b"SHA256 (a) ="),
            l(b"MD5 (a) = X"),
            l(b"SHA256-256 (a) = X"),
            l(b"SHA256 X"),
            l(b"SHA256 (a.txt) = X "),
        ] {
            bad(&line);
        }
    }

    /// A leading `\` escapes the name; only `\\`, `\n` and `\r` may follow a backslash, a
    /// name may not end with a lone backslash and may not hold a NUL (digest.c:595-600, 613-621).
    /// Without the leading `\` the backslashes are literal bytes of the name.
    #[test]
    fn escaping() {
        good(&l(b"X  a\\nb"), b"a\\nb", NameForm::Standard);
        good(&l(b"\\X  a\\nb"), b"a\nb", NameForm::Standard);
        for bad_line in [
            l(b"\\X  a\\qb"),
            l(b"\\X  a\\"),
            l(b"\\X  a\0b"),
            l(b"\\X  trail\\"),
        ] {
            bad(&bad_line);
        }
        good(&l(b"X  trail\\"), b"trail\\", NameForm::Standard);
        good(&l(b"X  a\0b"), b"a", NameForm::Standard);
    }

    /// `problematic_chars` covers `\`, `\n` and `\r` only; `print_filename` escapes those
    /// three and stops at a NUL (digest.c:563-573, 914-941).
    #[test]
    fn escaping_for_output() {
        assert!(problematic_chars(b"a\\b"));
        assert!(problematic_chars(b"a\nb"));
        assert!(problematic_chars(b"a\rb"));
        assert!(!problematic_chars(b"a b"));
        assert!(!problematic_chars(b"a\tb"));
        let mut out = Vec::new();
        escape_name(b"a\\\n\rb", &mut out);
        assert_eq!(out, b"a\\\\\\n\\rb");
        out.clear();
        escape_name(b"a\0b", &mut out);
        assert_eq!(out, b"a");
        out.clear();
        escape_name(b"plain", &mut out);
        assert_eq!(out, b"plain");
    }

    /// `hex_equal` ignores case, needs the same length, and does not forgive a wrong digit.
    #[test]
    fn comparing() {
        assert!(digest_matches(H, H));
        let upper: Vec<u8> = H.iter().map(|c| c.to_ascii_uppercase()).collect();
        assert!(digest_matches(&upper, H));
        // The length guard is ours, not GNU's: `hex_equal` reads `digest_hex_bytes` chars
        // from a buffer `split_3` has already validated, and we return false rather than
        // read past the end of a slice that came from anywhere else.
        assert!(!digest_matches(&H[..63], H));
        assert!(!digest_matches(
            b"0000000000000000000000000000000000000000000000000000000000000000",
            H
        ));
    }

    /// api-0.110: the family's lines, each as GNU 9.4 read it in the reference image
    /// (`md5sum -c`, `b2sum -c` of `-l 256` and `--tag -l 256` lists, `cksum -c` of `-a md5`,
    /// `--base64` and untagged lists).
    fn parse(rules: Rules, line: &[u8]) -> Option<Listed> {
        split_line(&rules, line, &mut NameForm::Unknown, &mut Vec::new())
    }

    const MD5_ABC: &[u8] = b"900150983cd24fb0d6963f7d28e17f72";
    const B2_256: &[u8] = b"bddd813c634239723171ef3fee98579b94964e3bb1cb3e427262c8c068d52319";

    #[test]
    fn the_family_s_lines() {
        // md5sum: 32 digits, its own tag only
        let md5 = Rules::Fixed(Algo::Md5);
        assert!(parse(md5, &[MD5_ABC, b"  f"].concat()).is_some());
        assert!(parse(md5, &[b"MD5 (f) = ".as_slice(), MD5_ABC].concat()).is_some());
        assert_eq!(parse(md5, &[H, b"  f"].concat()), None, "a SHA256 digest");
        assert_eq!(parse(md5, &[b"SHA256 (f) = ".as_slice(), H].concat()), None);

        // b2sum: the length from the digest, or from the tag
        let got = parse(Rules::Blake2b, &[B2_256, b"  f"].concat()).expect("untagged 256");
        assert_eq!(got.algo, Algo::Blake2b { bits: 256 });
        let got = parse(
            Rules::Blake2b,
            &[b"BLAKE2b-256 (f) = ".as_slice(), B2_256].concat(),
        )
        .expect("tagged 256");
        assert_eq!(got.algo, Algo::Blake2b { bits: 256 });
        assert!(got.tagged);
        assert_eq!(
            parse(
                Rules::Blake2b,
                &[b"BLAKE2b-128 (f) = ".as_slice(), B2_256].concat()
            ),
            None,
            "the tag's length and the digest's must agree"
        );
        assert_eq!(parse(Rules::Blake2b, b"BLAKE2b-7 (f) = 6b"), None);
        assert_eq!(
            parse(Rules::Blake2b, b"6  f").map(|l| l.algo),
            None,
            "odd length"
        );
        assert_eq!(
            parse(Rules::Blake2b, b"6b  f").map(|l| l.algo),
            Some(Algo::Blake2b { bits: 8 }),
            "-l 8: `MIN_DIGEST_LINE_LENGTH` is 3"
        );

        // cksum without -a: tagged lines only, the tag names the algorithm
        let any = Rules::Cksum(None);
        let got = parse(any, &[b"MD5 (f) = ".as_slice(), MD5_ABC].concat()).expect("tagged");
        assert_eq!(got.algo, Algo::Md5);
        assert_eq!(parse(any, &[MD5_ABC, b"  f"].concat()), None, "untagged");
        assert_eq!(parse(any, b"CRC (f) = 1219131554"), None, "not checkable");
        let got = parse(any, &[b"BLAKE2b-256 (f) = ".as_slice(), B2_256].concat()).expect("b2");
        assert_eq!(got.algo, Algo::Blake2b { bits: 256 });
        // base64 is cksum's, answered as hex
        let got = parse(
            any,
            b"SHA256 (f) = ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=",
        )
        .expect("base64");
        assert_eq!(got.digest, H);
        assert_eq!(
            parse(
                R,
                b"SHA256 (f) = ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
            ),
            None,
            "not for sha256sum"
        );
        // cksum -a md5: untagged lines too
        let a = Rules::Cksum(Some(Algo::Md5));
        assert_eq!(
            parse(a, &[MD5_ABC, b"  f"].concat()).map(|l| l.algo),
            Some(Algo::Md5)
        );
        assert_eq!(
            parse(a, b"kAFQmDzST7DWlj99KOF/cg==  f").map(|l| l.digest),
            Some(MD5_ABC.to_vec())
        );
    }
}
