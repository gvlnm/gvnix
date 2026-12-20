// Derived from GNU coreutils 9.4 src/numfmt.c, Copyright (C) Free Software
// Foundation, Inc., GPL-3.0-or-later.
//! The conversion itself: a faithful port of GNU `numfmt.c`'s processing half
//! (`next_field`, `include_field`, `process_field`, `process_suffixed_number`,
//! `parse_human_number`, `prepare_padded_number`, `print_padded_number`,
//! `process_line`, and the reading loop of `main`), on the emulated x87
//! [`Ld`](crate::ld::Ld) core in [`convert`](crate::convert).
//!
//! Exit statuses (pitfalls 8, 9, 13): an `abort`-mode conversion error prints its
//! message and stops at once, status 2; `fail` prints each message, copies the bad
//! text unchanged and goes on, status 2 at the end; `warn`/`ignore` end 0. A
//! `PrepareFailure` (`failed to prepare value … for printing`) is
//! `error (EXIT_FAILURE, 0, …)`: status 1 whatever `--invalid` says. A write error is
//! the core's: `Flow::Stop` ends the run, and the core reports it (04 §4).

use gvnix_applet_api::prelude::*;
use std::io;

use crate::args::{Display, Inval, NumfmtArgs};
use crate::convert::{FormatOpts, PrepDiag, Sse, prepare_number, simple_strtod_human};
use crate::fields::include_field;
use crate::fmt::fmt_g;
use crate::ld::Ld;

/// What parsing a field produced.
enum ProcRes {
    /// A value, the parsed precision, and the padding width in effect for this field
    /// (auto padding is per field).
    Parsed {
        val: Ld,
        precision: usize,
        pad: usize,
        pad_left: bool,
    },
    /// The field's text is copied through unchanged.
    Invalid,
    /// The abort message is already out; the run ends at status 2.
    Aborted,
}

/// How one field ended.
enum ProcField {
    /// Done; `bool` is GNU's per-line `valid_number`.
    Done(bool),
    /// The abort message is already out: the run ends at status 2.
    Aborted,
    /// The exit-1 message is already out (`error (EXIT_FAILURE, 0, …)`).
    PrepareFailure(String),
}

/// How one line ended.
enum Step {
    /// Keep going; `bool` is GNU's per-line `valid_number`.
    Cont(bool),
    /// The run ends here with this status.
    Done(u8),
}

struct Runner<'a> {
    a: &'a NumfmtArgs,
    /// `auto_padding` (numfmt.c:1614): no `--padding` and no format width, and the
    /// default delimiter.
    auto_padding: bool,
    /// The `--format` options; `%'f` groups nothing in the C locale (spec card §3).
    opts: FormatOpts,
    term: u8,
    /// A write failed: stop writing (the core reports the error itself).
    stopped: bool,
}

fn quote(s: &[u8]) -> String {
    crate::argmatch::quote_bytes(s)
}

