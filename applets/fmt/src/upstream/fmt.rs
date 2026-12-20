// upstream: vendor/uutils-coreutils/src/uu/fmt/src/fmt.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// "This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code." (MIT)
// The formatter: a transcription of GNU coreutils 9.4 `src/fmt.c` (the whole algorithm —
// paragraph reading, the quadratic cost model, the backward dynamic program and the
// output side), not of uutils' `uu_fmt` linebreaker.
//
// [fresh: transcribed from GNU coreutils 9.4 `src/fmt.c` (commit-pinned tarball in
// `vendor/`'s companion notes; see UPSTREAM.md). The vendored uutils `fmt.rs` /
// `linebreak.rs` / `parasplit.rs` implement the Knuth–Plass cost model (cubic badness,
// `BAD_MULT = 200`), which is a different paragraph-breaker: on corpus prose it breaks
// lines where GNU 9.4 does not (the `gnu-diff` matrix compares against the reference
// binary). The spec card §1.1 says GNU wins where the two differ, so the reference
// algorithm is transcribed here instead of reusing the vendored one; what survives of
// the vendored code is the byte-width convention (`char_width` counts UTF-8 bytes, as
// GNU's non-multibyte `fmt` does) and the test port.
//
// Every C function below keeps its name and its line order; the comment on each gives
// the `fmt.c` line range it came from. `getc`/`EOF` stay `i32` (-1 = EOF) so the C
// control flow reads the same; columns and lengths are `i64` (C `int`, widened so a
// hostile input cannot overflow — C would have undefined behaviour there, GNU's own
// behaviour on such input is not part of the contract). Costs are `i64` (C `long int`)
// with wrapping arithmetic, which agrees with C wherever C does not overflow.

use std::io;

// ---- fmt.c:42-124: the constants ----

/// `typedef long int COST;` (fmt.c:63)
pub type Cost = i64;
/// `#define MAXCOST TYPE_MAXIMUM (COST)` (fmt.c:65)
pub const MAXCOST: Cost = i64::MAX;
/// `#define SQR(n) ((n) * (n))` (fmt.c:67)
const fn sqr(n: i64) -> i64 {
    n.wrapping_mul(n)
}
/// `#define EQUIV(n) SQR ((COST) (n))` (fmt.c:68)
const fn equiv(n: i64) -> i64 {
    sqr(n)
}
/// `#define SHORT_COST(n) EQUIV ((n) * 10)` (fmt.c:71)
const fn short_cost(n: i64) -> Cost {
    sqr(n.wrapping_mul(10))
}
/// `#define RAGGED_COST(n) (SHORT_COST (n) / 2)` (fmt.c:74)
const fn ragged_cost(n: i64) -> Cost {
    short_cost(n) / 2
}
/// `#define LINE_COST EQUIV (70)` (fmt.c:77)
const LINE_COST: Cost = equiv(70);
/// `#define WIDOW_COST(n) (EQUIV (200) / ((n) + 2))` (fmt.c:81)
const fn widow_cost(n: i64) -> Cost {
    equiv(200) / (n + 2)
}
/// `#define ORPHAN_COST(n) (EQUIV (150) / ((n) + 2))` (fmt.c:85)
const fn orphan_cost(n: i64) -> Cost {
    equiv(150) / (n + 2)
}
/// `#define SENTENCE_BONUS EQUIV (50)` (fmt.c:88)
const SENTENCE_BONUS: Cost = equiv(50);
/// `#define NOBREAK_COST EQUIV (600)` (fmt.c:95)
const NOBREAK_COST: Cost = equiv(600);
/// `#define PAREN_BONUS EQUIV (40)` (fmt.c:98)
const PAREN_BONUS: Cost = equiv(40);
/// `#define PUNCT_BONUS EQUIV(40)` (fmt.c:101)
const PUNCT_BONUS: Cost = equiv(40);
/// `#define LINE_CREDIT EQUIV(3)` (fmt.c:104)
const LINE_CREDIT: Cost = equiv(3);
/// `#define MAXWORDS 1000` (fmt.c:113)
pub const MAX_WORDS: i64 = 1000;
/// `#define MAXCHARS 5000` (fmt.c:114)
pub const MAX_CHARS: i64 = 5000;
/// `#define TABWIDTH 8` (fmt.c:124)
const TABWIDTH: i64 = 8;
/// `#define DEF_INDENT 3` (fmt.c:50)
const DEF_INDENT: i64 = 3;

/// fmt.c:118-120: the three one-byte character classes the word scanner uses. `strchr`
/// over a literal, in the C locale, so ASCII only — bytes >= 0x80 never match.
fn isopen(c: u8) -> bool {
    b"(['`\"".contains(&c)
}
fn isclose(c: u8) -> bool {
    b")]'\"".contains(&c)
}
fn isperiod(c: u8) -> bool {
    b".?!".contains(&c)
}
/// The C locale's `ispunct`: printable, neither alphanumeric nor space.
fn ispunct(c: u8) -> bool {
    matches!(c, 0x21..=0x2F | 0x3A..=0x40 | 0x5B..=0x60 | 0x7B..=0x7E)
}

// ---- fmt.c:130-165: the word descriptor ----

/// One word of the paragraph buffer. C holds `char const *text` into `parabuf`; here the
/// offset of that text in the buffer stands in for the pointer. `next_break` is the index
/// of the next word of the line (C: a `WORD *`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Word {
    /// offset of the word's text in the paragraph buffer
    pub text: i64,
    /// `int length` — the word's length in bytes
    pub length: i64,
    /// `int space` — the size of the following space
    pub space: i64,
    /// `unsigned int paren:1` — starts with an open paren
    pub paren: bool,
    /// `unsigned int period:1` — ends in `[.?!])*`
    pub period: bool,
    /// `unsigned int punct:1` — ends in punctuation
    pub punct: bool,
    /// `unsigned int final:1` — end of sentence
    pub final_: bool,
    /// `int line_length` — length of the best line starting here
    pub line_length: i64,
    /// `COST best_cost` — cost of the best paragraph starting here
    pub best_cost: Cost,
    /// `WORD *next_break` — break which achieves `best_cost` (word index)
    pub next_break: i64,
}

// ---- the option values (fmt.c:168-213) ----

