//! The merge: read the two inputs in turn, buffer at most one equal-key group per side,
//! and write each pair.
//!
//! The algorithm is GNU's `join` (`src/join.c:630-719`) step for step: compare the first
//! line of each current group, print the unpairable one of the smaller side and step that
//! side, and on equality extend both groups while their keys still match, print the
//! cross product, and start the next group from the line that broke the match (which is
//! the reference's `SWAPLINES`, `src/join.c:700-712`). The order check runs where the
//! reference runs it — inside `get_line`, gated on `seen_unpairable` and at most once
//! per input (`src/join.c:236-262`) — and for the tail ends of both inputs after the
//! merge (`src/join.c:714-758`). One group per side is all that is ever held
//! (spec card §7.2), and both sides are read in turn (02 §2.4): the diamond test in
//! `tests/diamond.rs` proves it.
//!
//! This file is fresh code (08 §1.1 approach 4): upstream's `State`/`Repr` hold their own
//! `BufReader` over `std::io`/`std::fs` and write to the process's stdout, both forbidden
//! here (04 §7), and upstream's loop, key comparison and `-o auto` answer differently
//! from the reference in the ways listed in UPSTREAM.md. Only the pure parts are reused
//! (the field splitter, the case-folded comparison), in `src/upstream/join.rs`.

use crate::args::{CheckOrder, Display, JoinArgs, Spec};
use crate::upstream::join::Split;
use crate::upstream::join::{cmp_folded, key_edge, push_field_ranges};
use gvnix_applet_api::prelude::*;
use std::cmp::Ordering;
use std::cmp::min;
use std::io;

/// The name of the second input port (`AppletMeta.inputs`, 04 §2.1). The core wires port 0
/// to the first; on a diamond it wires both (02 §2.4), which is when `-` on the right
/// side is that port rather than a second handle on the stage input.
const RIGHT: &str = "right";

/// How much the text fast path collects before handing it to the port: one write
/// per line reaches the port as a call of its own, which is what the reference does
/// not do (`stdio` buffers it and flushes at `close (stdout)`, `src/join.c:1160-1163`).
/// On a terminal this is not enough: glibc line-buffers there, so a batch kept until it
/// fills shows nothing while an endless input waits — `Eng.terminal` hands it over after
/// every line instead (04 §9.1, api-0.78).
const BATCH: usize = 1 << 16;

/// One line of input: its bytes without the terminator, and the ranges of its fields
/// (`struct line`, `src/join.c:60-73`).
#[derive(Clone)]
struct Entry {
    bytes: Vec<u8>,
    fields: Vec<(u32, u32)>,
}

/// The bytes of field `i`, empty when the line has no such field: `keycmp` uses
/// `beg = nullptr, len = 0` there, and `prfield` prints the filler for a missing field
/// and for an empty one alike (`src/join.c:190-217`, `:310-325`).
fn field_bytes(e: &Entry, i: usize) -> &[u8] {
    let r = e.fields.get(i).map(|(s, t)| (*s as usize, *t as usize));
    match r {
        Some((s, t)) => &e.bytes[s..t],
        None => &e.bytes[0..0],
    }
}

/// Where one side reads from: an `Input` from `StageIo::open_operands` (an operand opened
/// as a file, or a handle sharing the stage input for `-`), or one of the stage's named
/// ports (04 §4).
enum Source {
    File(Input),
    Port(&'static str),
}

/// One input side: its reader, its current group and the history the order check needs.
struct Side {
    src: Source,
    /// The operand as given: the message of a failed open, and the `%s` of the
    /// not-sorted diagnostic (`g_names`, `src/join.c:246-249`).
    name: OsString,
    /// This side's join field (`join_field_1` / `join_field_2` for this file).
    key: usize,
    /// The current group of lines with equal keys (`struct seq`), plus the line whose key
    /// differs: GNU keeps that line in `seq` and swaps it into slot 0
    /// (`src/join.c:700-712`), which this split expresses without the swap.
    group: Vec<Entry>,
    pending: Option<Entry>,
    /// The join field of the last line read: the first half of the order check.
    /// Only the key is kept, because `check_order` compares nothing else
    /// (`src/join.c:398-425`); the reference holds the whole previous line because
    /// its `keycmp` may be given any field, and copying an `Entry` per line here
    /// costs an allocation and two copies (G10).
    prev_key: Vec<u8>,
    /// `prevline[which - 1] != NULL`.
    have_prev: bool,
    /// `line_no[which - 1]`, this input's own count for the diagnostic.
    line_no: u64,
    /// `issued_disorder_warning[which - 1]`.
    warned: bool,
    /// A fatal order error: the run ends (`src/join.c:243-245`).
    stop: bool,
    /// A read failure: its errno and the strerror text (`src/join.c:648-650`). The
    /// `io::Error` itself cannot be kept: it is not `Clone`, and the chunk it failed
    /// on borrows the input it came from (04 §4).
    err: Option<(i64, String)>,
    /// This input ended.
    eof: bool,
    /// The line terminator of this run (`eolchar`).
    term: u8,
    /// The bytes read past the last line taken: `Input` hands out a chunk at a time and
    /// considers it consumed, so what the next line still needs is kept here.
    buf: Vec<u8>,
    pos: usize,
    /// The group buffers this side released: the reference keeps its line buffers
    /// for the same reason (`freeline`/`spareline`, `src/join.c:664-672`). The most
    /// recently released one is kept apart, because that is the buffer the next
    /// line is read into.
    spare: Option<Entry>,
    pool: Vec<Entry>,
}

impl Side {
    /// Drop the bytes already taken and append the next non-empty chunk; false at end of
    /// input. A read failure sets `err`: the reference reports `read error` with the errno
    /// and exits, without naming the file (`src/join.c:648-650`).
    fn fetch(&mut self, io: &mut StageIo) -> bool {
        if self.pos >= self.buf.len() {
            self.buf.clear();
        } else if self.pos > 0 {
            self.buf.drain(..self.pos);
        }
        self.pos = 0;
        match &mut self.src {
            Source::File(inp) => {
                let mut it = inp.chunks();
                push_chunk(&mut self.buf, &mut self.err, it.next_chunk())
            }
            Source::Port(p) => {
                let mut it = io.input_named(p).chunks();
                push_chunk(&mut self.buf, &mut self.err, it.next_chunk())
            }
        }
    }

    /// Whether this side stopped: a failed read, reported once here so that its message
    /// follows the output written before it (`err_record` flushes the stage output first,
    /// 04 §0 api-0.14), or a fatal order check.
    fn ended(&mut self, io: &mut StageIo) -> bool {
        let bad = match &self.err {
            Some(v) => {
                let e = io::Error::from_raw_os_error(v.0 as i32);
                io.err_record(
                    ErrRecord::new(crate::Join::META.name, format!("read error: {}", v.1)).io(&e),
                );
                true
            }
            None => false,
        };
        if bad {
            return true;
        }
        self.stop
    }