impl Runner<'_> {
    /// `next_field` (numfmt.c:1331): the field's span, and where the line resumes.
    fn next_field(&self, line: &[u8], from: usize) -> (usize, usize) {
        let mut end = from;
        match self.a.delimiter {
            Some(d) => {
                if line.get(from) != Some(&d) {
                    while end < line.len() && line[end] != d {
                        end += 1;
                    }
                }
                // else: an empty field, so the empty line's single field stays whole
            }
            None => {
                // keep any space prefix in the returned field; `field_sep` counts
                // '\n' too, which only shows up under `-z` (system.h:163)
                while end < line.len() && crate::convert::field_sep(line[end]) {
                    end += 1;
                }
                while end < line.len() && !crate::convert::field_sep(line[end]) {
                    end += 1;
                }
            }
        }
        (from, end)
    }

    fn emit(&mut self, io: &mut StageIo, bytes: &[u8]) {
        if self.stopped || io.out().bytes(bytes) == Flow::Stop {
            self.stopped = true;
        }
    }

    /// `fill` spaces, streamed in bounded chunks so peak memory never scales with a
    /// huge `--padding`.
    fn emit_fill(&mut self, io: &mut StageIo, fill: usize) {
        const CHUNK: usize = 64 * 1024;
        let mut left = fill;
        while left > 0 && !self.stopped {
            let c = CHUNK.min(left);
            self.emit(io, &vec![b' '; c]);
            left -= c;
        }
    }

    fn err_line(&mut self, io: &mut StageIo, line: String) {
        if io.err().line(line.as_bytes()) == Flow::Stop {
            self.stopped = true;
        }
    }

    /// `process_line` (numfmt.c:1409): every field of one line, in order. `newline` is
    /// the C `newline` flag: only a line that ended in the delimiter gets the terminator.
    fn process_line(&mut self, line: &[u8], newline: bool, io: &mut StageIo) -> Step {
        // The C `line` is a string: everything from the first NUL on is invisible to
        // getopt-era numfmt (the corpus's nul-bytes item proves it: GNU reports only
        // the text before the NUL, and never prints what follows).
        let line = match line.iter().position(|&b| b == 0) {
            Some(p) => &line[..p],
            None => line,
        };
        let mut pos = 0usize;
        let mut field = 0u64;
        let mut valid = true;
        loop {
            field += 1;
            let (start, end) = self.next_field(line, pos);
            pos = end;
            let last = pos >= line.len();
            match self.process_field(&line[start..pos], field, io) {
                ProcField::Done(v) => {
                    if !v {
                        valid = false;
                    }
                }
                ProcField::Aborted => return Step::Done(2),
                ProcField::PrepareFailure(msg) => {
                    self.err_line(io, format!("numfmt: {msg}"));
                    return Step::Done(1);
                }
            }
            if last {
                break;
            }
            // `fputc ((delimiter == DELIMITER_DEFAULT) ? ' ' : delimiter, stdout)`
            let d = self.a.delimiter.unwrap_or(b' ');
            self.emit(io, &[d]);
            pos += 1;
        }
        // `if (newline) putchar (line_delim)`.
        if newline {
            self.emit(io, &[self.term]);
        }
        Step::Cont(valid)
    }

    /// `process_field` (numfmt.c:1396).
    fn process_field(&mut self, text: &[u8], field: u64, io: &mut StageIo) -> ProcField {
        if !self
            .a
            .fields
            .as_ref()
            .map_or(field == 1, |r| include_field(r, field))
        {
            // Verbatim text, no conversion, still "valid".
            self.emit(io, text);
            return ProcField::Done(true);
        }
        match self.process_suffixed_number(text, field, io) {
            ProcRes::Parsed {
                val,
                precision,
                pad,
                pad_left,
            } => match prepare_number(&val, precision, &self.opts, self.a.scale_to, self.a.round) {
                Ok(num) => {
                    // `if (suffix) strncat (buf, suffix, ...)` (numfmt.c:1246): the
                    // suffix joins the number before padding, so it counts toward the
                    // width.
                    let mut bytes = num.into_bytes();
                    if let Some(suffix) = &self.a.suffix {
                        bytes.extend_from_slice(suffix);
                    }
                    // The formatted number is ASCII, so this moves the buffer instead of
                    // copying it (the lossy path is only for a non-UTF-8 `--suffix`).
                    let buf = match String::from_utf8(bytes) {
                        Ok(s) => s,
                        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
                    };
                    ProcField::Done(self.prepare_padded_number(&buf, pad, pad_left, io))
                }
                Err(PrepDiag::PrepareFailure { val }) => ProcField::PrepareFailure(format!(
                    "failed to prepare value '{}' for printing",
                    fmt_g(&val)
                )),
                Err(diag) => self.too_large(diag, text, io),
            },
            ProcRes::Invalid => {
                // GNU prints the original text through for invalid fields under
                // warn/ignore (numfmt.c:1400: `fputs (text, stdout)`).
                self.emit(io, text);
                ProcField::Done(false)
            }
            ProcRes::Aborted => ProcField::Aborted,
        }
    }

    /// `process_suffixed_number` (numfmt.c:1263): suffix trim, blank skip, auto
    /// padding, parse, unit scaling, then `parse_human_number`'s trailing check.
    fn process_suffixed_number(&mut self, text: &[u8], field: u64, io: &mut StageIo) -> ProcRes {
        // The suffix, when it ends the text, is trimmed - and stays trimmed in the
        // failure path, exactly as C's NUL-termination does. A slice, not a copy (G10).
        let mut trimmed: &[u8] = text;
        if let Some(suffix) = &self.a.suffix
            && trimmed.len() > suffix.len()
        {
            let start = trimmed.len() - suffix.len();
            if &trimmed[start..] == suffix.as_slice() {
                trimmed = &trimmed[..start];
            }
        }
        // Skip white space - always.
        let mut p = 0;
        while p < trimmed.len() && crate::convert::field_is_blank(trimmed[p]) {
            p += 1;
        }
        // setup auto-padding (numfmt.c:1288).
        let (mut pad, pad_left) = (self.a.padding_width, self.a.padding_left);
        if self.auto_padding {
            pad = if p > 0 || field > 1 { trimmed.len() } else { 0 };
        }
        let parse = simple_strtod_human(&trimmed[p..], self.a.scale_from);
        match parse.sse {
            Sse::Ok | Sse::OkPrecisionLoss => {}
            other => {
                // `simple_strtod_fatal` (numfmt.c:694): the message, unless `ignore`.
                if self.a.inval != Inval::Ignore {
                    let msg = match other {
                        Sse::Overflow => {
                            format!("value too large to be converted: {}", quote(&trimmed[p..]))
                        }
                        Sse::InvalidNumber => {
                            format!("invalid number: {}", quote(&trimmed[p..]))
                        }
                        Sse::ForbiddenSuffix => format!(
                            "rejecting suffix in input: {} (consider using --from)",
                            quote(&trimmed[p..])
                        ),
                        Sse::InvalidSuffix => {
                            format!("invalid suffix in input: {}", quote(&trimmed[p..]))
                        }
                        Sse::MissingISuffix => format!(
                            "missing 'i' suffix in input: {} (e.g Ki/Mi/Gi)",
                            quote(&trimmed[p..])
                        ),
                        // `Sse::Ok`/`OkPrecisionLoss` never reach this arm.
                        Sse::Ok | Sse::OkPrecisionLoss => quote(&trimmed[p..]),
                    };
                    self.err_line(io, format!("numfmt: {msg}"));
                    if self.a.inval == Inval::Abort {
                        return ProcRes::Aborted;
                    }
                }
                return ProcRes::Invalid;
            }
        }
        // `parse_human_number` (numfmt.c:1204): trailing text after a parsed value.
        // (`parse.end` counts from `p`, where the blanks were skipped.)
        if parse.end < trimmed.len() - p {
            if self.a.inval != Inval::Ignore {
                let msg = format!(
                    "numfmt: invalid suffix in input {}: {}",
                    quote(&trimmed[p..]),
                    quote(&trimmed[p + parse.end..])
                );
                self.err_line(io, msg);
            }
            if self.a.inval == Inval::Abort {
                return ProcRes::Aborted;
            }
            return ProcRes::Invalid;
        }
        if parse.sse == Sse::OkPrecisionLoss && self.a.debug {
            let msg = format!(
                "numfmt: large input value {}: possible precision loss",
                quote(&trimmed[p..])
            );
            self.err_line(io, msg);
        }
        let mut val = parse.val;
        if self.a.from_unit != 1 || self.a.to_unit != 1 {
            val = val
                .mul(&Ld::from_u64(self.a.from_unit))
                .div(&Ld::from_u64(self.a.to_unit));
        }
        ProcRes::Parsed {
            val,
            precision: parse.precision,
            pad,
            pad_left,
        }
    }

    /// The three "too large" messages (numfmt.c:1214-1231), gated on `--invalid`; the
    /// original text goes to stdout in every non-abort case.
    fn too_large(&mut self, diag: PrepDiag, text: &[u8], io: &mut StageIo) -> ProcField {
        if self.a.inval == Inval::Ignore {
            self.emit(io, text);
            return ProcField::Done(false);
        }
        let msg = match diag {
            PrepDiag::ValuePrecisionTooLarge { val, precision } => format!(
                "value/precision too large to be printed: '{}/{}' (consider using --to)",
                fmt_g(&val),
                precision
            ),
            PrepDiag::ValueTooLarge { val } => {
                format!(
                    "value too large to be printed: '{}' (consider using --to)",
                    fmt_g(&val)
                )
            }
            PrepDiag::TooLarge999Q { val } => {
                format!(
                    "value too large to be printed: '{}' (cannot handle values > 999Q)",
                    fmt_g(&val)
                )
            }
            PrepDiag::PrepareFailure { val } => {
                format!("failed to prepare value '{}' for printing", fmt_g(&val))
            }
        };
        self.err_line(io, format!("numfmt: {msg}"));
        if self.a.inval == Inval::Abort {
            ProcField::Aborted
        } else {
            self.emit(io, text);
            ProcField::Done(false)
        }
    }

    /// `prepare_padded_number`'s tail + `print_padded_number` (numfmt.c:1251): the
    /// `--format` prefix, the space-padded number, the `--format` suffix.
    fn prepare_padded_number(
        &mut self,
        buf: &str,
        pad: usize,
        pad_left: bool,
        io: &mut StageIo,
    ) -> bool {
        if let Some(spec) = &self.a.format {
            self.emit(io, &spec.prefix);
        }
        // `mbsalign`: pad with spaces to the width (left alignment pads right), and
        // never truncate. The fill is streamed in chunks: a huge `--padding` must not
        // allocate in proportion to the number (05 §G9).
        if pad > 0 && buf.len() < pad {
            let fill = pad - buf.len();
            if pad_left {
                self.emit(io, buf.as_bytes());
                self.emit_fill(io, fill);
            } else {
                self.emit_fill(io, fill);
                self.emit(io, buf.as_bytes());
            }
        } else {
            self.emit(io, buf.as_bytes());
        }
        if let Some(spec) = &self.a.format {
            self.emit(io, &spec.suffix);
        }
        true
    }
}

