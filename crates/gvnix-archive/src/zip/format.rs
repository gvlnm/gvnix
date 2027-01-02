//! The zip format (PKWARE's APPNOTE 6.3.10): the index at the end, the header before each
//! member, and the additional fields.
//!
//! An archive is not trusted. The index decides what the members are; a header that says
//! something else is an error, since two programs could see two different archives in it.
//! Nothing is taken into memory because the archive says so: the index has to be in the file.

use crate::tar::header::Stamp;
use gvnix_applet_api::gnu::{CivilTime, Timestamp, Tz, format_gnu_time_ts};
use std::borrow::Cow;
use std::io::{self, Read, Seek, SeekFrom};

pub const LOCAL: u32 = 0x0403_4b50;
pub const CENTRAL: u32 = 0x0201_4b50;
pub const END: u32 = 0x0605_4b50;
pub const END64: u32 = 0x0606_4b50;
pub const LOCATOR: u32 = 0x0706_4b50;
pub const DESCRIPTOR: u32 = 0x0807_4b50;

/// A size or an offset that stands in the field for more than 4 GiB.
pub const FULL: u32 = u32::MAX;

/// The largest index: it is held in memory. 1 GiB are about ten million members.
pub const INDEX_LIMIT: u64 = 1 << 30;

pub const ENCRYPTED: u16 = 1;
/// The sizes come after the data.
pub const STREAMED: u16 = 8;
/// The index itself is encrypted.
const MASKED: u16 = 1 << 13;
pub const UTF8: u16 = 1 << 11;

pub mod extra {
    pub const ZIP64: u16 = 0x0001;
    pub const NTFS: u16 = 0x000a;
    /// Times in UTC.
    pub const TIMES: u16 = 0x5455;
    pub const UNICODE_PATH: u16 = 0x7075;
    /// Owner and group.
    pub const OWNER: u16 = 0x7875;
}

pub trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

/// Why an archive cannot be read.
#[derive(Debug)]
pub enum Bad {
    /// There is no end record.
    NotZip,
    /// One part of several.
    Split,
    Large(String),
    Damaged(String),
    Read(io::Error),
}

impl From<io::Error> for Bad {
    fn from(e: io::Error) -> Bad {
        match e.kind() {
            io::ErrorKind::UnexpectedEof => Bad::Damaged("the archive ends too early".into()),
            _ => Bad::Read(e),
        }
    }
}

fn damaged<T>(s: impl Into<String>) -> Result<T, Bad> {
    Err(Bad::Damaged(s.into()))
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    match b.get(i..i + 2) {
        Some(&[a, b]) => u16::from_le_bytes([a, b]),
        _ => 0,
    }
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from(u16_at(b, i)) | u32::from(u16_at(b, i + 2)) << 16
}

fn u64_at(b: &[u8], i: usize) -> u64 {
    u64::from(u32_at(b, i)) | u64::from(u32_at(b, i + 4)) << 32
}

/// How the data of a member is packed, of those that are unpacked here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Stored,
    Deflate,
    Bzip2,
    Lzma,
    Zstd,
    Xz,
}

impl Method {
    pub fn of(n: u16) -> Option<Method> {
        Some(match n {
            0 => Method::Stored,
            8 => Method::Deflate,
            12 => Method::Bzip2,
            14 => Method::Lzma,
            93 => Method::Zstd,
            95 => Method::Xz,
            _ => return None,
        })
    }

    pub fn number(self) -> u16 {
        match self {
            Method::Stored => 0,
            Method::Deflate => 8,
            Method::Bzip2 => 12,
            Method::Lzma => 14,
            Method::Zstd => 93,
            Method::Xz => 95,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Method::Stored => "stored",
            Method::Deflate => "deflate",
            Method::Bzip2 => "bzip2",
            Method::Lzma => "lzma",
            Method::Zstd => "zstd",
            Method::Xz => "xz",
        }
    }

    /// The version of the format that a reader has to know.
    pub fn needs(self) -> u16 {
        match self {
            Method::Stored => 10,
            Method::Deflate => 20,
            Method::Bzip2 => 46,
            _ => 63,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    Symlink,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::File => "file",
            Kind::Dir => "dir",
            Kind::Symlink => "symlink",
        }
    }
}

/// The additional fields of a record. What is cut short at the end is left out.
#[derive(Clone, Debug)]
pub struct Extras<'a>(pub &'a [u8]);

