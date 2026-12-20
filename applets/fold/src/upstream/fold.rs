// upstream: vendor/uutils-coreutils/src/uu/fold/src/fold.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// "This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code." (MIT)

//! The folding itself. What is upstream's is marked `upstream:` and what is not carries a
//! `[fresh]`/`[adapted]` marker here and a row in UPSTREAM.md.
//!
//! Upstream `fold` has two engines: `fold_file_bytewise` (for `-b`) and `fold_file`
//! (default and `-c`), the second counting *display columns* — `unicode_width` for
//! everything, combining marks kept with their base character, a character never split.
//! The pinned GNU coreutils 9.4 counts **one column per byte** in the default mode as
//! well: its `adjust_column` (src/fold.c) has no width function at all —
//!
//! ```c
//!   if (!count_bytes) {
//!     if (c == '\b') { if (column > 0) column--; }
//!     else if (c == '\r') column = 0;
//!     else if (c == '\t') column += TAB_WIDTH - column % TAB_WIDTH;
//!     else /* if (isprint (c)) */ column++;
//!   } else column++;
//! ```
//!
//! Measured in the reference container (`fold -w 2` on three `é` gives its 6 bytes as
//! three 2-byte lines; `fold` on 8192 NULs wraps every 80 bytes; `fold -w 5` on U+2550
//! splits the character mid-sequence). So the byte engine is the one that matches the
//! reference, with `adjust_column` added to it; the column engine is not used (UPSTREAM.md).

use gvnix_applet_api::prelude::*;

// upstream: src/uu/fold/src/fold.rs@dc1efd89 (`mod options`) — `CHARACTERS` left out:
// GNU 9.4 has no `-c` (`fold -c` is `invalid option -- 'c'`), so the option is not declared.
pub mod options {
    pub const BYTES: &str = "bytes";
    pub const SPACES: &str = "spaces";
    pub const WIDTH: &str = "width";
    pub const FILE: &str = "file";
}

// upstream: src/uu/fold/src/fold.rs@dc1efd89 (constants)
const TAB_WIDTH: usize = 8;
const NL: u8 = b'\n';
const CR: u8 = b'\r';
const TAB: u8 = b'\t';

// upstream: src/uu/fold/src/fold.rs@dc1efd89 (`next_tab_stop`)
fn next_tab_stop(col_count: usize) -> usize {
    col_count + TAB_WIDTH - col_count % TAB_WIDTH
}

// [fresh] GNU's `adjust_column` (src/fold.c), quoted in the module header: the only
// difference between the default mode and `-b` is what a tab, a backspace and a carriage
// return do to the column. Upstream has this rule for the `-b` engine only (where those
// bytes count as one column like any other) and a display-width rule otherwise.
fn adjust_column(column: usize, c: u8, count_bytes: bool) -> usize {
    if count_bytes {
        return column + 1;
    }
    match c {
        0x08 => column.saturating_sub(1),
        CR => 0,
        TAB => next_tab_stop(column),
        _ => column + 1,
    }
}

