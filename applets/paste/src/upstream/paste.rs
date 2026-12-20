// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! The pure part of upstream `paste` (08 §1.1): the option names and the delimiter-list
//! parser. The option table (`uu_app`) is the base of `args::command()`; the merge loops
//! (`paste`) and `InputSource` are not copied here — they own `std::fs`/`stdin`/`stdout`
//! and `read_until` per line, which `src/run.rs` replaces with the stage's port and chunk
//! readers. The differences from upstream are marked `// gvnix:` and recorded in
//! `UPSTREAM.md`.

pub(crate) mod options {
    // upstream: vendor/uutils-coreutils/src/uu/paste/src/paste.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    // (`mod options`), verbatim except `FILE` ("file"), which becomes one `operands`
    // positional so `run` can walk them in the reference's order (recorded in UPSTREAM.md).
    pub const DELIMITER: &str = "delimiters";
    pub const SERIAL: &str = "serial";
    pub const OPERANDS: &str = "operands";
    pub const ZERO_TERMINATED: &str = "zero-terminated";
    // gvnix: `help`/`version` ids for the flags `parse` turns into `Display` (04 2; the
    // reference declares them through the GETOPT_* macros, src/paste.c:75-77). Upstream
    // gets them from clap's defaults and has no such constants.
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

/// Parse a delimiter list. Returns the bytes the cycled delimiters are made of — one
/// delimiter per byte, the NUL byte standing for "no delimiter" (the reference's
/// `EMPTY_DELIM`) — and the flag GNU's `collapse_escapes` returns: true when the list
/// ends with an unescaped backslash (paste.c:104-166; `main` then reports
/// "delimiter list ends with an unescaped backslash: %s" and exits 1, paste.c:532-540).
//
// upstream: vendor/uutils-coreutils/src/uu/paste/src/paste.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`parse_delimiters`). The structure and the escape set are upstream's; adapted:
//   gvnix: byte-wise stepping replaces `uucore::i18n::charmap::mb_char_len` (upstream takes
//         a multibyte character as ONE delimiter). The reference collapses bytes: its loop
//         walks `char`s (paste.c:97-104), measured: `paste -d '💣' f1 f2` separates every
//         pair by the single byte 0xF0 — see UPSTREAM.md, "Upstream bugs found".
//   gvnix: no `uucore::os_str_as_bytes` (the caller passes the operand's raw bytes) and no
//         error value: the caller has the argument itself and builds the message, so this
//         returns GNU's flag instead of a `USimpleError`.
pub fn parse_delimiters(list: &[u8]) -> (Vec<u8>, bool) {
    let mut out = Vec::<u8>::with_capacity(list.len());
    let mut i = 0;
    while i < list.len() {
        if list[i] != b'\\' {
            out.push(list[i]);
            i += 1;
            continue;
        }
        i += 1;
        if i >= list.len() {
            return (out, true);
        }
        match list[i] {
            b'0' => out.push(0),
            b'\\' => out.push(b'\\'),
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'b' => out.push(0x08),
            b'f' => out.push(0x0c),
            b'r' => out.push(0x0d),
            b'v' => out.push(0x0b),
            _ => {
                // Unknown escape: strip the backslash, keep the character (paste.c:139-141).
                out.push(list[i]);
            }
        }
        i += 1;
    }
    (out, false)
}

/// The delimiter byte for the boundary after column `i` of a row: the cycle restarts at
/// every output row (the reference sets `delimptr = delims` per row, paste.c:230) and
/// per operand in serial mode (paste.c:414). A NUL byte is `EMPTY_DELIM`: nothing is
/// written, the position still advances (paste.c:247-250).
/// Fresh (08 §1.1 approach 4): upstream keeps a `DelimiterState` machine over per-character
/// delimiter lists; with byte delimiters whose cycle restarts at every row, the state is
/// exactly `delims[i % len]` — the machine would only re-encode that.
pub fn delimiter_at(delims: &[u8], i: usize) -> u8 {
    delims[i % delims.len()]
}

#[cfg(test)]
mod tests {
    use super::{delimiter_at, parse_delimiters};

    #[test]
    fn a_plain_list_is_its_bytes() {
        assert_eq!(parse_delimiters(b",;"), (b",;".to_vec(), false));
    }

    #[test]
    fn the_escape_set_of_the_reference() {
        // paste.c:113-146: 0 b f n r t v \ collapse; anything else loses the backslash.
        assert_eq!(
            parse_delimiters(b"\\0\\b\\f\\n\\r\\t\\v\\\\"),
            (vec![0x00, 0x08, 0x0c, 0x0a, 0x0d, 0x09, 0x0b, 0x5c], false),
        );
        assert_eq!(parse_delimiters(b"\\z"), (b"z".to_vec(), false));
        // A multibyte character after a backslash is stepped byte by byte.
        assert_eq!(
            parse_delimiters(b"\xC3\xA9"),
            ("é".as_bytes().to_vec(), false)
        );
    }

    #[test]
    fn a_trailing_unescaped_backslash_is_flagged() {
        // Measured (`cargo xtask gnu-run paste -- -d <arg> x1`): arguments ending with a
        // lone backslash give one message and exit 1; `\\` (escaped) does not.
        assert_eq!(parse_delimiters(b"a\\"), (b"a".to_vec(), true));
        assert_eq!(parse_delimiters(b"\\\\"), (b"\\".to_vec(), false));
        assert_eq!(parse_delimiters(b"\\\\\\"), (b"\\".to_vec(), true));
        assert_eq!(parse_delimiters(b"_\\"), (b"_".to_vec(), true));
    }

    #[test]
    fn the_cycle_is_the_bytes_restarted_at_every_row() {
        let (d, _) = parse_delimiters(b":|");
        assert_eq!(delimiter_at(d.as_slice(), 0), b':');
        assert_eq!(delimiter_at(d.as_slice(), 1), b'|');
        assert_eq!(delimiter_at(d.as_slice(), 2), b':');
        // An empty delimiter (the NUL byte) still occupies a position (paste.c:247:
        // `if (*delimptr != EMPTY_DELIM)` skips the write, `++delimptr` always runs).
        let (d0, _) = parse_delimiters(b"\\0z");
        assert_eq!(d0, vec![0x00, b'z']);
        assert_eq!(delimiter_at(d0.as_slice(), 0), 0);
        assert_eq!(delimiter_at(d0.as_slice(), 1), b'z');
    }
}
