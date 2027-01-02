//! Running commands for tests: on the host (gvnix side of golden cases) and inside the GNU
//! reference container (GNU side, and `gnu-diff`'s gvnix side), in prepared work dirs.

use anyhow::{Context, Result, bail};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
#[cfg(not(unix))]
use wait_timeout::ChildExt;

/// Pinned clock for tests (06 §2).
pub const TEST_NOW: &str = "2026-01-01T00:00:00Z";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub code: i32,
    pub ms: u128,
    pub timed_out: bool,
    /// The command exited but its stdout or stderr stayed open until the case's timeout:
    /// a process it started outlived it (and was killed with the case's process group).
    pub outlived: bool,
    /// Peak RSS of the process (host runs on Unix), in KiB.
    pub max_rss_kib: Option<u64>,
}

/// One command to run in its own work dir.
#[derive(Debug, Clone)]
pub struct Job {
    pub dir: PathBuf,
    /// Program + args. Program `gvnix` means the gvnix binary under test.
    pub argv: Vec<String>,
    pub stdin: Option<Vec<u8>>,
    pub env: Vec<(String, String)>,
    pub timeout_ms: u64,
    /// Send SIGINT this long after the start (G7 cancellation cases).
    pub signal_after_ms: Option<u64>,
    /// Stop reading stdout after this many bytes and close the pipe, as `| head -c N` does
    /// (the command then sees EPIPE). `None`: read everything.
    pub max_stdout: Option<usize>,
    /// File changes made while the command runs (`during:` in a golden case, for
    /// `tail -f`), at their times after the start, in the job dir.
    pub during: Vec<During>,
    /// stdin is a fresh pseudo-terminal (api-0.136, `stty`): the kernel's default settings,
    /// 24 rows by 80 columns, and the only terminal the case may open
    /// (`GVNIX_TEST_TERM_ONLY`). After the command, the runner appends one line to stdout,
    /// `[pty] SETTINGS ROWS COLS`, SETTINGS as `stty -g` prints them: what it left.
    pub pty: bool,
}

/// One change to the job dir while the command runs.
#[derive(Debug, Clone, PartialEq)]
pub struct During {
    pub after_ms: u64,
    pub op: DuringOp,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DuringOp {
    Append(String, Vec<u8>),
    Write(String, Vec<u8>),
    Truncate(String),
    Rename(String, String),
    Remove(String),
}

/// Applies `steps` in `dir` at their times after `start` (host runs).
fn spawn_during(dir: PathBuf, steps: Vec<During>, start: Instant) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        for s in steps {
            let at = start + Duration::from_millis(s.after_ms);
            if let Some(d) = at.checked_duration_since(Instant::now()) {
                std::thread::sleep(d);
            }
            let p = |f: &str| dir.join(f);
            let _ = match &s.op {
                DuringOp::Append(f, data) => std::fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(p(f))
                    .and_then(|mut h| h.write_all(data)),
                DuringOp::Write(f, data) => std::fs::write(p(f), data),
                DuringOp::Truncate(f) => std::fs::OpenOptions::new()
                    .write(true)
                    .open(p(f))
                    .and_then(|h| h.set_len(0)),
                DuringOp::Rename(a, b) => std::fs::rename(p(a), p(b)),
                DuringOp::Remove(f) => std::fs::remove_file(p(f)),
            };
        }
    })
}

/// The same steps as a background shell job (container runs); data comes from files
/// `<name>.d<i>` written next to the job.
fn during_sh(root: &Path, name: &str, steps: &[During]) -> Result<String> {
    let mut sh = String::from("( ");
    let mut last = 0u64;
    for (i, s) in steps.iter().enumerate() {
        let wait = s.after_ms.saturating_sub(last);
        last = s.after_ms;
        sh.push_str(&format!("sleep {}.{:03}; ", wait / 1000, wait % 1000));
        let q = |f: &str| sh_quote(&format!("/work/{name}/{f}"));
        let data = |d: &[u8]| -> Result<String> {
            let f = format!("{name}.d{i}");
            std::fs::write(root.join(&f), d)?;
            Ok(sh_quote(&format!("/work/{f}")))
        };
        sh.push_str(&match &s.op {
            DuringOp::Append(f, d) => format!("cat {} >> {}; ", data(d)?, q(f)),
            DuringOp::Write(f, d) => format!("cat {} > {}; ", data(d)?, q(f)),
            DuringOp::Truncate(f) => format!(": > {}; ", q(f)),
            DuringOp::Rename(a, b) => format!("mv {} {}; ", q(a), q(b)),
            DuringOp::Remove(f) => format!("rm -f {}; ", q(f)),
        });
    }
    sh.push_str(") & ");
    Ok(sh)
}

/// Deterministic environment shared by every test run (06 §2).
/// The umask of the reference container (`docker run … sh -c umask` → `0022`), which the
/// host side of a golden or differential case runs with as well.
#[cfg(unix)]
pub const REF_UMASK: libc::mode_t = 0o022;

