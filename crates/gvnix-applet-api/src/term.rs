//! Terminals (api-0.136, `stty`): a terminal's settings and window size, read and set
//! through the stage's policy.
//!
//! - [`RunCtx::terminal`] opens one: the stage's standard input, or a device by name
//!   (`stty -F`; opening it is checked as a Read of that path).
//! - Changing it ([`Terminal::set`], [`Terminal::set_size`]) is checked as a Write of the
//!   terminal's path (`/dev/pts/3`, or `/dev/stdin` for a terminal without a name): a policy
//!   that refuses writes there refuses `stty raw` there.
//! - The mode and control-character names are GNU `stty`'s ([`term_flag`], [`term_char`]);
//!   the combinations (`raw`, `sane`, `evenp`, …) are the applet's.
//!
//! **Test fence:** with `GVNIX_TEST_TERM_ONLY=PATH[:PATH…]` in the stage environment, only
//! the terminals named there can be opened (empty: none). xtask's runner sets it for every
//! case; every in-process run of [`crate::testing`] is fenced the same way without the
//! variable (none unless the test names one), so a test or a fuzz input (`-F /dev/pts/0 raw`)
//! can never reach a terminal someone is using; a test makes its own with
//! [`crate::testing::Pty`] and passes [`crate::testing::Pty::env`].

use crate::RunCtx;
use crate::fs::AuthFs;
use gvnix_core::ActionClass;
use gvnix_sys::term::{self as sys, TermFd};
pub use gvnix_sys::term::{TERM_DISABLED, TermField, TermSettings, term_char, term_flag};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// Which terminal [`RunCtx::terminal`] opens.
pub enum TermTarget<'a> {
    /// The stage's standard input. Pass [`crate::ParseCtx::stdin_tty`]: a stage that reads
    /// a pipe or a `<` file is not on a terminal even when the process's stdin is one.
    Stdin { stage_reads_terminal: bool },
    /// A device by name (`stty -F DEVICE`), resolved against the stage's directory.
    Device(&'a Path),
}

/// An open terminal (api-0.136).
pub struct Terminal<'c> {
    file: Option<File>,
    path: PathBuf,
    fs: &'c AuthFs,
}

impl Terminal<'_> {
    /// The terminal's path: the device as resolved, or the name of the terminal on stdin.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn fd(&self) -> TermFd<'_> {
        match &self.file {
            Some(f) => TermFd::File(f),
            None => TermFd::Stdin,
        }
    }

    /// Its settings (`tcgetattr`).
    pub fn get(&self) -> io::Result<TermSettings> {
        sys::term_get(self.fd())
    }

    /// Sets them (`tcsetattr`; `drain`: after pending output is written, GNU's default).
    /// Checked as a Write of [`Terminal::path`]. The kernel may take only part of a
    /// request: [`Terminal::get`] again to know.
    pub fn set(&self, s: &TermSettings, drain: bool) -> io::Result<()> {
        self.fs.check(&self.path, ActionClass::Write)?;
        sys::term_set(self.fd(), s, drain)
    }

    /// The window size, `(rows, columns)`.
    pub fn size(&self) -> io::Result<(u16, u16)> {
        sys::term_winsize(self.fd())
    }

    /// Sets the window size. Checked as a Write of [`Terminal::path`].
    pub fn set_size(&self, rows: u16, cols: u16) -> io::Result<()> {
        self.fs.check(&self.path, ActionClass::Write)?;
        sys::term_set_winsize(self.fd(), rows, cols)
    }
}

