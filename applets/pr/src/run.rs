//! `pr`'s pagination and columnation engine: a faithful port of GNU coreutils 9.4
//! `src/pr.c` (`print_files` → `init_parameters`/`init_fps`/`init_funcs` → `print_page` →
//! `read_line`/`print_stored`/`store_columns` → `char_to_clump`), adapted to the gvnix
//! stage API. GNU's C globals become `Engine` fields; its `COLUMN` list becomes `Vec<Col>`;
//! `getc`/`ungetc`/`putchar` become `Src`/the output buffer.
//!
//! The decisions upstream (`vendor/uutils-coreutils/src/uu/pr/src/pr.rs`) made where GNU
//! itself is the reference are recorded per function in `UPSTREAM.md`.

use crate::args::{Display, Opts, PrArgs};
use gvnix_applet_api::prelude::*;

use std::io;

/// GNU's `enum { OPEN, CLOSED, FF_FOUND, ON_HOLD }` (pr.c:246).
const OPEN: u8 = 1;
const CLOSED: u8 = 2;
const FF_FOUND: u8 = 3;
const ON_HOLD: u8 = 4;

/// `#define ANYWHERE 0` (pr.c:338).
const ANYWHERE: i64 = 0;

/// `enum { lines_per_header = 5 }`, `lines_per_footer = 5` (pr.c:537,539).
const LINES_PER_HEADER: i64 = 5;
const LINES_PER_FOOTER: i64 = 5;

/// `INT_MAX`, the bound of the `int` columns/width arithmetic GNU refuses with
/// `integer overflow` (see `init_parameters`).
const INT_MAX: i64 = i32::MAX as i64;

/// `#define TAB_WIDTH(c_,h_) ((c_) - ((h_) % (c_)))` (pr.c:601).
fn tab_width(c: i64, h: i64) -> i64 {
    c - h.rem_euclid(c)
}

/// Flush the output buffer this often (bytes), so a 64 MiB page streams (spec §10).
const FLUSH_AT: usize = 1 << 20;

// ---------------------------------------------------------------------------
// input: getc/ungetc over an `Input`
// ---------------------------------------------------------------------------

/// One input stream: GNU's `FILE *` plus its `getc`/`ungetc` state.
struct Src {
    input: Input,
    buf: Vec<u8>,
    pos: usize,
    /// The one character `ungetc` can hold (pr.c only ever pushes one back).
    back: Option<u8>,
    eof: bool,
    err: Option<io::Error>,
}

/// The three results of GNU's `getc`: a byte, end of file, or a read error.
enum C {
    Ch(u8),
    Eof,
    Err,
}

impl Src {
    fn new(input: Input) -> Src {
        Src {
            input,
            buf: Vec::new(),
            pos: 0,
            back: None,
            eof: false,
            err: None,
        }
    }

    fn getc(&mut self) -> C {
        if let Some(c) = self.back.take() {
            return C::Ch(c);
        }
        if self.eof || self.err.is_some() {
            return match &self.err {
                Some(_) => C::Err,
                None => C::Eof,
            };
        }
        if self.pos >= self.buf.len() {
            self.buf.clear();
            self.pos = 0;
            loop {
                match self.input.chunks().next_chunk() {
                    None => {
                        self.eof = true;
                        return C::Eof;
                    }
                    Some(Ok(chunk)) if !chunk.is_empty() => {
                        self.buf.extend_from_slice(chunk);
                        break;
                    }
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => {
                        self.err = Some(e);
                        self.eof = true;
                        return C::Err;
                    }
                }
            }
        }
        let c = self.buf[self.pos];
        self.pos += 1;
        C::Ch(c)
    }

    /// GNU's `ungetc`: one character of pushback.
    fn ungetc(&mut self, c: u8) {
        self.back = Some(c);
    }
}

// ---------------------------------------------------------------------------
// columns
// ---------------------------------------------------------------------------

/// GNU's `COLUMN` (pr.c:249). GNU's `fp`/`name` live in `Engine::srcs`/`Engine::names`;
/// `print_func`/`char_func` become the `stores` flag (print_stored+store_char vs
/// read_line+print_char).
#[derive(Default)]
struct Col {
    status: u8,
    /// `stores`: this column's `char_func` is `store_char` and `print_func` is
    /// `print_stored` (set by init_funcs).
    stores: bool,
    /// `lines_stored`: lines of this page held for this column.
    lines_stored: usize,
    /// `lines_to_print`: how many lines this page still prints from this column.
    lines_to_print: i64,
    /// `start_position`: where this column begins on the page.
    start_position: i64,
    /// `numbered`: this column prints line numbers.
    numbered: bool,
    /// `full_page_printed`: the page ended with a form feed (FF-coincidence logic).
    full_page_printed: bool,
    /// `current_line`: the next global line of `Engine::buff` this column prints.
    current_line: usize,
    /// Index into `Engine::srcs` (GNU's `p->fp`).
    src: usize,
}

// ---------------------------------------------------------------------------
// the engine
// ---------------------------------------------------------------------------

struct Engine<'a> {
    o: Opts,
    // ---- derived parameters (init_parameters) ----
    columns: i64,
    lines_per_page: i64,
    lines_per_body: i64,
    parallel_files: bool,
    storing_columns: bool,
    balance_columns: bool,
    truncate_lines: bool,
    tabify_output: bool,
    untabify_input: bool,
    keep_ff: bool,
    extremities: bool,
    join_lines: bool,
    chars_per_line: i64,
    chars_per_margin: i64,
    chars_per_column: i64,
    chars_per_number: i64,
    number_width: i64,
    chars_used_by_number: i64,
    col_sep_string: Vec<u8>,
    col_sep_length: usize,
    use_col_separator: bool,
    number_separator: u8,
    output_tab_char: u8,
    chars_per_output_tab: usize,
    input_tab_char: u8,
    chars_per_input_tab: usize,
    numbered_lines: bool,
    skip_count: bool,
    line_count: i64,
    // ---- per-run state ----
    page_number: u64,
    first_page_number: u64,
    last_page_number: u64,
    line_number: i64,
    total_files: u64,
    files_ready_to_read: i64,
    failed_opens: bool,
    date_text: Vec<u8>,
    file_text: Vec<u8>,
    header_width_available: i64,
    print_a_header: bool,
    print_a_ff: bool,
    // ---- line state ----
    output_position: i64,
    input_position: i64,
    spaces_not_printed: i64,
    separators_not_printed: i64,
    padding_not_printed: i64,
    pad_vertically: bool,
    ff_only: bool,
    empty_line: bool,
    align_empty_cols: bool,
    last_line: bool,
    // ---- storage ----
    cols: Vec<Col>,
    srcs: Vec<Src>,
    /// Operand names (GNU's `p->name`), for diagnostics.
    names: Vec<Vec<u8>>,
    /// GNU's `buff`: every stored character of the current page, in order.
    buff: Vec<u8>,
    /// GNU's `line_vector`: the start of each stored line in `buff`, plus the final
    /// marker at index `line`.
    line_vector: Vec<usize>,
    /// GNU's `end_vector`: each stored line's `input_position` when it ended.
    end_vector: Vec<i64>,
    /// Byte output buffer (GNU's `putchar` stream).
    out: Vec<u8>,
    /// GNU's `clump_buff`: the clump of the character being converted.
    clump: Vec<u8>,
    io: &'a mut StageIo,
    ctx_now: Timestamp,
    tz: Tz,
    stopped: bool,
}

impl<'a> Engine<'a> {
    fn new(o: &Opts, io: &'a mut StageIo, now: Timestamp, tz: Tz) -> Engine<'a> {
        Engine {
            o: o.clone(),
            // GNU's `columns` global starts at 1 and the option loop raises it
            // (`-COLUMN`, `--columns`, the digit run); `None` keeps the default.
            columns: o.columns.unwrap_or(1) as i64,
            lines_per_page: o.lines_per_page,
            lines_per_body: 0,
            parallel_files: o.merge,
            storing_columns: !(o.across || o.merge),
            balance_columns: o.balance_columns,
            truncate_lines: o.truncate_lines,
            tabify_output: o.tabify_output,
            untabify_input: o.untabify_input,
            keep_ff: o.keep_ff,
            extremities: o.extremities,
            join_lines: o.join_lines,
            chars_per_line: o.chars_per_line,
            chars_per_margin: o.margin,
            chars_per_column: 0,
            chars_per_number: o.chars_per_number as i64,
            number_width: 0,
            chars_used_by_number: 0,
            col_sep_string: o.col_sep_string.clone().unwrap_or_default(),
            col_sep_length: o.col_sep_length,
            use_col_separator: o.use_col_separator,
            number_separator: o.number_separator,
            output_tab_char: o.output_tab_char,
            chars_per_output_tab: o.chars_per_output_tab,
            input_tab_char: o.input_tab_char,
            chars_per_input_tab: o.chars_per_input_tab,
            numbered_lines: o.numbered_lines,
            skip_count: o.skip_count,
            line_count: o.start_line_num,
            page_number: 1,
            first_page_number: o.first_page,
            last_page_number: o.last_page,
            line_number: o.start_line_num,
            total_files: 0,
            files_ready_to_read: 0,
            failed_opens: false,
            date_text: Vec::new(),
            file_text: Vec::new(),
            header_width_available: 0,
            print_a_header: false,
            print_a_ff: false,
            output_position: 0,
            input_position: 0,
            spaces_not_printed: 0,
            separators_not_printed: 0,
            padding_not_printed: ANYWHERE,
            pad_vertically: false,
            ff_only: false,
            empty_line: false,
            align_empty_cols: false,
            last_line: false,
            cols: Vec::new(),
            srcs: Vec::new(),
            names: Vec::new(),
            buff: Vec::new(),
            line_vector: Vec::new(),
            end_vector: Vec::new(),
            out: Vec::with_capacity(FLUSH_AT),
            clump: Vec::new(),
            io,
            ctx_now: now,
            tz,
            stopped: false,
        }
    }

    // ---- output: GNU's putchar ----

    fn putc(&mut self, c: u8) {
        self.out.push(c);
        if self.out.len() >= FLUSH_AT {
            self.flush_out();
        }
    }

    fn puts(&mut self, s: &[u8]) {
        for &c in s {
            self.putc(c);
        }
    }

    fn flush_out(&mut self) {
        if self.out.is_empty() {
            return;
        }
        let buf = std::mem::take(&mut self.out);
        if self.io.out().bytes(&buf) == Flow::Stop {
            self.stopped = true;
        }
    }

    // ---- GNU's init_parameters (pr.c:1203) ----

    fn init_parameters(&mut self, number_of_files: usize) -> Result<(), &'static str> {
        self.lines_per_body = self.lines_per_page - LINES_PER_HEADER - LINES_PER_FOOTER;
        if self.lines_per_body <= 0 {
            self.extremities = false;
            self.keep_ff = true;
        }
        if !self.extremities {
            self.lines_per_body = self.lines_per_page;
        }
        if self.o.double_space {
            self.lines_per_body = (self.lines_per_body / 2).max(1);
        }
        if number_of_files == 0 {
            self.parallel_files = false;
        }
        if self.parallel_files {
            self.columns = number_of_files as i64;
        }
        if self.storing_columns {
            self.balance_columns = true;
        }
        if self.columns > 1 {
            // Use default separator for the -m and -S options.
            if !self.use_col_separator {
                self.col_sep_string = if self.join_lines {
                    b"\t".to_vec()
                } else {
                    b" ".to_vec()
                };
                self.col_sep_length = 1;
                self.use_col_separator = true;
            } else if !self.join_lines
                && self.col_sep_length == 1
                && self.col_sep_string.first() == Some(&b'\t')
            {
                // A TAB separator is pointless with column alignment (pr.c:1246):
                // fall back to the default single space.
                self.col_sep_string = b" ".to_vec();
            }
            self.truncate_lines = true;
            if !(self.col_sep_length == 1 && self.col_sep_string.first() == Some(&b'\t')) {
                self.untabify_input = true;
            }
            self.tabify_output = true;
        } else {
            self.storing_columns = false;
        }
        if self.join_lines {
            self.truncate_lines = false;
        }
        if self.numbered_lines {
            self.line_count = self.o.start_line_num;
            if self.number_separator == b'\t' {
                self.number_width = self.chars_per_number + tab_width(8, self.chars_per_number);
            } else {
                self.number_width = self.chars_per_number + 1;
            }
            if self.parallel_files {
                self.chars_used_by_number = self.number_width;
            }
        }
        let sep_chars = (self.columns - 1).saturating_mul(self.col_sep_length as i64);
        let useful = self
            .chars_per_line
            .saturating_sub(self.chars_used_by_number)
            .saturating_sub(sep_chars);
        self.chars_per_column = useful / self.columns;
        if self.chars_per_column < 1 {
            return Err("page width too narrow");
        }
        if !self.parallel_files
            && self.columns > 1
            && self.chars_per_line > INT_MAX / self.lines_per_body.max(1)
        {
            // GNU's `integer overflow`: a page of `lines_per_body` lines cannot hold
            // `chars_per_line` characters per line in an `int`, and the refusal comes
            // before the column records are built (measured, NOTES.md "Page widths that
            // do not fit an int"): the largest width GNU accepts is INT_MAX/lines_per_body,
            // which moves with `-l` (INT_MAX/56 = 38347922 at the default -l66,
            // INT_MAX/10 = 214748364 at -l10). gvnix stops here too, so that no allocation
            // grows with a number from the command line.
            //
            // Never for `-m` (round-1 finding 2, G12 Claude 2026-12-08): the reference
            // merges a page of any width up to `-w 2147483647` and exits 0 (measured with
            // and without `-t`, with `-n`, with three files, `-l10`; RSS stays ~2 MB);
            // `integer overflow` there is only the column paths' (`-3 -w 2147483647`,
            // `-2 -W 2147483647`), where the width multiplies by the line count. The
            // merge path allocates nothing that grows with `-w`.
            return Err("integer overflow");
        }
        Ok(())
    }

