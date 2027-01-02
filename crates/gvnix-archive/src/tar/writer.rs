//! Writing an archive (`create.c`, `xheader.c`): the same bytes as GNU tar 1.35.

use super::header::{self, BLOCK, Stamp, flag, octal_limit, put};
use super::names::{Cuts, colon, no_slashes};
use super::reader::Format;
use ::tar::Header;

const NAME: usize = 100;
const PREFIX: usize = 155;
const OWNER: usize = 32;

/// A member to write.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    /// A folder's ends with a slash.
    pub name: Vec<u8>,
    /// The name it has outside of the archive.
    pub original: Vec<u8>,
    /// The name of its pax header ([`pax_name`]), and the time of that.
    pub pax: (Vec<u8>, i64),
    /// The file's own time, which `-vv` shows even if `--mtime` stores another.
    pub own_time: Stamp,
    pub link: Vec<u8>,
    pub flag: u8,
    pub mode: u32,
    pub uid: i64,
    pub gid: i64,
    /// Empty: none are stored.
    pub uname: Vec<u8>,
    pub gname: Vec<u8>,
    pub size: u64,
    pub mtime: Stamp,
    pub atime: Stamp,
    pub ctime: Stamp,
    pub device: (u64, u64),
}

/// The names of user and group 0, for GNU's long names.
#[derive(Clone, Debug, Default)]
pub struct Root {
    pub uname: Vec<u8>,
    pub gname: Vec<u8>,
}

/// The header blocks of `e`. An error says which member the format cannot hold, and why.
pub fn headers(e: &Entry, f: Format, root: &Root) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(BLOCK);
    let mut pax = Vec::new();
    let is_pax = f == Format::Pax;
    let wide = f == Format::Gnu;
    if e.link.len() > NAME {
        match f {
            Format::Pax => record(&mut pax, "linkpath", &e.link),
            Format::Gnu => long(&mut out, &e.link, flag::LONG_LINK, root),
            _ => {
                return Err(format!(
                    "{}: link name is too long; not dumped",
                    colon(&e.link)
                ));
            }
        }
    }
    let mut h = match f {
        Format::Gnu => Header::new_gnu(),
        _ => Header::new_ustar(),
    };
    // all of it is written here
    h.as_old_mut().mtime = [0; 12];
    if is_pax && !e.name.is_ascii() {
        record(&mut pax, "path", &e.name);
        copy(&e.name, &mut h.as_old_mut().name);
    } else if e.name.len() > NAME {
        match f {
            Format::Pax => record(&mut pax, "path", &e.name),
            Format::Gnu => long(&mut out, &e.name, flag::LONG_NAME, root),
            _ => {
                let at = cut(&e.name)?;
                if let Some(u) = h.as_ustar_mut() {
                    copy(&e.name[..at], &mut u.prefix);
                }
            }
        }
        let rest = match f {
            Format::Ustar | Format::V7 => &e.name[cut(&e.name)? + 1..],
            _ => &e.name[..],
        };
        copy(rest, &mut h.as_old_mut().name);
    } else {
        copy(&e.name, &mut h.as_old_mut().name);
    }
    let outside = |what: &str, v: i64, len: usize| {
        format!("value {v} out of {what} range 0..{}", octal_limit(len))
    };
    let old = h.as_old_mut();
    put(i64::from(e.mode & 0o7777), false, &mut old.mode);
    // what the field does not hold goes into the pax header
    let mut fit = |key: &str, v: i64, text: String, to: &mut [u8]| -> Result<(), String> {
        let v = if is_pax && v > octal_limit(to.len()) as i64 {
            record(&mut pax, key, text.as_bytes());
            0
        } else {
            v
        };
        if put(v, wide, to) {
            Ok(())
        } else {
            let what = match key {
                "size" => "off_t".to_string(),
                k => format!("{k}_t"),
            };
            Err(outside(&what, v, to.len()))
        }
    };
    fit("uid", e.uid, e.uid.to_string(), &mut old.uid)?;
    fit("gid", e.gid, e.gid.to_string(), &mut old.gid)?;
    let size = i64::try_from(e.size).map_err(|_| outside("off_t", i64::MAX, 12))?;
    fit("size", size, size.to_string(), &mut old.size)?;
    let limit = octal_limit(12) as i64;
    let mut secs = e.mtime.secs;
    if is_pax {
        // the plain field holds no time before 1970 either
        let beyond = !(0..=limit).contains(&secs);
        if beyond || e.mtime.nanos != 0 {
            record(&mut pax, "mtime", decimal(e.mtime).as_bytes());
        }
        if beyond {
            secs = 0;
        }
    }
    if !put(secs, wide, &mut old.mtime) {
        return Err(outside("time_t", secs, 12));
    }
    old.linkflag = [e.flag];
    copy(&e.link, &mut old.linkname);
    let raw = h.as_mut_bytes();
    if matches!(e.flag, flag::CHAR | flag::BLOCK) {
        for (key, v, at) in [
            ("major_t", e.device.0, 329..337),
            ("minor_t", e.device.1, 337..345),
        ] {
            let v = i64::try_from(v).unwrap_or(i64::MAX);
            if !put(v, wide, &mut raw[at]) {
                return Err(outside(key, v, 8));
            }
        }
    }
    if is_pax {
        record(&mut pax, "atime", decimal(e.atime).as_bytes());
        record(&mut pax, "ctime", decimal(e.ctime).as_bytes());
    }
    for (key, name, at) in [("uname", &e.uname, 265..297), ("gname", &e.gname, 297..329)] {
        if is_pax && (name.len() > OWNER || !name.is_ascii()) {
            record(&mut pax, key, name);
        }
        // the last byte is a NUL
        copy(&name[..name.len().min(OWNER - 1)], &mut raw[at]);
    }
    header::seal(&mut h);
    if is_pax {
        let mut x = private(&e.pax.0, pax.len() as u64, e.pax.1);
        x.as_old_mut().linkflag = [flag::PAX];
        header::seal(&mut x);
        out.extend_from_slice(x.as_bytes());
        out.extend_from_slice(&pax);
        out.resize(out.len().next_multiple_of(BLOCK), 0);
    }
    out.extend_from_slice(h.as_bytes());
    Ok(out)
}

