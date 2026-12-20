// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// Copied from vendor/uutils-coreutils/src/uu/nl (uutils/coreutils 0.12.0). Every item says
// which upstream item it comes from; `// gvnix:` marks a change, and ../UPSTREAM.md records
// the approach and the reasons.

use gvnix_applet_api::prelude::memchr;

/// upstream: src/uu/nl/src/nl.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`options`).
/// `HELP`/`VERSION` are gvnix's option ids for the two long-only options (04 §2); upstream
/// lets clap add `-h`/`-V`, which GNU `nl` does not have.
pub mod options {
    pub const BODY_NUMBERING: &str = "body-numbering";
    pub const SECTION_DELIMITER: &str = "section-delimiter";
    pub const FOOTER_NUMBERING: &str = "footer-numbering";
    pub const HEADER_NUMBERING: &str = "header-numbering";
    pub const LINE_INCREMENT: &str = "line-increment";
    pub const JOIN_BLANK_LINES: &str = "join-blank-lines";
    pub const NUMBER_FORMAT: &str = "number-format";
    pub const NO_RENUMBER: &str = "no-renumber";
    pub const NUMBER_SEPARATOR: &str = "number-separator";
    pub const STARTING_LINE_NUMBER: &str = "starting-line-number";
    pub const NUMBER_WIDTH: &str = "number-width";
    pub const FILE: &str = "file";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

// upstream: src/uu/nl/src/nl.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`Settings`).
// gvnix: the fields are public (`args.rs` fills the struct, `run.rs` reads it) and the two
// strings are byte vectors: an option value is never used as a path here, only compared
// against line bytes and written out, and taking it from the raw arguments gives GNU's
// bytes without an `OsString` conversion (04 §7 forbids `std::os`).
/// The option values `nl` runs with.
#[derive(Clone, Debug)]
pub struct Settings {
    /// The variables corresponding to the options -h, -b, and -f.
    pub header_numbering: NumberingStyle,
    pub body_numbering: NumberingStyle,
    pub footer_numbering: NumberingStyle,
    /// The variable corresponding to -d.
    pub section_delimiter: Vec<u8>,
    /// The variables corresponding to the options -v, -i, -l, -w.
    pub starting_line_number: i64,
    pub line_increment: i64,
    pub join_blank_lines: u64,
    pub number_width: usize,
    /// The format of the number and the (default value for) renumbering each page.
    pub number_format: NumberFormat,
    pub renumber: bool,
    /// The string appended to each line number output.
    pub number_separator: Vec<u8>,
}

impl Default for Settings {
    // upstream: `impl Default for Settings` (verbatim, with the two strings as bytes).
    fn default() -> Self {
        Self {
            header_numbering: NumberingStyle::None,
            body_numbering: NumberingStyle::NonEmpty,
            footer_numbering: NumberingStyle::None,
            section_delimiter: b"\\:".to_vec(),
            starting_line_number: 1,
            line_increment: 1,
            join_blank_lines: 1,
            number_width: 6,
            number_format: NumberFormat::Right,
            renumber: true,
            number_separator: b"\t".to_vec(),
        }
    }
}

// upstream: src/uu/nl/src/nl.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`Stats`).
#[derive(Debug)]
pub struct Stats {
    pub line_number: Option<i64>,
    pub consecutive_empty_lines: u64,
}

impl Stats {
    // upstream: `Stats::new` (verbatim).
    pub fn new(starting_line_number: i64) -> Self {
        Self {
            line_number: Some(starting_line_number),
            consecutive_empty_lines: 0,
        }
    }
}

// NumberingStyle stores which lines are to be numbered.
// The possible options are:
// 1. Number all lines
// 2. Number only nonempty lines
// 3. Don't number any line at all
// 4. Number all lines that match a basic regular expression.
// upstream: `enum NumberingStyle` (verbatim; the regex comes from `crate::bre`, see below).
#[derive(Clone, Debug)]
pub enum NumberingStyle {
    All,
    NonEmpty,
    None,
    Regex(Box<crate::bre::Bre>),
}

/// What `NumberingStyle::parse` refuses. gvnix: upstream's `TryFrom<&str>` returned the
/// message text; here the caller builds it, because GNU's names the option
/// (`invalid body numbering style: …` vs `invalid header numbering style: …`) and because
/// a bad regex is reported with glibc's own words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StyleError {
    InvalidStyle,
    /// With glibc's `regerror` text (`Trailing backslash`, `Unmatched ( or \(`, …).
    InvalidRegex(String),
}

