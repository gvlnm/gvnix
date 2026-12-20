//! TZif files (RFC 8536) read as glibc 2.39's `time/tzfile.c` reads them, and its
//! `__tzfile_default` (a DST name without rules borrows the `posixrules` file's dates).
//!
//! Leap-second records (the `right/` zones) are read past but not applied.

use std::path::{Path, PathBuf};

/// The longest file read (real zone files are under 100 KiB).
const MAX_FILE: u64 = 1 << 20;

/// glibc's `TZDIR`.
pub(crate) const DEFAULT_TZDIR: &str = "/usr/share/zoneinfo";
/// glibc's `TZDEFAULT`.
pub(crate) const TZDEFAULT: &str = "/etc/localtime";
/// glibc's `TZDEFRULES`.
const TZDEFRULES: &[u8] = b"posixrules";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TType {
    /// Seconds east of UTC.
    pub offset: i32,
    pub isdst: bool,
    pub abbr: String,
    pub isstd: bool,
    pub isut: bool,
}

/// A loaded zone file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ZoneFile {
    pub transitions: Vec<i64>,
    /// The type in effect from each transition on.
    pub idxs: Vec<u8>,
    pub types: Vec<TType>,
    /// The footer `TZ` string, for times after the last transition.
    pub spec: Option<Vec<u8>>,
}

/// The path glibc opens for the `TZ` value `file`: absolute as is, otherwise under `TZDIR`
/// (or its default when `TZDIR` is unset or empty).
pub(crate) fn resolve(file: &[u8], tzdir: Option<&[u8]>) -> PathBuf {
    if file.first() == Some(&b'/') {
        return bytes_path(file);
    }
    let dir: &[u8] = match tzdir {
        Some(d) if !d.is_empty() => d,
        _ => DEFAULT_TZDIR.as_bytes(),
    };
    let mut p = dir.to_vec();
    p.push(b'/');
    p.extend_from_slice(file);
    bytes_path(&p)
}

/// A path from `TZ`/`TZDIR` bytes (`OsStr::as_encoded_bytes`): exact on Unix; elsewhere
/// through UTF-8, which every real zone path is.
fn bytes_path(b: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(std::ffi::OsStr::from_bytes(b))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(String::from_utf8_lossy(b).into_owned())
    }
}

/// Reads a zone file; `None` where glibc's `__tzfile_read` fails (missing, not a regular
/// file, bad magic or a malformed body). Only regular files are opened, so a FIFO named by `TZ`
/// cannot hang the caller.
pub(crate) fn read(path: &Path) -> Option<ZoneFile> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    parse(&data)
}

/// The zone `name` from the zones compiled into gvnix (`jiff-tzdb`: IANA 2026f, the
/// release `vendor/tzdata` pins; api-0.120). Exact names only (glibc's lookup is
/// case-sensitive), never a path.
pub(crate) fn embedded(name: &[u8]) -> Option<ZoneFile> {
    let name = std::str::from_utf8(name).ok()?;
    let (canonical, data) = jiff_tzdb::get(name)?;
    if canonical != name {
        return None;
    }
    parse(data)
}

