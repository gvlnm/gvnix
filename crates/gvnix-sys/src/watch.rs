//! File watching for `tail -f` / `-F` (api-0.38): inotify on Linux; elsewhere
//! [`Watcher::new`] answers `Unsupported` and the caller polls at its `-s` interval, as GNU
//! does without inotify.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::time::Duration;

/// What to be told about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchOn {
    /// A followed file: data appended or truncated, attributes changed, deleted or moved
    /// (GNU tail's `IN_MODIFY | IN_ATTRIB | IN_DELETE_SELF | IN_MOVE_SELF`).
    File,
    /// The directory of a file followed by name: an entry created, moved in or out,
    /// deleted, or its attributes changed (`IN_CREATE | IN_MOVED_TO | IN_MOVED_FROM |
    /// IN_DELETE | IN_ATTRIB`), so `-F` sees a rotated file come back.
    Dir,
}

/// One watch, as returned by [`Watcher::add`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WatchId(pub i32);

/// What happened to a watched path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchEvent {
    pub id: WatchId,
    /// For a [`WatchOn::Dir`] watch: the entry's name.
    pub name: Option<OsString>,
    /// Data written or the file truncated.
    pub modified: bool,
    /// Attributes (size after truncation, mode, link count) changed.
    pub attrib: bool,
    /// The watched file (or, for a directory watch, the named entry) was deleted.
    pub deleted: bool,
    /// The watched file was moved, or the named entry moved in or out of the directory.
    pub moved: bool,
    /// The named entry was created (directory watch).
    pub created: bool,
    /// The kernel dropped this watch (its file is gone): add it again to keep watching.
    pub ignored: bool,
}

/// A set of watches. Dropping it releases them.
pub struct Watcher {
    #[cfg(target_os = "linux")]
    fd: std::os::fd::OwnedFd,
    /// The event buffer, kept between waits (a wake-up reads at once, without allocating).
    #[cfg(target_os = "linux")]
    buf: Vec<u8>,
}

impl std::fmt::Debug for Watcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Watcher")
    }
}

#[cfg(target_os = "linux")]
impl Watcher {
    /// A new, empty watch set. `Unsupported` where there is no kernel facility (then poll).
    pub fn new() -> io::Result<Watcher> {
        use std::os::fd::FromRawFd;
        // SAFETY: inotify_init1 takes flags only and returns a new descriptor or -1.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `fd` is a descriptor we own from here on.
        Ok(Watcher {
            fd: unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) },
            buf: vec![0u8; 64 * 1024],
        })
    }

    /// Watches `p` (following symlinks, as GNU tail does). Adding a path twice returns the
    /// same id.
    pub fn add(&mut self, p: &Path, on: WatchOn) -> io::Result<WatchId> {
        use std::os::fd::AsRawFd;
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(p.as_os_str().as_bytes())
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        let mask = match on {
            WatchOn::File => {
                libc::IN_MODIFY | libc::IN_ATTRIB | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF
            }
            WatchOn::Dir => {
                libc::IN_CREATE
                    | libc::IN_MOVED_TO
                    | libc::IN_MOVED_FROM
                    | libc::IN_DELETE
                    | libc::IN_ATTRIB
                    | libc::IN_ONLYDIR
            }
        };
        // SAFETY: `c` is a valid NUL-terminated path and the descriptor is ours.
        let wd = unsafe { libc::inotify_add_watch(self.fd.as_raw_fd(), c.as_ptr(), mask) };
        if wd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(WatchId(wd))
    }

    /// Stops watching `id` (an id the kernel already dropped is not an error).
    pub fn remove(&mut self, id: WatchId) {
        use std::os::fd::AsRawFd;
        // SAFETY: plain syscall on our descriptor; EINVAL for a stale id is ignored.
        unsafe {
            libc::inotify_rm_watch(self.fd.as_raw_fd(), id.0);
        }
    }

    /// Waits up to `timeout` for events; an empty list means the time ran out. A signal
    /// interrupting the wait also returns an empty list (the caller checks cancellation).
    pub fn wait(&mut self, timeout: Duration) -> io::Result<Vec<WatchEvent>> {
        use std::os::fd::AsRawFd;
        let fd = self.fd.as_raw_fd();
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: one valid pollfd.
        let n = unsafe { libc::poll(&mut pfd, 1, ms) };
        if n < 0 {
            let e = io::Error::last_os_error();
            return if e.kind() == io::ErrorKind::Interrupted {
                Ok(Vec::new())
            } else {
                Err(e)
            };
        }
        let mut out = Vec::new();
        if n == 0 {
            return Ok(out);
        }
        let buf = &mut self.buf;
        loop {
            // SAFETY: reading into our own buffer of the given length.
            let r = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if r < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::Interrupted {
                    break;
                }
                return Err(e);
            }
            if r == 0 {
                break;
            }
            parse_events(&buf[..r as usize], &mut out);
        }
        Ok(out)
    }
}