/// The record source: `getdelim` lines, terminator included. The input borrow is taken
/// per chunk call, so the caller keeps `io` free to write while it reads. The record stays
/// in `buf` (no per-line copy: G10); `*start` is where the next record begins, and the
/// returned offset is one past this record's terminator (or `buf.len()` at EOF). The
/// caller processes `&buf[*start..end]` and sets `*start = end`. The consumed prefix is
/// compacted only once it grows past `COMPACT`: draining every record would memmove the
/// whole read buffer for every line (G10: 536 ns/line before).
const COMPACT: usize = 64 * 1024;

fn next_record(
    io: &mut StageIo,
    buf: &mut Vec<u8>,
    term: u8,
    start: &mut usize,
) -> io::Result<Option<usize>> {
    if *start >= COMPACT {
        buf.drain(..*start);
        *start = 0;
    }
    // Rescan only the bytes appended since the last search: a 64 MiB line without
    // a terminator would otherwise be re-searched per chunk (quadratic).
    let mut scanned = *start;
    loop {
        if let Some(rel) = buf[scanned..].iter().position(|&b| b == term) {
            return Ok(Some(scanned + rel + 1));
        }
        scanned = buf.len();
        match io.input(0).chunks().next_chunk() {
            None | Some(Ok([])) => break,
            Some(Err(e)) => return Err(e),
            Some(Ok(c)) => buf.extend_from_slice(c),
        }
    }
    if buf.len() == *start {
        Ok(None)
    } else {
        Ok(Some(buf.len()))
    }
}

