//! `-t`: a row for each member, and GNU's lines for them, which `-v` of the other modes
//! prints, too (`list.c`, `simple_print_header`).

use super::TarArgs;
use super::header::{Stamp, flag};
use super::names::{quoted, shown};
use super::reader::{Format, Kind, Member};
use gvnix_applet_api::gnu::{Timestamp, format_gnu_time_ts};
use gvnix_applet_api::prelude::{
    Described, FieldId, PlanError, PlanFragment, Requirements, RowRef, TextFormatter, TextWriter,
    Tz, Value, define_schema,
};
use std::io::Write as _;
use std::sync::Arc;

define_schema! {
    pub TAR = "gvnix.tar" @ 1 {
        archive : Path [Free] "the archive as given (`-` for the stage input)",
        path    : Path [Free] "the member's name as stored, without slashes at its end",
        name    : Path [Free] "the name as GNU tar prints it: as stored, or with --show-transformed-names as it is unpacked",
        kind    : Str  [Free] "file, dir, symlink, hardlink, char, block, fifo, volume, continued, unknown",
        flag    : Str  [Free] "the type letter of the header",
        size    : U64  [Free] "bytes of the file, its holes included",
        stored  : U64  [Free] "bytes of data in the archive",
        mode    : Mode [Free] "permission bits",
        uid     : U64  [Free] "owner id; null when it is negative",
        gid     : U64  [Free] "group id; null when it is negative",
        owner   : Str  [Free] "owner name; null when none is stored",
        group   : Str  [Free] "group name; null when none is stored",
        mtime   : Time [Free] "modification time; null outside of the years 1678 to 2262",
        target  : Path [Free] "where a link leads; null for other members",
        major   : U64  [Free] "device number; null for other members",
        minor   : U64  [Free] "device number; null for other members",
        format  : Str  [Free] "v7, gnu, ustar, pax",
        offset  : U64  [Free] "where the member starts in the (unpacked) archive, in bytes",
    }
}

/// The plan of `-t`.
pub fn describe(r: &Requirements) -> Result<Described, PlanError> {
    let names: Vec<&str> = TAR
        .fields
        .iter()
        .map(|f| &*f.path)
        .filter(|n| match &r.fields {
            Some(l) => l.iter().any(|f| f == n),
            None => r.text || *n != "name",
        })
        .collect();
    let schema = TAR.with_present(&names).map_err(PlanError::new)?;
    Ok(Described::rows(Arc::new(schema))
        .lowering(PlanFragment::opaque())
        .build())
}

/// The values of a row, in the order of the schema.
pub fn values(
    archive: &std::ffi::OsStr,
    m: &Member,
    name: &[u8],
    link: &[u8],
) -> Vec<(FieldId, Value)> {
    let id = |n: i64| u64::try_from(n).map_or(Value::Null, Value::from);
    let text = |b: &[u8]| {
        if b.is_empty() {
            Value::Null
        } else {
            Value::from(b)
        }
    };
    let device = matches!(m.kind, Kind::Char | Kind::Block);
    let number = |n: u64| if device { Value::from(n) } else { Value::Null };
    let letter = match m.flag {
        0 => "0".to_string(),
        c => (c as char).to_string(),
    };
    vec![
        (TAR::ARCHIVE, Value::from(archive)),
        (TAR::PATH, Value::from(m.path())),
        (TAR::NAME, Value::from(name)),
        (TAR::KIND, Value::from(m.kind.name())),
        (TAR::FLAG, Value::from(letter)),
        (TAR::SIZE, Value::from(m.size)),
        (TAR::STORED, Value::from(m.stored)),
        (TAR::MODE, Value::from(m.mode)),
        (TAR::UID, id(m.uid)),
        (TAR::GID, id(m.gid)),
        (TAR::OWNER, text(&m.uname)),
        (TAR::GROUP, text(&m.gname)),
        (TAR::MTIME, m.mtime.nanos().map_or(Value::Null, Value::Time)),
        (
            TAR::TARGET,
            match m.kind {
                Kind::Symlink | Kind::Hardlink => Value::from(link),
                _ => Value::Null,
            },
        ),
        (TAR::MAJOR, number(m.device.0)),
        (TAR::MINOR, number(m.device.1)),
        (TAR::FORMAT, Value::from(m.format.name())),
        (TAR::OFFSET, Value::from(m.offset)),
    ]
}