fn copy(from: &[u8], to: &mut [u8]) {
    let n = from.len().min(to.len());
    to[..n].copy_from_slice(&from[..n]);
}

/// The header of a special member.
fn private(name: &[u8], size: u64, time: i64) -> Header {
    let mut h = Header::new_ustar();
    let old = h.as_old_mut();
    copy(name, &mut old.name);
    put(size as i64, true, &mut old.size);
    put(time.clamp(0, octal_limit(12) as i64), false, &mut old.mtime);
    put(0o644, false, &mut old.mode);
    put(0, false, &mut old.uid);
    put(0, false, &mut old.gid);
    h
}

/// A name that does not fit, as GNU stores it: a member of its own before the file's.
fn long(out: &mut Vec<u8>, name: &[u8], typ: u8, root: &Root) {
    let mut h = private(b"././@LongLink", name.len() as u64 + 1, 0);
    h.as_old_mut().linkflag = [typ];
    let raw = h.as_mut_bytes();
    raw[257..265].copy_from_slice(b"ustar  \0");
    copy(&root.uname, &mut raw[265..296]);
    copy(&root.gname, &mut raw[297..328]);
    header::seal(&mut h);
    out.extend_from_slice(h.as_bytes());
    out.extend_from_slice(name);
    out.push(0);
    out.resize(out.len().next_multiple_of(BLOCK), 0);
}

/// [`split`] with the name in front of its error.
fn cut(name: &[u8]) -> Result<usize, String> {
    split(name).map_err(|t| format!("{}: {t}", colon(name)))
}

/// Where a long name is cut for ustar: at a slash, which is not stored.
fn split(name: &[u8]) -> Result<usize, String> {
    let n = name.len();
    if n > PREFIX + NAME + 1 {
        return Err(format!(
            "file name is too long (max {}); not dumped",
            PREFIX + NAME + 1
        ));
    }
    let end = if n > PREFIX + 1 {
        PREFIX + 1
    } else {
        n - usize::from(name.ends_with(b"/"))
    };
    let at = (1..end).rev().find(|i| name[*i] == b'/').unwrap_or(0);
    let rest = n - at - 1;
    if at == 0 || rest == 0 || rest > NAME {
        return Err("file name is too long (cannot be split); not dumped".into());
    }
    Ok(at)
}

/// `LENGTH KEY=VALUE\n`, where the length counts itself.
fn record(out: &mut Vec<u8>, key: &str, value: &[u8]) {
    let rest = key.len() + value.len() + 3;
    let mut digits = 0;
    let len = loop {
        let n = (rest + digits).to_string();
        if n.len() == digits {
            break n;
        }
        digits = n.len();
    };
    out.extend_from_slice(len.as_bytes());
    out.push(b' ');
    out.extend_from_slice(key.as_bytes());
    out.push(b'=');
    out.extend_from_slice(value);
    out.push(b'\n');
}

