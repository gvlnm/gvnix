//! The script compiler (GNU sed `compile.c`): the `-e`/`-f` pieces, joined by newlines as
//! GNU joins them, become a flat list of commands; blocks and branches become indices.
//! Errors carry GNU's wording and position (`-e expression #2, char 3: …`,
//! `file x.sed line 4: …`).

use gvnix_applet_api::gnu::{Dialect, PosixOptions, PosixRegex};
use gvnix_applet_api::prelude::*;

/// Where a piece of the script came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// `-e` (or the first operand), numbered from 1.
    Expr(usize),
    /// `-f FILE` (`-` for stdin).
    File(OsString),
}

#[derive(Clone, Debug)]
pub struct Piece {
    pub text: Vec<u8>,
    pub origin: Origin,
}

/// A regex as written: `None` is `//`, the last regex used at run time (the message is
/// GNU's for when there is none yet: an error only if it runs).
#[derive(Clone, Debug)]
pub struct Re(pub Option<Arc<PosixRegex>>, pub Option<Arc<str>>);

#[derive(Clone, Debug)]
pub enum Addr {
    Line(u64),
    Last,
    Re(Re),
    /// `first~step`
    Step(u64, u64),
    /// `0,/re/`
    Zero,
}

#[derive(Clone, Debug)]
pub enum Addr2 {
    Line(u64),
    Last,
    Re(Re),
    /// `addr1,+N`
    Plus(u64),
    /// `addr1,~N`
    Tilde(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Upper,
    Lower,
    UpperOne,
    LowerOne,
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Repl {
    Lit(Vec<u8>),
    Whole,
    Group(usize),
    Case(Case),
}

#[derive(Clone, Debug)]
pub struct Subst {
    pub re: Re,
    pub repl: Vec<Repl>,
    pub global: bool,
    /// Replace the Nth match (and with `g` every one after it).
    pub nth: u64,
    pub print: bool,
    pub wfile: Option<usize>,
}

/// One-character translation table of `y`.
#[derive(Clone, Debug)]
pub enum Translit {
    Bytes(Box<[u8; 256]>),
    Chars(Vec<(char, char)>),
}

#[derive(Clone, Debug)]
pub enum Kind {
    /// `{`: the index just past its `}`.
    Block(usize),
    EndBlock,
    LineNo,
    Append(Vec<u8>),
    Insert(Vec<u8>),
    Change(Vec<u8>),
    /// `b`, `t`, `T`: the target index (`None`: the end of the script).
    Branch(Option<usize>),
    BranchIf(Option<usize>),
    BranchUnless(Option<usize>),
    Label,
    DeleteFirst,
    Delete,
    GetAppend,
    Get,
    HoldAppend,
    Hold,
    Exchange,
    List(Option<usize>),
    NextAppend,
    Next,
    PrintFirst,
    Print,
    Quit(i32),
    QuitSilent(i32),
    ReadFile(OsString),
    /// `R`: index into the program's line readers.
    ReadLine(usize),
    Write(usize),
    WriteFirst(usize),
    Subst(Box<Subst>),
    Translit(Translit),
    Zap,
    FileName,
    Nop,
}

#[derive(Clone, Debug)]
pub struct Cmd {
    pub a1: Option<Addr>,
    pub a2: Option<Addr2>,
    pub neg: bool,
    pub kind: Kind,
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub cmds: Vec<Cmd>,
    /// `w` targets (`/dev/stdout`, `/dev/stderr` included), in order of first use.
    pub wfiles: Vec<OsString>,
    /// `R` sources.
    pub rfiles: Vec<OsString>,
    /// `r` sources (for the actions).
    pub read_files: Vec<OsString>,
    /// The script starts with `#n` on its own line: as `-n`.
    pub quiet: bool,
}

/// How the regexes are compiled.
#[derive(Clone, Copy, Debug)]
pub struct Opts {
    pub extended: bool,
    pub utf8: bool,
    /// `--posix`: GNU's extensions are errors.
    pub posix: bool,
}

struct C<'a> {
    s: Vec<u8>,
    i: usize,
    pieces: &'a [Piece],
    /// Where each piece starts in `s`.
    starts: Vec<usize>,
    o: Opts,
    p: Program,
    /// Open `{`: their command indices and where they were read (for `unmatched {`).
    blocks: Vec<(usize, usize)>,
    /// Labels defined, and branches to resolve.
    labels: Vec<(Vec<u8>, usize)>,
    jumps: Vec<(usize, Vec<u8>)>,
}

/// A compile error, already in GNU's words (without the `sed: ` prefix). One that GNU
/// treats as a panic (exit 4: a missing label) starts with [`PANIC`].
pub type CompileError = String;

/// The marker of a compile error that exits 4.
pub const PANIC: char = '\u{1}';

/// The message and exit status of a compile error.
pub fn split_error(e: &str) -> (&str, u8) {
    match e.strip_prefix(PANIC) {
        Some(m) => (m, 4),
        None => (e, 1),
    }
}

const EOF: i32 = -1;

impl C<'_> {
    fn peek(&self) -> i32 {
        self.s.get(self.i).map_or(EOF, |&c| i32::from(c))
    }
    fn get(&mut self) -> i32 {
        let c = self.peek();
        if c != EOF {
            self.i += 1;
        }
        c
    }
    fn unget(&mut self) {
        self.i = self.i.saturating_sub(1);
    }
    fn nonblank(&mut self) -> i32 {
        loop {
            let c = self.get();
            if c != i32::from(b' ') && c != i32::from(b'\t') {
                return c;
            }
        }
    }