/// What a line shows.
#[derive(Clone, Debug)]
pub struct Shown<'a> {
    pub name: &'a [u8],
    pub link: &'a [u8],
    pub flag: u8,
    pub dir: bool,
    pub mode: u32,
    pub user: String,
    pub group: String,
    pub size: u64,
    pub device: (u64, u64),
    pub mtime: Stamp,
}

impl<'a> Shown<'a> {
    pub fn of(m: &Member, name: &'a [u8], link: &'a [u8], numeric: bool) -> Shown<'a> {
        let who = |name: &[u8], id: i64| {
            if name.is_empty() || numeric || m.format == Format::V7 {
                id.to_string()
            } else {
                String::from_utf8_lossy(name).into_owned() // lint: allow(lossy) display only
            }
        };
        Shown {
            name,
            link,
            flag: m.flag,
            dir: m.kind == Kind::Dir,
            mode: m.mode,
            user: who(&m.uname, m.uid),
            group: who(&m.gname, m.gid),
            size: m.size,
            device: m.device,
            mtime: m.mtime,
        }
    }
}

/// GNU's long lines. The columns grow with what was printed before.
#[derive(Clone, Copy, Debug)]
pub struct Lines {
    pub tz: Tz,
    pub full_time: bool,
    /// Of owner, group and size.
    width: usize,
    dates: usize,
}

impl Lines {
    pub fn new(tz: Tz, full_time: bool) -> Lines {
        Lines {
            tz,
            full_time,
            width: 19,
            dates: 16,
        }
    }

    pub fn of(a: &TarArgs) -> Lines {
        Lines::new(a.tz, a.full_time)
    }

    pub fn line(&mut self, s: &Shown) -> Vec<u8> {
        let letter = match s.flag {
            flag::VOLUME => 'V',
            flag::MULTIVOLUME => 'M',
            flag::SPARSE | flag::FILE | flag::OLD_FILE if !s.dir => '-',
            flag::SPARSE | flag::FILE | flag::OLD_FILE | flag::DIR | flag::DUMPDIR => 'd',
            flag::LINK => 'h',
            flag::SYMLINK => 'l',
            flag::BLOCK => 'b',
            flag::CHAR => 'c',
            flag::FIFO => 'p',
            flag::CONTIGUOUS => 'C',
            _ => '?',
        };
        let size = if matches!(s.flag, flag::CHAR | flag::BLOCK) {
            format!("{},{}", s.device.0, s.device.1)
        } else {
            s.size.to_string()
        };
        let time = time(s.mtime, self.tz, self.full_time);
        self.dates = self.dates.max(time.len());
        let used = s.user.len() + s.group.len() + 2 + size.len();
        self.width = self.width.max(used);
        let mut v = format!(
            "{letter}{} {}/{} {size:>w$} {time:<d$} ",
            permissions(s.mode),
            s.user,
            s.group,
            w = self.width - used + size.len(),
            d = self.dates,
        )
        .into_bytes();
        v.extend_from_slice(&shown(s.name));
        match s.flag {
            flag::SYMLINK => {
                v.extend_from_slice(b" -> ");
                v.extend_from_slice(&shown(s.link));
            }
            flag::LINK => {
                v.extend_from_slice(b" link to ");
                v.extend_from_slice(&shown(s.link));
            }
            flag::VOLUME => v.extend_from_slice(b"--Volume Header--"),
            flag::MULTIVOLUME => v.extend_from_slice(b"--Continued--"),
            _ if letter == '?' => {
                v.extend_from_slice(b" unknown file type ");
                v.extend_from_slice(quoted(&[s.flag]).as_bytes());
            }
            _ => {}
        }
        v.push(b'\n');
        v
    }

    /// The line for a folder that is made without being a member (`-xvv`).
    pub fn made(&self, name: &[u8], mode: u32) -> Vec<u8> {
        let mut v = format!(
            "d{} {:>w$} ",
            permissions(mode),
            "Creating directory:",
            w = self.width + 1 + self.dates
        )
        .into_bytes();
        v.extend_from_slice(&shown(name));
        v.push(b'\n');
        v
    }
}

/// `rwxr-xr-x`, with the special bits.
fn permissions(m: u32) -> String {
    let mut s = String::with_capacity(9);
    for (i, c) in "rwxrwxrwx".chars().enumerate() {
        let on = m >> (8 - i) & 1 != 0;
        let special = match i {
            2 => m & 0o4000 != 0,
            5 => m & 0o2000 != 0,
            8 => m & 0o1000 != 0,
            _ => false,
        };
        s.push(match (special, on) {
            (false, true) => c,
            (false, false) => '-',
            (true, true) if i == 8 => 't',
            (true, false) if i == 8 => 'T',
            (true, true) => 's',
            (true, false) => 'S',
        });
    }
    s
}

