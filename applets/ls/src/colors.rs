//! `LS_COLORS` as GNU `ls` reads it (ls.c 9.4 `parse_ls_color`, `get_funky_string`,
//! `known_term_type`, `get_color_indicator`). Pure: the listing decides an entry's key here
//! (`Colors::key`), the text formatter writes its sequence (`Colors::sequence`).

use gvnix_applet_api::prelude::*;

/// The keys of `LS_COLORS`, in `indicator_name`'s order.
pub const NAMES: [&str; 24] = [
    "lc", "rc", "ec", "rs", "no", "fi", "di", "ln", "pi", "so", "bd", "cd", "mi", "or", "ex", "do",
    "su", "sg", "st", "ow", "tw", "ca", "mh", "cl",
];

/// An index into [`NAMES`] (GNU's `enum indicator_no`).
pub type Key = usize;
pub const LEFT: Key = 0;
pub const RIGHT: Key = 1;
pub const END: Key = 2;
pub const RESET: Key = 3;
pub const NORM: Key = 4;
pub const FILE: Key = 5;
pub const DIR: Key = 6;
pub const LINK: Key = 7;
pub const FIFO: Key = 8;
pub const SOCK: Key = 9;
pub const BLK: Key = 10;
pub const CHR: Key = 11;
pub const MISSING: Key = 12;
pub const ORPHAN: Key = 13;
pub const EXEC: Key = 14;
pub const SETUID: Key = 16;
pub const SETGID: Key = 17;
pub const STICKY: Key = 18;
pub const OTHER_WRITABLE: Key = 19;
pub const STICKY_OTHER_WRITABLE: Key = 20;
pub const CAP: Key = 21;
pub const MULTIHARDLINK: Key = 22;
pub const CLR_TO_EOL: Key = 23;

/// `*.ext=sequence`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Ext {
    suffix: Vec<u8>,
    seq: Vec<u8>,
    /// Another entry has the same letters in another case and another colour.
    exact: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Colors {
    /// `None` is GNU's null string: no colour at all. An empty one (`di=`) still writes the
    /// sequence around nothing.
    seq: [Option<Vec<u8>>; NAMES.len()],
    /// The last definition first: it wins.
    ext: Vec<Ext>,
    /// `ln=target`: a link has the colour of what it points to.
    pub as_referent: bool,
}

impl Default for Colors {
    /// `color_indicator`'s initial values.
    fn default() -> Colors {
        let seq = [
            Some("\x1b["),
            Some("m"),
            None,
            Some("0"),
            None,
            None,
            Some("01;34"),
            Some("01;36"),
            Some("33"),
            Some("01;35"),
            Some("01;33"),
            Some("01;33"),
            None,
            None,
            Some("01;32"),
            Some("01;35"),
            Some("37;41"),
            Some("30;43"),
            Some("37;44"),
            Some("34;42"),
            Some("30;42"),
            None,
            None,
            Some("\x1b[K"),
        ]
        .map(|s| s.map(|s| s.as_bytes().to_vec()));
        Colors {
            seq,
            ext: Vec::new(),
            as_referent: false,
        }
    }
}

/// The `TERM` lines of GNU's `dircolors` database: the terminals that have colours.
const TERMS: &[&str] = &[
    "Eterm",
    "ansi",
    "*color*",
    "con[0-9]*x[0-9]*",
    "cons25",
    "console",
    "cygwin",
    "*direct*",
    "dtterm",
    "gnome",
    "hurd",
    "jfbterm",
    "konsole",
    "kterm",
    "linux",
    "linux-c",
    "mlterm",
    "putty",
    "rxvt*",
    "screen*",
    "st",
    "terminator",
    "tmux*",
    "vt100",
    "xterm*",
];

/// `fnmatch` for the patterns of [`TERMS`]: `*` and `[0-9]`.
fn term_matches(pat: &[u8], term: &[u8]) -> bool {
    match pat {
        [] => term.is_empty(),
        [b'*', rest @ ..] => (0..=term.len()).any(|i| term_matches(rest, &term[i..])),
        [b'[', b'0', b'-', b'9', b']', rest @ ..] => {
            term.first().is_some_and(u8::is_ascii_digit) && term_matches(rest, &term[1..])
        }
        [c, rest @ ..] => term.first() == Some(c) && term_matches(rest, &term[1..]),
    }
}