impl<'a> Iterator for Extras<'a> {
    type Item = (u16, &'a [u8]);

    fn next(&mut self) -> Option<(u16, &'a [u8])> {
        let (id, n) = (u16_at(self.0, 0), usize::from(u16_at(self.0, 2)));
        let data = self.0.get(4..4 + n)?;
        self.0 = &self.0[4 + n..];
        Some((id, data))
    }
}

fn find(extra: &[u8], id: u16) -> Option<&[u8]> {
    Extras(extra).find(|(i, _)| *i == id).map(|(_, d)| d)
}

/// The additional fields without those with the numbers `ids`.
pub fn without(extra: &[u8], ids: &[u16]) -> Vec<u8> {
    let mut v = Vec::new();
    for (id, d) in Extras(extra).filter(|(i, _)| !ids.contains(i)) {
        field(&mut v, id, d);
    }
    v
}

pub fn field(v: &mut Vec<u8>, id: u16, data: &[u8]) {
    v.extend_from_slice(&id.to_le_bytes());
    v.extend_from_slice(&(data.len() as u16).to_le_bytes());
    v.extend_from_slice(data);
}

/// What the additional fields of a record say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub mtime: Option<Stamp>,
    pub owner: Option<(u32, u32)>,
}

impl About {
    pub fn of(extra: &[u8]) -> About {
        let mut a = About::default();
        for (id, d) in Extras(extra) {
            match id {
                extra::TIMES if d.len() >= 5 && d[0] & 1 != 0 => {
                    a.mtime = Some(Stamp {
                        secs: i64::from(u32_at(d, 1) as i32),
                        nanos: 0,
                    });
                }
                extra::NTFS if a.mtime.is_none() => a.mtime = ntfs(d),
                extra::OWNER if d.first() == Some(&1) => a.owner = owner(&d[1..]),
                _ => {}
            }
        }
        a
    }

    fn or(self, o: About) -> About {
        About {
            mtime: self.mtime.or(o.mtime),
            owner: self.owner.or(o.owner),
        }
    }
}

/// Windows' time: units of 100 ns since 1601.
fn ntfs(d: &[u8]) -> Option<Stamp> {
    let t = find(d.get(4..)?, 1).filter(|t| t.len() >= 8)?;
    let n = u64_at(t, 0);
    (n != 0).then(|| Stamp {
        secs: (n / 10_000_000) as i64 - 11_644_473_600,
        nanos: (n % 10_000_000) as u32 * 100,
    })
}

fn owner(d: &[u8]) -> Option<(u32, u32)> {
    let number = |at: usize| {
        let n = usize::from(*d.get(at)?);
        let b = d.get(at + 1..at + 1 + n)?;
        // more than four bytes only with zeros: there is no such number here
        b.iter().skip(4).all(|b| *b == 0).then_some(())?;
        let v = (b.iter().take(4).rev()).fold(0, |v, b| v << 8 | u32::from(*b));
        Some((v, at + 1 + n))
    };
    let (uid, at) = number(0)?;
    Some((uid, number(at)?.0))
}

/// The date and time of MS-DOS, in the time zone of whoever packed it.
pub fn dos_time(t: u32) -> Option<CivilTime> {
    let bits = |at: u32, n: u32| i64::from(t >> at & ((1 << n) - 1));
    let c = CivilTime {
        year: 1980 + bits(25, 7),
        month: bits(21, 4),
        day: bits(16, 5),
        hour: bits(11, 5),
        minute: bits(5, 6),
        second: 2 * bits(0, 5),
    };
    let fits = (1..=12).contains(&c.month) && c.day > 0 && c.hour < 24 && c.minute < 60;
    fits.then_some(c)
}

fn civil(secs: i64, tz: Tz) -> CivilTime {
    let t = Timestamp { secs, nanos: 0 };
    let text = format_gnu_time_ts("%Y %m %d %H %M %S", t, tz);
    let mut n = text.split(' ').map(|n| n.parse().unwrap_or(0));
    let mut next = || n.next().unwrap_or(0);
    CivilTime {
        year: next(),
        month: next(),
        day: next(),
        hour: next(),
        minute: next(),
        second: next(),
    }
}

/// The other way; the seconds are rounded up, as in Info-ZIP. What does not fit is the
/// earliest or the latest time there is.
pub fn to_dos(secs: i64, tz: Tz) -> u32 {
    let c = civil(secs.saturating_add(secs & 1), tz);
    if c.year < 1980 {
        return 1 << 21 | 1 << 16;
    }
    if c.year > 2107 {
        return u32::MAX >> 7 << 25 | 12 << 21 | 31 << 16 | 23 << 11 | 59 << 5 | 29;
    }
    (((c.year - 1980) << 25)
        | c.month << 21
        | c.day << 16
        | c.hour << 11
        | c.minute << 5
        | (c.second.min(59) / 2)) as u32
}

/// A member as the index has it.
#[derive(Clone, Debug)]
pub struct Entry<'a> {
    /// The whole record.
    pub raw: &'a [u8],
    /// The program that made it: version, and system in the upper byte.
    pub made: u16,
    pub flags: u16,
    pub method: u16,
    pub dos: u32,
    pub crc: u32,
    pub packed: u64,
    pub size: u64,
    pub inner: u16,
    pub outer: u32,
    /// Where its header starts in the file.
    pub offset: u64,
    /// The name as stored.
    pub name: &'a [u8],
    pub extra: &'a [u8],
    pub comment: &'a [u8],
}

/// The size of a record in the index without its texts.
const RECORD: usize = 46;