// [fresh] `isblank` as GNU's `fold.c` uses it for `-s`: space and tab only. A NUL, VT or
// FF is not a blank there — measured: `printf 'a\vb\n' | fold -s -w 4` leaves the line
// alone. Upstream tests `is_ascii_whitespace() && != CR`, which would break at `\v`/`\f`.
fn is_blank(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

/// Where folded lines go. `terminated` is false only for the last piece of the last
/// operand, which had no newline in the input: GNU does not add one (spec card §7).
/// Returning `false` stops the run (the reader of our output went away, 04 §9).
pub trait FoldSink {
    fn line(&mut self, bytes: &[u8], terminated: bool) -> bool;
}

/// One operand's fold state. Memory is the current output line — at most `width` bytes
/// plus the byte that overflowed it — never the input line, which is what keeps this
/// applet bounded (`bounded_memory`, spec card header).
pub struct Folder {
    width: usize,
    spaces: bool,
    count_bytes: bool,
    buf: Vec<u8>,
    column: usize,
}

impl Folder {
    pub fn new(width: usize, spaces: bool, count_bytes: bool) -> Folder {
        Folder {
            width,
            spaces,
            count_bytes,
            buf: Vec::new(),
            column: 0,
        }
    }

    /// Folds `chunk`. Called per chunk of one operand; the state between calls is exactly
    /// what `fold.c` keeps between `getc` calls.
    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn FoldSink) -> bool {
        for &c in chunk {
            if c == NL {
                // The input's own newline ends the line: flush it with one newline and no
                // extra one (upstream's bytewise engine has the same rule: a line of
                // exactly `width` bytes is not folded). An empty buffer is an empty line.
                if !sink.line(&self.buf, true) {
                    return false;
                }
                self.buf.clear();
                self.column = 0;
                continue;
            }
            if !self.push(c, sink) {
                return false;
            }
        }
        true
    }

    /// Flushes what is left at end of input, without adding a newline.
    pub fn finish(&mut self, sink: &mut dyn FoldSink) -> bool {
        if self.buf.is_empty() {
            return true;
        }
        let ok = sink.line(&self.buf, false);
        self.buf.clear();
        self.column = 0;
        ok
    }

    /// The body of `fold.c`'s loop body for one byte, including its `rescan:` label.
    fn push(&mut self, c: u8, sink: &mut dyn FoldSink) -> bool {
        loop {
            let next = adjust_column(self.column, c, self.count_bytes);
            if next > self.width {
                if self.spaces {
                    // Break after the last blank in the pending line, keep the rest.
                    if let Some(i) = self.buf.iter().rposition(|&b| is_blank(b)) {
                        if !sink.line(&self.buf[..=i], true) {
                            return false;
                        }
                        self.buf.drain(..=i);
                        self.column = 0;
                        for k in 0..self.buf.len() {
                            let b = self.buf[k];
                            self.column = adjust_column(self.column, b, self.count_bytes);
                        }
                        continue; // rescan
                    }
                }
                if self.buf.is_empty() {
                    // A byte that alone exceeds the width (a tab at width 4) goes on its
                    // own line, as it does in GNU (`if (offset_out == 0)`).
                    self.buf.push(c);
                    self.column = next;
                    return true;
                }
                if !sink.line(&self.buf, true) {
                    return false;
                }
                self.buf.clear();
                self.column = 0;
                continue; // rescan
            }
            self.buf.push(c);
            self.column = next;
            return true;
        }
    }
}

/// One option of the argument list that `fold` acts on while scanning it in glibc's
/// order: a width assignment (`-w`/`--width`, in either attached or separate form, or the
/// obsolete `-N`) or a `--help`/`--version` request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The width text, exactly as `fold.c` would pass it to `xdectoumax`.
    Width(String),
    /// `--help` (`true`) or `--version` (`false`). glibc prints and exits there, so
    /// nothing after it is an event.
    Display(bool),
}