/// Whether `ls` may use its own colours when `LS_COLORS` is empty: `COLORTERM` is not, or
/// `TERM` is a terminal that `dircolors` knows.
fn terminal_has_colours(term: Option<&[u8]>, colorterm: Option<&[u8]>) -> bool {
    colorterm.is_some_and(|c| !c.is_empty())
        || term
            .is_some_and(|t| !t.is_empty() && TERMS.iter().any(|p| term_matches(p.as_bytes(), t)))
}

/// `get_funky_string`: the bytes up to an unescaped `:` (or `=`), escapes decoded; `p` is
/// left on the byte that ended it. `None`: a `\` or `^` that nothing valid follows.
fn funky(s: &[u8], p: &mut usize, equals_end: bool) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(&c) = s.get(*p) {
        match c {
            b':' => break,
            b'=' if equals_end => break,
            b'\\' => {
                let e = *s.get(*p + 1)?;
                *p += 2;
                let radix = match e {
                    b'0'..=b'7' => 8,
                    b'x' | b'X' => 16,
                    _ => 0,
                };
                if radix == 0 {
                    out.push(match e {
                        b'a' => 7,
                        b'b' => 8,
                        b'e' => 27,
                        b'f' => 12,
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        b'v' => 11,
                        b'?' => 127,
                        b'_' => b' ',
                        other => other,
                    });
                    continue;
                }
                // any number of digits; a `char` keeps the low eight bits
                let mut n = if radix == 8 { e - b'0' } else { 0 };
                while let Some(d) = s.get(*p).and_then(|&d| char::from(d).to_digit(radix)) {
                    n = n.wrapping_mul(radix as u8).wrapping_add(d as u8);
                    *p += 1;
                }
                out.push(n);
            }
            b'^' => {
                *p += 1;
                match *s.get(*p)? {
                    e @ b'@'..=b'~' => {
                        out.push(e & 0o37);
                        *p += 1;
                    }
                    // GNU does not step over the `?`: it comes out as well
                    b'?' => out.push(127),
                    _ => return None,
                }
            }
            c => {
                out.push(c);
                *p += 1;
            }
        }
    }
    Some(out)
}

/// What the environment says about colours, once `--color` asked for them.
#[derive(Debug, PartialEq, Eq)]
pub struct Parsed {
    /// `None`: no colours after all (an unknown terminal, or an `LS_COLORS` with an error).
    pub colors: Option<Colors>,
    pub warnings: Vec<String>,
}

/// `parse_ls_color`.
pub fn parse(ls_colors: Option<&[u8]>, term: Option<&[u8]>, colorterm: Option<&[u8]>) -> Parsed {
    let Some(s) = ls_colors.filter(|s| !s.is_empty()) else {
        return Parsed {
            colors: terminal_has_colours(term, colorterm).then(Colors::default),
            warnings: Vec::new(),
        };
    };
    let mut c = Colors::default();
    let mut warnings = Vec::new();
    if fill(&mut c, s, &mut warnings).is_none() {
        warnings.push("unparsable value for LS_COLORS environment variable".into());
        return Parsed {
            colors: None,
            warnings,
        };
    }
    c.ext.reverse();
    settle(&mut c.ext);
    c.as_referent = c.seq[LINK].as_deref() == Some(b"target");
    Parsed {
        colors: Some(c),
        warnings,
    }
}

fn fill(c: &mut Colors, s: &[u8], warnings: &mut Vec<String>) -> Option<()> {
    let mut p = 0;
    while let Some(&b) = s.get(p) {
        if b == b':' {
            p += 1;
        } else if b == b'*' {
            p += 1;
            let suffix = funky(s, &mut p, true)?;
            if s.get(p) != Some(&b'=') {
                return None;
            }
            p += 1;
            let seq = funky(s, &mut p, false)?;
            c.ext.push(Ext {
                suffix,
                seq,
                exact: false,
            });
        } else {
            let label = s.get(p..p + 2)?;
            if s.get(p + 2) != Some(&b'=') {
                return None;
            }
            p += 3;
            let Some(key) = NAMES.iter().position(|n| n.as_bytes() == label) else {
                return unknown(label, warnings);
            };
            match funky(s, &mut p, false) {
                Some(v) => c.seq[key] = Some(v),
                // GNU calls a known label unrecognized too when its value is the error
                None => return unknown(label, warnings),
            }
        }
    }
    Some(())
}