impl<'a> Entry<'a> {
    /// Reads the record at the start of `b`. `base`: what the offsets are counted from.
    fn read(b: &'a [u8], base: u64) -> Result<Entry<'a>, String> {
        if b.len() < RECORD || u32_at(b, 0) != CENTRAL {
            return Err("there is no record".into());
        }
        let (n, x, c) = (
            usize::from(u16_at(b, 28)),
            usize::from(u16_at(b, 30)),
            usize::from(u16_at(b, 32)),
        );
        let raw = b
            .get(..RECORD + n + x + c)
            .ok_or("a record is longer than the index")?;
        let extra = &raw[RECORD + n..RECORD + n + x];
        let mut e = Entry {
            raw,
            made: u16_at(b, 4),
            flags: u16_at(b, 8),
            method: u16_at(b, 10),
            dos: u32_at(b, 12),
            crc: u32_at(b, 16),
            packed: u32_at(b, 20).into(),
            size: u32_at(b, 24).into(),
            inner: u16_at(b, 36),
            outer: u32_at(b, 38),
            offset: u32_at(b, 42).into(),
            name: &raw[RECORD..RECORD + n],
            extra,
            comment: &raw[RECORD + n + x..],
        };
        let full = u64::from(FULL);
        let mut large = find(extra, extra::ZIP64).unwrap_or(&[]);
        for v in [&mut e.size, &mut e.packed, &mut e.offset] {
            if *v == full {
                // without the field it may be just this number
                if large.len() >= 8 {
                    *v = u64_at(large, 0);
                    large = &large[8..];
                }
            }
        }
        e.offset = e
            .offset
            .checked_add(base)
            .ok_or("an offset is out of range")?;
        Ok(e)
    }

    /// Whether the mode is that of a Unix system.
    fn unix(&self) -> bool {
        matches!(self.made >> 8, 2 | 3 | 5 | 16 | 19) && self.outer >> 16 != 0
    }

    /// From MS-DOS or Windows.
    fn dos_made(&self) -> bool {
        matches!(self.made >> 8, 0 | 6 | 10 | 11 | 14)
    }

    pub fn kind(&self) -> Kind {
        if self.path().ends_with(b"/") {
            Kind::Dir
        } else if self.unix() && self.outer >> 28 == 0o12 {
            Kind::Symlink
        } else {
            Kind::File
        }
    }

    /// Its permissions; with the bits for the type of file, if `all`.
    pub fn mode(&self, all: bool) -> u32 {
        if self.unix() {
            return self.outer >> 16 & if all { 0o177_777 } else { 0o7777 };
        }
        let write = if self.outer & 1 == 0 { 0o222 } else { 0 };
        let dir = self.kind() == Kind::Dir || self.outer & 0x10 != 0;
        let kind = match dir {
            _ if !all => 0,
            true => 0o040_000,
            false => 0o100_000,
        };
        0o444 | write | kind | if dir { 0o111 } else { 0 }
    }

    /// Its name, in UTF-8 if the archive says what it is. The same for lists, patterns and
    /// unpacking.
    pub fn path(&self) -> Cow<'a, [u8]> {
        // Info-ZIP's zip writes `#U20ac` for what the plain name cannot hold
        if self.flags & UTF8 == 0
            && let Some(d) = find(self.extra, extra::UNICODE_PATH)
            && d.len() > 5
            && d[0] == 1
            && u32_at(d, 1) == crc(self.name)
            && std::str::from_utf8(&d[5..]).is_ok()
        {
            return slashes(self, Cow::Borrowed(&d[5..]));
        }
        let plain = self.flags & UTF8 != 0 || std::str::from_utf8(self.name).is_ok();
        slashes(
            self,
            if plain || !self.dos_made() {
                Cow::Borrowed(self.name)
            } else {
                Cow::Owned(super::text::cp437(self.name))
            },
        )
    }

    pub fn about(&self) -> About {
        About::of(self.extra)
    }

    /// The modification time; `tz` is for archives that do not store it in UTC.
    pub fn mtime(&self, tz: Tz) -> Option<Stamp> {
        self.about().mtime.or_else(|| {
            Some(Stamp {
                secs: tz.local_to_utc(dos_time(self.dos)?, None)?,
                nanos: 0,
            })
        })
    }

    pub fn encrypted(&self) -> bool {
        self.flags & ENCRYPTED != 0 || self.method == 99
    }

    /// The record for a copy of the member at `offset`.
    pub fn moved(&self, offset: u64) -> Vec<u8> {
        let mut extra = without(self.extra, &[extra::ZIP64]);
        let mut large = Vec::new();
        let mut small = |v: u64| match u32::try_from(v) {
            Ok(n) if n != FULL => n,
            _ => {
                large.extend_from_slice(&v.to_le_bytes());
                FULL
            }
        };
        // in the order of the field
        let size = small(self.size);
        let packed = small(self.packed);
        let at = small(offset);
        if !large.is_empty() {
            let mut first = Vec::new();
            field(&mut first, extra::ZIP64, &large);
            first.extend_from_slice(&extra);
            extra = first;
        }
        let mut v = self.raw[..RECORD].to_vec();
        v[20..24].copy_from_slice(&packed.to_le_bytes());
        v[24..28].copy_from_slice(&size.to_le_bytes());
        v[30..32].copy_from_slice(&(extra.len() as u16).to_le_bytes());
        v[42..46].copy_from_slice(&at.to_le_bytes());
        v.extend_from_slice(self.name);
        v.extend_from_slice(&extra);
        v.extend_from_slice(self.comment);
        v
    }
}