struct Cur<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.p.checked_add(n)?;
        let s = self.d.get(self.p..end)?;
        self.p = end;
        Some(s)
    }
    fn be32(&mut self) -> Option<i32> {
        self.take(4)
            .map(|b| i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn be64(&mut self) -> Option<i64> {
        self.take(8).map(|b| {
            let mut a = [0u8; 8];
            a.copy_from_slice(b);
            i64::from_be_bytes(a)
        })
    }
    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
}

struct Header {
    version: u8,
    isut: usize,
    isstd: usize,
    leap: usize,
    time: usize,
    types: usize,
    chars: usize,
}

fn header(c: &mut Cur<'_>) -> Option<Header> {
    let h = c.take(44)?;
    if &h[..4] != b"TZif" {
        return None;
    }
    let n = |i: usize| {
        let v = u32::from_be_bytes([h[20 + 4 * i], h[21 + 4 * i], h[22 + 4 * i], h[23 + 4 * i]]);
        usize::try_from(v).ok()
    };
    Some(Header {
        version: h[4],
        isut: n(0)?,
        isstd: n(1)?,
        leap: n(2)?,
        time: n(3)?,
        types: n(4)?,
        chars: n(5)?,
    })
}

/// `__tzfile_read` on the bytes of a file.
pub(crate) fn parse(data: &[u8]) -> Option<ZoneFile> {
    let mut c = Cur { d: data, p: 0 };
    let mut h = header(&mut c)?;
    let mut width = 4;
    if h.version != 0 {
        // Skip the version 1 body; use the 64-bit one.
        let skip = h
            .time
            .checked_mul(5)?
            .checked_add(h.types.checked_mul(6)?)?
            .checked_add(h.chars)?
            .checked_add(h.leap.checked_mul(8)?)?
            .checked_add(h.isstd)?
            .checked_add(h.isut)?;
        c.take(skip)?;
        h = header(&mut c)?;
        width = 8;
    }
    if h.isstd > h.types || h.isut > h.types {
        return None;
    }
    let mut transitions = Vec::with_capacity(h.time);
    for _ in 0..h.time {
        transitions.push(if width == 8 {
            c.be64()?
        } else {
            i64::from(c.be32()?)
        });
    }
    let idxs = c.take(h.time)?.to_vec();
    if idxs.iter().any(|&i| usize::from(i) >= h.types) {
        return None;
    }
    let mut raw = Vec::with_capacity(h.types);
    for _ in 0..h.types {
        let off = c.be32()?;
        let isdst = c.byte()?;
        let idx = c.byte()?;
        if isdst > 1 || usize::from(idx) > h.chars {
            return None;
        }
        raw.push((off, isdst == 1, usize::from(idx)));
    }
    let chars = c.take(h.chars)?;
    c.take(h.leap.checked_mul(width + 4)?)?;
    let isstd = c.take(h.isstd)?;
    let isut = c.take(h.isut)?;
    let mut spec = None;
    if width == 8 && c.byte() == Some(b'\n') {
        let rest = &data[c.p..];
        if let Some(nl) = rest.iter().position(|&b| b == b'\n')
            && nl > 0
        {
            spec = Some(rest[..nl].to_vec());
        }
    }
    let types = raw
        .iter()
        .enumerate()
        .map(|(i, &(offset, isdst, idx))| {
            let name = &chars[idx..];
            let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
            TType {
                offset,
                isdst,
                abbr: String::from_utf8_lossy(&name[..end]).into_owned(),
                isstd: isstd.get(i).is_some_and(|&b| b != 0),
                isut: isut.get(i).is_some_and(|&b| b != 0),
            }
        })
        .collect::<Vec<_>>();
    if types.is_empty() {
        return None;
    }
    Some(ZoneFile {
        transitions,
        idxs,
        types,
        spec,
    })
}

impl ZoneFile {
    /// glibc's `rule_stdoff` after `__tzfile_read`: the offset of the last transition to
    /// standard time (0 if every transition is to DST), or type 0's without transitions.
    fn rule_stdoff(&self) -> i32 {
        if self.transitions.is_empty() {
            return self.types[0].offset;
        }
        self.idxs
            .iter()
            .rev()
            .map(|&i| &self.types[usize::from(i)])
            .find(|t| !t.isdst)
            .map_or(0, |t| t.offset)
    }
}

/// `__tzfile_default`: the `posixrules` file's transitions, moved to the user's standard and
/// DST offsets, with two types named `std` and `dst`. `None` if the file is missing or has
/// fewer than two types (then the US rules apply).
///
/// As in a fresh glibc process, `rule_dstoff` is still 0 here, so transitions in DST wall-clock
/// time move by the whole DST offset; and the file's own footer string stays in effect after
/// its last transition (with its own names: `TZ=CET-1CEST` is `EST` in 2065, as in glibc).
pub(crate) fn default_rules(
    std: &str,
    dst: &str,
    stdoff: i32,
    dstoff: i32,
    tzdir: Option<&[u8]>,
) -> Option<ZoneFile> {
    let mut z = read(&resolve(TZDEFRULES, tzdir))?;
    if z.types.len() < 2 {
        return None;
    }
    let rule_stdoff = i64::from(z.rule_stdoff());
    let rule_dstoff: i64 = 0;
    let mut isdst = false;
    for (t, idx) in z.transitions.iter_mut().zip(z.idxs.iter_mut()) {
        let tt = &z.types[usize::from(*idx)];
        *idx = u8::from(tt.isdst);
        if tt.isut {
        } else if isdst && !tt.isstd {
            *t = t.saturating_add(i64::from(dstoff) - rule_dstoff);
        } else {
            *t = t.saturating_add(i64::from(stdoff) - rule_stdoff);
        }
        isdst = tt.isdst;
    }
    z.types = vec![
        TType {
            offset: stdoff,
            isdst: false,
            abbr: std.to_owned(),
            isstd: false,
            isut: false,
        },
        TType {
            offset: dstoff,
            isdst: true,
            abbr: dst.to_owned(),
            isstd: false,
            isut: false,
        },
    ];
    Some(z)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../vendor/tzdata/2026f")
            .join(name)
    }

    #[test]
    fn reads_v2_files() {
        let z = read(&fixture("America/New_York")).expect("NY");
        assert!(z.transitions.len() > 200);
        assert_eq!(z.spec.as_deref(), Some(&b"EST5EDT,M3.2.0,M11.1.0"[..]));
        assert!(z.types.iter().any(|t| t.abbr == "LMT"));
        let z = read(&fixture("Asia/Kolkata")).expect("Kolkata");
        assert_eq!(z.spec.as_deref(), Some(&b"IST-5:30"[..]));
        assert_eq!(z.rule_stdoff(), 19_800);
    }

    #[test]
    fn rejects_non_files_and_garbage() {
        assert!(read(&fixture("Asia")).is_none());
        assert!(read(&fixture("Nowhere/X")).is_none());
        assert!(parse(b"TZif2").is_none());
        assert!(parse(b"not a zone file at all, but long enough for a header....").is_none());
        let mut d = std::fs::read(fixture("Asia/Tokyo")).expect("Tokyo");
        d.truncate(d.len() / 2);
        assert!(parse(&d).is_none());
    }

    #[test]
    fn resolves_like_glibc() {
        assert_eq!(resolve(b"/x/y", Some(b"/d")), PathBuf::from("/x/y"));
        assert_eq!(
            resolve(b"Asia/Tokyo", Some(b"/d")),
            PathBuf::from("/d/Asia/Tokyo")
        );
        assert_eq!(
            resolve(b"Asia/Tokyo", Some(b"")),
            PathBuf::from("/usr/share/zoneinfo/Asia/Tokyo")
        );
    }

    #[test]
    fn default_rules_from_posixrules() {
        let dir = fixture("");
        let dir = dir.as_os_str().as_encoded_bytes();
        let z = default_rules("CET", "CEST", 3600, 7200, Some(dir)).expect("posixrules");
        assert_eq!(z.types.len(), 2);
        assert_eq!(z.types[1].abbr, "CEST");
        assert_eq!(z.spec.as_deref(), Some(&b"EST5EDT,M3.2.0,M11.1.0"[..]));
        assert!(default_rules("A", "B", 0, 3600, Some(b"/nonexistent")).is_none());
    }
}
