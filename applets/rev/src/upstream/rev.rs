// upstream: vendor/uutils-util-linux/src/uu/rev/src/rev.rs@bd51b51d7588b50ab80b5703497bf3a7f31bde8d
// "This file is part of the uutils util-linux package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code." (MIT)

//! `uu_app()` and the option names are upstream's (08 §1.1); the adaptations are marked
//! `[adapted]` below and listed in UPSTREAM.md. Upstream's `uumain`/`rev_stream` are *not*
//! copied: they read `std::io::stdin`/`std::fs::File` and write process stdout, which the
//! stage replaces — the loop shape is kept in `run.rs`. The reversal itself is fresh:
//! upstream reverses bytes, util-linux reverses characters.

use gvnix_applet_api::prelude::*;

// upstream: src/uu/rev/src/rev.rs@bd51b51 (`mod options`)
pub mod options {
    pub const FILE: &str = "file";
    pub const ZERO: &str = "zero";
}

// upstream: src/uu/rev/rev.md (upstream reads it with the uucore `help_about!`/`help_usage!`
// macros; the text is the same, as a constant)
pub const ABOUT: &str = "Reverse lines characterwise.";
pub const USAGE: &str = "rev [options] [file ...]";

// upstream: src/uu/rev/src/rev.rs@bd51b51 (`uu_app`)
pub fn command() -> clap::Command {
    clap::Command::new("rev") // [adapted: `uucore::util_name()` -> the applet name]
        .about(ABOUT) // [adapted: `help_about!("rev.md")`]
        .override_usage(USAGE) // [adapted: `format_usage(USAGE)` -> the same string]
        .infer_long_args(true)
        // [adapted: getopt accepts a repeated flag (`rev -0 -0`, `rev -00`); clap 4 refuses
        // a second `--zero`. Same allowance the `cat` applet makes.]
        .args_override_self(true)
        .arg(
            Arg::new(options::FILE)
                .value_name("FILE")
                .help("Paths of files to reverse")
                .index(1)
                // [adapted: `ArgAction::Set` keeps only the last run of this positional, so
                // with `.args_override_self(true)` (needed for a repeated `-0`) an option
                // between operands drops the ones before it: `rev a -0 b` would see only
                // `b`. `Append` keeps them in order, which is what getopt_long does.]
                .action(ArgAction::Append)
                .num_args(1..)
                // [adapted: operands are paths, and a path is bytes (04 `os_byte_paths`),
                // so they must not be required to be UTF-8]
                .value_parser(value_parser!(OsString)),
        )
        .arg(
            Arg::new(options::ZERO)
                .short('0')
                .long("zero")
                .help("Zero termination. Use the byte '\\0' as line separator.")
                .action(ArgAction::SetTrue),
        )
    // `-h`/`-V`/`--help`/`--version` are not declared: the core handles them itself
    // (as the `cat` applet leaves them), and util-linux 2.39.3 has the same four, so
    // that default is what GNU does here — `rev -h` prints help, `rev -V` the version.
}