/// Programs on Windows that store `a\b`, which the format forbids.
fn slashes<'a>(e: &Entry<'_>, n: Cow<'a, [u8]>) -> Cow<'a, [u8]> {
    let wrong = e.dos_made() && n.contains(&b'\\') && !n.contains(&b'/');
    if !wrong {
        return n;
    }
    Cow::Owned(
        n.iter()
            .map(|b| if *b == b'\\' { b'/' } else { *b })
            .collect(),
    )
}

pub fn crc(b: &[u8]) -> u32 {
    let mut c = flate2::Crc::new();
    c.update(b);
    c.sum()
}

/// The index of an archive.
#[derive(Debug)]
pub struct Index {
    raw: Vec<u8>,
    /// Where the records start in `raw`.
    at: Vec<usize>,
    /// Where the members start in the file, in order.
    starts: Vec<u64>,
    pub comment: Vec<u8>,
    /// Bytes before the archive, in the same file.
    pub before: u64,
    /// Where the index starts in the file.
    pub start: u64,
    /// The size of the file.
    pub len: u64,
    /// Members that lie in each other: a bomb, or two archives in one.
    pub overlaps: bool,
}

/// What the end record says.
struct End {
    entries: u64,
    size: u64,
    offset: u64,
    /// Where the index ends.
    at: u64,
}

impl Index {
    pub fn read(r: &mut dyn ReadSeek) -> Result<Index, Bad> {
        let len = r.seek(SeekFrom::End(0))?;
        let mut tail = vec![0; len.min(22 + 65_535) as usize];
        let from = len - tail.len() as u64;
        r.seek(SeekFrom::Start(from))?;
        r.read_exact(&mut tail)?;
        // The comment reaches to the end of the file. If no record says so, there is something
        // behind the archive.
        let ends = |i: &usize| {
            let n = 22 + usize::from(u16_at(&tail, i + 20));
            i + n <= tail.len()
        };
        let exact = |i: &usize| i + 22 + usize::from(u16_at(&tail, i + 20)) == tail.len();
        let sig = END.to_le_bytes();
        let all: Vec<usize> = memchr::memmem::rfind_iter(&tail, &sig[..])
            .filter(|i| i + 22 <= tail.len())
            .collect();
        let Some(i) = all
            .iter()
            .find(|i| exact(i))
            .or_else(|| all.iter().find(|i| ends(i)))
            .copied()
        else {
            return Err(Bad::NotZip);
        };
        let e = &tail[i..];
        let comment = e[22..22 + usize::from(u16_at(e, 20))].to_vec();
        let end_at = from + i as u64;
        let small = End {
            entries: u16_at(e, 10).into(),
            size: u32_at(e, 12).into(),
            offset: u32_at(e, 16).into(),
            at: end_at,
        };
        let parts = [u16_at(e, 4), u16_at(e, 6)];
        let end = match Self::large(r, &small, end_at)? {
            Some(l) => l,
            None if parts != [0, 0] || u16_at(e, 8) != u16_at(e, 10) => return Err(Bad::Split),
            None => small,
        };
        let start = end
            .at
            .checked_sub(end.size)
            .ok_or_else(|| Bad::Damaged("the index is larger than the file".into()))?;
        if end.size > INDEX_LIMIT {
            return Err(Bad::Large(format!(
                "its index has {} bytes, and gvnix reads up to {INDEX_LIMIT}",
                end.size
            )));
        }
        let before = match start.checked_sub(end.offset) {
            Some(n) => n,
            None => {
                return damaged(format!(
                    "missing {} bytes before the index",
                    end.offset - start
                ));
            }
        };
        let mut raw = vec![0; end.size as usize];
        r.seek(SeekFrom::Start(start))?;
        r.read_exact(&mut raw)?;
        let mut x = Index {
            raw,
            at: Vec::new(),
            starts: Vec::new(),
            comment,
            before,
            start,
            len,
            overlaps: false,
        };
        x.members(end.entries)?;
        Ok(x)
    }

