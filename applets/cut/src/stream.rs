//! The streaming cutters: the same decision procedure as the per-line writers in
//! `crate::upstream::cut`, driven a chunk at a time. This file is ours, so it is not in
//! `src/upstream/`; what it copies is `upstream`'s decisions, one at a time.
// upstream: src/uu/cut/src/cut.rs (`cut_bytes`, `write_line_bytes`, `cut_fields`,
// `cut_fields_with_matcher`, the closure in `cut_fields_implicit_out_delim`) and GNU 9.4
// src/cut.c — `cut_fields`: the field-1 buffering decision at line 299, the `c = 0;` that
// resolves it at 322, and the end-of-record rule at 412-424. Those line numbers are from
// the 9.4 release tarball, read here.
//
// Why they exist (review follow-up 1, point 3): the per-line writers take one whole
// record, so a record has to be in memory. GNU cuts a character at a time and keeps only
// what `cut.c` keeps — field 1, and only when it cannot yet decide whether to print it.
// Peak RSS for one 300 MiB line with no newline, as measured in the review:
//
//     cut -c1        GNU 1.8 MiB    the per-line path 608 MiB
//     cut -d: -f1    GNU 1.8 MiB    the per-line path 908 MiB
//     cut -d: -f2    GNU 301 MiB    the per-line path 908 MiB   (GNU buffers field 1)
//
// The rules are the ones the per-line writers were verified against — the whole
// differential matrix and every golden — and the tests here re-check them chunk by chunk
// against those writers at every boundary, so "the same bytes" is measured, not assumed.

use crate::upstream::{Matcher, Range, Searcher};
use gvnix_applet_api::Output;
use gvnix_applet_api::prelude::Flow;
use gvnix_applet_api::prelude::memchr::memchr;

/// Writes to the stage output, remembering that a closed reader ends the run: after the
/// first `Flow::Stop` the rest of the chunk is dropped rather than reported again — the
/// core reports a failed write, the applet only stops reading (04 §4).
struct Sink<'a> {
    out: &'a mut Output,
    stopped: bool,
}

impl Sink<'_> {
    fn write(&mut self, b: &[u8]) {
        if !b.is_empty() && !self.stopped && self.out.bytes(b) == Flow::Stop {
            self.stopped = true;
        }
    }

    fn flow(&self) -> Flow {
        if self.stopped {
            Flow::Stop
        } else {
            Flow::Continue
        }
    }
}

/// Is `n` (1-based) selected by a sorted, disjoint range list? `cursor` is the first range
/// that can still cover a number at or after the last one asked about, so walking a
/// stream costs one pass over the list. (The list is merged by `super::ranges::merge`,
/// and `--complement` is applied to it in `args::parse`.)
fn covers(ranges: &[Range], cursor: &mut usize, n: usize) -> bool {
    while *cursor < ranges.len() && ranges[*cursor].high < n {
        *cursor += 1;
    }
    *cursor < ranges.len() && ranges[*cursor].low <= n
}

/// The selected bytes of a record stream.
///
/// One pass over the bytes: at each position either one range covers it or none does. A
/// range still open when a chunk ends stays open, so `--output-delimiter` separates
/// ranges and never bytes — which is what makes `-b1-2,3` and a range spanning two chunks
/// the same bytes.
pub struct ByteStream<'a> {
    ranges: &'a [Range],
    out_delim: &'a [u8],
    /// Whether an output delimiter was asked for at all: byte ranges are otherwise
    /// concatenated (upstream's `explicit_delim` and `print_delim` pair).
    explicit: bool,
    term: u8,
    // the record being read
    pos: usize,
    cursor: usize,
    printed: bool,
    /// Which range wrote the last byte. A range that continues across a chunk boundary
    /// is not a new one, so `--output-delimiter` never appears inside it.
    wrote_from: usize,
    saw: bool,
}

impl<'a> ByteStream<'a> {
    pub fn new(ranges: &'a [Range], out_delim: &'a [u8], explicit: bool, term: u8) -> Self {
        Self {
            ranges,
            out_delim,
            explicit,
            term,
            pos: 0,
            cursor: 0,
            printed: false,
            wrote_from: usize::MAX,
            saw: false,
        }
    }