impl RunCtx {
    /// Opens a terminal (api-0.136): see [`crate::term`]. Not a terminal: `ENOTTY`
    /// ("Inappropriate ioctl for device"), as `tcgetattr` answers.
    pub fn terminal(&self, t: TermTarget<'_>) -> io::Result<Terminal<'_>> {
        let fs = self.fs();
        let (file, path) = match t {
            TermTarget::Stdin {
                stage_reads_terminal,
            } => {
                if !stage_reads_terminal {
                    return Err(io::Error::from_raw_os_error(ENOTTY));
                }
                let name = sys::term_name(TermFd::Stdin)?;
                if name.is_none() {
                    // not a terminal at all: the same answer as tcgetattr's
                    sys::term_get(TermFd::Stdin)?;
                }
                (None, name.unwrap_or_else(|| PathBuf::from("/dev/stdin")))
            }
            TermTarget::Device(p) => {
                let abs = fs.check(p, ActionClass::Read)?;
                self.term_fence(&abs)?;
                (Some(sys::open_terminal(&abs)?), abs)
            }
        };
        if file.is_none() {
            self.term_fence(&path)?;
        }
        Ok(Terminal { file, path, fs })
    }

    fn term_fence(&self, p: &Path) -> io::Result<()> {
        let only = match self.env("GVNIX_TEST_TERM_ONLY") {
            Some(v) => v.to_string_lossy(),
            None if self.term_fenced() => "".into(),
            None => return Ok(()),
        };
        if only.split(':').any(|o| !o.is_empty() && Path::new(o) == p) {
            return Ok(());
        }
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{}: not a test terminal (GVNIX_TEST_TERM_ONLY)",
                p.display()
            ),
        ))
    }
}

/// `ENOTTY` (25 on Linux, macOS and the BSDs; terminals are Unix-only here, 02 §11).
const ENOTTY: i32 = 25;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Pty;
    use std::ffi::OsString;
    use std::sync::Arc;

    fn ctx(env: &[(&str, &str)]) -> RunCtx {
        RunCtx::new(
            PathBuf::from("/"),
            env.iter()
                .map(|(k, v)| (OsString::from(k), OsString::from(v)))
                .collect(),
            42,
            Arc::default(),
        )
    }

    #[test]
    fn a_stage_not_reading_a_terminal_gets_enotty() {
        let c = ctx(&[]);
        let e = c
            .terminal(TermTarget::Stdin {
                stage_reads_terminal: false,
            })
            .err()
            .unwrap();
        assert_eq!(e.raw_os_error(), Some(ENOTTY));
    }

    #[test]
    fn the_fence_admits_only_the_listed_terminals() {
        let p = Pty::new();
        let other = Pty::new();
        let (k, v) = p.env();
        let c = ctx(&[(k, v)]);
        let e = c
            .terminal(TermTarget::Device(Path::new(other.path())))
            .err()
            .unwrap();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        assert!(e.to_string().contains("not a test terminal"), "{e}");
        // empty: none at all
        let none = ctx(&[("GVNIX_TEST_TERM_ONLY", "")]);
        assert!(
            none.terminal(TermTarget::Device(Path::new(p.path())))
                .is_err()
        );
        // an in-process test run is fenced without the variable (env/printenv see none)
        let fenced = ctx(&[]).with_term_fence();
        assert!(fenced.env("GVNIX_TEST_TERM_ONLY").is_none());
        let e = fenced
            .terminal(TermTarget::Device(Path::new(p.path())))
            .err()
            .unwrap();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        // listed: opens, reads, sets
        let t = c.terminal(TermTarget::Device(Path::new(p.path()))).unwrap();
        assert_eq!(t.path(), Path::new(p.path()));
        let mut s = t.get().unwrap();
        let (_, echo, _) = term_flag("echo").unwrap();
        s.lflag &= !echo;
        t.set(&s, true).unwrap();
        assert_eq!(p.settings().lflag & echo, 0);
        t.set_size(30, 100).unwrap();
        assert_eq!(p.size(), (30, 100));
        assert_eq!(t.size().unwrap(), (30, 100));
    }

    #[test]
    fn the_policy_decides_opening_a_device() {
        let p = Pty::new();
        let (k, v) = p.env();
        let c = ctx(&[(k, v)]).with_authz(Arc::new(crate::auth::Authz::deny_all()));
        let e = c
            .terminal(TermTarget::Device(Path::new(p.path())))
            .err()
            .unwrap();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    }
}
