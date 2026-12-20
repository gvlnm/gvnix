//! Terminal settings (api-0.136, `stty`): a terminal's `struct termios` and window size, read
//! and set, and the names of its modes as GNU `stty` spells them. Linux only for now: on
//! another platform every name is unknown and every call is `Unsupported`.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// The member of `struct termios` a mode lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermField {
    Control,
    Input,
    Output,
    Local,
}

/// A terminal's settings as the kernel holds them: the four flag words, the line
/// discipline and the control characters (`NCCS` of them), as `tcgetattr` gives them. The
/// output speed is part of `cflag` (Linux: `CBAUD`); [`TermSettings::speeds`] decodes it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TermSettings {
    pub iflag: u64,
    pub oflag: u64,
    pub cflag: u64,
    pub lflag: u64,
    pub line: u8,
    pub cc: Vec<u8>,
}

impl TermSettings {
    pub fn field(&self, f: TermField) -> u64 {
        match f {
            TermField::Control => self.cflag,
            TermField::Input => self.iflag,
            TermField::Output => self.oflag,
            TermField::Local => self.lflag,
        }
    }

    pub fn field_mut(&mut self, f: TermField) -> &mut u64 {
        match f {
            TermField::Control => &mut self.cflag,
            TermField::Input => &mut self.iflag,
            TermField::Output => &mut self.oflag,
            TermField::Local => &mut self.lflag,
        }
    }

    /// `(input, output)` speeds in baud, as glibc's `cfgetispeed`/`cfgetospeed` read them:
    /// the input speed is the output speed unless glibc's private `IBAUD0` bit says 0.
    /// `None` for a speed code this table does not know.
    pub fn speeds(&self) -> (Option<u32>, Option<u32>) {
        imp::speeds(self)
    }
}

/// GNU `stty`'s name for a mode bit, with its member, its bits and the mask of the bits it
/// shares a group with (`cs7`: `CS7` within `CSIZE`; 0 for a single bit). Aliases (`hup`,
/// `tandem`, `crterase`, `prterase`, `ctlecho`, `crtkill`) answer as the mode they name.
/// `None`: not a mode on this platform.
pub fn term_flag(name: &str) -> Option<(TermField, u64, u64)> {
    imp::term_flag(name)
}

/// The index in [`TermSettings::cc`] of a control character GNU `stty` names (`intr`,
/// `erase`, …, `discard` and its old name `flush`, `min`, `time`). `None`: not on this
/// platform.
pub fn term_char(name: &str) -> Option<usize> {
    imp::term_char(name)
}

/// The value that disables a control character (`_POSIX_VDISABLE`).
pub const TERM_DISABLED: u8 = 0;

/// The terminal to work on: the process's standard input, or a device opened with
/// [`open_terminal`].
pub enum TermFd<'a> {
    Stdin,
    File(&'a File),
}

/// `tcgetattr`.
pub fn term_get(fd: TermFd<'_>) -> io::Result<TermSettings> {
    imp::term_get(fd)
}

/// `tcsetattr`, after output drains (`TCSADRAIN`) or at once (`TCSANOW`). Starts from the
/// terminal's current settings and replaces the flags, line discipline and control
/// characters, so a member this type does not carry is kept. The kernel may take only part
/// of a request: read the settings again to know.
pub fn term_set(fd: TermFd<'_>, s: &TermSettings, drain: bool) -> io::Result<()> {
    imp::term_set(fd, s, drain)
}

/// The window size, `(rows, columns)` (`TIOCGWINSZ`).
pub fn term_winsize(fd: TermFd<'_>) -> io::Result<(u16, u16)> {
    imp::term_winsize(fd)
}

/// Sets the window size (`TIOCSWINSZ`); the pixel sizes are kept.
pub fn term_set_winsize(fd: TermFd<'_>, rows: u16, cols: u16) -> io::Result<()> {
    imp::term_set_winsize(fd, rows, cols)
}

/// Opens a terminal device for `stty -F`: read-only and non-blocking, as GNU's `stty` (a
/// serial line without carrier does not hang the open), then blocking again; never as the
/// controlling terminal (`O_NOCTTY`).
pub fn open_terminal(p: &Path) -> io::Result<File> {
    imp::open_terminal(p)
}