    /// One chunk of input. A terminator inside it ends a record, and the output record is
    /// terminated too: `printf 'a\n\n' | cut -b1` prints `a\n\n` (measured).
    pub fn push(&mut self, chunk: &[u8], out: &mut Output) -> Flow {
        let mut sink = Sink {
            out,
            stopped: false,
        };
        let mut rest = chunk;
        while !rest.is_empty() {
            let end = memchr(self.term, rest).unwrap_or(rest.len());
            let (seg, after) = rest.split_at(end);
            self.select(seg, &mut sink);
            if after.is_empty() {
                break;
            }
            rest = &after[1..];
            // The record is over: what follows starts a new one, and an empty one still
            // gets its terminator (`printf 'a\n\n' | cut -b1` is `a\n\n`, measured).
            self.pos = 0;
            self.cursor = 0;
            self.printed = false;
            self.wrote_from = usize::MAX;
            self.saw = false;
            sink.write(&[self.term]);
        }
        sink.flow()
    }

    /// End of input. The reference terminates the line it prints even when the input left
    /// it unterminated (`printf abc | cut -b 1` prints `a\n`, measured).
    pub fn finish(&mut self, out: &mut Output) -> Flow {
        if !self.saw {
            return Flow::Continue;
        }
        self.saw = false;
        let mut sink = Sink {
            out,
            stopped: false,
        };
        sink.write(&[self.term]);
        sink.flow()
    }

    fn select(&mut self, seg: &[u8], sink: &mut Sink<'_>) {
        if seg.is_empty() {
            return;
        }
        self.saw = true;
        let base = self.pos;
        let end = base + seg.len();
        while self.cursor < self.ranges.len() {
            let r = self.ranges[self.cursor];
            // A range covers the byte indexes [low-1, high) of the record.
            let (lo, hi) = (r.low - 1, r.high);
            if lo >= end {
                break; // this range, and every later one, starts past this segment
            }
            if hi > base {
                let a = lo.max(base) - base;
                let b = hi.min(end) - base;
                if b > a {
                    if self.printed && self.explicit && self.wrote_from != self.cursor {
                        sink.write(self.out_delim);
                    }
                    sink.write(&seg[a..b]);
                    self.printed = true;
                    self.wrote_from = self.cursor;
                }
            }
            if hi >= end {
                break; // still open: it may continue past this segment
            }
            self.cursor += 1;
        }
        self.pos = end;
    }
}

/// The selected fields of a record stream.
///
/// The per-field decisions are upstream's (`cut_fields_with_matcher` when an output
/// delimiter was asked for, the closure in `cut_fields_implicit_out_delim` otherwise): a
/// field is written when its number is in the list; without an output delimiter the
/// input's own delimiter separates two written fields (`cut -f1,3` on `a:b:c` is `a:c`,
/// never `a::c`), and with one the fields are joined by it — including around an *empty*
/// selected field, which is what `printf 'a:' | cut -d: -f1,2 --output-delimiter=X`
/// answers `aX` (measured).
///
/// What `cut.c` adds, and what this type owns, is `buffer_first_field` (`cut.c:299`):
/// field 1 goes to a buffer instead of to the output while the program cannot know whether
/// it will be printed — `buffer_first_field = (suppress_non_delimited ^ !print_kth (1))`.
/// Without that buffer a record with no delimiter could not be printed whole (spec card
/// §7.2) after its prefix had already been written; with an unconditional one every mode
/// would hold a whole field. It is the only buffering either implementation does.
pub struct FieldStream<'a, M: Matcher> {
    ranges: &'a [Range],
    matcher: &'a M,
    delim: &'a [u8],
    out_delim: Option<&'a [u8]>,
    only_delimited: bool,
    term: u8,
    buffer_first: bool,
    // the record being read
    field: usize,
    cursor: usize,
    printing: bool,
    /// A field of this record has been written — even an empty one, as upstream's
    /// `print_delim` counts it. It decides the delimiter echo and every join.
    printed: bool,
    delimited: bool,
    buffering: bool,
    buf: Vec<u8>,
    /// `cut.c`'s `prev_c` (set at 374, advanced at 391 and 397, zeroed at 322 when the
    /// field-1 buffer is resolved). Only its comparison with the terminator matters (see
    /// `term_out`).
    prev: u8,
    saw: bool,
}

impl<'a, M: Matcher> FieldStream<'a, M> {
    /// The delimiter and the terminator must differ: when they are the same byte the input
    /// is one record whose fields are its lines, which
    /// `super::cut::cut_fields_newline_char_delim` handles.
    pub fn new(
        ranges: &'a [Range],
        matcher: &'a M,
        delim: &'a [u8],
        out_delim: Option<&'a [u8]>,
        only_delimited: bool,
        term: u8,
    ) -> Self {
        debug_assert_ne!(delim, &[term]);
        // `cut.c:293-299`:
        // `buffer_first_field = (suppress_non_delimited ^ !print_kth (1));`
        let buffer_first = only_delimited ^ !covers(ranges, &mut 0usize, 1);
        let mut cursor = 0;
        let printing = covers(ranges, &mut cursor, 1);
        Self {
            ranges,
            matcher,
            delim,
            out_delim,
            only_delimited,
            term,
            buffer_first,
            field: 1,
            cursor,
            printing,
            printed: false,
            delimited: false,
            buffering: buffer_first,
            buf: Vec::new(),
            prev: term,
            saw: false,
        }
    }