/// `golden --store BACKEND` (F16): the store backend the gvnix side runs with.
pub static STORE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The pinned zone files (`vendor/tzdata/<release>`): `TZDIR` of every test run, on the host
/// and in the reference container (mounted at the same path and at `/usr/share/zoneinfo`).
pub fn tzdata_dir() -> PathBuf {
    crate::ws::root().join("vendor/tzdata/2026f")
}

pub fn base_env(home: &Path, gvnix_home: &Path) -> Vec<(String, String)> {
    let mut v = vec![
        ("LC_ALL".into(), "C.UTF-8".into()),
        ("TZ".into(), "UTC".into()),
        ("TZDIR".into(), tzdata_dir().display().to_string()),
        ("COLUMNS".into(), "80".into()),
        ("GVNIX_TEST_NOW".into(), TEST_NOW.into()),
        ("HOME".into(), home.display().to_string()),
        ("GVNIX_HOME".into(), gvnix_home.display().to_string()),
        ("PATH".into(), "/usr/local/bin:/usr/bin:/bin".into()),
        // api-0.136: no case may open a terminal but its own (`pty: true`), so a case (or
        // a fuzz input) can never change one someone is using
        ("GVNIX_TEST_TERM_ONLY".into(), String::new()),
    ];
    if let Some(store) = STORE.get() {
        v.push(("GVNIX_STORE".into(), store.clone()));
        // a tiny budget makes spill and auto go to disk; sqlite always does, and a tiny
        // page cache would only make its index build crawl (a 1 GiB golden case)
        if store == "spill" || store == "auto" {
            v.push(("GVNIX_STORE_MEMORY".into(), "64K".into()));
        }
    }
    v
}