    /// GNU's location: the piece and the characters read in it (`char 0` when
    /// `at_zero`).
    fn err_at(&self, msg: &str, at_zero: bool) -> CompileError {
        // the piece of the last character read
        let last = self.i.saturating_sub(1);
        let k = self.starts.iter().rposition(|&st| st <= last).unwrap_or(0);
        let off = if at_zero {
            0
        } else {
            self.i.saturating_sub(self.starts[k])
        };
        match &self.pieces[k].origin {
            Origin::Expr(n) => format!("-e expression #{n}, char {off}: {msg}"),
            Origin::File(f) => {
                // the line of the last character read (a newline ends its own line)
                let line = 1 + self.s[self.starts[k]..last.max(self.starts[k])]
                    .iter()
                    .filter(|&&c| c == b'\n')
                    .count();
                format!(
                    "file {} line {line}: {msg}",
                    f.to_string_lossy() // lint: allow(lossy) message
                )
            }
        }
    }
    fn err(&self, msg: &str) -> CompileError {
        self.err_at(msg, false)
    }

    fn number(&mut self, first: i32) -> u64 {
        let mut n: u64 = u64::from((first - i32::from(b'0')) as u8);
        while (i32::from(b'0')..=i32::from(b'9')).contains(&self.peek()) {
            let d = (self.get() - i32::from(b'0')) as u64;
            n = n.saturating_mul(10).saturating_add(d);
        }
        n
    }

    /// The text up to an unescaped `delim` (GNU `match_slash`): `\delim` becomes `delim`,
    /// `\n` stays an escape for the regex or the replacement, `\` + newline is a newline.
    /// `None` when a newline or the end comes first.
    fn slashed(&mut self, delim: u8, regex: bool) -> Option<Vec<u8>> {
        let mut v = Vec::new();
        loop {
            let c = self.get();
            if c == EOF {
                return None;
            }
            let c = c as u8;
            if c == delim {
                return Some(v);
            }
            if c == b'\n' {
                // the newline is not counted in the error's position (GNU)
                self.unget();
                return None;
            }
            if c == b'[' && regex {
                // a bracket expression: the delimiter is an ordinary character in it
                v.push(c);
                if !self.bracket(&mut v) {
                    return None;
                }
                continue;
            }
            if c == b'\\' {
                let n = self.get();
                if n == EOF {
                    return None;
                }
                let n = n as u8;
                if n == delim {
                    v.push(n);
                } else if n == b'\n' {
                    if regex {
                        v.push(b'\n');
                    } else {
                        v.extend_from_slice(b"\\\n");
                    }
                } else {
                    v.push(b'\\');
                    v.push(n);
                }
                continue;
            }
            v.push(c);
        }
    }

    /// Copies a bracket expression (after its `[`) up to and including its `]`; `false`
    /// at a newline or the end (then the caller reports the command unterminated).
    fn bracket(&mut self, v: &mut Vec<u8>) -> bool {
        let mut first = true;
        if self.peek() == i32::from(b'^') {
            v.push(b'^');
            self.get();
        }
        loop {
            let c = self.get();
            if c == EOF || c == i32::from(b'\n') {
                if c != EOF {
                    self.unget();
                }
                return false;
            }
            let c = c as u8;
            v.push(c);
            if c == b']' && !first {
                return true;
            }
            first = false;
            if c == b'['
                && matches!(self.peek(), x if x == i32::from(b':') || x == i32::from(b'.') || x == i32::from(b'='))
            {
                let d = self.get() as u8;
                v.push(d);
                loop {
                    let x = self.get();
                    if x == EOF || x == i32::from(b'\n') {
                        if x != EOF {
                            self.unget();
                        }
                        return false;
                    }
                    v.push(x as u8);
                    if x as u8 == d && self.peek() == i32::from(b']') {
                        v.push(self.get() as u8);
                        break;
                    }
                }
            }
        }
    }