fn unknown(label: &[u8], warnings: &mut Vec<String>) -> Option<()> {
    let l = String::from_utf8_lossy(label); // lint: allow(lossy) a message
    warnings.push(format!("unrecognized prefix: {}", quote_arg(&l)));
    None
}

/// The entries that an earlier one (a later definition) hides are dropped, and those that
/// differ from another in case and colour match their own case only.
fn settle(ext: &mut Vec<Ext>) {
    let mut keep = vec![true; ext.len()];
    for i in 0..ext.len() {
        // as GNU: also for an entry that is itself hidden; its own length is then no
        // file name's, so it hides nothing
        if !keep[i] {
            continue;
        }
        let mut case_ignored = false;
        for j in i + 1..ext.len() {
            if !keep[j] {
                continue;
            }
            if ext[i].suffix == ext[j].suffix {
                keep[j] = false;
            } else if ext[i].suffix.eq_ignore_ascii_case(&ext[j].suffix) {
                if case_ignored {
                    keep[j] = false;
                } else if ext[i].seq == ext[j].seq {
                    keep[j] = false;
                    case_ignored = true;
                } else {
                    ext[i].exact = true;
                    ext[j].exact = true;
                }
            }
        }
    }
    let mut k = keep.into_iter();
    ext.retain(|_| k.next().unwrap_or(true));
}

/// What is known of one entry, for its key.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look<'a> {
    pub meta: Option<&'a FileMeta>,
    /// The kind from the directory listing, for an entry without a `stat`.
    pub kind: Option<FileKind>,
    /// What the link points to, when it was followed and is there.
    pub link: Option<&'a FileMeta>,
    /// The file has capabilities (asked only when `ca` has a colour).
    pub cap: bool,
}

impl Colors {
    /// `is_colored`.
    pub fn is_colored(&self, k: Key) -> bool {
        !matches!(self.seq[k].as_deref(), None | Some(b"" | b"0" | b"00"))
    }

    /// Whether a regular file must be stat'ed for its colour.
    pub fn files_need_stat(&self) -> bool {
        [EXEC, SETUID, SETGID, CAP]
            .iter()
            .any(|k| self.is_colored(*k))
    }

    /// Whether a directory must be.
    pub fn dirs_need_stat(&self) -> bool {
        [OTHER_WRITABLE, STICKY, STICKY_OTHER_WRITABLE]
            .iter()
            .any(|k| self.is_colored(*k))
    }

    /// `check_symlink_mode`: whether links must be followed.
    pub fn links_need_stat(&self, long: bool) -> bool {
        self.is_colored(ORPHAN)
            || (self.is_colored(EXEC) && self.as_referent)
            || (self.is_colored(MISSING) && long)
    }

    /// `get_color_indicator` up to the file's suffix: the key of an entry, or with `target`
    /// of what the link shows after `->`.
    pub fn key(&self, x: Look<'_>, target: bool) -> Key {
        if target && x.link.is_none() && self.is_colored(MISSING) {
            return MISSING;
        }
        let Some(own) = x.meta else {
            let k = match x.kind {
                None => ORPHAN,
                Some(FileKind::Fifo) => FIFO,
                Some(FileKind::Char) => CHR,
                Some(FileKind::Dir) => DIR,
                Some(FileKind::Block) => BLK,
                Some(FileKind::Symlink) => LINK,
                Some(FileKind::Socket) => SOCK,
                Some(FileKind::File | FileKind::Other) => FILE,
            };
            return self.orphaned(k, x.link.is_some());
        };
        let m = if target {
            match x.link {
                Some(l) => l,
                // a target that is not there has no type at all
                None => return ORPHAN,
            }
        } else if self.as_referent {
            x.link.unwrap_or(own)
        } else {
            own
        };
        let mode = m.mode.unwrap_or(0);
        let on = |bit: u32, k: Key| mode & bit != 0 && self.is_colored(k);
        let k = match m.kind {
            FileKind::File => {
                if on(0o4000, SETUID) {
                    SETUID
                } else if on(0o2000, SETGID) {
                    SETGID
                } else if x.cap && self.is_colored(CAP) {
                    CAP
                } else if on(0o111, EXEC) {
                    EXEC
                } else if own.nlink.is_some_and(|n| n > 1) && self.is_colored(MULTIHARDLINK) {
                    MULTIHARDLINK
                } else {
                    FILE
                }
            }
            FileKind::Dir => {
                if mode & 0o1000 != 0 && on(0o002, STICKY_OTHER_WRITABLE) {
                    STICKY_OTHER_WRITABLE
                } else if on(0o002, OTHER_WRITABLE) {
                    OTHER_WRITABLE
                } else if on(0o1000, STICKY) {
                    STICKY
                } else {
                    DIR
                }
            }
            FileKind::Symlink => LINK,
            FileKind::Fifo => FIFO,
            FileKind::Socket => SOCK,
            FileKind::Block => BLK,
            FileKind::Char => CHR,
            FileKind::Other => ORPHAN,
        };
        self.orphaned(k, x.link.is_some())
    }