    pub fn push(&mut self, chunk: &[u8], out: &mut Output) -> Flow {
        let mut sink = Sink {
            out,
            stopped: false,
        };
        // Two cursors over the chunk: the next delimiter (upstream's `Searcher` walks
        // them) and the next terminator (memchr). Each is advanced only when the bytes
        // before it have been handled, so a chunk costs one pass whatever the field count.
        let mut search = Searcher::new(self.matcher, chunk);
        let mut delim = search.next();
        let mut term_at = memchr(self.term, chunk);
        let mut at = 0usize;
        while at < chunk.len() {
            let (stop, after, is_delim) = match (delim, term_at) {
                (Some((f, l)), Some(i)) if f < i => (f, l, true),
                (Some(_), Some(i)) => (i, i + 1, false),
                (Some((f, l)), None) => (f, l, true),
                (None, Some(i)) => (i, i + 1, false),
                (None, None) => {
                    self.bytes(&chunk[at..], &mut sink);
                    break;
                }
            };
            self.bytes(&chunk[at..stop], &mut sink);
            at = after;
            if is_delim {
                self.delimiter(&mut sink);
                delim = search.next();
            } else {
                self.end_record(&mut sink, true);
                term_at = memchr(self.term, &chunk[at..]).map(|p| p + at);
            }
        }
        sink.flow()
    }

    /// End of input: the last record, if there was one, is not terminated.
    pub fn finish(&mut self, out: &mut Output) -> Flow {
        if !self.saw {
            return Flow::Continue;
        }
        let mut sink = Sink {
            out,
            stopped: false,
        };
        self.end_record(&mut sink, false);
        sink.flow()
    }

    fn bytes(&mut self, seg: &[u8], sink: &mut Sink<'_>) {
        if seg.is_empty() {
            return;
        }
        self.saw = true;
        if let Some(&b) = seg.last() {
            self.prev = b; // `seg` is not empty; the last byte is what the record ends on
        }
        if self.buffering {
            self.buf.extend_from_slice(seg);
        } else if self.printing {
            sink.write(seg);
        }
    }

    /// A delimiter ended the current field.
    fn delimiter(&mut self, sink: &mut Sink<'_>) {
        self.delimited = true;
        self.saw = true;
        if self.buffering {
            // `cut.c:322` resolves the buffered field 1 here: print it or drop it, then
            // `c = 0;`, which forgets which byte came before — so the next field's
            // `prev_c` is 0. That reset is what makes `printf 'x:' | cut -z -d: -f2`
            // print nothing at all (see `term_out`).
            self.buffering = false;
            if self.printing {
                sink.write(&self.buf);
                self.printed = true;
            }
            self.buf.clear();
            self.prev = 0;
        } else {
            if self.printing {
                self.printed = true;
            }
            if let Some(&b) = self.delim.last() {
                self.prev = b; // `args::parse` guarantees a delimiter has at least one byte
            }
        }
        // Separate the next field from the last written one when both are written: with an
        // output delimiter asked for, that one; otherwise the input's own delimiter.
        if self.printed && self.selected(self.field + 1) {
            sink.write(self.out_delim.unwrap_or(self.delim));
        }
        self.field += 1;
        self.printing = covers(self.ranges, &mut self.cursor, self.field);
    }

    /// Whether field `n` is selected, without advancing the walk cursor — this asks one
    /// field ahead, which the cursor must not be moved for.
    fn selected(&self, n: usize) -> bool {
        let mut cursor = self.cursor;
        covers(self.ranges, &mut cursor, n)
    }

    /// The end of a record. GNU 9.4 `src/cut.c:412-424`, `cut_fields`:
    ///
    /// ```c
    /// if (found_any_selected_field
    ///     || !(suppress_non_delimited && field_idx == 1))
    ///   {
    ///     /* Make sure the output line is newline terminated.  */
    ///     if (c == line_delim || prev_c != line_delim
    ///         || delim == line_delim)
    ///       {
    ///         if (putchar (line_delim) < 0)
    ///           write_error ();
    ///       }
    ///   }
    /// ```
    ///
    /// `-s` drops a record only when it had exactly one field (`field_idx == 1`, no
    /// delimiter seen). A delimited record with nothing selected is still emitted, empty and
    /// with its terminator; that is the `!self.delimited` split below.
    fn end_record(&mut self, sink: &mut Sink<'_>, terminated: bool) {
        if !self.delimited {
            // A record with no delimiter is printed whole — field 1, which was either
            // streamed while reading (nothing to do) or buffered (write it now) — unless
            // -s drops the record and its terminator with it (spec card §7.2).
            if !self.only_delimited {
                if self.buffering {
                    // the whole record was field 1
                    sink.write(&self.buf);
                }
                sink.write(&[self.term]);
            }
        } else if self.term_out(terminated) {
            sink.write(&[self.term]);
        }
        self.reset();
    }