    /// The end record of archives with more than 65535 members or 4 GiB.
    fn large(r: &mut dyn ReadSeek, small: &End, end_at: u64) -> Result<Option<End>, Bad> {
        let Some(at) = end_at.checked_sub(20) else {
            return Ok(None);
        };
        let mut l = [0; 20];
        r.seek(SeekFrom::Start(at))?;
        r.read_exact(&mut l)?;
        if u32_at(&l, 0) != LOCATOR {
            return Ok(None);
        }
        // where it says, or right before, when there is something in front of the archive
        for p in [Some(u64_at(&l, 8)), at.checked_sub(56)]
            .into_iter()
            .flatten()
        {
            if p.checked_add(56).is_none_or(|e| e > at) {
                continue;
            }
            let mut b = [0; 56];
            r.seek(SeekFrom::Start(p))?;
            r.read_exact(&mut b)?;
            if u32_at(&b, 0) != END64 {
                continue;
            }
            if u32_at(&b, 16) != 0 || u32_at(&b, 20) != 0 || u64_at(&b, 24) != u64_at(&b, 32) {
                return Err(Bad::Split);
            }
            let e = End {
                entries: u64_at(&b, 32),
                size: u64_at(&b, 40),
                offset: u64_at(&b, 48),
                at: p,
            };
            // a field of the small record that is not full has to say the same
            let same = |s: u64, l: u64, full: u64| s == full || s == l;
            if !same(small.entries, e.entries, 0xffff)
                || !same(small.size, e.size, FULL.into())
                || !same(small.offset, e.offset, FULL.into())
            {
                return damaged("its two end records say different things");
            }
            return Ok(Some(e));
        }
        damaged("the large end record is not where it should be")
    }

    fn members(&mut self, count: u64) -> Result<(), Bad> {
        let mut spans = Vec::new();
        let mut at = 0;
        while at < self.raw.len() {
            // a signature of the index, which nobody checks
            if u32_at(&self.raw, at) == 0x0505_4b50 && !self.at.is_empty() {
                break;
            }
            let n = self.at.len() + 1;
            let e = Entry::read(&self.raw[at..], self.before)
                .map_err(|t| Bad::Damaged(format!("the index is damaged at member {n}: {t}")))?;
            if e.flags & MASKED != 0 {
                return Err(Bad::Large("its index is encrypted".into()));
            }
            // at least: a header, and the name once more
            let least = 30 + e.name.len() as u64;
            let end = e
                .offset
                .checked_add(least)
                .and_then(|n| n.checked_add(e.packed))
                .filter(|n| *n <= self.start);
            let Some(end) = end else {
                return damaged(format!("member {n} lies outside of the archive"));
            };
            spans.push((e.offset, end));
            self.at.push(at);
            at += e.raw.len();
        }
        // the small record counts modulo 65536 in archives of some programs
        if count != self.at.len() as u64 && count != self.at.len() as u64 % 65_536 {
            return damaged(format!(
                "its end record counts {count} members, its index {}",
                self.at.len()
            ));
        }
        spans.sort_unstable();
        self.overlaps = spans.windows(2).any(|w| w[1].0 < w[0].1);
        self.starts = spans.into_iter().map(|s| s.0).collect();
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.at.len()
    }

    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    pub fn get(&self, i: usize) -> Entry<'_> {
        // it was read before
        Entry::read(&self.raw[self.at[i]..], self.before).unwrap_or_else(|_| unreachable!())
    }

    pub fn iter(&self) -> impl Iterator<Item = Entry<'_>> {
        (0..self.len()).map(|i| self.get(i))
    }

    /// Where the member at `offset` has to end.
    fn limit(&self, offset: u64) -> u64 {
        let i = self.starts.partition_point(|s| *s <= offset);
        self.starts.get(i).copied().unwrap_or(self.start)
    }

    /// Reads the header before the data of `e`, and compares it.
    pub fn header(&self, r: &mut dyn ReadSeek, e: &Entry<'_>) -> Result<Header, String> {
        let io = |e: io::Error| format!("cannot read its header: {e}");
        let mut b = [0; 30];
        r.seek(SeekFrom::Start(e.offset)).map_err(io)?;
        r.read_exact(&mut b).map_err(io)?;
        if u32_at(&b, 0) != LOCAL {
            return Err("there is no header where the index says".into());
        }
        let (n, x) = (usize::from(u16_at(&b, 26)), usize::from(u16_at(&b, 28)));
        let mut rest = vec![0; n + x];
        r.read_exact(&mut rest).map_err(io)?;
        let data = e.offset + 30 + rest.len() as u64;
        if data + e.packed > self.limit(e.offset) {
            return Err("it reaches into the next member".into());
        }
        let (flags, method) = (u16_at(&b, 6), u16_at(&b, 8));
        if method != e.method {
            return Err("its header and the index name different methods".into());
        }
        if (flags ^ e.flags) & ENCRYPTED != 0 {
            return Err("only one of its header and the index says it is encrypted".into());
        }
        let (crc, mut packed, mut size) = (
            u32_at(&b, 14),
            u64::from(u32_at(&b, 18)),
            u64::from(u32_at(&b, 22)),
        );
        let large = find(&rest[n..], extra::ZIP64).map(<[u8]>::to_vec);
        if let Some(l) = large.as_ref().filter(|l| l.len() >= 16) {
            if size == u64::from(FULL) {
                size = u64_at(l, 0);
            }
            if packed == u64::from(FULL) {
                packed = u64_at(l, 8);
            }
        }
        // zeros: they come after the data, or were left out
        let same = |h: u64, i: u64| h == i || h == 0 || (h == u64::from(FULL) && large.is_none());
        if !same(size, e.size) || !same(packed, e.packed) || !same(crc.into(), e.crc.into()) {
            return Err("its header and the index say different sizes or checksums".into());
        }
        Ok(Header {
            fixed: b,
            about: About::of(&rest[n..]),
            name: rest[..n].to_vec(),
            extra: rest[n..].to_vec(),
            data,
            large: large.is_some(),
        })
    }
}