/// Reverses `buf` in place, character-wise.
///
/// [fresh] Upstream does `buf.reverse()` — bytes, not characters — which mangles every
/// multibyte character; util-linux reads with `fgetwc` and reverses `wchar_t`, so `é` and
/// `日` move as units (spec card §7.1; see `multibyte_characters_move_as_units` below).
///
/// Two passes over the line itself, no allocation: reverse the bytes, then repair each
/// character. In the byte-reversed line a character appears as its continuation bytes
/// followed by its lead byte, so taking the continuation bytes the lead needs — the ones
/// nearest to it — and reversing that group restores the character. Only a group that forms
/// exactly one valid UTF--8 sequence (a lead of `C2..DF` with one continuation byte,
/// `E0..EF` with two, `F0..F4` with three) is repaired; every other byte, including a
/// continuation byte left over at the far end of a run or a lead that cannot start a
/// sequence, stays a unit of its own. Over-long and surrogate encodings are not checked —
/// they are invalid input, and util-linux hangs on it (NOTES.md, "GNU hangs"), so the rule
/// is chosen to be exact on valid input and simple on invalid.
pub fn reverse_chars(buf: &mut [u8]) {
    buf.reverse();
    let mut i = 0;
    while i < buf.len() {
        if !is_cont(buf[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < buf.len() && is_cont(buf[i]) {
            i += 1;
        }
        if i < buf.len() {
            let need = sequence_len(buf[i]);
            if need > 1 && i - start >= need - 1 {
                buf[i - (need - 1)..=i].reverse();
            }
            i += 1;
        }
    }
}

fn is_cont(b: u8) -> bool {
    b & 0xC0 == 0x80
}

/// How many bytes the sequence led by `lead` has; 1 when `lead` starts no sequence (a
/// continuation byte, `C0`/`C1`, or `F5..FF`).
fn sequence_len(lead: u8) -> usize {
    match lead {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rev(s: &str) -> String {
        let mut v = s.as_bytes().to_vec();
        reverse_chars(&mut v);
        String::from_utf8(v).expect("valid UTF-8 in, valid UTF-8 out")
    }

    fn rev_bytes(b: &[u8]) -> Vec<u8> {
        let mut v = b.to_vec();
        reverse_chars(&mut v);
        v
    }

    #[test]
    fn ascii_is_reversed() {
        assert_eq!(rev("foo bar"), "rab oof");
        assert_eq!(rev(""), "");
        assert_eq!(rev("a"), "a");
        assert_eq!(rev("ab"), "ba");
    }

    #[test]
    fn multibyte_characters_move_as_units() {
        // `printf 'héllo wörld\n' | rev` in the reference container:
        assert_eq!(rev("héllo wörld"), "dlröw olléh");
        // `printf '日本語です ok\n' | rev` -> "ko すで語本日"
        assert_eq!(rev("日本語です ok"), "ko すで語本日");
        // 4-byte sequences are units too: an emoji and a BMP character swap whole.
        assert_eq!(rev("\u{1F600}\u{2713} x"), "x \u{2713}\u{1F600}");
        // What upstream's `buf.reverse()` gives instead — the continuation bytes arrive
        // first, so the output is not even valid UTF-8:
        let mut bytes = "日本".as_bytes().to_vec();
        bytes.reverse();
        assert!(String::from_utf8(bytes).is_err(), "bytes, not characters");
    }

    #[test]
    fn agrees_with_char_reversal_on_valid_utf8() {
        // Cross-checks the two-pass algorithm against `chars()` on input the reference
        // accepts: several scripts, combining marks, an emoji, NULs, a tab.
        let samples = [
            "",
            "a",
            "abc",
            "\0a\0b",
            "héllo wörld",
            "日本語です",
            "\u{1F600}\u{2713}\u{e9}\t \n\r",
            "\u{301}x", // combining acute, then x: reversed by code point
            "été été",
            "\u{10FFFF}",
            "a\u{300}\u{301}b",
        ];
        for s in samples {
            let want: String = s.chars().rev().collect();
            assert_eq!(rev(s), want, "input {s:?}");
        }
    }

    #[test]
    fn invalid_bytes_are_units_of_their_own() {
        // Worked out from the rule, not from the code: a complete valid sequence is one
        // unit; any other byte is a unit of its own. util-linux hangs on every input here.
        // A stray continuation byte between two ASCII characters.
        assert_eq!(rev_bytes(b"ab\x80cd"), b"dc\x80ba");
        // `é` is one unit, a stray 0x80 another: units [C3 A9][80][78] reversed.
        assert_eq!(rev_bytes(b"\xc3\xa9\x80x"), b"x\x80\xc3\xa9");
        // A stray byte before a valid sequence: units [80][C3 A9] reversed.
        assert_eq!(rev_bytes(b"\x80\xc3\xa9"), b"\xc3\xa9\x80");
        // A lead with more continuation bytes than it needs: the two nearest the lead form
        // the sequence C3 80, the far one is its own unit -> [80][C3 80] reversed.
        assert_eq!(rev_bytes(b"\xc3\x80\x80"), b"\x80\xc3\x80");
        // A byte that starts no sequence (0xFF) keeps the stray byte beside it separate.
        assert_eq!(rev_bytes(b"\xff\x80"), b"\x80\xff");
        // Other cases the earlier form already covered:
        assert_eq!(rev_bytes(b"\xc3("), b"(\xc3"); // lead with no continuation byte
        assert_eq!(rev_bytes(b"\xc3"), b"\xc3");
        assert_eq!(rev_bytes(b"\x80\x80"), b"\x80\x80"); // no lead at all
        assert_eq!(rev_bytes("é".as_bytes()), "é".as_bytes());
        assert_eq!(rev_bytes(b"a\0b"), b"b\0a");
        // A truncated sequence: `日` needs two continuation bytes and has one, so nothing
        // is a sequence here — three units of one byte each, reversed.
        assert_eq!(rev_bytes(b"\xe3\x81"), b"\x81\xe3");
        // A complete one is left whole.
        assert_eq!(rev_bytes("日".as_bytes()), "日".as_bytes());
    }
}