/// A failed read of the input becomes GNU's
/// `numfmt: error reading input: <strerror>` on stderr, exit 1 (the `error()
/// call in process_line/read_line's failure path, numfmt.c:1666+); a bare
/// io::Error would print the errno text alone and exit 2 (G12 round 1,
/// finding 4).
fn read_err(e: std::io::Error) -> RunError {
    RunError::Other(format!(
        "error reading input: {}",
        gvnix_applet_api::error_text(&e)
    ))
}

/// The entry point. `--help`/`--version` print from inside the option loop, so they
/// beat everything after them (GNU `getopt_long` prints and exits); `run()` sees only
/// what is left, in argv order.
pub fn run(a: &NumfmtArgs, _ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    match a.display {
        Some(Display::Help) => {
            io.out().bytes(crate::args::help_text().as_bytes());
            return Ok(Status::OK);
        }
        Some(Display::Version) => {
            io.out().bytes(crate::args::version_text().as_bytes());
            return Ok(Status::OK);
        }
        None => {}
    }
    for w in &a.warnings {
        // GNU's `error (0, 0, ...)` prefixes every message with the program name.
        io.err().line(format!("numfmt: {w}").as_bytes());
    }

    let mut r = Runner {
        a,
        // numfmt.c:1614, against the padding the format may have set.
        auto_padding: a.padding_width == 0 && a.delimiter.is_none(),
        opts: FormatOpts {
            zero_padding_width: a.format.as_ref().map_or(0, |s| s.zero_padding_width),
            user_precision: a.format.as_ref().and_then(|s| s.user_precision),
        },
        term: if a.zero { 0 } else { b'\n' },
        stopped: false,
    };

    let mut valid = true;
    if !a.operands.is_empty() {
        // GNU loops over the operands (one `process_line` each).
        for op in &a.operands {
            // Operands always get a newline: `process_line (argv[optind], true)`.
            match r.process_line(op.as_encoded_bytes(), true, io) {
                Step::Cont(v) => valid &= v,
                Step::Done(s) => return Ok(Status::code(s)),
            }
        }
    } else {
        // `--header`, then the input records (numfmt.c:1641+).
        let mut rbuf: Vec<u8> = Vec::new();
        let mut start = 0usize;
        let mut header = a.header;
        while header > 0 {
            let Some(end) = next_record(io, &mut rbuf, r.term, &mut start).map_err(read_err)?
            else {
                break;
            };
            // `fputs (line, stdout)`: the C string stops at the first NUL.
            let rec = &rbuf[start..end];
            let n = rec.iter().position(|&b| b == 0).unwrap_or(rec.len());
            r.emit(io, &rec[..n]);
            start = end;
            header -= 1;
        }
        while let Some(end) = next_record(io, &mut rbuf, r.term, &mut start).map_err(read_err)? {
            let terminated = rbuf[end - 1] == r.term;
            let body: &[u8] = if terminated {
                &rbuf[start..end - 1]
            } else {
                &rbuf[start..end]
            };
            match r.process_line(body, terminated, io) {
                Step::Cont(v) => valid &= v,
                Step::Done(s) => return Ok(Status::code(s)),
            }
            start = end;
        }
    }

    if r.stopped {
        // The core reports the write error (04 §4).
        return Ok(Status::OK);
    }
    if a.debug && !valid {
        io.err()
            .line(b"numfmt: failed to convert some of the input numbers");
    }
    if !valid && a.inval == Inval::Fail {
        return Ok(Status::code(2));
    }
    Ok(Status::OK)
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::run as in_process;

    fn go(argv: &[&str], stdin: &[u8]) -> gvnix_applet_api::testing::RunOutput {
        in_process::<crate::Numfmt>(argv, stdin)
    }

    fn s(o: &gvnix_applet_api::testing::RunOutput) -> String {
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    #[test]
    fn operands_and_stdin() {
        let o = go(&["--to=si", "1000", "2000"], b"ignored\n");
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(s(&o), "1.0K\n2.0K\n");
        // Operands always end with their delimiter, even the last one.
        let o = go(&["--to=si", "1000"], b"");
        assert_eq!(s(&o), "1.0K\n");
        let o = go(&["--to=iec"], b"2048\n4096\n");
        assert_eq!(s(&o), "2.0K\n4.0K\n");
    }

    #[test]
    fn stdin_without_a_final_delimiter_still_converts() {
        let o = go(&["--to=si"], b"1000\n2000");
        assert_eq!(s(&o), "1.0K\n2.0K");
    }

    #[test]
    fn padding_both_ways_and_auto() {
        let o = go(&["--to=si", "--padding=8", "1000"], b"");
        assert_eq!(s(&o), "    1.0K\n");
        let o = go(&["--to=si", "--padding=-8", "1000"], b"");
        assert_eq!(s(&o), "1.0K    \n");
        // The auto padding is measured from the input text (numfmt.c:1288).
        let o = go(&["--from=si"], b"   1K\n");
        assert_eq!(s(&o), " 1000\n");
        let o = go(&["--from=auto"], b"1Ki 2M 3G\n");
        assert_eq!(s(&o), "1024 2M 3G\n");
        // A wide padding streams its fill: the width is the argument, not the
        // record.
        let o = go(&["--to=si", "--padding=100000", "1"], b"");
        assert_eq!(s(&o).len(), 100000 + 1);
    }

    #[test]
    fn auto_padding_width_is_the_field_text() {
        // numfmt.c:1288: the auto-padding width is the field's whole strlen,
        // leading blanks included (job 242, the G9 timeout artifact shape).
        let o = go(&["5"], b"");
        assert_eq!(s(&o), "5\n"); // first field, no leading blank: width 0
        let o = go(&["\t\t5"], b"");
        assert_eq!(s(&o), "  5\n"); // width = strlen("\t\t5") = 3
        let o = go(&["\t\t\t5"], b"");
        assert_eq!(s(&o), "   5\n");
        // Without --field only field 1 converts (include_field, numfmt.c:1336);
        // the fields after it pass through verbatim behind the single-space
        // separator (numfmt.c:1409) — the fuzz input that looked like a hang of
        // huge automatic padding was exactly this, and it never padded past the
        // first field's own text.
        let o = go(&["\t\t5\t\t\t7"], b"");
        assert_eq!(s(&o), "  5 \t\t7\n");
        // With --field selecting field 2, that field's own text (blank prefix
        // included) sets the width instead.
        let o = go(&["--field=2", "5\t\t\t7"], b"");
        assert_eq!(s(&o), "5   7\n");
    }

    #[test]
    fn suffix_joins_before_padding() {
        let o = go(&["--to=si", "--suffix=x", "1000"], b"");
        assert_eq!(s(&o), "1.0Kx\n");
        let o = go(&["--to=si", "--padding=6", "--suffix=x", "1000"], b"");
        assert_eq!(s(&o), " 1.0Kx\n");
    }

    #[test]
    fn delimiter_fields_and_ranges() {
        let o = go(&["-d,", "--to=si"], b"1234,56\n");
        assert_eq!(s(&o), "1.3K,56\n");
        let o = go(&["--field=2", "--to=si"], b"1000 2000 3000\n");
        assert_eq!(s(&o), "1000 2.0K 3000\n");
        let o = go(&["--field=1,3", "--to=si"], b"1000 2000 3000\n");
        assert_eq!(s(&o), "1.0K 2000 3.0K\n");
        let o = go(&["--field=2-", "--to=si"], b"1000 2000 3000\n");
        assert_eq!(s(&o), "1000 2.0K 3.0K\n");
        // An invalid field passes through as it was read (--invalid=fail);
        // with the default (abort) the record stops at the bad field.
        let o = go(
            &["--field=2", "--from=auto", "--to=si", "--invalid=fail"],
            b"1K x 3K\n",
        );
        assert_eq!(o.code, 2);
        assert_eq!(s(&o), "1K x 3K\n");
        let o = go(&["--field=2", "--from=auto", "--to=si"], b"1K x 3K\n");
        assert_eq!(o.code, 2);
        assert_eq!(s(&o), "1K ");
    }

    #[test]
    fn field_scanner_counts_newline_as_a_separator() {
        // GNU's field_sep is isblank || '\n' (system.h:163), so a record split
        // by the delimiter is also a record split by newlines.
        let o = go(&["-d", "\n", "--to=si"], b"1000\n");
        assert_eq!(s(&o), "1.0K\n");
    }

    #[test]
    fn invalid_modes() {
        // abort: stop at the first bad record.
        let o = go(&["--to=si", "--invalid=abort"], b"1000\nfoo\n3000\n");
        assert_eq!(o.code, 2);
        assert_eq!(s(&o), "1.0K\n");
        assert!(String::from_utf8_lossy(&o.stderr).contains("invalid number"));
        // fail: keep going, exit 2 at the end.
        let o = go(&["--to=si", "--invalid=fail"], b"1000\nfoo\n3000\n");
        assert_eq!(o.code, 2);
        assert_eq!(s(&o), "1.0K\nfoo\n3.0K\n");
        // warn: the same output, exit 0.
        let o = go(&["--to=si", "--invalid=warn"], b"foo\n");
        assert_eq!(o.code, 0);
        assert_eq!(s(&o), "foo\n");
        // ignore: nothing is said, nothing fails.
        let o = go(&["--to=si", "--invalid=ignore"], b"foo\n");
        assert_eq!(o.code, 0);
        assert!(o.stderr.is_empty());
    }

    #[test]
    fn debug_warnings() {
        let o = go(&["--debug", "4096"], b"");
        assert!(String::from_utf8_lossy(&o.stderr).contains("no conversion option specified"));
        let o = go(&["--debug", "--header", "--to=iec", "4096"], b"");
        assert!(
            String::from_utf8_lossy(&o.stderr).contains("--header ignored with command-line input")
        );
        let o = go(&["--debug", "--invalid=warn", "--to=si"], b"foo\n");
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stderr)
                .contains("failed to convert some of the input numbers")
        );
    }

    #[test]
    fn header_lines_pass_through_unconverted() {
        let o = go(&["--header=1", "--to=si"], b"size\n2000\n");
        assert_eq!(s(&o), "size\n2.0K\n");
        let o = go(&["--header=2", "--to=si"], b"a\nb\n2000\n");
        assert_eq!(s(&o), "a\nb\n2.0K\n");
        // More header lines than the input has is fine.
        let o = go(&["--header=9", "--to=si"], b"only\n");
        assert_eq!(s(&o), "only\n");
    }

    #[test]
    fn zero_terminated_records() {
        let mut input = b"1000\0".to_vec();
        input.extend_from_slice(b"2000");
        let o = go(&["-z", "--to=si"], &input);
        let mut want = b"1.0K\0".to_vec();
        want.extend_from_slice(b"2.0K");
        assert_eq!(o.stdout, want);
    }

    #[test]
    fn nul_bytes_end_a_record() {
        // Input lines are C strings (numfmt.c): the tail after a NUL is not read.
        let mut input = b"1000\0".to_vec();
        input.extend_from_slice(b"junk\n");
        let o = go(&["--to=si"], &input);
        assert_eq!(s(&o), "1.0K\n");
        let o = go(&["--to=si"], b"1000\0");
        assert_eq!(s(&o), "1.0K");
    }

    #[test]
    fn format_strings() {
        let o = go(&["--to=iec", "--format=%.5f", "1500"], b"");
        assert_eq!(s(&o), "1.46500K\n");
        let o = go(&["--from=none", "--format=%018.2f", "--", "-9869647"], b"");
        assert_eq!(s(&o), "-00000009869647.00\n");
        // A precision the value cannot be printed with fails the record.
        let o = go(&["--format=%.40f", "0"], b"");
        assert_eq!(o.code, 2);
        assert!(String::from_utf8_lossy(&o.stderr).contains("too large to be printed"));
    }

    #[test]
    fn long_records_are_read_in_linear_time() {
        // The reader keeps a search cursor, so a line wider than one buffer is
        // found in the bytes appended since, not rescanned from the start.
        let mut input = vec![b'1'; 300_000];
        input.extend_from_slice(b"\n");
        let o = go(&["--to=si", "--invalid=ignore"], &input);
        assert_eq!(o.code, 0);
        assert_eq!(s(&o).len(), input.len());
    }

    #[test]
    fn invalid_options_and_units_report_the_reference_lines() {
        let o = go(&["--from=si", "12.K"], b"");
        assert_eq!(o.code, 2);
        assert!(String::from_utf8_lossy(&o.stderr).contains("invalid number"));
        let o = go(&["--from=iec-i", "1024"], b"");
        assert!(String::from_utf8_lossy(&o.stderr).contains("missing 'i' suffix"));
        let o = go(&["--to=si", "..1"], b"");
        assert!(String::from_utf8_lossy(&o.stderr).contains("invalid suffix"));
    }
}