    fn orphaned(&self, k: Key, linkok: bool) -> Key {
        if k == LINK && !linkok && (self.as_referent || self.is_colored(ORPHAN)) {
            ORPHAN
        } else {
            k
        }
    }

    /// The colour of a name with this key: for a plain file its suffix decides.
    pub fn sequence(&self, k: Key, name: &[u8]) -> Option<&[u8]> {
        if k == FILE {
            let hit = self.ext.iter().find(|e| {
                let Some(at) = name.len().checked_sub(e.suffix.len()) else {
                    return false;
                };
                if e.exact {
                    name[at..] == e.suffix
                } else {
                    name[at..].eq_ignore_ascii_case(&e.suffix)
                }
            });
            if let Some(e) = hit {
                return Some(&e.seq);
            }
        }
        self.seq[k].as_deref()
    }

    /// A fixed sequence (`lc`, `rc`, `cl`, …).
    pub fn raw(&self, k: Key) -> Option<&[u8]> {
        self.seq[k].as_deref()
    }
}

pub fn key_of(name: &str) -> Option<Key> {
    NAMES.iter().position(|n| *n == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Parsed {
        parse(Some(s.as_bytes()), None, None)
    }

    fn c(s: &str) -> Colors {
        p(s).colors.expect("colours")
    }

    #[test]
    fn terminals() {
        let on = |t: Option<&str>, ct: Option<&str>| {
            parse(Some(b""), t.map(str::as_bytes), ct.map(str::as_bytes))
                .colors
                .is_some()
        };
        for t in ["xterm", "xterm-256color", "con80x25", "st", "my-color-term"] {
            assert!(on(Some(t), None), "{t}");
        }
        for t in ["", "dumb", "conx25", "stx", "con80"] {
            assert!(!on(Some(t), None), "{t}");
        }
        assert!(!on(None, None) && !on(None, Some("")));
        assert!(on(Some("dumb"), Some("truecolor")));
    }

    #[test]
    fn the_terminals_are_gnus() {
        let db = include_str!("../../dircolors/src/gnu_db.txt");
        let theirs: Vec<&str> = db.lines().filter_map(|l| l.strip_prefix("TERM ")).collect();
        assert_eq!(theirs, TERMS);
    }

    #[test]
    fn escapes() {
        let seq = |s: &str| c(&format!("fi={s}")).seq[FILE].clone().unwrap();
        assert_eq!(seq(r"\e[1\_\?\a"), b"\x1b[1 \x7f\x07");
        assert_eq!(seq(r"\101\x41\x4ag\8"), b"AAJg8");
        assert_eq!(seq(r"\777"), [0xff]);
        assert_eq!(seq("^[^A="), b"\x1b\x01=");
        assert_eq!(seq("^?"), b"\x7f?", "as GNU 9.4");
        assert_eq!(seq(r"\:\="), b":=");
        assert_eq!(seq(""), b"");
        for bad in ["fi=\\", "fi=^", "fi=^1"] {
            assert_eq!(p(bad).colors, None, "{bad}");
        }
    }

    #[test]
    fn errors_turn_colours_off() {
        let unparsable = "unparsable value for LS_COLORS environment variable".to_string();
        let x = p("di=1:zz=2");
        assert_eq!(x.colors, None);
        assert_eq!(
            x.warnings,
            ["unrecognized prefix: ‘zz’".to_string(), unparsable.clone()]
        );
        for bad in ["*.x", "*.x:di=1", "d", "di", "di:"] {
            assert_eq!(p(bad).warnings.join("|"), unparsable, "{bad}");
        }
    }

    #[test]
    fn suffixes() {
        let x = c("*.jpg=1:*.Z=2:*README=3:*.a=4:*.a=5");
        let s = |c: &Colors, n: &str| {
            c.sequence(FILE, n.as_bytes())
                .map(|b| String::from_utf8(b.to_vec()).unwrap())
        };
        assert_eq!(s(&x, "a.JPG").as_deref(), Some("1"));
        assert_eq!(s(&x, "a.z").as_deref(), Some("2"));
        assert_eq!(s(&x, "README").as_deref(), Some("3"));
        assert_eq!(s(&x, "x.a").as_deref(), Some("5"), "the last one wins");
        assert_eq!(s(&x, "x"), None);
        // two colours for two cases: then the case counts, and .Jpg has none
        let y = c("*.jpg=1:*.JPG=2");
        assert_eq!(s(&y, "a.jpg").as_deref(), Some("1"));
        assert_eq!(s(&y, "a.JPG").as_deref(), Some("2"));
        assert_eq!(s(&y, "a.Jpg"), None);
        // the same colour for both: any case
        assert_eq!(s(&c("*.jpg=1:*.JPG=1"), "a.Jpg").as_deref(), Some("1"));
        assert_eq!(x.sequence(DIR, b"d.jpg"), Some(&b"01;34"[..]));
    }

    #[test]
    fn keys() {
        let f = |kind, mode| FileMeta {
            kind,
            mode: Some(mode),
            nlink: Some(2),
            ..Default::default()
        };
        let k = |c: &Colors, m: &FileMeta| {
            NAMES[c.key(
                Look {
                    meta: Some(m),
                    ..Default::default()
                },
                false,
            )]
        };
        let d = Colors::default();
        assert_eq!(k(&d, &f(FileKind::File, 0o644)), "fi");
        assert_eq!(k(&d, &f(FileKind::File, 0o755)), "ex");
        assert_eq!(k(&d, &f(FileKind::File, 0o4755)), "su");
        assert_eq!(k(&d, &f(FileKind::File, 0o2755)), "sg");
        assert_eq!(k(&d, &f(FileKind::Dir, 0o755)), "di");
        assert_eq!(k(&d, &f(FileKind::Dir, 0o777)), "ow");
        assert_eq!(k(&d, &f(FileKind::Dir, 0o1777)), "tw");
        assert_eq!(k(&d, &f(FileKind::Dir, 0o1755)), "st");
        assert_eq!(k(&c("su=0:ex=00"), &f(FileKind::File, 0o4755)), "fi");
        assert_eq!(k(&c("mh=1"), &f(FileKind::File, 0o644)), "mh");
        // links
        let l = f(FileKind::Symlink, 0o777);
        let exe = f(FileKind::File, 0o755);
        let look = |link| Look {
            meta: Some(&l),
            link,
            ..Default::default()
        };
        let n = |c: &Colors, x, t| NAMES[c.key(x, t)];
        assert_eq!(n(&d, look(None), false), "ln");
        assert_eq!(n(&c("or=1"), look(None), false), "or");
        assert_eq!(n(&c("or=1"), look(Some(&exe)), false), "ln");
        assert_eq!(n(&c("ln=target"), look(Some(&exe)), false), "ex");
        assert_eq!(n(&c("ln=target"), look(None), false), "or");
        assert_eq!(n(&d, look(Some(&exe)), true), "ex");
        assert_eq!(n(&c("mi=1"), look(None), true), "mi");
        assert_eq!(n(&d, look(None), true), "or");
        // without a stat, the directory listing's kind
        let bare = |kind| Look {
            kind,
            ..Default::default()
        };
        assert_eq!(n(&d, bare(Some(FileKind::Dir)), false), "di");
        assert_eq!(n(&d, bare(None), false), "or");
    }
}
