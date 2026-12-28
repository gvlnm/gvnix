//! Removing one file that somebody chose from a list: into the desktop's Trash (Windows: the
//! Recycle Bin), or for good. Both take what the file was when it was chosen, and refuse when
//! another one has its place.

use crate::{DirFd, FileKind, FileMeta, open_dir};
use std::ffi::OsStr;
use std::io;
use std::path::Path;

/// What the system calls the place.
pub const TRASH_NAME: &str = if cfg!(windows) {
    "Recycle Bin"
} else {
    "Trash"
};

/// How much more a disk's Trash takes: for a larger file, or many, Windows would destroy it or
/// what is in there already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashRoom {
    /// The disk, to add up the files of each.
    pub disk: String,
    pub bytes: u64,
}

/// Whether the file at `p` (absolute) can go to the Trash: `Err` says why not, `Ok(None)` that
/// it has no limit.
pub fn trash_room(p: &Path) -> Result<Option<TrashRoom>, String> {
    imp::room(p)
}

/// The user's Trash folder, where it is an ordinary folder (Linux).
pub fn trash_folder() -> Option<std::path::PathBuf> {
    imp::folder()
}

/// Moves the file `p` (absolute, its folder without links) to the Trash.
pub fn trash(p: &Path, expect: &FileMeta) -> io::Result<()> {
    let (dir, name) = holds(p, expect)?;
    imp::trash(p, &dir, name)
}

/// Deletes the file `p` for good.
pub fn delete_file(p: &Path, expect: &FileMeta) -> io::Result<()> {
    let (dir, name) = holds(p, expect)?;
    dir.unlink_at(name, false)
}

