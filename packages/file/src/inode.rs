//! What a name is, before its content is read. Only regular files are ever opened: a FIFO, a
//! device or a socket is described from its entry.

use std::ffi::OsStr;
use std::fs::{File, Metadata};
use std::io;
use std::path::Path;

/// What there is to say about a name.
pub enum What {
    /// A regular file, open.
    File(File, Metadata),
    /// What came from standard input.
    Bytes(Vec<u8>),
    /// Something that has no content to look at: its MIME type and description.
    Other {
        mime: &'static str,
        description: String,
        size: u64,
    },
    /// The text as `file` has it, the reason, and the size when it is known.
    Bad {
        text: String,
        why: String,
        size: Option<u64>,
    },
}

impl What {
    pub fn size(&self) -> Option<u64> {
        match self {
            What::File(_, m) => Some(m.len()),
            What::Bytes(_) => None,
            What::Other { size, .. } => Some(*size),
            What::Bad { size, .. } => *size,
        }
    }
}

/// The system's words for an error, without Rust's `(os error 2)`.
pub fn error_text(e: &io::Error) -> String {
    let s = e.to_string();
    match s.rfind(" (os error ") {
        Some(i) => s.get(..i).unwrap_or(&s).to_string(),
        None => s,
    }
}

fn bad(name: &OsStr, e: &io::Error, size: Option<u64>) -> What {
    let why = error_text(e);
    let n = crate::text::printable(name.as_encoded_bytes());
    What::Bad {
        text: format!("cannot open `{n}' ({why})"),
        why,
        size,
    }
}

pub fn look(name: &OsStr, follow: bool) -> What {
    let p = Path::new(name);
    let m = match if follow {
        p.metadata()
    } else {
        p.symlink_metadata()
    } {
        Ok(m) => m,
        // `-L` on a link to nothing: it is still a link
        Err(e) if follow && e.kind() == io::ErrorKind::NotFound => match p.symlink_metadata() {
            Ok(m) => m,
            Err(_) => return bad(name, &e, None),
        },
        Err(e) => return bad(name, &e, None),
    };
    if !m.is_file() {
        return other(p, &m);
    }
    match open(p, follow) {
        // looked at again, as the name can have got another file since
        Ok(f) => match f.metadata() {
            Ok(m) if m.is_file() => What::File(f, m),
            Ok(m) => other(p, &m),
            Err(e) => bad(name, &e, None),
        },
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => What::Bad {
            text: "regular file, no read permission".into(),
            why: error_text(&e),
            size: Some(m.len()),
        },
        Err(e) => bad(name, &e, Some(m.len())),
    }
}

/// Does not wait for a FIFO that took the file's place, and follows no link unless asked.
#[cfg(unix)]
fn open(p: &Path, follow: bool) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let link = if follow { 0 } else { libc::O_NOFOLLOW };
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY | link)
        .open(p)
}

#[cfg(not(unix))]
fn open(p: &Path, _: bool) -> io::Result<File> {
    File::open(p)
}

fn other(p: &Path, m: &Metadata) -> What {
    let (mime, text) = kind(p, m);
    What::Other {
        mime,
        description: format!("{}{text}", bits(m)),
        size: m.len(),
    }
}

fn kind(p: &Path, m: &Metadata) -> (&'static str, String) {
    if m.is_dir() {
        return ("inode/directory", "directory".into());
    }
    if m.is_symlink() {
        let to = match std::fs::read_link(p) {
            Ok(t) => crate::text::printable(t.as_os_str().as_encoded_bytes()),
            Err(e) => {
                return (
                    "inode/symlink",
                    format!("unreadable symlink ({})", error_text(&e)),
                );
            }
        };
        let broken = if p.exists() { "" } else { "broken " };
        return ("inode/symlink", format!("{broken}symbolic link to {to}"));
    }
    special(m)
}

#[cfg(unix)]
fn special(m: &Metadata) -> (&'static str, String) {
    use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
    let t = m.file_type();
    // Linux's form of a device number
    let d = m.rdev();
    let major = ((d >> 8) & 0xfff) | ((d >> 32) & !0xfff);
    let minor = (d & 0xff) | ((d >> 12) & !0xff);
    if t.is_char_device() {
        let s = format!("character special ({major}/{minor})");
        ("inode/chardevice", s)
    } else if t.is_block_device() {
        (
            "inode/blockdevice",
            format!("block special ({major}/{minor})"),
        )
    } else if t.is_fifo() {
        ("inode/fifo", "fifo (named pipe)".into())
    } else if t.is_socket() {
        ("inode/socket", "socket".into())
    } else {
        ("application/octet-stream", "unknown".into())
    }
}

#[cfg(not(unix))]
fn special(_: &Metadata) -> (&'static str, String) {
    ("application/octet-stream", "unknown".into())
}

/// `setuid, setgid, sticky, `
#[cfg(unix)]
pub fn bits(m: &Metadata) -> String {
    use std::os::unix::fs::MetadataExt as _;
    // a link's own bits say nothing
    if m.is_symlink() {
        return String::new();
    }
    [
        (0o4000, "setuid, "),
        (0o2000, "setgid, "),
        (0o1000, "sticky, "),
    ]
    .into_iter()
    .filter(|(b, _)| m.mode() & b != 0)
    .map(|(_, s)| s)
    .collect()
}

#[cfg(not(unix))]
pub fn bits(_: &Metadata) -> String {
    String::new()
}