    fn regex(&mut self, body: Vec<u8>, icase: bool, multiline: bool) -> Result<Re, CompileError> {
        if body.is_empty() {
            let msg = self.err_at("no previous regular expression", true);
            return Ok(Re(None, Some(msg.into())));
        }
        let o = PosixOptions {
            dialect: if self.o.extended {
                Dialect::Extended
            } else {
                Dialect::Basic
            },
            icase,
            multiline,
            utf8: self.o.utf8,
            sed_escapes: true,
        };
        PosixRegex::new(&body, &o)
            .map(|r| Re(Some(Arc::new(r)), None))
            .map_err(|e| self.err(&e.to_string()))
    }

    fn addr_regex(&mut self, delim: u8) -> Result<Re, CompileError> {
        let Some(body) = self.slashed(delim, true) else {
            return Err(self.err("unterminated address regex"));
        };
        let (mut icase, mut multi) = (false, false);
        loop {
            match self.peek() {
                c if c == i32::from(b'I') => {
                    self.get();
                    icase = true;
                }
                c if c == i32::from(b'M') => {
                    self.get();
                    multi = true;
                }
                _ => break,
            }
        }
        self.regex(body, icase, multi)
    }

    fn addr1(&mut self, c: i32) -> Result<Option<Addr>, CompileError> {
        if c == i32::from(b'/') {
            return Ok(Some(Addr::Re(self.addr_regex(b'/')?)));
        }
        if c == i32::from(b'\\') {
            let d = self.get();
            if d == EOF || d == i32::from(b'\n') || d == i32::from(b'\\') {
                return Err(self.err("unterminated address regex"));
            }
            return Ok(Some(Addr::Re(self.addr_regex(d as u8)?)));
        }
        if c == i32::from(b'$') {
            return Ok(Some(Addr::Last));
        }
        if (i32::from(b'0')..=i32::from(b'9')).contains(&c) {
            let n = self.number(c);
            if self.peek() == i32::from(b'~') && !self.o.posix {
                self.get();
                let c2 = self.get();
                let step = if (i32::from(b'0')..=i32::from(b'9')).contains(&c2) {
                    self.number(c2)
                } else {
                    if c2 != EOF {
                        self.unget();
                    }
                    0
                };
                if n == 0 && step == 0 {
                    return Ok(Some(Addr::Zero));
                }
                return Ok(Some(Addr::Step(n, step)));
            }
            return Ok(Some(if n == 0 { Addr::Zero } else { Addr::Line(n) }));
        }
        Ok(None)
    }

    fn addr2(&mut self) -> Result<Addr2, CompileError> {
        let c = self.nonblank();
        if c == i32::from(b'+') || c == i32::from(b'~') {
            if self.o.posix {
                return Err(self.err("unexpected `,'"));
            }
            // no digits: 0 (GNU), the next character is the command
            let d = self.get();
            let n = if (i32::from(b'0')..=i32::from(b'9')).contains(&d) {
                self.number(d)
            } else {
                if d != EOF {
                    self.unget();
                }
                0
            };
            return Ok(if c == i32::from(b'+') {
                Addr2::Plus(n)
            } else {
                Addr2::Tilde(n)
            });
        }
        match self.addr1(c)? {
            Some(Addr::Line(n)) => Ok(Addr2::Line(n)),
            Some(Addr::Zero) => Err(self.err("invalid usage of line address 0")),
            Some(Addr::Last) => Ok(Addr2::Last),
            Some(Addr::Re(r)) => Ok(Addr2::Re(r)),
            Some(Addr::Step(n, _)) => Ok(Addr2::Line(n)),
            None => Err(self.err("unexpected `,'")),
        }
    }

    /// After a command: blanks, then the end, a newline, `;`, or a `}`/`#` left for the
    /// next round (GNU `read_end_of_cmd`).
    fn end_of_cmd(&mut self) -> Result<(), CompileError> {
        let c = self.nonblank();
        if c == EOF || c == i32::from(b'\n') || c == i32::from(b';') {
            return Ok(());
        }
        if c == i32::from(b'}') || c == i32::from(b'#') {
            self.unget();
            return Ok(());
        }
        Err(self.err("extra characters after command"))
    }

    /// A label (`:a`, `b a`): blanks skipped, up to `;` or a newline, trailing blanks cut.
    fn label(&mut self, colon: bool) -> Vec<u8> {
        let mut c = self.nonblank();
        let mut v = Vec::new();
        while c != EOF && c != i32::from(b'\n') && c != i32::from(b';') {
            if !colon && c == i32::from(b'}') {
                break;
            }
            v.push(c as u8);
            c = self.get();
        }
        if c == i32::from(b'}') {
            self.unget();
        }
        while v.last().is_some_and(|&b| b == b' ' || b == b'\t') {
            v.pop();
        }
        v
    }

