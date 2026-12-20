//! Running a compiled script (GNU sed `execute.c`): the cycle, addresses and ranges, the
//! append queue, and the outputs (stdout, `w` files, the `-i` temporary file).

use crate::compile::*;
use gvnix_applet_api::gnu::PosixRegex;
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{ReadHandle, WriteHandle};
use std::io::{self, BufRead};

/// The run's settings (from the arguments).
#[derive(Clone, Debug)]
pub struct Settings {
    pub quiet: bool,
    /// `-s`/`-i`: line numbers, ranges, `$` and the hold space per file.
    pub separate: bool,
    /// `-i SUFFIX`.
    pub in_place: Option<OsString>,
    pub term: u8,
    pub line_len: usize,
    pub posix: bool,
    pub unbuffered: bool,
}

pub enum Dest {
    Stdout,
    Stderr,
    File(WriteHandle),
}

/// An output and whether its last line lacked its terminator: GNU writes the missing
/// terminator before anything else goes to the same output (`output_missing_newline`).
pub struct Out {
    pub dest: Dest,
    missing: bool,
    pub failed: Option<io::Error>,
}

impl Out {
    pub fn new(dest: Dest) -> Out {
        Out {
            dest,
            missing: false,
            failed: None,
        }
    }
}

/// One input line.
pub struct Line {
    pub bytes: Vec<u8>,
    pub terminated: bool,
    /// Index into the reader's names.
    pub file: usize,
}

/// Lines over the operands as one stream, opened as they are reached (`can't read X`
/// comes when GNU says it), with one line of lookahead (for `$`).
pub struct Reader {
    ops: Box<dyn Iterator<Item = Result<Operand, OperandError>>>,
    cur: Option<Operand>,
    /// The name of each operand opened so far.
    pub names: Vec<OsString>,
    ahead: Option<Line>,
    term: u8,
}

impl Reader {
    pub fn new(ops: Box<dyn Iterator<Item = Result<Operand, OperandError>>>, term: u8) -> Reader {
        Reader {
            ops,
            cur: None,
            names: Vec::new(),
            ahead: None,
            term,
        }
    }

    fn fetch(&mut self, io: &mut StageIo, status: &mut u8) -> Option<Line> {
        loop {
            if let Some(op) = &mut self.cur {
                // what the read gave, outside the borrow of the line
                let got: Result<Option<(Vec<u8>, bool)>, std::io::Error> = {
                    let mut it = op.input.lines(self.term);
                    match it.next_line() {
                        Some(Ok(l)) => {
                            let bytes = l.to_vec();
                            Ok(Some((bytes, it.terminated())))
                        }
                        Some(Err(e)) => Err(e),
                        None => Ok(None),
                    }
                };
                match got {
                    Ok(Some((bytes, terminated))) => {
                        return Some(Line {
                            bytes,
                            terminated,
                            file: self.names.len() - 1,
                        });
                    }
                    Err(e) => {
                        // a read error is a panic in GNU: exit 4, nothing more is read
                        let msg = format!(
                            "read error on {}: {}",
                            op.name.to_string_lossy(), // lint: allow(lossy) message
                            error_text(&e)
                        );
                        let _ = io.err_record(ErrRecord::new("sed", msg).io(&e));
                        *status = (*status).max(4);
                        self.cur = None;
                        self.ops = Box::new(std::iter::empty());
                        return None;
                    }
                    Ok(None) => {}
                }
                self.cur = None;
            }
            match self.ops.next()? {
                Ok(op) => {
                    let name = if op.is_stdin() {
                        OsString::from("-")
                    } else {
                        op.name.clone()
                    };
                    self.names.push(name);
                    self.cur = Some(op);
                }
                Err(e) => {
                    let msg = format!(
                        "can't read {}: {}",
                        e.path().to_string_lossy(), // lint: allow(lossy) message
                        error_text(e.io())
                    );
                    let _ = io.err_record(ErrRecord::new("sed", msg).io(e.io()));
                    *status = (*status).max(2);
                }
            }
        }
    }

    pub fn next(&mut self, io: &mut StageIo, status: &mut u8) -> Option<Line> {
        match self.ahead.take() {
            Some(l) => Some(l),
            None => self.fetch(io, status),
        }
    }

    /// Whether no line follows (with `file`: none in that file).
    pub fn is_last(&mut self, io: &mut StageIo, status: &mut u8, file: Option<usize>) -> bool {
        if self.ahead.is_none() {
            self.ahead = self.fetch(io, status);
        }
        match (&self.ahead, file) {
            (None, _) => true,
            (Some(l), Some(f)) => l.file != f,
            (Some(_), None) => false,
        }
    }
}

fn is_print(c: u8) -> bool {
    (0x20..0x7f).contains(&c)
}

