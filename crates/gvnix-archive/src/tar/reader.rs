//! An archive as a stream of members (`list.c`, `xheader.c`, `sparse.c`).
//!
//! What another reader could take in two ways is taken as GNU tar takes it, so that an archive
//! cannot show one tool other members than it unpacks with the other (CVE-2025-62518): a `size`
//! in a pax header wins over the one of the header, always.
//!
//! Every size in an archive is a claim of whoever wrote it. Nothing is allocated by it: names,
//! pax headers and maps of holes grow with the bytes that are really there, up to a limit.

use super::header::{self, BLOCK, Stamp, Sum, flag, number, text};
use super::names::{colon, no_slashes};
use ::tar::Header;
use std::io;

/// The longest name or link target that is read.
pub const NAME_LIMIT: u64 = 1 << 20;
/// The longest pax header.
pub const PAX_LIMIT: u64 = 16 << 20;
/// The most pieces of a file with holes.
pub const MAP_LIMIT: usize = 1 << 20;
/// A text of a global header, which counts for every member after it: without a limit a small
/// archive of many members would make work without end.
const GLOBAL_TEXT_LIMIT: usize = 4096;
/// Things to tell about one pax header.
const NOTE_LIMIT: usize = 1000;

/// Where the bytes of an archive come from, unpacked.
pub trait Pull {
    fn pull(&mut self, b: &mut [u8]) -> io::Result<usize>;

    /// Moves on by up to `n` bytes without reading them; 0 if this cannot be done. A source
    /// that knows where it ends does not go past it.
    fn skip(&mut self, n: u64) -> io::Result<u64> {
        let _ = n;
        Ok(0)
    }
}

impl Pull for &[u8] {
    fn pull(&mut self, b: &mut [u8]) -> io::Result<usize> {
        io::Read::read(self, b)
    }
}

/// The kinds of members.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    Symlink,
    Hardlink,
    Char,
    Block,
    Fifo,
    /// The label of the archive.
    Volume,
    /// The rest of a file whose start is in another volume.
    Continued,
    /// Unpacked as a file, with a warning.
    Unknown,
}

impl Kind {
    /// As in the rows of `-t`; the kinds that `ls` and `find` have, too, are named as there.
    pub fn name(self) -> &'static str {
        match self {
            Kind::File => "file",
            Kind::Dir => "dir",
            Kind::Symlink => "symlink",
            Kind::Hardlink => "hardlink",
            Kind::Char => "char",
            Kind::Block => "block",
            Kind::Fifo => "fifo",
            Kind::Volume => "volume",
            Kind::Continued => "continued",
            Kind::Unknown => "unknown",
        }
    }
}

/// The format of a header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    V7,
    Gnu,
    Ustar,
    Pax,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Format::V7 => "v7",
            Format::Gnu => "gnu",
            Format::Ustar => "ustar",
            Format::Pax => "pax",
        }
    }
}

/// A piece of a file with holes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub offset: u64,
    pub len: u64,
}

/// One member, without its data.
#[derive(Clone, Debug)]
pub struct Member {
    /// As stored: a folder may end with a slash.
    pub name: Vec<u8>,
    pub link: Vec<u8>,
    pub kind: Kind,
    pub flag: u8,
    pub mode: u32,
    pub uid: i64,
    pub gid: i64,
    pub uname: Vec<u8>,
    pub gname: Vec<u8>,
    /// Of the file, its holes included.
    pub size: u64,
    /// Bytes in the archive.
    pub stored: u64,
    pub mtime: Stamp,
    pub device: (u64, u64),
    /// Where the data goes, when the file has holes.
    pub map: Option<Vec<Piece>>,
    pub format: Format,
    /// The position of its first block, in bytes.
    pub offset: u64,
}

impl Member {
    /// The name without slashes at its end.
    pub fn path(&self) -> &[u8] {
        no_slashes(&self.name)
    }
}

/// Something to tell, and how bad it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    /// Not only a warning: the exit status is 2.
    pub error: bool,
    /// The keyword of `--warning` that silences it.
    pub keyword: &'static str,
}

/// Why reading cannot go on.
#[derive(Debug)]
pub enum Fail {
    /// The archive ends in the middle of a member.
    Ends,
    Read(io::Error),
    /// Something of it is too large to be read.
    Large(String),
}

impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Fail {
        Fail::Read(e)
    }
}

/// What a pax header says.
#[derive(Clone, Debug, Default)]
struct Pax {
    path: Option<Vec<u8>>,
    link: Option<Vec<u8>>,
    size: Option<u64>,
    uid: Option<i64>,
    gid: Option<i64>,
    uname: Option<Vec<u8>>,
    gname: Option<Vec<u8>>,
    mtime: Option<Stamp>,
    sparse_name: Option<Vec<u8>>,
    sparse_major: u64,
    sparse_minor: u64,
    real_size: Option<u64>,
    pieces: Option<u64>,
    map: Vec<Piece>,
    /// An offset whose length has not come yet.
    half: Option<u64>,
    any: bool,
}

