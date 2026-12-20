// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils (MIT) and adapted to the gvnix contract: the writers are the
// stage's output buffer instead of process stdout, and error handling is the caller's.
// Every copied item carries its `// upstream:` marker; see UPSTREAM.md for the approach.

use gvnix_applet_api::prelude::memchr;
use std::io::{self, Write};

// upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// Allocate 32 digits for the line number.
const LINE_NUMBER_BUF_SIZE: usize = 32;

// upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// The current line number as text (`     1\t`), incremented in place: faster than
/// formatting a `usize` for every line.
#[derive(Debug)]
pub struct LineNumber {
    buf: [u8; LINE_NUMBER_BUF_SIZE],
    print_start: usize,
    num_start: usize,
    num_end: usize,
}

impl LineNumber {
    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    pub fn new() -> Self {
        let mut buf = [b'0'; LINE_NUMBER_BUF_SIZE];
        let init_str = "     1\t";
        let print_start = buf.len() - init_str.len();
        let num_start = buf.len() - 2;
        let num_end = buf.len() - 1;
        buf[print_start..].copy_from_slice(init_str.as_bytes());
        Self {
            buf,
            print_start,
            num_start,
            num_end,
        }
    }

    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    pub fn increment(&mut self) {
        fast_inc_one(&mut self.buf, &mut self.num_start, self.num_end);
        self.print_start = self.print_start.min(self.num_start);
    }

    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    pub fn to_str(&self) -> &[u8] {
        &self.buf[self.print_start..]
    }

    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    pub fn write(&self, writer: &mut impl Write) -> io::Result<()> {
        writer.write_all(self.to_str())
    }
}

// upstream: src/uucore/src/lib/features/fast_inc.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// Increments the decimal number in `val[start..end]` by one, growing it leftwards.
/// Adapted: saturates instead of panicking when the buffer is full (10^31 lines).
fn fast_inc_one(val: &mut [u8], start: &mut usize, end: usize) {
    let mut pos = end;
    while pos > *start {
        pos -= 1;
        if val[pos] == b'9' {
            val[pos] = b'0';
        } else {
            val[pos] += 1;
            return;
        }
    }
    if *start == 0 {
        return;
    }
    val[*start - 1] = b'1';
    *start -= 1;
}

// upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberingMode {
    None,
    NonEmpty,
    All,
}

// upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputOptions {
    /// Line numbering mode
    pub number: NumberingMode,
    /// Suppress repeated empty output lines
    pub squeeze_blank: bool,
    /// display TAB characters as `tab`
    pub show_tabs: bool,
    /// Show end of lines
    pub show_ends: bool,
    /// use ^ and M- notation, except for LF (\\n) and TAB (\\t)
    pub show_nonprint: bool,
}

impl OutputOptions {
    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    fn tab(&self) -> &'static str {
        if self.show_tabs { "^I" } else { "\t" }
    }

    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    fn end_of_line(&self) -> &'static str {
        if self.show_ends { "$\n" } else { "\n" }
    }

    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    /// We can write fast if we can simply copy the contents of the file to
    /// stdout, without augmenting the output with e.g. line numbers.
    pub fn can_print_fast(&self) -> bool {
        !(self.show_tabs
            || self.show_nonprint
            || self.show_ends
            || self.squeeze_blank
            || self.number != NumberingMode::None)
    }
}

// upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// State that persists between output of each file (line numbers and squeezing continue
/// across files, as in GNU).
#[derive(Debug)]
pub struct OutputState {
    /// The current line number
    pub line_number: LineNumber,
    /// Whether the output cursor is at the beginning of a new line
    pub at_line_start: bool,
    /// Whether we skipped a \r, which still needs to be printed
    pub skipped_carriage_return: bool,
    /// Whether we have already printed a blank line
    pub one_blank_kept: bool,
}

impl OutputState {
    pub fn new() -> Self {
        OutputState {
            line_number: LineNumber::new(),
            at_line_start: true,
            skipped_carriage_return: false,
            one_blank_kept: false,
        }
    }
}

// upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// The body of upstream `print_lines` for one input buffer. Adapted: renders into `writer`
/// (the stage's buffer) instead of reading and flushing stdout itself.
pub fn render_lines<W: Write>(
    in_buf: &[u8],
    writer: &mut W,
    options: &OutputOptions,
    state: &mut OutputState,
) -> io::Result<()> {
    let mut pos = 0;
    while let Some(in_buf_pos) = in_buf.get(pos) {
        // skip empty line_number enumerating them if needed
        if in_buf_pos == &b'\n' {
            write_new_line(writer, options, state)?;
            state.at_line_start = true;
            pos += 1;
            continue;
        }
        if state.skipped_carriage_return {
            writer.write_all(b"\r")?;
            state.skipped_carriage_return = false;
            state.at_line_start = false;
        }
        state.one_blank_kept = false;
        if state.at_line_start && options.number != NumberingMode::None {
            state.line_number.write(writer)?;
            state.line_number.increment();
        }

        // print to end of line or end of buffer
        let offset = write_end(writer, &in_buf[pos..], options)?;

        let Some(in_buf_pos_off) = in_buf.get(offset + pos) else {
            // end of buffer
            state.at_line_start = false;
            break;
        };

        if in_buf_pos_off == &b'\r' {
            state.skipped_carriage_return = true;
        } else {
            // print suitable end of line
            writer.write_all(options.end_of_line().as_bytes())?;
            state.at_line_start = true;
        }
        pos += offset + 1;
    }
    Ok(())
}

// upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// `\r` followed by `\n` is printed as `^M` when `show_ends` is enabled, so that `\r\n`
/// prints as `^M$`.
fn write_new_line<W: Write>(
    writer: &mut W,
    options: &OutputOptions,
    state: &mut OutputState,
) -> io::Result<()> {
    if state.skipped_carriage_return {
        if options.show_ends {
            writer.write_all(b"^M")?;
        } else {
            writer.write_all(b"\r")?;
        }
        state.skipped_carriage_return = false;
        writer.write_all(options.end_of_line().as_bytes())?;
        return Ok(());
    }
    if !state.at_line_start || !options.squeeze_blank || !state.one_blank_kept {
        state.one_blank_kept = true;
        if state.at_line_start && options.number == NumberingMode::All {
            state.line_number.write(writer)?;
            state.line_number.increment();
        }
        writer.write_all(options.end_of_line().as_bytes())?;
    }
    Ok(())
}

// upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
fn write_end<W: Write>(
    writer: &mut W,
    in_buf: &[u8],
    options: &OutputOptions,
) -> io::Result<usize> {
    if options.show_nonprint {
        write_nonprint_to_end(in_buf, writer, options.tab().as_bytes())
    } else if options.show_tabs {
        write_tab_to_end(in_buf, writer)
    } else {
        write_to_end(in_buf, writer)
    }
}

// upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// Write all symbols till \n or \r or end of buffer is reached; return the count.
fn write_to_end<W: Write>(in_buf: &[u8], writer: &mut W) -> io::Result<usize> {
    if let Some(p) = memchr::memchr2(b'\n', b'\r', in_buf) {
        writer.write_all(&in_buf[..p])?;
        Ok(p)
    } else {
        writer.write_all(in_buf)?;
        Ok(in_buf.len())
    }
}

// upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
fn write_tab_to_end<W: Write>(mut in_buf: &[u8], writer: &mut W) -> io::Result<usize> {
    let mut count = 0;
    while let Some(p) = in_buf
        .iter()
        .position(|c| *c == b'\n' || *c == b'\t' || *c == b'\r')
    {
        writer.write_all(&in_buf[..p])?;
        if in_buf[p] == b'\t' {
            writer.write_all(b"^I")?;
            in_buf = &in_buf[p + 1..];
            count += p + 1;
        } else {
            // b'\n' or b'\r'
            return Ok(count + p);
        }
    }
    writer.write_all(in_buf)?;
    Ok(in_buf.len() + count)
}

// upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
fn write_nonprint_to_end<W: Write>(in_buf: &[u8], writer: &mut W, tab: &[u8]) -> io::Result<usize> {
    let mut count = 0;
    for byte in in_buf.iter().copied() {
        if byte == b'\n' {
            break;
        }
        match byte {
            9 => writer.write_all(tab),
            0..=8 | 10..=31 => writer.write_all(&[b'^', byte + 64]),
            32..=126 => writer.write_all(&[byte]),
            127 => writer.write_all(b"^?"),
            128..=159 => writer.write_all(&[b'M', b'-', b'^', byte - 64]),
            160..=254 => writer.write_all(&[b'M', b'-', byte - 128]),
            _ => writer.write_all(b"M-^?"),
        }?;
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    #[test]
    fn test_write_tab_to_end_with_newline() {
        let mut w = Vec::new();
        assert_eq!(write_tab_to_end(b"a\tb\tc\n", &mut w).unwrap(), 5);
    }

    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    #[test]
    fn test_write_tab_to_end_no_newline() {
        let mut w = Vec::new();
        assert_eq!(write_tab_to_end(b"a\tb\tc", &mut w).unwrap(), 5);
    }

    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    #[test]
    fn test_write_nonprint_to_end_new_line() {
        let mut w = Vec::new();
        write_nonprint_to_end(b"\n", &mut w, b"").unwrap();
        assert!(w.is_empty());
    }

    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    #[test]
    fn test_write_nonprint_to_end_9() {
        let mut w = Vec::new();
        write_nonprint_to_end(&[9u8], &mut w, b"tab").unwrap();
        assert_eq!(w, b"tab");
    }

    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    #[test]
    fn test_write_nonprint_to_end_0_to_8() {
        for byte in 0u8..=8u8 {
            let mut w = Vec::new();
            write_nonprint_to_end(&[byte], &mut w, b"").unwrap();
            assert_eq!(w, [b'^', byte + 64]);
        }
    }

    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    #[test]
    fn test_write_nonprint_to_end_10_to_31() {
        for byte in 11u8..=31u8 {
            let mut w = Vec::new();
            write_nonprint_to_end(&[byte], &mut w, b"").unwrap();
            assert_eq!(w, [b'^', byte + 64]);
        }
    }

    #[test]
    fn nonprint_high_bytes() {
        let mut w = Vec::new();
        write_nonprint_to_end(&[127, 128, 159, 160, 254, 255], &mut w, b"\t").unwrap();
        assert_eq!(w, b"^?M-^@M-^_M- M-~M-^?");
    }

    // upstream: src/uu/cat/src/cat.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    #[test]
    fn test_incrementing_string() {
        let mut s = LineNumber::new();
        assert_eq!(b"     1\t", s.to_str());
        s.increment();
        assert_eq!(b"     2\t", s.to_str());
        for _ in 3..=100 {
            s.increment();
        }
        assert_eq!(b"   100\t", s.to_str());
        for _ in 101..=1_000_000 {
            s.increment();
        }
        assert_eq!(b"1000000\t", s.to_str());
        s.increment();
        assert_eq!(b"1000001\t", s.to_str());
    }

    #[test]
    fn line_number_saturates_instead_of_panicking() {
        let mut v = *b"99";
        let mut start = 0;
        fast_inc_one(&mut v, &mut start, 2);
        assert_eq!((&v, start), (b"00", 0));
    }

    fn render(input: &[&[u8]], o: OutputOptions) -> Vec<u8> {
        let mut st = OutputState::new();
        let mut w = Vec::new();
        for chunk in input {
            render_lines(chunk, &mut w, &o, &mut st).unwrap();
        }
        if st.skipped_carriage_return {
            w.push(b'\r');
        }
        w
    }

    const PLAIN: OutputOptions = OutputOptions {
        number: NumberingMode::None,
        squeeze_blank: false,
        show_tabs: false,
        show_ends: false,
        show_nonprint: false,
    };

    #[test]
    fn numbering_squeezing_and_ends_across_chunks() {
        let n = OutputOptions {
            number: NumberingMode::All,
            ..PLAIN
        };
        assert_eq!(
            render(&[b"a\n\nb", b"c\n"], n),
            b"     1\ta\n     2\t\n     3\tbc\n"
        );
        let b = OutputOptions {
            number: NumberingMode::NonEmpty,
            ..PLAIN
        };
        assert_eq!(render(&[b"a\n\nb\n"], b), b"     1\ta\n\n     2\tb\n");
        let s = OutputOptions {
            squeeze_blank: true,
            ..PLAIN
        };
        assert_eq!(render(&[b"a\n\n", b"\n\nb\n"], s), b"a\n\nb\n");
        let e = OutputOptions {
            show_ends: true,
            ..PLAIN
        };
        assert_eq!(render(&[b"a\r\nb\r", b"\nc"], e), b"a^M$\nb^M$\nc");
        assert_eq!(render(&[b"x\r"], e), b"x\r");
    }
}