/// The `l` form of the pattern space (GNU `do_list`): C escapes, octal for the rest,
/// lines wrapped with `\` before `width` columns (0 or 1: never).
pub fn list(ps: &[u8], width: usize, term: u8, out: &mut Vec<u8>) {
    let mut col = 0usize;
    let limit = width.saturating_sub(1);
    for &c in ps {
        let piece: Vec<u8> = match c {
            b'\\' => b"\\\\".to_vec(),
            7 => b"\\a".to_vec(),
            8 => b"\\b".to_vec(),
            12 => b"\\f".to_vec(),
            b'\n' => b"\\n".to_vec(),
            b'\r' => b"\\r".to_vec(),
            b'\t' => b"\\t".to_vec(),
            11 => b"\\v".to_vec(),
            c if is_print(c) => vec![c],
            c => format!("\\{c:03o}").into_bytes(),
        };
        if width > 0 && col + piece.len() > limit {
            out.extend_from_slice(b"\\\n");
            col = 0;
        }
        out.extend_from_slice(&piece);
        col += piece.len();
    }
    out.push(b'$');
    out.push(term);
}

/// The replacement's case conversions (`\U \L \u \l \E`), ASCII as GNU in the C locale.
#[derive(Default)]
struct CaseState {
    mode: Option<Case>,
    one: Option<Case>,
}