/// The folder of `p`, held open, when the file in it is still the one expected.
fn holds<'a>(p: &'a Path, expect: &FileMeta) -> io::Result<(DirFd, &'a OsStr)> {
    let (Some(parent), Some(name)) = (p.parent(), p.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let dir = open_dir(parent, false)?;
    let now = dir.stat_at(name, false)?;
    if now.kind != FileKind::File
        || now.identity() != expect.identity()
        || (now.size, now.mtime) != (expect.size, expect.mtime)
    {
        return Err(io::Error::other("it has changed since it was listed"));
    }
    Ok((dir, name))
}

/// The Trash of freedesktop.org, which GNOME, KDE and others share: a folder in the home folder,
/// and one at the top of each other disk.
#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use super::*;
    use std::ffi::OsString;
    use std::fmt::Write as _;
    use std::io::Write as _;
    use std::path::PathBuf;

    struct Place {
        trash: PathBuf,
        /// The disk's top folder: the path is noted from there.
        top: Option<PathBuf>,
    }

    fn dev(p: &Path) -> Option<u64> {
        crate::sys().metadata(p, false).ok()?.dev
    }

    pub fn folder() -> Option<PathBuf> {
        home_trash()
    }

    /// Places that desktops do not count as disks with a Trash, and what lives in memory: what
    /// went to a Trash there would neither be shown nor emptied.
    fn has_none(top: &Path) -> bool {
        const NOT: &[&str] = &[
            "/", "/boot", "/tmp", "/var", "/var/tmp", "/var/log", "/dev/shm",
        ];
        let mounts = crate::sys().mounts().unwrap_or_default();
        let m = crate::mount_for_path(&mounts, top);
        NOT.iter().any(|n| top == Path::new(n))
            || m.is_none_or(|m| {
                m.target != top.as_os_str().as_encoded_bytes()
                    || ["tmpfs", "ramfs", "devtmpfs", "overlay"].contains(&m.fstype.as_str())
            })
    }

    /// The name in the Trash: with `.trashinfo` it must fit into 255 bytes.
    pub(super) fn short(name: &OsStr) -> OsString {
        const MOST: usize = 235;
        match name.to_str() {
            Some(s) if s.len() > MOST => {
                let end = (0..=MOST).rev().find(|&i| s.is_char_boundary(i));
                s[..end.unwrap_or(0)].into()
            }
            Some(_) => name.into(),
            None if name.len() > MOST => "file".into(),
            None => name.into(),
        }
    }

    fn home_trash() -> Option<PathBuf> {
        let set = |k| {
            std::env::var_os(k)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        let data = set("XDG_DATA_HOME").or_else(|| Some(set("HOME")?.join(".local/share")))?;
        Some(data.join("Trash"))
    }

    fn place(p: &Path) -> Result<Place, String> {
        let none = || "this disk has no Trash that you can use".to_string();
        let parent = p.parent().ok_or_else(none)?;
        let d = dev(parent).ok_or_else(none)?;
        let uid = crate::euid().ok_or_else(none)?;
        if let Some(t) = home_trash()
            // it may not exist yet: the first folder above that does says which disk
            && t.ancestors().find_map(dev) == Some(d)
        {
            return Ok(Place {
                trash: t,
                top: None,
            });
        }
        let top = parent
            .ancestors()
            .take_while(|a| dev(a) == Some(d))
            .last()
            .filter(|t| !has_none(t))
            .ok_or_else(none)?;
        // the administrator's folder for all, only when nobody can take another's name in it
        let shared = top.join(".Trash");
        let trash = match crate::sys().metadata(&shared, false) {
            Ok(m) if m.kind == FileKind::Dir && m.mode.is_some_and(|m| m & 0o1000 != 0) => {
                shared.join(uid.to_string())
            }
            _ => top.join(format!(".Trash-{uid}")),
        };
        match crate::sys().metadata(&trash, false) {
            Ok(m) if m.kind == FileKind::Dir && m.uid == Some(uid) => {}
            Ok(_) => return Err(none()),
            Err(_) => trash
                .parent()
                .and_then(|p| crate::sys().access(p, crate::Access::Write).ok())
                .ok_or_else(none)?,
        }
        Ok(Place {
            trash,
            top: Some(top.to_path_buf()),
        })
    }

    pub fn room(p: &Path) -> Result<Option<TrashRoom>, String> {
        place(p).map(|_| None)
    }

    pub fn trash(p: &Path, dir: &DirFd, name: &OsStr) -> io::Result<()> {
        let at = place(p).map_err(io::Error::other)?;
        let (files, info) = (at.trash.join("files"), at.trash.join("info"));
        crate::create_private_dirs(&files)?;
        crate::create_private_dirs(&info)?;
        let files_dir = open_dir(&files, false)?;
        let origin = match &at.top {
            Some(t) => p.strip_prefix(t).unwrap_or(p),
            None => p,
        };
        let text = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            escaped(origin),
            local_now()
        );
        for n in 1..10_000 {
            let mut to = short(name);
            if n > 1 {
                to.push(format!(".{n}"));
            }
            let mut note = to.clone();
            note.push(".trashinfo");
            let note = info.join(note);
            // the note comes first and takes the name: two programs cannot get the same one
            let mut f = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&note)
            {
                Ok(f) => f,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            };
            if files_dir.stat_at(&to, false).is_ok() {
                // a file without a note: keep both
                let _ = std::fs::remove_file(&note);
                continue;
            }
            let moved = f
                .write_all(text.as_bytes())
                .and_then(|()| dir.rename_to(name, &files_dir, &to));
            if moved.is_err() {
                let _ = std::fs::remove_file(&note);
            }
            return moved;
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    /// The path as in a URL.
    pub(super) fn escaped(p: &Path) -> String {
        let mut s = String::new();
        for &b in p.as_os_str().as_encoded_bytes() {
            if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
                s.push(b as char);
            } else {
                let _ = write!(s, "%{b:02X}");
            }
        }
        s
    }

    fn local_now() -> String {
        // SAFETY: `time` takes no pointer here; `localtime_r` writes to `t`, plain numbers.
        let t = unsafe {
            let now = libc::time(std::ptr::null_mut());
            let mut t: libc::tm = std::mem::zeroed();
            libc::localtime_r(&now, &mut t);
            t
        };
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            t.tm_year + 1900,
            t.tm_mon + 1,
            t.tm_mday,
            t.tm_hour,
            t.tm_min,
            t.tm_sec
        )
    }
}