impl NumberingStyle {
    /// upstream: `impl TryFrom<&str> for NumberingStyle`, adapted:
    /// * GNU looks at the **first character only** — measured
    ///   `cargo xtask gnu-run nl -- -b azzz` numbers every line, while upstream's
    ///   `match s { "a" => … }` rejects `azzz` (../UPSTREAM.md, "Upstream bugs found");
    /// * the bytes of the argument are matched, not a `&str` (a non-UTF-8 style is still
    ///   a style: `nl -b p$'\377'` is valid to GNU);
    /// * `pBRE` compiles a POSIX basic regular expression through `crate::bre`, not Rust
    ///   regex syntax (spec card §7.3).
    pub fn parse(style: &[u8]) -> Result<Self, StyleError> {
        match style.first() {
            Some(b'a') => Ok(Self::All),
            Some(b't') => Ok(Self::NonEmpty),
            Some(b'n') => Ok(Self::None),
            Some(b'p') => match crate::bre::compile(&style[1..]) {
                Ok(re) => Ok(Self::Regex(Box::new(re))),
                Err(message) => Err(StyleError::InvalidRegex(message)),
            },
            _ => Err(StyleError::InvalidStyle),
        }
    }
}

// NumberFormat specifies how line numbers are output within their allocated
// space. They are justified to the left or right, in the latter case with
// the option of having all unused space to its left turned into leading zeroes.
// upstream: `enum NumberFormat` (verbatim).
#[derive(Clone, Copy, Default, Debug)]
pub enum NumberFormat {
    Left,
    #[default]
    Right,
    RightZero,
}

impl NumberFormat {
    /// upstream: `impl<T: AsRef<str>> From<T> for NumberFormat`, adapted: it returns
    /// `None` for an unknown name instead of `unreachable!()` (`unreachable!` is forbidden
    /// outside tests, 04 §7) so `args.rs` can print GNU's
    /// `invalid line numbering format: ‘zz’`.
    pub fn from_name(name: &[u8]) -> Option<Self> {
        match name {
            b"ln" => Some(Self::Left),
            b"rn" => Some(Self::Right),
            b"rz" => Some(Self::RightZero),
            _ => None,
        }
    }
}

impl NumberFormat {
    /// upstream: `NumberFormat::format_to`, adapted:
    /// * the writer is an `NlSink` (see `run.rs`) instead of a `BufWriter` on stdout, so
    ///   the row path and the text fast path share it; nothing can fail, so the
    ///   `io::Result` is dropped;
    /// * the fill is written in bounded chunks: `nl -w 2147483647` must not allocate the
    ///   2 GiB it prints (08 §2, G9's `edge-huge` cases). upstream does the same for the
    ///   blank-line padding only, with a 4096-byte buffer;
    /// * `itoa` is not an allowed dependency (04 §1); the digits come from `u64`;
    /// * gvnix fix: upstream's `number.abs()` overflowed for `i64::MIN` (a panic in a debug
    ///   build). The magnitude is taken as an unsigned value instead, which is what GNU
    ///   prints (`-v -9223372036854775808 -nrz` → `-9223372036854775808`, measured with
    ///   `cargo xtask gnu-run nl`; ../UPSTREAM.md, "Upstream bugs found").
    pub fn format_to<S: NlSink>(&self, w: &mut S, number: i64, min_width: usize) -> bool {
        let digits = (number as i128).unsigned_abs().to_string();

        match self {
            Self::Left => {
                let num = signed(&digits, number);
                w.take(num.as_bytes()) && write_fill(w, b' ', min_width.saturating_sub(num.len()))
            }
            Self::Right => {
                let num = signed(&digits, number);
                write_fill(w, b' ', min_width.saturating_sub(num.len())) && w.take(num.as_bytes())
            }
            Self::RightZero if number < 0 => {
                w.take(b"-")
                    && write_fill(w, b'0', min_width.saturating_sub(1 + digits.len()))
                    && w.take(digits.as_bytes())
            }
            Self::RightZero => {
                write_fill(w, b'0', min_width.saturating_sub(digits.len()))
                    && w.take(digits.as_bytes())
            }
        }
    }
}

