//! Where a member of an archive goes, for every command that unpacks.
//!
//! An archive is not trusted. The way to a member goes through real folders only, each opened
//! from the one before it. A symbolic link on the way is an error, whether the archive brought
//! it or it was there. So links can be made at once, wherever they lead: nothing is ever
//! written through one.

use crate::names::parts;
use gvnix_applet_api::fs::{AuthFs, Pinned, WriteHandle};
use gvnix_applet_api::prelude::*;
use gvnix_compress::opts::os_from_bytes;
use gvnix_sys::SetTime;
use std::collections::BTreeMap;
use std::io;
use std::rc::Rc;

/// Folders whose mode and time are set at the end. With more, those that the work has left
/// behind get them earlier.
const LATER: usize = 65_536;

pub(crate) const SET_ID: u32 = 0o6000;

/// A folder that gets its mode, owner and time when its members are in it.
pub(crate) struct Later {
    pub id: Option<(u64, u64)>,
    /// `None`: it stays.
    pub mode: Option<u32>,
    pub owner: Option<(u32, u32)>,
    /// Seconds and nanoseconds.
    pub mtime: Option<(i64, u32)>,
}

/// A folder that is unpacked to, and the open folders on the way to the last member.
struct Base {
    path: PathBuf,
    dir: Option<Rc<DirHandle>>,
    way: Vec<(Vec<u8>, Rc<DirHandle>)>,
}

/// Where a member goes: its folder, and its name there.
pub(crate) struct Place {
    pub dir: Rc<DirHandle>,
    pub leaf: OsString,
}

/// Why there is no such place.
pub(crate) enum Lost {
    Io(io::Error),
    /// There is a symbolic link on the way.
    Link(Vec<u8>),
    /// A name that means something else on this system.
    Name,
}

impl From<io::Error> for Lost {
    fn from(e: io::Error) -> Lost {
        Lost::Io(e)
    }
}

/// What there is to tell about a folder that gets what was stored for it.
pub(crate) enum Told {
    /// It is not there any more, or it is another one.
    Gone,
    /// The time was set.
    Timed((i64, u32)),
    Time(io::Error),
    Owner(u32, u32, io::Error),
    Mode(u32, io::Error),
}

/// A file that is not complete: it goes when this is dropped.
pub(crate) struct Unfinished {
    pub place: Place,
    pub file: Option<WriteHandle>,
    /// It was there before, and was only written over.
    pub stays: bool,
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        // closed first: Windows does not remove an open file
        if self.file.take().is_some() && !self.stays {
            let _ = self.place.dir.remove_at(&self.place.leaf, false);
        }
    }
}

/// The folders that are unpacked to.
pub(crate) struct Places {
    bases: Vec<Base>,
    later: BTreeMap<(usize, Vec<u8>), Later>,
    made: Vec<(Vec<u8>, u32)>,
    pub umask: u32,
    /// Everything may be written, whatever its mode.
    pub root: bool,
}

impl Places {
    pub fn new(paths: impl IntoIterator<Item = PathBuf>, umask: u32, root: bool) -> Places {
        let base = |path| Base {
            path,
            dir: None,
            way: Vec::new(),
        };
        Places {
            bases: paths.into_iter().map(base).collect(),
            later: BTreeMap::new(),
            made: Vec::new(),
            umask: umask & 0o777,
            root,
        }
    }

    pub fn len(&self) -> usize {
        self.bases.len()
    }

    /// The path of a folder, `.` for the one where the command runs.
    pub fn path(&self, i: usize) -> &Path {
        let p = &self.bases[i].path;
        if p.as_os_str().is_empty() {
            Path::new(".")
        } else {
            p
        }
    }

    /// The open folder `i`.
    pub fn base(&mut self, fs: &AuthFs, i: usize) -> io::Result<Rc<DirHandle>> {
        if let Some(d) = &self.bases[i].dir {
            return Ok(d.clone());
        }
        let d = Rc::new(fs.enter_dir(self.path(i), true)?);
        self.bases[i].dir = Some(d.clone());
        Ok(d)
    }

    /// The folders that [`Places::find`] has made since the last call, with their modes.
    pub fn take_made(&mut self) -> Vec<(Vec<u8>, u32)> {
        std::mem::take(&mut self.made)
    }