/// The name of the terminal `fd` is (`ttyname`), when it has one.
pub fn term_name(fd: TermFd<'_>) -> io::Result<Option<PathBuf>> {
    imp::term_name(fd)
}

/// A new pseudo-terminal for tests (`openpty`): `(controller, terminal, terminal's path)`,
/// its window 24 rows by 80 columns.
pub fn open_pty() -> io::Result<(File, File, PathBuf)> {
    imp::open_pty()
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{TermFd, TermField, TermSettings};
    use std::fs::File;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, RawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    fn raw(fd: &TermFd<'_>) -> RawFd {
        match fd {
            TermFd::Stdin => libc::STDIN_FILENO,
            TermFd::File(f) => f.as_raw_fd(),
        }
    }

    /// The mode constants as one type: musl's `libc` types a few delay values (`CR1`, `TAB1`,
    /// …) as `c_int` where glibc's are `tcflag_t`.
    fn w<T: Into<i64>>(v: T) -> libc::tcflag_t {
        v.into() as libc::tcflag_t
    }

    pub fn term_flag(name: &str) -> Option<(TermField, u64, u64)> {
        use TermField::*;
        let (f, bits, mask): (TermField, libc::tcflag_t, libc::tcflag_t) = match name {
            "parenb" => (Control, w(libc::PARENB), 0),
            "parodd" => (Control, w(libc::PARODD), 0),
            "cmspar" => (Control, w(libc::CMSPAR), 0),
            "cs5" => (Control, w(libc::CS5), libc::CSIZE),
            "cs6" => (Control, w(libc::CS6), libc::CSIZE),
            "cs7" => (Control, w(libc::CS7), libc::CSIZE),
            "cs8" => (Control, w(libc::CS8), libc::CSIZE),
            "hupcl" | "hup" => (Control, w(libc::HUPCL), 0),
            "cstopb" => (Control, w(libc::CSTOPB), 0),
            "cread" => (Control, w(libc::CREAD), 0),
            "clocal" => (Control, w(libc::CLOCAL), 0),
            "crtscts" => (Control, w(libc::CRTSCTS), 0),

            "ignbrk" => (Input, w(libc::IGNBRK), 0),
            "brkint" => (Input, w(libc::BRKINT), 0),
            "ignpar" => (Input, w(libc::IGNPAR), 0),
            "parmrk" => (Input, w(libc::PARMRK), 0),
            "inpck" => (Input, w(libc::INPCK), 0),
            "istrip" => (Input, w(libc::ISTRIP), 0),
            "inlcr" => (Input, w(libc::INLCR), 0),
            "igncr" => (Input, w(libc::IGNCR), 0),
            "icrnl" => (Input, w(libc::ICRNL), 0),
            "ixon" => (Input, w(libc::IXON), 0),
            "ixoff" | "tandem" => (Input, w(libc::IXOFF), 0),
            "iuclc" => (Input, w(libc::IUCLC), 0),
            "ixany" => (Input, w(libc::IXANY), 0),
            "imaxbel" => (Input, w(libc::IMAXBEL), 0),
            "iutf8" => (Input, w(libc::IUTF8), 0),

            "opost" => (Output, w(libc::OPOST), 0),
            "olcuc" => (Output, w(libc::OLCUC), 0),
            "ocrnl" => (Output, w(libc::OCRNL), 0),
            "onlcr" => (Output, w(libc::ONLCR), 0),
            "onocr" => (Output, w(libc::ONOCR), 0),
            "onlret" => (Output, w(libc::ONLRET), 0),
            "ofill" => (Output, w(libc::OFILL), 0),
            "ofdel" => (Output, w(libc::OFDEL), 0),
            "nl1" => (Output, w(libc::NL1), libc::NLDLY),
            "nl0" => (Output, w(libc::NL0), libc::NLDLY),
            "cr3" => (Output, w(libc::CR3), libc::CRDLY),
            "cr2" => (Output, w(libc::CR2), libc::CRDLY),
            "cr1" => (Output, w(libc::CR1), libc::CRDLY),
            "cr0" => (Output, w(libc::CR0), libc::CRDLY),
            "tab3" => (Output, w(libc::TAB3), libc::TABDLY),
            "tab2" => (Output, w(libc::TAB2), libc::TABDLY),
            "tab1" => (Output, w(libc::TAB1), libc::TABDLY),
            "tab0" => (Output, w(libc::TAB0), libc::TABDLY),
            "bs1" => (Output, w(libc::BS1), libc::BSDLY),
            "bs0" => (Output, w(libc::BS0), libc::BSDLY),
            "vt1" => (Output, w(libc::VT1), libc::VTDLY),
            "vt0" => (Output, w(libc::VT0), libc::VTDLY),
            "ff1" => (Output, w(libc::FF1), libc::FFDLY),
            "ff0" => (Output, w(libc::FF0), libc::FFDLY),

            "isig" => (Local, w(libc::ISIG), 0),
            "icanon" => (Local, w(libc::ICANON), 0),
            "iexten" => (Local, w(libc::IEXTEN), 0),
            "echo" => (Local, w(libc::ECHO), 0),
            "echoe" | "crterase" => (Local, w(libc::ECHOE), 0),
            "echok" => (Local, w(libc::ECHOK), 0),
            "echonl" => (Local, w(libc::ECHONL), 0),
            "noflsh" => (Local, w(libc::NOFLSH), 0),
            "xcase" => (Local, w(libc::XCASE), 0),
            "tostop" => (Local, w(libc::TOSTOP), 0),
            "echoprt" | "prterase" => (Local, w(libc::ECHOPRT), 0),
            "echoctl" | "ctlecho" => (Local, w(libc::ECHOCTL), 0),
            "echoke" | "crtkill" => (Local, w(libc::ECHOKE), 0),
            "flusho" => (Local, w(libc::FLUSHO), 0),
            "extproc" => (Local, w(libc::EXTPROC), 0),
            _ => return None,
        };
        Some((f, u64::from(bits), u64::from(mask)))
    }

    pub fn term_char(name: &str) -> Option<usize> {
        Some(match name {
            "intr" => libc::VINTR,
            "quit" => libc::VQUIT,
            "erase" => libc::VERASE,
            "kill" => libc::VKILL,
            "eof" => libc::VEOF,
            "eol" => libc::VEOL,
            "eol2" => libc::VEOL2,
            "swtch" => libc::VSWTC,
            "start" => libc::VSTART,
            "stop" => libc::VSTOP,
            "susp" => libc::VSUSP,
            "rprnt" => libc::VREPRINT,
            "werase" => libc::VWERASE,
            "lnext" => libc::VLNEXT,
            "flush" | "discard" => libc::VDISCARD,
            "min" => libc::VMIN,
            "time" => libc::VTIME,
            _ => return None,
        })
    }

    /// glibc's private bit in `c_iflag`: the input speed is 0 (`cfsetispeed(…, 0)`).
    const IBAUD0: u64 = 0o20000000000;

    pub fn speeds(s: &TermSettings) -> (Option<u32>, Option<u32>) {
        let code = s.cflag & u64::from(libc::CBAUD | libc::CBAUDEX);
        let out = baud(code);
        let input = if s.iflag & IBAUD0 != 0 { Some(0) } else { out };
        (input, out)
    }

    fn baud(code: u64) -> Option<u32> {
        const TABLE: &[(libc::speed_t, u32)] = &[
            (libc::B0, 0),
            (libc::B50, 50),
            (libc::B75, 75),
            (libc::B110, 110),
            (libc::B134, 134),
            (libc::B150, 150),
            (libc::B200, 200),
            (libc::B300, 300),
            (libc::B600, 600),
            (libc::B1200, 1200),
            (libc::B1800, 1800),
            (libc::B2400, 2400),
            (libc::B4800, 4800),
            (libc::B9600, 9600),
            (libc::B19200, 19200),
            (libc::B38400, 38400),
            (libc::B57600, 57600),
            (libc::B115200, 115_200),
            (libc::B230400, 230_400),
            (libc::B460800, 460_800),
            (libc::B500000, 500_000),
            (libc::B576000, 576_000),
            (libc::B921600, 921_600),
            (libc::B1000000, 1_000_000),
            (libc::B1152000, 1_152_000),
            (libc::B1500000, 1_500_000),
            (libc::B2000000, 2_000_000),
            (libc::B2500000, 2_500_000),
            (libc::B3000000, 3_000_000),
            (libc::B3500000, 3_500_000),
            (libc::B4000000, 4_000_000),
        ];
        TABLE
            .iter()
            .find(|(c, _)| u64::from(*c) == code)
            .map(|(_, b)| *b)
    }

    fn get_raw(fd: RawFd) -> io::Result<libc::termios> {
        // SAFETY: tcgetattr fills the termios we own; on failure it is not read.
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(fd, &mut t) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(t)
    }

    pub fn term_get(fd: TermFd<'_>) -> io::Result<TermSettings> {
        let t = get_raw(raw(&fd))?;
        Ok(TermSettings {
            iflag: u64::from(t.c_iflag),
            oflag: u64::from(t.c_oflag),
            cflag: u64::from(t.c_cflag),
            lflag: u64::from(t.c_lflag),
            line: t.c_line,
            cc: t.c_cc.to_vec(),
        })
    }

    fn word(v: u64, what: &str) -> io::Result<libc::tcflag_t> {
        libc::tcflag_t::try_from(v).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{what} {v:#x} does not fit"),
            )
        })
    }

    pub fn term_set(fd: TermFd<'_>, s: &TermSettings, drain: bool) -> io::Result<()> {
        let fd = raw(&fd);
        let mut t = get_raw(fd)?;
        t.c_iflag = word(s.iflag, "iflag")?;
        t.c_oflag = word(s.oflag, "oflag")?;
        t.c_cflag = word(s.cflag, "cflag")?;
        t.c_lflag = word(s.lflag, "lflag")?;
        t.c_line = s.line;
        if s.cc.len() != t.c_cc.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} control characters, not {}", s.cc.len(), t.c_cc.len()),
            ));
        }
        t.c_cc.copy_from_slice(&s.cc);
        let how = if drain {
            libc::TCSADRAIN
        } else {
            libc::TCSANOW
        };
        // SAFETY: tcsetattr reads the termios we own.
        if unsafe { libc::tcsetattr(fd, how, &t) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn winsize(fd: RawFd) -> io::Result<libc::winsize> {
        // SAFETY: TIOCGWINSZ writes one winsize into the struct we own.
        let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
        if unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(ws)
    }

    pub fn term_winsize(fd: TermFd<'_>) -> io::Result<(u16, u16)> {
        let ws = winsize(raw(&fd))?;
        Ok((ws.ws_row, ws.ws_col))
    }

    pub fn term_set_winsize(fd: TermFd<'_>, rows: u16, cols: u16) -> io::Result<()> {
        let fd = raw(&fd);
        let mut ws = winsize(fd)?;
        ws.ws_row = rows;
        ws.ws_col = cols;
        // SAFETY: TIOCSWINSZ reads one winsize from the struct we own.
        if unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &ws) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn open_terminal(p: &Path) -> io::Result<File> {
        use std::os::unix::fs::OpenOptionsExt;
        let f = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
            .open(p)?;
        let fd = f.as_raw_fd();
        // SAFETY: fcntl on a descriptor we own; F_GETFL/F_SETFL touch only its flags.
        let fl = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if fl < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, fl & !libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(f)
    }

    pub fn term_name(fd: TermFd<'_>) -> io::Result<Option<PathBuf>> {
        let mut buf = vec![0u8; 4096];
        // SAFETY: ttyname_r writes at most buf.len() bytes, NUL included, into buf.
        let r = unsafe { libc::ttyname_r(raw(&fd), buf.as_mut_ptr().cast(), buf.len()) };
        match r {
            0 => {
                let n = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
                Ok(Some(PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..n]))))
            }
            libc::ENOTTY | libc::EBADF | libc::ENODEV => Ok(None),
            e => Err(io::Error::from_raw_os_error(e)),
        }
    }

    pub fn open_pty() -> io::Result<(File, File, PathBuf)> {
        let (mut m, mut s) = (-1, -1);
        let ws = libc::winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: openpty writes two descriptors into the ints we own; no name buffer and
        // no termios are passed (the kernel's defaults), the winsize is read.
        let r =
            unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null(), &ws) };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: openpty succeeded: both descriptors are open and now owned here only.
        let (m, s) = unsafe { (File::from_raw_fd(m), File::from_raw_fd(s)) };
        for f in [&m, &s] {
            // SAFETY: fcntl on a descriptor we own.
            unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        }
        let path = term_name(TermFd::File(&s))?
            .ok_or_else(|| io::Error::other("the new pseudo-terminal has no name"))?;
        Ok((m, s, path))
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::{TermFd, TermField, TermSettings};
    use std::fs::File;
    use std::io;
    use std::path::{Path, PathBuf};

    fn unsupported() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "terminal settings are not supported on this platform",
        )
    }

    pub fn term_flag(_name: &str) -> Option<(TermField, u64, u64)> {
        None
    }
    pub fn term_char(_name: &str) -> Option<usize> {
        None
    }
    pub fn speeds(_s: &TermSettings) -> (Option<u32>, Option<u32>) {
        (None, None)
    }
    pub fn term_get(_fd: TermFd<'_>) -> io::Result<TermSettings> {
        Err(unsupported())
    }
    pub fn term_set(_fd: TermFd<'_>, _s: &TermSettings, _drain: bool) -> io::Result<()> {
        Err(unsupported())
    }
    pub fn term_winsize(_fd: TermFd<'_>) -> io::Result<(u16, u16)> {
        Err(unsupported())
    }
    pub fn term_set_winsize(_fd: TermFd<'_>, _rows: u16, _cols: u16) -> io::Result<()> {
        Err(unsupported())
    }
    pub fn open_terminal(_p: &Path) -> io::Result<File> {
        Err(unsupported())
    }
    pub fn term_name(_fd: TermFd<'_>) -> io::Result<Option<PathBuf>> {
        Err(unsupported())
    }
    pub fn open_pty() -> io::Result<(File, File, PathBuf)> {
        Err(unsupported())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_new_pty_reads_sets_and_reads_back() {
        let (_m, s, path) = open_pty().unwrap();
        assert!(path.starts_with("/dev/pts/"), "{path:?}");
        let t = term_get(TermFd::File(&s)).unwrap();
        let (_, echo, _) = term_flag("echo").unwrap();
        assert_ne!(t.lflag & echo, 0, "a new pty echoes");
        assert_eq!(term_winsize(TermFd::File(&s)).unwrap(), (24, 80));
        let mut u = t.clone();
        u.lflag &= !echo;
        u.cc[term_char("erase").unwrap()] = 8;
        term_set(TermFd::File(&s), &u, true).unwrap();
        let v = term_get(TermFd::File(&s)).unwrap();
        assert_eq!(v.lflag & echo, 0);
        assert_eq!(v.cc[term_char("erase").unwrap()], 8);
        term_set_winsize(TermFd::File(&s), 50, 132).unwrap();
        assert_eq!(term_winsize(TermFd::File(&s)).unwrap(), (50, 132));
        // the device opens by name too, and is the same terminal
        let f = open_terminal(&path).unwrap();
        assert_eq!(term_get(TermFd::File(&f)).unwrap(), v);
        assert_eq!(speeds_of(&v), (Some(38400), Some(38400)));
    }

    fn speeds_of(t: &TermSettings) -> (Option<u32>, Option<u32>) {
        t.speeds()
    }

    #[test]
    fn names_and_groups() {
        let (f, bits, mask) = term_flag("cs7").unwrap();
        assert_eq!(f, TermField::Control);
        assert_eq!(bits & mask, bits);
        assert_eq!(term_flag("hup"), term_flag("hupcl"));
        assert_eq!(term_flag("raw"), None, "a combination is not a mode");
        assert_eq!(term_char("flush"), term_char("discard"));
        assert_eq!(term_char("dsusp"), None, "not on Linux");
    }

    #[test]
    fn stdin_that_is_not_a_terminal() {
        // cargo test's stdin is not a pty here; whatever it is, a file is not a terminal
        let f = File::open("/proc/self/stat").unwrap();
        let e = term_get(TermFd::File(&f)).unwrap_err();
        assert_eq!(e.raw_os_error(), Some(libc::ENOTTY));
        assert_eq!(term_name(TermFd::File(&f)).unwrap(), None);
    }
}