/// Seconds with the fraction that is needed.
pub fn decimal(t: Stamp) -> String {
    let (mut s, mut ns) = (t.secs, t.nanos);
    let sign = if s < 0 { "-" } else { "" };
    if s < 0 && ns != 0 {
        s += 1;
        ns = 1_000_000_000 - ns;
    }
    let mut text = format!("{sign}{}", s.unsigned_abs());
    if ns != 0 {
        let f = format!("{ns:09}");
        text.push('.');
        text.push_str(f.trim_end_matches('0'));
    }
    text
}

/// `DIR/PaxHeaders/FILE`, and what there is to say about DIR.
pub fn pax_name(name: &[u8], absolute: bool, cuts: &mut Cuts) -> (Vec<u8>, Option<String>) {
    let whole = no_slashes(name);
    let cut = memchr::memrchr(b'/', whole);
    let dir = match cut {
        Some(0) => &b"/"[..],
        Some(i) => no_slashes(&whole[..i]),
        None => b".",
    };
    let (dir, say) = if absolute {
        (dir, None)
    } else {
        cuts.safe(dir, false)
    };
    let file = &whole[cut.map_or(0, |i| i + 1)..];
    ([dir, b"/PaxHeaders/", file].concat(), say)
}

#[cfg(test)]
mod tests {
    use super::super::reader::Reader;
    use super::*;

    fn entry(name: &str) -> Entry {
        Entry {
            name: name.into(),
            original: name.into(),
            pax: (pax_name(name.as_bytes(), false, &mut Cuts::default()).0, 0),
            flag: flag::FILE,
            mode: 0o644,
            uid: 1000,
            gid: 1000,
            uname: b"u".to_vec(),
            gname: b"g".to_vec(),
            ..Entry::default()
        }
    }

    fn back(e: &Entry, f: Format) -> super::super::reader::Member {
        let mut b = headers(e, f, &Root::default()).unwrap();
        assert_eq!(b.len() % BLOCK, 0);
        b.resize(b.len() + 1024, 0);
        let mut src = &b[..];
        let mut r = Reader::new(&mut src);
        let m = r.next_member().unwrap().unwrap();
        assert!(r.notes.is_empty(), "{:?}", r.notes);
        m
    }

    #[test]
    fn what_is_written_is_read_again() {
        let long = format!("{}/{}", "d".repeat(99), "f".repeat(99));
        for f in [Format::Gnu, Format::Pax, Format::Ustar] {
            for name in ["a", "é", &long] {
                let e = entry(name);
                let m = back(&e, f);
                assert_eq!(m.name, e.name, "{f:?}");
                assert_eq!((m.mode, m.uid, m.format), (0o644, 1000, f));
                assert_eq!(m.uname, b"u");
            }
        }
        let mut e = entry("x");
        e.link = b"t".repeat(300);
        e.flag = flag::SYMLINK;
        (e.uid, e.mtime) = (
            1 << 40,
            Stamp {
                secs: 1 << 35,
                nanos: 5,
            },
        );
        e.uname = "ü".repeat(30).into_bytes();
        let m = back(&e, Format::Pax);
        assert_eq!((&m.link, m.uid, m.mtime), (&e.link, e.uid, e.mtime));
        assert_eq!(m.uname, e.uname);
        let m = back(&e, Format::Gnu);
        assert_eq!((&m.link, m.uid, m.mtime.secs), (&e.link, e.uid, 1 << 35));
        assert!(headers(&e, Format::Ustar, &Root::default()).is_err());
    }

    #[test]
    fn names_for_ustar() {
        let d = "d".repeat(100);
        assert_eq!(split(format!("{d}/f").as_bytes()), Ok(100));
        assert!(split(d.as_bytes()).is_err());
        assert!(split(format!("x/{d}f").as_bytes()).is_err());
        assert!(split("a/".repeat(200).as_bytes()).is_err());
    }

    #[test]
    fn names_of_pax_headers() {
        for (n, want) in [
            ("a", "./PaxHeaders/a"),
            ("d/a", "d/PaxHeaders/a"),
            ("d/e/", "d/PaxHeaders/e"),
            ("/a", "./PaxHeaders/a"),
            ("../a", "./PaxHeaders/a"),
        ] {
            let got = pax_name(n.as_bytes(), false, &mut Cuts::default()).0;
            assert_eq!(got, want.as_bytes(), "{n}");
        }
    }

    #[test]
    fn times_as_text() {
        for (secs, nanos, want) in [
            (5, 0, "5"),
            (5, 250_000_000, "5.25"),
            (-2, 750_000_000, "-1.25"),
            (-1, 500_000_000, "-0.5"),
        ] {
            assert_eq!(decimal(Stamp { secs, nanos }), want);
        }
    }
}