/// The decimal text of `number`: `digits` is its unsigned magnitude.
fn signed(digits: &str, number: i64) -> String {
    if number < 0 {
        format!("-{digits}")
    } else {
        digits.to_string()
    }
}

/// upstream: `enum SectionDelimiter` and `SectionDelimiter::parse` (verbatim).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SectionDelimiter {
    Header,
    Body,
    Footer,
}

impl SectionDelimiter {
    /// A valid section delimiter contains the pattern one to three times,
    /// and nothing else.
    pub fn parse(bytes: &[u8], pattern: &[u8]) -> Option<Self> {
        if bytes.is_empty() || pattern.is_empty() || !bytes.len().is_multiple_of(pattern.len()) {
            return None;
        }

        let count = bytes.len() / pattern.len();
        if !(1..=3).contains(&count) {
            return None;
        }

        if bytes
            .chunks_exact(pattern.len())
            .all(|chunk| chunk == pattern)
        {
            match count {
                1 => Some(Self::Footer),
                2 => Some(Self::Body),
                3 => Some(Self::Header),
                _ => None, // gvnix: `unreachable!()` is forbidden outside tests (04 §7)
            }
        } else {
            None
        }
    }
}

/// Which numbering style applies to the current line. gvnix: upstream kept a `&NumberingStyle`
/// local to its per-file `nl()`; naming the choice keeps the running state in one place that
/// lives across operands, which is what GNU does (../UPSTREAM.md, "Upstream bugs found").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StyleChoice {
    Header,
    Body,
    Footer,
}

/// Where the bytes of one output line go. `run.rs` implements it twice: once collecting a
/// line into a buffer for the row path (`Output::line`), and once writing straight to the
/// port for the 04 §9.1 text fast path, so padding is never materialised there.
pub trait NlSink {
    /// Take these bytes; `false` means the reader stopped.
    fn take(&mut self, bytes: &[u8]) -> bool;

    /// Finish the current output line. `nl` terminates every line, including a final
    /// input line that had no newline (upstream's `write_line` does the same).
    fn finish_line(&mut self) -> bool;

    /// Hand over anything still buffered. `false` means the reader stopped.
    fn finish(&mut self) -> bool {
        true
    }
}

/// What `NlState::render_line` refuses. gvnix: upstream returned a `uucore` error whose text
/// came from `translate!`; `run.rs` prints GNU's own message.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NlError {
    LineNumberOverflow,
    /// A `-bp` line the BRE matcher could not answer within its bounds. `run.rs` prints
    /// `nl.c`'s message for a failed `re_search` (../NOTES.md, "Styles and POSIX BRE").
    RegexSearch,
}

/// The state a run of `nl` carries from line to line, and across operands.
#[derive(Debug)]
pub struct NlState {
    pub stats: Stats,
    pub style: StyleChoice,
    /// The part of a line that ended at a chunk boundary; `feed` completes it from the
    /// next chunk. gvnix reads chunks rather than one line at a time, as `cat` does.
    pending: Vec<u8>,
}

impl NlState {
    pub fn new(starting_line_number: i64) -> Self {
        Self {
            stats: Stats::new(starting_line_number),
            style: StyleChoice::Body,
            pending: Vec::new(),
        }
    }