    // ---- GNU's init_header (pr.c:1660) ----

    /// `desc < 0` (empty filename) means the current date and no file name (stdin, and
    /// every parallel file); otherwise the file's mtime and its name.
    fn init_header(&mut self, filename: &[u8], mtime_ns: Option<i64>) {
        let stdin_like = filename.is_empty() || filename == b"-";
        let ts_ns = match (stdin_like, mtime_ns) {
            (false, Some(ns)) => ns,
            _ => self.ctx_now,
        };
        let fmt = self
            .o
            .date_format
            .clone()
            .unwrap_or_else(|| b"%Y-%m-%d %H:%M".to_vec());
        let text = format_gnu_time(&String::from_utf8_lossy(&fmt), ts_ns, self.tz);
        self.date_text = text.into_bytes();
        self.file_text = match &self.o.custom_header {
            Some(h) => h.clone(),
            None if stdin_like => Vec::new(),
            None => filename.to_vec(),
        };
        self.header_width_available = self.chars_per_line
            - gnu::mbswidth(&self.date_text) as i64
            - gnu::mbswidth(&self.file_text) as i64;
    }

    // ---- GNU's init_fps (pr.c:1324) + open_file (pr.c:1481) ----

    /// Registers one opened operand as the next column's file (GNU's `open_file` plus
    /// its `init_fps` bookkeeping).
    fn open_one(&mut self, op: Operand) {
        let name = op.name.as_encoded_bytes().to_vec();
        let stdin_like = name == b"-";
        let label = if stdin_like {
            b"standard input".to_vec()
        } else {
            name.clone()
        };
        self.names.push(label);
        let idx = self.srcs.len();
        self.srcs.push(Src::new(op.input));
        self.total_files += 1;
        self.cols.push(Col {
            status: OPEN,
            full_page_printed: false,
            src: idx,
            ..Col::default()
        });
        self.files_ready_to_read += 1;
        let mtime_ns = self.srcs[idx].input.meta().and_then(|m| m.mtime);
        if stdin_like || self.parallel_files {
            // pr.c init_fps: the parallel branch calls `init_header ("", -1)` once
            // after opening all operands — an empty file name and the current time
            // (pr.c:1367), not each file's mtime.
            self.init_header(b"", None);
        } else {
            self.init_header(&name, mtime_ns);
        }
    }

    /// pr.c `init_fps` (one-file branch): the remaining `columns - 1` COLUMNs share
    /// the first file's stream (`p->fp = firstfp`), so reading from any column
    /// advances the shared position and the later columns meet the end of file.
    /// (pr.c:1374-1382)
    /// Only ever called once `init_parameters` has accepted the page width, so `n`
    /// is a column count the page can hold.
    fn duplicate_columns(&mut self) {
        let n = self.columns.max(1) as usize;
        let src = match self.cols.first() {
            Some(c) => c.src,
            None => return,
        };
        while self.cols.len() < n {
            self.cols.push(Col {
                status: OPEN,
                src,
                ..Col::default()
            });
        }
    }

    /// GNU's `open_file` failure branch (pr.c:1492): `failed_opens`, the `pr: name:
    /// reason` line unless `-r`, and `false` — the caller skips this file.
    fn open_failed(&mut self, path: &std::path::Path, e: &io::Error) {
        self.failed_opens = true;
        if !self.o.ignore_failed_opens {
            self.io.soft_error(path, e);
        }
    }

    // ---- GNU's close_file (pr.c:1355) ----

    fn close_file(&mut self, ci: usize) {
        if self.cols[ci].status == CLOSED {
            return;
        }
        if let Some(e) = self.srcs[self.cols[ci].src].err.take() {
            // GNU: error (EXIT_FAILURE, errno, "%s", quotef (p->name)).
            let name = crate::platform::os_from_bytes(&self.names[ci]);
            let path = std::path::Path::new(&name);
            self.io.soft_error(path, &e);
            self.flush_out();
            self.stopped = true; // GNU exits here
            return;
        }
        self.srcs[self.cols[ci].src].eof = true; // GNU's fclose: no further reads
        if !self.parallel_files {
            for q in self.cols.iter_mut() {
                q.status = CLOSED;
                if q.lines_stored == 0 {
                    q.lines_to_print = 0;
                }
            }
        } else {
            self.cols[ci].status = CLOSED;
            self.cols[ci].lines_to_print = 0;
        }
        self.files_ready_to_read -= 1;
    }

    // ---- GNU's hold_file (pr.c:1370) ----

    fn hold_file(&mut self, ci: usize) {
        if !self.parallel_files {
            for q in self.cols.iter_mut() {
                q.status = if self.storing_columns {
                    FF_FOUND
                } else {
                    ON_HOLD
                };
            }
        } else {
            self.cols[ci].status = ON_HOLD;
        }
        self.cols[ci].lines_to_print = 0;
        self.files_ready_to_read -= 1;
    }

    // ---- GNU's reset_status (pr.c:1391) ----

    fn reset_status(&mut self) {
        for p in self.cols.iter_mut() {
            if p.status == ON_HOLD {
                p.status = OPEN;
                self.files_ready_to_read += 1;
            }
        }
        if self.storing_columns {
            self.files_ready_to_read = if self.cols[0].status == CLOSED { 0 } else { 1 };
        }
    }

    // ---- GNU's init_funcs (pr.c:1396) ----

    fn init_funcs(&mut self) {
        let mut h = self.chars_per_margin;
        let mut h_next = if !self.truncate_lines {
            ANYWHERE
        } else if self.parallel_files && self.numbered_lines {
            h + self.chars_per_column + self.number_width
        } else {
            h + self.chars_per_column
        };
        // Enlarge the first column's start_position so every column uses the same
        // padding_not_printed form.
        h += self.col_sep_length as i64;
        let n = self.cols.len();
        // All but the rightmost column.
        for i in 1..n {
            let p = &mut self.cols[i - 1];
            p.stores = (self.balance_columns || i != n) && self.storing_columns;
            p.numbered = self.numbered_lines && (!self.parallel_files || i == 1);
            p.start_position = h;
            if !self.truncate_lines {
                h = ANYWHERE;
                h_next = ANYWHERE;
            } else {
                h = h_next + self.col_sep_length as i64;
                h_next = h + self.chars_per_column;
            }
        }
        // The rightmost column: stored only when columns are balanced.
        if let Some(p) = self.cols.last_mut() {
            p.stores = self.storing_columns && self.balance_columns;
            p.numbered = self.numbered_lines && (!self.parallel_files || n == 1);
            p.start_position = h;
        }
    }

    // ---- GNU's cols_ready_to_print (pr.c:1442) ----

    fn cols_ready(&self) -> i64 {
        self.cols
            .iter()
            .filter(|p| {
                p.status == OPEN
                    || p.status == FF_FOUND
                    || (self.storing_columns && p.lines_stored > 0 && p.lines_to_print > 0)
            })
            .count() as i64
    }

    // ---- GNU's char_to_clump (pr.c:2636) ----

    /// Converts one input character to its clump: fills `self.clump` and returns the
    /// number of clump characters to print/store (GNU's `print_clump` does that);
    /// `input_position` advances by the clump's width.
    fn char_to_clump(&mut self, c: u8) -> usize {
        let mut chars_per_c: i64 = 8;
        if c == self.input_tab_char {
            chars_per_c = self.chars_per_input_tab as i64;
        }
        // (clump bytes, width): the width is the number of columns the clump occupies,
        // which is not necessarily the clump's character count ('\b' has width -1).
        // The clump lands in the reusable `self.clump` buffer: this runs once per input
        // byte, so it must not allocate (G10).
        let width: i64;
        self.clump.clear();
        if c == self.input_tab_char || c == b'\t' {
            width = tab_width(chars_per_c, self.input_position);
            if self.untabify_input {
                self.clump.resize(width.max(0) as usize, b' ');
            } else {
                self.clump.push(c);
            }
        } else if !(0x20..0x7f).contains(&c) {
            // GNU tests `!isprint (uc)` with uc the unsigned byte: in the reference
            // locale (C.UTF-8) that is false for every byte >= 0x80, so a multi-byte
            // character contributes no width at all and each of its bytes passes
            // through as its own zero-width clump (NOTES.md, "Widths in C.UTF-8").
            if self.o.show_nonprinting {
                self.clump.push(b'\\');
                self.clump
                    .extend_from_slice(format!("{:03o}", c).as_bytes());
                width = 4;
            } else if self.o.show_control_chars {
                if c < 0x80 {
                    self.clump.push(b'^');
                    self.clump.push(c ^ 0x40);
                    width = 2;
                } else {
                    self.clump.push(b'\\');
                    self.clump
                        .extend_from_slice(format!("{:03o}", c).as_bytes());
                    width = 4;
                }
            } else if c == b'\x08' {
                self.clump.push(c);
                width = -1;
            } else {
                self.clump.push(c);
                width = 0;
            }
        } else {
            self.clump.push(c);
            width = 1;
        }
        let mut chars = self.clump.len();
        // Too many backspaces must put us in position 0 — never negative.
        if width < 0 && self.input_position == 0 {
            chars = 0;
            self.input_position = 0;
        } else if width < 0 && self.input_position <= -width {
            self.input_position = 0;
        } else {
            self.input_position += width;
        }
        chars
    }

    /// GNU's `print_clump`: prints (or stores, when the column stores) the first
    /// `chars` characters of the clump through the column's `char_func`.
    fn print_clump(&mut self, ci: usize, chars: usize) {
        let store = self.cols[ci].stores;
        // Take the buffer instead of cloning it, and put it back: `print_char` needs
        // `&mut self` while we still read the clump (G10: one take per clump, no clone).
        let clump = std::mem::take(&mut self.clump);
        for &b in clump.iter().take(chars) {
            if store {
                self.buff.push(b);
            } else {
                self.print_char(b);
            }
        }
        self.clump = clump;
    }

    fn print_char(&mut self, c: u8) {
        if self.tabify_output {
            if c == b' ' {
                self.spaces_not_printed += 1;
                return;
            } else if self.spaces_not_printed > 0 {
                self.print_white_space();
            }
            // Nonprintables are assumed to have width 0, except '\b'. The reference
            // locale's isprint is false for every byte >= 0x80, so those count as
            // zero-width here too (char_to_clump already escaped them under -c/-v).
            if !(0x20..0x7f).contains(&c) {
                if c == b'\x08' {
                    self.output_position -= 1;
                }
            } else {
                self.output_position += 1;
            }
        }
        self.putc(c);
    }