    /// A file name: blanks skipped, the rest of the line.
    fn filename(&mut self) -> Result<OsString, CompileError> {
        let mut c = self.nonblank();
        let mut v = Vec::new();
        while c != EOF && c != i32::from(b'\n') {
            v.push(c as u8);
            c = self.get();
        }
        if v.is_empty() {
            return Err(self.err("missing filename in r/R/w/W commands"));
        }
        Ok(crate::platform::os_from_bytes(&v))
    }

    fn wfile(&mut self, name: OsString) -> usize {
        match self.p.wfiles.iter().position(|f| *f == name) {
            Some(i) => i,
            None => {
                self.p.wfiles.push(name);
                self.p.wfiles.len() - 1
            }
        }
    }

    /// The escapes GNU converts in `a`/`i`/`c` text, `y` strings and replacements.
    fn escape(&mut self, n: u8, out: &mut Vec<u8>) -> bool {
        let simple = match n {
            b'a' => Some(7),
            b'f' => Some(12),
            b'n' => Some(b'\n'),
            b'r' => Some(b'\r'),
            b't' => Some(b'\t'),
            b'v' => Some(11),
            _ => None,
        };
        if let Some(b) = simple {
            out.push(b);
            return true;
        }
        let (radix, max) = match n {
            b'd' => (10, 3),
            b'o' => (8, 3),
            b'x' => (16, 2),
            b'c' => {
                let x = self.peek();
                if x == EOF {
                    return false;
                }
                self.get();
                out.push((x as u8).to_ascii_uppercase() ^ 0x40);
                return true;
            }
            _ => return false,
        };
        let mut v: u32 = 0;
        let mut k = 0;
        while k < max
            && let Some(d) = (self.peek() as u8 as char).to_digit(radix)
            && self.peek() != EOF
        {
            v = v * radix + d;
            self.get();
            k += 1;
        }
        if k == 0 {
            return false;
        }
        out.push((v & 0xff) as u8);
        true
    }

    /// `a`, `i`, `c` text (GNU `read_text`): `None` when there is none at all.
    fn text(&mut self) -> Result<Option<Vec<u8>>, CompileError> {
        let mut c = self.nonblank();
        if c == EOF || (self.o.posix && c != i32::from(b'\\')) {
            return Err(self.err("expected \\ after `a', `c' or `i'"));
        }
        if c == i32::from(b'\\') {
            c = self.get();
            if c == EOF {
                if self.o.posix {
                    return Err(self.err("incomplete command"));
                }
                return Ok(None);
            }
            if c == i32::from(b'\n') {
                c = self.get();
                if c == EOF {
                    return Ok(Some(Vec::new()));
                }
            }
        }
        let mut v = Vec::new();
        while c != EOF && c != i32::from(b'\n') {
            if c == i32::from(b'\\') {
                let n = self.get();
                if n == EOF {
                    break;
                }
                let n = n as u8;
                if n == b'\n' {
                    v.push(b'\n');
                } else if !self.escape(n, &mut v) {
                    v.push(n);
                }
            } else {
                v.push(c as u8);
            }
            c = self.get();
        }
        Ok(Some(v))
    }

    /// The replacement of `s` (escapes kept by `slashed`).
    fn replacement(&mut self, raw: &[u8]) -> Vec<Repl> {
        let mut parts = Vec::new();
        let mut lit = Vec::new();
        let flush = |lit: &mut Vec<u8>, parts: &mut Vec<Repl>| {
            if !lit.is_empty() {
                parts.push(Repl::Lit(std::mem::take(lit)));
            }
        };
        let mut i = 0;
        while i < raw.len() {
            let c = raw[i];
            i += 1;
            if c == b'&' {
                flush(&mut lit, &mut parts);
                parts.push(Repl::Whole);
                continue;
            }
            if c != b'\\' || i >= raw.len() {
                lit.push(c);
                continue;
            }
            let n = raw[i];
            i += 1;
            match n {
                b'0'..=b'9' => {
                    flush(&mut lit, &mut parts);
                    parts.push(if n == b'0' {
                        Repl::Whole
                    } else {
                        Repl::Group(usize::from(n - b'0'))
                    });
                }
                b'L' | b'U' | b'l' | b'u' | b'E' => {
                    flush(&mut lit, &mut parts);
                    parts.push(Repl::Case(match n {
                        b'L' => Case::Lower,
                        b'U' => Case::Upper,
                        b'l' => Case::LowerOne,
                        b'u' => Case::UpperOne,
                        _ => Case::End,
                    }));
                }
                b'\n' => lit.push(b'\n'),
                b'&' => lit.push(b'&'),
                b'\\' => lit.push(b'\\'),
                _ => {
                    // numeric and letter escapes, through a small sub-reader
                    let save = (std::mem::take(&mut self.s), self.i);
                    self.s = raw.to_vec();
                    self.i = i;
                    let ok = self.escape(n, &mut lit);
                    i = self.i;
                    self.s = save.0;
                    self.i = save.1;
                    if !ok {
                        lit.push(n);
                    }
                }
            }
        }
        flush(&mut lit, &mut parts);
        parts
    }

