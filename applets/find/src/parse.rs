//! The command line: leading options, start points, then the expression (GNU `parser.c`
//! and `tree.c`), with GNU's messages. Pure: names, files and dates are resolved by
//! `run.rs` before the walk starts.

use crate::expr::*;
use crate::glob::Glob;
use crate::printf::{self, FormatError};
use gvnix_applet_api::prelude::*;

/// What `-print`-like output this expression writes to standard output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stdout {
    /// Nothing (only `-delete`, `-fprint FILE`, …).
    None,
    /// Only `-print` (`\n`) or only `-print0` (`\0`): one row per printed entry.
    Rows(u8),
    /// Anything else (`-printf`, `-ls`, `-exec`, both terminators): text.
    Text,
}

#[derive(Clone, Debug)]
pub struct FindArgs {
    pub follow: Follow,
    pub starts: Vec<OsString>,
    pub expr: Node,
    pub maxdepth: Option<u64>,
    pub mindepth: u64,
    pub depth: bool,
    pub xdev: bool,
    pub ignore_race: bool,
    pub execs: Vec<ExecSpec>,
    /// `-fprint` and friends: the files to create, in order of first use.
    pub files: Vec<OsString>,
    /// `-newer` references, by slot.
    pub newer: Vec<NewerRef>,
    /// `-samefile` references, by slot.
    pub samefiles: Vec<OsString>,
    /// Printed at the start of the run (`-printf` unknown directives).
    pub warnings: Vec<Vec<u8>>,
    pub stdout: Stdout,
    pub delete: bool,
    /// Whether any part of the expression does more than test and print (then a pushed
    /// `WHERE` may not skip evaluating it).
    pub side_effects: bool,
    pub utf8: bool,
    /// The run's zone: `TZ`, `TZDIR` and `/etc/localtime` as glibc reads them
    /// (`ParseCtx::tz`, api-0.92). The time tests, `-newermt` and the printed times use it.
    pub tz: Tz,
    /// `paths must precede expression: WORD`, reported by `run()`: GNU adds "possible
    /// unquoted pattern after predicate `-P'?" when WORD names an existing file, which
    /// takes a `stat` that `parse()` may not do. The predicate before WORD, if any.
    pub misplaced: Option<(OsString, Option<String>)>,
}

fn ufatal(msg: impl Into<String>) -> UsageError {
    UsageError::fatal(msg, 1)
}

/// A word where a predicate should be (reported by `run()`).
pub struct Misplaced(OsString, Option<String>);

/// What parsing the expression can end with.
pub enum PErr {
    Usage(UsageError),
    Misplaced(Misplaced),
}

impl From<UsageError> for PErr {
    fn from(u: UsageError) -> PErr {
        PErr::Usage(u)
    }
}

impl From<Misplaced> for PErr {
    fn from(m: Misplaced) -> PErr {
        PErr::Misplaced(m)
    }
}

fn fatal(msg: impl Into<String>) -> PErr {
    PErr::Usage(ufatal(msg))
}

fn b(s: &OsStr) -> &[u8] {
    s.as_encoded_bytes()
}

fn text(s: &OsStr) -> String {
    s.to_string_lossy().into_owned() // lint: allow(lossy) messages and numbers
}

/// GNU `looks_like_expression`: what ends the start points.
fn starts_expression(a: &[u8]) -> bool {
    (a.len() > 1 && a[0] == b'-') || a == b"(" || a == b"!"
}

fn is_binary(t: &[u8]) -> bool {
    matches!(t, b"-o" | b"-or" | b"-a" | b"-and" | b",")
}

struct P<'a> {
    t: &'a [OsString],
    i: usize,
    utf8: bool,
    daystart: bool,
    regextype: Dialect,
    /// The last predicate parsed (for GNU's "unquoted pattern" hint).
    last_pred: Option<String>,
    a: FindArgs,
    has_action: bool,
}