    /// Read one line and split it into fields (`get_line`'s `readlinebuffer_delim` and
    /// `xfields`, `src/join.c:644-653`). The bytes go straight into the entry's own
    /// buffer, and the field ranges into the entry's own list: a separate line buffer
    /// would copy every line twice, and a returned `Vec` of ranges would allocate once
    /// per line (G10); the reference appends fields into the line's array.
    fn read_line(&mut self, split: Split, io: &mut StageIo) -> Option<Entry> {
        let mut e = self.take_slot();
        e.bytes.clear();
        loop {
            let rest = &self.buf[self.pos..];
            if let Some(i) = find_byte(self.term, rest) {
                e.bytes.extend_from_slice(&rest[..i]);
                self.pos += i + 1;
                break;
            }
            e.bytes.extend_from_slice(rest);
            self.pos = self.buf.len();
            if !self.fetch(io) {
                if e.bytes.is_empty() {
                    self.pool.push(e);
                    self.eof = true;
                    return None;
                }
                break;
            }
        }
        self.line_no += 1;
        e.fields.clear();
        push_field_ranges(split, &e.bytes, &mut e.fields);
        Some(e)
    }

    /// `get_line` in full (`src/join.c:644-662`): the read, then `check_order` against the
    /// previous line of this input, then that line becomes the new previous one.
    fn get_line(&mut self, eng: &mut Eng, io: &mut StageIo) -> Option<Entry> {
        let e = match self.read_line(eng.split, io) {
            None => {
                return None;
            }
            Some(e) => e,
        };
        // The reference reaches `check_order` only where its gate allows (`src/join.c:
        // 398-403`): with `--check-order` always, in the default mode only once a line
        // has been seen unpairable. Asking the same here keeps both the call and the
        // previous key out of the lines that can never be checked (G10: the card's
        // benchmark is one line pair per iteration).
        let gated = eng.a.check_order == CheckOrder::Enabled
            || (eng.a.check_order == CheckOrder::Default && eng.seen_unpairable);
        if gated && order_check(self, &e, eng, io) {
            self.stop = true;
            return Some(e);
        }
        if gated {
            self.remember_prev(field_bytes(&e, self.key));
        }
        Some(e)
    }

    /// The key of a line, kept for the order check of the next one
    /// (`prevline[which - 1] = line`, `src/join.c:658-660`).
    fn remember_prev(&mut self, key: &[u8]) {
        self.prev_key.clear();
        self.prev_key.extend_from_slice(key);
        self.have_prev = true;
    }

    /// The join field of the last line this side read — its `pending` if it has one,
    /// else the last line of its group — recorded as the `prevline` of the next read
    /// (`src/join.c:654-660`). Needed when the default mode's gate opens: the
    /// reference has kept every side's previous line since the first read, while this
    /// applet records one only where a check can happen (G10: the card's benchmark is
    /// one line pair per iteration, and its keys never go unpairable).
    fn remember_prev_last(&mut self) {
        let last: &[u8] = match &self.pending {
            Some(v) => field_bytes(v, self.key),
            None => match &self.group.last() {
                Some(v) => field_bytes(v, self.key),
                None => {
                    return;
                }
            },
        };
        // The key borrows this side, which recording it writes into: one copy, on the
        // one path that reaches here (G10: the card's benchmark never does).
        let key = last.to_vec();
        self.prev_key = key;
        self.have_prev = true;
    }

    /// An entry: the buffer this side freed last, else one from the pool, else a new
    /// one — as `get_line` does with its `spareline` (`src/join.c:644-648`).
    fn take_slot(&mut self) -> Entry {
        if let Some(e) = self.spare.take() {
            return e;
        }
        if let Some(e) = self.pool.pop() {
            return e;
        }
        Entry {
            bytes: Vec::<u8>::new(),
            fields: Vec::<(u32, u32)>::new(),
        }
    }

    /// Release the current group's buffers (`initseq`, `seq.count = 0`).
    fn drop_group(&mut self) {
        // The buffers are cleared by whoever takes the entry again (`read_line`),
        // not here: doing it in both places is two passes over the group per line.
        // The count is taken first because a loop that holds `self.group` would stop
        // `self.free` from touching the rest of the side.
        let n = self.group.len();
        for _ in 0..n {
            let e = match self.group.pop() {
                None => {
                    break;
                }
                Some(e) => e,
            };
            self.free(e);
        }
    }

    /// One released entry: kept as the buffer the next read reuses, as the reference's
    /// `spareline` is (`src/join.c:664-672`), or put back in the pool when one is
    /// already kept aside. Nothing is freed while the run goes on, so a run whose groups
    /// hold one line each never touches a `Vec` of buffers (G10).
    fn free(&mut self, e: Entry) {
        if self.spare.is_none() {
            self.spare = Some(e);
        } else {
            self.pool.push(e);
        }
    }

    /// The line that broke the match starts the next group (`SWAPLINES` and `count = 1`,
    /// `src/join.c:700-705`); at end of input the group becomes empty (`count = 0`).
    fn start_next_group(&mut self) {
        // A one-line group — the case the card's benchmark measures, and the common one —
        // is an exchange of two entries: the line it holds is released, the line that
        // broke the match becomes slot 0, and with no such line the group is simply
        // empty (`count = 0`); no loop over a group of one (G10).
        if self.group.len() == 1 {
            let e = self.group.remove(0);
            self.free(e);
        } else {
            self.drop_group();
        }
        if let Some(e) = self.pending.take() {
            self.group.push(e);
        }
    }

    /// `advance_seq (fp, seq, true, which)`: forget the group and read one line
    /// (`src/join.c:665-671`, used at `:666-671` and in the tail).
    fn advance_first(&mut self, eng: &mut Eng, io: &mut StageIo) {
        self.drop_group();
        self.pending = None;
        if let Some(e) = self.get_line(eng, io) {
            self.group.push(e);
        }
    }