    fn subst(&mut self) -> Result<Kind, CompileError> {
        let d = self.get();
        if d == EOF || d == i32::from(b'\n') || d == i32::from(b'\\') {
            return Err(self.err("unterminated `s' command"));
        }
        let d = d as u8;
        let Some(re) = self.slashed(d, true) else {
            return Err(self.err("unterminated `s' command"));
        };
        let Some(raw) = self.slashed(d, false) else {
            return Err(self.err("unterminated `s' command"));
        };
        let (mut global, mut print, mut nth, mut icase, mut multi) =
            (false, false, None::<u64>, false, false);
        let mut wfile = None;
        loop {
            let c = self.get();
            match c {
                x if x == i32::from(b'g') => {
                    if global {
                        return Err(self.err("multiple `g' options to `s' command"));
                    }
                    global = true;
                }
                x if x == i32::from(b'p') => {
                    if print {
                        return Err(self.err("multiple `p' options to `s' command"));
                    }
                    print = true;
                }
                x if (i32::from(b'0')..=i32::from(b'9')).contains(&x) => {
                    if nth.is_some() {
                        return Err(self.err("multiple number options to `s' command"));
                    }
                    let n = self.number(x);
                    if n == 0 {
                        return Err(self.err("number option to `s' command may not be zero"));
                    }
                    nth = Some(n);
                }
                x if !self.o.posix && (x == i32::from(b'i') || x == i32::from(b'I')) => {
                    icase = true
                }
                x if !self.o.posix && (x == i32::from(b'm') || x == i32::from(b'M')) => {
                    multi = true
                }
                x if x == i32::from(b'e') => {
                    return Err(UNSUPPORTED_E.to_string());
                }
                x if x == i32::from(b'w') => {
                    let f = self.filename()?;
                    wfile = Some(self.wfile(f));
                    break;
                }
                x if x == EOF
                    || x == i32::from(b'\n')
                    || x == i32::from(b';')
                    || x == i32::from(b' ')
                    || x == i32::from(b'\t') =>
                {
                    if x == i32::from(b' ') || x == i32::from(b'\t') {
                        self.unget();
                        self.end_of_cmd()?;
                    }
                    break;
                }
                x if x == i32::from(b'}') || x == i32::from(b'#') => {
                    self.unget();
                    break;
                }
                _ => return Err(self.err("unknown option to `s'")),
            }
        }
        let re = self.regex(re, icase, multi)?;
        let repl = self.replacement(&raw);
        let groups = re.0.as_ref().map_or(9, |r| r.groups());
        for p in &repl {
            if let Repl::Group(g) = p
                && *g > groups
            {
                return Err(self.err(&format!("invalid reference \\{g} on `s' command's RHS")));
            }
        }
        Ok(Kind::Subst(Box::new(Subst {
            re,
            repl,
            global,
            nth: nth.unwrap_or(1),
            print,
            wfile,
        })))
    }

    fn translit(&mut self) -> Result<Kind, CompileError> {
        let d = self.get();
        if d == EOF || d == i32::from(b'\n') || d == i32::from(b'\\') {
            return Err(self.err("unterminated `y' command"));
        }
        let d = d as u8;
        let mut part = || -> Option<Vec<u8>> {
            let mut v = Vec::new();
            loop {
                let c = self.get();
                if c == EOF || c == i32::from(b'\n') {
                    return None;
                }
                let c = c as u8;
                if c == d {
                    return Some(v);
                }
                if c == b'\\' {
                    let n = self.get();
                    if n == EOF {
                        return None;
                    }
                    let n = n as u8;
                    if n == d {
                        v.push(d);
                    } else if n == b'\\' {
                        v.push(b'\\');
                    } else if n == b'\n' {
                        v.push(b'\n');
                    } else if !self.escape(n, &mut v) {
                        v.push(b'\\');
                        v.push(n);
                    }
                    continue;
                }
                v.push(c);
            }
        };
        let Some(src) = part() else {
            return Err(self.err("unterminated `y' command"));
        };
        let Some(dst) = part() else {
            return Err(self.err("unterminated `y' command"));
        };
        let to_chars = |b: &[u8]| -> Option<Vec<char>> {
            std::str::from_utf8(b).ok().map(|s| s.chars().collect())
        };
        let t = if self.o.utf8
            && let (Some(a), Some(b)) = (to_chars(&src), to_chars(&dst))
            && (a.iter().chain(&b).any(|c| !c.is_ascii()))
        {
            if a.len() != b.len() {
                return Err(self.err("strings for `y' command are different lengths"));
            }
            Translit::Chars(a.into_iter().zip(b).collect())
        } else {
            if src.len() != dst.len() {
                return Err(self.err("strings for `y' command are different lengths"));
            }
            let mut m = Box::new([0u8; 256]);
            for (i, b) in m.iter_mut().enumerate() {
                *b = i as u8;
            }
            for (a, b) in src.iter().zip(&dst) {
                m[usize::from(*a)] = *b;
            }
            Translit::Bytes(m)
        };
        Ok(Kind::Translit(t))
    }