/// Runs `job` on the host with a cleared environment; `gvnix` resolves to `bin`.
pub fn run_host(job: &Job, bin: &Path) -> Result<Outcome> {
    let home = job.dir.join(".home");
    let uhome = job.dir.join(".gvnix-home");
    std::fs::create_dir_all(&home)?;
    std::fs::create_dir_all(&uhome)?;
    let (prog, args) = job.argv.split_first().context("empty argv")?;
    let program: std::ffi::OsString = if prog == "gvnix" {
        bin.as_os_str().to_owned()
    } else {
        prog.into()
    };
    // Peak RSS: Linux counts the *spawner's* peak into a child's `ru_maxrss`, and a long
    // xtask run (`ci-full`) grows to hundreds of MiB, so measured children would inherit
    // that. Start them through a fresh, small `xtask __rss` process instead. Cases that
    // send a signal are spawned directly (the signal must reach the command itself).
    // Not in xtask's own unit tests: there `current_exe` is the test binary, not xtask.
    let rss_file = (cfg!(target_os = "linux") && !cfg!(test) && job.signal_after_ms.is_none())
        .then(|| job.dir.join(".xtask-rss"));
    let mut cmd = match &rss_file {
        Some(f) => {
            let mut c = Command::new(std::env::current_exe().context("current_exe")?);
            c.arg("__rss").arg(f).arg(&program);
            c
        }
        None => Command::new(&program),
    };
    cmd.args(args).current_dir(&job.dir).env_clear();
    for (k, v) in base_env(&home, &uhome)
        .into_iter()
        .chain(job.env.iter().cloned())
    {
        cmd.env(k, v);
    }
    // `stdin:` is a regular file, as in the reference container (`<"/work/$n.in"`), so
    // recorded and live runs answer the same question: GNU tools behave differently on a
    // seekable stdin (`head -n 1 - -`). An unnamed temp file, so no job dir sees it.
    let pty = if job.pty {
        anyhow::ensure!(job.stdin.is_none(), "a pty case has no stdin data");
        let p = Pty::open()?;
        cmd.env("GVNIX_TEST_TERM_ONLY", &p.path);
        Some(p)
    } else {
        None
    };
    let stdin = match (&job.stdin, &pty) {
        (_, Some(p)) => Stdio::from(p.terminal.try_clone().context("pty")?),
        (Some(data), None) => {
            use std::io::Seek;
            let mut f = tempfile::tempfile().context("stdin temp file")?;
            f.write_all(data).context("writing stdin")?;
            f.rewind().context("rewinding stdin")?;
            Stdio::from(f)
        }
        (None, None) => Stdio::null(),
    };
    // The reference container runs with umask 022 (the image's default), so the host side
    // runs with it too: modes that depend on the umask (`chmod +x`, `mkdir`, `mktemp`)
    // then compare with the recording (chmod's CONTRACT_REQUEST §2).
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: umask(2) is async-signal-safe and touches only the child's state.
        unsafe {
            cmd.pre_exec(|| {
                libc::umask(REF_UMASK);
                Ok(())
            });
        }
        // Its own process group: whatever the case starts and leaves behind is killed with
        // it (`killpg`), and it cannot keep the runner waiting on an open pipe.
        cmd.process_group(0);
    }
    cmd.stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let start = Instant::now();
    let mut child = cmd.spawn().with_context(|| format!("spawning {prog}"))?;
    let during =
        (!job.during.is_empty()).then(|| spawn_during(job.dir.clone(), job.during.clone(), start));
    let mut so = child.stdout.take().context("stdout")?;
    let mut se = child.stderr.take().context("stderr")?;
    let cap = job.max_stdout;
    let ro = std::thread::spawn(move || {
        let mut b = Vec::new();
        match cap {
            None => {
                let _ = so.read_to_end(&mut b);
            }
            Some(n) => {
                let _ = (&mut so).take(n as u64).read_to_end(&mut b);
                drop(so); // the reader stops: the command gets EPIPE
            }
        }
        b
    });
    let re = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = se.read_to_end(&mut b);
        b
    });
    let (code, timed_out, mut max_rss_kib) = wait_child(&mut child, job, start)?;
    if let Some(h) = during {
        let _ = h.join();
    }
    if let Some(f) = &rss_file {
        max_rss_kib = std::fs::read_to_string(f)
            .ok()
            .and_then(|s| s.trim().parse().ok());
        let _ = std::fs::remove_file(f);
    }
    // The case ends when its output closes, not when the command exits: a process it
    // started that still holds stdout or stderr is part of it. Past the case's timeout that
    // is a failure (`outlived`); a timed-out case's leftovers are killed at once.
    let deadline = start + Duration::from_millis(job.timeout_ms);
    let mut outlived = false;
    if timed_out {
        kill_group(&child);
    } else {
        while !(ro.is_finished() && re.is_finished()) {
            if Instant::now() >= deadline {
                outlived = true;
                kill_group(&child);
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let ms = start.elapsed().as_millis();
    let mut stdout = ro.join().unwrap_or_default();
    let stderr = re.join().unwrap_or_default();
    if let Some(p) = &pty {
        stdout.extend_from_slice(p.state()?.as_bytes());
    }
    Ok(Outcome {
        stdout,
        stderr,
        code,
        ms,
        timed_out,
        outlived,
        max_rss_kib,
    })
}

/// A case's pseudo-terminal (`pty: true`).
struct Pty {
    _controller: std::fs::File,
    terminal: std::fs::File,
    path: String,
}

impl Pty {
    #[cfg(target_os = "linux")]
    fn open() -> Result<Pty> {
        use std::os::fd::FromRawFd;
        let (mut m, mut s) = (-1, -1);
        let ws = libc::winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: openpty writes two descriptors into the ints we own and reads the winsize.
        let r =
            unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null(), &ws) };
        anyhow::ensure!(r == 0, "openpty: {}", std::io::Error::last_os_error());
        // SAFETY: both descriptors are open and owned here only.
        let (m, s) = unsafe { (std::fs::File::from_raw_fd(m), std::fs::File::from_raw_fd(s)) };
        use std::os::fd::AsRawFd;
        for f in [&m, &s] {
            // SAFETY: fcntl on a descriptor we own; the child gets the terminal as its stdin
            // only (Stdio dups it), never these.
            unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        }
        let path = std::fs::read_link(format!("/proc/self/fd/{}", s.as_raw_fd()))
            .context("the pty's name")?
            .display()
            .to_string();
        Ok(Pty {
            _controller: m,
            terminal: s,
            path,
        })
    }

    #[cfg(not(target_os = "linux"))]
    fn open() -> Result<Pty> {
        anyhow::bail!("pty cases run on Linux only")
    }

    /// `[pty] SETTINGS ROWS COLS`, SETTINGS as `stty -g` prints them.
    #[cfg(target_os = "linux")]
    fn state(&self) -> Result<String> {
        use std::os::fd::AsRawFd;
        let fd = self.terminal.as_raw_fd();
        // SAFETY: tcgetattr and TIOCGWINSZ fill structs we own.
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        anyhow::ensure!(unsafe { libc::tcgetattr(fd, &mut t) } == 0, "tcgetattr");
        let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
        anyhow::ensure!(
            unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) } == 0,
            "winsize"
        );
        let mut g = format!(
            "{:x}:{:x}:{:x}:{:x}",
            t.c_iflag, t.c_oflag, t.c_cflag, t.c_lflag
        );
        for c in t.c_cc {
            g.push_str(&format!(":{c:x}"));
        }
        Ok(format!("[pty] {g} {} {}\n", ws.ws_row, ws.ws_col))
    }

    #[cfg(not(target_os = "linux"))]
    fn state(&self) -> Result<String> {
        anyhow::bail!("pty cases run on Linux only")
    }
}

/// SIGKILL to the case's process group (its leader is `child`, reaped by now; the group
/// lives on while any member does).
fn kill_group(child: &std::process::Child) {
    #[cfg(unix)]
    // SAFETY: killpg on the group this runner created for the case.
    unsafe {
        libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
    }
    #[cfg(not(unix))]
    let _ = child;
}