    /// upstream: the read loop of `fn nl<T: std::io::Read>(input, stats, settings)`,
    /// adapted to `Input::chunks()` — 08 §1.1 approach 2, only the I/O changes; the
    /// per-line body is `render_line`, unchanged. A line that ends inside a chunk goes to
    /// `render_line` without being copied; one that runs past the end of a chunk is
    /// collected in `pending` first, and `end_input` completes the last of them.
    /// `Ok(false)` means the reader stopped.
    pub fn feed<S: NlSink>(
        &mut self,
        s: &Settings,
        chunk: &[u8],
        out: &mut S,
    ) -> Result<bool, NlError> {
        // One scan per chunk (`memchr_iter`), not one per line: with short lines the
        // search itself is the cost (measured with G10's corpus).
        let mut start = 0;
        for pos in memchr::memchr_iter(b'\n', chunk) {
            let line = &chunk[start..pos];
            start = pos + 1;
            if !self.emit(s, line, out)? {
                return Ok(false);
            }
        }
        if start < chunk.len() {
            self.pending.extend_from_slice(&chunk[start..]);
        }
        Ok(true)
    }

    /// One complete line: what was left over from the previous chunk, if anything, comes
    /// in front of it.
    fn emit<S: NlSink>(&mut self, s: &Settings, line: &[u8], out: &mut S) -> Result<bool, NlError> {
        if self.pending.is_empty() {
            return self.render_line(s, line, out);
        }
        self.pending.extend_from_slice(line);
        let mut done = std::mem::take(&mut self.pending);
        let r = self.render_line(s, &done, out);
        done.clear();
        self.pending = done;
        r
    }

    /// The end of one input: its last line had no newline and `nl` gives it one (upstream
    /// reads that case as a non-empty `read_until` followed by `Ok(0)`). `Ok(false)` means
    /// the reader stopped.
    pub fn end_input<S: NlSink>(&mut self, s: &Settings, out: &mut S) -> Result<bool, NlError> {
        if self.pending.is_empty() {
            return Ok(true);
        }
        let mut done = std::mem::take(&mut self.pending);
        let r = self.render_line(s, &done, out);
        done.clear();
        self.pending = done;
        r
    }

    /// The style selected for the current line.
    pub fn numbering_style<'a>(&self, s: &'a Settings) -> &'a NumberingStyle {
        match self.style {
            StyleChoice::Header => &s.header_numbering,
            StyleChoice::Body => &s.body_numbering,
            StyleChoice::Footer => &s.footer_numbering,
        }
    }

    /// upstream: the body of `fn nl<T: Read>(reader, stats, settings)` — one iteration of
    /// its loop — adapted: the reader and the `BufWriter` are `run.rs` (the line comes from
    /// `Input::lines`, and `out` receives the complete output line without its terminator,
    /// which `run.rs` writes through `Output::line`). `out` is empty for a section
    /// delimiter line, which is what upstream's `writeln!(writer)` prints.
    /// `out` receives the bytes of the output line; the return value is whether the
    /// reader is still open (`false` = `Flow::Stop`, 04 §4).
    pub fn render_line<S: NlSink>(
        &mut self,
        s: &Settings,
        line: &[u8],
        out: &mut S,
    ) -> Result<bool, NlError> {
        if line.is_empty() {
            self.stats.consecutive_empty_lines += 1;
        } else {
            self.stats.consecutive_empty_lines = 0;
        }

        let new_style = match SectionDelimiter::parse(line, &s.section_delimiter) {
            Some(SectionDelimiter::Header) => Some(StyleChoice::Header),
            Some(SectionDelimiter::Body) => Some(StyleChoice::Body),
            Some(SectionDelimiter::Footer) => Some(StyleChoice::Footer),
            None => None,
        };

        if let Some(new_style) = new_style {
            self.style = new_style;
            if s.renumber {
                self.stats.line_number = Some(s.starting_line_number);
            }
            // an empty line: upstream's `writeln!(writer)` (spec card §7.2)
            return Ok(out.finish_line());
        }

        let is_line_numbered = match self.numbering_style(s) {
            // consider $join_blank_lines consecutive empty lines to be one logical line
            // for numbering, and only number the last one
            NumberingStyle::All
                if line.is_empty()
                    && s.join_blank_lines > 0
                    && !self
                        .stats
                        .consecutive_empty_lines
                        .is_multiple_of(s.join_blank_lines) =>
            {
                false
            }
            NumberingStyle::All => true,
            NumberingStyle::NonEmpty => !line.is_empty(),
            NumberingStyle::None => false,
            // gvnix: `bre::Bre` answers "I could not finish this line in its budget" with
            // `Err`; that is not "no match", and `run.rs` reports it as `nl.c` does.
            NumberingStyle::Regex(re) => match re.is_match(line) {
                Ok(hit) => hit,
                Err(_) => return Err(NlError::RegexSearch),
            },
        };

        if is_line_numbered {
            let line_number = self.stats.line_number.ok_or(NlError::LineNumberOverflow)?;
            if !self
                .number_format(s)
                .format_to(out, line_number, s.number_width)
            {
                return Ok(false);
            }
            if !out.take(&s.number_separator) {
                return Ok(false);
            }
            self.stats.line_number = line_number.checked_add(s.line_increment);
        } else {
            // gvnix: GNU leaves out `number_width` plus the whole separator, not one
            // column per separator character: `nl -s ':-:'` pads an unnumbered line with
            // 9 spaces (measured with `cargo xtask gnu-run nl`; ../UPSTREAM.md,
            // "Upstream bugs found" for upstream's `number_width + 1`).
            let width = s.number_width + s.number_separator.len();
            if !write_fill(out, b' ', width) {
                return Ok(false);
            }
        }
        if !out.take(line) {
            return Ok(false);
        }
        Ok(out.finish_line())
    }

    fn number_format(&self, s: &Settings) -> NumberFormat {
        s.number_format
    }
}