/// The header before the data of a member.
#[derive(Debug)]
pub struct Header {
    pub fixed: [u8; 30],
    pub about: About,
    pub name: Vec<u8>,
    pub extra: Vec<u8>,
    /// Where the data starts in the file.
    pub data: u64,
    /// Its sizes have eight bytes.
    pub large: bool,
}

impl Header {
    /// What the index says about `e`, and what only the header does.
    pub fn about(&self, e: &Entry<'_>) -> About {
        e.about().or(self.about)
    }
}

/// A member to write.
#[derive(Clone, Debug)]
pub struct New {
    pub name: Vec<u8>,
    pub method: Method,
    /// Bits for the level, and [`STREAMED`].
    pub flags: u16,
    pub crc: u32,
    pub packed: u64,
    pub size: u64,
    pub mode: u32,
    pub text: bool,
    pub dos: u32,
    /// For both records.
    pub extra: Vec<u8>,
    /// The header has room for large sizes.
    pub large: bool,
}

impl New {
    fn flags(&self) -> u16 {
        let utf8 = !self.name.is_ascii() && std::str::from_utf8(&self.name).is_ok();
        self.flags | if utf8 { UTF8 } else { 0 }
    }

    /// The header before the data. With [`STREAMED`] the sizes are not known yet.
    pub fn header(&self) -> Vec<u8> {
        let later = self.flags & STREAMED != 0;
        let (crc, packed, size) = if later {
            (0, 0, 0)
        } else {
            (self.crc, self.packed, self.size)
        };
        let mut extra = Vec::new();
        let mut small = [packed as u32, size as u32];
        if self.large {
            let mut d = size.to_le_bytes().to_vec();
            d.extend_from_slice(&packed.to_le_bytes());
            field(&mut extra, extra::ZIP64, &d);
            small = [FULL; 2];
        }
        extra.extend_from_slice(&self.extra);
        let needs = self.method.needs().max(if self.large { 45 } else { 10 });
        let mut v = LOCAL.to_le_bytes().to_vec();
        for n in [needs, self.flags(), self.method.number()] {
            v.extend_from_slice(&n.to_le_bytes());
        }
        for n in [self.dos, crc, small[0], small[1]] {
            v.extend_from_slice(&n.to_le_bytes());
        }
        v.extend_from_slice(&(self.name.len() as u16).to_le_bytes());
        v.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        v.extend_from_slice(&self.name);
        v.extend_from_slice(&extra);
        v
    }

    /// The record after the data when it was [`STREAMED`].
    pub fn descriptor(&self) -> Vec<u8> {
        descriptor(self.crc, self.packed, self.size, self.large)
    }

    /// The record in the index, for a member at `offset`.
    pub fn record(&self, offset: u64) -> Vec<u8> {
        let mut raw = CENTRAL.to_le_bytes().to_vec();
        let made = 3 << 8 | 30;
        let needs = self.method.needs().max(if self.large { 45 } else { 10 });
        for n in [made, needs, self.flags(), self.method.number()] {
            raw.extend_from_slice(&n.to_le_bytes());
        }
        raw.extend_from_slice(&self.dos.to_le_bytes());
        raw.extend_from_slice(&self.crc.to_le_bytes());
        raw.extend_from_slice(&[0; 8]);
        raw.extend_from_slice(&(self.name.len() as u16).to_le_bytes());
        raw.extend_from_slice(&[0; 6]);
        raw.extend_from_slice(&u16::from(self.text).to_le_bytes());
        let dos = if self.name.ends_with(b"/") { 0x10 } else { 0 };
        raw.extend_from_slice(&(self.mode << 16 | dos).to_le_bytes());
        raw.extend_from_slice(&[0; 4]);
        Entry {
            raw: &raw,
            made,
            flags: self.flags(),
            method: self.method.number(),
            dos: self.dos,
            crc: self.crc,
            packed: self.packed,
            size: self.size,
            inner: 0,
            outer: self.mode << 16,
            offset,
            name: &self.name,
            extra: &self.extra,
            comment: &[],
        }
        .moved(offset)
    }
}

pub fn descriptor(crc: u32, packed: u64, size: u64, large: bool) -> Vec<u8> {
    let mut v = DESCRIPTOR.to_le_bytes().to_vec();
    v.extend_from_slice(&crc.to_le_bytes());
    for n in [packed, size] {
        let n = n.to_le_bytes();
        v.extend_from_slice(if large { &n } else { &n[..4] });
    }
    v
}