    fn command(&mut self) -> Result<bool, CompileError> {
        // blanks, `;` and newlines between commands
        let mut c;
        loop {
            c = self.get();
            if c == EOF {
                return Ok(false);
            }
            if !matches!(c as u8, b' ' | b'\t' | b'\n' | b';') {
                break;
            }
        }
        let a1 = self.addr1(c)?;
        let mut a2 = None;
        if a1.is_some() {
            c = self.nonblank();
            if c == i32::from(b',') {
                a2 = Some(self.addr2()?);
                c = self.nonblank();
            }
        }
        // `0,/re/` (not with --posix) and GNU's `0r FILE`
        if matches!(a1, Some(Addr::Zero))
            && (self.o.posix || !matches!(a2, Some(Addr2::Re(_))))
            && !(a2.is_none() && c == i32::from(b'r') && !self.o.posix)
        {
            // reported after the command letter is read, as GNU does
            self.get();
            return Err(self.err("invalid usage of line address 0"));
        }
        let mut neg = false;
        if c == i32::from(b'!') {
            neg = true;
            c = self.nonblank();
            if c == i32::from(b'!') {
                return Err(self.err("multiple `!'s"));
            }
        }
        if c == EOF || c == i32::from(b'\n') || c == i32::from(b';') {
            return Err(self.err("missing command"));
        }
        let has_addr = a1.is_some();
        let two = a2.is_some();
        let one_addr = |me: &Self| -> Result<(), CompileError> {
            if two {
                Err(me.err("command only uses one address"))
            } else {
                Ok(())
            }
        };
        if self.o.posix
            && matches!(
                c as u8,
                b'z' | b'W' | b'R' | b'F' | b'T' | b'e' | b'v' | b'L'
            )
        {
            return Err(self.err(&format!("unknown command: `{}'", c as u8 as char)));
        }
        let kind = match c as u8 {
            b'#' => {
                if has_addr {
                    return Err(self.err("comments don't accept any addresses"));
                }
                // `#n` on the first line of the script is `-n`
                // (GNU 4.9 takes any script that starts with `#n`, even `#nx`)
                if self.i == 1 && self.s.get(1) == Some(&b'n') {
                    self.p.quiet = true;
                }
                while !matches!(self.peek(), EOF) && self.peek() != i32::from(b'\n') {
                    self.get();
                }
                return Ok(true);
            }
            b'{' => {
                self.blocks.push((self.p.cmds.len(), self.i));
                Kind::Block(0)
            }
            b'}' => {
                if has_addr {
                    return Err(self.err("`}' doesn't want any addresses"));
                }
                let Some((open, _)) = self.blocks.pop() else {
                    return Err(self.err("unexpected `}'"));
                };
                let here = self.p.cmds.len();
                if let Kind::Block(end) = &mut self.p.cmds[open].kind {
                    *end = here + 1;
                }
                self.end_of_cmd()?;
                self.p.cmds.push(Cmd {
                    a1: None,
                    a2: None,
                    neg: false,
                    kind: Kind::EndBlock,
                });
                return Ok(true);
            }
            b':' => {
                if has_addr {
                    return Err(self.err(": doesn't want any addresses"));
                }
                let l = self.label(true);
                if l.is_empty() {
                    return Err(self.err("\":\" lacks a label"));
                }
                self.labels.push((l, self.p.cmds.len()));
                Kind::Label
            }
            b'=' => {
                self.end_of_cmd()?;
                Kind::LineNo
            }
            b'a' | b'i' | b'c' => {
                let t = self.text()?;
                let t = match t {
                    Some(t) => {
                        let mut t = t;
                        t.push(b'\n');
                        t
                    }
                    None => Vec::new(),
                };
                match c as u8 {
                    b'a' => Kind::Append(t),
                    b'i' => Kind::Insert(t),
                    _ => Kind::Change(t),
                }
            }
            b'b' | b't' | b'T' => {
                let l = self.label(false);
                if !l.is_empty() {
                    self.jumps.push((self.p.cmds.len(), l));
                }
                match c as u8 {
                    b'b' => Kind::Branch(None),
                    b't' => Kind::BranchIf(None),
                    _ => Kind::BranchUnless(None),
                }
            }
            b'D' => {
                self.end_of_cmd()?;
                Kind::DeleteFirst
            }
            b'd' => {
                self.end_of_cmd()?;
                Kind::Delete
            }
            b'G' => {
                self.end_of_cmd()?;
                Kind::GetAppend
            }
            b'g' => {
                self.end_of_cmd()?;
                Kind::Get
            }
            b'H' => {
                self.end_of_cmd()?;
                Kind::HoldAppend
            }
            b'h' => {
                self.end_of_cmd()?;
                Kind::Hold
            }
            b'x' => {
                self.end_of_cmd()?;
                Kind::Exchange
            }
            b'N' => {
                self.end_of_cmd()?;
                Kind::NextAppend
            }
            b'n' => {
                self.end_of_cmd()?;
                Kind::Next
            }
            b'P' => {
                self.end_of_cmd()?;
                Kind::PrintFirst
            }
            b'p' => {
                self.end_of_cmd()?;
                Kind::Print
            }
            b'z' => {
                self.end_of_cmd()?;
                Kind::Zap
            }
            b'F' => {
                self.end_of_cmd()?;
                Kind::FileName
            }
            b'l' | b'L' | b'q' | b'Q' => {
                if c as u8 != b'l' {
                    one_addr(self)?;
                }
                let n = self.nonblank();
                let num = if (i32::from(b'0')..=i32::from(b'9')).contains(&n) {
                    Some(self.number(n))
                } else {
                    if n != EOF {
                        self.unget();
                    }
                    None
                };
                self.end_of_cmd()?;
                match c as u8 {
                    b'q' => Kind::Quit(num.unwrap_or(0) as i32),
                    b'Q' => Kind::QuitSilent(num.unwrap_or(0) as i32),
                    _ => Kind::List(num.map(|n| n as usize)),
                }
            }
            b'r' => {
                let f = self.filename()?;
                self.p.read_files.push(f.clone());
                Kind::ReadFile(f)
            }
            b'R' => {
                let f = self.filename()?;
                let i = match self.p.rfiles.iter().position(|x| *x == f) {
                    Some(i) => i,
                    None => {
                        self.p.rfiles.push(f);
                        self.p.rfiles.len() - 1
                    }
                };
                Kind::ReadLine(i)
            }
            b'w' | b'W' => {
                let f = self.filename()?;
                let i = self.wfile(f);
                if c as u8 == b'w' {
                    Kind::Write(i)
                } else {
                    Kind::WriteFirst(i)
                }
            }
            b's' => self.subst()?,
            b'y' => {
                let t = self.translit()?;
                self.end_of_cmd()?;
                t
            }
            b'e' => return Err(UNSUPPORTED_E.to_string()),
            b'v' => {
                // `v [VERSION]`: GNU 4.9 or older is fine
                let mut c = self.nonblank();
                let mut parts: Vec<u64> = Vec::new();
                let mut cur: Option<u64> = None;
                while c != EOF && !matches!(c as u8, b'\n' | b';' | b'}' | b' ' | b'\t') {
                    match c as u8 {
                        d @ b'0'..=b'9' => {
                            cur = Some(
                                cur.unwrap_or(0)
                                    .saturating_mul(10)
                                    .saturating_add(u64::from(d - b'0')),
                            )
                        }
                        b'.' if cur.is_some() => parts.push(cur.take().unwrap_or(0)),
                        _ => return Err(self.err("expected newer version of sed")),
                    }
                    c = self.get();
                }
                if let Some(n) = cur {
                    parts.push(n);
                }
                if c == i32::from(b'}') || c == i32::from(b' ') || c == i32::from(b'\t') {
                    self.unget();
                }
                let want = (
                    parts.first().copied().unwrap_or(4),
                    parts.get(1).copied().unwrap_or(0),
                    parts.get(2).copied().unwrap_or(0),
                );
                if want > (4, 9, 0) {
                    return Err(self.err("expected newer version of sed"));
                }
                Kind::Nop
            }
            other => {
                return Err(self.err(&format!("unknown command: `{}'", other as char)));
            }
        };
        self.p.cmds.push(Cmd { a1, a2, neg, kind });
        Ok(true)
    }
}

