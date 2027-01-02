//! What every mode of `tar` does: messages and the status, the names, the archive as a
//! stream of bytes.

use super::args::{Item, ListRule, TarArgs, clean, known_option, list_line};
use super::filter::{Method, Unpacked};
use super::header::BLOCK;
use super::list::{Lines, Shown};
use super::names::{BACKUPS, Pattern, Rule, VCS, colon, has_wildcards, shown};
use super::reader::{Fail, NAME_LIMIT, Note, Pull, Reader};
use gvnix_applet_api::fs::ReadHandle;
use gvnix_applet_api::prelude::*;
use gvnix_compress::frame::{CHUNK, StageReader};
use gvnix_compress::opts::os_from_bytes;
use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};

/// The invocation ends here.
#[derive(Debug)]
pub(super) enum Halt {
    /// An error was told.
    Fatal,
    /// Nobody reads the output.
    Closed,
    Cancelled,
}

/// One invocation.
pub(super) struct Run<'a> {
    pub a: &'a TarArgs,
    pub ctx: &'a RunCtx,
    pub io: &'a mut StageIo,
    /// The status so far.
    pub code: u8,
    pub lines: Lines,
    /// What `-v` prints goes to standard error: the output has something else.
    pub aside: bool,
    /// The stage input was given away.
    input_used: Option<&'static str>,
}