/// The time as GNU tar prints it; `full`: with the seconds and what they are made of.
pub fn time(t: Stamp, tz: Tz, full: bool) -> String {
    let ts = Timestamp {
        secs: t.secs,
        nanos: t.nanos,
    };
    if !full {
        return format_gnu_time_ts("%Y-%m-%d %H:%M", ts, tz);
    }
    let mut s = format_gnu_time_ts("%Y-%m-%d %H:%M:%S", ts, tz);
    if t.nanos != 0 {
        let f = format!("{:09}", t.nanos);
        s.push('.');
        s.push_str(f.trim_end_matches('0'));
    }
    s
}

/// The text of `-t`.
pub fn formatter(a: &TarArgs) -> Option<Box<dyn TextFormatter>> {
    a.lists().then(|| {
        Box::new(Table {
            long: a.verbose > 0,
            numeric: a.numeric,
            lines: Lines::of(a),
        }) as Box<dyn TextFormatter>
    })
}

struct Table {
    long: bool,
    numeric: bool,
    lines: Lines,
}

fn bytes<'a>(r: &RowRef<'a>, id: FieldId) -> &'a [u8] {
    match r.get(id) {
        Value::Str(s) => s.as_bytes(),
        Value::Bytes(b) => b,
        _ => b"",
    }
}

fn number(r: &RowRef<'_>, id: FieldId) -> u64 {
    match r.get(id) {
        Value::U64(n) => *n,
        _ => 0,
    }
}

impl TextFormatter for Table {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        let name = match r.get(TAR::NAME) {
            Value::Absent => bytes(r, TAR::PATH),
            _ => bytes(r, TAR::NAME),
        };
        if !self.long {
            w.write_all(&shown(name))?;
            return w.write_all(b"\n");
        }
        let plain = self.numeric || bytes(r, TAR::FORMAT) == b"v7";
        let who = |name: FieldId, id: FieldId| {
            let n = bytes(r, name);
            if n.is_empty() || plain {
                match r.get(id) {
                    Value::U64(n) => n.to_string(),
                    _ => "-1".into(),
                }
            } else {
                String::from_utf8_lossy(n).into_owned() // lint: allow(lossy) display only
            }
        };
        let flag = bytes(r, TAR::FLAG).first().copied().unwrap_or(b'0');
        let line = self.lines.line(&Shown {
            name,
            link: bytes(r, TAR::TARGET),
            flag,
            dir: bytes(r, TAR::KIND) == b"dir",
            mode: number(r, TAR::MODE) as u32,
            user: who(TAR::OWNER, TAR::UID),
            group: who(TAR::GROUP, TAR::GID),
            size: number(r, TAR::SIZE),
            device: (number(r, TAR::MAJOR), number(r, TAR::MINOR)),
            mtime: match r.get(TAR::MTIME) {
                Value::Time(t) => Stamp::of(*t),
                _ => Stamp::default(),
            },
        });
        w.write_all(&line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_grow() {
        let mut l = Lines::new(Tz::utc(), false);
        let mut s = Shown {
            name: b"a\nb",
            link: b"t",
            flag: flag::FILE,
            dir: false,
            mode: 0o4644,
            user: "u".into(),
            group: "g".into(),
            size: 5,
            device: (1, 3),
            mtime: Stamp::default(),
        };
        let text = |v: Vec<u8>| String::from_utf8(v).unwrap();
        assert_eq!(
            text(l.line(&s)),
            "-rwSr--r-- u/g               5 1970-01-01 00:00 a\\nb\n"
        );
        (s.flag, s.user) = (flag::CHAR, "u".repeat(20));
        assert!(text(l.line(&s)).contains("/g 1,3 1970"));
        (s.flag, s.user) = (flag::SYMLINK, "u".into());
        assert!(text(l.line(&s)).ends_with(" -> t\n"));
        s.flag = b'Q';
        assert!(text(l.line(&s)).ends_with(" unknown file type ‘Q’\n"));
        assert_eq!(permissions(0o7777), "rwsrwsrwt");
        assert_eq!(permissions(0o1000), "--------T");
        let t = Stamp {
            secs: 1,
            nanos: 5_000_000,
        };
        assert_eq!(time(t, Tz::utc(), true), "1970-01-01 00:00:01.005");
    }
}