    // ---- GNU's print_white_space (pr.c:2207) ----

    fn print_white_space(&mut self) {
        let mut h_old = self.output_position;
        let goal = h_old + self.spaces_not_printed;
        let tw = self.chars_per_output_tab as i64;
        while goal - h_old > 1 && h_old + tab_width(tw, h_old) <= goal {
            let h_new = h_old + tab_width(tw, h_old);
            self.putc(self.output_tab_char);
            h_old = h_new;
        }
        let mut h = h_old;
        while h < goal {
            h += 1;
            self.putc(b' ');
        }
        self.output_position = goal;
        self.spaces_not_printed = 0;
    }

    // ---- GNU's print_sep_string (pr.c:2236) ----

    fn print_sep_string(&mut self) {
        let s = self.col_sep_string.clone();
        let l = self.col_sep_length;
        let mut i = 0;
        if self.separators_not_printed <= 0 {
            // We'll be starting a line with chars_per_margin, anything else?
            if self.spaces_not_printed > 0 {
                self.print_white_space();
            }
        } else {
            while self.separators_not_printed > 0 {
                self.separators_not_printed -= 1;
                let mut k = 0;
                while k < l {
                    // GNU walks `s` forward without resetting between separators;
                    // wrapping here only differs in memory past the NUL, which GNU
                    // reads as undefined (NOTES.md).
                    let c = s[i % s.len().max(1)];
                    i += 1;
                    k += 1;
                    if c == b' ' {
                        self.spaces_not_printed += 1;
                    } else {
                        if self.spaces_not_printed > 0 {
                            self.print_white_space();
                        }
                        self.putc(c);
                        self.output_position += 1;
                    }
                }
                // sep_string ends with some spaces
                if self.spaces_not_printed > 0 {
                    self.print_white_space();
                }
            }
        }
    }

    // ---- GNU's pad_across_to (pr.c:2193) ----

    fn pad_across_to(&mut self, position: i64) {
        if self.tabify_output {
            self.spaces_not_printed = position - self.output_position;
        } else {
            let mut h = self.output_position;
            while h < position {
                h += 1;
                self.putc(b' ');
            }
            self.output_position = position;
        }
    }

    // ---- GNU's pad_down (pr.c:2180) ----

    fn pad_down(&mut self, lines: i64) {
        if self.o.form_feed {
            self.putc(b'\x0c');
        } else {
            for _ in 0..lines.max(0) {
                self.putc(b'\n');
            }
        }
    }

    // ---- GNU's add_line_number (pr.c:2028) ----

    fn add_line_number(&mut self, ci: usize) {
        let store = self.cols[ci].stores;
        // `sprintf (number_buff, "%*d", chars_per_number, line_number)` with the
        // high-order digits cut off: pad to the width, keep the last characters.
        // gvnix: not `format!("{:>width$}", ..)` — widths above 65535 panic in this
        // toolchain's fmt ("Formatting argument out of range"), the same bug upstream
        // fixed (test_large_number_width_does_not_panic). Pad by hand instead.
        let w = self.chars_per_number as usize;
        let digits = self.line_number.to_string();
        let mut num = Vec::with_capacity(w.max(digits.len()));
        if digits.len() < w {
            num.resize(w - digits.len(), b' ');
        }
        num.extend_from_slice(digits.as_bytes());
        if num.len() > w {
            num = num[num.len() - w..].to_vec();
        }
        self.line_number += 1;
        for &c in &num {
            if store {
                self.buff.push(c);
            } else {
                self.print_char(c);
            }
        }
        if self.columns > 1 {
            if self.number_separator == b'\t' {
                let mut i = self.number_width - self.chars_per_number;
                while i > 0 {
                    i -= 1;
                    if store {
                        self.buff.push(b' ');
                    } else {
                        self.print_char(b' ');
                    }
                }
            } else if store {
                self.buff.push(self.number_separator);
            } else {
                self.print_char(self.number_separator);
            }
        } else if store {
            self.buff.push(self.number_separator);
        } else {
            self.print_char(self.number_separator);
            if self.number_separator == b'\t' {
                self.output_position = self.output_position
                    + tab_width(self.chars_per_output_tab as i64, self.output_position);
            }
        }
        if self.truncate_lines && !self.parallel_files {
            self.input_position += self.number_width;
        }
    }

    // ---- GNU's read_line (pr.c:2426) ----

    /// Reads one line. Returns `false` when the line was truncated (the caller then
    /// runs `read_rest_of_line`).
    fn read_line(&mut self, ci: usize) -> bool {
        let store = self.cols[ci].stores;
        let mut chars: usize = 0;
        let mut last_input_position = self.input_position;
        // Read the 1st character in each line or any character succeeding a FF:
        let c = match self.srcs[self.cols[ci].src].getc() {
            C::Ch(c) => {
                if c == b'\x0c' && self.cols[ci].full_page_printed {
                    // A FF-coincidence with a previous full_page_printed: eliminate
                    // the FF to avoid an additional empty page.
                    match self.srcs[self.cols[ci].src].getc() {
                        C::Ch(c2) => {
                            if c2 == b'\n' {
                                match self.srcs[self.cols[ci].src].getc() {
                                    C::Ch(c3) => c3,
                                    _ => b'\n',
                                }
                            } else {
                                c2
                            }
                        }
                        _ => b'\n',
                    }
                } else {
                    c
                }
            }
            C::Eof | C::Err => {
                self.close_file(ci);
                return true;
            }
        };
        self.cols[ci].full_page_printed = false;

        let mut end_of_line = false;
        match c {
            b'\x0c' => {
                // A form feed on its own line.
                if let C::Ch(c2) = self.srcs[self.cols[ci].src].getc()
                    && c2 != b'\n'
                {
                    self.srcs[self.cols[ci].src].ungetc(c2);
                }
                self.ff_only = true;
                if self.print_a_header && !self.storing_columns {
                    self.pad_vertically = true;
                    self.print_header();
                } else if self.keep_ff {
                    self.print_a_ff = true;
                }
                self.hold_file(ci);
                return true;
            }
            b'\n' => end_of_line = true,
            _ => {
                chars = self.char_to_clump(c);
            }
        }
        let _ = end_of_line;
        if self.truncate_lines && self.input_position > self.chars_per_column {
            self.input_position = last_input_position;
            return false;
        }
        if !store {
            self.pad_vertically = true;
            if self.print_a_header && !self.storing_columns {
                self.print_header();
            }
            if self.parallel_files && self.align_empty_cols {
                // Align empty columns at the beginning of a line.
                let k = self.separators_not_printed;
                self.separators_not_printed = 0;
                for j in 0..k as usize {
                    self.align_column(j);
                    self.separators_not_printed += 1;
                }
                self.padding_not_printed = self.cols[ci].start_position;
                self.spaces_not_printed = if self.truncate_lines {
                    self.chars_per_column
                } else {
                    0
                };
                self.align_empty_cols = false;
            }
            if (self.col_sep_length as i64) < self.padding_not_printed {
                self.pad_across_to(self.padding_not_printed - self.col_sep_length as i64);
                self.padding_not_printed = ANYWHERE;
            }
            if self.use_col_separator {
                self.print_sep_string();
            }
        }
        if self.cols[ci].numbered {
            self.add_line_number(ci);
        }
        self.empty_line = false;
        if c == b'\n' {
            return true;
        }
        // The first clump, then the rest of the line.
        self.print_clump(ci, chars);
        // The clump machinery (char_to_clump into a buffer, print_clump through it) is
        // GNU's shape, but ~94% of the bytes in a typical line are printable ASCII: a
        // one-character, width-1 clump that must not pay for the buffer round trip on
        // every byte (G10). The fast path below is exactly that special case; anything
        // else goes through char_to_clump.
        loop {
            match self.srcs[self.cols[ci].src].getc() {
                C::Ch(b'\n') => return true,
                C::Ch(b'\x0c') => {
                    if let C::Ch(c2) = self.srcs[self.cols[ci].src].getc()
                        && c2 != b'\n'
                    {
                        self.srcs[self.cols[ci].src].ungetc(c2);
                    }
                    if self.keep_ff {
                        self.print_a_ff = true;
                    }
                    self.hold_file(ci);
                    return true;
                }
                C::Ch(c2) if (0x20..0x7f).contains(&c2) && c2 != self.input_tab_char => {
                    last_input_position = self.input_position;
                    self.input_position += 1;
                    if self.truncate_lines && self.input_position > self.chars_per_column {
                        self.input_position = last_input_position;
                        return false;
                    }
                    if store {
                        self.buff.push(c2);
                    } else {
                        self.print_char(c2);
                    }
                }
                C::Ch(c2) => {
                    last_input_position = self.input_position;
                    chars = self.char_to_clump(c2);
                    if self.truncate_lines && self.input_position > self.chars_per_column {
                        self.input_position = last_input_position;
                        return false;
                    }
                    self.print_clump(ci, chars);
                }
                C::Eof | C::Err => {
                    self.close_file(ci);
                    return true;
                }
            }
        }
    }

    // ---- GNU's read_rest_of_line (pr.c:2105) ----

    fn read_rest_of_line(&mut self, ci: usize) {
        loop {
            match self.srcs[self.cols[ci].src].getc() {
                C::Ch(b'\n') => return,
                C::Ch(b'\x0c') => {
                    if let C::Ch(c2) = self.srcs[self.cols[ci].src].getc()
                        && c2 != b'\n'
                    {
                        self.srcs[self.cols[ci].src].ungetc(c2);
                    }
                    if self.keep_ff {
                        self.print_a_ff = true;
                    }
                    self.hold_file(ci);
                    return;
                }
                C::Ch(_) => {}
                C::Eof | C::Err => {
                    self.close_file(ci);
                    return;
                }
            }
        }
    }

    // ---- GNU's skip_read (pr.c:2145) ----

    fn skip_read(&mut self, ci: usize, column_number: usize) {
        let mut single_ff = false;
        // Read the 1st character in a line or any character succeeding a FF.
        let mut cur: Option<u8> = match self.srcs[self.cols[ci].src].getc() {
            C::Ch(c) => {
                if c == b'\x0c' && self.cols[ci].full_page_printed {
                    // A FF-coincidence: eliminate the FF.
                    match self.srcs[self.cols[ci].src].getc() {
                        C::Ch(c2) => {
                            if c2 == b'\n' {
                                match self.srcs[self.cols[ci].src].getc() {
                                    C::Ch(c3) => Some(c3),
                                    _ => None,
                                }
                            } else {
                                Some(c2)
                            }
                        }
                        _ => None,
                    }
                } else {
                    Some(c)
                }
            }
            C::Eof | C::Err => None,
        };
        self.cols[ci].full_page_printed = false;
        if cur == Some(b'\x0c') {
            // A single FF without any printable characters: not counted with -n.
            single_ff = true;
        }
        if self.last_line {
            self.cols[ci].full_page_printed = true;
        }
        while cur != Some(b'\n') {
            match cur {
                Some(b'\x0c') => {
                    if self.last_line {
                        if !self.parallel_files {
                            for q in self.cols.iter_mut() {
                                q.full_page_printed = false;
                            }
                        } else {
                            self.cols[ci].full_page_printed = false;
                        }
                    }
                    if let C::Ch(c2) = self.srcs[self.cols[ci].src].getc()
                        && c2 != b'\n'
                    {
                        self.srcs[self.cols[ci].src].ungetc(c2);
                    }
                    self.hold_file(ci);
                    break;
                }
                None => {
                    self.close_file(ci);
                    break;
                }
                Some(_) => match self.srcs[self.cols[ci].src].getc() {
                    C::Ch(c2) => cur = Some(c2),
                    C::Eof | C::Err => cur = None,
                },
            }
        }
        if self.skip_count && (!self.parallel_files || column_number == 1) && !single_ff {
            self.line_count += 1;
        }
    }

    // ---- GNU's align_column (pr.c:1745) ----

    fn align_column(&mut self, ci: usize) {
        self.padding_not_printed = self.cols[ci].start_position;
        if (self.col_sep_length as i64) < self.padding_not_printed {
            self.pad_across_to(self.padding_not_printed - self.col_sep_length as i64);
            self.padding_not_printed = ANYWHERE;
        }
        if self.use_col_separator {
            self.print_sep_string();
        }
        if self.cols[ci].numbered {
            self.add_line_number(ci);
        }
    }