/// A filler byte, written in bounded chunks so that a huge `-w` costs no memory beyond
/// the line itself (08 §2: cost in proportion to the data, never to the number). The
/// chunk size is upstream's (`space_buf` in its `nl()`).
fn write_fill<S: NlSink>(out: &mut S, fill: u8, count: usize) -> bool {
    const STEP: usize = 4096;
    // The pattern is static: this runs once per line, and building 4 KiB of it each time
    // would cost more than the padding it writes.
    const SPACES: &[u8; STEP] = &[b' '; STEP];
    const ZEROS: &[u8; STEP] = &[b'0'; STEP];
    let buf: &[u8; STEP] = match fill {
        b' ' => SPACES,
        b'0' => ZEROS,
        _ => &[[fill; STEP][0]; STEP],
    };
    let mut remaining = count;
    while remaining > 0 {
        let chunk = remaining.min(STEP);
        if !out.take(&buf[..chunk]) {
            return false;
        }
        remaining -= chunk;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    // upstream: src/uu/nl/src/nl.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`test::test_format`),
    // adapted only in shape: `format_to` now takes a `Vec<u8>` and cannot fail.
    #[test]
    fn test_format() {
        let helper = |fmt: NumberFormat, num: i64, width: usize| -> String {
            let mut buf = Buf::default();
            fmt.format_to(&mut buf, num, width);
            String::from_utf8(buf.bytes).expect("ascii")
        };

        assert_eq!(helper(NumberFormat::Left, 12, 1), "12");
        assert_eq!(helper(NumberFormat::Left, -12, 1), "-12");
        assert_eq!(helper(NumberFormat::Left, 12, 4), "12  ");
        assert_eq!(helper(NumberFormat::Left, -12, 4), "-12 ");

        assert_eq!(helper(NumberFormat::Right, 12, 1), "12");
        assert_eq!(helper(NumberFormat::Right, -12, 1), "-12");
        assert_eq!(helper(NumberFormat::Right, 12, 4), "  12");
        assert_eq!(helper(NumberFormat::Right, -12, 4), " -12");

        assert_eq!(helper(NumberFormat::RightZero, 12, 1), "12");
        assert_eq!(helper(NumberFormat::RightZero, -12, 1), "-12");
        assert_eq!(helper(NumberFormat::RightZero, 12, 4), "0012");
        assert_eq!(helper(NumberFormat::RightZero, -12, 4), "-012");

        // gvnix: the `i64::MIN` case upstream's `abs()` would have panicked on; GNU prints
        // the full magnitude (see `NumberFormat::format_to`).
        assert_eq!(
            helper(NumberFormat::RightZero, i64::MIN, 6),
            "-9223372036854775808"
        );
        assert_eq!(
            helper(NumberFormat::Right, i64::MIN, 6),
            "-9223372036854775808"
        );
        assert_eq!(
            helper(NumberFormat::Left, i64::MIN, 21),
            "-9223372036854775808 "
        );
        assert_eq!(
            helper(NumberFormat::RightZero, i64::MIN, 21),
            "-09223372036854775808"
        );
    }

    #[test]
    fn numbering_styles() {
        assert!(matches!(
            NumberingStyle::parse(b"a"),
            Ok(NumberingStyle::All)
        ));
        assert!(matches!(
            NumberingStyle::parse(b"t"),
            Ok(NumberingStyle::NonEmpty)
        ));
        assert!(matches!(
            NumberingStyle::parse(b"none of your business"),
            Ok(NumberingStyle::None)
        ));
        // GNU reads only the first character (measured: `-b azzz` numbers everything).
        assert!(matches!(
            NumberingStyle::parse(b"azzz"),
            Ok(NumberingStyle::All)
        ));
        assert!(matches!(
            NumberingStyle::parse(b"qzz"),
            Err(StyleError::InvalidStyle)
        ));
        assert!(matches!(
            NumberingStyle::parse(b""),
            Err(StyleError::InvalidStyle)
        ));
        assert!(matches!(
            NumberingStyle::parse(b"p^[ac]"),
            Ok(NumberingStyle::Regex(_))
        ));
        // the empty regex matches every line, as in GNU (`-b p` numbers everything)
        let re = match NumberingStyle::parse(b"p").expect("ok") {
            NumberingStyle::Regex(re) => re,
            _ => panic!("regex"),
        };
        assert!(re.is_match(b"anything").expect("within the bounds"));
        // a non-UTF-8 pattern is still a pattern
        assert!(matches!(
            NumberingStyle::parse(b"p\xff\xfe"),
            Ok(NumberingStyle::Regex(_))
        ));
        assert!(matches!(
            NumberingStyle::parse(b"p["),
            Err(StyleError::InvalidRegex(_))
        ));
        assert!(matches!(
            NumberingStyle::parse(b"pa\\"),
            Err(StyleError::InvalidRegex(_))
        ));
    }

    #[test]
    fn section_delimiter_lines() {
        assert_eq!(
            SectionDelimiter::parse(b"\\:\\:\\:", b"\\:"),
            Some(SectionDelimiter::Header)
        );
        assert_eq!(
            SectionDelimiter::parse(b"\\:\\:", b"\\:"),
            Some(SectionDelimiter::Body)
        );
        assert_eq!(
            SectionDelimiter::parse(b"\\:", b"\\:"),
            Some(SectionDelimiter::Footer)
        );
        assert_eq!(
            SectionDelimiter::parse(b"abcabcabc", b"abc"),
            Some(SectionDelimiter::Header)
        );
        assert_eq!(SectionDelimiter::parse(b"", b"\\:"), None);
        assert_eq!(SectionDelimiter::parse(b"\\:", b""), None);
        assert_eq!(SectionDelimiter::parse(b"\\:\\:\\:\\:", b"\\:"), None);
        assert_eq!(SectionDelimiter::parse(b"a\\:\\:", b"\\:"), None);
    }

    /// The number/blank-line rules, run through `render_line` with a byte buffer instead
    /// of a port. Every expected byte string below is what the pinned GNU prints for the
    /// same arguments (`cargo xtask gnu-run nl`).
    #[test]
    fn render_line_matches_gnu() {
        let run = |args: &[&str], input: &[&[u8]]| -> Vec<u8> {
            let s = settings(args);
            let mut st = NlState::new(s.starting_line_number);
            let mut buf = Buf::default();
            for line in input {
                assert!(st.render_line(&s, line, &mut buf).expect("line"));
            }
            buf.all
        };
        // the default: `-b t`, width 6, TAB separator, starting at 1
        assert_eq!(
            run(&[], &[b"a", b"", b"b"]),
            b"     1\ta\n       \n     2\tb\n"
        );
        // `-b a` numbers every line…
        assert_eq!(
            run(&["-ba"], &[b"a", b"", b"b"]),
            b"     1\ta\n     2\t\n     3\tb\n"
        );
        // …and with `-l 5` only every fifth blank line gets a number
        assert_eq!(
            run(&["-ba", "-l", "5"], &[b"", b"", b"", b"", b""]),
            b"       \n       \n       \n       \n     1\t\n"
        );
        // `-l 1` (the default) numbers every blank line under `-b a`
        assert_eq!(run(&["-ba"], &[b"", b""]), b"     1\t\n     2\t\n");
        // unnumbered lines keep `number_width` + the whole separator as spaces
        assert_eq!(run(&["-bn", "-s", ":"], &[b"a"]), b"       a\n");
        assert_eq!(run(&["-bn", "-s", ":-:"], &[b"a"]), b"         a\n");
        // `-n ln -w 3`, `-v`, `-i`
        assert_eq!(
            run(
                &["-n", "ln", "-w", "3", "-v", "7", "-i", "2"],
                &[b"a", b"b"]
            ),
            b"7  \ta\n9  \tb\n"
        );
        assert_eq!(
            run(&["-n", "rz", "-w", "4", "-v", "-2"], &[b"a", b"b"]),
            b"-002\ta\n-001\tb\n"
        );
        // A section line becomes an empty output line. `\:\:` is a body section, so the
        // body style applies again and the count restarts (measured against GNU).
        assert_eq!(
            run(&["-ba"], &[b"a", b"\\:\\:", b"b"]),
            b"     1\ta\n\n     1\tb\n"
        );
        // `\:\:\:` is a header section: the header style applies, which is not numbered
        assert_eq!(
            run(&["-ba"], &[b"a", b"\\:\\:\\:", b"b"]),
            b"     1\ta\n\n       b\n"
        );
        // A body section (`\:\:`) keeps the body style; with `-p` the count goes on
        assert_eq!(
            run(&["-ba", "-p"], &[b"a", b"\\:\\:", b"b"]),
            b"     1\ta\n\n     2\tb\n"
        );
        // without `-p` a section line restarts the count…
        assert_eq!(
            run(&["-ba"], &[b"a", b"\\:\\:", b"b"]),
            b"     1\ta\n\n     1\tb\n"
        );
        // …and a footer line selects the footer style, which is not numbered by default
        assert_eq!(
            run(&["-ba"], &[b"a", b"\\:", b"b"]),
            b"     1\ta\n\n       b\n"
        );
        // `-d` uses the whole string: `-dabc` reads `abcabcabc` as a header (as GNU does)
        assert_eq!(run(&["-d", "abc", "-ba"], &[b"abcabcabc"]), b"\n");
        // a footer line (`\:` alone) selects the footer style: nothing is numbered after
        // it, and the count is restarted
        assert_eq!(run(&[], &[b"\\:", b"a"]), b"\n       a\n");
        // a body line (`\:\:`) keeps the body style, which numbers non-empty lines
        assert_eq!(run(&[], &[b"\\:\\:", b"a"]), b"\n     1\ta\n");
        // line-number overflow is reported, and the line is not printed
        let s = settings(&["-v", "9223372036854775807"]);
        let mut st = NlState::new(s.starting_line_number);
        let mut buf = Buf::default();
        assert!(st.render_line(&s, b"a", &mut buf).expect("first"));
        assert_eq!(buf.all, b"9223372036854775807\ta\n");
        assert_eq!(
            st.render_line(&s, b"b", &mut buf),
            Err(NlError::LineNumberOverflow)
        );
    }

    /// The chunks a run reads do not fall on line boundaries, and the numbering must not
    /// notice (`feed`/`end_input` are what `run.rs` drives; reading whole chunks is what
    /// keeps a million short lines at GNU's speed — G10).
    #[test]
    fn a_line_spanning_chunks_is_one_line() {
        let s = settings(&[]);
        let mut st = NlState::new(s.starting_line_number);
        let mut buf = Buf::default();
        assert!(st.feed(&s, b"a", &mut buf).expect("first chunk"));
        assert!(st.feed(&s, b"b\nc", &mut buf).expect("second chunk"));
        assert!(st.feed(&s, b"d", &mut buf).expect("third chunk"));
        assert!(st.end_input(&s, &mut buf).expect("end of input"));
        assert_eq!(buf.all, b"     1\tab\n     2\tcd\n");
    }

    #[test]
    fn chunk_boundaries_neither_add_a_line_nor_drop_one() {
        let s = settings(&[]);
        let mut st = NlState::new(s.starting_line_number);
        let mut buf = Buf::default();
        assert!(st.feed(&s, b"a\n", &mut buf).expect("ends on a newline"));
        assert!(st.feed(&s, b"", &mut buf).expect("empty chunk"));
        assert!(st.feed(&s, b"\n", &mut buf).expect("an empty line"));
        assert!(st.end_input(&s, &mut buf).expect("nothing is pending"));
        assert_eq!(buf.all, b"     1\ta\n       \n");
    }

    /// A section delimiter is one line even when the chunks split it, so the style it
    /// selects still applies (../UPSTREAM.md, "Section delimiters are compared as bytes").
    #[test]
    fn a_section_delimiter_spanning_chunks_selects_the_style() {
        let s = settings(&["-ba"]);
        let mut st = NlState::new(s.starting_line_number);
        let mut buf = Buf::default();
        assert!(st.feed(&s, b"x\n\\:\\:\\", &mut buf).expect("first chunk"));
        assert!(st.feed(&s, b":\nb", &mut buf).expect("second chunk"));
        assert!(st.end_input(&s, &mut buf).expect("end of input"));
        // `\:\:\:` is a header line: printed as an empty line, and the header style (not
        // numbered by default) pads the column instead.
        assert_eq!(buf.all, b"     1\tx\n\n       b\n");
    }

    /// A sink for the tests: the current line in `bytes`, every finished line in `all`.
    #[derive(Default, Debug)]
    struct Buf {
        bytes: Vec<u8>,
        all: Vec<u8>,
    }

    impl NlSink for Buf {
        fn take(&mut self, b: &[u8]) -> bool {
            self.bytes.extend_from_slice(b);
            true
        }

        fn finish_line(&mut self) -> bool {
            self.all.extend_from_slice(&self.bytes);
            self.all.push(b'\n');
            self.bytes.clear();
            true
        }
    }

    /// A tiny stand-in for `args::parse`: real option arguments, no validation.
    fn settings(args: &[&str]) -> Settings {
        let mut s = Settings::default();
        let mut i = 0;
        while i < args.len() {
            let (opt, value) = match args[i] {
                opt @ ("-n" | "-w" | "-v" | "-i" | "-l" | "-s" | "-d") => {
                    i += 1;
                    if i >= args.len() {
                        break;
                    }
                    (opt, Some(args[i]))
                }
                opt => (opt, None),
            };
            i += 1;
            let v = value.unwrap_or_default();
            match opt {
                "-ba" => s.body_numbering = NumberingStyle::All,
                "-bn" => s.body_numbering = NumberingStyle::None,
                "-p" => s.renumber = false,
                "-n" => s.number_format = NumberFormat::from_name(v.as_bytes()).expect("fmt"),
                "-w" => s.number_width = v.parse().expect("width"),
                "-v" => s.starting_line_number = v.parse().expect("start"),
                "-i" => s.line_increment = v.parse().expect("increment"),
                "-l" => s.join_blank_lines = v.parse().expect("join"),
                "-s" => s.number_separator = v.as_bytes().to_vec(),
                "-d" => s.section_delimiter = v.as_bytes().to_vec(),
                _ => {}
            }
        }
        s
    }
}