    /// Finds the place of a member, and makes the folders on the way if `make` says so.
    pub fn find(
        &mut self,
        fs: &AuthFs,
        base: usize,
        name: &[u8],
        make: bool,
    ) -> Result<Place, Lost> {
        let top = self.base(fs, base)?;
        let parts = parts(name);
        if cfg!(windows) && parts.iter().any(|p| !fine_on_windows(p)) {
            return Err(Lost::Name);
        }
        let Some((leaf, way)) = parts.split_last() else {
            return Ok(Place {
                dir: top,
                leaf: OsString::new(),
            });
        };
        // the callers have removed them; if one ever does not, nothing is unpacked
        if parts.contains(&&b".."[..]) {
            return Err(Lost::Name);
        }
        let known = self.bases[base]
            .way
            .iter()
            .zip(way)
            .take_while(|((n, _), p)| n == *p)
            .count();
        self.bases[base].way.truncate(known);
        for i in known..way.len() {
            let up = self.bases[base]
                .way
                .last()
                .map_or_else(|| top.clone(), |(_, d)| d.clone());
            let n = os_from_bytes(way[i]);
            let here = || way[..=i].join(&b'/');
            let d = match enter(&up, &n, &here) {
                Err(Lost::Io(e)) if make && e.kind() == io::ErrorKind::NotFound => {
                    self.make_way(fs, &up, &n, here(), base)?
                }
                r => r?,
            };
            self.bases[base].way.push((way[i].to_vec(), Rc::new(d)));
        }
        let dir = self.bases[base].way.last().map_or(top, |(_, d)| d.clone());
        Ok(Place {
            dir,
            leaf: os_from_bytes(leaf),
        })
    }

    /// Makes a folder that no member has asked for.
    fn make_way(
        &mut self,
        fs: &AuthFs,
        up: &DirHandle,
        n: &OsStr,
        name: Vec<u8>,
        base: usize,
    ) -> Result<DirHandle, Lost> {
        let want = 0o777 & !self.umask;
        let p = match fs.at(Some(up), Path::new(n)).create_dir_pinned(0o777) {
            Ok(p) => p,
            // somebody else was faster
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                return enter(up, n, &|| name.clone());
            }
            Err(e) => return Err(e.into()),
        };
        self.made.push((name.clone(), want));
        // with a umask that takes the own rights away, too, they come back at the end
        if !self.root && want & 0o700 != 0o700 {
            p.set_mode(want | 0o700)?;
            let later = Later {
                id: p.metadata()?.identity(),
                mode: Some(want),
                owner: None,
                mtime: None,
            };
            self.later.insert((base, name), later);
        }
        Ok(up.enter_dir_at(n, false).and_then(|d| p.holds(d))?)
    }

    /// The place of a member of an archive that is trusted: links and `..` lead where they
    /// lead.
    pub fn trusted(
        &mut self,
        fs: &AuthFs,
        base: usize,
        name: &[u8],
        make: bool,
    ) -> Result<Place, Lost> {
        let cut = memchr::memrchr(b'/', name);
        let (way, leaf) = match cut {
            Some(0) => (&b"/"[..], &name[1..]),
            Some(i) => (&name[..i], &name[i + 1..]),
            None => (&b"."[..], name),
        };
        let (way, leaf) = match leaf {
            b"" | b"." | b".." => (name, &b""[..]),
            l => (way, l),
        };
        let b = &mut self.bases[base];
        if let [(n, d)] = &b.way[..]
            && n == way
        {
            return Ok(Place {
                dir: d.clone(),
                leaf: os_from_bytes(leaf),
            });
        }
        let path = b.path.join(os_from_bytes(way));
        let d = match fs.enter_dir(&path, true) {
            Err(e) if make && e.kind() == io::ErrorKind::NotFound => {
                fs.create_dir(&path, None, true)?;
                fs.enter_dir(&path, true)?
            }
            r => r?,
        };
        let d = Rc::new(d);
        b.way = vec![(way.to_vec(), d.clone())];
        Ok(Place {
            dir: d,
            leaf: os_from_bytes(leaf),
        })
    }

    /// A folder was removed to make room for something else.
    pub fn removed(&mut self, base: usize, name: &[u8]) {
        self.later.remove(&(base, parts(name).join(&b'/')));
        // the way to the last member may have led through it
        self.bases.iter_mut().for_each(|b| b.way.clear());
    }

    /// `l` is for the folder `key` when its members are in it.
    pub fn remember(&mut self, key: (usize, Vec<u8>), l: Later) {
        self.later.insert(key, l);
    }

    /// So many folders wait that some should be finished now.
    pub fn full(&self) -> bool {
        self.later.len() >= LATER
    }

    /// Gives folders their mode, owner and time, the inner ones first. With `but`, those on
    /// the way to it have to wait.
    pub fn settle(
        &mut self,
        fs: &AuthFs,
        but: Option<&(usize, Vec<u8>)>,
        how: Settle,
        tell: &mut dyn FnMut(&[u8], Told),
    ) {
        let mut wait = BTreeMap::new();
        for (k, l) in std::mem::take(&mut self.later).into_iter().rev() {
            let on_the_way = but.is_some_and(|(b, n)| {
                *b == k.0
                    && n.starts_with(&k.1)
                    && (k.1.is_empty() || n.len() == k.1.len() || n[k.1.len()] == b'/')
            });
            if on_the_way {
                wait.insert(k, l);
                continue;
            }
            let name: &[u8] = if k.1.is_empty() { b"." } else { &k.1 };
            self.finish_folder(fs, k.0, &k.1, &l, how, &mut |t| tell(name, t));
        }
        self.later = wait;
    }

    fn finish_folder(
        &mut self,
        fs: &AuthFs,
        base: usize,
        name: &[u8],
        l: &Later,
        how: Settle,
        tell: &mut dyn FnMut(Told),
    ) {
        let found = match if how.trusted {
            self.trusted(fs, base, name, false)
        } else {
            self.find(fs, base, name, false)
        } {
            // the folder itself, which may be reached through links
            Ok(p) if p.leaf.is_empty() => {
                let p = self.bases[base].path.join(os_from_bytes(name));
                let here = Path::new(".");
                let p = if p.as_os_str().is_empty() { here } else { &p };
                fs.at(None, p).pin_following().ok()
            }
            Ok(p) => fs.at(Some(&p.dir), Path::new(&p.leaf)).pin().ok(),
            Err(_) => None,
        };
        let same = |d: &Pinned| {
            d.metadata()
                .is_ok_and(|m| m.kind == FileKind::Dir && m.identity() == l.id)
        };
        let Some(d) = found.filter(same) else {
            return tell(Told::Gone);
        };
        if let Some((secs, nanos)) = l.mtime {
            tell(
                match d.set_times(SetTime::Keep, SetTime::At { secs, nanos }) {
                    Ok(()) => Told::Timed((secs, nanos)),
                    Err(e) => Told::Time(e),
                },
            );
        }
        let mut lost = false;
        if let Some((uid, gid)) = l.owner
            && let Err(e) = d.set_owner(Some(uid), Some(gid))
        {
            lost = true;
            tell(Told::Owner(uid, gid, e));
        }
        if let Some(mode) = l.mode {
            let mut mode = if lost { mode & !SET_ID } else { mode };
            // the set-group-ID bit that the folder took from the one above
            if how.keep_special
                && let Ok(m) = d.metadata()
            {
                mode |= m.mode.unwrap_or(0) & 0o7000;
            }
            if let Err(e) = d.set_mode(mode)
                && !cfg!(windows)
            {
                tell(Told::Mode(mode, e));
            }
        }
    }
}