/// The resolved option values the formatter needs. `prefix` holds the trimmed prefix
/// bytes; `prefix_full_length` is the length of the prefix option before its trailing
/// blanks were trimmed (C keeps both, and the paragraph rules use the untrimmed one —
/// fmt.c:456-472 `set_prefix`).
#[derive(Clone, Debug)]
pub struct Opts {
    /// `crown` (`-c`)
    pub crown: bool,
    /// `tagged` (`-t`)
    pub tagged: bool,
    /// `split` (`-s`)
    pub split: bool,
    /// `uniform` (`-u`)
    pub uniform: bool,
    /// `prefix` — the trimmed prefix bytes
    pub prefix: Vec<u8>,
    /// `prefix_lead_space` — leading blanks trimmed off the prefix option
    pub prefix_lead_space: i64,
    /// `prefix_full_length` — `strlen` of the prefix before the trailing trim
    pub prefix_full_length: i64,
    /// `prefix_length` — the bytes the prefix matcher consumes and `put_line` prints
    pub prefix_length: i64,
    /// `max_width` (`-w`, default 75, at most `MAXCHARS / 2`)
    pub max_width: i64,
    /// `goal_width` (`-g`, default 93% of the width)
    pub goal_width: i64,
}

/// GNU's `set_prefix` (fmt.c:456-472): trim leading blanks (counting them), then trim
/// trailing blanks from the end. Returns `(lead, bytes, full_length, length)`.
pub fn set_prefix(option: &str) -> (i64, Vec<u8>, i64, i64) {
    let bytes = option.as_bytes();
    let lead = bytes.iter().take_while(|b| **b == b' ').count() as i64;
    let rest = &bytes[lead as usize..];
    let full_length = rest.len() as i64;
    let mut end = rest.len();
    while end > 0 && rest[end - 1] == b' ' {
        end -= 1;
    }
    (lead, rest[..end].to_vec(), full_length, end as i64)
}

/// Why [`ByteSource::take_nonspace`] stopped.
#[derive(Debug)]
enum ScanStop {
    /// on this blank byte, which is consumed and returned
    Space(i32),
    /// end of input (and after a read error, as `getc`'s EOF is)
    Eof,
    /// `out` reached its limit; the byte at the reader stays unconsumed
    Limit,
}

// ---- the output sink ----

/// Where the formatter's bytes go: raw runs of the output stream, whatever line
/// boundaries fall inside them. Answers `false` when the reader of our output went
/// away, and the formatter then stops (04 §9).
pub trait Sink {
    fn bytes(&mut self, b: &[u8]) -> bool;
}

/// How much a line may grow in the output buffer before the excess goes out as raw
/// bytes (C streams through stdio's buffer; this keeps the applet's memory bounded on
/// a single huge line — 04 §9). Every line still ends with the `\n` the C code puts
/// there, so the bytes on the wire are identical.
const OUT_CAP: usize = 8192;

// ---- the input source ----

/// The input as `getc` sees it: chunks from the stage input, pulled one at a time and
/// copied into a small buffer (the stage hands out borrowed slices; owning one chunk at
/// a time keeps the borrow local and the memory bounded). A read error is sticky, as
/// glibc's `ferror` is: after it, `getc` keeps answering EOF and the error is reported
/// once, after the paragraph loop ends (fmt.c:497-503).
pub struct ByteSource<'a> {
    chunks: RawChunks<'a>,
    buf: Vec<u8>,
    pos: usize,
    err: Option<io::Error>,
}

/// What [`ByteSource`] pulls from: the stage's chunk iterator in a run, or a list of
/// in-memory slices in the unit tests (a `ChunkIter` is rooted at the stage input and a
/// test cannot fabricate one).
enum RawChunks<'a> {
    Stage(gvnix_applet_api::ChunkIter<'a>),
    #[cfg(test)]
    Slices {
        chunks: std::vec::IntoIter<&'a [u8]>,
        /// one read error, delivered once and then EOF forever, as glibc's `ferror` is
        err: Option<io::Error>,
    },
}

impl RawChunks<'_> {
    fn next_chunk(&mut self) -> Option<io::Result<&[u8]>> {
        match self {
            RawChunks::Stage(c) => c.next_chunk(),
            #[cfg(test)]
            RawChunks::Slices { chunks, err } => match chunks.next() {
                Some(c) => Some(Ok(c)),
                None => err.take().map(Err),
            },
        }
    }
}

impl<'a> ByteSource<'a> {
    pub fn new(chunks: gvnix_applet_api::ChunkIter<'a>) -> Self {
        ByteSource {
            chunks: RawChunks::Stage(chunks),
            buf: Vec::new(),
            pos: 0,
            err: None,
        }
    }

    /// An in-memory source for the unit tests: the slices in order, then an optional
    /// read error where the stage would have returned one.
    #[cfg(test)]
    fn from_slices(chunks: Vec<&'a [u8]>, err: Option<io::Error>) -> Self {
        ByteSource {
            chunks: RawChunks::Slices {
                chunks: chunks.into_iter(),
                err,
            },
            buf: Vec::new(),
            pos: 0,
            err: None,
        }
    }

    /// fmt.c's `getc`: the next byte, or -1 at end of input (and after a read error).
    /// The hot path touches only `pos`/`buf`; the sticky-error check and the chunk
    /// refill live in `refill`, off the per-byte path.
    fn getc(&mut self) -> i32 {
        if self.pos < self.buf.len() {
            let b = self.buf[self.pos];
            self.pos += 1;
            return b as i32;
        }
        let b = self.refill();
        if b != -1 {
            self.pos = 1;
        }
        b
    }

    /// The buffer is exhausted: pull the next chunk (or latch EOF / a read error) and
    /// return its first byte **without consuming it** (`pos` stays 0), so [`getc`] and
    /// [`take_nonspace`] can each decide what "seen" means for that byte.
    fn refill(&mut self) -> i32 {
        if self.err.is_some() {
            return -1;
        }
        loop {
            match self.chunks.next_chunk() {
                None => {
                    self.buf.clear();
                    self.pos = 0;
                    return -1;
                }
                Some(Ok(c)) if !c.is_empty() => {
                    self.buf.clear();
                    self.buf.extend_from_slice(c);
                    self.pos = 0;
                    return self.buf[0] as i32;
                }
                Some(Ok(_)) => continue, // an empty chunk: pull the next one
                Some(Err(e)) => {
                    self.err = Some(e);
                    self.buf.clear();
                    self.pos = 0;
                    return -1;
                }
            }
        }
    }