impl<'a> P<'a> {
    fn peek(&self) -> Option<&'a [u8]> {
        self.t.get(self.i).map(|s| b(s))
    }

    fn arg(&mut self, pred: &str) -> Result<&'a OsStr, PErr> {
        match self.t.get(self.i) {
            Some(s) => {
                self.i += 1;
                Ok(s.as_os_str())
            }
            None => Err(fatal(format!("missing argument to `{pred}'"))),
        }
    }

    fn comma(&mut self) -> Result<Node, PErr> {
        let mut left = self.or()?;
        while self.peek() == Some(b",") {
            self.i += 1;
            if self.peek().is_none() {
                return Err(fatal("invalid expression"));
            }
            let right = self.or()?;
            left = Node::Comma(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn or(&mut self) -> Result<Node, PErr> {
        let mut left = self.and()?;
        while matches!(self.peek(), Some(b"-o") | Some(b"-or")) {
            self.i += 1;
            if self.peek().is_none() {
                return Err(fatal("invalid expression"));
            }
            let right = self.and()?;
            left = Node::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Node, PErr> {
        let mut left = self.unary()?;
        loop {
            match self.peek() {
                Some(b"-a") | Some(b"-and") => {
                    self.i += 1;
                    if self.peek().is_none() {
                        return Err(fatal("invalid expression"));
                    }
                }
                Some(t) if !is_binary(t) && t != b")" => {}
                _ => break,
            }
            let right = self.unary()?;
            left = Node::and(left, right);
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Node, PErr> {
        let Some(t) = self.peek() else {
            return Err(fatal("invalid expression"));
        };
        match t {
            b"!" | b"-not" => {
                self.i += 1;
                if self.peek().is_none() {
                    return Err(if self.i == 1 {
                        fatal("expected an expression after '!'")
                    } else {
                        fatal("invalid expression")
                    });
                }
                if let Some(n) = self.peek()
                    && is_binary(n)
                {
                    return Err(fatal(format!(
                        "invalid expression; you have used a binary operator '{}' with nothing before it.",
                        String::from_utf8_lossy(n)
                    )));
                }
                Ok(Node::Not(Box::new(self.unary()?)))
            }
            b"(" => {
                self.i += 1;
                if self.peek() == Some(b")") {
                    return Err(fatal(
                        "invalid expression; empty parentheses are not allowed.",
                    ));
                }
                if self.peek().is_none() {
                    return Err(fatal(
                        "invalid expression; I was expecting to find a ')' somewhere but did not see one.",
                    ));
                }
                let e = self.comma()?;
                if self.peek() != Some(b")") {
                    return Err(fatal(
                        "invalid expression; I was expecting to find a ')' somewhere but did not see one.",
                    ));
                }
                self.i += 1;
                Ok(e)
            }
            b")" => Err(fatal("invalid expression")),
            t if is_binary(t) => Err(fatal(format!(
                "invalid expression; you have used a binary operator '{}' with nothing before it.",
                String::from_utf8_lossy(t)
            ))),
            _ => self.primary(),
        }
    }

    fn glob(&mut self, pred: &str, fold: bool) -> Result<Glob, PErr> {
        let s = self.arg(pred)?;
        Ok(Glob::new(b(s), fold, self.utf8))
    }

    fn uint(&mut self, pred: &str) -> Result<(Cmp, u64), PErr> {
        let s = self.arg(pred)?;
        let raw = b(s);
        let (cmp, rest) = sign(raw);
        if rest.is_empty() || !rest.iter().all(u8::is_ascii_digit) {
            return Err(fatal(format!("invalid argument `{}' to `{pred}'", text(s))));
        }
        let n = std::str::from_utf8(rest)
            .ok()
            .and_then(|r| r.parse::<u64>().ok())
            .ok_or_else(|| fatal(format!("invalid argument `{}' to `{pred}'", text(s))))?;
        Ok((cmp, n))
    }

    fn float(&mut self, pred: &str) -> Result<(Cmp, f64), PErr> {
        let s = self.arg(pred)?;
        let raw = b(s);
        let (cmp, rest) = sign(raw);
        let n = std::str::from_utf8(rest)
            .ok()
            .map(str::trim_start)
            .filter(|r| r.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '.' | '+' | '-')))
            .and_then(|r| r.parse::<f64>().ok())
            .filter(|n| n.is_finite())
            .ok_or_else(|| fatal(format!("invalid argument `{}' to `{pred}'", text(s))))?;
        Ok((cmp, n))
    }

    fn depth_arg(&mut self, pred: &str) -> Result<u64, PErr> {
        let s = self.arg(pred)?;
        let raw = b(s);
        if raw.is_empty() || !raw.iter().all(u8::is_ascii_digit) {
            return Err(fatal(format!(
                "Expected a positive decimal integer argument to {pred}, but got {}",
                quote_arg(&text(s))
            )));
        }
        text(s).parse::<u64>().map_err(|_| {
            fatal(format!(
                "Expected a positive decimal integer argument to {pred}, but got {}",
                quote_arg(&text(s))
            ))
        })
    }

    fn kinds(&mut self, pred: &str) -> Result<KindSet, PErr> {
        let s = self.arg(pred)?;
        let raw = b(s);
        if raw.is_empty() {
            return Err(fatal(format!(
                "Arguments to {pred} should contain at least one letter"
            )));
        }
        let mut set = [false; 8];
        let mut i = 0;
        while i < raw.len() {
            let c = raw[i];
            let k = match c {
                b'f' => Some(FileKind::File),
                b'd' => Some(FileKind::Dir),
                b'l' => Some(FileKind::Symlink),
                b'p' => Some(FileKind::Fifo),
                b's' => Some(FileKind::Socket),
                b'b' => Some(FileKind::Block),
                b'c' => Some(FileKind::Char),
                // a door (Solaris): never on this platform
                b'D' => None,
                _ => {
                    return Err(fatal(format!("Unknown argument to {pred}: {}", c as char)));
                }
            };
            if let Some(k) = k {
                let ix = kind_index(k);
                if set[ix] {
                    return Err(fatal(format!(
                        "Duplicate file type {} in the argument list to {pred}.",
                        quote_arg(&(c as char).to_string())
                    )));
                }
                set[ix] = true;
            }
            i += 1;
            if i < raw.len() {
                if raw[i] != b',' {
                    return Err(fatal(format!(
                        "Must separate multiple arguments to {pred} using: ','"
                    )));
                }
                i += 1;
                if i == raw.len() {
                    return Err(fatal(format!(
                        "Last file type in list argument to {pred} is missing, i.e., list is ending on: ','"
                    )));
                }
            }
        }
        Ok(set)
    }

    fn dest(&mut self, name: &OsStr) -> Dest {
        match b(name) {
            b"/dev/stdout" => Dest::Stdout,
            b"/dev/stderr" => Dest::Stderr,
            _ => {
                let ix = match self.a.files.iter().position(|f| f == name) {
                    Some(i) => i,
                    None => {
                        self.a.files.push(name.to_os_string());
                        self.a.files.len() - 1
                    }
                };
                Dest::File(ix)
            }
        }
    }

    fn format(&mut self, pred: &str) -> Result<Arc<printf::Format>, PErr> {
        let s = self.arg(pred)?;
        match printf::compile(b(s)) {
            Ok(c) => {
                for w in c.warnings {
                    self.a.warnings.push(w);
                }
                Ok(Arc::new(c.format))
            }
            Err(FormatError::Unsupported(f)) => Err(UsageError::unsupported(&f).into()),
            Err(FormatError::Fatal(m)) => Err(fatal(m)),
        }
    }

    fn exec(&mut self, pred: &str, dir: bool) -> Result<Node, PErr> {
        let start = self.i;
        let mut argv: Vec<OsString> = Vec::new();
        let mut batch = false;
        loop {
            let Some(t) = self.t.get(self.i) else {
                return Err(fatal(format!("missing argument to `{pred}'")));
            };
            self.i += 1;
            let tb = b(t);
            if tb == b";" {
                break;
            }
            if tb == b"+" && !argv.is_empty() {
                let last = b(argv.last().map(OsString::as_os_str).unwrap_or_default());
                if last == b"{}" {
                    batch = true;
                    break;
                }
                if last.windows(2).any(|w| w == b"{}") {
                    return Err(fatal(format!(
                        "In {} the {} must appear by itself, but you specified {}",
                        quote_arg(&format!("{pred} ... {{}} +")),
                        quote_arg("{}"),
                        quote_arg(&text(
                            argv.last().map(OsString::as_os_str).unwrap_or_default()
                        ))
                    )));
                }
            }
            argv.push(t.clone());
        }
        if argv.is_empty() || (self.i - start == 1) {
            return Err(fatal(format!("missing argument to `{pred}'")));
        }
        if batch {
            let n = argv
                .iter()
                .filter(|a| b(a).windows(2).any(|w| w == b"{}"))
                .count();
            if n > 1 {
                return Err(fatal(format!(
                    "Only one instance of {{}} is supported with {pred} ... +"
                )));
            }
        }
        self.a.execs.push(ExecSpec { argv, batch, dir });
        self.has_action = true;
        self.a.side_effects = true;
        Ok(Node::Act(Act::Exec(self.a.execs.len() - 1)))
    }

    fn primary(&mut self) -> Result<Node, PErr> {
        let tok = &self.t[self.i];
        let tb = b(tok);
        if tb.first() != Some(&b'-') {
            return Err(Misplaced(tok.clone(), self.last_pred.clone()).into());
        }
        let name = text(tok);
        self.i += 1;
        self.last_pred = Some(name.clone());
        let test = |t: Test| Ok(Node::Test(t));
        match name.as_str() {
            // ---- options (GNU inserts a true predicate for each) ----
            "-maxdepth" => {
                self.a.maxdepth = Some(self.depth_arg("-maxdepth")?);
                test(Test::True)
            }
            "-mindepth" => {
                self.a.mindepth = self.depth_arg("-mindepth")?;
                test(Test::True)
            }
            "-depth" | "-d" => {
                self.a.depth = true;
                test(Test::True)
            }
            "-xdev" | "-mount" => {
                self.a.xdev = true;
                test(Test::True)
            }
            "-noleaf" | "-warn" | "-nowarn" => test(Test::True),
            "-ignore_readdir_race" => {
                self.a.ignore_race = true;
                test(Test::True)
            }
            "-noignore_readdir_race" => {
                self.a.ignore_race = false;
                test(Test::True)
            }
            "-daystart" => {
                self.daystart = true;
                test(Test::True)
            }
            "-follow" => {
                self.a.follow = Follow::Always;
                test(Test::True)
            }
            "-regextype" => {
                let s = self.arg("-regextype")?;
                let t = text(s);
                match crate::re::TYPES.iter().find(|(n, _)| *n == t) {
                    Some((_, d)) => self.regextype = *d,
                    None => {
                        let names: Vec<String> =
                            crate::re::TYPES.iter().map(|(n, _)| quote_arg(n)).collect();
                        return Err(fatal(format!(
                            "Unknown regular expression type {}; valid types are {}.",
                            quote_arg(&t),
                            names.join(", ")
                        )));
                    }
                }
                test(Test::True)
            }
            // ---- tests ----
            "-true" => test(Test::True),
            "-false" => test(Test::False),
            "-name" => test(Test::Name(self.glob("-name", false)?)),
            "-iname" => test(Test::Name(self.glob("-iname", true)?)),
            "-path" | "-wholename" => {
                let g = self.glob(&name, false)?;
                test(Test::Path(g))
            }
            "-ipath" | "-iwholename" => {
                let g = self.glob(&name, true)?;
                test(Test::Path(g))
            }
            "-lname" => test(Test::LName(self.glob("-lname", false)?)),
            "-ilname" => test(Test::LName(self.glob("-ilname", true)?)),
            "-regex" | "-iregex" => {
                let s = self.arg(&name)?;
                let fold = name == "-iregex";
                match crate::re::compile(b(s), self.regextype, fold, self.utf8) {
                    Ok(r) => test(Test::Regex(Arc::new(r))),
                    Err(e) => Err(fatal(format!(
                        "failed to compile regular expression '{}': {e}",
                        text(s)
                    ))),
                }
            }
            "-type" => test(Test::Type(self.kinds("-type")?)),
            "-xtype" => test(Test::XType(self.kinds("-xtype")?)),
            "-size" => {
                let s = self.arg("-size")?;
                let raw = b(s);
                let Some(&last) = raw.last() else {
                    return Err(fatal("invalid null argument to -size"));
                };
                let (unit, body) = match last {
                    b'b' => (512, &raw[..raw.len() - 1]),
                    b'c' => (1, &raw[..raw.len() - 1]),
                    b'w' => (2, &raw[..raw.len() - 1]),
                    b'k' => (1024, &raw[..raw.len() - 1]),
                    b'M' => (1024 * 1024, &raw[..raw.len() - 1]),
                    b'G' => (1024 * 1024 * 1024, &raw[..raw.len() - 1]),
                    d if d.is_ascii_digit() => (512, raw),
                    other => {
                        return Err(fatal(format!("invalid -size type `{}'", other as char)));
                    }
                };
                let (cmp, digits) = sign(body);
                // GNU's number parser takes one more `+` (`-size ++5c`, `-+5c`)
                let digits = digits.strip_prefix(b"+").unwrap_or(digits);
                let n = std::str::from_utf8(digits)
                    .ok()
                    .filter(|d| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()))
                    .and_then(|d| d.parse::<u64>().ok())
                    .ok_or_else(|| fatal(format!("Invalid argument `{}' to -size", text(s))))?;
                test(Test::Size { cmp, n, unit })
            }
            "-empty" => test(Test::Empty),
            "-mtime" | "-atime" | "-ctime" | "-mmin" | "-amin" | "-cmin" => {
                let (cmp, n) = self.float(&name)?;
                let of = match name.as_bytes()[1] {
                    b'a' => TimeOf::A,
                    b'c' => TimeOf::C,
                    _ => TimeOf::M,
                };
                test(Test::Age {
                    of,
                    cmp,
                    n,
                    minutes: name.ends_with("min"),
                    daystart: self.daystart,
                })
            }
            "-used" => {
                let (cmp, n) = self.float("-used")?;
                test(Test::Used(cmp, n))
            }
            "-newer" | "-anewer" | "-cnewer" => {
                let s = self.arg(&name)?;
                let of = match name.as_str() {
                    "-anewer" => TimeOf::A,
                    "-cnewer" => TimeOf::C,
                    _ => TimeOf::M,
                };
                self.a
                    .newer
                    .push(NewerRef::File(s.to_os_string(), TimeOf::M));
                test(Test::Newer {
                    of,
                    reference: NewerRef::File(s.to_os_string(), TimeOf::M),
                    slot: self.a.newer.len() - 1,
                })
            }
            n if n.starts_with("-newer") && n.len() == 8 => {
                let xy = &n.as_bytes()[6..];
                let letter = |c: u8| match c {
                    b'a' => Some(TimeOf::A),
                    b'B' => Some(TimeOf::B),
                    b'c' => Some(TimeOf::C),
                    b'm' => Some(TimeOf::M),
                    _ => None,
                };
                let (Some(of), true) = (xy.first().and_then(|&c| letter(c)), xy.len() == 2) else {
                    return Err(fatal(format!("invalid predicate `{n}'")));
                };
                if xy.contains(&b'B') {
                    // GNU 4.9 on Linux (built without birth times) refuses every B form
                    return Err(fatal(format!(
                        "This system does not provide a way to find the birth time of a file.\nfind: invalid predicate `{n}'"
                    )));
                }
                let s = self.arg(n)?;
                let reference = if xy[1] == b't' {
                    let d = text(s);
                    // a form this build cannot parse yet is reported by run(). Checked the
                    // way run() reads it: in the run's zone, with a TZ prefix allowed.
                    if let Err(e) = gvnix_applet_api::gnu::parse_gnu_date_zoned(
                        &d,
                        gvnix_applet_api::gnu::Timestamp::from_nanos(0),
                        self.a.tz,
                    ) && e != gvnix_applet_api::gnu::GnuParseError::Unsupported
                    {
                        return Err(fatal(format!(
                            "I cannot figure out how to interpret {} as a date or time",
                            quote_arg(&d)
                        )));
                    }
                    NewerRef::Date(d)
                } else {
                    let Some(y) = letter(xy[1]) else {
                        return Err(fatal(format!("invalid predicate `{n}'")));
                    };
                    NewerRef::File(s.to_os_string(), y)
                };
                self.a.newer.push(reference.clone());
                test(Test::Newer {
                    of,
                    reference,
                    slot: self.a.newer.len() - 1,
                })
            }
            "-user" | "-group" => {
                let s = self.arg(&name)?;
                let t = text(s);
                if t.is_empty() {
                    return Err(fatal(format!("The argument to {name} should not be empty")));
                }
                let who = Who::Name(t);
                test(if name == "-user" {
                    Test::User(who)
                } else {
                    Test::Group(who)
                })
            }
            "-uid" => {
                let (c, n) = self.uint("-uid")?;
                test(Test::Uid(c, n))
            }
            "-gid" => {
                let (c, n) = self.uint("-gid")?;
                test(Test::Gid(c, n))
            }
            "-nouser" => test(Test::NoUser),
            "-nogroup" => test(Test::NoGroup),
            "-perm" => {
                let s = self.arg("-perm")?;
                let t = text(s);
                let (kind, spec) = match t.as_bytes().first() {
                    Some(b'-') => (PermKind::All, &t[1..]),
                    Some(b'/') => (PermKind::Any, &t[1..]),
                    _ => (PermKind::Exact, t.as_str()),
                };
                let bad = || fatal(format!("invalid mode {}", quote_arg(&t)));
                if spec.is_empty()
                    || spec.starts_with('+') && spec[1..].starts_with(|c: char| c.is_ascii_digit())
                {
                    return Err(bad());
                }
                // two values, as GNU's parse_perm: `X` gives x for directories only
                let mode = gvnix_applet_api::gnu::parse_gnu_mode(spec, 0, 0).map_err(|_| bad())?;
                let dir_mode =
                    gvnix_applet_api::gnu::parse_gnu_mode(spec, 0o040000, 0).map_err(|_| bad())?;
                if kind == PermKind::Any && mode == 0 && dir_mode == 0 {
                    self.a.warnings.push(
                        format!(
                        "warning: you have specified a mode pattern {t} (which is equivalent to /000). The meaning of -perm /000 has now been changed to be consistent with -perm -000; that is, while it used to match no files, it now matches all files."
                    )
                    .into_bytes(),
                );
                }
                test(Test::Perm(kind, mode, dir_mode))
            }
            "-links" => {
                let (c, n) = self.uint("-links")?;
                test(Test::Links(c, n))
            }
            "-inum" => {
                let (c, n) = self.uint("-inum")?;
                test(Test::Inum(c, n))
            }
            "-samefile" => {
                let s = self.arg("-samefile")?;
                self.a.samefiles.push(s.to_os_string());
                test(Test::SameFile(s.to_os_string(), self.a.samefiles.len() - 1))
            }
            "-readable" => test(Test::Readable),
            "-writable" => test(Test::Writable),
            "-executable" => test(Test::Executable),
            // ---- actions ----
            "-prune" => {
                self.a.side_effects = true;
                Ok(Node::Act(Act::Prune))
            }
            "-quit" => {
                self.a.side_effects = true;
                Ok(Node::Act(Act::Quit))
            }
            "-print" | "-print0" => {
                self.has_action = true;
                let t = if name == "-print" { b'\n' } else { 0 };
                Ok(Node::Act(Act::Print(Dest::Stdout, t)))
            }
            "-fprint" | "-fprint0" => {
                let f = self.arg(&name)?;
                self.has_action = true;
                self.a.side_effects = true;
                let t = if name == "-fprint" { b'\n' } else { 0 };
                let d = self.dest(f);
                Ok(Node::Act(Act::Print(d, t)))
            }
            "-printf" => {
                let f = self.format("-printf")?;
                self.has_action = true;
                Ok(Node::Act(Act::Printf(Dest::Stdout, f)))
            }
            "-fprintf" => {
                let file = self.arg("-fprintf")?;
                if self.peek().is_none() {
                    return Err(fatal(format!(
                        "invalid argument `{}' to `-fprintf'",
                        text(file)
                    )));
                }
                let f = self.format("-fprintf")?;
                self.has_action = true;
                self.a.side_effects = true;
                let d = self.dest(file);
                Ok(Node::Act(Act::Printf(d, f)))
            }
            "-ls" => {
                self.has_action = true;
                Ok(Node::Act(Act::Ls(Dest::Stdout)))
            }
            "-fls" => {
                let f = self.arg("-fls")?;
                self.has_action = true;
                self.a.side_effects = true;
                let d = self.dest(f);
                Ok(Node::Act(Act::Ls(d)))
            }
            "-delete" => {
                self.has_action = true;
                self.a.side_effects = true;
                self.a.delete = true;
                Ok(Node::Act(Act::Delete))
            }
            "-exec" => self.exec("-exec", false),
            "-execdir" => self.exec("-execdir", true),
            // ---- out of scope (spec card §3) ----
            "-ok" | "-okdir" | "-fstype" | "-context" | "-help" | "--help" | "-version"
            | "--version" => Err(UsageError::unsupported(&name).into()),
            _ => Err(fatal(format!("unknown predicate `{name}'"))),
        }
    }
}

/// A leading `+` (more than) or `-` (less than).
fn sign(raw: &[u8]) -> (Cmp, &[u8]) {
    match raw.first() {
        Some(b'+') => (Cmp::Gt, &raw[1..]),
        Some(b'-') => (Cmp::Lt, &raw[1..]),
        _ => (Cmp::Eq, raw),
    }
}

fn utf8_locale(env: &std::collections::BTreeMap<OsString, OsString>) -> bool {
    for k in ["LC_ALL", "LC_CTYPE", "LANG"] {
        if let Some(v) = env.get(OsStr::new(k))
            && !v.is_empty()
        {
            let v = v.to_string_lossy().to_ascii_lowercase(); // lint: allow(lossy) locale names
            return v.contains("utf-8") || v.contains("utf8");
        }
    }
    false
}

/// GNU's whole command line (without `argv[0]`).
pub fn parse(args: &[OsString], c: &ParseCtx) -> Result<FindArgs, UsageError> {
    let mut i = 0;
    let mut follow = Follow::Never;
    while let Some(a) = args.get(i) {
        match b(a) {
            b"-H" => follow = Follow::CommandLine,
            b"-L" => follow = Follow::Always,
            b"-P" => follow = Follow::Never,
            b"--" => {
                i += 1;
                break;
            }
            b"-D" => return Err(UsageError::unsupported("-D")),
            x if x.starts_with(b"-O") && x[2..].iter().all(u8::is_ascii_digit) => {}
            _ => break,
        }
        i += 1;
    }
    let mut starts = Vec::new();
    while let Some(a) = args.get(i) {
        if starts_expression(b(a)) {
            break;
        }
        starts.push(a.clone());
        i += 1;
    }
    if starts.is_empty() {
        starts.push(OsString::from("."));
    }
    let utf8 = utf8_locale(&c.env);
    let tokens = &args[i..];
    let mut p = P {
        t: tokens,
        i: 0,
        utf8,
        daystart: false,
        regextype: Dialect::Emacs,
        last_pred: None,
        a: FindArgs {
            follow,
            starts,
            expr: Node::Test(Test::True),
            maxdepth: None,
            mindepth: 0,
            depth: false,
            xdev: false,
            ignore_race: false,
            execs: Vec::new(),
            files: Vec::new(),
            newer: Vec::new(),
            samefiles: Vec::new(),
            warnings: Vec::new(),
            stdout: Stdout::None,
            delete: false,
            side_effects: false,
            utf8,
            tz: c.tz(),
            misplaced: None,
        },
        has_action: false,
    };
    let expr = if tokens.is_empty() {
        None
    } else {
        let e = match p.comma() {
            Ok(e) => e,
            Err(PErr::Misplaced(m)) => {
                p.a.misplaced = Some((m.0, m.1));
                p.a.expr = Node::Test(Test::False);
                return Ok(p.a);
            }
            Err(PErr::Usage(u)) => return Err(u),
        };
        if p.i < tokens.len() {
            // the only token `comma()` stops at without an error
            return Err(ufatal("you have too many ')'"));
        }
        Some(e)
    };
    let explicit_depth = p.a.depth;
    let has_prune = expr
        .as_ref()
        .is_some_and(|e| e.any(&|n| matches!(n, Node::Act(Act::Prune))));
    if p.a.delete {
        if has_prune && !explicit_depth {
            return Err(ufatal(
                "The -delete action automatically turns on -depth, but -prune does nothing when -depth is in effect.  If you want to carry on anyway, just explicitly use the -depth option.",
            ));
        }
        p.a.depth = true;
    }
    let print = Node::Act(Act::Print(Dest::Stdout, b'\n'));
    p.a.expr = match expr {
        None => print,
        Some(e) if !p.has_action => Node::and(e, print),
        Some(e) => e,
    };
    p.a.stdout = stdout_use(&p.a.expr, &p.a.execs);
    Ok(p.a)
}

fn stdout_use(e: &Node, execs: &[ExecSpec]) -> Stdout {
    let mut terms = Vec::new();
    let mut text = !execs.is_empty();
    e.each(&mut |n| match n {
        Node::Act(Act::Print(Dest::Stdout, t)) => terms.push(*t),
        Node::Act(Act::Printf(Dest::Stdout, _)) | Node::Act(Act::Ls(Dest::Stdout)) => text = true,
        _ => {}
    });
    terms.dedup();
    let same = terms.windows(2).all(|w| w[0] == w[1]);
    if text || !same {
        Stdout::Text
    } else if let Some(&t) = terms.first() {
        Stdout::Rows(t)
    } else {
        Stdout::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pa(v: &[&str]) -> Result<FindArgs, String> {
        let args: Vec<OsString> = v.iter().map(OsString::from).collect();
        parse(&args, &ParseCtx::default()).map_err(|e| e.message)
    }

    #[test]
    fn starts_and_default_print() {
        let a = pa(&[]).unwrap();
        assert_eq!(a.starts, ["."]);
        assert_eq!(a.stdout, Stdout::Rows(b'\n'));
        let a = pa(&["-L", "a", "b", ")", "-name", "x"]).unwrap();
        assert_eq!(a.follow, Follow::Always);
        assert_eq!(a.starts, ["a", "b", ")"]);
        assert!(matches!(a.expr, Node::And(..)));
        let a = pa(&["a", "-print0"]).unwrap();
        assert_eq!(a.stdout, Stdout::Rows(0));
        let a = pa(&["a", "-print0", "-print"]).unwrap();
        assert_eq!(a.stdout, Stdout::Text);
        let a = pa(&["a", "-delete"]).unwrap();
        assert!(a.depth && a.stdout == Stdout::None && a.side_effects);
    }

    #[test]
    fn gnu_messages() {
        let e = |v: &[&str]| pa(v).unwrap_err();
        assert_eq!(e(&["d", "-foo"]), "unknown predicate `-foo'");
        assert_eq!(e(&["d", "-name"]), "missing argument to `-name'");
        let m = pa(&["d", "-name", "y", "z"]).unwrap().misplaced.unwrap();
        assert_eq!((m.0, m.1), ("z".into(), Some("-name".into())));
        let m = pa(&["d", "(", "z"]).unwrap().misplaced.unwrap();
        assert_eq!(m.1, None);
        assert_eq!(e(&["d", "-type", "q"]), "Unknown argument to -type: q");
        assert_eq!(
            e(&["d", "-o", "-print"]),
            "invalid expression; you have used a binary operator '-o' with nothing before it."
        );
        assert_eq!(e(&["d", "-print", "-o"]), "invalid expression");
        assert_eq!(
            e(&["d", "(", ")"]),
            "invalid expression; empty parentheses are not allowed."
        );
        assert_eq!(e(&["d", "!"]), "expected an expression after '!'");
        assert_eq!(e(&["d", "-print", ")"]), "you have too many ')'");
        assert_eq!(
            e(&["d", "(", "-print"]),
            "invalid expression; I was expecting to find a ')' somewhere but did not see one."
        );
        assert_eq!(e(&["d", "-size", "1q"]), "invalid -size type `q'");
        assert_eq!(e(&["d", "-size", "+"]), "invalid -size type `+'");
        assert_eq!(
            e(&["d", "-type", "f,"]),
            "Last file type in list argument to -type is missing, i.e., list is ending on: ','"
        );
        assert_eq!(
            e(&["d", "-type", "ff"]),
            "Must separate multiple arguments to -type using: ','"
        );
        assert_eq!(e(&["d", "-perm", "999"]), "invalid mode ‘999’");
        assert_eq!(e(&["d", "-perm", "+444"]), "invalid mode ‘+444’");
        assert_eq!(e(&["d", "-uid", "x"]), "invalid argument `x' to `-uid'");
        assert_eq!(e(&["d", "-newerqt", "x"]), "invalid predicate `-newerqt'");
        assert_eq!(
            e(&["d", "-maxdepth", "-1"]),
            "Expected a positive decimal integer argument to -maxdepth, but got ‘-1’"
        );
        assert_eq!(
            e(&["d", "-exec", "echo", "{}", "{}", "+"]),
            "Only one instance of {} is supported with -exec ... +"
        );
        assert_eq!(
            e(&["d", "-exec", "echo", "x{}", "+"]),
            "In ‘-exec ... {} +’ the ‘{}’ must appear by itself, but you specified ‘x{}’"
        );
        assert_eq!(e(&["d", "-exec", "echo"]), "missing argument to `-exec'");
        assert!(e(&["d", "-delete", "-prune"]).starts_with("The -delete action"));
        assert!(e(&["d", "-ok", "x", ";"]).contains("not supported"));
    }

    #[test]
    fn exec_forms() {
        let a = pa(&["d", "-exec", "echo", "{}", "+", "-execdir", "ls", "{}", ";"]).unwrap();
        assert!(a.execs[0].batch && !a.execs[0].dir);
        assert!(!a.execs[1].batch && a.execs[1].dir);
        assert_eq!(a.stdout, Stdout::Text);
        // `+` after a word without `{}` is an ordinary argument
        let a = pa(&["d", "-exec", "echo", "+", ";"]).unwrap();
        assert_eq!(a.execs[0].argv, ["echo", "+"]);
    }

    #[test]
    fn numbers() {
        let a = pa(&["d", "-size", "-2k", "-mtime", "+1.5", "-links", "3"]).unwrap();
        let mut seen = Vec::new();
        a.expr.each(&mut |n| {
            if let Node::Test(t) = n {
                seen.push(format!("{t:?}"));
            }
        });
        assert!(
            seen.iter()
                .any(|s| s.contains("Size { cmp: Lt, n: 2, unit: 1024 }"))
        );
        assert!(
            seen.iter()
                .any(|s| s.contains("Age") && s.contains("Gt") && s.contains("1.5"))
        );
        assert!(seen.iter().any(|s| s.contains("Links(Eq, 3)")));
    }
}