/// The Finder's Trash, by the call that programs with windows use. Foundation is loaded when it
/// is needed: no other command pays for it.
#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::os::unix::ffi::OsStrExt as _;

    type Id = *mut c_void;

    pub fn room(_: &Path) -> Result<Option<TrashRoom>, String> {
        Ok(None)
    }

    pub fn folder() -> Option<std::path::PathBuf> {
        None
    }

    struct ObjC {
        class: unsafe extern "C" fn(*const c_char) -> Id,
        selector: unsafe extern "C" fn(*const c_char) -> Id,
        send: *mut c_void,
        push: unsafe extern "C" fn() -> *mut c_void,
        pop: unsafe extern "C" fn(*mut c_void),
    }

    fn load() -> Option<ObjC> {
        let foundation = c"/System/Library/Frameworks/Foundation.framework/Foundation";
        // SAFETY: the system's own library; each symbol has the type given in <objc/runtime.h>,
        // and is checked for null before it becomes a function.
        unsafe {
            let lib = libc::dlopen(foundation.as_ptr(), libc::RTLD_LAZY);
            if lib.is_null() {
                return None;
            }
            let get = |n: &CStr| {
                let f = libc::dlsym(lib, n.as_ptr());
                (!f.is_null()).then_some(f)
            };
            Some(ObjC {
                class: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const c_char) -> Id>(
                    get(c"objc_getClass")?,
                ),
                selector: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(*const c_char) -> Id,
                >(get(c"sel_registerName")?),
                send: get(c"objc_msgSend")?,
                push: std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> *mut c_void>(
                    get(c"objc_autoreleasePoolPush")?,
                ),
                pop: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void)>(get(
                    c"objc_autoreleasePoolPop",
                )?),
            })
        }
    }

    pub fn trash(p: &Path, _: &DirFd, _: &OsStr) -> io::Result<()> {
        let path = CString::new(p.as_os_str().as_bytes())?;
        let o = load().ok_or_else(|| io::Error::other("the system's Trash cannot be reached"))?;
        // SAFETY: each call has the class, name and types of Apple's documentation; `path` ends
        // with a NUL and outlives the calls; objects live until the pool is popped, and the
        // error's text is copied before that. A message to nil answers nil.
        unsafe {
            let plain =
                std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Id, Id) -> Id>(o.send);
            let url_of = std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Id, Id, *const c_char, u8, Id) -> Id,
            >(o.send);
            let to_trash = std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Id, Id, Id, *mut Id, *mut Id) -> u8,
            >(o.send);
            let nil: Id = std::ptr::null_mut();
            let pool = (o.push)();
            let url = url_of(
                (o.class)(c"NSURL".as_ptr()),
                (o.selector)(
                    c"fileURLWithFileSystemRepresentation:isDirectory:relativeToURL:".as_ptr(),
                ),
                path.as_ptr(),
                0,
                nil,
            );
            let files = plain(
                (o.class)(c"NSFileManager".as_ptr()),
                (o.selector)(c"defaultManager".as_ptr()),
            );
            let mut error = nil;
            let ok = !url.is_null()
                && !files.is_null()
                && to_trash(
                    files,
                    (o.selector)(c"trashItemAtURL:resultingItemURL:error:".as_ptr()),
                    url,
                    std::ptr::null_mut(),
                    &mut error,
                ) != 0;
            let r = if ok {
                Ok(())
            } else {
                let text = plain(error, (o.selector)(c"localizedDescription".as_ptr()));
                let c = plain(text, (o.selector)(c"UTF8String".as_ptr())) as *const c_char;
                Err(io::Error::other(if c.is_null() {
                    "the system did not move it to the Trash".to_string()
                } else {
                    CStr::from_ptr(c).to_string_lossy().into_owned() // lint: allow(lossy) a message
                }))
            };
            (o.pop)(pool);
            r
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::windows::{text, wide};
    use windows_sys::Win32::Storage::FileSystem::{
        GetDriveTypeW, GetVolumeNameForVolumeMountPointW,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW,
    };
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW, SHQUERYRBINFO, SHQueryRecycleBinW,
    };

    pub fn folder() -> Option<std::path::PathBuf> {
        None
    }

    /// What the user's bin on a disk holds now.
    fn held(root: &[u16]) -> Option<u64> {
        // SAFETY: a structure of numbers, all of which may be 0.
        let mut q: SHQUERYRBINFO = unsafe { std::mem::zeroed() };
        q.cbSize = size_of::<SHQUERYRBINFO>() as u32;
        // SAFETY: `root` ends with a NUL and `q` says its size.
        let ok = unsafe { SHQueryRecycleBinW(root.as_ptr(), &mut q) } == 0;
        ok.then_some(u64::try_from(q.i64Size).unwrap_or(0))
    }

    const EXPLORER: &str = r"Software\Microsoft\Windows\CurrentVersion";

    fn number(root: HKEY, key: &str, name: &str) -> Option<u32> {
        let (key, name) = (wide(key), wide(name));
        let (mut n, mut size) = (0u32, 4);
        // SAFETY: both names end with a NUL; `n` has the size given.
        let e = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&raw mut n).cast(),
                &mut size,
            )
        };
        (e == 0).then_some(n)
    }

    /// Windows destroys a file that the bin does not take, or asks in a window that nobody may
    /// see. So its settings are read first.
    pub fn room(p: &Path) -> Result<Option<TrashRoom>, String> {
        const FIXED: u32 = 3;
        // the call for the bin takes no longer path
        if wide(p.as_os_str()).len() > 260 {
            return Err("its path is too long for the Recycle Bin".into());
        }
        let none = || "this disk has no Recycle Bin".to_string();
        let st = crate::statfs(p).map_err(|_| none())?;
        let root = st
            .mount_point
            .and_then(|m| String::from_utf8(m).ok())
            .ok_or_else(none)?;
        let w = wide(&root);
        let mut b = [0u16; 64];
        // SAFETY: `w` ends with a NUL; `b` has the size given, more than the 50 it may need.
        let named = unsafe {
            GetDriveTypeW(w.as_ptr()) == FIXED
                && GetVolumeNameForVolumeMountPointW(w.as_ptr(), b.as_mut_ptr(), b.len() as u32)
                    != 0
        };
        let id = text(&b);
        let id = id.find('{').zip(id.find('}')).map(|(a, z)| &id[a..=z]);
        let (true, Some(id)) = (named, id) else {
            return Err(none());
        };
        let off = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
            .into_iter()
            .any(|h| {
                number(
                    h,
                    &format!(r"{EXPLORER}\Policies\Explorer"),
                    "NoRecycleFiles",
                ) == Some(1)
            });
        let key = format!(r"{EXPLORER}\Explorer\BitBucket\Volume\{id}");
        if off || number(HKEY_CURRENT_USER, &key, "NukeOnDelete") == Some(1) {
            return Err(format!("the Recycle Bin of {root} is turned off"));
        }
        let bytes = match number(HKEY_CURRENT_USER, &key, "MaxCapacity") {
            Some(mb) => u64::from(mb) << 20,
            // not used yet: Windows gives it at least this part of the disk
            None => st.blocks * st.block_size / 20,
        };
        // the bin destroys its oldest files to make room for new ones
        let held =
            held(&w).ok_or_else(|| "the Recycle Bin does not say how full it is".to_string())?;
        Ok(Some(TrashRoom {
            disk: root,
            bytes: bytes.saturating_sub(held),
        }))
    }

    pub fn trash(p: &Path, _: &DirFd, _: &OsStr) -> io::Result<()> {
        match room(p) {
            Err(e) => return Err(io::Error::other(e)),
            Ok(Some(r)) if std::fs::symlink_metadata(p)?.len() > r.bytes => {
                return Err(io::Error::other(
                    "there is no room for it in the Recycle Bin",
                ));
            }
            Ok(_) => {}
        }
        // a list of names, closed by an empty one
        let mut from = wide(p.as_os_str());
        from.push(0);
        // SAFETY: a structure of numbers and pointers, all of which may be 0.
        let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
        op.wFunc = FO_DELETE;
        op.pFrom = from.as_ptr();
        op.fFlags =
            (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING)
                as u16;
        // SAFETY: `op` is complete, and the list in it ends with two NULs and outlives the call.
        let e = unsafe { SHFileOperationW(&mut op) };
        let failed = |s: &str| Err(io::Error::other(s.to_string()));
        match e {
            0 if op.fAnyOperationsAborted != 0 => failed("it was not moved to the Recycle Bin"),
            0 if std::fs::symlink_metadata(p).is_ok() => failed("Windows left it where it is"),
            0 => Ok(()),
            // the call's own numbers, older than those of Windows
            0x78 => Err(io::ErrorKind::PermissionDenied.into()),
            0x71..=0xB7 | 0x402 | 0x10000 | 0x10074 => failed(&format!(
                "Windows could not move it to the Recycle Bin ({e:#x})"
            )),
            e => Err(io::Error::from_raw_os_error(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(std::path::PathBuf);
    impl Dir {
        fn new(n: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("gvnix-trash-{n}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir(&d).unwrap();
            Dir(d.canonicalize().unwrap())
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn meta(p: &Path) -> FileMeta {
        crate::sys().metadata(p, false).unwrap()
    }

    #[test]
    fn deletes_only_the_file_that_was_seen() {
        let d = Dir::new("del");
        let p = d.0.join("a");
        std::fs::write(&p, "one").unwrap();
        let was = meta(&p);
        std::fs::write(&p, "another").unwrap();
        let e = delete_file(&p, &was).unwrap_err();
        assert!(e.to_string().contains("has changed"), "{e}");
        assert!(trash(&p, &was).is_err() && p.exists());
        // a folder, whatever was seen before
        let sub = d.0.join("sub");
        std::fs::create_dir(&sub).unwrap();
        assert!(delete_file(&sub, &meta(&sub)).is_err() && sub.exists());
        delete_file(&p, &meta(&p)).unwrap();
        assert!(!p.exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_path_is_noted_as_in_a_url() {
        assert_eq!(
            imp::escaped(Path::new("/a b/ü%.txt")),
            "/a%20b/%C3%BC%25.txt"
        );
        let s = imp::short(OsStr::new(&"ü".repeat(127)));
        assert_eq!(s.to_str().unwrap().chars().count(), 117);
        assert_eq!(imp::short(OsStr::new("a.txt")), "a.txt");
    }
}