    /// The word scan in runs instead of per byte (the G10 hot path): copy the non-blank
    /// bytes at the reader into `out`, across chunk boundaries, stopping at the first
    /// blank byte (which **is** consumed and returned — `get_space` takes an already-seen
    /// byte, as fmt.c's `getc` hands it one), at end of input, or once `out` holds
    /// `limit` bytes (the byte there stays unconsumed). get_line's loop checks
    /// `wptr == MAX_CHARS` before every push exactly as fmt.c does; `limit` is that check
    /// turned into the copy bound, so a flush point is never passed.
    fn take_nonspace(&mut self, out: &mut Vec<u8>, limit: usize) -> ScanStop {
        loop {
            if out.len() >= limit {
                return ScanStop::Limit;
            }
            if self.pos >= self.buf.len() && self.refill() == -1 {
                return ScanStop::Eof;
            }
            let start = self.pos;
            let mut i = self.pos;
            while i < self.buf.len() && !c_isspace(self.buf[i]) {
                i += 1;
            }
            out.extend_from_slice(&self.buf[start..i]);
            if i < self.buf.len() {
                let b = self.buf[i] as i32;
                self.pos = i + 1;
                return ScanStop::Space(b);
            }
            self.pos = i;
            // The chunk ended exactly at a word boundary: pull the next one.
        }
    }

    /// The read error, once (fmt.c's `ferror` check after the paragraph loop).
    pub fn take_error(&mut self) -> Option<io::Error> {
        self.err.take()
    }
}

// ---- the formatter ----

/// What one `fmt(FILE *)` call ended with.
#[derive(Debug)]
pub enum FormatOutcome {
    /// the input was read to the end
    Done,
    /// the reader of our output went away (04 §9)
    Stopped,
    /// the input failed to read (`ferror`). GNU reports this as a fixed `read error`
    /// with errno 0 (fmt.c:493-498), discarding the cause, so the variant carries none.
    ReadError,
}

/// The state of one `fmt(FILE *)` call (fmt.c:481-503) and everything the C file keeps
/// in statics: the option values, the reader position, the column trackers and the
/// paragraph buffer.
pub struct Formatter<'a, S: Sink + 'a> {
    opts: Opts,
    src: ByteSource<'a>,
    sink: &'a mut S,
    /// `int in_column` — the input column the scanner is at
    in_column: i64,
    /// `int out_column` — the output column the writer is at
    out_column: i64,
    /// `int next_char` — the character the reader stopped on (EOF = -1)
    next_char: i32,
    /// `int next_prefix_indent`
    next_prefix_indent: i64,
    /// `bool tabs` — the input held a tab (fmt.c:208)
    tabs: bool,
    /// `int prefix_indent`
    prefix_indent: i64,
    /// `int first_indent`
    first_indent: i64,
    /// `int other_indent`
    other_indent: i64,
    /// `int last_line_length` — the length of the last line of the previous paragraph
    /// (the raggedness penalty; reset per paragraph, fmt.c:646)
    last_line_length: i64,
    /// `char parabuf[MAXCHARS]` — the paragraph buffer; `wptr` is the write offset
    parabuf: Vec<u8>,
    /// `WORD word[MAXWORDS]`; `wl` is the `word_limit` index. Slot `wl` always exists
    /// (C's fixed array has the spare slot the in-progress word is scanned into, and
    /// `flush_paragraph` adjusts `word_limit` itself — fmt.c:838, 861).
    words: Vec<Word>,
    wptr: i64,
    wl: i64,
    /// the line being built (emitted on `\n`, drained as bytes past [`OUT_CAP`])
    outbuf: Vec<u8>,
    stopped: bool,
}

