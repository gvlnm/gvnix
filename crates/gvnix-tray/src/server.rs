//! The server's process: one line at a time in, one line out (`gvnix serve --help`, `--tray`).

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW};

/// What the server tells, from another thread.
pub enum News {
    Ready,
    /// It ended; its last words, when it had any.
    Ended(Option<String>),
}

fn gvnix() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let gvnix = exe.with_file_name("gvnix.exe");
    if gvnix.is_file() {
        return Ok(gvnix);
    }
    Err(
        "gvnix.exe is not next to gvnix-tray.exe. Unpack the whole download into a folder and \
         start gvnix-tray.exe there."
            .into(),
    )
}

/// A new terminal window with `gvnix sh`, in the user's folder; Windows shows it in the terminal
/// the user has chosen. It is the user's: it stays when the icon goes. `gvnix` works in it, and
/// in what is started from it, without its folder.
pub fn terminal() -> Result<(), String> {
    let gvnix = gvnix()?;
    let mut path: Vec<PathBuf> = gvnix.parent().map(Into::into).into_iter().collect();
    path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let mut c = Command::new(&gvnix);
    c.arg("sh").creation_flags(CREATE_NEW_CONSOLE);
    if let Ok(p) = std::env::join_paths(path) {
        c.env("PATH", p);
    }
    if let Some(home) = std::env::var_os("USERPROFILE").filter(|h| Path::new(h).is_dir()) {
        c.current_dir(home);
    }
    c.spawn()
        .map(drop)
        .map_err(|e| format!("The terminal does not start: {e}"))
}

pub struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    _leash: gvnix_sys::Leash,
}

impl Server {
    /// `tell` is called from other threads, `Ended` last and once.
    pub fn start(open: bool, tell: impl Fn(News) + Send + 'static) -> Result<Server, String> {
        let mut c = Command::new(gvnix()?);
        c.args(["serve", "--tray"]);
        if crate::window::given(crate::window::ALLOW_ROOT) {
            c.arg(crate::window::ALLOW_ROOT);
        }
        if open {
            c.arg("--open");
        }
        let mut child = c
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("gvnix.exe does not start: {e}"))?;
        // without it a server that hangs would outlive the icon
        let leash = match gvnix_sys::Leash::on(&child) {
            Ok(l) => l,
            Err(e) => {
                let _ = child.kill();
                return Err(format!("the server cannot be tied to the icon: {e}"));
            }
        };
        let stdin = child.stdin.take();
        let out = child.stdout.take().expect("piped");
        let err = child.stderr.take().expect("piped");
        let last = std::thread::spawn(move || {
            let lines = BufReader::new(err).lines().map_while(Result::ok);
            lines.filter(|l| !l.trim().is_empty()).last()
        });
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                if l.starts_with("ready ") {
                    tell(News::Ready);
                }
            }
            tell(News::Ended(last.join().ok().flatten()));
        });
        Ok(Server {
            child,
            stdin,
            _leash: leash,
        })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Opens the page. An error means that the server is gone, which `Ended` tells too.
    pub fn open(&mut self) {
        self.ask("open\n");
    }

    /// Opens the page at its settings, once the server is ready.
    pub fn settings(&mut self) {
        self.ask("settings\n");
    }

    fn ask(&mut self, what: &str) {
        if let Some(i) = &mut self.stdin {
            let _ = i.write_all(what.as_bytes()).and_then(|()| i.flush());
        }
    }

    /// Asks the server to end, then makes it.
    pub fn stop(mut self) {
        drop(self.stdin.take());
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(3) {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
    }
}