impl<'a> Run<'a> {
    pub fn new(a: &'a TarArgs, ctx: &'a RunCtx, io: &'a mut StageIo) -> Run<'a> {
        Run {
            a,
            ctx,
            io,
            code: 0,
            lines: Lines::of(a),
            aside: false,
            input_used: None,
        }
    }

    fn say(&mut self, text: String, path: Option<&[u8]>, e: Option<&io::Error>) {
        let mut r = ErrRecord::new("tar", text);
        if let Some(p) = path {
            r = r.path(Path::new(&os_from_bytes(p)));
        }
        if let Some(e) = e {
            r.errno = gvnix_sys::errno_name(e).map(str::to_string);
            r.code = e.raw_os_error().map(i64::from);
        }
        self.io.err_record(r);
    }

    /// A warning that changes nothing. `keyword`: the one of `--warning`.
    pub fn warn(&mut self, keyword: &str, text: impl Into<String>) {
        if !self.a.quiet.contains(keyword) {
            // no error record: those set the status
            let _ = self.io.out().flush();
            let _ = self
                .io
                .err()
                .line(format!("tar: {}", text.into()).as_bytes());
            let _ = self.io.err().flush();
        }
    }

    /// An error after which the work goes on; the status is 2.
    pub fn error(&mut self, text: impl Into<String>) {
        self.say(text.into(), None, None);
        self.code = 2;
    }

    /// Like [`Run::error`] about a file: `NAME: Cannot WHAT: reason`.
    pub fn failed(&mut self, name: &[u8], what: &str, e: &io::Error) {
        let t = format!("{}: {what}: {}", colon(name), error_text(e));
        self.say(t, Some(name), Some(e));
        self.code = 2;
    }

    /// Something is not as it was: the status is 1.
    pub fn differs(&mut self, keyword: &str, text: String) {
        self.warn(keyword, text);
        if !self.a.ignore_failed_read {
            self.code = self.code.max(1);
        }
    }

    /// An error that ends everything.
    pub fn fatal(&mut self, text: impl Into<String>) -> Halt {
        self.error(text);
        self.say("Error is not recoverable: exiting now".into(), None, None);
        Halt::Fatal
    }

    /// The line after an error of the command line.
    pub fn hint(&mut self) -> Halt {
        let t = "Try 'tar --help' or 'tar --usage' for more information.\n";
        let _ = self.io.err().bytes(t.as_bytes());
        Halt::Fatal
    }

    pub fn fatal_io(&mut self, name: &[u8], what: &str, e: &io::Error) -> Halt {
        self.failed(name, what, e);
        self.say("Error is not recoverable: exiting now".into(), None, None);
        Halt::Fatal
    }

    /// What the reader has to tell.
    pub fn notes(&mut self, v: &mut Vec<Note>) {
        for n in v.drain(..) {
            if n.error {
                self.error(n.text);
            } else {
                self.warn(n.keyword, n.text);
            }
        }
    }

    /// Reading the archive failed.
    pub fn broken(&mut self, f: Fail) -> Halt {
        if self.ctx.cancelled() {
            return Halt::Cancelled; // that is why
        }
        match f {
            Fail::Ends => self.fatal("Unexpected EOF in archive"),
            Fail::Large(t) => self.fatal(t),
            Fail::Read(e) => {
                let name = self.a.file.as_encoded_bytes();
                self.fatal_io(name, "Cannot read", &e)
            }
        }
    }

    /// A line of `-v`.
    pub fn print(&mut self, b: &[u8]) -> Result<(), Halt> {
        let out = if self.aside {
            self.io.err()
        } else {
            self.io.out()
        };
        if out.bytes(b) == Flow::Stop && !self.aside {
            return Err(Halt::Closed);
        }
        Ok(())
    }

    /// The line of `-v` for a member, if one is wanted.
    pub fn show(&mut self, s: &Shown<'_>) -> Result<(), Halt> {
        match self.a.verbose {
            0 => Ok(()),
            1 => {
                let mut l = shown(s.name);
                l.push(b'\n');
                self.print(&l)
            }
            _ => {
                let l = self.lines.line(s);
                self.print(&l)
            }
        }
    }

    pub fn alive(&self) -> Result<(), Halt> {
        if self.ctx.cancelled() {
            return Err(Halt::Cancelled);
        }
        Ok(())
    }

    /// The status of the whole run.
    pub fn status(&mut self, r: Result<(), Halt>) -> Status {
        match r {
            Ok(()) => {
                if self.code == 2 {
                    self.say(
                        "Exiting with failure status due to previous errors".into(),
                        None,
                        None,
                    );
                }
                Status::code(self.code)
            }
            Err(Halt::Fatal) => Status::code(2),
            Err(Halt::Closed) => Status::code(self.code),
            Err(Halt::Cancelled) => match self.ctx.stop_signal() {
                Some(s) => Status::code(128 + s as u8),
                None => Status::cancelled(),
            },
        }
    }

    /// The stage input as a source, for the first who wants it.
    pub fn stage_input(&mut self, who: &'static str) -> Result<Raw, Halt> {
        if let Some(other) = self.input_used.replace(who) {
            self.error(format!(
                "Options '{other}' and '{who}' both want standard input"
            ));
            return Err(self.hint());
        }
        let mut i = std::mem::replace(self.io.input(0), Input::empty());
        self.ctx.end_waiting_reads(&mut i);
        Ok(Raw::Stage(i))
    }

    /// Opens the archive for reading.
    pub fn open_archive(&mut self) -> Result<Raw, Halt> {
        if self.a.is_stdio() {
            return self.stage_input("-f -");
        }
        let name = self.a.file.as_encoded_bytes();
        let open = || {
            let f = self.ctx.fs().open_read(Path::new(&self.a.file))?;
            let m = f.metadata()?;
            let end = (m.kind == FileKind::File).then_some(m.size);
            Ok(Raw::File { f, end, at: 0 })
        };
        match open() {
            Ok(r) => Ok(r),
            Err(e) => Err(self.fatal_io(name, "Cannot open", &e)),
        }
    }

    /// Runs `f` on the archive, unpacked as its options or its first bytes say.
    pub fn with_archive<R>(
        &mut self,
        f: impl FnOnce(&mut Self, &mut Reader<'_>) -> Result<R, Halt>,
    ) -> Result<R, Halt> {
        let raw = self.open_archive()?;
        let mut raw = Peeked {
            raw,
            first: Vec::new(),
            at: 0,
        };
        let name = self.a.file.as_encoded_bytes();
        let method = match self.a.method {
            Some(m) => Some(m),
            None => match raw.peek() {
                Err(e) => return Err(self.fatal_io(name, "Cannot read", &e)),
                Ok(b) => match b {
                    // a tar header may start with the letters of another format
                    b if b.get(257..262) == Some(b"ustar") => None,
                    b => match Method::of_magic(b) {
                        Ok(m) => m,
                        Err(other) => {
                            return Err(self.fatal(format!(
                                "{}: packed by {other}, which is not supported by gvnix yet",
                                colon(name)
                            )));
                        }
                    },
                },
            },
        };
        let run = |me: &mut Self, src: &mut dyn Pull| {
            let mut r = Reader::new(src);
            r.ignore_zeros = me.a.ignore_zeros;
            let v = f(me, &mut r)?;
            if me.a.is_stdio() {
                let ctx = me.ctx;
                r.drain(&|| !ctx.cancelled());
            }
            Ok(v)
        };
        match method {
            None => run(self, &mut raw),
            Some(m) => match Unpacked::new(m, &mut raw) {
                Ok(mut u) => run(self, &mut u),
                Err(e) => Err(self.fatal_io(name, "Cannot unpack", &e)),
            },
        }
    }

    /// What GNU tar has read by then: whole records.
    pub fn records(&self, n: u64) -> u64 {
        n.next_multiple_of(self.a.blocking * BLOCK as u64)
    }

    /// `--totals`.
    pub fn totals(&mut self, verb: &str, bytes: u64, since: std::time::Instant) {
        if !self.a.totals {
            return;
        }
        let secs = since.elapsed().as_secs_f64();
        let rate = if secs > 0.0 {
            format!("{}/s", human(bytes as f64 / secs))
        } else {
            "?".into()
        };
        let t = format!(
            "Total bytes {verb}: {bytes} ({}, {rate})\n",
            human(bytes as f64)
        );
        let _ = self.io.out().flush();
        let _ = self.io.err().bytes(t.as_bytes());
    }
}

/// As gnulib's `human_readable` with its options here: rounded up below 10.
fn human(mut n: f64) -> String {
    if n < 1024.0 {
        return format!("{:.0}B", n.ceil());
    }
    let mut unit = 0;
    while n >= 1024.0 && unit < 6 {
        n /= 1024.0;
        unit += 1;
    }
    let u = ["", "K", "M", "G", "T", "P", "E"][unit];
    let tenths = (n * 10.0).round();
    if tenths < 100.0 && tenths % 10.0 != 0.0 {
        format!("{:.1}{u}iB", tenths / 10.0)
    } else {
        format!("{:.0}{u}iB", n.round())
    }
}

/// A source as it is stored.
pub(super) enum Raw {
    File {
        f: ReadHandle,
        /// Its size, if it is a file.
        end: Option<u64>,
        at: u64,
    },
    Stage(Input),
}

impl Read for Raw {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Raw::File { f, at, .. } => {
                let n = f.read(b)?;
                *at += n as u64;
                Ok(n)
            }
            Raw::Stage(i) => StageReader(i.chunks()).read(b),
        }
    }
}