/// The end of an archive whose index has `size` bytes and starts at `start`.
pub fn end(entries: u64, start: u64, size: u64, comment: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    let small = |n: u64| u32::try_from(n).unwrap_or(FULL);
    let few = u16::try_from(entries).unwrap_or(u16::MAX);
    if few == u16::MAX || small(start) == FULL || small(size) == FULL {
        v.extend_from_slice(&END64.to_le_bytes());
        v.extend_from_slice(&44_u64.to_le_bytes());
        v.extend_from_slice(&(3_u16 << 8 | 30).to_le_bytes());
        v.extend_from_slice(&45_u16.to_le_bytes());
        v.extend_from_slice(&[0; 8]);
        for n in [entries, entries, size, start] {
            v.extend_from_slice(&n.to_le_bytes());
        }
        v.extend_from_slice(&LOCATOR.to_le_bytes());
        v.extend_from_slice(&[0; 4]);
        v.extend_from_slice(&(start + size).to_le_bytes());
        v.extend_from_slice(&1_u32.to_le_bytes());
    }
    v.extend_from_slice(&END.to_le_bytes());
    v.extend_from_slice(&[0; 4]);
    v.extend_from_slice(&few.to_le_bytes());
    v.extend_from_slice(&few.to_le_bytes());
    v.extend_from_slice(&small(size).to_le_bytes());
    v.extend_from_slice(&small(start).to_le_bytes());
    v.extend_from_slice(&(comment.len() as u16).to_le_bytes());
    v.extend_from_slice(comment);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(name: &str, size: u64) -> New {
        New {
            name: name.into(),
            method: Method::Stored,
            flags: 0,
            crc: 7,
            packed: size,
            size,
            mode: 0o100_644,
            text: true,
            dos: 1 << 21 | 1 << 16,
            extra: Vec::new(),
            large: false,
        }
    }

    /// An archive of members with data of zeros.
    fn archive(members: &[New]) -> Vec<u8> {
        let (mut v, mut index) = (Vec::new(), Vec::new());
        for m in members {
            let at = v.len() as u64;
            v.extend(m.header());
            v.resize(v.len() + m.packed as usize, 0);
            index.extend(m.record(at));
        }
        let at = v.len() as u64;
        v.extend(&index);
        v.extend(end(members.len() as u64, at, index.len() as u64, b"hi"));
        v
    }

    fn read(v: &[u8]) -> Result<Index, Bad> {
        Index::read(&mut io::Cursor::new(v))
    }

    fn text(r: Result<Index, Bad>) -> String {
        match r {
            Ok(_) => "fine".into(),
            Err(Bad::Damaged(s) | Bad::Large(s)) => s,
            Err(e) => format!("{e:?}"),
        }
    }

    #[test]
    fn written_and_read() {
        let v = archive(&[new("a", 3), new("d/", 0), new("\u{e4}", 1)]);
        let x = read(&v).unwrap();
        assert_eq!((x.len(), x.before, &x.comment[..]), (3, 0, &b"hi"[..]));
        assert!(!x.overlaps);
        let e = x.get(0);
        assert_eq!((e.size, e.crc, e.mode(false)), (3, 7, 0o644));
        assert_eq!(x.get(1).kind(), Kind::Dir);
        assert_eq!(x.get(2).flags & UTF8, UTF8);
        let h = x.header(&mut io::Cursor::new(&v), &e).unwrap();
        assert_eq!(h.data, 31);
        // something before and after it
        let mut w = b"#!/bin/sh\n".to_vec();
        w.extend(&v);
        assert_eq!(read(&w).unwrap().before, 10);
        w.extend(b"more");
        assert_eq!(read(&w).unwrap().len(), 3);
    }

    #[test]
    fn large_numbers() {
        let m = New {
            large: true,
            packed: 5 << 32,
            size: 6 << 32,
            ..new("a", 0)
        };
        let r = m.record(7 << 32);
        let e = Entry::read(&r, 1).unwrap();
        assert_eq!(
            (e.size, e.packed, e.offset),
            (6 << 32, 5 << 32, (7 << 32) + 1)
        );
        // only what does not fit is in the field
        let m = new("a", 9);
        let r = m.record(7 << 32);
        assert_eq!(
            Extras(Entry::read(&r, 0).unwrap().extra)
                .next()
                .unwrap()
                .1
                .len(),
            8
        );
        let back = Entry::read(&r, 0).unwrap().moved(5);
        assert_eq!(Entry::read(&back, 0).unwrap().extra, b"");
        let e = end(70_000, 1, 2, b"");
        assert_eq!(e.len(), 56 + 20 + 22);
    }

    #[test]
    fn many_members() {
        let all: Vec<New> = (0..65_537).map(|i| new(&i.to_string(), 0)).collect();
        let v = archive(&all);
        assert_eq!(read(&v).unwrap().len(), all.len());
        // two end records that disagree
        let mut w = v.clone();
        let n = w.len() - 2 - 22;
        w[n + 12] ^= 1;
        assert!(text(read(&w)).contains("different things"));
    }

    #[test]
    fn damage_is_told() {
        let v = archive(&[new("a", 3), new("b", 4)]);
        assert!(matches!(read(&v[..v.len() - 3]), Err(Bad::NotZip)));
        assert!(matches!(read(b""), Err(Bad::NotZip)));
        let x = read(&v).unwrap();
        let at = x.start as usize;
        for (i, b, want) in [
            (at, 0, "no record"),
            (at + 28, 200, "longer than the index"),
            (at + 42, 250, "outside"),
            (at + 20, 250, "outside"),
            (v.len() - 2 - 12, 9, "counts"),
            (v.len() - 2 - 6, 255, "missing"),
        ] {
            let mut w = v.clone();
            w[i] = b;
            if i == v.len() - 2 - 12 {
                w[i + 2 - 4] = 9;
            }
            assert!(text(read(&w)).contains(want), "{want}: {}", text(read(&w)));
        }
    }

    #[test]
    fn members_in_each_other() {
        let mut v = archive(&[new("a", 3), new("b", 40)]);
        let x = read(&v).unwrap();
        let second = x.start as usize + 47;
        // the second member starts inside of the first
        v[second + 42] = 5;
        assert!(read(&v).unwrap().overlaps);
        v[second + 42] = 0;
        assert!(read(&v).unwrap().overlaps);
    }

    #[test]
    fn headers_that_say_something_else() {
        let v = archive(&[new("a", 3), new("b", 4)]);
        let x = read(&v).unwrap();
        for (i, want) in [
            (0, "no header"),
            (6, "encrypted"),
            (8, "methods"),
            (14, "sizes or checksums"),
            (18, "sizes or checksums"),
            (22, "sizes or checksums"),
            (28, "next member"),
        ] {
            let mut w = v.clone();
            w[i] ^= 1;
            let r = x.header(&mut io::Cursor::new(&w), &x.get(0));
            assert!(r.as_ref().is_err_and(|e| e.contains(want)), "{want}: {r:?}");
        }
        // left out
        let mut w = v;
        w[14..26].fill(0);
        assert!(x.header(&mut io::Cursor::new(&w), &x.get(0)).is_ok());
    }

    #[test]
    fn additional_fields() {
        let mut v = Vec::new();
        field(&mut v, extra::TIMES, &[1, 255, 255, 255, 255]);
        field(&mut v, extra::OWNER, &[1, 4, 232, 3, 0, 0, 2, 1, 1]);
        v.extend([9, 9, 200, 0, 1]);
        let a = About::of(&v);
        assert_eq!(a.mtime.unwrap().secs, -1);
        assert_eq!(a.owner, Some((1000, 257)));
        assert_eq!(About::of(&without(&v, &[extra::OWNER])).owner, None);
        let mut t = vec![0; 4];
        field(&mut t, 1, &116_444_736_005_000_000_u64.to_le_bytes());
        let mut v = Vec::new();
        field(&mut v, extra::NTFS, &t);
        let t = About::of(&v).mtime.unwrap();
        assert_eq!((t.secs, t.nanos), (0, 500_000_000));
        assert_eq!(owner(&[5, 1, 0, 0, 0, 1, 0]), None);
    }

    #[test]
    fn names() {
        let n = New {
            extra: {
                let mut d = vec![1];
                d.extend(crc(b"\x81").to_le_bytes());
                d.extend("ü!".as_bytes());
                let mut v = Vec::new();
                field(&mut v, extra::UNICODE_PATH, &d);
                v
            },
            ..new("x", 0)
        };
        let mut r = n.record(0);
        r[46] = 0x81;
        assert_eq!(&*Entry::read(&r, 0).unwrap().path(), "ü!".as_bytes());
        // the field is for another name
        r[46] = 0x82;
        assert_eq!(&*Entry::read(&r, 0).unwrap().path(), b"\x82");
        // from MS-DOS
        r[5] = 0;
        assert_eq!(&*Entry::read(&r, 0).unwrap().path(), "é".as_bytes());
        let mut r = new("a\\b", 0).record(0);
        assert_eq!(&*Entry::read(&r, 0).unwrap().path(), b"a\\b");
        r[5] = 0;
        assert_eq!(&*Entry::read(&r, 0).unwrap().path(), b"a/b");
    }

    #[test]
    fn times() {
        let t = 1_709_528_767; // 2024-03-04 05:06:07
        let d = to_dos(t, Tz::utc());
        assert_eq!(
            Tz::utc().local_to_utc(dos_time(d).unwrap(), None),
            Some(t + 1)
        );
        assert_eq!(dos_time(0), None);
        assert_eq!(to_dos(0, Tz::utc()), 1 << 21 | 1 << 16);
        let last = dos_time(to_dos(1 << 40, Tz::utc())).unwrap();
        assert_eq!((last.year, last.month, last.second), (2107, 12, 58));
    }
}