    /// The second `if` above, `cut.c:418-419`: `if (c == line_delim || prev_c !=
    /// line_delim || delim == line_delim)`. `terminated` says whether the last byte read
    /// (`c`) was the terminator itself, `prev` is `prev_c`, and `delim == [term]` is the
    /// third case — which never reaches this type, because the delimiter-equals-terminator
    /// input is the other path (`upstream::cut::cut_fields_newline_char_delim`).
    ///
    /// The observable consequence, measured: `printf 'x:' | cut -z -d: -f2` prints nothing
    /// at all — that record's delimiter resolved the buffered field 1, which set `c = 0`
    /// (`cut.c:322`), so `prev_c` is 0, and with `-z` the terminator *is* 0. The same shape
    /// with a newline terminator prints an empty line, because 0 is not `\n`.
    fn term_out(&self, terminated: bool) -> bool {
        terminated || self.prev != self.term || self.delim == [self.term]
    }

    fn reset(&mut self) {
        self.field = 1;
        self.cursor = 0;
        self.printing = covers(self.ranges, &mut self.cursor, 1);
        self.buffering = self.buffer_first;
        self.printed = false;
        self.delimited = false;
        self.buf.clear();
        self.prev = self.term;
        self.saw = false;
    }
}

#[cfg(test)]
mod tests {
    //! The streaming machines against the per-line writers they replace, and against the
    //! rows the review measured.