/// How folders are finished.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Settle {
    /// Names lead where they lead ([`Places::trusted`]).
    pub trusted: bool,
    /// Special bits that a folder has by itself stay.
    pub keep_special: bool,
}

/// Opens a folder in `up`, never through a link. `here`: its name, for the message.
fn enter(up: &DirHandle, n: &OsStr, here: &dyn Fn() -> Vec<u8>) -> Result<DirHandle, Lost> {
    up.enter_dir_at(n, false)
        .map_err(|e| match up.metadata_at(n, false) {
            Ok(m) if m.kind == FileKind::Symlink => Lost::Link(here()),
            _ => Lost::Io(e),
        })
}

/// Creating a file where a folder is gives another error than on the other systems.
pub(crate) fn exists(e: io::Error) -> io::Error {
    match e.kind() {
        io::ErrorKind::IsADirectory => io::ErrorKind::AlreadyExists.into(),
        _ => e,
    }
}

/// Whether a part of a name is only a name on Windows: no drive, no stream, no device, none of
/// the characters that separate, and no end that Windows cuts off.
pub(crate) fn fine_on_windows(p: &[u8]) -> bool {
    if p.iter()
        .any(|b| *b < 32 || matches!(b, b'\\' | b':' | b'<' | b'>' | b'"' | b'|' | b'?' | b'*'))
        || matches!(p.last(), Some(b'.' | b' '))
    {
        return false;
    }
    let stem = p.split(|b| *b == b'.').next().unwrap_or(p);
    let stem = stem.trim_ascii_end().to_ascii_uppercase();
    let numbered = |n: &[u8]| {
        stem.strip_prefix(n)
            .is_some_and(|r| matches!(r, [b'0'..=b'9'] | [0xc2, 0xb9 | 0xb2 | 0xb3]))
    };
    !(matches!(
        &stem[..],
        b"CON" | b"PRN" | b"AUX" | b"NUL" | b"CONIN$" | b"CONOUT$"
    ) || numbered(b"COM")
        || numbered(b"LPT"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_on_windows() {
        for n in [
            "a", "a.b", "con1", "COMx", "com", "nulls", "ä", ".hidden", "a b",
        ] {
            assert!(fine_on_windows(n.as_bytes()), "{n}");
        }
        for n in [
            "C:", "a:b", "a\\b", "nul", "NUL.txt", "com1", "LPT9.x", "a.", "a ", "aux .c", "COM¹",
            "a\n",
        ] {
            assert!(!fine_on_windows(n.as_bytes()), "{n}");
        }
    }
}