/// What came last.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Last {
    Nothing,
    Good,
    Bad,
}

/// Reads an archive.
pub struct Reader<'a> {
    src: &'a mut dyn Pull,
    buf: Vec<u8>,
    at: usize,
    end: usize,
    eof: bool,
    /// Bytes of the archive that were used.
    pos: u64,
    /// Data of the current member that was not read, and the filling after it.
    left: u64,
    fill: u64,
    last: Last,
    global: Pax,
    /// `--ignore-zeros`
    pub ignore_zeros: bool,
    pub notes: Vec<Note>,
    /// Where the blocks of zeros at the end start, once they are found.
    pub finish: Option<u64>,
}

impl std::fmt::Debug for Reader<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Reader(at {})", self.pos)
    }
}

impl<'a> Reader<'a> {
    pub fn new(src: &'a mut dyn Pull) -> Reader<'a> {
        Reader {
            src,
            buf: vec![0; 128 * 1024],
            at: 0,
            end: 0,
            eof: false,
            pos: 0,
            left: 0,
            fill: 0,
            last: Last::Nothing,
            global: Pax::default(),
            ignore_zeros: false,
            notes: Vec::new(),
            finish: None,
        }
    }

    /// Bytes used so far.
    pub fn position(&self) -> u64 {
        self.pos
    }

    fn note(&mut self, text: String, error: bool, keyword: &'static str) {
        self.notes.push(Note {
            text,
            error,
            keyword,
        });
    }

    fn error(&mut self, text: impl Into<String>) {
        self.note(text.into(), true, "");
    }

    /// A block; `None` at the end of the archive, where part of one does not count.
    fn block(&mut self) -> io::Result<Option<[u8; BLOCK]>> {
        while self.end - self.at < BLOCK && !self.eof {
            self.buf.copy_within(self.at..self.end, 0);
            (self.at, self.end) = (0, self.end - self.at);
            self.more()?;
        }
        let Some(b) = self.buf[self.at..self.end].first_chunk::<BLOCK>() else {
            return Ok(None);
        };
        let b = *b;
        self.at += BLOCK;
        self.pos += BLOCK as u64;
        Ok(Some(b))
    }

    fn more(&mut self) -> io::Result<()> {
        loop {
            match self.src.pull(&mut self.buf[self.end..]) {
                Ok(n) => {
                    self.end += n;
                    self.eof = n == 0;
                    return Ok(());
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// Reads data of the current member; 0 at its end.
    pub fn data(&mut self, b: &mut [u8]) -> Result<usize, Fail> {
        let want = usize::try_from(self.left)
            .unwrap_or(usize::MAX)
            .min(b.len());
        if want == 0 {
            return Ok(0);
        }
        if self.at == self.end {
            if want >= self.buf.len() && !self.eof {
                // a large file is not copied twice
                loop {
                    match self.src.pull(&mut b[..want]) {
                        Ok(0) => {
                            self.eof = true;
                            return Err(Fail::Ends);
                        }
                        Ok(n) => {
                            self.left -= n as u64;
                            self.pos += n as u64;
                            return Ok(n);
                        }
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                        Err(e) => return Err(e.into()),
                    }
                }
            }
            (self.at, self.end) = (0, 0);
            if !self.eof {
                self.more()?;
            }
            if self.at == self.end {
                return Err(Fail::Ends);
            }
        }
        let n = want.min(self.end - self.at);
        b[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
        self.at += n;
        self.left -= n as u64;
        self.pos += n as u64;
        Ok(n)
    }

    /// What is left of the data.
    pub fn left(&self) -> u64 {
        self.left
    }

    /// Goes past the rest of the current member.
    pub fn skip_data(&mut self) -> Result<(), Fail> {
        let mut n = self.left.saturating_add(self.fill);
        (self.left, self.fill) = (0, 0);
        while n > 0 {
            let here = n.min((self.end - self.at) as u64);
            self.at += here as usize;
            self.pos += here;
            n -= here;
            if n == 0 {
                break;
            }
            if self.eof {
                return Err(Fail::Ends);
            }
            (self.at, self.end) = (0, 0);
            // the last block is read: a source that only moved on does not see that it is gone
            let far = n.saturating_sub(BLOCK as u64);
            let moved = if far > 0 { self.src.skip(far)? } else { 0 };
            self.pos += moved;
            n -= moved;
            self.more()?;
        }
        Ok(())
    }

    /// The data of a special header, `size` bytes.
    fn whole(&mut self, size: u64, limit: u64, what: &str) -> Result<Vec<u8>, Fail> {
        if size > limit {
            return Err(Fail::Large(format!(
                "{what} of {size} bytes in the archive: more than {limit} are not read"
            )));
        }
        let mut v = Vec::new();
        while (v.len() as u64) < size {
            let Some(b) = self.block()? else {
                self.error("Unexpected EOF in archive");
                return Err(Fail::Ends);
            };
            let n = (size - v.len() as u64).min(BLOCK as u64) as usize;
            v.extend_from_slice(&b[..n]);
        }
        Ok(v)
    }

    fn field(&mut self, f: &[u8], kind: &str) -> i64 {
        match number(f, kind) {
            Ok(n) => n,
            Err(text) => {
                self.error(text);
                -1
            }
        }
    }

    /// The next member; `None` at the end. [`Reader::notes`] may have something to tell
    /// either way, which comes before the member.
    pub fn next_member(&mut self) -> Result<Option<Member>, Fail> {
        self.skip_data()?;
        let mut long_name: Option<Vec<u8>> = None;
        let mut long_link: Option<Vec<u8>> = None;
        let mut own: Option<Vec<u8>> = None;
        let mut first = None;
        loop {
            let start = self.pos;
            let Some(b) = self.block()? else {
                if self.last == Last::Nothing {
                    self.error("This does not look like a tar archive");
                } else if !self.ignore_zeros && self.at == self.end {
                    // part of a block at the end is passed over without a word
                    self.note(
                        format!("Terminating zero blocks missing at {}", start / 512),
                        false,
                        "missing-zero-blocks",
                    );
                }
                self.finish.get_or_insert(start);
                return Ok(None);
            };
            let h = Header::from_byte_slice(&b);
            match header::check(h) {
                Sum::Good => {}
                Sum::Zero => {
                    if self.ignore_zeros {
                        continue;
                    }
                    self.finish = Some(start);
                    self.last = Last::Good;
                    let next = self.block()?;
                    if next.is_none_or(|b| b.iter().any(|x| *x != 0)) {
                        let at = (start + BLOCK as u64) / 512;
                        self.note(
                            format!("A lone zero block at {at}"),
                            false,
                            "alone-zero-block",
                        );
                    }
                    return Ok(None);
                }
                Sum::Bad => {
                    if self.last == Last::Nothing {
                        self.error("This does not look like a tar archive");
                    }
                    if self.last != Last::Bad {
                        self.error("Skipping to next header");
                    }
                    self.last = Last::Bad;
                    (long_name, long_link, own, first) = (None, None, None, None);
                    continue;
                }
            }
            let old = h.as_old();
            let typ = old.linkflag[0];
            let size = if typ == flag::LINK {
                0
            } else {
                let n = self.field(&old.size, "off_t");
                match u64::try_from(n) {
                    Ok(n) => n,
                    Err(_) => {
                        if self.last != Last::Bad {
                            self.error("Skipping to next header");
                        }
                        self.last = Last::Bad;
                        continue;
                    }
                }
            };
            first.get_or_insert(start);
            match typ {
                flag::LONG_NAME => {
                    let v = self.whole(size, NAME_LIMIT, "A name")?;
                    long_name = Some(text(&v).to_vec());
                }
                flag::LONG_LINK => {
                    let v = self.whole(size, NAME_LIMIT, "A link target")?;
                    long_link = Some(text(&v).to_vec());
                }
                flag::PAX | flag::PAX_SOLARIS => {
                    own = Some(self.whole(size, PAX_LIMIT, "An extended header")?);
                }
                flag::PAX_GLOBAL => {
                    let v = self.whole(size, PAX_LIMIT, "An extended header")?;
                    let mut p = Pax::default();
                    self.records(&v, &mut p, false);
                    self.keep_global(p);
                }
                _ => {
                    self.last = Last::Good;
                    let long = (long_name, long_link);
                    let first = first.unwrap_or(start);
                    return self.member(h, size, long, own.as_deref(), first).map(Some);
                }
            }
        }
    }

    /// What a global header says to all members after it. This is copied for each of them, so it
    /// has to be small.
    fn keep_global(&mut self, mut p: Pax) {
        // the holes are of one file
        (p.map, p.pieces, p.half) = (Vec::new(), None, None);
        for (key, t) in [
            ("path", &mut p.path),
            ("linkpath", &mut p.link),
            ("uname", &mut p.uname),
            ("gname", &mut p.gname),
            ("GNU.sparse.name", &mut p.sparse_name),
        ] {
            if let Some(n) = t.as_ref().map(Vec::len)
                && n > GLOBAL_TEXT_LIMIT
            {
                *t = None;
                self.error(format!(
                    "{key} of {n} bytes in a global header: more than {GLOBAL_TEXT_LIMIT} are not used"
                ));
            }
        }
        self.global = p;
    }

    /// Puts a member together from its headers.
    fn member(
        &mut self,
        h: &Header,
        size: u64,
        (long_name, long_link): (Option<Vec<u8>>, Option<Vec<u8>>),
        own: Option<&[u8]>,
        offset: u64,
    ) -> Result<Member, Fail> {
        let old = h.as_old();
        let raw = h.as_bytes();
        // magic, and with it the version of GNU's
        let posix = raw[257..263] == *b"ustar\0";
        let gnu = raw[257..265] == *b"ustar  \0";
        let typ = old.linkflag[0];
        let mode = self.field(&old.mode, "mode_t") as u32 & 0o7777;
        let mtime = Stamp {
            secs: self.field(&old.mtime, "time_t"),
            nanos: 0,
        };
        let uid = self.field(&old.uid, "uid_t");
        let gid = self.field(&old.gid, "gid_t");
        let (uname, gname) = if posix || gnu {
            (text(&raw[265..297]).to_vec(), text(&raw[297..329]).to_vec())
        } else {
            (Vec::new(), Vec::new())
        };
        let device = if matches!(typ, flag::CHAR | flag::BLOCK) && (posix || gnu) {
            let major = self.field(&raw[329..337], "major_t");
            let minor = self.field(&raw[337..345], "minor_t");
            (major.max(0) as u64, minor.max(0) as u64)
        } else {
            (0, 0)
        };
        let name = long_name.unwrap_or_else(|| {
            let prefix = text(&raw[345..500]);
            let mut n = Vec::new();
            if posix && !prefix.is_empty() {
                n.extend_from_slice(prefix);
                n.push(b'/');
            }
            n.extend_from_slice(text(&old.name));
            n
        });
        let mut pax = self.global.clone();
        if let Some(b) = own {
            pax.any = true;
            self.records(b, &mut pax, true);
        }
        let format = match () {
            () if posix && own.is_some() => Format::Pax,
            () if posix => Format::Ustar,
            () if gnu => Format::Gnu,
            () => Format::V7,
        };
        let mut m = Member {
            name: pax.sparse_name.or(pax.path).unwrap_or(name),
            link: pax
                .link
                .or(long_link)
                .unwrap_or_else(|| text(&old.linkname).to_vec()),
            kind: Kind::File,
            flag: typ,
            mode,
            uid: pax.uid.unwrap_or(uid),
            gid: pax.gid.unwrap_or(gid),
            uname: pax.uname.unwrap_or(uname),
            gname: pax.gname.unwrap_or(gname),
            size: pax.size.unwrap_or(size),
            stored: pax.size.unwrap_or(size),
            mtime: pax.mtime.unwrap_or(mtime),
            device,
            map: None,
            format,
            offset,
        };
        m.kind = match typ {
            flag::OLD_FILE | flag::FILE | flag::CONTIGUOUS if m.name.ends_with(b"/") => Kind::Dir,
            flag::OLD_FILE | flag::FILE | flag::CONTIGUOUS | flag::SPARSE => Kind::File,
            flag::LINK => Kind::Hardlink,
            flag::SYMLINK => Kind::Symlink,
            flag::CHAR => Kind::Char,
            flag::BLOCK => Kind::Block,
            flag::DIR | flag::DUMPDIR => Kind::Dir,
            flag::FIFO => Kind::Fifo,
            flag::VOLUME => Kind::Volume,
            flag::MULTIVOLUME => Kind::Continued,
            _ => Kind::Unknown,
        };
        (self.left, self.fill) = (m.stored, (BLOCK as u64 - m.stored % 512) % 512);
        let file = matches!(m.kind, Kind::File | Kind::Unknown);
        if typ == flag::SPARSE {
            self.gnu_map(raw, &mut m)?;
        } else if file && (pax.sparse_major > 0 || pax.real_size.is_some() || pax.pieces.is_some())
        {
            m.size = pax.real_size.unwrap_or(m.stored);
            if pax.sparse_major > 0 {
                self.pax_map(&mut m)?;
            } else {
                m.map = Some(pax.map);
            }
        } else if let Some(n) = pax.real_size {
            m.size = n;
        }
        if let Some(map) = &m.map
            && !fits(map, m.size, self.left)
        {
            self.error(format!("{}: invalid sparse archive member", colon(&m.name)));
            // the data is there, and nobody can tell where it goes
            m.map = None;
            m.kind = Kind::Continued;
        }
        Ok(m)
    }

    /// The map in the header of a GNU file with holes, and the blocks after it.
    fn gnu_map(&mut self, raw: &[u8; BLOCK], m: &mut Member) -> Result<(), Fail> {
        let real = self.field(&raw[483..495], "off_t");
        m.size = u64::try_from(real).unwrap_or(0);
        let mut map = Vec::new();
        let mut more = self.gnu_pieces(&raw[386..482], &mut map) && raw[482] != 0;
        while more {
            let Some(b) = self.block()? else {
                self.error("Unexpected EOF in archive");
                return Err(Fail::Ends);
            };
            if map.len() > MAP_LIMIT {
                return Err(too_many_pieces());
            }
            more = self.gnu_pieces(&b[..504], &mut map) && b[504] != 0;
        }
        m.map = Some(map);
        Ok(())
    }

    fn gnu_pieces(&mut self, b: &[u8], map: &mut Vec<Piece>) -> bool {
        for e in b.chunks_exact(24) {
            if e[12] == 0 {
                return false;
            }
            let offset = self.field(&e[..12], "off_t");
            let len = self.field(&e[12..], "off_t");
            map.push(Piece {
                // a number that cannot be read fits nowhere
                offset: u64::try_from(offset).unwrap_or(u64::MAX),
                len: u64::try_from(len).unwrap_or(u64::MAX),
            });
        }
        true
    }

    /// The map at the start of the data (pax, sparse format 1.0): lines of decimal numbers.
    fn pax_map(&mut self, m: &mut Member) -> Result<(), Fail> {
        let mut block = [0u8; BLOCK];
        let mut at = BLOCK;
        let mut line = |r: &mut Self| -> Result<Option<u64>, Fail> {
            let mut v: Option<u64> = None;
            let mut digits = 0;
            loop {
                if at == BLOCK {
                    let mut n = 0;
                    while n < BLOCK {
                        match r.data(&mut block[n..])? {
                            0 => return Ok(None),
                            k => n += k,
                        }
                    }
                    at = 0;
                }
                let b = block[at];
                at += 1;
                match b {
                    b'\n' => return Ok(v),
                    b'0'..=b'9' if digits < 20 => {
                        digits += 1;
                        v = v
                            .unwrap_or(0)
                            .checked_mul(10)
                            .and_then(|v| v.checked_add(u64::from(b - b'0')));
                        if v.is_none() {
                            return Ok(None);
                        }
                    }
                    _ => return Ok(None),
                }
            }
        };
        let mut map = Vec::new();
        let mut good = false;
        if let Some(n) = line(self)? {
            good = true;
            for _ in 0..n {
                let (Some(offset), Some(len)) = (line(self)?, line(self)?) else {
                    good = false;
                    break;
                };
                if map.len() == MAP_LIMIT {
                    return Err(too_many_pieces());
                }
                map.push(Piece { offset, len });
            }
        }
        if !good {
            self.error(format!(
                "{}: malformed sparse archive member",
                colon(&m.name)
            ));
            m.kind = Kind::Continued;
            return Ok(());
        }
        m.map = Some(map);
        Ok(())
    }

    /// The records of a pax header: `LENGTH KEYWORD=VALUE\n`.
    fn records(&mut self, b: &[u8], p: &mut Pax, tell: bool) {
        let mut rest = b;
        let most = self.notes.len() + NOTE_LIMIT;
        loop {
            if self.notes.len() >= most {
                self.error("Malformed extended header: the rest of it is not read");
                return;
            }
            let blanks = |b: &[u8]| b.iter().take_while(|c| matches!(c, b' ' | b'\t')).count();
            let start = blanks(rest);
            let digits = rest[start..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count();
            if digits == 0 {
                if rest.get(start).is_some_and(|c| *c != 0) {
                    self.error("Malformed extended header: missing length");
                }
                return;
            }
            let typed = &rest[start..start + digits];
            let len = decimal(typed).and_then(|n| usize::try_from(n).ok());
            let Some(len) = len.filter(|n| *n <= rest.len()) else {
                let shown: String = typed.iter().take(40).map(|b| *b as char).collect();
                self.error(format!("Extended header length {shown} is out of range"));
                return;
            };
            let mut at = start + digits;
            let gap = blanks(&rest[at..]);
            if gap == 0 {
                self.error("Malformed extended header: missing blank after length");
                return;
            }
            at += gap;
            let eq = (at < len)
                .then(|| memchr::memchr(b'=', &rest[at..len]))
                .flatten();
            let Some(eq) = eq else {
                self.error("Malformed extended header: missing equal sign");
                return;
            };
            if rest[len - 1] != b'\n' {
                self.error("Malformed extended header: missing newline");
                return;
            }
            let key = &rest[at..at + eq];
            let value = &rest[at + eq + 1..len - 1];
            self.record(key, value, p, tell);
            rest = &rest[len..];
        }
    }

    fn record(&mut self, key: &[u8], value: &[u8], p: &mut Pax, tell: bool) {
        let invalid = |r: &mut Self| {
            r.error(format!(
                "Malformed extended header: invalid {}={}",
                colon(key),
                colon(&value[..value.len().min(200)])
            ));
        };
        // a text ends at a NUL for GNU tar; a name with one is no name
        let words = text(value).to_vec();
        let name = || (!words.is_empty()).then(|| words.clone());
        match key {
            b"path" => p.path = name().or(p.path.take()),
            b"linkpath" => p.link = Some(words),
            b"uname" => p.uname = Some(words),
            b"gname" => p.gname = Some(words),
            b"GNU.sparse.name" => p.sparse_name = name().or(p.sparse_name.take()),
            b"size" => match size(value) {
                Some(n) => p.size = Some(n),
                None => invalid(self),
            },
            b"GNU.sparse.realsize" | b"GNU.sparse.size" => match size(value) {
                Some(n) => p.real_size = Some(n),
                None => invalid(self),
            },
            b"GNU.sparse.major" | b"GNU.sparse.minor" => match size(value) {
                Some(n) if key == b"GNU.sparse.major" => p.sparse_major = n,
                Some(n) => p.sparse_minor = n,
                None => invalid(self),
            },
            b"GNU.sparse.numblocks" => match size(value) {
                Some(n) => (p.pieces, p.map) = (Some(n), Vec::new()),
                None => invalid(self),
            },
            b"GNU.sparse.offset" => match size(value) {
                Some(n) => p.half = Some(n),
                None => invalid(self),
            },
            b"GNU.sparse.numbytes" => match (size(value), p.half.take()) {
                (Some(len), Some(offset)) => self.piece(p, Piece { offset, len }, key),
                _ => invalid(self),
            },
            b"GNU.sparse.map" => {
                p.map.clear();
                let mut numbers = value.split(|b| *b == b',').map(size);
                while let Some(offset) = numbers.next() {
                    match (offset, numbers.next().flatten()) {
                        (Some(offset), Some(len)) => self.piece(p, Piece { offset, len }, key),
                        _ => return invalid(self),
                    }
                }
            }
            b"uid" | b"gid" => match signed(value) {
                Some(n) if key == b"uid" => p.uid = Some(n),
                Some(n) => p.gid = Some(n),
                None => invalid(self),
            },
            b"mtime" => match stamp(value) {
                Some(t) => p.mtime = Some(t),
                None => invalid(self),
            },
            b"atime" | b"ctime" => {
                if stamp(value).is_none() {
                    invalid(self);
                }
            }
            b"comment" | b"charset" | b"GNU.dumpdir" | b"RHT.security.selinux" => {}
            _ if key.starts_with(b"GNU.volume.")
                || key.starts_with(b"SCHILY.acl.")
                || key.starts_with(b"SCHILY.xattr.") => {}
            _ if tell => self.note(
                format!(
                    "Ignoring unknown extended header keyword '{}'",
                    colon(&key[..key.len().min(200)])
                ),
                false,
                "unknown-keyword",
            ),
            _ => {}
        }
    }

    fn piece(&mut self, p: &mut Pax, x: Piece, key: &[u8]) {
        if (p.map.len() as u64) < p.pieces.unwrap_or(0) && p.map.len() < MAP_LIMIT {
            p.map.push(x);
        } else {
            self.error(format!("Malformed extended header: excess {}", colon(key)));
        }
    }

    /// Reads to the end of the input, as long as `go` says so: whoever writes into a pipe is
    /// not to fail because the archive ends before the last record does.
    pub fn drain(&mut self, go: &dyn Fn() -> bool) {
        while !self.eof && go() {
            (self.at, self.end) = (0, 0);
            if self.more().is_err() {
                return;
            }
        }
    }
}

fn too_many_pieces() -> Fail {
    Fail::Large(format!(
        "A file with holes in the archive: more than {MAP_LIMIT} pieces are not read"
    ))
}

/// Whether the pieces follow each other inside the file, and all their data is there.
fn fits(map: &[Piece], size: u64, data: u64) -> bool {
    let (mut at, mut sum) = (0u64, 0u64);
    for p in map {
        let Some(end) = p.offset.checked_add(p.len) else {
            return false;
        };
        if p.offset < at || end > size {
            return false;
        }
        at = end;
        sum += p.len;
    }
    sum <= data && size <= i64::MAX as u64
}

fn decimal(b: &[u8]) -> Option<u64> {
    if b.is_empty() {
        return None;
    }
    b.iter().try_fold(0u64, |n, c| {
        c.is_ascii_digit().then_some(())?;
        n.checked_mul(10)?.checked_add(u64::from(c - b'0'))
    })
}

fn size(b: &[u8]) -> Option<u64> {
    decimal(b).filter(|n| *n <= i64::MAX as u64)
}

fn signed(b: &[u8]) -> Option<i64> {
    match b.strip_prefix(b"-") {
        Some(b) => decimal(b).and_then(|n| i64::try_from(n).ok()).map(|n| -n),
        None => decimal(b).and_then(|n| i64::try_from(n).ok()),
    }
}

/// `1577836800.123456789`, also negative. Digits past the nanoseconds are cut off, downwards.
fn stamp(b: &[u8]) -> Option<Stamp> {
    let (whole, part) = match memchr::memchr(b'.', b) {
        Some(i) => (&b[..i], &b[i + 1..]),
        None => (b, &b[..0]),
    };
    let negative = whole.first() == Some(&b'-');
    let secs = signed(whole)?;
    if !part.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut nanos = 0;
    for i in 0..9 {
        nanos = nanos * 10 + u32::from(part.get(i).map_or(0, |d| d - b'0'));
    }
    let more = part.iter().skip(9).any(|d| *d != b'0');
    if !negative || (nanos == 0 && !more) {
        return Some(Stamp { secs, nanos });
    }
    let up = nanos + u32::from(more);
    Some(if up == 0 {
        Stamp { secs, nanos: 0 }
    } else {
        Stamp {
            secs: secs.checked_sub(1)?,
            nanos: 1_000_000_000 - up,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(name: &str, typ: u8, size: u64) -> Vec<u8> {
        let mut h = Header::new_ustar();
        h.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        h.as_old_mut().linkflag = [typ];
        assert!(header::put(size as i64, true, &mut h.as_old_mut().size));
        header::seal(&mut h);
        h.as_bytes().to_vec()
    }

    fn padded(b: &[u8]) -> Vec<u8> {
        let mut v = b.to_vec();
        v.resize(v.len().next_multiple_of(512), 0);
        v
    }

    fn record(k: &str, v: &str) -> Vec<u8> {
        let mut n = k.len() + v.len() + 3;
        while n != k.len() + v.len() + 3 + n.to_string().len() {
            n = k.len() + v.len() + 3 + n.to_string().len();
        }
        format!("{n} {k}={v}\n").into_bytes()
    }

    fn pax(records: &[(&str, &str)]) -> Vec<u8> {
        let b: Vec<u8> = records.iter().flat_map(|(k, v)| record(k, v)).collect();
        [head("x", flag::PAX, b.len() as u64), padded(&b)].concat()
    }

    /// The names, sizes and data of all members, and the remarks.
    type Found = (Vec<(String, u64, Vec<u8>)>, Vec<String>, Result<(), Fail>);

    fn read(archive: &[u8]) -> Found {
        let mut src = archive;
        let mut r = Reader::new(&mut src);
        let mut v = Vec::new();
        let end = loop {
            match r.next_member() {
                Ok(None) => break Ok(()),
                Err(e) => break Err(e),
                Ok(Some(m)) => {
                    let mut data = Vec::new();
                    let mut b = [0; 100];
                    while let Ok(n @ 1..) = r.data(&mut b) {
                        data.extend_from_slice(&b[..n]);
                    }
                    v.push((String::from_utf8(m.name).unwrap(), m.size, data));
                }
            }
        };
        let notes = r.notes.iter().map(|n| n.text.clone()).collect();
        (v, notes, end)
    }

    #[test]
    fn a_pax_size_wins_over_the_header_s() {
        // CVE-2025-62518: with the header's size, 0, the archive inside would be read
        let inner = [head("hidden", flag::FILE, 0), vec![0; 1024]].concat();
        let a = [
            pax(&[("size", &inner.len().to_string())]),
            head("outer", flag::FILE, 0),
            inner.clone(),
            head("after", flag::FILE, 0),
            vec![0; 1024],
        ]
        .concat();
        let (v, notes, end) = read(&a);
        assert!(end.is_ok() && notes.is_empty(), "{notes:?}");
        let names: Vec<&str> = v.iter().map(|m| m.0.as_str()).collect();
        assert_eq!(names, ["outer", "after"]);
        assert_eq!(v[0].2, inner);
    }

    #[test]
    fn claims_of_size_cost_nothing() {
        for t in [
            flag::LONG_NAME,
            flag::LONG_LINK,
            flag::PAX,
            flag::PAX_GLOBAL,
        ] {
            let (_, _, end) = read(&head("x", t, 1 << 50));
            assert!(matches!(end, Err(Fail::Large(_))));
            let (_, _, end) = read(&head("x", t, 1 << 19));
            assert!(matches!(end, Err(Fail::Ends)));
        }
        let (v, _, end) = read(&head("x", flag::FILE, i64::MAX as u64));
        assert_eq!(v[0].1, i64::MAX as u64);
        assert!(matches!(end, Err(Fail::Ends)));
        let many = [
            pax(&[("GNU.sparse.major", "1"), ("GNU.sparse.realsize", "9")]),
            head("x", flag::FILE, 512),
            padded(b"99999999999\n"),
        ]
        .concat();
        let (_, notes, _) = read(&many);
        assert_eq!(notes[0], "x: malformed sparse archive member");
    }

    /// What a global header says is copied for every member: it stays small, whatever it is.
    #[test]
    fn a_global_header_costs_each_member_little() {
        let long = "x".repeat(8 << 20);
        let map = "0,1,".repeat(1 << 20) + "0,1";
        for (key, value) in [
            ("uname", &long),
            ("gname", &long),
            ("path", &long),
            ("linkpath", &long),
            ("GNU.sparse.name", &long),
            ("GNU.sparse.map", &map),
        ] {
            let b = pax(&[("GNU.sparse.numblocks", "1048576"), (key, value)]);
            let size = record("GNU.sparse.numblocks", "1048576").len() + record(key, value).len();
            let mut a = head("g", flag::PAX_GLOBAL, size as u64);
            a.extend(&b[b.len() - size.next_multiple_of(BLOCK)..]);
            a.extend(head("f", flag::FILE, 0));
            a.extend([0; 1024]);
            let mut src = &a[..];
            let mut r = Reader::new(&mut src);
            let m = r.next_member().unwrap().unwrap();
            assert_eq!(m.name, b"f", "{key}");
            let g = &r.global;
            let texts = [&g.path, &g.link, &g.uname, &g.gname, &g.sparse_name];
            let kept: usize = texts.iter().map(|t| t.as_ref().map_or(0, Vec::len)).sum();
            assert!(
                kept <= 5 * GLOBAL_TEXT_LIMIT && g.map.capacity() == 0,
                "{key}"
            );
            assert_eq!(r.notes.len(), 1, "{key}: {:?}", r.notes);
        }
    }

    #[test]
    fn a_broken_header_is_told_about_only_so_often() {
        let b = "5 a=\n".repeat(100_000);
        let mut src = &b""[..];
        let mut r = Reader::new(&mut src);
        r.records(b.as_bytes(), &mut Pax::default(), true);
        assert_eq!(r.notes.len(), NOTE_LIMIT + 1);
    }

    #[test]
    fn maps_that_lie_are_refused() {
        for (map, size, data, good) in [
            (&[(0, 2), (4, 2)][..], 6, 4, true),
            (&[(0, 2), (6, 0)], 6, 2, true),
            (&[(4, 2), (0, 2)], 6, 4, false),
            (&[(0, 2), (1, 2)], 6, 4, false),
            (&[(0, 7)], 6, 7, false),
            (&[(0, 4)], 6, 3, false),
            (&[(u64::MAX, 2)], 6, 4, false),
        ] {
            let m: Vec<Piece> = map
                .iter()
                .map(|&(offset, len)| Piece { offset, len })
                .collect();
            assert_eq!(fits(&m, size, data), good, "{map:?}");
        }
    }

    #[test]
    fn records_that_are_broken() {
        for (b, want) in [
            (&b"x"[..], "missing length"),
            (b"99 a=b\n", "length 99 is out of range"),
            (b"7a=bcd\n", "missing blank after length"),
            (b"6 abc\n", "missing equal sign"),
            (b"6 a=bc", "missing newline"),
            (b"2 a=b\n", "missing equal sign"),
            (b"0 a=b\n", "missing equal sign"),
            (b"14 size=12x45\n", "invalid size=12x45"),
        ] {
            let a = [
                head("x", flag::PAX, b.len() as u64),
                padded(b),
                head("f", flag::FILE, 0),
                vec![0; 1024],
            ]
            .concat();
            let (v, notes, end) = read(&a);
            assert!(end.is_ok());
            assert_eq!(v.len(), 1);
            assert!(notes[0].contains(want), "{notes:?} {want}");
        }
    }

    #[test]
    fn a_value_may_have_newlines() {
        let a = [
            pax(&[("path", "a\n9 path=b")]),
            head("f", flag::FILE, 0),
            vec![0; 1024],
        ]
        .concat();
        assert_eq!(read(&a).0[0].0, "a\n9 path=b");
    }

    #[test]
    fn times() {
        for (t, want) in [
            ("5", Some((5, 0))),
            ("5.25", Some((5, 250_000_000))),
            ("-1", Some((-1, 0))),
            ("-1.25", Some((-2, 750_000_000))),
            ("1.1234567899", Some((1, 123_456_789))),
            ("x", None),
            ("1.x", None),
        ] {
            let got = stamp(t.as_bytes()).map(|s| (s.secs, s.nanos));
            assert_eq!(got, want, "{t}");
        }
    }

    #[test]
    fn no_archive_and_cut_ones() {
        assert_eq!(read(b"").1, ["This does not look like a tar archive"]);
        assert_eq!(
            read(&[b'x'; 2048]).1[..2],
            [
                "This does not look like a tar archive",
                "Skipping to next header"
            ]
        );
        assert_eq!(read(&[0; 512]).1, ["A lone zero block at 1"]);
        let f = head("f", flag::FILE, 3);
        let (v, _, end) = read(&f);
        assert_eq!(v.len(), 1);
        assert!(matches!(end, Err(Fail::Ends)));
        // good data after a broken header is found
        let a = [vec![b'x'; 512], head("f", flag::FILE, 0), vec![0; 1024]].concat();
        assert_eq!(read(&a).0.len(), 1);
    }
}