/// The option loop of `main`, replayed over the raw arguments in glibc's order.
///
/// Why this exists rather than reading `ArgMatches`: two parts of the grammar are not
/// clap's. The obsolete `-WIDTH` form — fold's optstring is
/// `"bsw:0::1::2::3::4::5::6::7::8::9::"`, where a digit takes the *rest of its own
/// token* as an optional argument and GNU puts the digit back in front of it
/// (`if (optarg) optarg--;`) — so `-20` is the width `20`, `-b20` is `-b` plus `20`,
/// `-s2` is `-s` plus `2`, and `-2b` is the invalid width `2b`. And an invalid width is
/// **fatal where it is met**: `xdectoumax` prints and calls `exit (EXIT_FAILURE)`, so
/// `fold -w x -w 5` reports `‘x’` and exits 1, while `fold -w 5 -w x` reports `‘x’` too
/// (the earlier valid assignment is simply overwritten first). All of that was measured
/// with `cargo xtask gnu-run fold`; `main`'s `case 'w':` / digit cases /
/// `case GETOPT_VAL_HELP:` are the source.
///
/// Upstream's `handle_obsolete` is the weaker rule "the first argument starting with `-`
/// and a digit", which gets the clustered, repeated and post-`--` cases wrong
/// (UPSTREAM.md, "Upstream bugs found"). It is `[adapted]` here to work on `OsString`
/// (arguments are bytes, 04 §8).
pub fn option_events(args: &[OsString]) -> Vec<Event> {
    // The width text of a `-w`/`--width` whose value is the next argument, or the empty
    // string if there is none (the core reports that as `requires an argument` before
    // `parse` is ever called).
    let next = |k: usize| {
        args.get(k)
            .map(|a| String::from_utf8_lossy(a.as_encoded_bytes()).into_owned())
            .unwrap_or_default()
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let b = args[i].as_encoded_bytes();
        if b == b"--" {
            break; // end of options: everything after is a file name
        }
        if b.len() < 2 || b[0] != b'-' {
            i += 1;
            continue; // an operand: glibc permutes and keeps looking at options
        }
        if b[1] == b'-' {
            // A long option, which glibc matches on any unambiguous prefix. Of fold's
            // five, `--h…` can only be `help`, `--v…` only `version`, `--w…` only `width`.
            if b.starts_with(b"--h") {
                out.push(Event::Display(true));
                break;
            }
            if b.starts_with(b"--v") {
                out.push(Event::Display(false));
                break;
            }
            if b.starts_with(b"--w") {
                match b.iter().position(|&c| c == b'=') {
                    Some(k) => out.push(Event::Width(
                        String::from_utf8_lossy(&b[k + 1..]).into_owned(),
                    )),
                    None => {
                        out.push(Event::Width(next(i + 1)));
                        i += 1; // the value is an argument, not an option
                    }
                }
            }
            i += 1;
            continue;
        }
        // A short-option token, scanned left to right as getopt_long does. `-w` takes the
        // rest of the token, or the next argument when nothing is attached.
        let mut j = 1;
        while j < b.len() {
            let c = b[j];
            if c == b'w' {
                if b.len() > j + 1 {
                    out.push(Event::Width(
                        String::from_utf8_lossy(&b[j + 1..]).into_owned(),
                    ));
                } else {
                    out.push(Event::Width(next(i + 1)));
                    i += 1;
                }
                break;
            }
            if c.is_ascii_digit() {
                // The digit's optional argument is the rest of the token, with the digit
                // put back in front of it (`if (optarg) optarg--;`).
                out.push(Event::Width(String::from_utf8_lossy(&b[j..]).into_owned()));
                break;
            }
            if !matches!(c, b'b' | b's') {
                break; // an unknown option character: the core's usage error comes first
            }
            j += 1;
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Collects what a fold produced, as `(bytes, terminated)` pairs.
    #[derive(Default)]
    struct Collector {
        lines: RefCell<Vec<(Vec<u8>, bool)>>,
        stop_at: Option<usize>,
    }

    impl FoldSink for Collector {
        fn line(&mut self, bytes: &[u8], terminated: bool) -> bool {
            let n = self.lines.borrow().len();
            self.lines.borrow_mut().push((bytes.to_vec(), terminated));
            self.stop_at.is_none_or(|k| n < k)
        }
    }

    fn fold(input: &[u8], width: usize, spaces: bool, count_bytes: bool) -> Vec<(Vec<u8>, bool)> {
        let mut f = Folder::new(width, spaces, count_bytes);
        let mut c = Collector::default();
        // fed in two pieces, to exercise the state that crosses a chunk boundary
        let mid = input.len() / 2;
        f.feed(&input[..mid], &mut c);
        f.feed(&input[mid..], &mut c);
        f.finish(&mut c);
        c.lines.into_inner()
    }

    fn text(out: &[(Vec<u8>, bool)]) -> Vec<u8> {
        let mut v = Vec::new();
        for (b, t) in out {
            v.extend_from_slice(b);
            if *t {
                v.push(b'\n');
            }
        }
        v
    }

    fn fold_to_bytes(input: &str, width: usize, spaces: bool, count_bytes: bool) -> String {
        String::from_utf8(text(&fold(input.as_bytes(), width, spaces, count_bytes))).unwrap()
    }

    // Every expectation below was checked against the pinned GNU with
    // `cargo xtask gnu-run fold -- …` (or the container directly, same environment).
    #[test]
    fn hard_wraps_at_the_width_and_keeps_the_absence_of_a_final_newline() {
        assert_eq!(
            fold_to_bytes("abcdefghij\n", 4, false, false),
            "abcd\nefgh\nij\n"
        );
        assert_eq!(fold_to_bytes("abcdefghi", 4, false, false), "abcd\nefgh\ni");
        // A line of exactly the width is not folded.
        assert_eq!(
            fold_to_bytes("abcdefghij\n", 10, false, false),
            "abcdefghij\n"
        );
        // Empty lines are lines.
        assert_eq!(fold_to_bytes("\n\n", 4, false, false), "\n\n");
        assert_eq!(fold_to_bytes("", 4, false, false), "");
    }

    #[test]
    fn tab_backspace_and_carriage_return_move_the_column() {
        // `printf 'a\tb\n' | fold -w 4` -> "a\n\t\nb\n"
        assert_eq!(fold_to_bytes("a\tb\n", 4, false, false), "a\n\t\nb\n");
        // `-w 8`: the tab fits (it lands *on* the stop), the next byte does not.
        assert_eq!(fold_to_bytes("a\tb\n", 8, false, false), "a\t\nb\n");
        // `-w 9`: everything fits.
        assert_eq!(fold_to_bytes("a\tb\n", 9, false, false), "a\tb\n");
        // A tab wider than the width goes on its own line (`offset_out == 0`).
        assert_eq!(
            fold_to_bytes("a\t\t\tb\n", 2, false, false),
            "a\n\t\n\t\n\t\nb\n"
        );
        // backspace decrements, and not below zero; CR resets.
        assert_eq!(
            fold_to_bytes("abc\u{8}def\n", 4, false, false),
            "abc\u{8}de\nf\n"
        );
        assert_eq!(
            fold_to_bytes("a\u{8}\u{8}\u{8}b\n", 4, false, false),
            "a\u{8}\u{8}\u{8}b\n"
        );
        assert_eq!(fold_to_bytes("abc\rdef\n", 4, false, false), "abc\rdef\n");
        assert_eq!(
            fold_to_bytes("12345\r123456789abcdef", 6, false, false),
            "12345\r123456\n789abc\ndef"
        );
    }

    #[test]
    fn bytes_mode_counts_every_byte_and_leaves_the_control_bytes_alone() {
        assert_eq!(fold_to_bytes("a\tb\n", 2, false, true), "a\t\nb\n");
        assert_eq!(fold_to_bytes("ab\u{8}c\n", 3, false, true), "ab\u{8}\nc\n");
        assert_eq!(fold_to_bytes("a\rb\n", 3, false, true), "a\rb\n");
        assert_eq!(
            fold_to_bytes("a\t\t\tb\n", 2, false, true),
            "a\t\n\t\t\nb\n"
        );
        // Multibyte is just bytes here, exactly as in the columns mode of 9.4.
        // "héllo" is 6 bytes: 5 of them (h, 0xC3, 0xA9, l, l) then "o".
        assert_eq!(fold_to_bytes("héllo\n", 5, false, true), "héll\no\n");
    }

    #[test]
    fn the_default_mode_counts_bytes_as_columns_too() {
        // The difference from `-b` is only the control bytes: every other byte is one
        // column, including the bytes of a multibyte character. `fold -w 2` on "ééé" in
        // the reference gives its six bytes as three 2-byte lines.
        assert_eq!(
            text(&fold("ééé".as_bytes(), 2, false, false)),
            "é\né\né".as_bytes()
        );
        // `printf '▐▐▐\n' | fold -w 5`: U+2550 is three bytes, so five bytes go on the
        // first line and the rest of the sequences on the second — a character is split,
        // which is what separates this mode from upstream's.
        let input: &[u8] = &[0xe2, 0x96, 0x90, 0xe2, 0x96, 0x90, 0xe2, 0x96, 0x90, 0x0a];
        let want: &[u8] = &[
            // five bytes, splitting the second character in the middle
            0xe2, 0x96, 0x90, 0xe2, 0x96, 0x0a,
            // the rest of the line, ended by the input's own newline
            0x90, 0xe2, 0x96, 0x90, 0x0a,
        ];
        assert_eq!(text(&fold(input, 5, false, false)), want);
        // 8192 NULs wrap every 80 bytes (NUL counts one column; upstream's engine sees a
        // zero width and never wraps).
        let out = fold(&[0u8; 200], 80, false, false);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].0.len(), 80);
        assert_eq!(out[2].0.len(), 40);
    }

    #[test]
    fn spaces_break_after_the_last_blank_within_the_width() {
        // `printf 'the quick brown fox\n' | fold -s -w 10`
        assert_eq!(
            fold_to_bytes("the quick brown fox\n", 10, true, false),
            "the quick \nbrown fox\n"
        );
        assert_eq!(
            fold_to_bytes("aaaa bbbbbbbbbbbbbbb\n", 10, true, false),
            "aaaa \nbbbbbbbbbb\nbbbbb\n"
        );
        // No blank in the pending line: hard wrap.
        assert_eq!(fold_to_bytes("one two", 4, true, false), "one \ntwo");
        assert_eq!(fold_to_bytes(" aaa", 3, true, false), " \naaa");
        assert_eq!(fold_to_bytes("    ", 2, true, false), "  \n  ");
        // A tab is a blank (isblank), a NUL/VT/FF is not.
        assert_eq!(fold_to_bytes("a\tbbb\n", 8, true, false), "a\t\nbbb\n");
        assert_eq!(fold_to_bytes("a\u{8} b\n", 4, true, false), "a\u{8} b\n");
        assert_eq!(fold_to_bytes("a\u{b}b\n", 4, true, false), "a\u{b}b\n");
        // Repeated blanks: each one is a break point, so a run of spaces folds at its end.
        // 6 spaces with width 5: the blank at the end of the first line is the break, and
        // the space that follows it becomes the second line's blank (` x`).
        assert_eq!(fold_to_bytes("      x", 5, true, false), "     \n x");
        assert_eq!(
            fold_to_bytes("          x", 5, true, false),
            "     \n     \nx"
        );
    }

    #[test]
    fn a_sink_that_stops_ends_the_run() {
        // "The reader stopped" (04 §9): `feed` reports it so the operand loop stops too.
        let mut f = Folder::new(2, false, false);
        let mut c = Collector {
            lines: RefCell::new(Vec::new()),
            stop_at: Some(2),
        };
        assert!(!f.feed(b"abcdefg", &mut c));
        let got = c.lines.into_inner();
        assert_eq!(got.len(), 3, "the third line is where the sink said stop");
        assert_eq!(got[0].0, b"ab");
        assert_eq!(got[1].0, b"cd");
    }

    #[test]
    fn tab_stop_arithmetic() {
        assert_eq!(next_tab_stop(0), 8);
        assert_eq!(next_tab_stop(1), 8);
        assert_eq!(next_tab_stop(8), 16);
        assert_eq!(next_tab_stop(15), 16);
    }

    fn ev(a: &[&str]) -> Vec<Event> {
        option_events(&a.iter().map(OsString::from).collect::<Vec<_>>())
    }

    /// Every case below was checked against the pinned reference with
    /// `cargo xtask gnu-run fold -- …` (`-b20`, `-2b`, `-w -0`, `-- -20`, `-w x -w 5`).
    #[test]
    fn obsolete_width_follows_glibcs_optional_digit_arguments() {
        use Event::Width as W;
        assert_eq!(ev(&["-20"]), [W("20".into())]);
        assert_eq!(ev(&["-5", "-s", "f.txt"]), [W("5".into())]);
        assert_eq!(ev(&["-b20"]), [W("20".into())]); // -b, then the width 20
        assert_eq!(ev(&["-b2x"]), [W("2x".into())]); // -b, then the width text "2x"
        assert_eq!(ev(&["-2b"]), [W("2b".into())]);
        assert_eq!(ev(&["-s2"]), [W("2".into())]);
        assert_eq!(ev(&["-0"]), [W("0".into())]);
        assert_eq!(ev(&["-w", "20"]), [W("20".into())]);
        assert_eq!(ev(&["-w20"]), [W("20".into())]); // -w's value, not the obsolete form
        assert_eq!(ev(&["--width=20"]), [W("20".into())]);
        assert_eq!(ev(&["--", "-20"]), []); // after `--` it is an operand
        assert_eq!(ev(&["-"]), []);
        assert_eq!(ev(&["-x2"]), []); // 'x' is an option error, not a flag
        assert_eq!(ev(&["file", "-3"]), [W("3".into())]); // glibc permutes options past operands
        // A token taken as the value of `-w` is an argument, not an option: the reference
        // reports the width text `-0` for `fold -w -0`.
        assert_eq!(ev(&["-w", "-0"]), [W("-0".into())]);
        assert_eq!(ev(&["--width", "-20"]), [W("-20".into())]);
        assert_eq!(ev(&["--wid", "-20"]), [W("-20".into())]);
        // Assignments in order: `parse` validates each one — the reference stops at the
        // first invalid one (`-w x -w 5` reports ‘x’) — and otherwise keeps the last
        // (`-2 -3` folds at 3, `-w 4 -30` at 30, `-30 -w 4` at 4).
        assert_eq!(ev(&["-w", "4", "-30"]), [W("4".into()), W("30".into())]);
        assert_eq!(ev(&["-30", "-w", "4"]), [W("30".into()), W("4".into())]);
        assert_eq!(ev(&["-2", "-3"]), [W("2".into()), W("3".into())]);
        assert_eq!(ev(&["-w", "x", "-w", "5"]), [W("x".into()), W("5".into())]);
    }

    #[test]
    fn help_and_version_end_the_option_loop() {
        use Event::{Display as D, Width as W};
        assert_eq!(ev(&["--help"]), [D(true)]);
        assert_eq!(ev(&["--hel"]), [D(true)]); // glibc matches a unique prefix
        assert_eq!(ev(&["--version"]), [D(false)]);
        assert_eq!(ev(&["--ver"]), [D(false)]);
        assert_eq!(ev(&["-w", "5", "--help"]), [W("5".into()), D(true)]);
        assert_eq!(ev(&["--help", "-w", "5"]), [D(true)]); // the rest is never read
        assert_eq!(ev(&["-2b", "--version"]), [W("2b".into()), D(false)]);
        // `-w` takes the next argument whatever it is: `fold -w --help` reports ‘--help’.
        assert_eq!(ev(&["-w", "--help"]), [W("--help".into())]);
        assert_eq!(ev(&["-w", "--help", "x"]), [W("--help".into())]);
        assert_eq!(ev(&["--", "--help"]), []);
        assert_eq!(ev(&["--bogus", "--help"]), [D(true)]); // the core's usage error comes first
    }

    #[test]
    fn events_are_only_width_and_display() {
        // `-b`, `-s`, their long forms and unknown letters are clap's and the core's
        // business; the walk must not invent events for them.
        assert_eq!(ev(&["-b", "-s", "--bytes", "--spaces"]), []);
        assert_eq!(ev(&["-z"]), []);
        assert_eq!(ev(&["-h", "-V"]), []); // not fold's options: the core refuses them
    }
}