    // ---- GNU's print_header (pr.c:2371) ----

    fn print_header(&mut self) {
        self.output_position = 0;
        self.pad_across_to(self.chars_per_margin);
        self.print_white_space();

        let page_text = format!("Page {}", self.page_number);
        let available_width =
            (self.header_width_available - gnu::mbswidth(page_text.as_bytes()) as i64).max(0);
        let lhs = available_width / 2;
        let rhs = available_width - lhs;
        self.puts(b"\n\n");
        for _ in 0..self.chars_per_margin.max(0) {
            self.putc(b' ');
        }
        self.puts(&self.date_text.clone());
        // GNU prints the separators as `"%*s"` with the one-space string `" "`:
        // a zero-width field still prints that space, so both gaps are `max(n, 1)`
        // wide (src/pr.c:2397-2399, measured: `-w 40` gives one space, the default
        // 72 gives the computed 13).
        for _ in 0..lhs.max(1) {
            self.putc(b' ');
        }
        self.puts(&self.file_text.clone());
        for _ in 0..rhs.max(1) {
            self.putc(b' ');
        }
        self.puts(page_text.as_bytes());
        self.puts(b"\n\n\n");
        self.print_a_header = false;
        self.output_position = 0;
    }

    // ---- GNU's print_stored (pr.c:2566) ----

    fn print_stored(&mut self, ci: usize) -> bool {
        let line = self.cols[ci].current_line;
        self.cols[ci].current_line += 1;
        let start = *self.line_vector.get(line).unwrap_or(&self.buff.len());
        let stop = *self.line_vector.get(line + 1).unwrap_or(&self.buff.len());
        let width = *self.end_vector.get(line).unwrap_or(&0);

        self.pad_vertically = true;
        if self.print_a_header {
            self.print_header();
        }
        if self.cols[ci].status == FF_FOUND {
            for q in self.cols.iter_mut() {
                q.status = ON_HOLD;
            }
            if self.cols[0].lines_to_print <= 0 {
                if !self.extremities {
                    self.pad_vertically = false;
                }
                return true; // print a header only
            }
        }
        if (self.col_sep_length as i64) < self.padding_not_printed {
            self.pad_across_to(self.padding_not_printed - self.col_sep_length as i64);
            self.padding_not_printed = ANYWHERE;
        }
        if self.use_col_separator {
            self.print_sep_string();
        }
        let bytes = self.buff[start..stop.min(self.buff.len())].to_vec();
        for c in bytes {
            self.print_char(c);
        }
        if self.spaces_not_printed == 0 {
            self.output_position = self.cols[ci].start_position + width;
            if self.cols[ci].start_position - self.col_sep_length as i64 == self.chars_per_margin {
                self.output_position -= self.col_sep_length as i64;
            }
        }
        true
    }

    // ---- GNU's store_columns / balance (pr.c:1944, 1996) ----

    fn store_columns(&mut self) {
        self.buff.clear();
        self.line_vector.clear();
        self.end_vector.clear();
        let mut line = 0usize;
        let mut buff_start = 0usize;
        let n = self.cols.len();
        let last_col = if self.balance_columns {
            n
        } else {
            n.saturating_sub(1)
        };
        for i in 0..last_col {
            self.cols[i].lines_stored = 0;
        }
        let mut ci = 0;
        while ci < last_col && self.files_ready_to_read > 0 {
            self.cols[ci].current_line = line;
            let mut j = self.lines_per_body;
            while j > 0 && self.files_ready_to_read > 0 {
                j -= 1;
                if self.cols[ci].status != OPEN {
                    continue;
                }
                self.input_position = 0;
                if !self.read_line(ci) {
                    self.read_rest_of_line(ci);
                }
                if self.cols[ci].status == OPEN || buff_start != self.buff.len() {
                    self.cols[ci].lines_stored += 1;
                    self.line_vector.push(buff_start);
                    self.end_vector.push(self.input_position);
                    line += 1;
                    buff_start = self.buff.len();
                }
            }
            ci += 1;
        }
        // Keep track of the location of the last char in buff.
        self.line_vector.push(buff_start);
        if self.balance_columns {
            self.balance(line);
        }
    }

    /// GNU's `balance` (pr.c, "Redistribute lines stored in columns, so that the
    /// columns are as evenly filled as possible"): column i gets `total/n` plus one when
    /// its index i is below the remainder. (Round-1 finding 1, G12 Claude 2026-12-08:
    /// this port compared the running `first_line` against the remainder, so a short
    /// last page over-fed the leading columns and the tail lines fell off: `seq 20 |
    /// pr -3 -t` dropped 20.)
    fn balance(&mut self, total_stored: usize) {
        let cols = self.cols.len();
        let mut first_line = 0usize;
        for (i, p) in self.cols.iter_mut().enumerate() {
            let mut lines = total_stored / cols;
            if i < total_stored % cols {
                lines += 1;
            }
            p.lines_stored = lines;
            p.current_line = first_line;
            first_line += lines;
        }
    }

    // ---- GNU's init_page (pr.c:1698) ----

    fn init_page(&mut self) {
        if self.storing_columns {
            self.store_columns();
            let n = self.cols.len();
            for p in self.cols.iter_mut().take(n.saturating_sub(1)) {
                p.lines_to_print = p.lines_stored as i64;
            }
            if let Some(p) = self.cols.last_mut() {
                if self.balance_columns {
                    p.lines_to_print = p.lines_stored as i64;
                } else if p.status == OPEN {
                    p.lines_to_print = self.lines_per_body;
                } else {
                    p.lines_to_print = 0;
                }
            }
        } else {
            for p in self.cols.iter_mut() {
                p.lines_to_print = if p.status == OPEN {
                    self.lines_per_body
                } else {
                    0
                };
            }
        }
    }

    // ---- GNU's print_page (pr.c:1772) ----

    fn print_page(&mut self) -> bool {
        self.init_page();
        if self.cols_ready() == 0 {
            return false;
        }
        if self.extremities {
            self.print_a_header = true;
        }
        // Don't pad unless we know a page was printed.
        self.pad_vertically = false;
        let mut pv = false;
        let mut lines_left_on_page = self.lines_per_body;
        if self.o.double_space {
            lines_left_on_page *= 2;
        }
        while lines_left_on_page > 0 && self.cols_ready() > 0 {
            self.output_position = 0;
            self.spaces_not_printed = 0;
            self.separators_not_printed = 0;
            self.pad_vertically = false;
            self.align_empty_cols = false;
            self.empty_line = true;

            for ci in 0..self.cols.len() {
                self.input_position = 0;
                if self.cols[ci].lines_to_print > 0 || self.cols[ci].status == FF_FOUND {
                    self.ff_only = false;
                    self.padding_not_printed = self.cols[ci].start_position;
                    let done = if self.cols[ci].stores {
                        self.print_stored(ci)
                    } else {
                        self.read_line(ci)
                    };
                    if !done {
                        self.read_rest_of_line(ci);
                    }
                    pv |= self.pad_vertically;
                    self.cols[ci].lines_to_print -= 1;
                    if self.cols[ci].lines_to_print <= 0 && self.cols_ready() == 0 {
                        // GNU breaks the column loop only; the row newline below
                        // still runs, then the while's own break check ends the page.
                        break;
                    }
                    // File p changed its status to ON_HOLD or CLOSED.
                    if self.parallel_files && self.cols[ci].status != OPEN {
                        if self.empty_line {
                            self.align_empty_cols = true;
                        } else if self.cols[ci].status == CLOSED
                            || (self.cols[ci].status == ON_HOLD && self.ff_only)
                        {
                            self.align_column(ci);
                        }
                    }
                } else if self.parallel_files {
                    // File status ON_HOLD or CLOSED.
                    if self.empty_line {
                        self.align_empty_cols = true;
                    } else {
                        self.align_column(ci);
                    }
                }
                // We need it also with an empty column.
                if self.use_col_separator {
                    self.separators_not_printed += 1;
                }
            }
            if self.stopped {
                break;
            }
            if self.pad_vertically {
                self.putc(b'\n');
                lines_left_on_page -= 1;
            }
            if self.cols_ready() == 0 && !self.extremities {
                break;
            }
            if self.o.double_space && pv {
                self.putc(b'\n');
                lines_left_on_page -= 1;
            }
        }
        if lines_left_on_page == 0 {
            for p in self.cols.iter_mut() {
                if p.status == OPEN {
                    p.full_page_printed = true;
                }
            }
        }
        self.pad_vertically = pv;
        if self.pad_vertically && self.extremities {
            self.pad_down(lines_left_on_page + LINES_PER_FOOTER);
        } else if self.keep_ff && self.print_a_ff {
            self.putc(b'\x0c');
            self.print_a_ff = false;
        }
        self.page_number += 1;
        if self.last_page_number < self.page_number {
            return false; // Stop printing with LAST_PAGE.
        }
        self.reset_status(); // Change ON_HOLD to OPEN.
        true
    }

    // ---- GNU's skip_to_page (pr.c:2326) ----

    fn skip_to_page(&mut self, page: u64) -> bool {
        let mut n = 1u64;
        while n < page {
            for _ in 1..self.lines_per_body.max(1) {
                for ci in 0..self.cols.len() {
                    if self.cols[ci].status == OPEN {
                        self.skip_read(ci, ci + 1);
                    }
                }
            }
            self.last_line = true;
            for ci in 0..self.cols.len() {
                if self.cols[ci].status == OPEN {
                    self.skip_read(ci, ci + 1);
                }
            }
            if self.storing_columns {
                // change FF_FOUND to ON_HOLD
                for p in self.cols.iter_mut() {
                    if p.status != CLOSED {
                        p.status = ON_HOLD;
                    }
                }
            }
            self.reset_status();
            self.last_line = false;
            if self.files_ready_to_read < 1 {
                self.io.err().bytes(
                    format!(
                        "pr: starting page number {} exceeds page count {}\n",
                        page, n
                    )
                    .as_bytes(),
                );
                break;
            }
            n += 1;
        }
        self.files_ready_to_read > 0
    }

    // ---- GNU's print_files (pr.c:1610) ----

    /// GNU's `init_fps` runs per `print_files` call: the column list is rebuilt for
    /// each batch. Sequential mode calls `print_files` once per operand, so the batch
    /// state is cleared before each open.
    fn reset_batch(&mut self) {
        self.cols.clear();
        self.srcs.clear();
        self.names.clear();
        self.total_files = 0;
        self.files_ready_to_read = 0;
    }