    use super::*;
    use crate::run::ChunkMachine;
    use crate::upstream::ExactMatcher;
    use crate::upstream::list_to_ranges;
    use crate::upstream::{write_fields_line, write_fields_line_implicit, write_line_bytes};
    use gvnix_applet_api::StageIo;
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};

    /// A `Write` whose bytes the test can read back, so an `Output` can be driven
    /// directly instead of running the whole applet.
    #[derive(Clone, Default)]
    struct Tee(Arc<Mutex<Vec<u8>>>);

    impl Write for Tee {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            // not printed: the writes are observed through `taken`
            self.0.lock().expect("tee").extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn stage() -> (StageIo, Arc<Mutex<Vec<u8>>>) {
        let shared = Arc::new(Mutex::new(Vec::new()));
        let io = StageIo::new(
            Box::new(std::io::Cursor::new(Vec::new())),
            Box::new(Tee(shared.clone())),
            Box::new(Tee(shared.clone())),
        );
        (io, shared)
    }

    fn taken(v: &Arc<Mutex<Vec<u8>>>) -> Vec<u8> {
        std::mem::take(&mut *v.lock().expect("tee"))
    }

    fn list(s: &str, complement: bool) -> Vec<Range> {
        list_to_ranges(
            s.as_bytes(),
            complement,
            s.starts_with(|c: char| c.is_ascii_digit()),
        )
        .expect("a valid list")
    }

    /// The records of `input`, each with whether the input terminated it: what
    /// `LineIter` reports, spelled out here because the reference drivers need it.
    fn records(input: &[u8], term: u8) -> Vec<(&[u8], bool)> {
        let mut out = Vec::new();
        let mut rest = input;
        while !rest.is_empty() {
            match memchr(term, rest) {
                Some(i) => {
                    out.push((&rest[..i], true));
                    rest = &rest[i + 1..];
                }
                None => {
                    out.push((rest, false));
                    break;
                }
            }
        }
        out
    }

    /// Feed an input to a machine `chunk` bytes at a time (0 = one chunk), then EOF.
    fn drive(st: &mut impl ChunkMachine, input: &[u8], chunk: usize, io: &mut StageIo) {
        let mut rest = input;
        while !rest.is_empty() {
            let n = if chunk == 0 {
                rest.len()
            } else {
                chunk.min(rest.len())
            };
            assert_eq!(st.push(&rest[..n], io.out()), Flow::Continue);
            rest = &rest[n..];
        }
        assert_eq!(st.finish(io.out()), Flow::Continue);
    }

    fn stream_bytes(input: &[u8], rs: &[Range], od: &[u8], term: u8, chunk: usize) -> Vec<u8> {
        let explicit = !od.is_empty();
        let (mut io, got) = stage();
        let mut st = ByteStream::new(rs, if explicit { od } else { b"\t" }, explicit, term);
        drive(&mut st, input, chunk, &mut io);
        drop(io); // the stage flushes its writer on drop
        taken(&got)
    }

    /// What this applet ran before the review's memory measurement: `write_line_bytes`
    /// once per record, then the terminator.
    fn per_line_bytes(input: &[u8], rs: &[Range], od: &[u8], term: u8) -> Vec<u8> {
        let explicit = !od.is_empty();
        let mut out = Vec::new();
        for (rec, _) in records(input, term) {
            write_line_bytes(
                rec,
                &mut out,
                rs,
                if explicit { od } else { b"\t" },
                explicit,
            )
            .expect("write");
            out.push(term);
        }
        out
    }

    fn stream_fields(
        input: &[u8],
        rs: &[Range],
        delim: &[u8],
        od: Option<&[u8]>,
        only_delimited: bool,
        term: u8,
        chunk: usize,
    ) -> Vec<u8> {
        let m = ExactMatcher::new(delim);
        let (mut io, got) = stage();
        let mut st = FieldStream::new(rs, &m, delim, od, only_delimited, term);
        drive(&mut st, input, chunk, &mut io);
        drop(io); // the stage flushes its writer on drop
        taken(&got)
    }

    fn per_line_fields(
        input: &[u8],
        rs: &[Range],
        delim: &[u8],
        od: Option<&[u8]>,
        only_delimited: bool,
        term: u8,
    ) -> Vec<u8> {
        let m = ExactMatcher::new(delim);
        let mut out = Vec::new();
        for (rec, terminated) in records(input, term) {
            let mut line = Vec::new();
            let produced = match od {
                Some(d) => write_fields_line(rec, &mut line, &m, rs, only_delimited, d),
                None => {
                    write_fields_line_implicit(rec, &mut line, &m, rs, only_delimited, terminated)
                }
            }
            .expect("write");
            if produced {
                out.extend_from_slice(&line);
                out.push(term);
            }
        }
        out
    }

    const DATA: &[&str] = &[
        "",
        "\n",
        "a\n",
        "a",
        "a\nb\n",
        "a\nb",
        ":::",
        ":x:",
        "x::",
        "a:b:c\n1:2:3:4\nnodelim\n::\n",
        "a\tb\tc\n\t\n\nx\ty",
        ",,,\n,\n",
        "\u{e9}\u{20ac}\nxy\n",
        "a b c d e f g h i j k l\n",
    ];

    const LISTS: &[&str] = &[
        "1", "2", "3", "1,3", "-2", "2-", "1-2,4", "-7,8", "3,1", "2-3,4", "1-1,2", "5-",
    ];

    const CHUNKS: &[usize] = &[0, 1, 2, 3, 5, 8, 13, 64];

    #[test]
    fn bytes_match_the_per_line_writer() {
        for data in DATA {
            for spec in LISTS {
                for complement in [false, true] {
                    let rs = list(spec, complement);
                    for od in [&b""[..], &b"X"[..], &b"\t"[..]] {
                        for term in [b'\n', 0] {
                            let input = data.as_bytes();
                            for chunk in CHUNKS {
                                let got = stream_bytes(input, &rs, od, term, *chunk);
                                let want = per_line_bytes(input, &rs, od, term);
                                assert_eq!(
                                    got, want,
                                    "bytes: {data:?} list={spec} complement={complement} \
                                     od={od:?} term={term:?} chunk={chunk}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn fields_match_the_per_line_writer() {
        for data in DATA {
            for spec in LISTS {
                for complement in [false, true] {
                    let rs = list(spec, complement);
                    for delim in [&b":"[..], &b","[..], &b"\t"[..]] {
                        for od in [None, Some(&b""[..]), Some(&b"X"[..])] {
                            for only_delimited in [false, true] {
                                let input = data.as_bytes();
                                for chunk in CHUNKS {
                                    let got = stream_fields(
                                        input,
                                        &rs,
                                        delim,
                                        od,
                                        only_delimited,
                                        b'\n',
                                        *chunk,
                                    );
                                    let want = per_line_fields(
                                        input,
                                        &rs,
                                        delim,
                                        od,
                                        only_delimited,
                                        b'\n',
                                    );
                                    assert_eq!(
                                        got, want,
                                        "fields: {data:?} list={spec} complement={complement} \
                                         delim={delim:?} od={od:?} -s={only_delimited} chunk={chunk}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