/// Decodes a buffer of `struct inotify_event` records.
#[cfg(target_os = "linux")]
fn parse_events(mut b: &[u8], out: &mut Vec<WatchEvent>) {
    use std::os::unix::ffi::OsStrExt;
    const HDR: usize = std::mem::size_of::<libc::inotify_event>();
    while b.len() >= HDR {
        // SAFETY: the kernel writes whole records; read_unaligned copes with the buffer's
        // alignment.
        let ev: libc::inotify_event = unsafe { std::ptr::read_unaligned(b.as_ptr().cast()) };
        let len = ev.len as usize;
        let Some(rest) = b.get(HDR..HDR + len) else {
            break;
        };
        let name = if len > 0 {
            let end = rest.iter().position(|&c| c == 0).unwrap_or(rest.len());
            Some(std::ffi::OsStr::from_bytes(&rest[..end]).to_os_string())
        } else {
            None
        };
        let m = ev.mask;
        out.push(WatchEvent {
            id: WatchId(ev.wd),
            name,
            modified: m & libc::IN_MODIFY != 0,
            attrib: m & libc::IN_ATTRIB != 0,
            deleted: m & (libc::IN_DELETE_SELF | libc::IN_DELETE) != 0,
            moved: m & (libc::IN_MOVE_SELF | libc::IN_MOVED_FROM | libc::IN_MOVED_TO) != 0,
            created: m & (libc::IN_CREATE | libc::IN_MOVED_TO) != 0,
            ignored: m & libc::IN_IGNORED != 0,
        });
        b = &b[HDR + len..];
    }
}

#[cfg(not(target_os = "linux"))]
impl Watcher {
    /// No kernel facility on this platform: poll at the `-s` interval instead.
    pub fn new() -> io::Result<Watcher> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
    pub fn add(&mut self, _: &Path, _: WatchOn) -> io::Result<WatchId> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
    pub fn remove(&mut self, _: WatchId) {}
    pub fn wait(&mut self, timeout: Duration) -> io::Result<Vec<WatchEvent>> {
        std::thread::sleep(timeout);
        Ok(Vec::new())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn append_truncate_and_rotation_are_reported() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("log");
        std::fs::write(&p, b"a\n").unwrap();
        let mut w = Watcher::new().unwrap();
        let f = w.add(&p, WatchOn::File).unwrap();
        let dir = w.add(d.path(), WatchOn::Dir).unwrap();
        assert_eq!(w.add(&p, WatchOn::File).unwrap(), f, "same path, same id");
        // nothing yet: the timeout runs out
        assert!(w.wait(Duration::from_millis(20)).unwrap().is_empty());
        std::fs::OpenOptions::new()
            .append(true)
            .open(&p)
            .unwrap()
            .write_all(b"b\n")
            .unwrap();
        let ev = w.wait(Duration::from_secs(2)).unwrap();
        assert!(ev.iter().any(|e| e.id == f && e.modified), "{ev:?}");
        // rotation: the file moves away, a new one takes its name
        std::fs::rename(&p, d.path().join("log.1")).unwrap();
        std::fs::write(&p, b"c\n").unwrap();
        let mut ev = w.wait(Duration::from_secs(2)).unwrap();
        ev.extend(w.wait(Duration::from_millis(50)).unwrap());
        assert!(ev.iter().any(|e| e.id == f && e.moved), "{ev:?}");
        assert!(
            ev.iter()
                .any(|e| e.id == dir && e.created && e.name.as_deref() == Some("log".as_ref())),
            "{ev:?}"
        );
        w.remove(f);
    }

    #[test]
    fn deleting_a_watched_file_drops_its_watch() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x");
        std::fs::write(&p, b"").unwrap();
        let mut w = Watcher::new().unwrap();
        let f = w.add(&p, WatchOn::File).unwrap();
        std::fs::remove_file(&p).unwrap();
        let mut ev = w.wait(Duration::from_secs(2)).unwrap();
        ev.extend(w.wait(Duration::from_millis(50)).unwrap());
        assert!(
            ev.iter().any(|e| e.id == f && (e.deleted || e.attrib)),
            "{ev:?}"
        );
        assert!(ev.iter().any(|e| e.id == f && e.ignored), "{ev:?}");
    }
}