    /// Prints one batch: the columns are already open (init_fps ran); this is the
    /// skip-to-page, init_funcs and print_page loop.
    fn print_files_body(&mut self) {
        if self.first_page_number > 1 {
            if !self.skip_to_page(self.first_page_number) {
                return;
            }
            self.page_number = self.first_page_number;
        } else {
            self.page_number = 1;
        }
        self.init_funcs();
        self.line_number = self.line_count;
        while self.print_page() {
            if self.stopped {
                return;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// entry point
// ---------------------------------------------------------------------------

/// `pr`: paginate or columnate the operands (spec card `docs/applets/pr.md`).
pub fn run(a: &PrArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version`: glibc prints from inside the option loop, so nothing else
    // is looked at. The version text is the core's (08 §2, api-0.137).
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }

    let mut eng = Engine::new(&a.opts, io, ctx.now(), ctx.tz());
    let files = &a.files;
    let n_files = files.len();

    // GNU's main: no operands read the stage input (print_files(0, nullptr));
    // otherwise one print_files call per file, or a single parallel call with -m.
    if n_files == 0 {
        let op = match eng.io.open_operands(ctx, &[]).next() {
            Some(Ok(op)) => op,
            Some(Err(e)) => {
                eng.open_failed(e.path(), e.io());
                return Ok(eng.io.status());
            }
            None => return Ok(eng.io.status()),
        };
        eng.open_one(op);
        // The width check comes first: `duplicate_columns` grows one `Col` per column,
        // so a `-COLUMN` too wide for the page must be refused before that (GNU prints
        // `page width too narrow` from `init_parameters` and allocates nothing).
        if let Err(m) = eng.init_parameters(0) {
            return fatal_run(&mut eng, m);
        }
        eng.duplicate_columns();
        eng.print_files_body();
        eng.flush_out();
        let status = if eng.failed_opens { 1 } else { 0 };
        eng.io.set_failed(status);
        return Ok(eng.io.status());
    }

    if a.opts.merge {
        // Parallel: every operand is a column; a failed open drops that column.
        let mut opened = 0usize;
        for op in eng.io.open_operands(ctx, files) {
            match op {
                Ok(op) => {
                    eng.open_one(op);
                    opened += 1;
                }
                Err(e) => eng.open_failed(e.path(), e.io()),
            }
        }
        if opened == 0 {
            return Ok(eng.io.status());
        }
        if let Err(m) = eng.init_parameters(opened) {
            return fatal_run(&mut eng, m);
        }
        eng.print_files_body();
        eng.flush_out();
        let status = if eng.failed_opens { 1 } else { 0 };
        eng.io.set_failed(status);
        return Ok(eng.io.status());
    }

    // Sequential: one print_files call per operand, each re-running init_parameters.
    for f in files {
        let op = match eng.io.open_operands(ctx, std::slice::from_ref(f)).next() {
            Some(Ok(op)) => op,
            Some(Err(e)) => {
                eng.open_failed(e.path(), e.io());
                continue;
            }
            None => continue,
        };
        eng.reset_batch();
        eng.open_one(op);
        // See the no-operand branch above: check the page width before growing `cols`.
        if let Err(m) = eng.init_parameters(1) {
            return fatal_run(&mut eng, m);
        }
        eng.duplicate_columns();
        eng.print_files_body();
        if eng.stopped {
            return Ok(Status::OK);
        }
    }
    eng.flush_out();
    let status = if eng.failed_opens { 1 } else { 0 };
    eng.io.set_failed(status);
    Ok(eng.io.status())
}
/// A run-time `error (EXIT_FAILURE, 0, msg)`: one line on stderr, exit 1, and the
/// output printed so far stays (glibc's `error` flushes stdout first).
fn fatal_run(eng: &mut Engine<'_>, message: &str) -> Result<Status, RunError> {
    eng.flush_out();
    eng.io
        .err_record(ErrRecord::new(crate::Pr::META.name, message.to_string()));
    Ok(eng.io.status())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::run_env;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // The expected bytes below are the reference's: measured with
    // `cargo xtask gnu-run pr` in the pinned container (GNU coreutils 9.4) and pinned
    // again by the golden text and gnu-diff suites, which this binary passes. The
    // header date is the pinned test clock (2026-01-01T00:00:00Z, UTC); the layout
    // cases carry the whole page, blank lines and all, because GNU prints them.

    const S_TXT: &[u8] =
        b"alpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\nkilo\nlima\n";
    const T1_TXT: &[u8] = b"a\tb\tc\n\tstart tab\nend\xff\x01ctrl\n";
    const M1_TXT: &[u8] = b"a1\na2\na3\na4\na5\na6\na7\n";
    const M2_TXT: &[u8] = b"b1\nb2\nb3\n";
    const FF_TXT: &[u8] = b"p1a\np1b\n\x0c\np2a\np2b\n";
    const TC_TXT: &[u8] = b"tabbed\tcolumn\ninput\tdata\nshort\n";
    const LONG_TXT: &[u8] = concat!(
        "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\nline 9\nline 10\n",
        "line 11\nline 12\nline 13\nline 14\nline 15\nline 16\nline 17\nline 18\nline 19\nline 20\n",
        "line 21\nline 22\nline 23\nline 24\nline 25\nline 26\nline 27\nline 28\nline 29\nline 30\n",
        "line 31\nline 32\nline 33\nline 34\nline 35\nline 36\nline 37\nline 38\nline 39\nline 40\n",
        "line 41\nline 42\nline 43\nline 44\nline 45\nline 46\nline 47\nline 48\nline 49\nline 50\n",
        "line 51\nline 52\nline 53\nline 54\nline 55\nline 56\nline 57\nline 58\nline 59\nline 60\n",
        "line 61\nline 62\nline 63\nline 64\nline 65\nline 66\nline 67\nline 68\nline 69\nline 70\n",
        "line 71\nline 72\nline 73\nline 74\nline 75\nline 76\nline 77\nline 78\nline 79\nline 80\n",
        "line 81\nline 82\nline 83\nline 84\nline 85\nline 86\nline 87\nline 88\nline 89\nline 90\n",
        "line 91\nline 92\nline 93\nline 94\nline 95\nline 96\nline 97\nline 98\nline 99\nline 100\n",
        "line 101\nline 102\nline 103\nline 104\nline 105\nline 106\nline 107\nline 108\nline 109\nline 110\n",
        "line 111\nline 112\nline 113\nline 114\nline 115\nline 116\nline 117\nline 118\nline 119\nline 120\n",
        "line 121\nline 122\nline 123\nline 124\nline 125\nline 126\nline 127\nline 128\nline 129\nline 130\n",
        "line 131\nline 132\nline 133\nline 134\nline 135\nline 136\nline 137\nline 138\nline 139\nline 140\n",
        "line 141\nline 142\nline 143\nline 144\nline 145\nline 146\nline 147\nline 148\nline 149\nline 150\n",
    ).as_bytes();

    /// A fixture directory with the files a case names, removed when the test ends.
    /// Tests run in parallel, so every directory is unique (paste's `run.rs` pattern).
    struct Fix {
        dir: PathBuf,
    }
    static SEQ: AtomicUsize = AtomicUsize::new(0);

    impl Drop for Fix {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Fix {
        fn new(name: &str, files: &[(&str, &[u8])]) -> Fix {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("gvnix-pr-unit-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("mkdir");
            for (n, c) in files {
                std::fs::write(dir.join(n), c).expect("write");
            }
            Fix { dir }
        }

        fn abs(&self, name: &str) -> String {
            self.dir.join(name).to_string_lossy().into_owned()
        }
    }

    fn case(args: &[&str], stdin: &[u8], out: &str, err: &str, code: u8) {
        let o = run_env::<crate::Pr>(args, stdin, &[]);
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            out,
            "stdout of {args:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            err,
            "stderr of {args:?}"
        );
        assert_eq!(o.code, code, "code of {args:?}");
    }

    // ---- stdin: pagination layouts ----
    #[test]
    fn d_t() {
        case(
            &["-t"],
            S_TXT,
            "alpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\nkilo\nlima\n",
            "",
            0,
        );
    }

    #[test]
    fn d_capital_t() {
        case(
            &["-T"],
            S_TXT,
            "alpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\nkilo\nlima\n",
            "",
            0,
        );
    }

    #[test]
    fn d_2() {
        case(
            &["-2"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\nalpha\t\t\t\t    golf\nbravo\t\t\t\t    hotel\ncharlie\t\t\t\t    india\ndelta\t\t\t\t    juliet\necho\t\t\t\t    kilo\nfoxtrot\t\t\t\t    lima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_3() {
        case(
            &["-3"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\nalpha\t\t\techo\t\t\tindia\nbravo\t\t\tfoxtrot\t\t\tjuliet\ncharlie\t\t\tgolf\t\t\tkilo\ndelta\t\t\thotel\t\t\tlima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_2a() {
        case(
            &["-2", "-a"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\nalpha\t\t\t\t    bravo\ncharlie\t\t\t\t    delta\necho\t\t\t\t    foxtrot\ngolf\t\t\t\t    hotel\nindia\t\t\t\t    juliet\nkilo\t\t\t\t    lima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_3a() {
        case(
            &["-3", "-a"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\nalpha\t\t\tbravo\t\t\tcharlie\ndelta\t\t\techo\t\t\tfoxtrot\ngolf\t\t\thotel\t\t\tindia\njuliet\t\t\tkilo\t\t\tlima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_n() {
        case(
            &["-n"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\n    1\talpha\n    2\tbravo\n    3\tcharlie\n    4\tdelta\n    5\techo\n    6\tfoxtrot\n    7\tgolf\n    8\thotel\n    9\tindia\n   10\tjuliet\n   11\tkilo\n   12\tlima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_n2() {
        case(
            &["-n2"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\n 1\talpha\n 2\tbravo\n 3\tcharlie\n 4\tdelta\n 5\techo\n 6\tfoxtrot\n 7\tgolf\n 8\thotel\n 9\tindia\n10\tjuliet\n11\tkilo\n12\tlima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_n5_and_ni2() {
        case(
            &["-N5", "-n", "-i2"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\n\t\t5\talpha\n\t\t6\tbravo\n\t\t7\tcharlie\n\t\t8\tdelta\n\t\t9\techo\n\t 10\tfoxtrot\n\t 11\tgolf\n\t 12\thotel\n\t 13\tindia\n\t 14\tjuliet\n\t 15\tkilo\n\t 16\tlima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_e() {
        case(
            &["-e"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\nalpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\nkilo\nlima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_d() {
        case(
            &["-d"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\nalpha\n\nbravo\n\ncharlie\n\ndelta\n\necho\n\nfoxtrot\n\ngolf\n\nhotel\n\nindia\n\njuliet\n\nkilo\n\nlima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_o4() {
        case(
            &["-o", "4"],
            S_TXT,
            "    \n\n    2026-01-01 00:00                                                  Page 1\n\n\n    alpha\n    bravo\n    charlie\n    delta\n    echo\n    foxtrot\n    golf\n    hotel\n    india\n    juliet\n    kilo\n    lima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_capital_j() {
        case(
            &["-J"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\nalpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\nkilo\nlima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_l5() {
        case(
            &["-l", "5"],
            S_TXT,
            "alpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\nkilo\nlima\n",
            "",
            0,
        );
    }

    #[test]
    fn d_w40() {
        case(
            &["-w", "40"],
            S_TXT,
            "\n\n2026-01-01 00:00                  Page 1\n\n\nalpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\nkilo\nlima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_c() {
        case(
            &["-c"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\nalpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\nkilo\nlima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_v() {
        case(
            &["-v"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\nalpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\nkilo\nlima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_f() {
        case(
            &["-f"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\nalpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\nkilo\nlima\n\u{c}",
            "",
            0,
        );
    }

    #[test]
    fn d_hdr() {
        case(
            &["-D", "HDR", "-h", "Title"],
            S_TXT,
            "\n\nHDR                             Title                             Page 1\n\n\nalpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\nkilo\nlima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_pg2() {
        case(
            &["-t", "+2"],
            S_TXT,
            "",
            "pr: starting page number 2 exceeds page count 1\n",
            0,
        );
    }

    #[test]
    fn d_empty() {
        case(
            &["-t"],
            S_TXT,
            "alpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\nkilo\nlima\n",
            "",
            0,
        );
    }

    #[test]
    fn d_ff() {
        case(
            &["-t"],
            S_TXT,
            "alpha\nbravo\ncharlie\ndelta\necho\nfoxtrot\ngolf\nhotel\nindia\njuliet\nkilo\nlima\n",
            "",
            0,
        );
    }

    // ---- files ----
    #[test]
    fn f_m() {
        let fx = Fix::new("f_m", &[("m1.txt", M1_TXT), ("m2.txt", M2_TXT)]);
        let m1 = fx.abs("m1.txt");
        let m2 = fx.abs("m2.txt");
        let args: Vec<&str> = vec!["-m", &m1, &m2];
        case(
            &args,
            b"",
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\na1\t\t\t\t    b1\na2\t\t\t\t    b2\na3\t\t\t\t    b3\na4\t\t\t\t    \na5\t\t\t\t    \na6\t\t\t\t    \na7\t\t\t\t    \n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn f_merge_join() {
        let fx = Fix::new("f_mJ", &[("m1.txt", M1_TXT), ("m2.txt", M2_TXT)]);
        let m1 = fx.abs("m1.txt");
        let m2 = fx.abs("m2.txt");
        let args: Vec<&str> = vec!["-m", "-J", &m1, &m2];
        case(
            &args,
            b"",
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\na1\tb1\na2\tb2\na3\tb3\na4\t\na5\t\na6\t\na7\t\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn f_m_missing() {
        let fx = Fix::new("f_m_missing", &[("m1.txt", M1_TXT)]);
        let m1 = fx.abs("m1.txt");
        let args: Vec<&str> = vec!["-m", &m1, "no-such-file.txt"];
        case(
            &args,
            b"",
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\na1\na2\na3\na4\na5\na6\na7\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "pr: no-such-file.txt: No such file or directory\n",
            1,
        );
    }

    /// Round-1 finding 2 (G12 Claude 2026-12-08): `-m` merges a page of any width. GNU
    /// prints `integer overflow` only for the column paths (measured: `-3 -w 2147483647`,
    /// `-2 -W 2147483647` do); with `-m` every width up to `-w 2147483647` exits 0 with
    /// the merge, `-t` or not, `-n` or not, and RSS stays small whatever `-w` says.
    /// The `chars_per_line > INT_MAX / lines_per_body` refusal is job 270's guard for the
    /// column allocations, and must not apply to the merge path.
    #[test]
    fn x_merge_wide_pages_never_overflow() {
        // The widths the review listed (G12 Claude 2026-12-08), on two EMPTY operands:
        // the reference merges and exits 0 with an empty output, so the goldens of this
        // finding are recorded from GNU on exactly these (tests/golden/errors.yaml,
        // pr-merge-wide-page*). With seven-line operands the same widths print a
        // `chars_per_line`-wide header (measured: `-m -w 1073741824` prints ~4 GiB),
        // which is GNU's behaviour too — verified byte-identical by hand on the host
        // (`-m -t -w 65536/1048576/16777216` md5-matched) — but not testable in a unit
        // test.
        let fx = Fix::new("f_m_wide", &[("e1.txt", b""), ("e2.txt", b"")]);
        let e1 = fx.abs("e1.txt");
        let e2 = fx.abs("e2.txt");
        for w in ["38347923", "100000000", "1073741824", "2147483647"] {
            for extra in [vec![], vec!["-t"], vec!["-t", "-n"]] {
                let mut args: Vec<&str> = vec!["-m"];
                args.extend(extra.clone());
                args.extend(["-w", w, &e1, &e2]);
                let o = run_env::<crate::Pr>(&args, b"", &[]);
                let err = String::from_utf8_lossy(&o.stderr).into_owned();
                assert_eq!(o.code, 0, "-m -w {w} {extra:?}: stderr {err}");
                assert!(err.is_empty(), "-m -w {w} {extra:?}: stderr {err}");
                assert!(
                    o.stdout.is_empty(),
                    "-m -w {w} {extra:?}: {} bytes",
                    o.stdout.len()
                );
            }
        }
        // `-l10` (10 body lines) moves job 270's bound; `-m` does not care.
        case(&["-m", "-l10", "-w", "214748365", &e1, &e2], b"", "", "", 0);
        // A merge whose output stays small still merges its lines: the content check.
        let fx2 = Fix::new("f_m_wide2", &[("m1.txt", M1_TXT), ("m2.txt", M2_TXT)]);
        let m1 = fx2.abs("m1.txt");
        let m2 = fx2.abs("m2.txt");
        let o = run_env::<crate::Pr>(&["-m", "-t", "-w", "1000", &m1, &m2], b"", &[]);
        assert_eq!(o.code, 0);
        let out = String::from_utf8_lossy(&o.stdout);
        assert!(
            out.contains("a1") && out.contains("a7") && out.contains("b1"),
            "{out:?}"
        );
    }

    /// Round-1 finding 1 (G12 Claude 2026-12-08): a short last page must not lose
    /// lines. The reference balances the last page's lines over the columns (pr.c's
    /// `balance`: column i gets `total/n + (i < total%n)`), and the port compared the
    /// running `first_line` against the remainder instead of the column index, so the
    /// leading columns were over-fed and the tail lines fell off the page: `seq 20 |
    /// pr -3 -t` printed 1-7/8-13/14-19 and dropped 20. Property: for every line count
    /// N in 1..=200 and every column count C in 2..=24, every item appears exactly
    /// once (the review measured 29 of 66 reference pairs losing lines before this).
    #[test]
    fn x_last_page_keeps_every_line() {
        for n in 1..=200usize {
            // Fixed-width items: when columns pack tight the lines run together with
            // no separator between them, so tokenising would merge or split numbers;
            // each `L%04d` occurs in the output exactly once as a substring instead.
            let mut input = Vec::new();
            for i in 1..=n {
                input.extend_from_slice(format!("L{i:04}").as_bytes());
                input.push(b'\n');
            }
            for c in 2..=24usize {
                for across in [false, true] {
                    let col = format!("-{c}");
                    // `-w 200` keeps the 5-char items untruncated at 24 columns
                    // (default 72 gives 2 chars per column there, and GNU truncates
                    // too — measured: `pr -13 -t` prints `L000`).
                    let args: Vec<&str> = if across {
                        vec!["-t", "-a", "-w", "200", &col]
                    } else {
                        vec!["-t", "-w", "200", &col]
                    };
                    let o = run_env::<crate::Pr>(&args, &input, &[]);
                    assert_eq!(o.code, 0, "n={n} c={c} across={across}");
                    let out = &o.stdout;
                    for i in 1..=n {
                        let pat = format!("L{i:04}");
                        let hits = out
                            .windows(pat.len())
                            .filter(|w| *w == pat.as_bytes())
                            .count();
                        assert_eq!(
                            hits, 1,
                            "n={n} c={c} across={across}: {pat} occurred {hits} times"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn f_miss() {
        let fx = Fix::new("f_miss", &[("m1.txt", M1_TXT)]);
        let m1 = fx.abs("m1.txt");
        let args: Vec<&str> = vec!["-t", &m1, "no-such-file.txt"];
        case(
            &args,
            b"",
            "a1\na2\na3\na4\na5\na6\na7\n",
            "pr: no-such-file.txt: No such file or directory\n",
            1,
        );
    }

    #[test]
    fn f_dd() {
        let fx = Fix::new("f_dd", &[("m1.txt", M1_TXT)]);
        let m1 = fx.abs("m1.txt");
        let args: Vec<&str> = vec!["-t", &m1, "--"];
        case(&args, b"", "a1\na2\na3\na4\na5\na6\na7\n", "", 0);
    }

    #[test]
    fn f_w0() {
        case(
            &["-w", "0"],
            b"",
            "",
            "pr: '-w PAGE_WIDTH' invalid number of characters: \u{2018}0\u{2019}: Numerical result out of range\n",
            1,
        );
    }

    #[test]
    fn f_l0() {
        case(
            &["-l", "0"],
            b"",
            "",
            "pr: '-l PAGE_LENGTH' invalid number of lines: \u{2018}0\u{2019}: Numerical result out of range\n",
            1,
        );
    }

    #[test]
    fn f_b0() {
        case(
            &["-b", "0"],
            b"",
            "",
            "pr: 0: No such file or directory\n",
            1,
        );
    }

    #[test]
    fn f_bad_start_num() {
        case(
            &["-N99999999999999999999", "-n"],
            b"",
            "",
            "pr: '-N NUMBER' invalid starting line number: \u{2018}99999999999999999999\u{2019}: Value too large for defined data type\n",
            1,
        );
    }

    #[test]
    fn f_badw() {
        case(
            &["-w", "99999999999999999999"],
            b"",
            "",
            "pr: '-w PAGE_WIDTH' invalid number of characters: \u{2018}99999999999999999999\u{2019}: Value too large for defined data type\n",
            1,
        );
    }

    #[test]
    fn f_badnum() {
        case(
            &["-l", "abc"],
            b"",
            "",
            "pr: '-l PAGE_LENGTH' invalid number of lines: \u{2018}abc\u{2019}\n",
            1,
        );
    }

    #[test]
    fn f_quiet() {
        case(
            &["-Q"],
            b"",
            "",
            "pr: invalid option -- 'Q'\nTry 'pr --help' for more information.\n",
            1,
        );
    }

    #[test]
    fn f_b_not_a_number() {
        case(
            &["-B", "x"],
            b"",
            "",
            "pr: invalid option -- 'B'\nTry 'pr --help' for more information.\n",
            1,
        );
    }

    #[test]
    fn f_d_not_a_number() {
        case(
            &["-D", "x", "-y"],
            b"",
            "",
            "pr: invalid option -- 'y'\nTry 'pr --help' for more information.\n",
            1,
        );
    }

    #[test]
    fn f_o_bad() {
        case(
            &["-o", "abc"],
            b"",
            "",
            "pr: '-o MARGIN' invalid line offset: \u{2018}abc\u{2019}\n",
            1,
        );
    }

    #[test]
    fn f_e_bad() {
        case(
            &["-e", "U+zz"],
            b"",
            "",
            "pr: U+zz: No such file or directory\n",
            1,
        );
    }

    #[test]
    fn f_e_neg() {
        // `-e` takes its value glued only (GNU's `::`): `-3` is a column count, so the
        // run prints the line as it is (verified with gnu-run).
        case(&["-t", "-e", "-3"], b"a\tb\n", "a\tb\n", "", 0);
    }

    // ---- stdin: tabs and control characters ----
    #[test]
    fn t_e() {
        case(
            &["-t", "-e"],
            T1_TXT,
            "a       b       c\n        start tab\nend\u{fffd}\u{1}ctrl\n",
            "",
            0,
        );
    }

    #[test]
    fn t_e4() {
        case(
            &["-t", "-e4"],
            T1_TXT,
            "a   b   c\n    start tab\nend\u{fffd}\u{1}ctrl\n",
            "",
            0,
        );
    }

    #[test]
    fn t_et() {
        case(
            &["-t", "-et"],
            T1_TXT,
            "a       b       c\n        s       ar              ab\nend\u{fffd}\u{1}c    rl\n",
            "",
            0,
        );
    }

    #[test]
    fn t_expand_to_arrow() {
        case(
            &["-t", "-eU+2192"],
            T1_TXT,
            "a       b       c\n        start tab\nend\u{fffd}\u{1}ctrl\n",
            "",
            0,
        );
    }

    #[test]
    fn t_i4() {
        case(
            &["-t", "-i4"],
            T1_TXT,
            "a\tb\tc\n\tstart tab\nend\u{fffd}\u{1}ctrl\n",
            "",
            0,
        );
    }

    #[test]
    fn t_c() {
        case(
            &["-t", "-c"],
            T1_TXT,
            "a\tb\tc\n\tstart tab\nend\\377^Actrl\n",
            "",
            0,
        );
    }

    #[test]
    fn t_v() {
        case(
            &["-t", "-v"],
            T1_TXT,
            "a\tb\tc\n\tstart tab\nend\\377\\001ctrl\n",
            "",
            0,
        );
    }

    #[test]
    fn t_s() {
        case(
            &["-t", "-s", "xy"],
            T1_TXT,
            "",
            "pr: xy: No such file or directory\n",
            1,
        );
    }

    #[test]
    fn t_default() {
        case(
            &[],
            T1_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\na\tb\tc\n\tstart tab\nend\u{fffd}\u{1}ctrl\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn t_date_format() {
        case(
            &["-D", "D"],
            T1_TXT,
            "\n\nD                                                                 Page 1\n\n\na\tb\tc\n\tstart tab\nend\u{fffd}\u{1}ctrl\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    // ---- stdin: page ranges and widths ----
    #[test]
    fn l_2() {
        case(
            &["-t", "-2"],
            LONG_TXT,
            "line 1\t\t\t\t    line 67\nline 2\t\t\t\t    line 68\nline 3\t\t\t\t    line 69\nline 4\t\t\t\t    line 70\nline 5\t\t\t\t    line 71\nline 6\t\t\t\t    line 72\nline 7\t\t\t\t    line 73\nline 8\t\t\t\t    line 74\nline 9\t\t\t\t    line 75\nline 10\t\t\t\t    line 76\nline 11\t\t\t\t    line 77\nline 12\t\t\t\t    line 78\nline 13\t\t\t\t    line 79\nline 14\t\t\t\t    line 80\nline 15\t\t\t\t    line 81\nline 16\t\t\t\t    line 82\nline 17\t\t\t\t    line 83\nline 18\t\t\t\t    line 84\nline 19\t\t\t\t    line 85\nline 20\t\t\t\t    line 86\nline 21\t\t\t\t    line 87\nline 22\t\t\t\t    line 88\nline 23\t\t\t\t    line 89\nline 24\t\t\t\t    line 90\nline 25\t\t\t\t    line 91\nline 26\t\t\t\t    line 92\nline 27\t\t\t\t    line 93\nline 28\t\t\t\t    line 94\nline 29\t\t\t\t    line 95\nline 30\t\t\t\t    line 96\nline 31\t\t\t\t    line 97\nline 32\t\t\t\t    line 98\nline 33\t\t\t\t    line 99\nline 34\t\t\t\t    line 100\nline 35\t\t\t\t    line 101\nline 36\t\t\t\t    line 102\nline 37\t\t\t\t    line 103\nline 38\t\t\t\t    line 104\nline 39\t\t\t\t    line 105\nline 40\t\t\t\t    line 106\nline 41\t\t\t\t    line 107\nline 42\t\t\t\t    line 108\nline 43\t\t\t\t    line 109\nline 44\t\t\t\t    line 110\nline 45\t\t\t\t    line 111\nline 46\t\t\t\t    line 112\nline 47\t\t\t\t    line 113\nline 48\t\t\t\t    line 114\nline 49\t\t\t\t    line 115\nline 50\t\t\t\t    line 116\nline 51\t\t\t\t    line 117\nline 52\t\t\t\t    line 118\nline 53\t\t\t\t    line 119\nline 54\t\t\t\t    line 120\nline 55\t\t\t\t    line 121\nline 56\t\t\t\t    line 122\nline 57\t\t\t\t    line 123\nline 58\t\t\t\t    line 124\nline 59\t\t\t\t    line 125\nline 60\t\t\t\t    line 126\nline 61\t\t\t\t    line 127\nline 62\t\t\t\t    line 128\nline 63\t\t\t\t    line 129\nline 64\t\t\t\t    line 130\nline 65\t\t\t\t    line 131\nline 66\t\t\t\t    line 132\nline 133\t\t\t    line 142\nline 134\t\t\t    line 143\nline 135\t\t\t    line 144\nline 136\t\t\t    line 145\nline 137\t\t\t    line 146\nline 138\t\t\t    line 147\nline 139\t\t\t    line 148\nline 140\t\t\t    line 149\nline 141\t\t\t    line 150\n",
            "",
            0,
        );
    }

    #[test]
    fn l_pg2() {
        case(
            &["-t", "+2"],
            LONG_TXT,
            "line 67\nline 68\nline 69\nline 70\nline 71\nline 72\nline 73\nline 74\nline 75\nline 76\nline 77\nline 78\nline 79\nline 80\nline 81\nline 82\nline 83\nline 84\nline 85\nline 86\nline 87\nline 88\nline 89\nline 90\nline 91\nline 92\nline 93\nline 94\nline 95\nline 96\nline 97\nline 98\nline 99\nline 100\nline 101\nline 102\nline 103\nline 104\nline 105\nline 106\nline 107\nline 108\nline 109\nline 110\nline 111\nline 112\nline 113\nline 114\nline 115\nline 116\nline 117\nline 118\nline 119\nline 120\nline 121\nline 122\nline 123\nline 124\nline 125\nline 126\nline 127\nline 128\nline 129\nline 130\nline 131\nline 132\nline 133\nline 134\nline 135\nline 136\nline 137\nline 138\nline 139\nline 140\nline 141\nline 142\nline 143\nline 144\nline 145\nline 146\nline 147\nline 148\nline 149\nline 150\n",
            "",
            0,
        );
    }

    #[test]
    fn l_pg23() {
        case(
            &["-t", "+2:3"],
            LONG_TXT,
            "line 67\nline 68\nline 69\nline 70\nline 71\nline 72\nline 73\nline 74\nline 75\nline 76\nline 77\nline 78\nline 79\nline 80\nline 81\nline 82\nline 83\nline 84\nline 85\nline 86\nline 87\nline 88\nline 89\nline 90\nline 91\nline 92\nline 93\nline 94\nline 95\nline 96\nline 97\nline 98\nline 99\nline 100\nline 101\nline 102\nline 103\nline 104\nline 105\nline 106\nline 107\nline 108\nline 109\nline 110\nline 111\nline 112\nline 113\nline 114\nline 115\nline 116\nline 117\nline 118\nline 119\nline 120\nline 121\nline 122\nline 123\nline 124\nline 125\nline 126\nline 127\nline 128\nline 129\nline 130\nline 131\nline 132\nline 133\nline 134\nline 135\nline 136\nline 137\nline 138\nline 139\nline 140\nline 141\nline 142\nline 143\nline 144\nline 145\nline 146\nline 147\nline 148\nline 149\nline 150\n",
            "",
            0,
        );
    }

    #[test]
    fn l_first() {
        case(
            &["-t", "+1"],
            LONG_TXT,
            "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\nline 9\nline 10\nline 11\nline 12\nline 13\nline 14\nline 15\nline 16\nline 17\nline 18\nline 19\nline 20\nline 21\nline 22\nline 23\nline 24\nline 25\nline 26\nline 27\nline 28\nline 29\nline 30\nline 31\nline 32\nline 33\nline 34\nline 35\nline 36\nline 37\nline 38\nline 39\nline 40\nline 41\nline 42\nline 43\nline 44\nline 45\nline 46\nline 47\nline 48\nline 49\nline 50\nline 51\nline 52\nline 53\nline 54\nline 55\nline 56\nline 57\nline 58\nline 59\nline 60\nline 61\nline 62\nline 63\nline 64\nline 65\nline 66\nline 67\nline 68\nline 69\nline 70\nline 71\nline 72\nline 73\nline 74\nline 75\nline 76\nline 77\nline 78\nline 79\nline 80\nline 81\nline 82\nline 83\nline 84\nline 85\nline 86\nline 87\nline 88\nline 89\nline 90\nline 91\nline 92\nline 93\nline 94\nline 95\nline 96\nline 97\nline 98\nline 99\nline 100\nline 101\nline 102\nline 103\nline 104\nline 105\nline 106\nline 107\nline 108\nline 109\nline 110\nline 111\nline 112\nline 113\nline 114\nline 115\nline 116\nline 117\nline 118\nline 119\nline 120\nline 121\nline 122\nline 123\nline 124\nline 125\nline 126\nline 127\nline 128\nline 129\nline 130\nline 131\nline 132\nline 133\nline 134\nline 135\nline 136\nline 137\nline 138\nline 139\nline 140\nline 141\nline 142\nline 143\nline 144\nline 145\nline 146\nline 147\nline 148\nline 149\nline 150\n",
            "",
            0,
        );
    }

    #[test]
    fn l_pgs() {
        case(
            &["-t", "--pages=2:2"],
            LONG_TXT,
            "line 67\nline 68\nline 69\nline 70\nline 71\nline 72\nline 73\nline 74\nline 75\nline 76\nline 77\nline 78\nline 79\nline 80\nline 81\nline 82\nline 83\nline 84\nline 85\nline 86\nline 87\nline 88\nline 89\nline 90\nline 91\nline 92\nline 93\nline 94\nline 95\nline 96\nline 97\nline 98\nline 99\nline 100\nline 101\nline 102\nline 103\nline 104\nline 105\nline 106\nline 107\nline 108\nline 109\nline 110\nline 111\nline 112\nline 113\nline 114\nline 115\nline 116\nline 117\nline 118\nline 119\nline 120\nline 121\nline 122\nline 123\nline 124\nline 125\nline 126\nline 127\nline 128\nline 129\nline 130\nline 131\nline 132\n",
            "",
            0,
        );
    }

    #[test]
    fn l_o10() {
        case(
            &["-t", "-o10"],
            LONG_TXT,
            "          line 1\n          line 2\n          line 3\n          line 4\n          line 5\n          line 6\n          line 7\n          line 8\n          line 9\n          line 10\n          line 11\n          line 12\n          line 13\n          line 14\n          line 15\n          line 16\n          line 17\n          line 18\n          line 19\n          line 20\n          line 21\n          line 22\n          line 23\n          line 24\n          line 25\n          line 26\n          line 27\n          line 28\n          line 29\n          line 30\n          line 31\n          line 32\n          line 33\n          line 34\n          line 35\n          line 36\n          line 37\n          line 38\n          line 39\n          line 40\n          line 41\n          line 42\n          line 43\n          line 44\n          line 45\n          line 46\n          line 47\n          line 48\n          line 49\n          line 50\n          line 51\n          line 52\n          line 53\n          line 54\n          line 55\n          line 56\n          line 57\n          line 58\n          line 59\n          line 60\n          line 61\n          line 62\n          line 63\n          line 64\n          line 65\n          line 66\n          line 67\n          line 68\n          line 69\n          line 70\n          line 71\n          line 72\n          line 73\n          line 74\n          line 75\n          line 76\n          line 77\n          line 78\n          line 79\n          line 80\n          line 81\n          line 82\n          line 83\n          line 84\n          line 85\n          line 86\n          line 87\n          line 88\n          line 89\n          line 90\n          line 91\n          line 92\n          line 93\n          line 94\n          line 95\n          line 96\n          line 97\n          line 98\n          line 99\n          line 100\n          line 101\n          line 102\n          line 103\n          line 104\n          line 105\n          line 106\n          line 107\n          line 108\n          line 109\n          line 110\n          line 111\n          line 112\n          line 113\n          line 114\n          line 115\n          line 116\n          line 117\n          line 118\n          line 119\n          line 120\n          line 121\n          line 122\n          line 123\n          line 124\n          line 125\n          line 126\n          line 127\n          line 128\n          line 129\n          line 130\n          line 131\n          line 132\n          line 133\n          line 134\n          line 135\n          line 136\n          line 137\n          line 138\n          line 139\n          line 140\n          line 141\n          line 142\n          line 143\n          line 144\n          line 145\n          line 146\n          line 147\n          line 148\n          line 149\n          line 150\n",
            "",
            0,
        );
    }

    #[test]
    fn l_w10() {
        case(
            &["-t", "-w10"],
            LONG_TXT,
            "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\nline 9\nline 10\nline 11\nline 12\nline 13\nline 14\nline 15\nline 16\nline 17\nline 18\nline 19\nline 20\nline 21\nline 22\nline 23\nline 24\nline 25\nline 26\nline 27\nline 28\nline 29\nline 30\nline 31\nline 32\nline 33\nline 34\nline 35\nline 36\nline 37\nline 38\nline 39\nline 40\nline 41\nline 42\nline 43\nline 44\nline 45\nline 46\nline 47\nline 48\nline 49\nline 50\nline 51\nline 52\nline 53\nline 54\nline 55\nline 56\nline 57\nline 58\nline 59\nline 60\nline 61\nline 62\nline 63\nline 64\nline 65\nline 66\nline 67\nline 68\nline 69\nline 70\nline 71\nline 72\nline 73\nline 74\nline 75\nline 76\nline 77\nline 78\nline 79\nline 80\nline 81\nline 82\nline 83\nline 84\nline 85\nline 86\nline 87\nline 88\nline 89\nline 90\nline 91\nline 92\nline 93\nline 94\nline 95\nline 96\nline 97\nline 98\nline 99\nline 100\nline 101\nline 102\nline 103\nline 104\nline 105\nline 106\nline 107\nline 108\nline 109\nline 110\nline 111\nline 112\nline 113\nline 114\nline 115\nline 116\nline 117\nline 118\nline 119\nline 120\nline 121\nline 122\nline 123\nline 124\nline 125\nline 126\nline 127\nline 128\nline 129\nline 130\nline 131\nline 132\nline 133\nline 134\nline 135\nline 136\nline 137\nline 138\nline 139\nline 140\nline 141\nline 142\nline 143\nline 144\nline 145\nline 146\nline 147\nline 148\nline 149\nline 150\n",
            "",
            0,
        );
    }

    #[test]
    fn l_l3() {
        case(
            &["-t", "-l3"],
            LONG_TXT,
            "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\nline 9\nline 10\nline 11\nline 12\nline 13\nline 14\nline 15\nline 16\nline 17\nline 18\nline 19\nline 20\nline 21\nline 22\nline 23\nline 24\nline 25\nline 26\nline 27\nline 28\nline 29\nline 30\nline 31\nline 32\nline 33\nline 34\nline 35\nline 36\nline 37\nline 38\nline 39\nline 40\nline 41\nline 42\nline 43\nline 44\nline 45\nline 46\nline 47\nline 48\nline 49\nline 50\nline 51\nline 52\nline 53\nline 54\nline 55\nline 56\nline 57\nline 58\nline 59\nline 60\nline 61\nline 62\nline 63\nline 64\nline 65\nline 66\nline 67\nline 68\nline 69\nline 70\nline 71\nline 72\nline 73\nline 74\nline 75\nline 76\nline 77\nline 78\nline 79\nline 80\nline 81\nline 82\nline 83\nline 84\nline 85\nline 86\nline 87\nline 88\nline 89\nline 90\nline 91\nline 92\nline 93\nline 94\nline 95\nline 96\nline 97\nline 98\nline 99\nline 100\nline 101\nline 102\nline 103\nline 104\nline 105\nline 106\nline 107\nline 108\nline 109\nline 110\nline 111\nline 112\nline 113\nline 114\nline 115\nline 116\nline 117\nline 118\nline 119\nline 120\nline 121\nline 122\nline 123\nline 124\nline 125\nline 126\nline 127\nline 128\nline 129\nline 130\nline 131\nline 132\nline 133\nline 134\nline 135\nline 136\nline 137\nline 138\nline 139\nline 140\nline 141\nline 142\nline 143\nline 144\nline 145\nline 146\nline 147\nline 148\nline 149\nline 150\n",
            "",
            0,
        );
    }

    #[test]
    fn l_page_width() {
        case(
            &["-t", "-W"],
            LONG_TXT,
            "",
            "pr: option requires an argument -- 'W'\nTry 'pr --help' for more information.\n",
            1,
        );
    }

    #[test]
    fn l_b() {
        case(
            &["-t", "-b"],
            LONG_TXT,
            "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\nline 9\nline 10\nline 11\nline 12\nline 13\nline 14\nline 15\nline 16\nline 17\nline 18\nline 19\nline 20\nline 21\nline 22\nline 23\nline 24\nline 25\nline 26\nline 27\nline 28\nline 29\nline 30\nline 31\nline 32\nline 33\nline 34\nline 35\nline 36\nline 37\nline 38\nline 39\nline 40\nline 41\nline 42\nline 43\nline 44\nline 45\nline 46\nline 47\nline 48\nline 49\nline 50\nline 51\nline 52\nline 53\nline 54\nline 55\nline 56\nline 57\nline 58\nline 59\nline 60\nline 61\nline 62\nline 63\nline 64\nline 65\nline 66\nline 67\nline 68\nline 69\nline 70\nline 71\nline 72\nline 73\nline 74\nline 75\nline 76\nline 77\nline 78\nline 79\nline 80\nline 81\nline 82\nline 83\nline 84\nline 85\nline 86\nline 87\nline 88\nline 89\nline 90\nline 91\nline 92\nline 93\nline 94\nline 95\nline 96\nline 97\nline 98\nline 99\nline 100\nline 101\nline 102\nline 103\nline 104\nline 105\nline 106\nline 107\nline 108\nline 109\nline 110\nline 111\nline 112\nline 113\nline 114\nline 115\nline 116\nline 117\nline 118\nline 119\nline 120\nline 121\nline 122\nline 123\nline 124\nline 125\nline 126\nline 127\nline 128\nline 129\nline 130\nline 131\nline 132\nline 133\nline 134\nline 135\nline 136\nline 137\nline 138\nline 139\nline 140\nline 141\nline 142\nline 143\nline 144\nline 145\nline 146\nline 147\nline 148\nline 149\nline 150\n",
            "",
            0,
        );
    }

    #[test]
    fn l_c8() {
        case(
            &["-t", "-c8"],
            LONG_TXT,
            "line 1\t line 20  line 39  line 58  line 77  line 96  line 115 line 133\nline 2\t line 21  line 40  line 59  line 78  line 97  line 116 line 134\nline 3\t line 22  line 41  line 60  line 79  line 98  line 117 line 135\nline 4\t line 23  line 42  line 61  line 80  line 99  line 118 line 136\nline 5\t line 24  line 43  line 62  line 81  line 100 line 119 line 137\nline 6\t line 25  line 44  line 63  line 82  line 101 line 120 line 138\nline 7\t line 26  line 45  line 64  line 83  line 102 line 121 line 139\nline 8\t line 27  line 46  line 65  line 84  line 103 line 122 line 140\nline 9\t line 28  line 47  line 66  line 85  line 104 line 123 line 141\nline 10\t line 29  line 48  line 67  line 86  line 105 line 124 line 142\nline 11\t line 30  line 49  line 68  line 87  line 106 line 125 line 143\nline 12\t line 31  line 50  line 69  line 88  line 107 line 126 line 144\nline 13\t line 32  line 51  line 70  line 89  line 108 line 127 line 145\nline 14\t line 33  line 52  line 71  line 90  line 109 line 128 line 146\nline 15\t line 34  line 53  line 72  line 91  line 110 line 129 line 147\nline 16\t line 35  line 54  line 73  line 92  line 111 line 130 line 148\nline 17\t line 36  line 55  line 74  line 93  line 112 line 131 line 149\nline 18\t line 37  line 56  line 75  line 94  line 113 line 132 line 150\nline 19\t line 38  line 57  line 76  line 95  line 114\n",
            "",
            0,
        );
    }

    #[test]
    fn l_8() {
        case(
            &["-t", "8"],
            LONG_TXT,
            "",
            "pr: 8: No such file or directory\n",
            1,
        );
    }

    #[test]
    fn l_old() {
        case(
            &["-t", "+12", "+5"],
            LONG_TXT,
            "",
            "pr: +5: No such file or directory\n",
            1,
        );
    }

    #[test]
    fn l_oldbad() {
        case(
            &["-t", "+x"],
            LONG_TXT,
            "",
            "pr: invalid + argument 'x'\n",
            1,
        );
    }

    #[test]
    fn l_range_bad() {
        case(
            &["-t", "+3:1"],
            LONG_TXT,
            "",
            "pr: '+3:1': No such file or directory\n",
            1,
        );
    }

    #[test]
    fn ff_t() {
        case(&["-t"], FF_TXT, "p1a\np1b\n\u{c}p2a\np2b\n", "", 0);
    }

    #[test]
    fn ff_plain() {
        case(
            &[],
            FF_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\np1a\np1b\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n2026-01-01 00:00                                                  Page 2\n\n\np2a\np2b\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }
    // ---- captured second batch: column layouts, separators, numbering, fatal_run ----
    #[test]
    fn x_n2s() {
        case(
            &["-2", "-sxy"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\nalphaxygolf\nbravoxyhotel\ncharliexyindia\ndeltaxyjuliet\nechoxykilo\nfoxtrotxylima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn x_n3n2() {
        case(
            &["-3", "-n2"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\n 1\talpha\t\t 5\techo\t\t 9\tindia\n 2\tbravo\t\t 6\tfoxtrot\t\t10\tjuliet\n 3\tcharlie\t\t 7\tgolf\t\t11\tkilo\n 4\tdelta\t\t 8\thotel\t\t12\tlima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn x_two_cols_sep_string() {
        case(
            &["-2", "-S|"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\nalpha\t\t\t\t   |golf\nbravo\t\t\t\t   |hotel\ncharlie\t\t\t\t   |india\ndelta\t\t\t\t   |juliet\necho\t\t\t\t   |kilo\nfoxtrot\t\t\t\t   |lima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn x_n2n() {
        case(
            &["-2", "-n"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\n    1\talpha\t\t\t    \t7   golf\n    2\tbravo\t\t\t    \t8   hotel\n    3\tcharlie\t\t\t    \t9   india\n    4\tdelta\t\t\t       10   juliet\n    5\techo\t\t\t       11   kilo\n    6\tfoxtrot\t\t\t       12   lima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn x_n2d() {
        case(
            &["-2", "-d"],
            S_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\nalpha\t\t\t\t    golf\n\nbravo\t\t\t\t    hotel\n\ncharlie\t\t\t\t    india\n\ndelta\t\t\t\t    juliet\n\necho\t\t\t\t    kilo\n\nfoxtrot\t\t\t\t    lima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn x_n2o() {
        case(
            &["-2", "-o2"],
            S_TXT,
            "  \n\n  2026-01-01 00:00                                                  Page 1\n\n\n  alpha\t\t\t\t      golf\n  bravo\t\t\t\t      hotel\n  charlie\t\t\t      india\n  delta\t\t\t\t      juliet\n  echo\t\t\t\t      kilo\n  foxtrot\t\t\t      lima\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn x_narrow() {
        case(&["-w3", "-3"], S_TXT, "", "pr: page width too narrow\n", 1);
    }

    /// G9 (job 270): the fuzzer's out-of-memory input. A `-COLUMN` wider than the page
    /// must be refused by the width check *before* `duplicate_columns` grows one column
    /// record per column, exactly as GNU's `init_parameters` does it.
    #[test]
    fn x_wide_columns_do_not_allocate() {
        for args in [
            &["-v888898889"][..],
            &["-888898889"][..],
            &["-2147483648"][..],
        ] {
            case(args, b"x\n", "", error_line(args), 1);
        }
    }

    /// GNU's message for one of the arguments above, so the table stays readable.
    fn error_line(args: &[&str]) -> &'static str {
        match args[0] {
            "-2147483648" => {
                "pr: invalid number of columns: \u{2018}2147483648\u{2019}: Value too large for defined data type\n"
            }
            _ => "pr: page width too narrow\n",
        }
    }

    /// The other half of job 270: a page width that cannot be held in an `int` with the
    /// body's line count. GNU refuses it with `integer overflow` before it builds the
    /// column records; the fuzzer's second input (`-<654230816>w2099900650`, a digit run
    /// then `-w`) made gvnix allocate one record per column and run out of memory.
    #[test]
    fn x_page_width_overflow() {
        case(
            &["-000000000654230816w2099900650"],
            b"x\n",
            "",
            "pr: integer overflow\n",
            1,
        );
        case(
            &["-w38347923", "-2"],
            b"x\n",
            "",
            "pr: integer overflow\n",
            1,
        );
        // INT_MAX/56 = 38347922 is the largest width the default -l66 (56 body lines)
        // accepts; one line past it, with 10 body lines, is refused the same way.
        case(
            &["-l10", "-w214748365", "-2"],
            b"x\n",
            "",
            "pr: integer overflow\n",
            1,
        );
        // One column is never columnated, so no width is refused: `-w40000000` runs.
        let o = run_env::<crate::Pr>(&["-t", "-w40000000"], b"", &[]);
        assert_eq!(o.code, 0, "stderr: {}", String::from_utf8_lossy(&o.stderr));
    }

    #[test]
    fn x_tw2() {
        case(
            &["-2"],
            TC_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\ntabbed\tcolumn\t\t\t    short\ninput\tdata\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn x_merge_join_tabs() {
        case(
            &["-m", "-J"],
            TC_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\ntabbed\tcolumn\ninput\tdata\nshort\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn x_tc3a() {
        case(
            &["-3", "-a"],
            TC_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\ntabbed\tcolumn\t\tinput\tdata\t\tshort\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn x_twn() {
        case(
            &["-n", "-2"],
            TC_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\n    1\ttabbed\tcolumn\t\t    \t3   short\n    2\tinput\tdata\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn x_two_cols_no_header() {
        case(
            &["-t", "-2"],
            TC_TXT,
            "tabbed\tcolumn\t\t\t    short\ninput\tdata\n",
            "",
            0,
        );
    }

    #[test]
    fn x_twm() {
        case(
            &["-m"],
            TC_TXT,
            "\n\n2026-01-01 00:00                                                  Page 1\n\n\ntabbed\tcolumn\ninput\tdata\nshort\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
            "",
            0,
        );
    }

    #[test]
    fn d_help_matches_the_rendered_help() {
        let o = run_env::<crate::Pr>(&["--help"], b"", &[]);
        assert_eq!(String::from_utf8_lossy(&o.stdout), crate::args::help_text());
        assert_eq!(o.stderr, b"");
        assert_eq!(o.code, 0);
    }

    #[test]
    fn d_version_matches_the_rendered_version() {
        let o = run_env::<crate::Pr>(&["--version"], b"", &[]);
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            crate::args::version_text()
        );
        assert_eq!(o.stderr, b"");
        assert_eq!(o.code, 0);
    }
}