impl CaseState {
    fn set(&mut self, c: Case) {
        match c {
            Case::Upper | Case::Lower => {
                self.mode = Some(c);
                self.one = None;
            }
            Case::UpperOne | Case::LowerOne => self.one = Some(c),
            Case::End => {
                self.mode = None;
                self.one = None;
            }
        }
    }
    /// Appends `text` converted; in a UTF-8 locale by characters (`é` → `É`, as GNU's
    /// `towupper`), bytes that are not UTF-8 as they are.
    fn push(&mut self, out: &mut Vec<u8>, text: &[u8], utf8: bool) {
        if self.mode.is_none() && self.one.is_none() {
            out.extend_from_slice(text);
            return;
        }
        let conv = |c: char, k: Case, out: &mut Vec<u8>| {
            let mut buf = [0u8; 4];
            let up = matches!(k, Case::Upper | Case::UpperOne);
            if c.is_ascii() || utf8 {
                let mut it: Box<dyn Iterator<Item = char>> = if up {
                    Box::new(c.to_uppercase())
                } else {
                    Box::new(c.to_lowercase())
                };
                // one character in, one out (GNU's towupper/towlower)
                match (it.next(), it.next()) {
                    (Some(x), None) => out.extend_from_slice(x.encode_utf8(&mut buf).as_bytes()),
                    _ => out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes()),
                }
            } else {
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        };
        // GNU converts up to a NUL (its mbrtowc loop ends there); the rest of this piece
        // is copied as it is
        if let Some(z) = memchr::memchr(0, text) {
            self.push(out, &text[..z], utf8);
            out.extend_from_slice(&text[z..]);
            return;
        }
        for chunk in text.utf8_chunks() {
            for c in chunk.valid().chars() {
                let k = match (self.one.take(), self.mode) {
                    (Some(o), _) => Some(o),
                    (None, m) => m,
                };
                match k {
                    Some(k) if !(!utf8 && !c.is_ascii()) => conv(c, k, out),
                    _ => {
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                    }
                }
            }
            if !chunk.invalid().is_empty() {
                self.one = None;
                out.extend_from_slice(chunk.invalid());
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Range {
    Off,
    /// In the range; the line it ends on, when known.
    On(Option<u64>),
}

enum Append {
    Text(Vec<u8>),
    File(OsString),
}

/// How a cycle ended.
enum End {
    /// Normally (autoprint).
    Normal,
    /// `d`, `c`: no autoprint.
    Delete,
    /// `D` with a newline: start again without reading.
    Restart,
}

pub struct Runner<'a> {
    prog: &'a Program,
    s: &'a Settings,
    ctx: &'a RunCtx,
    utf8: bool,
    ps: Vec<u8>,
    hs: Vec<u8>,
    pub line_no: u64,
    /// The pattern space lacks its terminator (it holds the last line of an input that
    /// had none): GNU's `chomped` flag, which moves with the text (`x`, `g`, `G`, …).
    missing: bool,
    /// The same for the hold space (it starts with its terminator).
    hs_missing: bool,
    file: OsString,
    tflag: bool,
    ranges: Vec<Range>,
    zero_done: Vec<bool>,
    appends: Vec<Append>,
    last_re: Option<Arc<PosixRegex>>,
    /// `w` outputs (`None`: `/dev/stdout`).
    wfiles: Vec<Option<Out>>,
    rfiles: Vec<Option<io::BufReader<ReadHandle>>>,
    /// stdout, or the `-i` temporary file.
    pub out: Out,
    /// The real stdout while `out` is a file (`w /dev/stdout` with -i).
    stdout: Out,
    pub quit: Option<i32>,
    pub status: u8,
    pub stopped: bool,
    /// A run-time error that ends the run (`//` with no regex before it), GNU's words.
    pub fatal: Option<String>,
    /// The file of the current line, and how many of the reader's files were entered.
    file_idx: Option<usize>,
    entered: usize,
    /// A range whose first address is a line number has ended: it never opens again.
    range_done: Vec<bool>,
    /// `-i`: the file being rewritten and its temporary file.
    editing: Option<(PathBuf, PathBuf)>,
}

impl<'a> Runner<'a> {
    pub fn new(prog: &'a Program, s: &'a Settings, ctx: &'a RunCtx, utf8: bool) -> Runner<'a> {
        Runner {
            prog,
            s,
            ctx,
            utf8,
            ps: Vec::new(),
            hs: Vec::new(),
            line_no: 0,
            missing: false,
            hs_missing: false,
            file: OsString::from("-"),
            tflag: false,
            ranges: vec![Range::Off; prog.cmds.len()],
            zero_done: vec![false; prog.cmds.len()],
            appends: Vec::new(),
            last_re: None,
            wfiles: Vec::new(),
            rfiles: Vec::new(),
            out: Out::new(Dest::Stdout),
            stdout: Out::new(Dest::Stdout),
            quit: None,
            status: 0,
            stopped: false,
            fatal: None,
            file_idx: None,
            entered: 0,
            range_done: vec![false; prog.cmds.len()],
            editing: None,
        }
    }

    /// Opens the `w` files (GNU creates them before reading any input) and the `R`
    /// sources (a missing one reads as empty). `Err(4)` when a `w` file cannot be made.
    pub fn open_outputs(&mut self, io: &mut StageIo) -> Result<(), u8> {
        for f in &self.prog.wfiles {
            let o = match f.as_encoded_bytes() {
                b"/dev/stdout" => None,
                b"/dev/stderr" => Some(Out::new(Dest::Stderr)),
                _ => match self
                    .ctx
                    .fs()
                    .open_write(Path::new(f), WriteOpts::truncate())
                {
                    Ok(h) => Some(Out::new(Dest::File(h))),
                    Err(e) => {
                        let msg = format!(
                            "couldn't open file {}: {}",
                            f.to_string_lossy(), // lint: allow(lossy) message
                            error_text(&e)
                        );
                        let _ = io.err_record(ErrRecord::new("sed", msg).io(&e));
                        return Err(4);
                    }
                },
            };
            self.wfiles.push(o);
        }
        for f in &self.prog.rfiles {
            self.rfiles.push(
                self.ctx
                    .fs()
                    .open_read(Path::new(f))
                    .ok()
                    .map(io::BufReader::new),
            );
        }
        Ok(())
    }

    /// Flushes the `w` files; their write errors are reported (status 4).
    pub fn close_outputs(&mut self, io: &mut StageIo) {
        for (i, o) in self.wfiles.iter_mut().enumerate() {
            if let Some(Out {
                dest: Dest::File(f),
                failed,
                ..
            }) = o
            {
                let r = f.flush();
                if let Some(e) = failed.take().or(r.err()) {
                    let name = &self.prog.wfiles[i];
                    let msg = format!(
                        "couldn't write to {}: {}",
                        name.to_string_lossy(), // lint: allow(lossy) message
                        error_text(&e)
                    );
                    let _ = io.err_record(ErrRecord::new("sed", msg).io(&e));
                    self.status = self.status.max(4);
                }
            }
        }
    }

    fn put(out: &mut Out, io: &mut StageIo, b: &[u8], stopped: &mut bool, flush: bool) {
        match &mut out.dest {
            Dest::Stdout => {
                if io.out().bytes(b) == Flow::Stop {
                    *stopped = true;
                }
                if flush {
                    let _ = io.out().flush();
                }
            }
            Dest::Stderr => {
                let _ = io.err().bytes(b);
            }
            Dest::File(f) => {
                if out.failed.is_none()
                    && let Err(e) = f.write_all(b)
                {
                    out.failed = Some(e);
                }
            }
        }
    }

    /// Writes `b` (and the terminator unless `!term`) to output `which` (`None`: the
    /// main output; `Some(i)`: `w` file i).
    fn write(&mut self, io: &mut StageIo, which: Option<usize>, b: &[u8], term: bool) {
        let t = self.s.term;
        let flush = self.s.unbuffered;
        let to_stdout_w = which.is_some_and(|i| matches!(self.wfiles.get(i), Some(None)));
        let out: &mut Out = match which {
            None => &mut self.out,
            Some(_) if to_stdout_w => {
                if matches!(self.out.dest, Dest::Stdout) {
                    &mut self.out
                } else {
                    &mut self.stdout
                }
            }
            Some(i) => match self.wfiles.get_mut(i) {
                Some(Some(o)) => o,
                _ => return,
            },
        };
        let mut buf = Vec::with_capacity(b.len() + 2);
        if out.missing {
            buf.push(t);
            out.missing = false;
        }
        buf.extend_from_slice(b);
        if term {
            buf.push(t);
        } else {
            out.missing = true;
        }
        let mut stopped = self.stopped;
        // `w /dev/stdout` and `w FILE` are written as they go (GNU flushes them)
        Self::put(out, io, &buf, &mut stopped, flush || which.is_some());
        self.stopped = stopped;
    }

    /// Text with its own newline (`a`, `i`, `c`, `=`, `l`, `r` contents) on the main output.
    fn write_text(&mut self, io: &mut StageIo, b: &[u8]) {
        if b.is_empty() {
            return;
        }
        let mut buf = Vec::with_capacity(b.len() + 1);
        if self.out.missing {
            buf.push(self.s.term);
            self.out.missing = false;
        }
        buf.extend_from_slice(b);
        let mut stopped = self.stopped;
        Self::put(&mut self.out, io, &buf, &mut stopped, self.s.unbuffered);
        self.stopped = stopped;
    }

    /// `i`/`c` text with the line terminator in place of its final newline.
    fn terminated_text(&self, t: &[u8]) -> Vec<u8> {
        let mut v = t.to_vec();
        if v.last() == Some(&b'\n') {
            v.pop();
            v.push(self.s.term);
        }
        v
    }

    fn print_ps(&mut self, io: &mut StageIo) {
        let ps = std::mem::take(&mut self.ps);
        let term = !self.missing;
        self.write(io, None, &ps, term);
        self.ps = ps;
    }

    /// GNU `output_missing_newline` on the main output.
    fn end_missing(&mut self, io: &mut StageIo) {
        if self.out.missing {
            self.out.missing = false;
            let t = [self.s.term];
            let mut stopped = self.stopped;
            Self::put(&mut self.out, io, &t, &mut stopped, false);
            self.stopped = stopped;
        }
    }

    fn dump_appends(&mut self, io: &mut StageIo) {
        for a in std::mem::take(&mut self.appends) {
            // GNU ends an unterminated line before every queued item, even a file that
            // turns out not to exist
            self.end_missing(io);
            match a {
                Append::Text(t) => self.write_text(io, &t),
                Append::File(f) => {
                    let data = if f.as_encoded_bytes() == b"/dev/stdin" {
                        None
                    } else {
                        self.ctx
                            .fs()
                            .open_read(Path::new(&f))
                            .ok()
                            .and_then(|mut h| {
                                let mut v = Vec::new();
                                io::Read::read_to_end(&mut h, &mut v).ok().map(|_| v)
                            })
                    };
                    if let Some(d) = data {
                        self.write_text(io, &d);
                    }
                }
            }
        }
    }

    fn resolve(&mut self, re: &Re) -> Option<Arc<PosixRegex>> {
        match &re.0 {
            Some(r) => {
                self.last_re = Some(r.clone());
                Some(r.clone())
            }
            None => {
                if self.last_re.is_none() && self.fatal.is_none() {
                    self.fatal = re.1.as_deref().map(str::to_string);
                    self.stopped = true;
                }
                self.last_re.clone()
            }
        }
    }

    fn re_match(&mut self, re: &Re) -> bool {
        self.resolve(re).is_some_and(|r| r.is_match(&self.ps))
    }

    fn match1(&mut self, a: &Addr, rd: &mut Reader, io: &mut StageIo) -> bool {
        match a {
            Addr::Line(n) => self.line_no == *n,
            Addr::Last => self.at_last(rd, io),
            Addr::Re(r) => self.re_match(r),
            Addr::Step(first, step) => {
                if *step == 0 {
                    self.line_no == *first
                } else {
                    self.line_no >= *first && (self.line_no - first) % step == 0
                }
            }
            Addr::Zero => false,
        }
    }

    fn at_last(&mut self, rd: &mut Reader, io: &mut StageIo) -> bool {
        let mut st = self.status;
        let per_file = if self.s.separate { self.file_idx } else { None };
        let r = rd.is_last(io, &mut st, per_file);
        self.status = st;
        r
    }

    /// Whether the current line ends an open range.
    fn ends(&mut self, a2: &Addr2, end: Option<u64>, rd: &mut Reader, io: &mut StageIo) -> bool {
        match a2 {
            Addr2::Line(_) | Addr2::Plus(_) | Addr2::Tilde(_) => {
                end.is_none_or(|e| self.line_no >= e)
            }
            Addr2::Last => self.at_last(rd, io),
            Addr2::Re(r) => self.re_match(r),
        }
    }

    fn selected(&mut self, i: usize, rd: &mut Reader, io: &mut StageIo) -> bool {
        let prog = self.prog;
        let c = &prog.cmds[i];
        let r = match (&c.a1, &c.a2) {
            (None, _) => true,
            (Some(a1), None) => self.match1(a1, rd, io),
            (Some(a1), Some(a2)) => self.range(i, a1, a2, rd, io),
        };
        r != c.neg
    }

    fn range(
        &mut self,
        i: usize,
        a1: &Addr,
        a2: &Addr2,
        rd: &mut Reader,
        io: &mut StageIo,
    ) -> bool {
        let numeric = matches!(a1, Addr::Line(_));
        if let Range::On(end) = self.ranges[i] {
            // past a numeric end it was never reached (a branch jumped over it): the
            // range closes and this line does not match (GNU)
            if let Some(e) = end
                && self.line_no > e
            {
                self.ranges[i] = Range::Off;
                self.range_done[i] = numeric;
                return false;
            }
            if self.ends(a2, end, rd, io) {
                self.ranges[i] = Range::Off;
                self.range_done[i] = numeric;
            }
            return true;
        }
        if numeric && self.range_done[i] {
            return false;
        }
        if matches!(a1, Addr::Zero) {
            // `0,/re/`: open before the first line, so the regex may end it on line 1
            if self.zero_done[i] {
                return false;
            }
            self.zero_done[i] = true;
            if !self.ends(a2, None, rd, io) {
                self.ranges[i] = Range::On(None);
            }
            return true;
        }
        // a line-number start that the command reaches late (inside a block) still opens
        // the range (GNU)
        let started = match a1 {
            Addr::Line(n) => self.line_no >= *n,
            _ => self.match1(a1, rd, io),
        };
        if !started {
            return false;
        }
        self.range_done[i] = numeric;
        let l = self.line_no;
        let late = matches!(a1, Addr::Line(n) if l > *n);
        let end = match a2 {
            // reached after its start line: an end already behind matches nothing
            Addr2::Line(n) if late && *n < l => return false,
            // a line number at or before this one: the range is this line alone
            Addr2::Line(n) if *n <= l => return true,
            Addr2::Line(n) => Some(*n),
            Addr2::Plus(0) => return true,
            Addr2::Plus(n) => Some(l + n),
            Addr2::Tilde(n) if *n == 0 || l % n == 0 => return true,
            Addr2::Tilde(n) => Some(l.div_ceil(*n) * n),
            Addr2::Last if self.at_last(rd, io) => return true,
            Addr2::Last | Addr2::Re(_) => None,
        };
        self.ranges[i] = Range::On(end);
        self.range_done[i] = false;
        true
    }

    /// Reads the next line into the pattern space (`n`, `N` and the cycle).
    fn read_into(&mut self, rd: &mut Reader, io: &mut StageIo, append: bool) -> bool {
        let mut st = self.status;
        let line = rd.next(io, &mut st);
        self.status = st;
        let Some(l) = line else {
            return false;
        };
        self.enter(l.file, rd, io);
        if append {
            self.ps.push(b'\n');
            self.ps.extend_from_slice(&l.bytes);
        } else {
            self.ps = l.bytes;
        }
        self.missing = !l.terminated;
        self.file = rd.names[l.file].clone();
        self.line_no += 1;
        if self.line_no == 1 {
            self.read_zero(io);
        }
        true
    }

    /// With -s/-i at the last line of a file: whether another file has lines.
    fn more_files(&mut self, rd: &mut Reader, io: &mut StageIo) -> bool {
        if !self.s.separate {
            return false;
        }
        let mut st = self.status;
        let r = !rd.is_last(io, &mut st, None);
        self.status = st;
        r
    }

    /// GNU's `0r FILE`: the file before the first line.
    fn read_zero(&mut self, io: &mut StageIo) {
        let prog = self.prog;
        for c in &prog.cmds {
            if let (Some(Addr::Zero), None, Kind::ReadFile(f)) = (&c.a1, &c.a2, &c.kind)
                && let Ok(mut h) = self.ctx.fs().open_read(Path::new(f))
            {
                let mut v = Vec::new();
                if io::Read::read_to_end(&mut h, &mut v).is_ok() {
                    self.write_text(io, &v);
                }
            }
        }
    }

    /// The input moved to file `k` (and past any empty files before it): per-file state
    /// starts over with -s/-i, and -i switches its output file.
    fn enter(&mut self, k: usize, rd: &Reader, io: &mut StageIo) {
        while self.entered <= k {
            let idx = self.entered;
            self.entered += 1;
            self.new_file(idx, rd, io, idx == k);
        }
        self.file_idx = Some(k);
    }

    fn new_file(&mut self, idx: usize, rd: &Reader, io: &mut StageIo, has_lines: bool) {
        if self.s.separate {
            self.line_no = 0;
            self.ranges.iter_mut().for_each(|r| *r = Range::Off);
            self.zero_done.iter_mut().for_each(|z| *z = false);
            self.range_done.iter_mut().for_each(|d| *d = false);
            self.hs.clear();
            self.hs_missing = false;
        }
        if self.s.in_place.is_some() {
            self.finish_edit(io);
            self.begin_edit(&rd.names[idx], io);
            if !has_lines {
                // an empty file: rewritten (and backed up) all the same
                self.finish_edit(io);
            }
        }
    }

    /// After the last line: files opened but not entered (empty ones at the end), then
    /// the file being edited.
    pub fn finish(&mut self, rd: &Reader, io: &mut StageIo) {
        if self.s.in_place.is_some() {
            if self.quit.is_none() && !self.stopped && self.fatal.is_none() {
                while self.entered < rd.names.len() {
                    let idx = self.entered;
                    self.entered += 1;
                    self.new_file(idx, rd, io, false);
                }
            }
            self.finish_edit(io);
        }
    }

    fn begin_edit(&mut self, name: &OsStr, io: &mut StageIo) {
        let path = PathBuf::from(name);
        let meta = self.ctx.fs().metadata(&path, true).ok();
        let dir = path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_path_buf();
        // a name others in the directory cannot predict (api-0.49), as GNU's mkostemp
        let rng = self.ctx.rng();
        let ctx = self.ctx;
        let mut draw = || ctx.secure_u64().unwrap_or_else(|_| rng.next_u64());
        for _ in 0..16 {
            let tmp = dir.join(format!(
                "sed{}",
                gvnix_applet_api::gnu::mktemp_suffix(6, &mut draw)
            ));
            let o = WriteOpts {
                exclusive: true,
                mode: meta.as_ref().and_then(|m| m.mode).map(|m| m & 0o7777),
                ..WriteOpts::truncate()
            };
            match self.ctx.fs().open_write(&tmp, o) {
                Ok(h) => {
                    let prev = std::mem::replace(&mut self.out, Out::new(Dest::File(h)));
                    if matches!(prev.dest, Dest::Stdout) {
                        self.stdout.missing = prev.missing;
                    }
                    self.editing = Some((path, tmp));
                    return;
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    let msg = format!(
                        "couldn't open temporary file {}: {}",
                        tmp.to_string_lossy(), // lint: allow(lossy) message
                        error_text(&e)
                    );
                    let _ = io.err_record(ErrRecord::new("sed", msg));
                    self.status = 4;
                    self.stopped = true;
                    return;
                }
            }
        }
    }

    fn finish_edit(&mut self, io: &mut StageIo) {
        let Some((path, tmp)) = self.editing.take() else {
            return;
        };
        let done = std::mem::replace(&mut self.out, Out::new(Dest::Stdout));
        self.out.missing = self.stdout.missing;
        let mut failed = done.failed;
        if let Dest::File(mut h) = done.dest
            && let Err(e) = h.flush()
        {
            failed.get_or_insert(e);
        }
        let fs = self.ctx.fs();
        let lossy = |p: &Path| p.to_string_lossy().into_owned(); // lint: allow(lossy) messages
        let report = |io: &mut StageIo, msg: String| {
            let _ = io.err_record(ErrRecord::new("sed", msg));
        };
        if let Some(e) = failed {
            let _ = fs.remove_file(&tmp);
            report(
                io,
                format!("couldn't write to {}: {}", lossy(&tmp), error_text(&e)),
            );
            self.status = 4;
            return;
        }
        if let Some(suffix) = self.s.in_place.as_ref().filter(|s| !s.is_empty()) {
            let bak = crate::run::backup_name(&path, suffix);
            if let Err(e) = fs.rename(&path, &bak) {
                let _ = fs.remove_file(&tmp);
                report(
                    io,
                    format!("cannot rename {}: {}", lossy(&path), error_text(&e)),
                );
                self.status = 4;
                return;
            }
        }
        if let Err(e) = fs.rename(&tmp, &path) {
            let _ = fs.remove_file(&tmp);
            report(
                io,
                format!("cannot rename {}: {}", lossy(&tmp), error_text(&e)),
            );
            self.status = 4;
        }
    }

    fn subst(&mut self, s: &Subst, io: &mut StageIo) -> bool {
        let Some(re) = self.resolve(&s.re) else {
            return false;
        };
        let ps = std::mem::take(&mut self.ps);
        let mut out = Vec::with_capacity(ps.len() + 16);
        let mut pos = 0;
        let mut count = 0u64;
        let mut done = false;
        let mut prev_end: Option<usize> = None;
        while pos <= ps.len() {
            let Some(m) = re.captures_at(&ps, pos) else {
                break;
            };
            if m.start == m.end && prev_end == Some(m.start) {
                // no empty match right after a match (GNU): step over one character
                if m.start >= ps.len() {
                    break;
                }
                // GNU steps one byte here, even inside a UTF-8 character
                out.extend_from_slice(&ps[pos..=m.start]);
                pos = m.start + 1;
                continue;
            }
            count += 1;
            out.extend_from_slice(&ps[pos..m.start]);
            if count >= s.nth {
                let mut cs = CaseState::default();
                for part in &s.repl {
                    match part {
                        Repl::Lit(b) => cs.push(&mut out, b, self.utf8),
                        Repl::Whole => cs.push(&mut out, &ps[m.start..m.end], self.utf8),
                        Repl::Group(g) => {
                            if let Some(Some((a, b))) = m.groups.get(g - 1) {
                                cs.push(&mut out, &ps[*a..*b], self.utf8);
                            }
                        }
                        Repl::Case(c) => cs.set(*c),
                    }
                }
                done = true;
            } else {
                out.extend_from_slice(&ps[m.start..m.end]);
            }
            pos = m.end;
            prev_end = Some(m.end);
            if done && !s.global {
                break;
            }
            if m.start == m.end {
                if pos >= ps.len() {
                    break;
                }
                out.push(ps[pos]);
                pos += 1;
            }
        }
        if !done {
            self.ps = ps;
            return false;
        }
        if pos < ps.len() {
            out.extend_from_slice(&ps[pos..]);
        }
        self.ps = out;
        if s.print {
            self.print_ps(io);
        }
        if let Some(w) = s.wfile {
            let ps = std::mem::take(&mut self.ps);
            self.write(io, Some(w), &ps, true);
            self.ps = ps;
        }
        true
    }

    fn translit(&mut self, t: &Translit) {
        match t {
            Translit::Bytes(m) => {
                for b in &mut self.ps {
                    *b = m[usize::from(*b)];
                }
            }
            Translit::Chars(map) => {
                let mut out = Vec::with_capacity(self.ps.len());
                for chunk in self.ps.utf8_chunks() {
                    for c in chunk.valid().chars() {
                        let d = map.iter().find(|(a, _)| *a == c).map_or(c, |(_, b)| *b);
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(d.encode_utf8(&mut buf).as_bytes());
                    }
                    out.extend_from_slice(chunk.invalid());
                }
                self.ps = out;
            }
        }
    }

    /// Runs the script once over the pattern space.
    fn cycle(&mut self, rd: &mut Reader, io: &mut StageIo) -> End {
        let prog = self.prog;
        let mut pc = 0;
        while pc < prog.cmds.len() {
            if self.stopped || self.ctx.cancelled() {
                self.stopped = true;
                return End::Delete;
            }
            let c = &prog.cmds[pc];
            if !self.selected(pc, rd, io) {
                pc = match c.kind {
                    Kind::Block(end) => end,
                    _ => pc + 1,
                };
                continue;
            }
            pc += 1;
            match &c.kind {
                Kind::Block(_) | Kind::EndBlock | Kind::Label | Kind::Nop => {}
                Kind::LineNo => {
                    let mut t = self.line_no.to_string().into_bytes();
                    t.push(self.s.term);
                    self.write_text(io, &t);
                }
                Kind::Append(t) => self.appends.push(Append::Text(t.clone())),
                Kind::Insert(t) => {
                    // GNU ends `i` and `c` text with the line terminator (`a` keeps `\n`)
                    let t = self.terminated_text(t);
                    self.write_text(io, &t);
                }
                Kind::Change(t) => {
                    // with a range, the text once, at its end (or for each line with `!`)
                    if c.a2.is_none() || c.neg || self.ranges[pc - 1] == Range::Off {
                        let t = self.terminated_text(t);
                        self.write_text(io, &t);
                    }
                    return End::Delete;
                }
                Kind::Branch(t) => pc = t.unwrap_or(prog.cmds.len()),
                Kind::BranchIf(t) => {
                    if self.tflag {
                        self.tflag = false;
                        pc = t.unwrap_or(prog.cmds.len());
                    }
                }
                Kind::BranchUnless(t) => {
                    if self.tflag {
                        self.tflag = false;
                    } else {
                        pc = t.unwrap_or(prog.cmds.len());
                    }
                }
                Kind::DeleteFirst => match memchr::memchr(b'\n', &self.ps) {
                    None => return End::Delete,
                    Some(i) => {
                        self.ps.drain(..=i);
                        return End::Restart;
                    }
                },
                Kind::Delete => return End::Delete,
                Kind::GetAppend => {
                    self.ps.push(b'\n');
                    let h = self.hs.clone();
                    self.ps.extend_from_slice(&h);
                    self.missing = self.hs_missing;
                }
                Kind::Get => {
                    self.ps = self.hs.clone();
                    self.missing = self.hs_missing;
                }
                Kind::HoldAppend => {
                    self.hs.push(b'\n');
                    let p = self.ps.clone();
                    self.hs.extend_from_slice(&p);
                    self.hs_missing = self.missing;
                }
                Kind::Hold => {
                    self.hs = self.ps.clone();
                    self.hs_missing = self.missing;
                }
                Kind::Exchange => {
                    std::mem::swap(&mut self.ps, &mut self.hs);
                    std::mem::swap(&mut self.missing, &mut self.hs_missing);
                }
                Kind::List(n) => {
                    let mut o = Vec::new();
                    list(&self.ps, n.unwrap_or(self.s.line_len), self.s.term, &mut o);
                    self.write_text(io, &o);
                }
                Kind::Next => {
                    if self.at_last(rd, io) {
                        // GNU: no next line ends the script; the line is printed as at
                        // the end of a cycle (unless POSIXLY_CORRECT). With -s/-i the
                        // next file is read on; otherwise the input is over.
                        if !self.s.posix && !self.s.quiet && !self.prog.quiet {
                            self.print_ps(io);
                        }
                        self.dump_appends(io);
                        if !self.more_files(rd, io) {
                            self.quit = Some(self.quit.unwrap_or(0));
                        }
                        return End::Delete;
                    }
                    if !self.s.quiet && !self.prog.quiet {
                        self.print_ps(io);
                    }
                    self.dump_appends(io);
                    self.read_into(rd, io, false);
                }
                Kind::NextAppend => {
                    if self.at_last(rd, io) {
                        if !self.s.posix && !self.s.quiet && !self.prog.quiet {
                            self.print_ps(io);
                        }
                        self.dump_appends(io);
                        if !self.more_files(rd, io) {
                            self.quit = Some(self.quit.unwrap_or(0));
                        }
                        return End::Delete;
                    }
                    self.dump_appends(io);
                    self.read_into(rd, io, true);
                }
                Kind::PrintFirst => {
                    let end = memchr::memchr(b'\n', &self.ps).unwrap_or(self.ps.len());
                    let first = self.ps[..end].to_vec();
                    let term = end < self.ps.len() || !self.missing;
                    self.write(io, None, &first, term);
                }
                Kind::Print => self.print_ps(io),
                Kind::Quit(code) => {
                    self.quit = Some(*code);
                    // GNU's `q` writes the line with its terminator, even the last
                    // line of a file that had none (and ends an unterminated one)
                    if !self.s.quiet && !self.prog.quiet {
                        let ps = std::mem::take(&mut self.ps);
                        self.write(io, None, &ps, true);
                        self.ps = ps;
                    } else {
                        self.end_missing(io);
                    }
                    self.dump_appends(io);
                    return End::Delete;
                }
                Kind::QuitSilent(code) => {
                    self.quit = Some(*code);
                    self.appends.clear();
                    return End::Delete;
                }
                Kind::ReadFile(f) => self.appends.push(Append::File(f.clone())),
                Kind::ReadLine(i) => {
                    if let Some(Some(r)) = self.rfiles.get_mut(*i) {
                        let mut v = Vec::new();
                        // the line as read: without a newline when the file's last had none
                        if r.read_until(b'\n', &mut v).is_ok_and(|n| n > 0) {
                            self.appends.push(Append::Text(v));
                        }
                    }
                }
                Kind::Write(i) => {
                    // like `p`: no terminator after a last line that had none
                    let ps = std::mem::take(&mut self.ps);
                    let term = !self.missing;
                    self.write(io, Some(*i), &ps, term);
                    self.ps = ps;
                }
                Kind::WriteFirst(i) => {
                    let end = memchr::memchr(b'\n', &self.ps).unwrap_or(self.ps.len());
                    let first = self.ps[..end].to_vec();
                    let term = end < self.ps.len() || !self.missing;
                    self.write(io, Some(*i), &first, term);
                }
                Kind::Subst(s) => {
                    if self.subst(s, io) {
                        self.tflag = true;
                    }
                }
                Kind::Translit(t) => self.translit(t),
                Kind::Zap => self.ps.clear(),
                Kind::FileName => {
                    let mut t = self.file.as_encoded_bytes().to_vec();
                    t.push(self.s.term);
                    self.write_text(io, &t);
                }
            }
        }
        End::Normal
    }

    /// Runs the script over every line of `rd` (one stream: all the operands, or one file
    /// with -s/-i). Line numbers go on from `line_no` unless the caller resets them.
    pub fn run(&mut self, rd: &mut Reader, io: &mut StageIo) {
        // a new stream: ranges and the t flag start over (GNU, with -s/-i)
        while self.quit.is_none() && !self.stopped {
            if !self.read_into(rd, io, false) {
                break;
            }
            self.tflag = false;
            loop {
                let end = self.cycle(rd, io);
                if self.fatal.is_some() {
                    // a run-time error stops at once: no autoprint (GNU's panic)
                    return;
                }
                match end {
                    End::Normal => {
                        if !self.s.quiet && !self.prog.quiet {
                            self.print_ps(io);
                        }
                        self.dump_appends(io);
                        break;
                    }
                    End::Delete => {
                        self.dump_appends(io);
                        break;
                    }
                    End::Restart => {
                        self.dump_appends(io);
                        if self.quit.is_some() || self.stopped {
                            break;
                        }
                        // GNU: `D` starts the next cycle without reading
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_escapes_and_wraps() {
        let mut o = Vec::new();
        list(b"a\tb\x01\\", 70, b'\n', &mut o);
        assert_eq!(o, b"a\\tb\\001\\\\$\n");
        let mut o = Vec::new();
        list(b"abc", 2, b'\n', &mut o);
        assert_eq!(o, b"a\\\nb\\\nc$\n");
        let mut o = Vec::new();
        list(&[b'x'; 5], 0, b'\n', &mut o);
        assert_eq!(o, b"xxxxx$\n");
    }

    #[test]
    fn case_conversion() {
        let mut c = CaseState::default();
        let mut o = Vec::new();
        c.set(Case::Upper);
        c.push(&mut o, b"ab", true);
        c.set(Case::End);
        c.set(Case::UpperOne);
        c.push(&mut o, b"cd", true);
        c.set(Case::Upper);
        c.push(&mut o, b"\xc3\xa9\xff", true);
        assert_eq!(o, b"ABCd\xc3\x89\xff");
    }
}