impl Pull for Raw {
    fn pull(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.read(b)
    }

    fn skip(&mut self, n: u64) -> io::Result<u64> {
        let Raw::File {
            f,
            end: Some(end),
            at,
        } = self
        else {
            return Ok(0);
        };
        let n = n.min(end.saturating_sub(*at));
        if n > 0 {
            *at = f.seek(SeekFrom::Start(*at + n))?;
        }
        Ok(n)
    }
}

/// A source whose first bytes were looked at.
struct Peeked {
    raw: Raw,
    first: Vec<u8>,
    at: usize,
}

impl Peeked {
    fn peek(&mut self) -> io::Result<&[u8]> {
        let mut b = vec![0; CHUNK];
        let mut n = 0;
        while n < BLOCK {
            match self.raw.read(&mut b[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        b.truncate(n);
        self.first = b;
        Ok(&self.first)
    }
}

impl Pull for Peeked {
    fn pull(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.at == self.first.len() {
            return self.raw.pull(b);
        }
        let n = b.len().min(self.first.len() - self.at);
        b[..n].copy_from_slice(&self.first[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }

    fn skip(&mut self, n: u64) -> io::Result<u64> {
        let here = ((self.first.len() - self.at) as u64).min(n);
        self.at += here as usize;
        Ok(here + self.raw.skip(n - here)?)
    }
}

/// A list of names (`-T`).
struct List {
    src: io::BufReader<Raw>,
    name: OsString,
    line: u64,
    how: ListRule,
    rule: Rule,
}

/// The names and what stands between them, in order.
pub(super) enum Event {
    Name(Pattern),
    Chdir(OsString),
    Excludes(Vec<Pattern>),
}

pub(super) struct Names {
    items: VecDeque<Item>,
    list: Option<List>,
    /// What came after the last name.
    late: Vec<String>,
    /// More than one file, for the links that are remembered.
    pub many: bool,
}

impl Names {
    pub fn new(a: &TarArgs) -> Names {
        let mut items: VecDeque<Item> = a.items.iter().cloned().collect();
        let is_name = |i: &Item| matches!(i, Item::Name(_) | Item::List(..));
        let names = items.iter().filter(|i| is_name(i)).count();
        let many = names > 1 || items.iter().any(|i| matches!(i, Item::List(..)));
        let keep = items.iter().rposition(is_name).map_or(0, |i| i + 1);
        let late = items.iter().skip(keep).map(Item::no_effect).collect();
        if names > 0 && a.mode != super::Mode::List && a.mode != super::Mode::Extract {
            items.truncate(keep);
        }
        Names {
            items,
            list: None,
            late,
            many,
        }
    }

    /// Options after the last name are an error when an archive is written.
    pub fn report_late(&mut self, run: &mut Run<'_>) {
        if self.late.is_empty() {
            return;
        }
        run.error(
            "The following options were used after non-option arguments.  These options are \
             positional and affect only arguments that follow them.  Please, rearrange them \
             properly.",
        );
        for t in std::mem::take(&mut self.late) {
            run.error(t);
        }
    }

    pub fn next(&mut self, run: &mut Run<'_>) -> Result<Option<Event>, Halt> {
        loop {
            if let Some(mut l) = self.list.take() {
                if let Some(e) = l.next(run)? {
                    self.list = Some(l);
                    match e {
                        Item::Name(p) => return Ok(Some(Event::Name(p))),
                        Item::Chdir(d) => return Ok(Some(Event::Chdir(d))),
                        Item::Exclude(p) => return Ok(Some(Event::Excludes(vec![p]))),
                        _ => {}
                    }
                }
                continue;
            }
            let Some(i) = self.items.pop_front() else {
                return Ok(None);
            };
            let fixed = |l: &[&str], wildcards| {
                let rule = Rule {
                    wildcards,
                    anchored: false,
                    ignore_case: false,
                    match_slash: true,
                    below: !wildcards,
                };
                let all = l.iter().map(|n| Pattern {
                    text: n.as_bytes().to_vec(),
                    rule,
                });
                Ok(Some(Event::Excludes(all.collect())))
            };
            match i {
                Item::Name(p) => return Ok(Some(Event::Name(p))),
                Item::Chdir(d) => return Ok(Some(Event::Chdir(d))),
                Item::Exclude(p) => return Ok(Some(Event::Excludes(vec![p]))),
                Item::ExcludeFrom(f, rule) => {
                    return excludes(run, &f, rule).map(|v| Some(Event::Excludes(v)));
                }
                Item::Vcs => return fixed(&VCS, false),
                Item::Backups => return fixed(&BACKUPS, true),
                Item::List(name, how, rule) => {
                    let src = if name == "-" {
                        run.stage_input("-T -")?
                    } else {
                        open_list(run, &name, "Cannot stat: ")?
                    };
                    self.list = Some(List {
                        src: io::BufReader::new(src),
                        name,
                        line: 0,
                        how,
                        rule,
                    });
                }
                Item::Setting(_) => {}
            }
        }
    }
}

fn open_list(run: &mut Run<'_>, name: &OsStr, what: &str) -> Result<Raw, Halt> {
    match run.ctx.fs().open_read(Path::new(name)) {
        Ok(f) => Ok(Raw::File {
            f,
            end: None,
            at: 0,
        }),
        Err(e) => {
            let name = colon(name.as_encoded_bytes());
            Err(run.fatal(format!("{name}: {what}{}", error_text(&e))))
        }
    }
}

fn excludes(run: &mut Run<'_>, name: &OsStr, rule: Rule) -> Result<Vec<Pattern>, Halt> {
    let src = if name == "-" {
        run.stage_input("-X -")?
    } else {
        open_list(run, name, "")?
    };
    let mut r = io::BufReader::new(src);
    let mut v = Vec::new();
    while let Some((l, _)) = line(run, name, &mut r, false)? {
        let end = l
            .iter()
            .rposition(|b| !b.is_ascii_whitespace())
            .map_or(0, |i| i + 1);
        if end > 0 {
            v.push(Pattern {
                text: l[..end].to_vec(),
                rule,
            });
        }
    }
    Ok(v)
}

/// A line of a list, and whether it ended with a NUL.
fn line(
    run: &mut Run<'_>,
    name: &OsStr,
    r: &mut io::BufReader<Raw>,
    null: bool,
) -> Result<Option<(Vec<u8>, bool)>, Halt> {
    use io::BufRead as _;
    let name = name.as_encoded_bytes();
    let mut v = Vec::new();
    loop {
        run.alive()?;
        let b = match r.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(run.fatal_io(name, "Cannot read", &e)),
        };
        if b.is_empty() {
            return Ok((!v.is_empty()).then_some((v, null)));
        }
        let end = if null {
            memchr::memchr(0, b)
        } else {
            memchr::memchr2(0, b'\n', b)
        };
        let n = end.unwrap_or(b.len());
        v.extend_from_slice(&b[..n]);
        let zero = end.is_some_and(|i| b[i] == 0);
        r.consume(n + usize::from(end.is_some()));
        if v.len() as u64 > NAME_LIMIT {
            return Err(run.fatal(format!(
                "{}: a name of more than {NAME_LIMIT} bytes",
                colon(name)
            )));
        }
        if end.is_some() {
            return Ok(Some((v, zero)));
        }
    }
}

impl List {
    fn next(&mut self, run: &mut Run<'_>) -> Result<Option<Item>, Halt> {
        loop {
            let Some((l, zero)) = line(run, &self.name, &mut self.src, self.how.null)? else {
                return Ok(None);
            };
            self.line += 1;
            if zero && !self.how.null {
                let t = format!(
                    "{}: file name read contains nul character",
                    colon(self.name.as_encoded_bytes())
                );
                run.warn("filename-with-nuls", t);
                self.how.null = true;
            }
            if l.is_empty() {
                continue;
            }
            if !self.how.verbatim && l[0] == b'-' && l.len() > 1 {
                let words: Vec<&[u8]> = l
                    .split(u8::is_ascii_whitespace)
                    .filter(|w| !w.is_empty())
                    .collect();
                let Some(i) = list_line(&words, self.rule) else {
                    if !known_option(&words) {
                        run.error(format!(
                            "{}:{}: unrecognized option",
                            colon(self.name.as_encoded_bytes()),
                            self.line
                        ));
                        continue;
                    }
                    return Err(run.fatal(format!(
                        "{}:{}: only -C, --exclude and --add-file are supported by gvnix in a \
                         list of names; --verbatim-files-from takes the line as a name",
                        colon(self.name.as_encoded_bytes()),
                        self.line
                    )));
                };
                return Ok(Some(i));
            }
            return Ok(Some(Item::Name(Pattern {
                text: clean(&l, self.how.unquote && !self.how.verbatim),
                rule: self.rule,
            })));
        }
    }
}

/// A name that was asked for.
pub(super) struct Want {
    pattern: Pattern,
    /// Its folder in [`Wanted::dirs`].
    pub dir: usize,
    found: bool,
}

/// What is taken out of an archive.
pub(super) struct Wanted {
    names: Vec<Want>,
    excludes: Vec<Pattern>,
    /// The folders of `-C`; the first is where the work starts.
    pub dirs: Vec<PathBuf>,
}

impl Wanted {
    pub fn read(run: &mut Run<'_>) -> Result<Wanted, Halt> {
        let mut w = Wanted {
            names: Vec::new(),
            excludes: Vec::new(),
            dirs: vec![PathBuf::new()],
        };
        let mut names = Names::new(run.a);
        while let Some(e) = names.next(run)? {
            match e {
                Event::Name(pattern) => w.names.push(Want {
                    pattern,
                    dir: w.dirs.len() - 1,
                    found: false,
                }),
                Event::Excludes(v) => w.excludes.extend(v),
                Event::Chdir(d) => {
                    let next = w.dirs[w.dirs.len() - 1].join(d);
                    w.dirs.push(next);
                }
            }
        }
        Ok(w)
    }

    /// Whether there are names: without them all members are wanted.
    pub fn any(&self) -> bool {
        !self.names.is_empty()
    }

    pub fn takes(&mut self, name: &[u8]) -> Option<usize> {
        self.takes_of(name, self.dirs.len())
    }

    /// The folder a member goes to, one of `dirs`, if it is wanted.
    pub fn takes_of(&mut self, name: &[u8], dirs: usize) -> Option<usize> {
        let dir = if self.names.is_empty() {
            dirs - 1
        } else {
            let w = self.names.iter_mut().find(|w| w.pattern.matches(name))?;
            w.found = true;
            w.dir
        };
        (!self.excludes.iter().any(|p| p.matches(name))).then_some(dir)
    }

    pub fn report(&self, run: &mut Run<'_>) {
        for w in self.names.iter().filter(|w| !w.found) {
            if run.a.wild_hint && has_wildcards(&w.pattern.text) {
                run.warn("", "Pattern matching characters used in file names");
                run.warn(
                    "",
                    "Use --wildcards to enable pattern matching, or --no-wildcards to suppress \
                     this warning",
                );
            }
            run.error(format!("{}: Not found in archive", colon(&w.pattern.text)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::human;

    #[test]
    fn sizes() {
        assert_eq!(human(10240.0), "10KiB");
        assert_eq!(human(5.0), "5B");
        assert_eq!(human(1536.0), "1.5KiB");
        assert_eq!(human(110.0 * 1024.0 * 1024.0), "110MiB");
    }
}
