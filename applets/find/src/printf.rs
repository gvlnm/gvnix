//! `-printf`/`-fprintf` formats and the `-ls`/`-fls` line (GNU `print.c`, `listfile.c`).
//!
//! Every directive is rendered as text first and then padded or cut as `%<flags><w>.<p>s`
//! would (GNU builds such a format: `%05s` pads with spaces, `%.2p` keeps two bytes); `#`
//! only matters for `%m` (a leading `0`).

use gvnix_applet_api::gnu::Tz;
use gvnix_applet_api::prelude::*;

/// What a directive needs from the entry (filled by `run.rs`, lazily).
pub trait Info {
    fn path(&self) -> &[u8];
    fn name(&self) -> &[u8];
    fn start(&self) -> &[u8];
    fn depth(&self) -> u64;
    /// The metadata the tests use (`None` when it cannot be had; the error is reported
    /// by the caller).
    fn meta(&mut self) -> Option<FileMeta>;
    /// `%Y`: the kind after following a symbolic link: `None` for a dangling link (`N`),
    /// `Some(Err)` for a loop (`L`) or another error (`?`).
    fn followed_kind(&mut self) -> Option<Result<FileKind, bool>>;
    fn link_target(&mut self) -> Option<Vec<u8>>;
    fn user(&self, uid: u32) -> Option<String>;
    fn group(&self, gid: u32) -> Option<String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeKind {
    A,
    C,
    T,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Dir {
    Lit(Vec<u8>),
    /// `\c`: stop this format here.
    Stop,
    Field {
        left: bool,
        alt: bool,
        /// `0`, `+`, ` `: only the numeric directives (`%d`, `%m`, `%S`) use them.
        zero: bool,
        plus: bool,
        space: bool,
        width: usize,
        prec: Option<usize>,
        conv: Conv,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Conv {
    /// `%a`, `%c`, `%t`: ctime-like with nanoseconds.
    CTime(TimeKind),
    /// `%Ak`, `%Ck`, `%Tk`.
    Time(TimeKind, char),
    Blocks512,
    Blocks1k,
    Depth,
    Dev,
    Base,
    GroupName,
    Gid,
    Dirname,
    Start,
    Inode,
    Target,
    ModeOctal,
    ModeText,
    Nlink,
    Path,
    PathRel,
    Size,
    Sparse,
    UserName,
    Uid,
    Kind,
    KindFollowed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Format {
    pub dirs: Vec<Dir>,
    /// Whether the format needs `stat` (anything but names, paths and the depth).
    pub needs_stat: bool,
}

/// What compiling a format reports besides the format: GNU's warnings (printed at the
/// start of the run) or a hard error.
pub struct Compiled {
    pub format: Format,
    /// Raw bytes: GNU prints the offending byte as it is.
    pub warnings: Vec<Vec<u8>>,
}

pub enum FormatError {
    Unsupported(String),
    Fatal(String),
}

fn octal_escape(b: &[u8], i: &mut usize) -> u8 {
    let mut v: u32 = 0;
    let mut n = 0;
    while n < 3 && *i < b.len() && (b'0'..=b'7').contains(&b[*i]) {
        v = v * 8 + u32::from(b[*i] - b'0');
        *i += 1;
        n += 1;
    }
    (v & 0xff) as u8
}

/// Compiles a `-printf` format (escapes are decoded here, as GNU does while parsing).
pub fn compile(fmt: &[u8]) -> Result<Compiled, FormatError> {
    let mut dirs = Vec::new();
    let mut lit = Vec::new();
    let mut warnings = Vec::new();
    let mut needs_stat = false;
    let mut i = 0;
    let flush = |lit: &mut Vec<u8>, dirs: &mut Vec<Dir>| {
        if !lit.is_empty() {
            dirs.push(Dir::Lit(std::mem::take(lit)));
        }
    };
    while i < fmt.len() {
        let c = fmt[i];
        if c == b'\\' {
            i += 1;
            let Some(&e) = fmt.get(i) else {
                warnings.push(b"warning: escape `\\' followed by nothing at all".to_vec());
                lit.push(b'\\');
                break;
            };
            match e {
                b'a' => lit.push(7),
                b'b' => lit.push(8),
                b'f' => lit.push(12),
                b'n' => lit.push(b'\n'),
                b'r' => lit.push(b'\r'),
                b't' => lit.push(b'\t'),
                b'v' => lit.push(11),
                b'\\' => lit.push(b'\\'),
                b'c' => {
                    flush(&mut lit, &mut dirs);
                    dirs.push(Dir::Stop);
                    i += 1;
                    continue;
                }
                b'0'..=b'7' => {
                    let v = octal_escape(fmt, &mut i);
                    lit.push(v);
                    continue;
                }
                other => {
                    warnings
                        .push([&b"warning: unrecognized escape `\\"[..], &[other], b"'"].concat());
                    lit.push(b'\\');
                    lit.push(other);
                }
            }
            i += 1;
            continue;
        }
        if c != b'%' {
            lit.push(c);
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        let (mut left, mut alt, mut zero, mut plus, mut space) =
            (false, false, false, false, false);
        while let Some(&f) = fmt.get(i) {
            match f {
                b'-' => left = true,
                b'#' => alt = true,
                b'0' => zero = true,
                b'+' => plus = true,
                b' ' => space = true,
                _ => break,
            }
            i += 1;
        }
        let mut width = 0usize;
        while let Some(&d) = fmt.get(i).filter(|d| d.is_ascii_digit()) {
            width = width
                .saturating_mul(10)
                .saturating_add(usize::from(d - b'0'));
            i += 1;
        }
        let mut prec = None;
        if fmt.get(i) == Some(&b'.') {
            i += 1;
            let mut p = 0usize;
            while let Some(&d) = fmt.get(i).filter(|d| d.is_ascii_digit()) {
                p = p.saturating_mul(10).saturating_add(usize::from(d - b'0'));
                i += 1;
            }
            prec = Some(p);
        }
        let Some(&k) = fmt.get(i) else {
            return Err(FormatError::Fatal(
                "error: % at end of format string".into(),
            ));
        };
        i += 1;
        let conv = match k {
            b'%' => {
                lit.push(b'%');
                continue;
            }
            b'a' => Conv::CTime(TimeKind::A),
            b'c' => Conv::CTime(TimeKind::C),
            b't' => Conv::CTime(TimeKind::T),
            b'A' | b'C' | b'T' => {
                let kind = match k {
                    b'A' => TimeKind::A,
                    b'C' => TimeKind::C,
                    _ => TimeKind::T,
                };
                let Some(&tc) = fmt.get(i) else {
                    warnings.push(
                        format!(
                            "warning: format directive `%{}' should be followed by another character",
                            k as char
                        )
                        .into_bytes(),
                    );
                    lit.extend_from_slice(&fmt[start..]);
                    break;
                };
                i += 1;
                // GNU's time fields; with another byte it prints `%` and that byte
                if !b"@aAbBcCdDeFgGhHIjklmMnprRsStTuUVwWxXyYzZ+".contains(&tc) {
                    lit.push(b'%');
                    lit.push(tc);
                    continue;
                }
                Conv::Time(kind, tc as char)
            }
            b'b' => Conv::Blocks512,
            b'k' => Conv::Blocks1k,
            b'd' => Conv::Depth,
            b'D' => Conv::Dev,
            b'f' => Conv::Base,
            b'g' => Conv::GroupName,
            b'G' => Conv::Gid,
            b'h' => Conv::Dirname,
            b'H' => Conv::Start,
            b'i' => Conv::Inode,
            b'l' => Conv::Target,
            b'm' => Conv::ModeOctal,
            b'M' => Conv::ModeText,
            b'n' => Conv::Nlink,
            b'p' => Conv::Path,
            b'P' => Conv::PathRel,
            b's' => Conv::Size,
            b'S' => Conv::Sparse,
            b'u' => Conv::UserName,
            b'U' => Conv::Uid,
            b'y' => Conv::Kind,
            b'Y' => Conv::KindFollowed,
            b'F' => return Err(FormatError::Unsupported("-printf %F".into())),
            b'Z' => return Err(FormatError::Unsupported("-printf %Z".into())),
            other => {
                warnings.push(
                    [
                        &b"warning: unrecognized format directive `%"[..],
                        &[other],
                        b"'",
                    ]
                    .concat(),
                );
                lit.extend_from_slice(&fmt[start..i]);
                continue;
            }
        };
        if !matches!(
            conv,
            Conv::Depth | Conv::Base | Conv::Dirname | Conv::Start | Conv::Path | Conv::PathRel
        ) {
            needs_stat = true;
        }
        flush(&mut lit, &mut dirs);
        dirs.push(Dir::Field {
            left,
            alt,
            zero,
            plus,
            space,
            width,
            prec,
            conv,
        });
    }
    flush(&mut lit, &mut dirs);
    Ok(Compiled {
        format: Format { dirs, needs_stat },
        warnings,
    })
}

/// `-rw-r--r--` (GNU `strmode`, as `ls -l` without the ACL marker).
pub fn mode_text(kind: FileKind, mode: u32) -> [u8; 10] {
    let t = match kind {
        FileKind::Dir => b'd',
        FileKind::Symlink => b'l',
        FileKind::Fifo => b'p',
        FileKind::Socket => b's',
        FileKind::Block => b'b',
        FileKind::Char => b'c',
        FileKind::File => b'-',
        FileKind::Other => b'?',
    };
    let bit = |m: u32, c: u8| if mode & m != 0 { c } else { b'-' };
    let special = |x: u32, s: u32, lower: u8, upper: u8| match (mode & x != 0, mode & s != 0) {
        (true, true) => lower,
        (false, true) => upper,
        (true, false) => b'x',
        (false, false) => b'-',
    };
    [
        t,
        bit(0o400, b'r'),
        bit(0o200, b'w'),
        special(0o100, 0o4000, b's', b'S'),
        bit(0o040, b'r'),
        bit(0o020, b'w'),
        special(0o010, 0o2000, b's', b'S'),
        bit(0o004, b'r'),
        bit(0o002, b'w'),
        special(0o001, 0o1000, b't', b'T'),
    ]
}

pub fn kind_char(k: FileKind) -> u8 {
    match k {
        FileKind::File => b'f',
        FileKind::Dir => b'd',
        FileKind::Symlink => b'l',
        FileKind::Fifo => b'p',
        FileKind::Socket => b's',
        FileKind::Block => b'b',
        FileKind::Char => b'c',
        FileKind::Other => b'U',
    }
}

/// `secs.nnnnnnnnn0`: GNU prints ten fraction digits (nanoseconds and a 0).
fn frac(ns: i64) -> String {
    format!("{:09}0", ns.rem_euclid(1_000_000_000))
}

fn time_text(kind_conv: Conv, t: i64, tz: &Tz) -> Vec<u8> {
    let secs = t.div_euclid(1_000_000_000);
    let fmt = |f: &str| gvnix_applet_api::gnu::format_gnu_time(f, t, *tz);
    let s = match kind_conv {
        Conv::CTime(_) => format!("{}.{} {}", fmt("%a %b %e %H:%M:%S"), frac(t), fmt("%Y")),
        Conv::Time(_, '@') => format!("{secs}.{}", frac(t)),
        Conv::Time(_, '+') => format!("{}.{}", fmt("%Y-%m-%d+%H:%M:%S"), frac(t)),
        // `format_date` (print.c:641-650) asks for the fraction for `S`, `T`, `X` and `@`
        // only; `do_time_format` (print.c:512-558) splices it in after the seconds digits
        // of the `strftime` result, so nothing else in the text changes. GNU leaves it out
        // when the locale's `%T`/`%X` has no seconds digits; here both are `%H:%M:%S`.
        Conv::Time(_, 'S') => format!("{}.{}", fmt("%S"), frac(t)),
        Conv::Time(_, c @ ('T' | 'X')) => format!("{}.{}", fmt(&format!("%{c}")), frac(t)),
        Conv::Time(_, c) => fmt(&format!("%{c}")),
        _ => String::new(),
    };
    s.into_bytes()
}

/// Where rendered text goes: bytes, and runs of one byte (a width can ask for up to
/// `INT_MAX` of them, which GNU prints; they are kept as a count, not in memory).
pub trait Sink {
    fn put(&mut self, b: &[u8]);
    fn fill(&mut self, c: u8, n: usize);
}

impl Sink for Vec<u8> {
    fn put(&mut self, b: &[u8]) {
        self.extend_from_slice(b);
    }
    fn fill(&mut self, c: u8, n: usize) {
        self.extend(std::iter::repeat_n(c, n));
    }
}

/// A rendered `-printf`: bytes and long runs.
#[derive(Debug, Default)]
pub struct Rendered {
    pub parts: Vec<Part>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Part {
    Bytes(Vec<u8>),
    Run(u8, usize),
}

impl Sink for Rendered {
    fn put(&mut self, b: &[u8]) {
        match self.parts.last_mut() {
            Some(Part::Bytes(v)) => v.extend_from_slice(b),
            _ => self.parts.push(Part::Bytes(b.to_vec())),
        }
    }
    fn fill(&mut self, c: u8, n: usize) {
        if n <= 4096 {
            self.put(&vec![c; n]);
        } else {
            self.parts.push(Part::Run(c, n));
        }
    }
}

#[cfg(test)]
impl Rendered {
    /// Everything as one buffer.
    pub fn concat(&self) -> Vec<u8> {
        let mut v = Vec::new();
        for p in &self.parts {
            match p {
                Part::Bytes(b) => v.extend_from_slice(b),
                Part::Run(c, n) => v.fill(*c, *n),
            }
        }
        v
    }
}

fn pad(out: &mut dyn Sink, s: &[u8], left: bool, width: usize, prec: Option<usize>) {
    let s = match prec {
        Some(p) if p < s.len() => &s[..p],
        _ => s,
    };
    let fill = width.saturating_sub(s.len());
    if !left {
        out.fill(b' ', fill);
    }
    out.put(s);
    if left {
        out.fill(b' ', fill);
    }
}

fn dirname(p: &[u8]) -> &[u8] {
    match p.iter().rposition(|&b| b == b'/') {
        Some(i) => &p[..i],
        None => b".",
    }
}

/// The value of one directive (`None`: the metadata could not be had).
fn value(c: Conv, alt: bool, e: &mut dyn Info, tz: &Tz) -> Option<Vec<u8>> {
    let num = |n: u64| n.to_string().into_bytes();
    Some(match c {
        Conv::Depth => num(e.depth()),
        Conv::Base => e.name().to_vec(),
        Conv::Dirname => dirname(e.path()).to_vec(),
        Conv::Start => e.start().to_vec(),
        Conv::Path => e.path().to_vec(),
        Conv::PathRel => {
            let (p, s) = (e.path(), e.start());
            if p.len() > s.len() && p.starts_with(s) {
                let rest = &p[s.len()..];
                rest.strip_prefix(b"/").unwrap_or(rest).to_vec()
            } else {
                Vec::new()
            }
        }
        Conv::Target => e.link_target().unwrap_or_default(),
        Conv::KindFollowed => {
            let m = e.meta()?;
            if m.kind != FileKind::Symlink {
                vec![kind_char(m.kind)]
            } else {
                match e.followed_kind() {
                    None => vec![b'N'],
                    Some(Ok(k)) => vec![kind_char(k)],
                    Some(Err(true)) => vec![b'L'],
                    Some(Err(false)) => vec![b'?'],
                }
            }
        }
        _ => {
            let m = e.meta()?;
            match c {
                Conv::CTime(k) | Conv::Time(k, _) => {
                    let t = match k {
                        TimeKind::A => m.atime,
                        TimeKind::C => m.ctime,
                        TimeKind::T => m.mtime,
                    }
                    .unwrap_or(0);
                    time_text(c, t, tz)
                }
                Conv::Blocks512 => num(m.blocks.unwrap_or(0)),
                Conv::Blocks1k => num(m.blocks.unwrap_or(0).div_ceil(2)),
                Conv::Dev => num(m.dev.unwrap_or(0)),
                Conv::Gid => num(u64::from(m.gid.unwrap_or(0))),
                Conv::GroupName => {
                    let g = m.gid.unwrap_or(0);
                    e.group(g).unwrap_or_else(|| g.to_string()).into_bytes()
                }
                Conv::Uid => num(u64::from(m.uid.unwrap_or(0))),
                Conv::UserName => {
                    let u = m.uid.unwrap_or(0);
                    e.user(u).unwrap_or_else(|| u.to_string()).into_bytes()
                }
                Conv::Inode => num(m.inode.unwrap_or(0)),
                Conv::ModeOctal => {
                    let p = m.mode.unwrap_or(0) & 0o7777;
                    if alt && p != 0 {
                        format!("0{p:o}").into_bytes()
                    } else {
                        format!("{p:o}").into_bytes()
                    }
                }
                Conv::ModeText => mode_text(m.kind, m.mode.unwrap_or(0)).to_vec(),
                Conv::Nlink => num(m.nlink.unwrap_or(0)),
                Conv::Size => num(m.size),
                Conv::Sparse => {
                    // GNU `file_sparseness`: an empty file is 1 with no blocks, else inf
                    let blocks = m.blocks.unwrap_or(0) as f64 * 512.0;
                    match (m.size, blocks == 0.0) {
                        (0, true) => b"1".to_vec(),
                        (0, false) => b"inf".to_vec(),
                        (n, _) => g_format(blocks / n as f64).into_bytes(),
                    }
                }
                Conv::Kind => vec![kind_char(m.kind)],
                _ => Vec::new(),
            }
        }
    })
}

/// A directive's flags, for the three GNU formats with a numeric conversion.
struct Spec {
    left: bool,
    alt: bool,
    zero: bool,
    plus: bool,
    space: bool,
    width: usize,
    prec: Option<usize>,
}

/// C's `%d`/`%o` of `digits` (already in the base, without sign) with these flags.
fn int_text(digits: String, neg: bool, octal: bool, s: &Spec, out: &mut dyn Sink) {
    let mut d = digits;
    if s.prec == Some(0) && d == "0" {
        d.clear();
    }
    // zeros the precision asks for (possibly very many)
    let mut zeros = s.prec.map_or(0, |p| p.saturating_sub(d.len()));
    if octal && s.alt && zeros == 0 && !d.starts_with('0') {
        zeros = 1;
    }
    let sign = if neg {
        "-"
    } else if s.plus && !octal {
        "+"
    } else if s.space && !octal {
        " "
    } else {
        ""
    };
    let len = sign.len() + zeros + d.len();
    let fill = s.width.saturating_sub(len);
    if s.left {
        out.put(sign.as_bytes());
        out.fill(b'0', zeros);
        out.put(d.as_bytes());
        out.fill(b' ', fill);
    } else if s.zero && s.prec.is_none() {
        out.put(sign.as_bytes());
        out.fill(b'0', fill + zeros);
        out.put(d.as_bytes());
    } else {
        out.fill(b' ', fill);
        out.put(sign.as_bytes());
        out.fill(b'0', zeros);
        out.put(d.as_bytes());
    }
}

/// `%d`, `%m` and `%S`, which GNU prints with `%d`, `%o` and `%g` (so `0`, `+` and the
/// precision act as in C). `None`: not one of them; `Some(None)`: no metadata.
fn numeric(c: Conv, s: &Spec, e: &mut dyn Info, out: &mut dyn Sink) -> Option<bool> {
    match c {
        Conv::Depth => {
            int_text(e.depth().to_string(), false, false, s, out);
            Some(true)
        }
        Conv::ModeOctal => Some(e.meta().is_some_and(|m| {
            let p = m.mode.unwrap_or(0) & 0o7777;
            int_text(format!("{p:o}"), false, true, s, out);
            true
        })),
        Conv::Sparse => Some(e.meta().is_some_and(|m| {
            let blocks = m.blocks.unwrap_or(0) as f64 * 512.0;
            let v = match (m.size, blocks == 0.0) {
                (0, true) => 1.0,
                (0, false) => f64::INFINITY,
                (n, _) => blocks / n as f64,
            };
            if v.is_infinite() {
                pad(out, b"inf", s.left, s.width, None);
                return true;
            }
            // past ~100 digits a double has no more to show; %g drops trailing zeros
            let txt = g_prec(v, s.prec.unwrap_or(6).clamp(1, 100));
            let sign = if s.plus {
                "+"
            } else if s.space {
                " "
            } else {
                ""
            };
            let fill = s.width.saturating_sub(sign.len() + txt.len());
            if s.left {
                out.put(sign.as_bytes());
                out.put(txt.as_bytes());
                out.fill(b' ', fill);
            } else if s.zero {
                out.put(sign.as_bytes());
                out.fill(b'0', fill);
                out.put(txt.as_bytes());
            } else {
                out.fill(b' ', fill);
                out.put(sign.as_bytes());
                out.put(txt.as_bytes());
            }
            true
        })),
        _ => None,
    }
}

/// C's `%g` with the default precision (6 significant digits).
pub fn g_format(v: f64) -> String {
    g_prec(v, 6)
}

/// C's `%.Pg`.
fn g_prec(v: f64, p: usize) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let p = p as i32;
    let exp = format!("{:.*e}", (p - 1) as usize, v)
        .split_once('e')
        .and_then(|(_, e)| e.parse::<i32>().ok())
        .unwrap_or(0);
    if exp < -4 || exp >= p {
        let s = format!("{:.*e}", (p - 1) as usize, v);
        // 1.23450e7 → 1.2345e+07
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let m = m.trim_end_matches('0').trim_end_matches('.');
        let e: i32 = e.parse().unwrap_or(0);
        return format!("{m}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
    }
    let decimals = (p - 1 - exp).max(0) as usize;
    let s = format!("{:.*}", decimals, v);
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// The largest width or precision C's printf takes (`INT_MAX`); past it GNU's printf fails
/// with `EOVERFLOW` and find reports "Value too large for defined data type".
const MAX_WIDTH: usize = i32::MAX as usize;

/// Renders `f` for an entry. `false` when a directive needed metadata that could not be
/// had (GNU then prints what came before it). `overflow` counts the directives whose width
/// or precision was too large: they print nothing, and the caller reports each.
pub fn render(
    f: &Format,
    e: &mut dyn Info,
    tz: &Tz,
    out: &mut Rendered,
    overflow: &mut usize,
) -> bool {
    for d in &f.dirs {
        match d {
            Dir::Lit(b) => out.put(b),
            Dir::Stop => return true,
            Dir::Field {
                left,
                alt,
                zero,
                plus,
                space,
                width,
                prec,
                conv,
            } => {
                if *width > MAX_WIDTH || prec.is_some_and(|p| p > MAX_WIDTH) {
                    *overflow += 1;
                    continue;
                }
                let spec = Spec {
                    left: *left,
                    alt: *alt,
                    zero: *zero,
                    plus: *plus,
                    space: *space,
                    width: *width,
                    prec: *prec,
                };
                match numeric(*conv, &spec, e, out) {
                    Some(true) => {}
                    Some(false) => return false,
                    None => match value(*conv, *alt, e, tz) {
                        Some(v) => pad(out, &v, *left, *width, *prec),
                        None => return false,
                    },
                }
            }
        }
    }
    true
}

/// The column widths of `-ls`: they only grow, as GNU's static widths do.
#[derive(Clone, Debug)]
pub struct LsWidths {
    inode: usize,
    blocks: usize,
    nlink: usize,
    owner: usize,
    group: usize,
    size: usize,
}

impl Default for LsWidths {
    fn default() -> LsWidths {
        LsWidths {
            inode: 9,
            blocks: 6,
            nlink: 3,
            owner: 8,
            group: 8,
            size: 8,
        }
    }
}

fn grow(w: &mut usize, s: &[u8]) {
    *w = (*w).max(s.len());
}

/// Which time format `-ls` uses: findutils' own cutoff, not coreutils `ls`'s
/// (`listfile.c:352-356`): six thirty-day periods back and one hour forward, the slop
/// factor there being for clock disagreement between an NFS server and its client.
fn ls_time_fmt(now_s: i64, secs: i64) -> &'static str {
    if now_s - 6 * 30 * 24 * 3600 <= secs && secs <= now_s + 60 * 60 {
        "%b %e %H:%M"
    } else {
        "%b %e  %Y"
    }
}

/// One `-ls` line, GNU `list_file`.
pub fn ls_line(
    e: &mut dyn Info,
    m: &FileMeta,
    w: &mut LsWidths,
    now: i64,
    tz: &Tz,
    out: &mut Vec<u8>,
) {
    let inode = m.inode.unwrap_or(0).to_string().into_bytes();
    let blocks = m.blocks.unwrap_or(0).div_ceil(2).to_string().into_bytes();
    let nlink = m.nlink.unwrap_or(0).to_string().into_bytes();
    let uid = m.uid.unwrap_or(0);
    let gid = m.gid.unwrap_or(0);
    let owner = e.user(uid).unwrap_or_else(|| uid.to_string()).into_bytes();
    let group = e.group(gid).unwrap_or_else(|| gid.to_string()).into_bytes();
    let size = if matches!(m.kind, FileKind::Block | FileKind::Char) {
        let r = m.rdev.unwrap_or(0);
        let (maj, min) = (
            ((r >> 32) & 0xffff_f000) | ((r >> 8) & 0xfff),
            ((r >> 12) & 0xffff_ff00) | (r & 0xff),
        );
        format!("{maj:>3}, {min:>3}").into_bytes()
    } else {
        m.size.to_string().into_bytes()
    };
    grow(&mut w.inode, &inode);
    grow(&mut w.blocks, &blocks);
    grow(&mut w.nlink, &nlink);
    grow(&mut w.owner, &owner);
    grow(&mut w.group, &group);
    grow(&mut w.size, &size);
    pad(out, &inode, false, w.inode, None);
    out.push(b' ');
    pad(out, &blocks, false, w.blocks, None);
    out.push(b' ');
    out.extend_from_slice(&mode_text(m.kind, m.mode.unwrap_or(0)));
    out.push(b' ');
    pad(out, &nlink, false, w.nlink, None);
    out.push(b' ');
    pad(out, &owner, true, w.owner, None);
    out.push(b' ');
    pad(out, &group, true, w.group, None);
    out.push(b' ');
    pad(out, &size, false, w.size, None);
    out.push(b' ');
    let t = m.mtime.unwrap_or(0);
    let f = ls_time_fmt(now.div_euclid(1_000_000_000), t.div_euclid(1_000_000_000));
    out.extend_from_slice(gvnix_applet_api::gnu::format_gnu_time(f, t, *tz).as_bytes());
    out.push(b' ');
    ls_quote(e.path(), out);
    if m.kind == FileKind::Symlink
        && let Some(t) = e.link_target()
    {
        out.extend_from_slice(b" -> ");
        ls_quote(&t, out);
    }
    out.push(b'\n');
}

/// GNU `print_name_with_quoting` (listfile.c): C escapes for a few controls, `\ ` and
/// `\"`, printable ASCII as is, every other byte as `\ooo`.
pub fn ls_quote(p: &[u8], out: &mut Vec<u8>) {
    for &c in p {
        match c {
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            8 => out.extend_from_slice(b"\\b"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            12 => out.extend_from_slice(b"\\f"),
            b' ' => out.extend_from_slice(b"\\ "),
            b'"' => out.extend_from_slice(b"\\\""),
            0x21..=0x7e => out.push(c),
            _ => out.extend_from_slice(format!("\\{c:03o}").as_bytes()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_directives() {
        let c = compile(b"a\\tb\\101\\0%%%-5p|%.2f\\c rest").ok().unwrap();
        assert!(!c.format.needs_stat);
        assert_eq!(c.format.dirs[0], Dir::Lit(b"a\tbA\0%".to_vec()));
        assert!(matches!(c.format.dirs.last(), Some(Dir::Lit(_))));
        assert!(c.format.dirs.contains(&Dir::Stop));
        let c = compile(b"%q").ok().unwrap();
        assert_eq!(c.warnings.len(), 1);
        assert_eq!(c.format.dirs, vec![Dir::Lit(b"%q".to_vec())]);
        assert!(compile(b"%s").ok().unwrap().format.needs_stat);
        assert!(matches!(compile(b"%Z"), Err(FormatError::Unsupported(_))));
    }

    #[test]
    fn long_runs_are_counted_not_stored() {
        let mut r = Rendered::default();
        pad(&mut r, b"x", false, 10_000, None);
        r.put(b"|");
        assert_eq!(r.parts.len(), 2, "a run, then the bytes");
        assert_eq!(r.parts[0], Part::Run(b' ', 9_999));
        let s = Spec {
            left: true,
            alt: false,
            zero: false,
            plus: false,
            space: false,
            width: 0,
            prec: Some(5),
        };
        let mut v = Vec::new();
        int_text("42".into(), false, false, &s, &mut v);
        assert_eq!(v, b"00042");
        let c = r.concat();
        assert_eq!(c.len(), 10_001);
        assert!(c.ends_with(b"x|"));
    }

    #[test]
    fn ls_quoting() {
        let mut o = Vec::new();
        ls_quote("a\\b c\n\t\"'$*~\x07\x7f\u{e9}".as_bytes(), &mut o);
        assert_eq!(o, br#"a\\b\ c\n\t\"'$*~\007\177\303\251"#);
    }

    #[test]
    fn pads_like_percent_s() {
        let mut o = Vec::new();
        pad(&mut o, b"5", false, 5, None);
        pad(&mut o, b"5", true, 3, None);
        pad(&mut o, b"d/f", false, 0, Some(2));
        assert_eq!(o, b"    55  d/");
    }

    #[test]
    fn ns_suffix_follows_seconds_on_s_t_x_and_at() {
        // findutils' `format_date` sets `need_ns_suffix` for `S`, `T`, `X` and `@`
        // (print.c:641-650) and nothing else; the fraction is `.nnnnnnnnn0`.
        let tz = Tz::utc();
        let t = 1_767_225_000_676_039_847; // 2025-12-31T23:50:00.676039847Z
        let s = |c: char| String::from_utf8(time_text(Conv::Time(TimeKind::T, c), t, &tz)).unwrap();
        assert_eq!(s('X'), "23:50:00.6760398470");
        assert_eq!(s('T'), "23:50:00.6760398470");
        assert_eq!(s('S'), "00.6760398470");
        assert_eq!(s('@'), "1767225000.6760398470");
        assert_eq!(s('R'), "23:50");
        assert_eq!(s('H'), "23");
        assert_eq!(s('s'), "1767225000");
    }

    #[test]
    fn ls_time_column_uses_findutils_cutoff() {
        // listfile.c:352-356: `%b %e %H:%M` for `now - 6*30*86400 <= mtime <= now + 3600`
        let now = 1_767_225_600; // 2026-01-01T00:00:00Z
        assert_eq!(ls_time_fmt(now, now - 179 * 86_400), "%b %e %H:%M");
        assert_eq!(ls_time_fmt(now, now - 180 * 86_400), "%b %e %H:%M"); // inclusive
        assert_eq!(ls_time_fmt(now, now - 181 * 86_400), "%b %e  %Y");
        assert_eq!(ls_time_fmt(now, now + 1_800), "%b %e %H:%M");
        assert_eq!(ls_time_fmt(now, now + 3_600), "%b %e %H:%M"); // an hour of slop
        assert_eq!(ls_time_fmt(now, now + 7_200), "%b %e  %Y");
    }

    #[test]
    fn modes_and_g() {
        assert_eq!(&mode_text(FileKind::File, 0o4755), b"-rwsr-xr-x");
        assert_eq!(&mode_text(FileKind::Dir, 0o1777), b"drwxrwxrwt");
        assert_eq!(&mode_text(FileKind::File, 0o2644), b"-rw-r-Sr--");
        assert_eq!(g_format(819.2), "819.2");
        assert_eq!(g_format(1.0), "1");
        assert_eq!(g_format(0.0), "0");
        assert_eq!(g_format(1234567.0), "1.23457e+06");
        assert_eq!(g_format(0.125), "0.125");
    }
}