/// The marker for the out-of-scope `e` (spec card §3): `parse()` maps it to
/// `UsageError::unsupported`.
pub const UNSUPPORTED_E: &str = "\u{0}unsupported:e";

/// Compiles the pieces in order.
pub fn compile(pieces: &[Piece], o: Opts) -> Result<Program, CompileError> {
    let mut s = Vec::new();
    let mut starts = Vec::new();
    for (k, p) in pieces.iter().enumerate() {
        if k > 0 {
            s.push(b'\n');
        }
        starts.push(s.len());
        s.extend_from_slice(&p.text);
    }
    let mut c = C {
        s,
        i: 0,
        pieces,
        starts,
        o,
        p: Program::default(),
        blocks: Vec::new(),
        labels: Vec::new(),
        jumps: Vec::new(),
    };
    if pieces.is_empty() {
        return Ok(c.p);
    }
    while c.command()? {}
    if let Some(&(_, at)) = c.blocks.last() {
        // reported against the piece the `{` is in (GNU)
        c.i = at;
        return Err(c.err_at("unmatched `{'", true));
    }
    for (at, name) in std::mem::take(&mut c.jumps) {
        let Some(&(_, target)) = c.labels.iter().find(|(l, _)| *l == name) else {
            return Err(format!(
                "\u{1}can't find label for jump to `{}'",
                String::from_utf8_lossy(&name)
            ));
        };
        match &mut c.p.cmds[at].kind {
            Kind::Branch(t) | Kind::BranchIf(t) | Kind::BranchUnless(t) => *t = Some(target),
            _ => {}
        }
    }
    Ok(c.p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(scripts: &[&str]) -> Result<Program, String> {
        let pieces: Vec<Piece> = scripts
            .iter()
            .enumerate()
            .map(|(i, s)| Piece {
                text: s.as_bytes().to_vec(),
                origin: Origin::Expr(i + 1),
            })
            .collect();
        compile(
            &pieces,
            Opts {
                extended: false,
                utf8: true,
                posix: false,
            },
        )
    }

    #[test]
    fn gnu_messages_and_positions() {
        let m = |s: &[&str]| e(s).unwrap_err();
        assert_eq!(
            m(&["s/a/b"]),
            "-e expression #1, char 5: unterminated `s' command"
        );
        assert_eq!(
            m(&["p", "s/x"]),
            "-e expression #2, char 3: unterminated `s' command"
        );
        assert_eq!(m(&["k"]), "-e expression #1, char 1: unknown command: `k'");
        assert_eq!(
            m(&["1,2,3p"]),
            "-e expression #1, char 4: unknown command: `,'"
        );
        assert_eq!(
            m(&["/x"]),
            "-e expression #1, char 2: unterminated address regex"
        );
        assert_eq!(
            m(&["s/a/b/gg"]),
            "-e expression #1, char 8: multiple `g' options to `s' command"
        );
        assert_eq!(
            m(&["y/ab/x/"]),
            "-e expression #1, char 7: strings for `y' command are different lengths"
        );
        assert_eq!(
            m(&["s/\\(a/b/"]),
            "-e expression #1, char 8: Unmatched ( or \\("
        );
        assert_eq!(
            split_error(&m(&["b nolabel"])),
            ("can't find label for jump to `nolabel'", 4)
        );
        assert_eq!(m(&["}"]), "-e expression #1, char 1: unexpected `}'");
        assert_eq!(m(&["{p"]), "-e expression #1, char 0: unmatched `{'");
        assert_eq!(
            m(&["a"]),
            "-e expression #1, char 1: expected \\ after `a', `c' or `i'"
        );
        assert_eq!(
            m(&["0p"]),
            "-e expression #1, char 2: invalid usage of line address 0"
        );
        assert_eq!(
            m(&["s/a/\\1/"]),
            "-e expression #1, char 7: invalid reference \\1 on `s' command's RHS"
        );
        assert_eq!(
            m(&["=x"]),
            "-e expression #1, char 2: extra characters after command"
        );
        assert_eq!(
            m(&["1,2q"]),
            "-e expression #1, char 4: command only uses one address"
        );
    }

    #[test]
    fn commands_blocks_labels() {
        let p = e(&[":a;N;$!ba;s/\\n/,/g"]).unwrap();
        assert!(matches!(p.cmds[2].kind, Kind::Branch(Some(0))));
        let p = e(&["1{p;p}", "$!d"]).unwrap();
        assert!(matches!(p.cmds[0].kind, Kind::Block(4)));
        assert!(p.cmds[4].neg);
        let p = e(&["1a foo", "2i\\", "bar\\", "baz"]).unwrap();
        assert!(matches!(&p.cmds[0].kind, Kind::Append(t) if t == b"foo\n"));
        assert!(matches!(&p.cmds[1].kind, Kind::Insert(t) if t == b"bar\nbaz\n"));
        let p = e(&["#n", "p"]).unwrap();
        assert!(p.quiet);
        let p = e(&["s/a/b/w out", "w /dev/stdout"]).unwrap();
        assert_eq!(p.wfiles, ["out", "/dev/stdout"]);
        let p = e(&["y/abc/xyz/"]).unwrap();
        assert!(
            matches!(&p.cmds[0].kind, Kind::Translit(Translit::Bytes(m)) if m[b'a' as usize] == b'x')
        );
        let p = e(&["s/\\(a\\)/\\U\\1\\E&\\n\\t/2g"]).unwrap();
        let Kind::Subst(s) = &p.cmds[0].kind else {
            panic!()
        };
        assert_eq!(s.nth, 2);
        assert!(s.global);
        assert_eq!(
            s.repl,
            vec![
                Repl::Case(Case::Upper),
                Repl::Group(1),
                Repl::Case(Case::End),
                Repl::Whole,
                Repl::Lit(b"\n\t".to_vec())
            ]
        );
    }
}