impl<'a, S: Sink + 'a> Formatter<'a, S> {
    pub fn new(opts: Opts, src: ByteSource<'a>, sink: &'a mut S) -> Self {
        Formatter {
            opts,
            src,
            sink,
            in_column: 0,
            out_column: 0,
            next_char: -1,
            next_prefix_indent: 0,
            tabs: false,
            prefix_indent: 0,
            first_indent: 0,
            other_indent: 0,
            last_line_length: 0,
            parabuf: Vec::with_capacity(MAX_CHARS as usize),
            words: Vec::with_capacity(MAX_WORDS as usize + 1),
            wptr: 0,
            wl: 0,
            outbuf: Vec::with_capacity(OUT_CAP),
            stopped: false,
        }
    }

    /// `fmt(FILE *)` (fmt.c:481-503): the per-file reset, the paragraph loop, and the
    /// read-error check afterwards. The outcome says whether the run finished, the reader
    /// of our output went away, or the input failed to read.
    pub fn format(&mut self) -> FormatOutcome {
        // `fadvise` (fmt.c:487) is an advice to the kernel with no observable output;
        // skipped. `tabs` and `other_indent` reset per file (pitfall 9).
        self.tabs = false;
        self.other_indent = 0;
        self.next_char = self.get_prefix();
        while !self.stopped && self.get_paragraph() {
            self.fmt_paragraph();
            self.put_paragraph(self.wl);
        }
        // Flush any residual bytes. GNU's stdio flushes at exit, so a partial final line
        // (which only a read error or a vanished reader can leave) still goes out; with no
        // `\n` pending this is a no-op, because every emitted line ends with one.
        if !self.stopped && !self.outbuf.is_empty() {
            self.drain();
        }
        // A partial line can only remain if the reader went away mid-line; GNU keeps
        // writing to a broken pipe and dies on the `atexit` flush, we stop (04 §9).
        if self.stopped {
            FormatOutcome::Stopped
        } else if self.src.take_error().is_some() {
            FormatOutcome::ReadError
        } else {
            FormatOutcome::Done
        }
    }

    // ---- the output side ----

    /// C's `putchar`, into the output buffer. The buffer is a raw byte run: lines are
    /// *not* split at their `\n` on the way out — the wire is the same bytes either way,
    /// and one `Sink` call per 8 KiB instead of per line is what keeps a 100 MB run off
    /// the per-line call path. Past [`OUT_CAP`] the buffer goes out as raw bytes so a
    /// single huge line cannot grow memory with the input (04 §9).
    fn putchar(&mut self, c: u8) {
        if self.stopped {
            return;
        }
        if self.outbuf.len() >= OUT_CAP {
            self.drain();
        }
        self.outbuf.push(c);
    }

    /// Appends a whole run of bytes to the output buffer, draining whenever the buffer
    /// reaches [`OUT_CAP`] — [`put_word`], [`put_space`] and [`put_prefix`] emit their
    /// bytes in one go instead of one [`putchar`] per byte.
    fn put_run(&mut self, b: &[u8]) {
        if self.stopped {
            return;
        }
        let mut off = 0;
        while off < b.len() {
            if self.outbuf.len() >= OUT_CAP {
                self.drain();
                if self.stopped {
                    return;
                }
            }
            let n = (OUT_CAP - self.outbuf.len()).min(b.len() - off);
            self.outbuf.extend_from_slice(&b[off..off + n]);
            off += n;
        }
    }

    fn drain(&mut self) {
        if self.outbuf.is_empty() {
            return;
        }
        let b = std::mem::take(&mut self.outbuf);
        if !self.sink.bytes(&b) {
            self.stopped = true;
        }
    }

    // C's `fwrite (parabuf, …, wptr - parabuf, stdout)` (fmt.c:806) is a raw mid-line run
    // with no `\n` logic. Its byte sources live in `self` (the paragraph buffer or the
    // prefix), so the callers below read the bytes out one at a time and feed them to
    // `putchar`; a borrowed slice would clash with the mutable borrow `putchar` needs.

    /// `put_paragraph` (fmt.c:974-985): the first line at `first_indent`, the rest at
    /// `other_indent`, following the `next_break` chain up to `finish`.
    fn put_paragraph(&mut self, finish: i64) {
        self.put_line(0, self.first_indent);
        let mut w = self.words[0].next_break;
        while w != finish && !self.stopped {
            self.put_line(w, self.other_indent);
            w = self.words[w as usize].next_break;
        }
    }

    /// `put_line` (fmt.c:991-1012): indent, prefix, the words of one line, `\n`.
    fn put_line(&mut self, w: i64, indent: i64) {
        if self.stopped {
            return;
        }
        self.out_column = 0;
        self.put_space(self.prefix_indent);
        self.put_prefix();
        self.out_column += self.opts.prefix_length;
        self.put_space(indent - self.out_column);

        let endline = self.words[w as usize].next_break - 1;
        let mut w = w;
        while w != endline && !self.stopped {
            self.put_word(w);
            self.put_space(self.words[w as usize].space);
            w += 1;
        }
        if !self.stopped {
            self.put_word(w);
        }
        self.last_line_length = self.out_column;
        self.putchar(b'\n');
    }

    /// `put_word` (fmt.c:1016-1026).
    fn put_word(&mut self, w: i64) {
        if self.stopped {
            return;
        }
        let (start, length) = {
            let word = &self.words[w as usize];
            (word.text as usize, word.length)
        };
        let end = start + length as usize;
        if end <= self.parabuf.len() {
            // The paragraph buffer is borrowed for the copy while the rest of `self`
            // (the output buffer, the sink) is borrowed mutably, so it is swapped out
            // for the length of the copy — a pointer move, not a data move.
            let buf = std::mem::take(&mut self.parabuf);
            self.put_run(&buf[start..end]);
            self.parabuf = buf;
        }
        self.out_column += length;
    }

    /// `put_space` (fmt.c:1030-1052): `space` columns of blanks, tabs when the input
    /// held a tab. C's `/` truncates toward zero, as Rust's does.
    fn put_space(&mut self, space: i64) {
        if self.stopped {
            return;
        }
        let space_target = self.out_column + space;
        if self.tabs {
            // C: `space_target / TABWIDTH * TABWIDTH` — truncating toward zero, not
            // flooring; for a negative `space_target` (a prefix longer than the indent)
            // the two differ, and C's value is what the reference prints.
            let tab_target = space_target / TABWIDTH * TABWIDTH;
            if self.out_column + 1 < tab_target {
                while self.out_column < tab_target && !self.stopped {
                    self.putchar(b'\t');
                    self.out_column = (self.out_column / TABWIDTH + 1) * TABWIDTH;
                }
            }
        }
        while self.out_column < space_target && !self.stopped {
            let n = (OUT_CAP - self.outbuf.len()).min((space_target - self.out_column) as usize);
            if n == 0 {
                // the output buffer is full: send what is there and continue
                self.drain();
                continue;
            }
            self.outbuf.resize(self.outbuf.len() + n, b' ');
            self.out_column += n as i64;
        }
    }

    /// `fputs (prefix, stdout)` (fmt.c:1000). The prefix is short (a `-p` argument), so
    /// copying it out of `self.opts` for the borrow is cheaper than any workaround.
    fn put_prefix(&mut self) {
        let n = self.opts.prefix_length as usize;
        if n > 0 && !self.stopped {
            let prefix = self.opts.prefix.clone();
            self.put_run(&prefix);
        }
    }

    // ---- the cost model ----

    /// `base_cost` (fmt.c:918-948): the constant component of breaking before `this`.
    fn base_cost(&self, this: i64) -> Cost {
        let mut cost = LINE_COST;
        if this > 0 {
            let prev = &self.words[(this - 1) as usize];
            if prev.period {
                if prev.final_ {
                    cost = cost.wrapping_sub(SENTENCE_BONUS);
                } else {
                    cost = cost.wrapping_add(NOBREAK_COST);
                }
            } else if prev.punct {
                cost = cost.wrapping_sub(PUNCT_BONUS);
            } else if this > 1 && self.words[(this - 2) as usize].final_ {
                cost = cost.wrapping_add(widow_cost(prev.length));
            }
        }
        let w = &self.words[this as usize];
        if w.paren {
            cost = cost.wrapping_sub(PAREN_BONUS);
        } else if w.final_ {
            cost = cost.wrapping_add(orphan_cost(w.length));
        }
        cost
    }

    /// `line_cost` (fmt.c:954-969): the component of breaking before `next` that
    /// depends on the line length `len`.
    fn line_cost(&self, next: i64, len: i64) -> Cost {
        if next == self.wl {
            return 0;
        }
        let n = self.opts.goal_width - len;
        let mut cost = short_cost(n);
        if self.words[next as usize].next_break != self.wl {
            let n = len - self.words[next as usize].line_length;
            cost = cost.wrapping_add(ragged_cost(n));
        }
        cost
    }

    // ---- the dynamic program ----

    /// `fmt_paragraph` (fmt.c:856-908): the optimal formatting of the whole buffered
    /// paragraph, by backward dynamic programming over the word suffixes.
    fn fmt_paragraph(&mut self) {
        // The sentinel slot `wl` must exist (C's fixed array always has it).
        while (self.words.len() as i64) <= self.wl {
            self.words.push(Word::default());
        }
        self.words[self.wl as usize].best_cost = 0;
        let saved_length = self.words[self.wl as usize].length;
        // The sentinel stands for "the end of the paragraph" and is `max_width` long, so
        // the line-length sum can never be built from it (fmt.c:862, 886-890).
        self.words[self.wl as usize].length = self.opts.max_width;

        let mut start = self.wl - 1;
        while start >= 0 && !self.stopped {
            let mut best = MAXCOST;
            let mut len = if start == 0 {
                self.first_indent
            } else {
                self.other_indent
            };
            // At least one word, however long, in the line (fmt.c:872).
            let mut w = start;
            len += self.words[w as usize].length;
            loop {
                w += 1;
                // Consider breaking before w.
                let mut wcost = self
                    .line_cost(w, len)
                    .wrapping_add(self.words[w as usize].best_cost);
                if start == 0 && self.last_line_length > 0 {
                    wcost = wcost.wrapping_add(ragged_cost(len - self.last_line_length));
                }
                if wcost < best {
                    best = wcost;
                    self.words[start as usize].next_break = w;
                    self.words[start as usize].line_length = len;
                }
                if w == self.wl {
                    break;
                }
                len += self.words[(w - 1) as usize].space + self.words[w as usize].length;
                // C: `while (len < max_width)` — the loop runs until the line is full.
                if len >= self.opts.max_width {
                    break;
                }
            }
            self.words[start as usize].best_cost = best.wrapping_add(self.base_cost(start));
            start -= 1;
        }

        self.words[self.wl as usize].length = saved_length;
    }

    /// `check_punctuation` (fmt.c:779-790): the word's attached punctuation.
    fn check_punctuation(&mut self, w: i64) {
        let start = self.words[w as usize].text as usize;
        let length = self.words[w as usize].length as usize;
        let finish = start + length - 1;
        let buf = &self.parabuf;
        let fin = buf[finish];
        let entry = &mut self.words[w as usize];
        entry.paren = isopen(buf[start]);
        entry.punct = ispunct(fin);
        let mut f = finish;
        while f > start && isclose(buf[f]) {
            f -= 1;
        }
        entry.period = isperiod(buf[f]);
    }

    // ---- the paragraph reader ----

    /// `set_other_indent` (fmt.c:509-527).
    fn set_other_indent(&mut self, same_paragraph: bool) {
        if self.opts.split {
            self.other_indent = self.first_indent;
        } else if self.opts.crown {
            self.other_indent = if same_paragraph {
                self.in_column
            } else {
                self.first_indent
            };
        } else if self.opts.tagged {
            if same_paragraph && self.in_column != self.first_indent {
                self.other_indent = self.in_column;
            } else if self.other_indent == self.first_indent {
                self.other_indent = if self.first_indent == 0 {
                    DEF_INDENT
                } else {
                    0
                };
            }
        } else {
            self.other_indent = self.first_indent;
        }
    }

    /// `get_space` (fmt.c:761-776): skip blanks, keeping `in_column` up to date; a tab
    /// advances to the next multiple of [`TABWIDTH`] and sets `tabs`.
    fn get_space(&mut self, mut c: i32) -> i32 {
        loop {
            if c == b' ' as i32 {
                self.in_column += 1;
            } else if c == b'\t' as i32 {
                self.tabs = true;
                self.in_column = (self.in_column / TABWIDTH + 1) * TABWIDTH;
            } else {
                return c;
            }
            if self.stopped {
                return c;
            }
            c = self.getc();
        }
    }

    /// fmt.c's `getc`: the next input byte, or -1 at end of input (and after a read
    /// error). Delegates to the byte source; every `getc` in the transcription goes
    /// through here so the C control flow reads the same.
    fn getc(&mut self) -> i32 {
        self.src.getc()
    }

    /// `get_prefix` (fmt.c:727-755): the indent and the prefix match of one line.
    /// Returns the first non-blank character after the prefix, or the character that
    /// failed to match.
    fn get_prefix(&mut self) -> i32 {
        self.in_column = 0;
        let ch = self.getc();
        let mut c = self.get_space(ch);
        if self.opts.prefix_length == 0 {
            self.next_prefix_indent = if self.opts.prefix_lead_space < self.in_column {
                self.opts.prefix_lead_space
            } else {
                self.in_column
            };
        } else {
            self.next_prefix_indent = self.in_column;
            let n = self.opts.prefix_length as usize;
            for i in 0..n {
                let pc = self.opts.prefix[i];
                if c != pc as i32 {
                    return c;
                }
                self.in_column += 1;
                if self.stopped {
                    return c;
                }
                c = self.getc();
            }
            c = self.get_space(c);
        }
        c
    }

    /// `same_para` (fmt.c:657-665): could a line starting with `c` belong to the
    /// current paragraph?
    fn same_para(&self, c: i32) -> bool {
        self.next_prefix_indent == self.prefix_indent
            && self.in_column >= self.next_prefix_indent + self.opts.prefix_full_length
            && c != b'\n' as i32
            && c != -1
    }

    /// `copy_rest` (fmt.c:630-655): copy a blank line, or a line that failed the prefix
    /// match, to the output as it is. Returns the character (`\n` or EOF) ending it.
    fn copy_rest(&mut self, mut c: i32) -> i32 {
        self.out_column = 0;
        if self.in_column > self.next_prefix_indent || (c != b'\n' as i32 && c != -1) {
            self.put_space(self.next_prefix_indent);
            // C: `for (s = prefix; out_column != in_column && *s; out_column++)` — the
            // loop also stops once `out_column` has passed `in_column` (a tab jump can
            // overshoot), so `>=` and not `==`.
            let mut col = self.out_column;
            let n = self.opts.prefix_length as usize;
            for i in 0..n {
                if col >= self.in_column {
                    break;
                }
                let s = self.opts.prefix[i];
                self.putchar(s);
                col += 1;
                self.out_column = col;
            }
            if c != -1 && c != b'\n' as i32 {
                self.put_space(self.in_column - self.out_column);
            }
            if c == -1 && self.in_column >= self.next_prefix_indent + self.opts.prefix_length {
                self.putchar(b'\n');
            }
        }
        while c != b'\n' as i32 && c != -1 && !self.stopped {
            self.putchar(c as u8);
            c = self.getc();
        }
        c
    }

    /// `get_line` (fmt.c:674-725): break one line into words, buffering them; a word
    /// longer than the buffer is flushed mid-word, a full buffer of words at the word
    /// limit. Returns the first non-blank character of the next line.
    fn get_line(&mut self, mut c: i32) -> i32 {
        loop {
            // ---- scan the word ----
            // The in-progress word lives in slot `wl` (C: `word_limit->text = wptr`);
            // the slot must exist before it is written (see [`Word`]).
            while (self.words.len() as i64) <= self.wl {
                self.words.push(Word::default());
            }
            self.words[self.wl as usize].text = self.wptr;
            loop {
                if self.wptr == MAX_CHARS {
                    self.set_other_indent(true);
                    self.flush_paragraph();
                    if self.stopped {
                        return c;
                    }
                }
                self.parabuf.push(c as u8);
                self.wptr += 1;
                // The rest of the word goes in one run (fmt.c's inner `while` is a
                // per-byte loop with the same stops; see [`ByteSource::take_nonspace`]).
                // The run appends straight to the buffer, so `wptr` follows its length.
                let before = self.parabuf.len();
                let stop = self
                    .src
                    .take_nonspace(&mut self.parabuf, MAX_CHARS as usize);
                self.wptr += (self.parabuf.len() - before) as i64;
                c = match stop {
                    ScanStop::Space(b) => b,
                    ScanStop::Eof => -1,
                    ScanStop::Limit => self.src.getc(),
                };
                if c == -1 || c_isspace(c as u8) {
                    break;
                }
            }
            let word_len = self.wptr - self.words[self.wl as usize].text;
            self.words[self.wl as usize].length = word_len;
            self.in_column += word_len;
            self.check_punctuation(self.wl);

            // ---- scan the inter-word space ----
            let start = self.in_column;
            c = self.get_space(c);
            self.words[self.wl as usize].space = self.in_column - start;
            self.words[self.wl as usize].final_ = c == -1
                || (self.words[self.wl as usize].period
                    && (c == b'\n' as i32 || self.words[self.wl as usize].space > 1));
            if c == b'\n' as i32 || c == -1 || self.opts.uniform {
                self.words[self.wl as usize].space = if self.words[self.wl as usize].final_ {
                    2
                } else {
                    1
                };
            }
            if self.wl == MAX_WORDS - 2 {
                self.set_other_indent(true);
                self.flush_paragraph();
                if self.stopped {
                    return c;
                }
            }
            self.wl += 1;

            if c == b'\n' as i32 || c == -1 || self.stopped {
                break;
            }
        }
        self.get_prefix()
    }

    /// `get_paragraph` (fmt.c:596-621 in the 9.4 file): skip blank lines and lines the
    /// prefix rules reject, then read one paragraph's lines into the buffer. `false` at
    /// end of input.
    fn get_paragraph(&mut self) -> bool {
        // `last_line_length` resets per paragraph (fmt.c:646).
        self.last_line_length = 0;
        let mut c = self.next_char;

        // Scan (and copy) blank lines, and lines not introduced by the prefix.
        while c == b'\n' as i32
            || c == -1
            || self.next_prefix_indent < self.opts.prefix_lead_space
            || self.in_column < self.next_prefix_indent + self.opts.prefix_full_length
        {
            c = self.copy_rest(c);
            if c == -1 {
                self.next_char = -1;
                return false;
            }
            self.putchar(b'\n');
            if self.stopped {
                return true; // the reader went away; stop anywhere (04 §9)
            }
            c = self.get_prefix();
        }

        // Got a suitable first line for a paragraph.
        self.prefix_indent = self.next_prefix_indent;
        self.first_indent = self.in_column;
        // C keeps `parabuf` as a fixed array and writes at `parabuf[wptr++]`, so resetting
        // `wptr` to 0 overwrites from the front. The Rust buffer grows by `push`, so it
        // must be emptied here too — otherwise the next paragraph's words append after
        // the previous one while their `text` offsets count from 0 (garbled output).
        self.parabuf.clear();
        self.wptr = 0;
        self.wl = 0;
        c = self.get_line(c);
        self.set_other_indent(self.same_para(c));

        // Read the rest of the paragraph (unless split is specified).
        if self.opts.split {
            // empty
        } else if self.opts.crown {
            if self.same_para(c) {
                loop {
                    c = self.get_line(c);
                    if !(self.same_para(c) && self.in_column == self.other_indent) || self.stopped {
                        break;
                    }
                }
            }
        } else if self.opts.tagged {
            if self.same_para(c) && self.in_column != self.first_indent {
                loop {
                    c = self.get_line(c);
                    if !(self.same_para(c) && self.in_column == self.other_indent) || self.stopped {
                        break;
                    }
                }
            }
        } else {
            while self.same_para(c) && self.in_column == self.other_indent {
                c = self.get_line(c);
                if self.stopped {
                    break;
                }
            }
        }

        // The last word of a paragraph always ends a sentence (fmt.c:617) — C writes
        // `(word_limit - 1)->period = (word_limit - 1)->final = true;`. `wl` is at least
        // one unless the reader went away inside the first word.
        if self.wl == 0 {
            self.next_char = c;
            return false;
        }
        let last = (self.wl - 1) as usize;
        self.words[last].period = true;
        self.words[last].final_ = true;
        self.next_char = c;
        true
    }

    /// `flush_paragraph` (fmt.c:794-850): make room in the buffers — either dump the
    /// single over-long word, or format what is buffered, emit up to a low-cost break
    /// near the end, and keep the rest as the start of the next flush.
    fn flush_paragraph(&mut self) {
        // In the special case where it's all one word, just flush it.
        if self.wl == 0 {
            let n = self.wptr as usize;
            for i in 0..n {
                let b = self.parabuf[i];
                self.putchar(b);
            }
            self.parabuf.clear();
            self.wptr = 0;
            return;
        }

        // Otherwise: format what is buffered, find a low-cost break near the end, output
        // to there, and make that the start of the paragraph.
        self.fmt_paragraph();

        // Choose a good split point.
        let mut split_point = self.wl;
        let mut best_break = MAXCOST;
        let mut w = self.words[0].next_break;
        while w != self.wl && !self.stopped {
            let nb = self.words[w as usize].next_break;
            let d = self.words[w as usize]
                .best_cost
                .wrapping_sub(self.words[nb as usize].best_cost);
            if d < best_break {
                split_point = w;
                best_break = d;
            }
            if best_break <= MAXCOST - LINE_CREDIT {
                best_break = best_break.wrapping_add(LINE_CREDIT);
            }
            w = nb;
        }
        self.put_paragraph(split_point);

        // Copy the text of the words down to the start of the buffer. `split_point`
        // itself is included: when the whole paragraph was one line, C's loop below
        // does not run and `split_point` stays `word_limit`, whose `text` is the
        // in-progress word's (set at the start of its scan, fmt.c:687) — that is the
        // text that gets moved.
        let shift = self.words[split_point as usize].text;
        let from = shift as usize;
        let to = self.wptr as usize;
        if from < to {
            self.parabuf.copy_within(from..to, 0);
        }
        self.parabuf.truncate(to - from);
        self.wptr -= shift;

        // Adjust the text pointers (`w <= word_limit`, inclusive) and the word array.
        for w in split_point..=self.wl {
            self.words[w as usize].text -= shift;
        }
        let moved = (self.wl - split_point + 1) as usize;
        self.words
            .copy_within(split_point as usize..=(self.wl as usize), 0);
        self.words.truncate(moved);
        self.wl -= split_point;
    }
}