/// Waits for `child` with the job's timeout, sending SIGINT at `signal_after_ms`.
/// Returns (exit code, timed out, peak RSS in KiB).
#[cfg(unix)]
fn wait_child(
    child: &mut std::process::Child,
    job: &Job,
    start: Instant,
) -> Result<(i32, bool, Option<u64>)> {
    let pid = child.id() as libc::pid_t;
    let deadline = start + Duration::from_millis(job.timeout_ms);
    let mut signalled = false;
    loop {
        let mut status: libc::c_int = 0;
        // SAFETY: rusage is plain data; wait4 fills it for our own child.
        let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
        // SAFETY: valid pointers to locals; WNOHANG makes this non-blocking.
        let r = unsafe { libc::wait4(pid, &mut status, libc::WNOHANG, &mut ru) };
        if r == pid {
            let code = if libc::WIFEXITED(status) {
                libc::WEXITSTATUS(status)
            } else if libc::WIFSIGNALED(status) {
                128 + libc::WTERMSIG(status)
            } else {
                -1
            };
            // ru_maxrss is KiB on Linux.
            return Ok((code, false, Some(ru.ru_maxrss as u64)));
        }
        if r < 0 {
            let e = std::io::Error::last_os_error();
            anyhow::bail!("wait4: {e}");
        }
        let now = Instant::now();
        if let Some(ms) = job.signal_after_ms
            && !signalled
            && now >= start + Duration::from_millis(ms)
        {
            // SAFETY: sends SIGINT to our own child.
            unsafe { libc::kill(pid, libc::SIGINT) };
            signalled = true;
        }
        if now >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok((124, true, None));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(not(unix))]
fn wait_child(
    child: &mut std::process::Child,
    job: &Job,
    _start: Instant,
) -> Result<(i32, bool, Option<u64>)> {
    let status = child.wait_timeout(Duration::from_millis(job.timeout_ms))?;
    Ok(match status {
        Some(s) => (exit_code(s), false, None),
        None => {
            let _ = child.kill();
            let _ = child.wait();
            (124, true, None)
        }
    })
}

#[cfg(not(unix))]
fn exit_code(s: std::process::ExitStatus) -> i32 {
    s.code().unwrap_or(-1)
}

// ---------------------------------------------------------------------------------------
// GNU reference container
// ---------------------------------------------------------------------------------------

pub fn image_tag() -> Result<String> {
    use sha2::Digest;
    let df = std::fs::read(crate::ws::root().join("tests/gnu-ref/Dockerfile"))?;
    let h = sha2::Sha256::digest(&df);
    Ok(format!("gvnix-gnu-ref:{}", hex(&h[..6])))
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Builds the reference image if needed and checks its package versions against VERSIONS.md.
pub fn ensure_image() -> Result<String> {
    static DONE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if let Some(t) = DONE.get() {
        return Ok(t.clone());
    }
    let tag = image_tag()?;
    let have = Command::new("docker")
        .args(["image", "inspect", &tag])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match have {
        Err(e) => bail!("docker is required for the GNU reference environment: {e}"),
        Ok(s) if !s.success() => {
            let dir = crate::ws::root().join("tests/gnu-ref");
            eprintln!("building GNU reference image {tag} …");
            let ok = Command::new("docker")
                .args(["build", "-q", "-t", &tag])
                .arg(&dir)
                .status()?
                .success();
            if !ok {
                // Older buildx clients can't talk to newer daemons; the classic builder can.
                crate::ws::run(
                    Command::new("docker")
                        .env("DOCKER_BUILDKIT", "0")
                        .args(["build", "-q", "-t", &tag])
                        .arg(&dir),
                )?;
            }
        }
        Ok(_) => {}
    }
    check_versions(&tag)?;
    let _ = DONE.set(tag.clone());
    Ok(tag)
}

/// The reference image in **rootless Podman** (owner, 2026-12-02: no root anywhere), for
/// the two runs that need a capability inside their container (`netdiff`: NET_ADMIN,
/// `proc-race`: SYS_ADMIN). Docker grants those to container root only, which on the system
/// daemon is host root; in rootless Podman container root is the caller. Same Dockerfile and
/// tag as [`ensure_image`], built once into the caller's Podman store.
/// `podman` with the caller's runtime directory: a service (the CI runner) has no login
/// session to set `XDG_RUNTIME_DIR`; the lingering user's `/run/user/<uid>` is it.
fn podman() -> Command {
    let mut c = Command::new("podman");
    podman_env(&mut c);
    c
}

/// [`podman`] for the scratch check (`xtask/src/scratch.rs`).
pub(crate) fn podman_cmd() -> Command {
    podman()
}

/// The environment [`podman`] sets, on any command that runs podman (a script).
pub(crate) fn podman_env(c: &mut Command) {
    // Podman's temporary files (an image copy at commit) go to TMPDIR, else /var/tmp. The CI
    // service runs with PrivateTmp, and rootless podman's pause process keeps the mount
    // namespace it was first started in: once that service run ended its /var/tmp was gone
    // ("mkdir /var/tmp/container_images_storage…: no such file or directory", 2026-12-03).
    // A directory in the user's home is the same in every namespace.
    if let Some(home) = std::env::var_os("HOME") {
        let t = std::path::PathBuf::from(home).join(".cache/gvnix-podman-tmp");
        if std::fs::create_dir_all(&t).is_ok() {
            c.env("TMPDIR", t);
        }
    }
    if std::env::var_os("XDG_RUNTIME_DIR").is_none() {
        let uid = crate::platform::uid_gid();
        let uid = uid.split(':').next().unwrap_or("0");
        let dir = std::path::PathBuf::from(format!("/run/user/{uid}"));
        if dir.is_dir() {
            c.env("XDG_RUNTIME_DIR", dir);
        }
    }
}

/// Rootless podman keeps a pause process per user, and every podman command joins its
/// mount namespace. Started inside a CI run (`PrivateTmp=yes`), that namespace's `/var/tmp`
/// was the run's private one, gone once the run ended: every later build then failed at its
/// commit ("mkdir /var/tmp/container_images_storage…: no such file or directory",
/// 2026-12-03). Such a pause process is reset (`podman system migrate`); a healthy one, and
/// the containers that use it, are left alone.
pub(crate) fn podman_pause_ok() {
    let Some(run) = std::env::var_os("XDG_RUNTIME_DIR").or_else(|| {
        let uid = crate::platform::uid_gid();
        Some(format!("/run/user/{}", uid.split(':').next().unwrap_or("0")).into())
    }) else {
        return;
    };
    let pid_file = std::path::PathBuf::from(run).join("libpod/tmp/pause.pid");
    let Ok(pid) = std::fs::read_to_string(&pid_file) else {
        return; // no pause process yet: the next command starts one where it runs
    };
    // Deleted but still mounted, the directory still lists: only creating in it shows that
    // it is gone (ENOENT), so probe by creating.
    let probe = format!(
        "/proc/{}/root/var/tmp/.gvnix-probe-{}",
        pid.trim(),
        std::process::id()
    );
    if !std::path::Path::new(&format!("/proc/{}", pid.trim())).exists()
        || std::fs::create_dir(&probe).is_ok_and(|()| std::fs::remove_dir(&probe).is_ok())
    {
        return;
    }
    eprintln!("rootless podman: the pause process has lost /var/tmp; resetting it");
    let _ = podman().args(["system", "migrate"]).status();
}

pub fn rootless_image() -> Result<String> {
    static DONE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if let Some(t) = DONE.get() {
        return Ok(t.clone());
    }
    podman_pause_ok();
    let tag = image_tag()?;
    let have = podman().args(["image", "exists", &tag]).status();
    match have {
        Err(e) => bail!(
            "podman (rootless) is required for netdiff and proc-race: {e} (sudo apt-get install podman uidmap)"
        ),
        Ok(s) if !s.success() => {
            let dir = crate::ws::root().join("tests/gnu-ref");
            eprintln!("building GNU reference image {tag} in rootless podman …");
            // not -q: a failed build's own words reach the log (the CI user's first build)
            crate::ws::run(podman().args(["build", "-t", &tag]).arg(&dir))?;
        }
        Ok(_) => {}
    }
    let _ = DONE.set(tag.clone());
    Ok(tag)
}

/// `podman run --rm --user 0` on [`rootless_image`]: root inside, the caller on the host.
pub fn rootless_run() -> Result<(Command, String)> {
    let tag = rootless_image()?;
    let mut c = podman();
    c.args(["run", "--rm", "--user", "0"]);
    Ok((c, tag))
}

/// Every container that runs a command (GNU or gvnix) gets this hostname, so the two sides
/// of a differential run share one `uname -n` (uname's CONTRACT_REQUEST 2).
pub const REF_HOSTNAME: &str = "gvnix-ref";

fn check_versions(tag: &str) -> Result<()> {
    let out = Command::new("docker")
        .args([
            "run",
            "--rm",
            "--network",
            "none",
            "--user",
            &crate::platform::uid_gid(),
            tag,
            "dpkg-query",
            "-W",
            "-f",
            "${Package} ${Version}\\n",
            "coreutils",
            "findutils",
            "grep",
            "sed",
            "gzip",
            "tar",
            "util-linux",
            "procps",
            "iproute2",
            "net-tools",
            "iputils-ping",
            "socat",
            "sysvinit-utils",
            "plocate",
            "faketime",
            "libfaketime",
            "hyperfine",
            "time",
        ])
        .output()?;
    let got = String::from_utf8_lossy(&out.stdout);
    let md = std::fs::read_to_string(crate::ws::root().join("tests/gnu-ref/VERSIONS.md"))?;
    for row in crate::spec::table_rows(&md) {
        if row.len() < 2 {
            continue;
        }
        let want = format!("{} {}", row[0], row[1]);
        if !got.lines().any(|l| l.trim() == want) {
            bail!("GNU reference image {tag}: expected `{want}` (VERSIONS.md), image has:\n{got}");
        }
    }
    Ok(())
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// `GVNIX_TEST_NOW` (RFC 3339 in UTC, `2026-01-01T00:00:00Z`) as seconds since the epoch.
pub fn test_now_epoch(now: &str) -> Result<i64> {
    let b = now.as_bytes();
    let num = |r: std::ops::Range<usize>| -> Result<i64> {
        now.get(r)
            .and_then(|x| x.parse().ok())
            .with_context(|| format!("GVNIX_TEST_NOW {now:?}: want YYYY-MM-DDTHH:MM:SSZ"))
    };
    if b.len() != 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[19] != b'Z' {
        bail!("GVNIX_TEST_NOW {now:?}: want YYYY-MM-DDTHH:MM:SSZ");
    }
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hh, mm, ss) = (num(11..13)?, num(14..16)?, num(17..19)?);
    // days from civil (Howard Hinnant)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Ok(days * 86_400 + hh * 3600 + mm * 60 + ss)
}

/// The shell function every GNU job uses for `FAKETIME`: a *relative* offset (with fractions)
/// from the real clock to the pinned instant, computed just before the program starts. An
/// absolute spec (`@2026-01-01 00:00:00`, or `FAKETIME_FMT=%s`) makes libfaketime call
/// `mktime` in the program's own zone at start-up, and that changes glibc's answers there:
/// `TZ=America/New_York date -u` printed EST, and the first `mktime` of a repeated hour gave
/// standard time (measured by date's job 72; relative offsets give neither).
pub const FAKETIME_SH: &str =
    "ft() { awk -v t=\"$1\" -v n=\"$(date +%s.%N)\" 'BEGIN{printf \"%+.6f\", t-n}'; }\n";

#[cfg(test)]
#[test]
fn test_now_epoch_parses() {
    assert_eq!(
        test_now_epoch("2026-01-01T00:00:00Z").ok(),
        Some(1_767_225_600)
    );
    assert_eq!(test_now_epoch("1970-01-01T00:00:01Z").ok(), Some(1));
    assert_eq!(
        test_now_epoch("2024-02-29T12:34:56Z").ok(),
        Some(1_709_210_096)
    );
    assert!(test_now_epoch("2026-01-01 00:00:00").is_err());
}

/// Which program a container job runs as: GNU (under faketime) or gvnix (mounted binary).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Gnu,
    Gvnix,
}

/// Runs every job in ONE container. All job dirs must be direct children of `root`.
pub fn run_container(
    root: &Path,
    jobs: &[Job],
    side: Side,
    gvnix: Option<&Path>,
) -> Result<Vec<Outcome>> {
    let tag = ensure_image()?;
    // Every job is a script of its own (`/work/<name>.sh`), run one per CPU of the slot
    // (`nproc` in the container) with `xargs -P`: each has its own directory and output
    // files, and the shared HOME and GVNIX_HOME are only read. After them, one at a time and
    // in their order: jobs with `during:` steps (files changed at set times, `tail -f`), so
    // the load cannot move their timing; and jobs whose arguments may reach outside their
    // directory (a `..`, an absolute path: `mv -v ..` moves `input` into the shared
    // `/work`), so they meet each other's leftovers in the same order on both sides.
    let header = format!(
        "#!/bin/sh\nFT_LIB=$(ls /usr/lib/*/faketime/libfaketime.so.1 2>/dev/null | head -n1)\n{FAKETIME_SH}\
         run() {{ n=$1; shift; s=$(date +%s%N); ( cd \"/work/$n\" && exec timeout -k 1 \"$TO\" \"$@\" ) <\"/work/$n.in\" >\"/work/$n.out\" 2>\"/work/$n.err\"; echo $? >\"/work/$n.code\"; e=$(date +%s%N); echo $(( (e - s) / 1000000 )) >\"/work/$n.ms\"; }}\n"
    );
    let mut parallel = String::new();
    let mut serial = String::new();
    for job in jobs {
        let name = job
            .dir
            .file_name()
            .context("job dir")?
            .to_string_lossy()
            .into_owned();
        std::fs::write(
            root.join(format!("{name}.in")),
            job.stdin.as_deref().unwrap_or(b""),
        )?;
        let mut env: Vec<(String, String)> =
            base_env(Path::new("/tmp/home"), Path::new("/tmp/gvnix-home"));
        env.retain(|(k, _)| k != "PATH");
        env.extend(job.env.iter().cloned());
        let now = env
            .iter()
            .rev()
            .find(|(k, _)| k == "GVNIX_TEST_NOW")
            .map(|(_, v)| v.clone())
            .unwrap_or(TEST_NOW.into());
        let mut line = String::new();
        if !job.during.is_empty() {
            line.push_str(&during_sh(root, &name, &job.during)?);
        }
        line.push_str(&format!(
            "TO={}s run {} env",
            job.timeout_ms.div_ceil(1000),
            sh_quote(&name)
        ));
        if side == Side::Gnu {
            line.push_str(&format!(
                " FAKETIME=\"$(ft {})\" FAKETIME_DONT_FAKE_MONOTONIC=1 LD_PRELOAD=\"$FT_LIB\"",
                test_now_epoch(&now)?
            ));
        }
        for (k, v) in env {
            line.push_str(&format!(" {}", sh_quote(&format!("{k}={v}"))));
        }
        for a in &job.argv {
            line.push(' ');
            line.push_str(&sh_quote(a));
        }
        if !job.during.is_empty() {
            line.push_str("; wait");
        }
        std::fs::write(root.join(format!("{name}.sh")), format!("{header}{line}\n"))?;
        let outside = job
            .argv
            .iter()
            .skip(1)
            .any(|a| a.contains("..") || a.starts_with('/') || a.contains(" /"));
        let list = if job.during.is_empty() && !outside {
            &mut parallel
        } else {
            &mut serial
        };
        list.push_str(&format!("{name}.sh\n"));
    }
    std::fs::write(root.join("parallel.list"), &parallel)?;
    let mut script = String::from(
        "#!/bin/sh\nmkdir -p /tmp/home /tmp/gvnix-home\ncd /work\n\
         xargs -P \"${GVNIX_REF_JOBS:-$(nproc)}\" -n 1 sh < parallel.list\n",
    );
    for name in serial.lines() {
        script.push_str(&format!("sh {}\n", sh_quote(name)));
    }
    std::fs::write(root.join("run.sh"), script)?;
    let mut cmd = crate::slots::docker_run();
    cmd.args([
        "--rm",
        "--network",
        "none",
        "--hostname",
        REF_HOSTNAME,
        "--user",
        &crate::platform::uid_gid(),
    ])
    .arg("-v")
    .arg(format!("{}:/work", root.display()));
    if let Some(b) = gvnix {
        cmd.arg("-v")
            .arg(format!("{}:/usr/local/bin/gvnix:ro", b.display()));
    }
    cmd.args([&tag, "sh", "/work/run.sh"]);
    let st = cmd.status().context("docker run")?;
    if !st.success() {
        bail!("GNU reference container failed ({st})");
    }
    let mut outs = Vec::new();
    for job in jobs {
        let name = job
            .dir
            .file_name()
            .context("job dir")?
            .to_string_lossy()
            .into_owned();
        let rd = |ext: &str| std::fs::read(root.join(format!("{name}.{ext}"))).unwrap_or_default();
        // Every job writes its exit code. One that did not run would leave both sides
        // empty, and a differential would call them identical.
        let code: i32 = String::from_utf8_lossy(&rd("code"))
            .trim()
            .parse()
            .with_context(|| {
                format!(
                    "the reference container did not run job {name} ({:?}): no exit code",
                    job.argv
                )
            })?;
        let ms: u128 = String::from_utf8_lossy(&rd("ms"))
            .trim()
            .parse()
            .unwrap_or(0);
        outs.push(Outcome {
            stdout: rd("out"),
            stderr: rd("err"),
            code,
            ms,
            timed_out: code == 124,
            outlived: false,
            max_rss_kib: None,
        });
    }
    Ok(outs)
}

/// Normalizes stderr for comparison (06 §3): the program-name prefix becomes `<prog>:`, and
/// the work dir becomes `<tmp>`. Nothing else is touched.
pub fn normalize_stderr(stderr: &[u8], progs: &[&str], dirs: &[&Path]) -> Vec<u8> {
    let mut s = stderr.to_vec();
    for d in dirs {
        s = replace_bytes(&s, d.display().to_string().as_bytes(), b"<tmp>");
    }
    let mut out = Vec::with_capacity(s.len());
    let mut first = true;
    let mut last_empty = false;
    for line in s.split(|b| *b == b'\n') {
        // GNU's usage text ends with its project's home page lines; gvnix is not that
        // project and leaves them out (a deliberate difference, e.g. sed NOTES.md)
        if line.starts_with(b"GNU ") && line.windows(11).any(|w| w == b"home page: ")
            || line.starts_with(b"General help using GNU software: ")
        {
            // and the blank line that separated them from the text
            if last_empty && out.last() == Some(&b'\n') {
                out.pop();
                last_empty = false;
            }
            continue;
        }
        if !first {
            out.push(b'\n');
        }
        first = false;
        last_empty = line.is_empty();
        let mut done = false;
        for p in progs {
            let pre = format!("{p}: ");
            if line.starts_with(pre.as_bytes()) {
                out.extend_from_slice(b"<prog>: ");
                out.extend_from_slice(&line[pre.len()..]);
                done = true;
                break;
            }
        }
        if !done {
            out.extend_from_slice(line);
        }
    }
    out
}

pub fn replace_bytes(hay: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    if from.is_empty() {
        return hay.to_vec();
    }
    let mut out = Vec::with_capacity(hay.len());
    let mut i = 0;
    while i < hay.len() {
        if hay[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(hay[i]);
            i += 1;
        }
    }
    out
}

/// A scratch directory under the target dir (same filesystem; mountable into docker).
pub fn scratch(prefix: &str) -> Result<Scratch> {
    let base = crate::ws::target_dir().join("xtask/tmp");
    std::fs::create_dir_all(&base)?;
    Ok(Scratch(Some(
        tempfile::Builder::new().prefix(prefix).tempdir_in(base)?,
    )))
}

/// A scratch directory that is removed on drop even when a case left a directory in it
/// that its owner cannot enter or write (`mode: 0o000` in a golden case): the modes are
/// restored first, so `remove_dir_all` does not stop half way and leak the directory.
pub struct Scratch(Option<tempfile::TempDir>);

impl Scratch {
    pub fn path(&self) -> &Path {
        self.0.as_ref().expect("live scratch dir").path()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let Some(t) = self.0.take() else { return };
        let root = t.keep();
        crate::platform::make_removable(&root);
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// `docker run` in the reference image with extra read-only mounts (host → container).
pub fn docker_run(
    mounts: &[(PathBuf, &str)],
    workdir: Option<&Path>,
    argv: &[String],
) -> Result<std::process::Output> {
    let tag = ensure_image()?;
    let mut cmd = crate::slots::docker_run();
    cmd.args([
        "--rm",
        "--network",
        "none",
        "--hostname",
        REF_HOSTNAME,
        "--user",
        &crate::platform::uid_gid(),
        "-e",
        "HOME=/tmp",
    ]);
    if let Some(w) = workdir {
        cmd.arg("-v").arg(format!("{}:/work", w.display()));
    }
    for (host, cont) in mounts {
        cmd.arg("-v").arg(format!("{}:{cont}:ro", host.display()));
    }
    cmd.arg(&tag).args(argv);
    Ok(cmd.output()?)
}

/// `xtask __rss <file> <prog> [args]…`: runs `prog` as a child of this fresh, small process
/// and writes the child's peak RSS (KiB) to `file`; exits with the child's status (128 + n
/// for a signal). The child dies with this process (`PR_SET_PDEATHSIG`), so a timeout kill
/// of the wrapper also stops it. See [`run_host`].
#[cfg(target_os = "linux")]
pub fn rss_wrapper(argv: &[String]) -> Result<i32> {
    use std::os::unix::process::CommandExt;
    let [file, prog, args @ ..] = argv else {
        bail!("usage: xtask __rss <file> <prog> [args]...");
    };
    let mut c = Command::new(prog);
    c.args(args);
    // SAFETY: prctl is async-signal-safe; it only sets this child's parent-death signal.
    unsafe {
        c.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    let child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => {
            eprintln!("{prog}: {e}");
            return Ok(127);
        }
    };
    let pid = child.id() as libc::pid_t;
    let mut status: libc::c_int = 0;
    // SAFETY: rusage is plain data; wait4 fills it for our own child.
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: valid pointers to locals; blocks until the child exits.
    let r = unsafe { libc::wait4(pid, &mut status, 0, &mut ru) };
    if r != pid {
        bail!("wait4: {}", std::io::Error::last_os_error());
    }
    std::fs::write(file, ru.ru_maxrss.to_string())?;
    Ok(if libc::WIFEXITED(status) {
        libc::WEXITSTATUS(status)
    } else if libc::WIFSIGNALED(status) {
        128 + libc::WTERMSIG(status)
    } else {
        1
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_pty_case_shows_what_the_command_left() {
        let d = tempfile::tempdir().unwrap();
        let mut job = Job {
            dir: d.path().to_path_buf(),
            argv: ["stty", "raw", "rows", "40"].map(String::from).to_vec(),
            stdin: None,
            env: Vec::new(),
            timeout_ms: 20_000,
            signal_after_ms: None,
            max_stdout: None,
            during: Vec::new(),
            pty: true,
        };
        let o = run_host(&job, Path::new("/nonexistent")).unwrap();
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        let out = String::from_utf8(o.stdout).unwrap();
        // raw: no input processing, opost off, no isig/icanon/iexten/echo…
        assert!(out.starts_with("[pty] 0:4:bf:8a38:"), "{out}");
        assert!(out.ends_with(" 40 80\n"), "{out}");
        // without `pty`, stdin is not a terminal
        job.pty = false;
        job.argv = ["stty", "-g"].map(String::from).to_vec();
        let o = run_host(&job, Path::new("/nonexistent")).unwrap();
        assert_eq!(o.code, 1);
        assert!(o.stdout.is_empty());
    }

    /// A golden case's `mode: 0o000` directory (ls's `locked`) must not leak the scratch dir.
    #[cfg(unix)]
    #[test]
    fn scratch_is_removed_with_a_locked_directory_inside() {
        let s = scratch("test-locked-").unwrap();
        let root = s.path().to_path_buf();
        let locked = root.join("c1/d/locked");
        std::fs::create_dir_all(locked.join("inner")).unwrap();
        std::fs::write(locked.join("inner/f"), "x").unwrap();
        crate::platform::set_mode(&locked.join("inner"), 0o000).unwrap();
        crate::platform::set_mode(&locked, 0o000).unwrap();
        drop(s);
        assert!(!root.exists(), "{} leaked", root.display());
    }

    #[test]
    fn drops_gnu_home_page_lines() {
        let n = normalize_stderr(
            b"Usage: sed\n\nremaining text.\n\nGNU sed home page: <x>.\nGeneral help using GNU software: <y>.\n",
            &["sed"],
            &[],
        );
        assert_eq!(n, b"Usage: sed\n\nremaining text.\n");
    }

    #[test]
    fn normalizes_prog_and_tmp() {
        let d = Path::new("/w/c1");
        let n = normalize_stderr(
            b"cat: /w/c1/x: No such file\nTry 'cat --help'\n",
            &["cat"],
            &[d],
        );
        assert_eq!(n, b"<prog>: <tmp>/x: No such file\nTry 'cat --help'\n");
    }

    #[test]
    fn faketime_format() {
        assert_eq!(test_now_epoch(TEST_NOW).ok(), Some(1_767_225_600));
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
    }
}