    /// Keep reading while the key still matches the other side's current line
    /// (`src/join.c:676-692`); the line whose key differs becomes `pending`.
    fn extend(&mut self, other: &[u8], eng: &mut Eng, io: &mut StageIo) {
        loop {
            let e = match self.get_line(eng, io) {
                None => {
                    return;
                }
                Some(e) => e,
            };
            let own = field_bytes(&e, self.key);
            if cmp_keys(own, other, eng) == Ordering::Equal {
                self.group.push(e);
                continue;
            }
            self.pending = Some(e);
            return;
        }
    }
}

/// The next occurrence of `term`, or `None`. The first `SCAN_MAX` bytes are scanned
/// directly, because a text file's lines are far shorter than that and the vectorised
/// search pays a fixed setup per call: the reference makes one `memchr` call per line
/// too (`readlinebuffer_delim`, `lib/linebuffer.c:79-92`), on a span of one line rather
/// than of the rest of the read buffer (G10: the card's benchmark is one line per call).
const SCAN_MAX: usize = 96;

fn find_byte(term: u8, b: &[u8]) -> Option<usize> {
    let n = min(b.len(), SCAN_MAX);
    for (i, c) in b[..n].iter().enumerate() {
        if *c == term {
            return Some(i);
        }
    }
    if b.len() <= SCAN_MAX {
        return None;
    }
    memchr::memchr(term, &b[SCAN_MAX..]).map(|i| SCAN_MAX + i)
}

/// Append the next chunk to `buf`; false at end of input. A read failure is kept for
/// `Side::ended` to report: the chunk and the error both borrow the input, so nothing
/// else can be done with them while it is held (04 §4).
fn push_chunk(
    buf: &mut Vec<u8>,
    err: &mut Option<(i64, String)>,
    got: Option<io::Result<&[u8]>>,
) -> bool {
    match &got {
        Some(Ok(c)) => {
            buf.extend_from_slice(c);
            true
        }
        Some(Err(e)) => {
            *err = Some(((e.raw_os_error().unwrap_or(0)) as i64, error_text(e)));
            false
        }
        None => false,
    }
}

// ---------------------------------------------------------------------------------------
// The comparison, the order check and the output
// ---------------------------------------------------------------------------------------

/// The settings of one run, the run's collation, and the buffer of the line being written.
struct Eng {
    a: JoinArgs,
    coll: Collation,
    split: Split,
    /// `-o FORMAT`; with `-o auto` the field list built from the first line of each file
    /// (which is what `autoformat` and `autocount_1`/`autocount_2` do in `prfields`).
    specs: Vec<Spec>,
    autoformat: bool,
    term: u8,
    /// `seen_unpairable`: the default mode checks the order only once one has been seen
    /// (`src/join.c:89`, `:241-244`).
    seen_unpairable: bool,
    /// The output line, built field by field (the reference's `prfield` appends into
    /// its line buffer too).
    buf: Vec<u8>,
    /// The separator between output fields, computed once: `out_sep` allocates, and
    /// building it per pair is one allocation per output line (G10); the reference
    /// computes it once in `main` as well (`src/join.c:329`, `:344`).
    sep: Vec<u8>,
    /// 04 §9.1's fast path: the bytes the text formatter would write, collected and
    /// handed over in bulk. `None` is the row path, which goes through `Output.row`
    /// and keeps the line numbers.
    batch: Option<Vec<u8>>,
    /// Whether this output is the process's own terminal (`Output::is_terminal()`, api-0.78),
    /// read once here next to `renders_text()` as 04 §9.1 says. glibc's stdio line-buffers
    /// a terminal, so the reference shows every line as it makes it (`src/join.c:1160-1163`
    /// only defers what is still buffered); a 64 KiB batch would show nothing while an
    /// endless input waits. Off a terminal nothing changes, so the flag is not read per line
    /// (G10).
    terminal: bool,
}

impl Eng {
    fn new(a: JoinArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Eng {
        Eng {
            coll: Collation::from_ctx(ctx),
            split: split_of(&a),
            specs: a.specs.clone(),
            autoformat: a.autoformat,
            term: a.eol,
            seen_unpairable: false,
            buf: Vec::<u8>::new(),
            sep: out_sep(&a),
            batch: if io.out().renders_text() {
                Some(Vec::<u8>::new())
            } else {
                None
            },
            terminal: io.out().is_terminal(),
            a,
        }
    }

    /// Hand the collected bytes to the output (a no-op on the row path, and when
    /// nothing is pending).
    fn drain(&mut self, io: &mut StageIo) -> Flow {
        let Some(b) = self.batch.as_mut() else {
            return Flow::Continue;
        };
        if b.is_empty() {
            return Flow::Continue;
        }
        let f = io.out().bytes(b);
        b.clear();
        f
    }
}

/// `-t CHAR` chooses the splitter: no `-t` is any run of blanks; `-t ''` sets the separator
/// to `'\n'`, which makes `xfields` take the whole line as one field
/// (`src/join.c:270-272`).
fn split_of(a: &JoinArgs) -> Split {
    match &a.tab {
        None => Split::Blanks,
        Some(b) => {
            if *b == b'\n' {
                return Split::Line;
            }
            Split::Byte(*b)
        }
    }
}

/// `keycmp`'s comparison of two keys (`src/join.c:190-231`): the empty-key rule first,
/// then `memcasecmp` under `-i`, else the collation of the run's locale
/// (`xmemcoll` with `hard_LC_COLLATE`) or byte order. The byte order of `C` and `C.UTF-8`
// is taken here rather than through the collator: it is what the collator does for those
// locales (`Collation.compare`'s `Inner::Bytes`, api-0.44), and the card's benchmark is
// one comparison per line (G10).
#[inline]
fn cmp_keys(a: &[u8], b: &[u8], eng: &Eng) -> Ordering {
    match key_edge(a, b) {
        Some(o) => o,
        None => {
            if eng.a.ignore_case {
                return cmp_folded(a, b);
            }
            if eng.coll.is_bytes() {
                return a.cmp(b);
            }
            eng.coll.compare(a, b)
        }
    }
}

/// `check_order` (`src/join.c:236-262`), called for every line read (`src/join.c:655-660`).
/// True when the run must stop: with `--check-order` the reference reports with
/// `error (EXIT_FAILURE, …)`, which exits there.
fn order_check(s: &mut Side, cur: &Entry, eng: &mut Eng, io: &mut StageIo) -> bool {
    if eng.a.check_order == CheckOrder::Disabled || s.warned {
        return false;
    }
    if eng.a.check_order == CheckOrder::Default && !eng.seen_unpairable {
        return false;
    }
    if !s.have_prev {
        return false;
    }
    if cmp_keys(&s.prev_key, field_bytes(cur, s.key), eng) != Ordering::Greater {
        return false;
    }
    // `%s:%"PRIuMAX": is not sorted: %.*s` (`src/join.c:246-250`): the operand as given,
    // this input's line count, and the line as `content_bytes` cuts it. Written as raw
    // bytes to the error port rather than as an error record, because both the name and
    // the line are byte strings and `ErrRecord.message` is text - `sort`'s `-c`
    // disorder message does the same (`applets/sort/src/run.rs:709-715`). The stage
    // output is flushed first, as glibc's `error()` does (04 §0, api-0.14); the failed
    // status is set rather than returned, because the default mode keeps going.
    let mut m: Vec<u8> = Vec::<u8>::new();
    m.extend_from_slice(b"join: ");
    m.extend_from_slice(s.name.as_encoded_bytes());
    m.extend_from_slice(b":");
    m.extend_from_slice(format!("{}", s.line_no).as_bytes());
    m.extend_from_slice(b": is not sorted: ");
    m.extend_from_slice(&content_bytes(cur));
    m.extend_from_slice(b"\n");
    eng.drain(io);
    io.out().flush();
    io.err().bytes(&m);
    io.err().flush();
    io.set_failed(1);
    // A warning is issued at most once per input; a fatal one is not marked, because the
    // reference exits before reaching that assignment (`src/join.c:256-258`).
    s.warned = eng.a.check_order != CheckOrder::Enabled;
    eng.a.check_order == CheckOrder::Enabled
}

/// The line as that diagnostic prints it: the bytes of the line, cut where C's `%.*s`
/// stops — at an embedded NUL — and at `INT_MAX` bytes (`src/join.c:238-245`,
/// `:246-250`). The reference takes the length from its line buffer, which always ends
/// with the delimiter (`readlinebuffer_delim` appends it) and drops a trailing newline
/// (`src/join.c:239-241`); either way the delimiter itself is never printed, so the
/// bytes of the line are what reaches the message.
fn content_bytes(e: &Entry) -> Vec<u8> {
    let cut: usize = match e.bytes.iter().position(|c| *c == 0) {
        Some(i) => i,
        None => e.bytes.len(),
    };
    let cap: usize = 2147483647;
    let n = if cut < cap { cut } else { cap };
    e.bytes[0..n].to_vec()
}

/// The separator between output fields: a blank with no `-t`, the `-t` byte otherwise
/// (`char output_separator = tab < 0 ? ' ' : tab;` `src/join.c:329`, `:344`).
fn out_sep(a: &JoinArgs) -> Vec<u8> {
    let v: [u8; 1] = match &a.tab {
        None => [b' '],
        Some(c) => [*c],
    };
    [v[0]].to_vec()
}

impl Eng {
    /// One pair of lines, or one line against the empty one: the bytes the reference's
    /// `prjoin` puts in its line buffer (`src/join.c:340-368`), followed by the
    /// terminator. In the fast path they go straight into the batch that is handed to
    /// the port in bulk (04 §9.1), so a line is not copied twice (G10); on the row
    /// path the line is built in `buf` and passed to `Output.line_with`, which keeps
    /// the line numbers the rows carry.
    fn emit(&mut self, io: &mut StageIo, l1: Option<&Entry>, l2: Option<&Entry>) -> Flow {
        match &mut self.batch {
            Some(b) => {
                write_pair(b, &self.sep, &self.specs, &self.a, l1, l2);
                b.push(self.term);
                // On a terminal the line goes over as it is made (04 §9.1, api-0.78);
                // otherwise the batch is handed over only when it fills.
                if b.len() >= BATCH || self.terminal {
                    self.drain(io)
                } else {
                    Flow::Continue
                }
            }
            None => {
                self.buf.clear();
                write_pair(&mut self.buf, &self.sep, &self.specs, &self.a, l1, l2);
                io.out().line_with(&self.buf, self.term)
            }
        }
    }
}

/// The bytes of one pair: the fields the list names, or the join field and the
/// remaining fields of each side (`prjoin`, `src/join.c:345-379`).
#[inline]
fn write_pair(
    buf: &mut Vec<u8>,
    sep: &[u8],
    specs: &[Spec],
    a: &JoinArgs,
    l1: Option<&Entry>,
    l2: Option<&Entry>,
) {
    if !specs.is_empty() {
        // `-o FORMAT`: exactly the fields the list names (`src/join.c:345-368`).
        for (i, spec) in specs.iter().enumerate() {
            if i > 0 {
                buf.extend_from_slice(sep);
            }
            let (line, field) = spec_target(spec, l1, l2, a);
            write_field(buf, line, field, a);
        }
        return;
    }
    // With `-o auto` the list is the one built from the first line of each file
    // (`src/join.c:673-675`); it is in `specs` by then, so the branch above is
    // what runs.
    let (kl, kf) = match l1 {
        None => (l2, a.key2),
        Some(_) => (l1, a.key1),
    };
    write_field(buf, kl, kf, a);
    write_other(buf, sep, l1, a.key1, a);
    write_other(buf, sep, l2, a.key2, a);
}

/// Which line and field one specification reads (`prjoin`'s `o->file`/`o->field`,
/// `src/join.c:348-362`): `0` is the join field of whichever side is present.
#[inline]
fn spec_target<'e>(
    spec: &Spec,
    l1: Option<&'e Entry>,
    l2: Option<&'e Entry>,
    a: &JoinArgs,
) -> (Option<&'e Entry>, usize) {
    match *spec {
        Spec::Key => match l1 {
            None => (l2, a.key2),
            Some(_) => (l1, a.key1),
        },
        Spec::Field(1, i) => (l1, i),
        Spec::Field(2, i) => (l2, i),
        _ => (None, 0),
    }
}

/// `prfield` (`src/join.c:311-325`): the field's bytes; the filler for an empty or a
/// missing one; nothing where no `-e` was given.
#[inline]
fn write_field(buf: &mut Vec<u8>, line: Option<&Entry>, i: usize, a: &JoinArgs) {
    let v: &[u8] = match line {
        Some(e) => field_bytes(e, i),
        None => "".as_bytes(),
    };
    if !v.is_empty() {
        buf.extend_from_slice(v);
    } else if let Some(f) = a.empty.as_ref() {
        buf.extend_from_slice(f);
    }
}

/// `prfields` (`src/join.c:327-338`): every field of one line except its join field,
/// the two loops the reference writes in that order.
#[inline]
fn write_other(buf: &mut Vec<u8>, sep: &[u8], line: Option<&Entry>, jf: usize, a: &JoinArgs) {
    let n = match line {
        Some(e) => e.fields.len(),
        None => 0,
    };
    for i in 0..min(jf, n) {
        buf.extend_from_slice(sep);
        write_field(buf, line, i, a);
    }
    for i in jf + 1..n {
        buf.extend_from_slice(sep);
        write_field(buf, line, i, a);
    }
}

// ---------------------------------------------------------------------------------------
// The run
// ---------------------------------------------------------------------------------------

/// The two inputs, opened in the reference's order (`src/join.c:575-581`): FILE1 first and
/// FILE2 only once it succeeded, each failure reported as `join: <name>: <strerror>`
/// (`error (EXIT_FAILURE, errno, "%s", quotef (g_names[i]))`) and fatal.
fn open_sides(
    a: &JoinArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
    term: u8,
) -> Result<Vec<Side>, Status> {
    // Whether the core wired the second named port (a diamond, 02 §2.4): then `-` on that
    // side reads it, instead of a second handle on the stage input.
    let both_ports = io.input_names().iter().any(|n| n == RIGHT);
    let mut out: Vec<Side> = Vec::<Side>::new();
    let mut ops = io.open_operands(ctx, &a.operands);
    while out.len() < 2 {
        let i = out.len();
        let op = match ops.next() {
            Some(Ok(o)) => o,
            Some(Err(e)) => {
                io.soft_error(e.path(), e.io());
                return Err(io.status());
            }
            // `parse` answers the operand count before this is ever reached.
            None => return Err(io.status()),
        };
        let src = match (op.is_stdin(), i, both_ports) {
            (true, 1, true) => Source::Port(RIGHT),
            _ => Source::File(op.input),
        };
        out.push(Side {
            src,
            name: op.name,
            key: match i {
                0 => a.key1,
                1 => a.key2,
                _ => 0,
            },
            group: Vec::<Entry>::new(),
            pending: None,
            prev_key: Vec::<u8>::new(),
            have_prev: false,
            line_no: 0,
            warned: false,
            stop: false,
            err: None,
            eof: false,
            term,
            buf: Vec::<u8>::new(),
            pos: 0,
            spare: None,
            pool: Vec::<Entry>::new(),
        });
    }
    // `if (fp1 == fp2)` (`src/join.c:582-584`): two `-` operands are one stream, which
    // the reference refuses. The `errno` it prints with the message is the one getopt
    // left (`ENOENT` measured with `cargo xtask gnu-run join -- - -`); it is carried
    // as the record's errno and written into the message text.
    let dashes = a.operands.iter().all(|o| o.as_encoded_bytes() == b"-");
    if dashes && !both_ports {
        let e = io::Error::from_raw_os_error(2);
        io.err_record(
            ErrRecord::new(
                crate::Join::META.name,
                format!("both files cannot be standard input: {}", error_text(&e),),
            )
            .io(&e),
        );
        return Err(io.status());
    }
    Ok(out)
}

/// The join of the two inputs (`src/join.c:630-758`, plus the option-loop exits at
/// `:575-597`).
pub fn run(a: &JoinArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version`: print and finish, exit 0 — glibc's `usage (EXIT_SUCCESS)`
    // inside the option loop (`src/join.c:556-561`), before any operand is asked for.
    match a.display {
        Some(Display::Help) => {
            io.out().bytes(crate::args::help_text().as_bytes());
            return Ok(io.status());
        }
        Some(Display::Version) => {
            io.out().bytes(crate::args::version_text().as_bytes());
            return Ok(io.status());
        }
        None => {}
    }
    let mut eng = Eng::new(a.clone(), ctx, io);
    let st = join_run(a, ctx, io, &mut eng);
    // Whatever the fast path still holds reaches the output on the way out, as the
    // reference's stdio buffer does at `close (stdout)` before `exit (status)`
    // (`src/join.c:1160-1163`).
    eng.drain(io);
    st
}

/// The whole of the reference's `main` after the option loop: the two opens, the merge,
/// the tails and the summary of a disorder (`src/join.c:573-764`).
fn join_run(
    a: &JoinArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
    eng: &mut Eng,
) -> Result<Status, RunError> {
    let mut sides = match open_sides(a, ctx, io, eng.term) {
        Ok(s) => s,
        Err(status) => return Ok(status),
    };

    // The first line of each input (`initseq`/`getseq` at `src/join.c:635-639`), then
    // the field counts `-o auto` takes from them (`src/join.c:641-643`).
    for side in sides.iter_mut() {
        if let Some(e) = side.get_line(eng, io) {
            side.group.push(e);
        }
        if side_ended(side, eng, io) {
            return Ok(io.status());
        }
    }
    if eng.autoformat && eng.specs.is_empty() {
        eng.specs = auto_specs(&sides);
    }

    // `--header` (`src/join.c:645-657`): print the first line of each file as a pair,
    // forget the order state, and read the first data line of each file that has one.
    if eng.a.headers && (!sides[0].group.is_empty() || !sides[1].group.is_empty()) {
        let l1 = first_line(&sides[0]);
        let l2 = first_line(&sides[1]);
        if eng.emit(io, l1, l2) == Flow::Stop {
            return Ok(Status::OK);
        }
        for side in sides.iter_mut() {
            side.prev_key.clear();
            side.have_prev = false;
        }
        for side in sides.iter_mut() {
            if !side.group.is_empty() {
                side.advance_first(eng, io);
            }
        }
        for side in sides.iter_mut() {
            if side_ended(side, eng, io) {
                return Ok(io.status());
            }
        }
    }

    // The merge (`src/join.c:630-719`) works with the two inputs as separate values, as
    // the reference's `seq1`/`seq2` are: advancing one may then read the other's join
    // field, which a `Vec`-indexed pair would have to copy first (G10 — a copy per
    // group of the card's benchmark).
    let mut l = sides.remove(0);
    let mut r = sides.remove(0);
    while !l.group.is_empty() && !r.group.is_empty() {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let o = cmp_keys(current_key(&l), current_key(&r), eng);
        if o == Ordering::Less {
            // FILE1's line is unpairable (`src/join.c:661-670`).
            if eng.a.print_unpaired1 && eng.emit(io, first_line(&l), None) == Flow::Stop {
                return Ok(Status::OK);
            }
            let was_open = eng.seen_unpairable;
            l.advance_first(eng, io);
            eng.seen_unpairable = true;
            if !was_open {
                l.remember_prev_last();
                r.remember_prev_last();
            }
            if side_ended(&mut l, eng, io) {
                return Ok(io.status());
            }
            continue;
        }
        if o == Ordering::Greater {
            if eng.a.print_unpaired2 && eng.emit(io, None, first_line(&r)) == Flow::Stop {
                return Ok(Status::OK);
            }
            let was_open = eng.seen_unpairable;
            r.advance_first(eng, io);
            eng.seen_unpairable = true;
            if !was_open {
                l.remember_prev_last();
                r.remember_prev_last();
            }
            if side_ended(&mut r, eng, io) {
                return Ok(io.status());
            }
            continue;
        }
        // Equal keys: extend both groups while their keys still match (`getseq`'s
        // `while (keycmp(...) == 0)`, `src/join.c:676-692`), print the cross product
        // (`src/join.c:693-699`), and start the next group from the line that broke
        // each match (`SWAPLINES`, `src/join.c:700-712`). Each side is extended
        // against the other's current key, read in place.
        l.extend(current_key(&r), eng, io);
        if side_ended(&mut l, eng, io) {
            return Ok(io.status());
        }
        r.extend(current_key(&l), eng, io);
        if side_ended(&mut r, eng, io) {
            return Ok(io.status());
        }
        if eng.a.print_joined {
            for i in 0..l.group.len() {
                for j in 0..r.group.len() {
                    if eng.emit(io, Some(&l.group[i]), Some(&r.group[j])) == Flow::Stop {
                        return Ok(Status::OK);
                    }
                }
            }
        }
        l.start_next_group();
        r.start_next_group();
    }

    // The tail ends work with the pair as one list again (`src/join.c:714-758`).
    let mut sides: Vec<Side> = vec![l, r];

    // The tail ends (`src/join.c:714-758`): with the order still unchecked the rest of
    // the input is read only to check it; with `-a`/`-v` its lines are printed, and then
    // the tail is read to its end.
    let checktail =
        eng.a.check_order != CheckOrder::Disabled && !(sides[0].warned && sides[1].warned);
    for which in 0..2 {
        let other = 1 - which;
        let want = match which {
            0 => eng.a.print_unpaired1,
            1 => eng.a.print_unpaired2,
            _ => false,
        };
        if !want && !checktail {
            continue;
        }
        if sides[which].group.is_empty() {
            continue;
        }
        if want
            && eng.emit(
                io,
                match which {
                    0 => first_line(&sides[0]),
                    1 => None,
                    _ => None,
                },
                match which {
                    0 => None,
                    1 => first_line(&sides[1]),
                    _ => None,
                },
            ) == Flow::Stop
        {
            return Ok(Status::OK);
        }
        let was_open = eng.seen_unpairable;
        if !sides[other].group.is_empty() {
            eng.seen_unpairable = true;
        }
        if !was_open {
            sides[which].remember_prev_last();
            sides[other].remember_prev_last();
        }
        loop {
            let e = sides[which].get_line(eng, io);
            if side_ended(&mut sides[which], eng, io) {
                return Ok(io.status());
            }
            match e {
                None => {
                    break;
                }
                Some(e) => {
                    if want {
                        let f = match which {
                            0 => eng.emit(io, Some(&e), None),
                            1 => eng.emit(io, None, Some(&e)),
                            _ => Flow::Continue,
                        };
                        if f == Flow::Stop {
                            return Ok(Status::OK);
                        }
                    }
                    // A tail is only read further when its lines must be printed or
                    // its order is still unknown (`src/join.c:727-731`, `:741-745`).
                    if sides[which].warned && !want {
                        break;
                    }
                }
            }
        }
    }

    // After everything else: the summary of a disorder already warned about, and exit 1
    // (`src/join.c:762-764`). The output written before it is what the reference's
    // `error()` flushes first.
    if sides[0].warned || sides[1].warned {
        eng.drain(io);
        io.err_record(ErrRecord::new(
            crate::Join::META.name,
            "input is not in sorted order",
        ));
    }
    Ok(io.status())
}

/// The first line of a side's group, `None` where the reference would use `uni_blank`.
fn first_line(s: &Side) -> Option<&Entry> {
    match s.group.first() {
        Some(e) => Some(e),
        None => None,
    }
}

/// `Side::ended`, after the bytes the fast path collected reached the output: glibc's
/// `error()` writes its message after everything it has printed, and the batch is above
/// stdio's buffer (04 §0, api-0.14). A side with nothing to report is answered without
/// touching the output (G10: the card's benchmark asks this per line).
fn side_ended(s: &mut Side, eng: &mut Eng, io: &mut StageIo) -> bool {
    if s.err.is_none() && !s.stop {
        return false;
    }
    eng.drain(io);
    s.ended(io)
}

/// This side's current join field, read in place: `seq.lines[0]`'s key
/// (`src/join.c:672-692`). Only called while the side's group is not empty, which
/// is the merge loop's condition.
fn current_key(s: &Side) -> &[u8] {
    field_bytes(&s.group[0], s.key)
}

/// `-o auto`: the fields the first line of each file decides (`src/join.c:641-643`,
/// `:331-337`), as the list `prjoin` walks: the join field, then FILE1's fields except its
/// join field, then FILE2's.
fn auto_specs(sides: &[Side]) -> Vec<Spec> {
    let mut out: Vec<Spec> = Vec::<Spec>::new();
    out.push(Spec::Key);
    for (i, side) in sides.iter().enumerate() {
        let n = match side.group.first() {
            Some(e) => e.fields.len(),
            None => 0,
        };
        let key = side.key;
        for f in 0..n {
            if f == key {
                continue;
            }
            out.push(Spec::Field((i + 1) as u8, f));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    // G3, requirement 4: the merge itself, the field split it records, and the
    // output formats, called through one stage. The same behaviour is pinned case
    // by case against the reference in `tests/golden/text.yaml`; these tests exist
    // so a change in `run.rs` fails with the mechanism named.
    use crate::Join;
    use gvnix_applet_api::testing::{RunOutput, run_env};
    // The batch test drives `Eng` directly (a stage whose output is a terminal cannot be
    // made through `testing::run_env`), so it needs the engine's own types.
    use super::{Eng, Entry};
    use crate::args::{CheckOrder, Spec};
    use crate::upstream::join::Split;
    use gvnix_applet_api::prelude::{Arc, OsString, RunCtx, StageIo};
    use gvnix_applet_api::{InputSource, OutputTarget};

    /// A fresh directory for one test's files, and a guard that takes it down: every
    /// test ends with its own tree removed, whether it passed or asserted in the middle
    /// (`join`'s review round 2 counted 812 `gvnix-join-test-*` directories in `/tmp`, one
    /// per test per run). The shape is `struct Scratch` in `applets/rm/src/run.rs:1128-1176`
    /// (rm's review round 1, same finding); the name keeps the process id, as there, so
    /// a test process running in parallel cannot remove a tree another is checking. No
    /// `chmod` is needed here: unlike rm's, nothing under this tree is ever made unreadable.
    struct Scratch(std::path::PathBuf);

    impl AsRef<std::path::Path> for Scratch {
        fn as_ref(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = std::path::Path;
        fn deref(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dir(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("gvnix-join-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("mkdir");
        Scratch(d)
    }

    /// One input file, written for this test only.
    fn file(d: &std::path::Path, name: &str, data: &[u8]) -> String {
        let p = d.join(name);
        std::fs::write(&p, data).expect("write");
        p.to_string_lossy().into_owned()
    }

    /// The stage, in the locale golden and gnu-diff use (06).
    fn go(args: &[&str], stdin: &[u8]) -> RunOutput {
        run_env::<Join>(args, stdin, &[("LC_ALL", "C.UTF-8")])
    }

    fn out(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    fn err(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    #[test]
    fn the_default_join_pairs_on_the_first_field() {
        // `src/join.c:630-719`: compare the first line of each group, step the
        // smaller side, and on equality print the cross product; the default
        // output is every field of each line except its join field (`:589-620`).
        let d = dir("default");
        let a = file(&d, "a", b"1 a\n2 b\n3 c\n");
        let b = file(&d, "b", b"1 X\n3 Z\n");
        let o = go(&[&a, &b], b"");
        assert_eq!(out(&o), "1 a X\n3 c Z\n");
        assert_eq!(err(&o), "");
        assert_eq!(o.code, 0);
    }

    #[test]
    fn unpairable_lines_are_dropped_unless_asked_for() {
        // `-a` prints them, `-v` prints only them (`print_unpairables_*` and
        // `print_pairables`, `src/join.c:85-89`, `:661-670`).
        let d = dir("unpairable");
        let a = file(&d, "a", b"1 a\n2 b\n");
        let b = file(&d, "b", b"2 Y\n");
        assert_eq!(out(&go(&[&a, &b], b"")), "2 b Y\n");
        assert_eq!(out(&go(&["-a1", &a, &b], b"")), "1 a\n2 b Y\n");
        assert_eq!(out(&go(&["-a2", &a, &b], b"")), "2 b Y\n");
        assert_eq!(out(&go(&["-v1", &a, &b], b"")), "1 a\n");
        assert_eq!(out(&go(&["-a1", "-v2", &a, &b], b"")), "1 a\n");
    }

    #[test]
    fn a_group_of_equal_keys_prints_the_cross_product() {
        // Both groups are extended while the keys match, and the line that
        // breaks the match becomes the first of the next group (the reference's
        // `SWAPLINES`, `src/join.c:700-712`).
        let d = dir("groups");
        let a = file(&d, "a", b"1 a\n1 b\n1 c\n2 d\n");
        let b = file(&d, "b", b"1 X\n1 Y\n2 Z\n");
        let o = go(&[&a, &b], b"");
        assert_eq!(out(&o), "1 a X\n1 a Y\n1 b X\n1 b Y\n1 c X\n1 c Y\n2 d Z\n");
    }

    #[test]
    fn a_byte_separator_defines_the_fields() {
        // `-t,` splits on exactly one byte (`xfields`'s `memchr` loop,
        // `src/join.c:271-273`), so a field between two separators is present
        // but empty, and the output separator is that same byte (`xsep`).
        let d = dir("byte-sep");
        let a = file(&d, "a", b"1,x\n2,y\n");
        let b = file(&d, "b", b"1,Z\n");
        assert_eq!(out(&go(&["-t", ",", &a, &b], b"")), "1,x,Z\n");
        // A trailing separator leaves an empty last field (`:303`'s final
        // `extract_field`).
        let c = file(&d, "c", b"1,x,\n");
        assert_eq!(out(&go(&["-t", ",", &c, &b], b"")), "1,x,,Z\n");
    }

    #[test]
    fn an_empty_separator_makes_the_whole_line_one_field() {
        // `-t ''` sets the separator to the newline, so `xfields` takes the whole
        // line as one field (`src/join.c:270-272`): only identical lines pair.
        let d = dir("line-sep");
        let a = file(&d, "a", b"1 a\n1 b\n8 h\n");
        let b = file(&d, "b", b"1 a\n8 h\n");
        assert_eq!(out(&go(&["-t", "", &a, &b], b"")), "1 a\n8 h\n");
    }

    #[test]
    fn an_explicit_format_pads_with_the_filler() {
        // `prfield` writes the filler for a field the line does not have *or*
        // one that is empty; with no `-e` it writes nothing there
        // (`src/join.c:1094-1108`).
        let d = dir("format");
        let a = file(&d, "a", b"1 a\n2 b\n");
        let b = file(&d, "b", b"1\n2 q\n");
        // `1.2` is FILE1's second field, counted from 1 as the reference does
        // (`struct outlist`'s `field`, and `prfield`'s index, `src/join.c:1094-1108`).
        assert_eq!(out(&go(&["-o", "0,1.2,2.2", &a, &b], b"")), "1 a \n2 b q\n");
        assert_eq!(
            out(&go(&["-o", "0,1.2,2.2", "-e", "Q", &a, &b], b"")),
            "1 a Q\n2 b q\n"
        );
        // A field number past the end of the line is the same "no field" answer.
        assert_eq!(
            out(&go(&["-o", "0,1.9", "-e", "Q", &a, &b], b"")),
            "1 Q\n2 Q\n"
        );
    }

    #[test]
    fn auto_format_counts_the_fields_of_the_first_line() {
        // `autocount_1`/`autocount_2` come from the first line of each file
        // (`src/join.c:673-675`); `prfields` then prints only that many fields
        // (`MIN (n, autocount)`, `:569-580`), and a line with fewer fields
        // contributes nothing for them (`prfield`, `:1094-1108`).
        let d = dir("auto");
        let a = file(&d, "a", b"1 x y z\n2 p\n");
        let b = file(&d, "b", b"1 a\n2 b\n");
        assert_eq!(
            out(&go(&["-o", "auto", &a, &b], b"")),
            "1 x y z a\n2 p   b\n"
        );
        // `-a1` prints FILE1's unpairable line against the empty line, where
        // every missing field of the other side becomes the filler.
        let c = file(&d, "c", b"1 x y z\n2 p\n99 a b\n");
        assert_eq!(
            out(&go(&["-o", "auto", "-a1", "-e", ".", &c, &b], b"")),
            "1 x y z a\n2 p . . b\n99 a b . .\n",
        );
    }

    #[test]
    fn a_field_of_one_side_reaches_the_other_side_with_dashes() {
        // `-1`/`-2` choose which field is the key on each side; the default
        // output still skips only that field of each line (`prjoin`,
        // `src/join.c:589-620`).
        let d = dir("fields");
        let a = file(&d, "a", b"a 1\nb 2\nc 3\n");
        let b = file(&d, "b", b"1 A\n3 C\n");
        let o = go(&["-1", "2", "-2", "1", &a, &b], b"");
        assert_eq!(out(&o), "1 a A\n3 c C\n");
    }

    #[test]
    fn nul_terminated_lines_are_read_and_written_whole() {
        // `-z` makes NUL the line delimiter (`eolchar`, `src/join.c:616-618`):
        // the terminator of a pair is the first input's, as the reference writes
        // it after each pair (`prline`'s `fputs (…, line_ending)`).
        let d = dir("nul");
        let a = file(&d, "a", b"1 a\x002 b\x00");
        let b = file(&d, "b", b"1 X\x00");
        let o = go(&["-z", &a, &b], b"");
        assert_eq!(o.stdout, b"1 a X\x00");
        assert_eq!(o.code, 0);
    }

    #[test]
    fn a_last_line_without_a_terminator_is_still_read() {
        // `readlinebuffer_delim` returns the short line before reporting EOF
        // (`lib/linebuffer.c`), and the output keeps using the configured
        // terminator for it.
        let d = dir("tail");
        let a = file(&d, "a", b"1 a\n2 b");
        let b = file(&d, "b", b"1 X");
        assert_eq!(out(&go(&[&a, &b], b"")), "1 a X\n");
    }

    #[test]
    fn the_header_line_is_a_pair_of_its_own() {
        // `join_header_lines` prints the first line of each file through the
        // same `prjoin` (`src/join.c:677-691`), then restarts both inputs below
        // it; a file with only a header yields that line against an empty one
        // (`uni_blank`).
        let d = dir("header");
        let a = file(&d, "a", b"h1 h2\n1 a\n2 b\n");
        let b = file(&d, "b", b"h1 h2\n1 X\n");
        assert_eq!(out(&go(&["--header", &a, &b], b"")), "h1 h2 h2\n1 a X\n");
        let e = file(&d, "e", b"A 1\n");
        let f = file(&d, "f", b"");
        assert_eq!(out(&go(&["--header", &e, &f], b"")), "A 1\n");
    }

    #[test]
    fn the_three_order_modes() {
        // `check_order` (`src/join.c:394-425`) runs only once a line has been
        // seen unpairable (`:701`, `:709`), at most once per input
        // (`issued_disorder_warning[]`), and never with `--nocheck-order`;
        // `--check-order` makes it fatal (`error (EXIT_FAILURE, …)`, `:410`).
        let d = dir("order");
        let u = file(&d, "u", b"2 b\n1 a\n");
        let y = file(&d, "y", b"1 X\n3 Z\n4 W\n");
        let o = go(&[&u, &y], b"");
        assert_eq!(
            err(&o),
            format!("join: {u}:2: is not sorted: 1 a\njoin: input is not in sorted order\n")
        );
        assert_eq!(o.code, 1);
        let o = go(&["--check-order", &u, &y], b"");
        assert_eq!(err(&o), format!("join: {u}:2: is not sorted: 1 a\n"));
        assert_eq!(o.code, 1);
        assert_eq!(err(&go(&["--nocheck-order", &u, &y], b"")), "");
        // All lines pair: the default mode never reaches the comparison,
        // even for a file whose own order is wrong further down.
        let p = file(&d, "p", b"1 a\n1 b\n");
        assert_eq!(err(&go(&[&p, &p], b"")), "");
    }

    #[test]
    fn the_offending_line_is_cut_where_c_would_stop_printing() {
        // The diagnostic is written as raw bytes: an embedded NUL ends the
        // `%.*s` of `src/join.c:246-250`, and the line beyond that is not
        // printed even though the comparison used all of it.
        let d = dir("nul-line");
        let u = file(&d, "u", b"2\x00x\n1\x00y\n");
        let y = file(&d, "y", b"1 X\n3 Z\n");
        let o = go(&["--check-order", &u, &y], b"");
        assert_eq!(err(&o), format!("join: {u}:2: is not sorted: 1\n"));
        assert_eq!(o.code, 1);
    }

    #[test]
    fn the_two_operands_cannot_both_be_the_stage_input() {
        // `src/join.c:1013-1019`, before anything is read.
        // The reference reports it through `error (…, errno, …)` with no file open
        // (`src/join.c:1013-1019`), so errno's text follows its own message.
        let o = go(&["-", "-"], b"1 a\n");
        assert_eq!(
            err(&o),
            "join: both files cannot be standard input: No such file or directory\n"
        );
        assert_eq!(o.code, 1);
        assert_eq!(out(&o), "");
    }

    #[test]
    fn a_file_that_is_not_there_ends_the_run_at_the_first_one() {
        // The reference opens FILE1, reads its first line, and only then opens
        // FILE2 (`src/join.c:1020-1031`), with `error (EXIT_FAILURE, errno,
        // "%s", quotef (g_names[i]))`.
        let d = dir("missing");
        let a = file(&d, "a", b"1 a\n");
        let o = go(&[&a, &d.join("nope").to_string_lossy()], b"");
        assert!(err(&o).contains("nope"), "{}", err(&o));
        assert!(err(&o).contains("No such file or directory"));
        assert_eq!(o.code, 1);
        let o = go(&[&d.to_string_lossy(), &a], b"");
        assert_eq!(o.code, 1);
        assert!(
            err(&o).contains("read error: Is a directory"),
            "{}",
            err(&o)
        );
    }

    // ---------------------------------------------------------------------------------
    // 04 §9.1: the batch of the text fast path, and the terminal flag (api-0.78)
    // ---------------------------------------------------------------------------------

    /// The bytes handed over, readable while the stage holds the sink.
    #[derive(Clone)]
    struct Tap(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Tap {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            let mut v = self.0.lock().expect("test sink: lock poisoned");
            v.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Tap {
        /// What reached the port so far.
        fn bytes(&self) -> Vec<u8> {
            self.0.lock().map(|v| v.clone()).unwrap_or_default()
        }
    }

    /// One line, split as a run with no `-t` would (`xfields`'s blanks branch).
    fn entry(text: &[u8]) -> Entry {
        let mut f: Vec<(u32, u32)> = Vec::<(u32, u32)>::new();
        crate::upstream::join::push_field_ranges(Split::Blanks, text, &mut f);
        Entry {
            bytes: text.to_vec(),
            fields: f,
        }
    }

    /// A stage whose output is the process's own terminal (`eager` and `sigpipe`, the
    /// two flags `Output::is_terminal` reads) or, with `terminal` false, a pipe: in both
    /// cases a plain byte sink, so `renders_text()` is true (04 §9.1) and the fast path
    /// is the one under test.
    fn stage(terminal: bool, tap: Tap) -> StageIo {
        let w = if terminal {
            OutputTarget::Writer {
                w: Box::new(tap),
                eager: true,
                meta: None,
                probe: None,
                sigpipe: true,
            }
        } else {
            OutputTarget::Writer {
                w: Box::new(tap),
                eager: false,
                meta: None,
                probe: None,
                sigpipe: false,
            }
        };
        let inputs: Vec<(String, InputSource)> = Vec::<(String, InputSource)>::new();
        StageIo::wire("join", inputs, w, OutputTarget::Null)
    }

    #[test]
    fn the_batch_is_handed_over_per_line_on_a_terminal_only() {
        // `interactive.py` measures the same thing through a pty: GNU shows each line
        // as it is made (glibc's `stdio` line-buffers a terminal), so with
        // `is_terminal()` the engine must not hold a line until `BATCH` fills or the
        // input ends. Off a terminal nothing changes, and both flags write the same
        // bytes.
        let a = crate::args::JoinArgs {
            key1: 0,
            key2: 0,
            print_unpaired1: true,
            print_unpaired2: false,
            print_joined: true,
            ignore_case: false,
            eol: b'\n',
            tab: None,
            specs: Vec::<Spec>::new(),
            autoformat: false,
            empty: None,
            check_order: CheckOrder::Default,
            headers: false,
            operands: Vec::<OsString>::new(),
            display: None,
        };
        let d = dir("batch");
        for terminal in [true, false] {
            let tap = Tap(Arc::new(std::sync::Mutex::<Vec<u8>>::new(Vec::<u8>::new())));
            let mut io = stage(terminal, tap.clone());
            let mut ctx = RunCtx::new(
                // A guarded directory of its own: `RunCtx` wants a working directory, and
                // the guard (`let d =`, not `dir(...)` inline) keeps it alive for the whole
                // test, so it is removed at the end instead of left in `/tmp`.
                d.to_path_buf(),
                std::collections::BTreeMap::<OsString, OsString>::new(),
                0,
                Arc::new(std::sync::atomic::AtomicBool::new(false)),
            );
            let mut eng = Eng::new(a.clone(), &mut ctx, &mut io);
            assert!(
                eng.batch.is_some(),
                "a byte sink takes the fast path (04 §9.1)"
            );
            assert_eq!(eng.terminal, terminal);
            eng.emit(&mut io, Some(&entry(b"1 a")), None);
            // What the engine still holds after one line: nothing on a terminal, the
            // line elsewhere. `bytes()` hands it to the core's `BufWriter`, which
            // flushes at once only for an eager (terminal) sink.
            let after_one: usize = match eng.batch.as_ref() {
                Some(v) => v.len(),
                None => 0,
            };
            if terminal {
                assert_eq!(after_one, 0);
                assert_eq!(tap.bytes(), b"1 a\n");
            } else {
                assert_eq!(after_one, 4);
                assert_eq!(tap.bytes(), b"");
            }
            eng.emit(&mut io, Some(&entry(b"2 b")), None);
            if terminal {
                // Both lines are already at the port, one handover each.
                assert_eq!(tap.bytes(), b"1 a\n2 b\n");
            } else {
                // The pair is still in the batch: it reaches the port only when the
                // run drains it (`run` drains on the way out, as `close (stdout)`
                // does at `src/join.c:1160-1163`).
                assert_eq!(tap.bytes(), b"");
                eng.drain(&mut io);
                io.out().flush();
                assert_eq!(tap.bytes(), b"1 a\n2 b\n");
            }
        }
    }
}