/// fmt.c's word separator, `c_isspace` (lib/c-ctype.h:300): `' ' \t \n \v \f \r`. The
/// word scan is a do-while — a word's *first* character is always taken, whatever it is
/// — and `get_space` consumes only `' '` and `'\t'`, so a `\r`, `\f` or `\v` after a
/// word ends it without being consumed and starts the next word: that is why the
/// reference prints `a b\r c` unchanged and `one\n\fpage\ntwo` as `one \fpage two`
/// (measured with `cargo xtask gnu-run`, hexdump-verified). Only `'\n'` and EOF end a
/// line. See NOTES.md.
fn c_isspace(c: u8) -> bool {
    ISSPACE[c as usize]
}

/// The table form of [`c_isspace`]: one load per byte on the word-scan hot path instead
/// of a chain of compares.
static ISSPACE: [bool; 256] = {
    let mut t = [false; 256];
    t[b' ' as usize] = true;
    t[b'\t' as usize] = true;
    t[b'\n' as usize] = true;
    t[0x0b] = true;
    t[0x0c] = true;
    t[b'\r' as usize] = true;
    t
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The options `run.rs` builds for the default `fmt` (`fmt.c:390-395`: width 75,
    /// goal 93% of it, no prefix).
    fn opts() -> Opts {
        Opts {
            crown: false,
            tagged: false,
            split: false,
            uniform: false,
            prefix: Vec::new(),
            prefix_lead_space: 0,
            prefix_full_length: 0,
            prefix_length: 0,
            max_width: 75,
            goal_width: 70,
        }
    }

    /// A sink that collects; `stop_after` makes the reader go away after that many
    /// lines, as 04 §9's vanished reader does. The formatter emits raw byte runs, so
    /// "lines" here counts the `\n` bytes seen in `bytes`.
    #[derive(Default)]
    struct Collect {
        out: Vec<u8>,
        stop_after: Option<usize>,
        lines: usize,
    }

    impl Sink for Collect {
        fn bytes(&mut self, b: &[u8]) -> bool {
            self.lines += b.iter().filter(|c| **c == b'\n').count();
            self.out.extend_from_slice(b);
            self.stop_after.is_none_or(|n| self.lines < n)
        }
    }

    fn format_with(
        chunks: Vec<&[u8]>,
        err: Option<io::Error>,
        o: Opts,
        sink: &mut Collect,
    ) -> FormatOutcome {
        let mut f = Formatter::new(o, ByteSource::from_slices(chunks, err), sink);
        f.format()
    }

    fn reflow(chunks: Vec<&'static [u8]>, o: Opts) -> (Vec<u8>, FormatOutcome) {
        let mut sink = Collect::default();
        let outcome = format_with(chunks, None, o, &mut sink);
        (sink.out, outcome)
    }

    const POEM: &[u8] = b"The quick brown fox jumps over the lazy dog.\n\nPack my box with five dozen liquor jugs.\nHow vexingly quick daft zebras jump!\n";

    #[test]
    fn default_reflow_joins_paragraphs_the_way_gnu_does() {
        let (out, outcome) = reflow(vec![POEM], opts());
        assert!(matches!(outcome, FormatOutcome::Done));
        assert_eq!(
            out,
            b"The quick brown fox jumps over the lazy dog.\n\nPack my box with five dozen liquor jugs.  How vexingly quick daft\nzebras jump!\n"
        );
    }

    #[test]
    fn width_rewraps_at_the_width() {
        let mut o = opts();
        o.max_width = 20;
        o.goal_width = 18;
        let (out, _) = reflow(vec![POEM], o);
        assert_eq!(
            out,
            b"The quick brown\nfox jumps over the\nlazy dog.\n\nPack my box with\nfive dozen liquor\njugs.  How vexingly\nquick daft zebras\njump!\n"
        );
    }

    #[test]
    fn split_only_never_joins_two_input_lines() {
        let mut o = opts();
        o.split = true;
        o.max_width = 20;
        o.goal_width = 18;
        let (out, _) = reflow(vec![POEM], o);
        assert_eq!(
            out,
            b"The quick brown\nfox jumps over the\nlazy dog.\n\nPack my box with\nfive dozen liquor\njugs.\nHow vexingly quick\ndaft zebras jump!\n"
        );
    }

    #[test]
    fn tagged_paragraphs_indent_continuations_by_three() {
        let mut o = opts();
        o.tagged = true;
        o.max_width = 20;
        o.goal_width = 18;
        let (out, _) = reflow(vec![POEM], o);
        assert_eq!(
            out,
            b"The quick brown fox\n   jumps over the\n   lazy dog.\n\nPack my box with\n   five dozen\n   liquor jugs.\nHow vexingly quick\n   daft zebras\n   jump!\n"
        );
    }

    #[test]
    fn crown_hangs_the_rest_in() {
        let mut o = opts();
        o.crown = true;
        o.max_width = 8;
        o.goal_width = 7;
        let (out, _) = reflow(vec![b"aaa bbb ccc ddd eee\n"], o);
        assert_eq!(out, b"aaa\nbbb ccc\nddd eee\n");
    }

    #[test]
    fn uniform_spacing_merges_the_sentences() {
        let mut o = opts();
        o.uniform = true;
        let (out, _) = reflow(vec![b"x.  y z\nq.) r\n"], o.clone());
        assert_eq!(out, b"x.  y z q.) r\n");
        // One space after the period is not a sentence end, so nothing changes.
        let (out, _) = reflow(vec![b"x. y z\n"], o);
        assert_eq!(out, b"x. y z\n");
    }

    #[test]
    fn prefix_lines_reflow_together() {
        let mut o = opts();
        let (lead, bytes, full, len) = set_prefix("> ");
        assert_eq!((lead, bytes.clone(), full, len), (0, b">".to_vec(), 2, 1));
        o.prefix = bytes;
        o.prefix_full_length = full;
        o.prefix_length = len;
        o.max_width = 30;
        o.goal_width = 27;
        let (out, _) = reflow(
            vec![b"> Dear Sir,\n> please reformat this mail.\n\n> Best,\n"],
            o,
        );
        assert_eq!(
            out,
            b"> Dear Sir, please reformat\n> this mail.\n\n> Best,\n"
        );
    }

    #[test]
    fn a_word_longer_than_the_width_goes_out_whole() {
        let mut o = opts();
        o.max_width = 10;
        o.goal_width = 9;
        let mut input = vec![b'x'; 100];
        input.push(b'\n');
        let expected = input.clone();
        let (out, _) = reflow(vec![Box::leak(input.into_boxed_slice())], o);
        assert_eq!(out, expected);
    }

    #[test]
    fn a_paragraph_of_two_thousand_words_is_chunked() {
        // fmt.c's MAXWORDS flush: 2000 words cannot sit in one paragraph, and the
        // reference measures 153 output lines for exactly this input (measured).
        let mut text = String::new();
        for i in 0..2000 {
            text.push_str(&format!("w{i} "));
        }
        text.push('\n');
        let leaked: &'static [u8] = Box::leak(text.into_bytes().into_boxed_slice());
        let (out, _) = reflow(vec![leaked], opts());
        assert_eq!(out.iter().filter(|b| **b == b'\n').count(), 153);
        assert!(out.ends_with(b"\n"));
    }

    #[test]
    fn one_huge_line_is_drained_past_the_output_cap() {
        let mut text = vec![b'y'; 20_000];
        text.push(b'\n');
        let leaked: &'static [u8] = Box::leak(text.clone().into_boxed_slice());
        let (out, _) = reflow(vec![leaked], opts());
        assert_eq!(out, text);
    }

    #[test]
    fn tabs_and_carriage_returns_are_bytes_like_gnu_treats_them() {
        let (out, _) = reflow(vec![b" \taaa bbb\n"], opts());
        assert_eq!(out, b"\taaa bbb\n");
        let (out, _) = reflow(vec![b"a b\r\nc d\r\n"], opts());
        assert_eq!(out, b"a b\r c d\r\n");
        // NUL is an ordinary byte (golden fmt-odd-bytes).
        let (out, _) = reflow(vec![b"a\0b c\n"], opts());
        assert_eq!(out, b"a\0b c\n");
    }

    #[test]
    fn widths_count_bytes() {
        let mut o = opts();
        o.max_width = 6;
        o.goal_width = 5;
        let (out, _) = reflow(vec!["\u{e9}\u{e9} \u{e9}\u{e9}\n".as_bytes()], o);
        assert_eq!(out, "\u{e9}\u{e9}\n\u{e9}\u{e9}\n".as_bytes());
    }

    #[test]
    fn blank_lines_survive_and_the_tail_is_kept() {
        let (out, _) = reflow(vec![b"aa bb\n\n\ncc dd\n\n"], opts());
        assert_eq!(out, b"aa bb\n\n\ncc dd\n\n");
    }

    #[test]
    fn empty_input_produces_nothing() {
        let (out, outcome) = reflow(vec![], opts());
        assert!(out.is_empty());
        assert!(matches!(outcome, FormatOutcome::Done));
    }

    #[test]
    fn the_result_is_the_same_when_the_input_arrives_in_small_chunks() {
        // Every third byte its own chunk: the paragraph buffer, the word table and the
        // column trackers must not see a chunk boundary.
        let chunks: Vec<&[u8]> = POEM.chunks(3).collect();
        let (joined, _) = reflow(vec![POEM], opts());
        let (split, _) = reflow(chunks, opts());
        assert_eq!(joined, split);
    }

    #[test]
    fn a_vanished_reader_stops_the_run() {
        let mut o = opts();
        o.max_width = 10;
        let mut sink = Collect {
            stop_after: Some(1),
            ..Default::default()
        };
        let outcome = format_with(vec![POEM], None, o, &mut sink);
        assert!(matches!(outcome, FormatOutcome::Stopped));
        assert!(sink.lines >= 1);
    }

    #[test]
    fn a_read_error_ends_the_run_and_is_reported_once() {
        let err = Some(io::Error::other("read failed"));
        let mut sink = Collect::default();
        let outcome = format_with(vec![b"aa bb cc\n"], err, opts(), &mut sink);
        assert!(matches!(outcome, FormatOutcome::ReadError));
        // The partial paragraph went out; the error itself is `run.rs`'s fixed message.
        assert!(!sink.out.is_empty());
    }

    #[test]
    fn set_prefix_trims_leading_and_trailing_blanks() {
        assert_eq!(set_prefix("  >  "), (2, b">".to_vec(), 3, 1));
        assert_eq!(set_prefix(""), (0, Vec::new(), 0, 0));
        assert_eq!(set_prefix("   "), (3, Vec::new(), 0, 0));
        assert_eq!(set_prefix("// "), (0, b"//".to_vec(), 3, 2));
    }
}
