use crate::auth::{Authz, Constraints, Principal};
use crate::fs::AuthFs;
use crate::{Flow, RunError, StageIo};
use gvnix_core::Rng;
use gvnix_core::{ActionClass, Status};
use gvnix_sys::{FsStats, GroupEntry, MountEntry, Passwd, ProcessIds, Sys, UtsName};
use gvnix_sys::{WatchEvent, WatchId, WatchOn};
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Nanoseconds since the Unix epoch, UTC.
pub type Timestamp = i64;

/// Context for `parse()`.
#[derive(Clone, Debug, Default)]
pub struct ParseCtx {
    /// The name the applet was invoked as (for messages).
    pub prog: String,
    /// The arguments clap was given, without `argv[0]`, exactly as the user typed them
    /// (reserved options already removed, unless `VERBATIM_ARGS`). Filled in by the core
    /// before `parse()`. For applets whose arguments are data (`echo`, `printf`): clap drops
    /// a leading `--`, so they read their arguments from here (04 §8).
    pub args: Vec<OsString>,
    /// The stage's environment, for options whose defaults come from it (`ls`:
    /// `QUOTING_STYLE`, `TIME_STYLE`, `COLUMNS`, `TABSIZE`). Data, not I/O: `parse()` stays
    /// pure.
    pub env: BTreeMap<OsString, OsString>,
    /// Whether this stage's text ends up on a terminal: the process's stdout is one, and
    /// the stage (with its `--sql`/`--select`) is the last of the pipeline with no `>`.
    /// GNU tools decide some defaults by `isatty (STDOUT_FILENO)` (`ls -C`, quoting).
    pub stdout_tty: bool,
    /// The size of that terminal, `(columns, rows)`, when [`ParseCtx::stdout_tty`] is set and
    /// the platform can tell (api-0.129, `TIOCGWINSZ` on stdout); either may be 0. GNU `ls`
    /// takes its width from it before `COLUMNS`, procps `ps` after (each applet applies its
    /// tool's rule). `None` in tests and whenever stdout is not a terminal.
    pub term_size: Option<(u16, u16)>,
    /// Whether this stage reads a terminal: the process's stdin is one, the stage is the
    /// first of the pipeline, and it has no `<` (api-0.53). GNU `rm` decides by
    /// `isatty (STDIN_FILENO)` whether to ask before removing a write-protected file.
    pub stdin_tty: bool,
    /// The stage's working directory (api-0.53), for [`AppletImpl::usage_note`]. Empty
    /// means the process's own.
    ///
    /// [`AppletImpl::usage_note`]: crate::AppletImpl::usage_note
    pub cwd: PathBuf,
    /// `args` stop just before the option where the core's getopt check failed (api-0.80,
    /// only for applets with [`AppletImpl::OPTIONS_IN_ORDER`]). Return the error GNU
    /// reports while reading these options, if there is one, as an `Err` (an error the
    /// applet normally carries to `run()` too: `UsageError::fatal(msg, code)` when GNU
    /// prints no `Try` line), and `Ok` otherwise. Skip every check GNU makes after its
    /// option loop (operand counts, conflicts between options), since the core's error
    /// comes before those. The value returned is dropped.
    ///
    /// [`AppletImpl::OPTIONS_IN_ORDER`]: crate::AppletImpl::OPTIONS_IN_ORDER
    pub options_cut: bool,
    /// The zone file [`ParseCtx::tz`] reads when `TZ` is unset (api-0.92): the dispatcher sets
    /// `/etc/localtime`; `None` (the default, as in a test's `ParseCtx`) means UTC.
    pub localtime: Option<PathBuf>,
}

thread_local! {
    /// The stage's clock while the core runs its `parse()` ([`ClockScope`]).
    static STAGE_NOW: std::cell::Cell<Option<Timestamp>> = const { std::cell::Cell::new(None) };
}

/// The clock of the stage being parsed (api-0.95): the dispatcher sets it to the instant the
/// stage's [`RunCtx::now`] will report, for the length of `parse()`, as [`crate::locale::CodesetScope`]
/// sets the codeset. Read with [`ParseCtx::now`].
pub struct ClockScope {
    prev: Option<Timestamp>,
}

impl ClockScope {
    /// The stage's clock is `now_ns` (nanoseconds since the epoch) until this is dropped.
    pub fn set(now_ns: Timestamp) -> ClockScope {
        ClockScope {
            prev: STAGE_NOW.with(|c| c.replace(Some(now_ns))),
        }
    }
}

impl Drop for ClockScope {
    fn drop(&mut self) {
        STAGE_NOW.with(|c| c.set(self.prev));
    }
}

impl ParseCtx {
    /// The stage's clock, the instant [`RunCtx::now`] will report (api-0.95, touch's
    /// CONTRACT_REQUEST §2): for applets that, like GNU, read a date inside the option loop
    /// (`touch -d`, a short `-t` stamp's year). The dispatcher sets it ([`ClockScope`]);
    /// outside that (an applet's unit test) it is `GVNIX_TEST_NOW` from [`ParseCtx::env`]
    /// when set, else the system clock.
    pub fn now(&self) -> crate::gnu::Timestamp {
        let ns = STAGE_NOW.with(|c| c.get()).unwrap_or_else(|| {
            let pinned = self
                .env
                .get(OsStr::new("GVNIX_TEST_NOW"))
                .and_then(|v| v.to_str())
                .and_then(|s| {
                    crate::gnu::parse_gnu_date_ts(
                        s,
                        crate::gnu::Timestamp::default(),
                        crate::gnu::Tz::utc(),
                    )
                    .ok()
                });
            match pinned {
                Some(t) => t
                    .secs
                    .saturating_mul(1_000_000_000)
                    .saturating_add(i64::from(t.nanos)),
                None => std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
                    .unwrap_or(0),
            }
        });
        crate::gnu::Timestamp {
            secs: ns.div_euclid(1_000_000_000),
            nanos: u32::try_from(ns.rem_euclid(1_000_000_000)).unwrap_or(0),
        }
    }

    /// The stage's time zone, as [`RunCtx::tz`] gives it (api-0.92): `TZ` and `TZDIR` from
    /// [`ParseCtx::env`], [`ParseCtx::localtime`] when `TZ` is unset.
    pub fn tz(&self) -> crate::gnu::Tz {
        let get = |k: &str| self.env.get(OsStr::new(k)).map(OsString::as_os_str);
        let none = Path::new("/nonexistent/gvnix-no-localtime");
        let lt = self.localtime.as_deref().unwrap_or(none);
        crate::gnu::Tz::from_env_with_default(get("TZ"), get("TZDIR"), lt)
    }

    /// Whether `p` (relative to [`ParseCtx::cwd`]) names something, a dangling link
    /// included (`lstat`; api-0.87, rm's CONTRACT_REQUEST §3). For a usage hint only
    /// (GNU rm's `diagnose_leading_hyphen`: "to remove '-foo', use …"): it reads no
    /// content and changes nothing, so it is not checked against the stage's policy
    /// (04 §7). Everything else a stage does with the file system goes through
    /// `RunCtx::fs()`.
    pub fn exists(&self, p: &Path) -> bool {
        let base = if self.cwd.as_os_str().is_empty() {
            p.to_path_buf()
        } else {
            self.cwd.join(p)
        };
        std::fs::symlink_metadata(base).is_ok()
    }

    /// A variable of `env` as text (lossy only for display-free decisions).
    pub fn env_str(&self, k: &str) -> Option<String> {
        self.env
            .get(OsStr::new(k))
            .map(|v| v.to_string_lossy().into_owned()) // lint: allow(lossy) option defaults
    }
}

/// Context for `actions()` and `describe()`. Pure: carries no I/O handles.
#[derive(Clone, Debug, Default)]
pub struct PlanCtx {
    pub prog: String,
    /// Whether this stage's input edge carries **rows** (`Frame::Batch`), so that a row
    /// operation such as a projection (`cut -f name,size`) can run on it. `false` when the
    /// input arrives as bytes, even if `describe()`'s `input` names a structured upstream
    /// schema: a native producer renders its rows as text for a consumer that reads text
    /// (04 §9), and the consumer must then behave as on any text, with GNU's messages.
    /// In this build the runner sets it only for a consumer with `InputKind::Rows` after a
    /// native producer. `gvnix describe` and a standalone run say `false`.
    pub input_rows: bool,
}

/// Environment changes for a child command (`env -i`, `env -u X`, `env A=B`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnvDelta {
    /// Start from an empty environment (`env -i`).
    pub clear: bool,
    pub unset: Vec<OsString>,
    pub set: Vec<(OsString, OsString)>,
}

/// A child process started by [`RunCtx::spawn_external`].
#[derive(Debug)]
pub struct ExternalChild {
    child: Child,
    /// api-0.85: a signal that ends gvnix reaches the child too (`gvnix_sys::children`);
    /// untracked when this is dropped, after the child is reaped. Declared after `child`.
    _tracked: gvnix_sys::children::Tracked,
}

impl ExternalChild {
    fn new(child: Child) -> ExternalChild {
        let _tracked = gvnix_sys::children::track(&child);
        ExternalChild { child, _tracked }
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn kill(&mut self) -> io::Result<()> {
        self.child.kill()
    }

    /// Writes `first` to the child's stdin, then all of `input`, and closes it, on a thread
    /// (api-0.173, for [`RunCtx::spawn_external_piped`]). A child that does not read it all is
    /// no error, and nobody waits for the thread.
    pub fn feed(&mut self, first: Vec<u8>, input: Option<&mut crate::Input>) {
        let Some(mut stdin) = self.child.stdin.take() else {
            return;
        };
        let input = input.map(crate::Input::detach);
        std::thread::spawn(move || {
            if stdin.write_all(&first).is_err() {
                return;
            }
            let Some(mut input) = input else { return };
            let mut chunks = input.chunks();
            while let Some(Ok(c)) = chunks.next_chunk() {
                if stdin.write_all(c).is_err() {
                    break;
                }
            }
        });
    }

    /// The child's stdout, once, when it is on a pipe (api-0.173).
    pub fn output(&mut self) -> Option<std::process::ChildStdout> {
        self.child.stdout.take()
    }

    /// Connects the child to the stage and waits for it (api-0.62). A stream the child was
    /// given directly ([`RunCtx::spawn_external`]: the stage's OS stdin or stdout) needs
    /// nothing; otherwise the stage's input 0 is fed to the child's stdin and the child's
    /// stdout goes to the stage's output. stderr is inherited. A child killed by a signal
    /// gives `128 + signal` where the platform reports one, else 1 — the status a shell
    /// reports for a command that GNU `env` replaced itself with.
    ///
    /// The child ending ends the stage: a feeder still waiting for the stage's input (a
    /// terminal, a pipe nobody writes) is left to end at its next read, when it finds the
    /// child's stdin gone, so `env true` does not wait for a `^D`.
    pub fn run_with(mut self, io: &mut StageIo, ctx: &RunCtx) -> Result<Status, RunError> {
        let feeder = self.child.stdin.take().map(|mut stdin| {
            // the thread owns the input's state, so the stage's own handle never waits on it
            let mut input = io.input(0).detach();
            std::thread::spawn(move || {
                let mut chunks = input.chunks();
                while let Some(Ok(c)) = chunks.next_chunk() {
                    if stdin.write_all(c).is_err() {
                        break;
                    }
                }
            })
        });
        let st = match self.child.stdout.take() {
            Some(mut out) => {
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    if ctx.cancelled() {
                        let _ = self.child.kill();
                        break;
                    }
                    let n = match out.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(e) => {
                            let _ = self.child.kill();
                            let _ = self.child.wait();
                            return Err(e.into());
                        }
                    };
                    if io.out().bytes(&buf[..n]) == Flow::Stop {
                        let _ = self.child.kill();
                        break;
                    }
                }
                self.child.wait()?
            }
            None => self.wait_cancellable(ctx)?,
        };
        if let Some(h) = feeder
            && h.is_finished()
        {
            let _ = h.join();
        }
        Ok(shell_status(&st))
    }

    /// Waits for a child whose output this stage does not read, killing it if the stage is
    /// cancelled.
    fn wait_cancellable(&mut self, ctx: &RunCtx) -> io::Result<std::process::ExitStatus> {
        let mut nap = Duration::from_millis(1);
        loop {
            if let Some(st) = self.child.try_wait()? {
                return Ok(st);
            }
            if ctx.cancelled() {
                let _ = self.child.kill();
                return self.child.wait();
            }
            std::thread::sleep(nap);
            nap = (nap * 2).min(Duration::from_millis(20));
        }
    }
}

/// How [`ExternalChild::wait_for`] ended (api-0.134).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// The child ended by itself: its status as a shell reports it (`128 + signal`).
    Exited(Status),
    /// The time limit ran out; the child was stopped.
    TimedOut,
    /// The stage was cancelled (Ctrl-C, SIGTERM, the reader gone); the child was stopped.
    Cancelled,
}

/// The end of a child's output stream (api-0.149): at most `max` bytes are kept in memory,
/// however much the child writes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tail {
    /// The last bytes written. When some were dropped, it starts at a UTF-8 character, not
    /// in the middle of one.
    pub bytes: Vec<u8>,
    /// Earlier output was dropped.
    pub cut: bool,
}

impl Tail {
    fn push(&mut self, b: &[u8], max: usize) {
        self.bytes.extend_from_slice(b);
        // trimmed at twice the limit, so a long stream is not moved at every read
        if self.bytes.len() > max.saturating_mul(2) {
            self.trim(max);
        }
    }

    fn trim(&mut self, max: usize) {
        if self.bytes.len() > max {
            self.bytes.drain(..self.bytes.len() - max);
            self.cut = true;
        }
    }

    fn finish(mut self, max: usize) -> Tail {
        self.trim(max);
        if self.cut {
            let n = self
                .bytes
                .iter()
                .take(3)
                .take_while(|&&b| b & 0xc0 == 0x80)
                .count();
            self.bytes.drain(..n);
        }
        self
    }
}

/// What a child wrote ([`ExternalChild::wait_captured`], api-0.149).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Captured {
    pub stdout: Tail,
    pub stderr: Tail,
}

/// Reads one stream of a child to its end on a thread, keeping the tail.
struct TailReader {
    tail: Arc<std::sync::Mutex<Tail>>,
    thread: std::thread::JoinHandle<()>,
}

impl TailReader {
    fn start(mut from: impl Read + Send + 'static, max: usize) -> TailReader {
        let tail = Arc::new(std::sync::Mutex::new(Tail::default()));
        let to = tail.clone();
        let thread = std::thread::spawn(move || {
            let mut buf = vec![0u8; 16 * 1024];
            loop {
                match from.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Ok(mut t) = to.lock() {
                            t.push(&buf[..n], max);
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        });
        TailReader { tail, thread }
    }

    /// The tail once the stream has ended, or at `until` as it is then: a process the child
    /// left in the background may hold the stream open for ever.
    fn take(self, until: std::time::Instant, max: usize) -> Tail {
        while !self.thread.is_finished() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        let t = self
            .tail
            .lock()
            .map(|mut t| std::mem::take(&mut *t))
            .unwrap_or_default();
        t.finish(max)
    }
}

fn stderr_of(quiet: bool) -> ChildIo {
    if quiet {
        ChildIo::Null
    } else {
        ChildIo::Inherit
    }
}

impl ExternalChild {
    /// Waits for a child whose output nobody reads ([`RunCtx::spawn_gvnix`],
    /// [`RunCtx::spawn_external_quiet`]) for at most `limit` (api-0.134, `retry`'s
    /// per-attempt timeout). When the time runs out or the stage is cancelled the child is
    /// interrupted (SIGINT: a gvnix child stops its own children first) and killed if it
    /// has not ended a second later.
    pub fn wait_for(mut self, ctx: &RunCtx, limit: Option<Duration>) -> Result<Waited, RunError> {
        self.wait_limited(ctx, limit)
    }

    /// [`ExternalChild::wait_for`] for a child started by [`RunCtx::spawn_gvnix_captured`] or
    /// [`RunCtx::spawn_external_captured`] (api-0.149): also the last `max` bytes of its
    /// stdout and of its stderr, whichever way it ended. A background process it leaves
    /// behind holding a stream delays the return by half a second at most.
    pub fn wait_captured(
        mut self,
        ctx: &RunCtx,
        limit: Option<Duration>,
        max: usize,
    ) -> Result<(Waited, Captured), RunError> {
        let out = self.child.stdout.take().map(|s| TailReader::start(s, max));
        let err = self.child.stderr.take().map(|s| TailReader::start(s, max));
        let w = self.wait_limited(ctx, limit)?;
        let until = std::time::Instant::now() + Duration::from_millis(500);
        let take = |r: Option<TailReader>| r.map(|r| r.take(until, max)).unwrap_or_default();
        Ok((
            w,
            Captured {
                stdout: take(out),
                stderr: take(err),
            },
        ))
    }

    fn wait_limited(&mut self, ctx: &RunCtx, limit: Option<Duration>) -> Result<Waited, RunError> {
        let start = ctx.monotonic();
        let mut nap = Duration::from_millis(1);
        loop {
            if let Some(st) = self.child.try_wait().map_err(RunError::Io)? {
                return Ok(Waited::Exited(shell_status(&st)));
            }
            let why = if ctx.cancelled() {
                Some(Waited::Cancelled)
            } else if limit.is_some_and(|l| start.elapsed() >= l) {
                Some(Waited::TimedOut)
            } else {
                None
            };
            if let Some(w) = why {
                let _ = gvnix_sys::interrupt(&mut self.child);
                let grace = ctx.monotonic();
                while grace.elapsed() < Duration::from_secs(1) {
                    if self.child.try_wait().map_err(RunError::Io)?.is_some() {
                        return Ok(w);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                let _ = self.child.kill();
                let _ = self.child.wait();
                return Ok(w);
            }
            std::thread::sleep(nap);
            nap = (nap * 2).min(Duration::from_millis(20));
        }
    }
}

/// A finished command's status as a shell reports it: its exit code, or `128 + signal`.
fn shell_status(st: &std::process::ExitStatus) -> Status {
    match (st.code(), gvnix_sys::exit_signal(st)) {
        (Some(c), _) => Status::code(u8::try_from(c).unwrap_or(1)),
        (None, Some(s)) => Status::code(u8::try_from(128 + s).unwrap_or(1)),
        (None, None) => Status::code(1),
    }
}

/// How a child's standard stream is connected.
enum ChildIo {
    Null,
    Pipe,
    File(std::fs::File),
    Inherit,
}

impl ChildIo {
    fn stdio(&self) -> io::Result<Stdio> {
        Ok(match self {
            ChildIo::Null => Stdio::null(),
            ChildIo::Pipe => Stdio::piped(),
            ChildIo::File(f) => Stdio::from(f.try_clone()?),
            ChildIo::Inherit => Stdio::inherit(),
        })
    }
}

/// `ENOEXEC`: the kernel found the file but cannot run it (no `#!` line, not a binary).
fn is_enoexec(e: &io::Error) -> bool {
    // 8 on Linux, macOS and the BSDs
    cfg!(unix) && e.raw_os_error() == Some(8)
}

/// The file `execvp` would hand to `/bin/sh` after `ENOEXEC`: `cmd` itself when it holds a
/// `/`, else the first executable `DIR/cmd` on the child's `PATH` (glibc's default
/// `/bin:/usr/bin` when it has none; an empty entry is the working directory). Paths are as
/// `execvp` builds them, relative to the child's directory `dir`.
fn script_path(dir: &Path, cmd: &OsStr, vars: &BTreeMap<OsString, OsString>) -> Option<PathBuf> {
    if cmd.as_encoded_bytes().contains(&b'/') {
        return Some(PathBuf::from(cmd));
    }
    let path = vars
        .get(OsStr::new("PATH"))
        .cloned()
        .unwrap_or_else(|| "/bin:/usr/bin".into());
    std::env::split_paths(&path)
        .map(|d| {
            if d.as_os_str().is_empty() {
                PathBuf::from(cmd)
            } else {
                d.join(cmd)
            }
        })
        .find(|p| is_executable_file(&gvnix_sys::absolutize(dir, p)))
}

#[cfg(unix)]
fn is_executable_file(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable_file(_p: &Path) -> bool {
    false
}

/// How an external command ended ([`ExternalChild::pipe_out`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildExit {
    /// `exit(code)`.
    Code(i32),
    /// Killed by this signal.
    Signal(i32),
}

impl ExternalChild {
    /// Copies the child's stdout to `out` until it ends, then waits (`find -exec`). The
    /// output stopping (`Flow::Stop`) or the stage being cancelled kills the child.
    pub fn pipe_out(
        mut self,
        out: &mut crate::Output,
        ctx: &RunCtx,
    ) -> Result<ChildExit, RunError> {
        if let Some(mut so) = self.child.stdout.take() {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                if ctx.cancelled() {
                    let _ = self.child.kill();
                    break;
                }
                let n = match so.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        let _ = self.child.kill();
                        let _ = self.child.wait();
                        return Err(e.into());
                    }
                };
                if out.bytes(&buf[..n]) == Flow::Stop {
                    let _ = self.child.kill();
                    break;
                }
            }
        }
        let st = self.child.wait()?;
        Ok(match (st.code(), gvnix_sys::exit_signal(&st)) {
            (Some(c), _) => ChildExit::Code(c),
            (None, Some(s)) => ChildExit::Signal(s),
            (None, None) => ChildExit::Code(1),
        })
    }
}

/// Watches followed files (from [`RunCtx::watcher`]).
#[derive(Debug)]
pub struct FileWatcher {
    inner: gvnix_sys::Watcher,
    cwd: PathBuf,
}

impl FileWatcher {
    /// Watches `p` (symlinks followed). The same path twice gives the same id.
    pub fn add(&mut self, p: &Path, on: WatchOn) -> io::Result<WatchId> {
        self.inner.add(&gvnix_sys::absolutize(&self.cwd, p), on)
    }

    /// Stops watching `id`.
    pub fn remove(&mut self, id: WatchId) {
        self.inner.remove(id)
    }

    /// Waits up to `timeout` for events (empty: the time ran out, or a signal came). Keep
    /// `timeout` short (≤ 200 ms) and check `ctx.cancelled()` and `io.out().reader_gone()`
    /// between waits.
    pub fn wait(&mut self, timeout: Duration) -> io::Result<Vec<WatchEvent>> {
        self.inner.wait(timeout)
    }
}

/// Mixed into the stage seed for the applet's generator (an arbitrary odd constant).
const APPLET_STREAM: u64 = 0xA55A_5EED_0000_0001;

/// Run-time context (04 §4). Built by the dispatcher (or the test harness), never by applets.
/// [`RunCtx::processes`]'s source: the system's, or the `GVNIX_TEST_PROC` fixture.
enum ProcSource {
    System(&'static dyn gvnix_sys::ProcessSource),
    Fixture(Box<dyn gvnix_sys::ProcessSource>),
}

impl std::ops::Deref for ProcSource {
    type Target = dyn gvnix_sys::ProcessSource;
    fn deref(&self) -> &Self::Target {
        match self {
            ProcSource::System(s) => *s,
            ProcSource::Fixture(s) => s.as_ref(),
        }
    }
}

/// A stage's secret options (api-0.119; set by the runner, [`RunCtx::with_secrets`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SecretOpts {
    /// `--profile` or `GVNIX_PROFILE`: `@cred:NAME` reads `NAME` under it.
    pub profile: Option<String>,
    /// `--allow-inline-secrets` or `secrets.allow_inline` ([`RunCtx::allow_inline_secrets`]).
    pub allow_inline: bool,
}

pub struct RunCtx {
    applet: &'static str,
    cwd: PathBuf,
    env: BTreeMap<OsString, OsString>,
    now_ns: i64,
    cancelled: Arc<AtomicBool>,
    authz: Arc<Authz>,
    fs: AuthFs,
    tmp: PathBuf,
    seed: Option<u64>,
    secrets: SecretOpts,
    /// The zone file for an unset `TZ` (`/etc/localtime`; test contexts use none, i.e. UTC).
    localtime: PathBuf,
    /// In-process test runs (`crate::testing`): no terminal may be opened unless the stage
    /// environment's `GVNIX_TEST_TERM_ONLY` names it (api-0.136, `crate::term`). A flag, not a
    /// variable, so `env`/`printenv` in a test see only the environment the test gave.
    term_fenced: bool,
}

impl std::fmt::Debug for RunCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunCtx")
            .field("applet", &self.applet)
            .field("cwd", &self.cwd)
            .finish()
    }
}

impl RunCtx {
    #[doc(hidden)]
    pub fn new(
        cwd: PathBuf,
        env: BTreeMap<OsString, OsString>,
        now_ns: i64,
        cancelled: Arc<AtomicBool>,
    ) -> RunCtx {
        let authz = Arc::new(Authz::allow_all());
        RunCtx {
            applet: "",
            fs: AuthFs::new(cwd.clone(), authz.clone()),
            cwd,
            env,
            now_ns,
            cancelled,
            authz,
            tmp: std::env::temp_dir(),
            seed: None,
            secrets: SecretOpts::default(),
            localtime: PathBuf::from("/etc/localtime"),
            term_fenced: false,
        }
    }

    /// The zone file used when `TZ` is unset (default `/etc/localtime`). A path that does not
    /// exist gives UTC, which in-process tests use so that the host's zone never leaks in.
    /// The zone file for an unset `TZ` (see [`RunCtx::with_localtime`]).
    pub(crate) fn localtime(&self) -> &Path {
        &self.localtime
    }

    #[doc(hidden)]
    pub fn with_localtime(mut self, path: PathBuf) -> RunCtx {
        self.localtime = path;
        self
    }

    #[doc(hidden)]
    pub fn with_authz(mut self, authz: Arc<Authz>) -> RunCtx {
        let authz = if self.applet.is_empty() || authz.applet() == self.applet {
            authz
        } else {
            Arc::new(authz.for_applet(self.applet))
        };
        self.fs = AuthFs::new(self.cwd.clone(), authz.clone());
        self.authz = authz;
        self
    }

    #[doc(hidden)]
    pub fn with_tmp_dir(mut self, tmp: PathBuf) -> RunCtx {
        self.tmp = tmp;
        self
    }

    /// The stage's seed (`--seed N` or `GVNIX_SEED`).
    /// See `term_fenced` (in-process test runs only).
    pub(crate) fn with_term_fence(mut self) -> RunCtx {
        self.term_fenced = true;
        self
    }

    pub(crate) fn term_fenced(&self) -> bool {
        self.term_fenced
    }

    #[doc(hidden)]
    pub fn with_seed(mut self, seed: Option<u64>) -> RunCtx {
        self.seed = seed;
        self
    }

    /// The stage's secret options (`--profile`/`GVNIX_PROFILE`, `--allow-inline-secrets` or
    /// `secrets.allow_inline`; api-0.119).
    #[doc(hidden)]
    pub fn with_secrets(mut self, s: SecretOpts) -> RunCtx {
        self.secrets = s;
        self
    }

    #[doc(hidden)]
    pub fn with_applet(mut self, name: &'static str) -> RunCtx {
        self.applet = name;
        self
    }

    /// A copy for another stage of the same pipeline (shared cancellation and grant).
    #[doc(hidden)]
    pub fn fork(&self, applet: &'static str) -> RunCtx {
        // the applet's own view: paths it finds are checked as its actions (api-0.148)
        let authz = Arc::new(self.authz.for_applet(applet));
        RunCtx {
            applet,
            cwd: self.cwd.clone(),
            env: self.env.clone(),
            now_ns: self.now_ns,
            cancelled: self.cancelled.clone(),
            fs: self.fs.with_authz(authz.clone()),
            authz,
            tmp: self.tmp.clone(),
            seed: self.seed,
            secrets: self.secrets.clone(),
            localtime: self.localtime.clone(),
            term_fenced: self.term_fenced,
        }
    }

    /// The applet this context belongs to.
    pub fn applet(&self) -> &'static str {
        self.applet
    }

    /// Never use `std::env::current_dir`.
    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// Never use `std::env::var`.
    pub fn env(&self, k: &str) -> Option<&OsStr> {
        self.env.get(OsStr::new(k)).map(|v| v.as_os_str())
    }

    /// The whole environment (for `env` without arguments), sorted by name.
    pub fn env_all(&self) -> impl Iterator<Item = (&OsStr, &OsStr)> {
        self.env.iter().map(|(k, v)| (k.as_os_str(), v.as_os_str()))
    }

    /// The time zone of this run: `TZ` and `TZDIR` from [`RunCtx::env`], read as glibc reads
    /// them (zone files, POSIX rules, `/etc/localtime` when `TZ` is unset). See
    /// [`crate::gnu::Tz`]. In-process tests get UTC unless they set `TZ`.
    pub fn tz(&self) -> crate::gnu::Tz {
        crate::gnu::Tz::from_env_with_default(self.env("TZ"), self.env("TZDIR"), &self.localtime)
    }

    /// Nanoseconds since the Unix epoch. Tests pin it with `GVNIX_TEST_NOW`.
    pub fn now(&self) -> Timestamp {
        self.now_ns
    }

    pub fn principal(&self) -> &Principal {
        self.authz.principal()
    }

    pub fn constraints(&self) -> &Constraints {
        self.authz.constraints()
    }

    /// For paths discovered at run time (`find`, `ls -R`, `cp -r`).
    /// Whether [`RunCtx::authorize_path`] can refuse anything under this stage's policy
    /// (api-0.68, `Authz::checks_paths`). A walk may skip building a deep path for it
    /// when this is `false`: the answer would be `Ok` whatever the path.
    pub fn checks_paths(&self) -> bool {
        self.authz.checks_paths()
    }

    pub fn authorize_path(&self, p: &Path, class: ActionClass) -> Result<(), RunError> {
        let abs = self.fs.resolve(p);
        self.authz.check_path(&abs, class).map_err(RunError::Denied)
    }

    /// For processes found at run time (`pkill`'s targets, api-0.82), as
    /// [`RunCtx::authorize_path`] is for paths: `Admin` to signal one.
    pub fn authorize_pid(&self, pid: u32, class: ActionClass) -> Result<(), RunError> {
        self.authz.check_pid(pid, class).map_err(RunError::Denied)
    }

    /// The system's processes, in pid order (api-0.82; `ps`, `pgrep`). `want` asks for the
    /// fields that cost a `readlink` each (`exe`, `cwd`). A process that vanished while it
    /// was read is not in the list; a field that could not be read is `None`.
    /// `Unsupported` where the platform has no source yet ([`gvnix_sys::OS`]).
    ///
    /// Test hook: `GVNIX_TEST_PROC=DIR` (relative to [`RunCtx::cwd`]) reads a fixture tree in
    /// `/proc` layout instead (`gvnix_sys::process_source_at`).
    pub fn processes(&self, want: gvnix_sys::Want) -> io::Result<gvnix_sys::Snapshot> {
        self.proc_source("")?.snapshot(want)
    }

    /// A file under `/proc`, read to its end (api-0.131: `free` reads `meminfo`, `vmstat`
    /// `stat` and `vmstat`, `uptime` `uptime` and `loadavg`, `sysctl` `sys/…`, `pmap`
    /// `PID/maps`). `rel` is relative and plain (no `..`); at most 16 MiB.
    /// `GVNIX_TEST_PROC=DIR`: `DIR/<rel>`, so a fixture tree stands in for the system.
    pub fn proc_read(&self, rel: impl AsRef<Path>) -> io::Result<Vec<u8>> {
        self.proc_source(rel.as_ref())?.read_file(rel.as_ref())
    }

    /// The entries of a directory under `/proc` (api-0.131, `sysctl -a`), sorted by name,
    /// each with whether it is a directory; `rel` as for [`RunCtx::proc_read`], empty for
    /// `/proc` itself. `GVNIX_TEST_PROC` as there.
    pub fn proc_list(&self, rel: impl AsRef<Path>) -> io::Result<Vec<(OsString, bool)>> {
        self.proc_source(rel.as_ref())?.list_dir(rel.as_ref())
    }

    /// This process's pid (api-0.83): `ps` selects by its terminal, `pgrep`/`pkill` never
    /// list or signal themselves. Under `GVNIX_TEST_PROC`, the fixture's `self` link.
    pub fn own_pid(&self) -> Option<u32> {
        self.process_source().self_pid()
    }

    /// One process; `None` when it does not exist (api-0.82).
    pub fn process(
        &self,
        pid: u32,
        want: gvnix_sys::Want,
    ) -> io::Result<Option<gvnix_sys::ProcInfo>> {
        self.proc_source(pid.to_string())?.one(pid, want)
    }

    /// The threads of process `pid` (api-0.114, `ps -L`/`-T`): one [`gvnix_sys::ProcInfo`] per
    /// thread from `/proc/<pid>/task/<tid>/`, its `pid` the thread id (LWP/SPID) and `comm`
    /// the thread's name (gvnix's stages: `u sort`); in thread-id order. `None` when the
    /// process does not exist. `GVNIX_TEST_PROC`: `<root>/<pid>/task/<tid>/`.
    pub fn threads(
        &self,
        pid: u32,
        want: gvnix_sys::Want,
    ) -> io::Result<Option<Vec<gvnix_sys::ProcInfo>>> {
        self.proc_source(format!("{pid}/task"))?.threads(pid, want)
    }

    /// Pins process `pid` for signalling and reads it (api-0.82): the handle's
    /// [`info`](gvnix_sys::ProcHandle::info) describes the pinned process even if the pid is
    /// reused meanwhile. Decide from it (match again), then [`RunCtx::signal`]. `None` when
    /// the process does not exist.
    pub fn open_process(
        &self,
        pid: u32,
        want: gvnix_sys::Want,
    ) -> io::Result<Option<gvnix_sys::ProcHandle>> {
        self.proc_source(pid.to_string())?.open(pid, want)
    }

    /// Sends signal `sig` (0: only check) to the pinned process, after
    /// [`RunCtx::authorize_pid`] with `Admin` (api-0.82). One that has exited is
    /// [`gvnix_sys::Signalled::Gone`]; no other process is ever reached. On Windows every signal
    /// but 0 ends the process at once (api-0.159). Under
    /// `GVNIX_TEST_PROC` the signal is written to `DIR/signals` instead.
    pub fn signal(
        &self,
        h: &gvnix_sys::ProcHandle,
        sig: i32,
    ) -> Result<gvnix_sys::Signalled, RunError> {
        self.authorize_pid(h.info().pid, ActionClass::Admin)?;
        Ok(self.process_source().signal(h, sig)?)
    }

    /// An ICMP echo socket (api-0.113, M6 `ping`): unprivileged (`net.ipv4.ping_group_range`);
    /// where the kernel refuses that, a raw socket (api-0.138, iputils' order), which opens
    /// only with `CAP_NET_RAW` the process already has (root). IPv6 with `v6`; `ttl` sets the outgoing TTL / hop limit. The
    /// applet declares `ping.probe` on each host in `actions()`, so the policy has decided
    /// before `run`. Where the host forbids unprivileged ICMP, the error's text
    /// ([`crate::net::ping_open_error_text`]) names the sysctl and `CAP_NET_RAW`. Windows
    /// lets every user (api-0.159); `Unsupported` elsewhere for now.
    ///
    /// Test hook (api-0.117, owner 2026-12-05: the fake lives in the core):
    /// `GVNIX_TEST_PING=answer|silent|dup|lossy` in the stage env gives
    /// [`crate::net::Pinger::fake`] instead of a socket, so a test of the loop needs no
    /// network and no `ping_group_range`; any other value is an error.
    pub fn pinger(&self, v6: bool, ttl: Option<u8>) -> io::Result<crate::net::Pinger> {
        if let Some(v) = self.env("GVNIX_TEST_PING") {
            let mode = v
                .to_str()
                .and_then(crate::net::PingFake::parse)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "GVNIX_TEST_PING: use answer, silent, dup or lossy",
                    )
                })?;
            return Ok(crate::net::Pinger::fake(v6, mode));
        }
        crate::net::Pinger::open(v6, ttl)
    }

    /// The addresses `host` resolves to, for `port` (api-0.118): the system resolver, in its
    /// order. A literal address resolves to itself. Nothing is authorized here — a name is
    /// not a destination — [`RunCtx::net_connect`] checks each address it tries.
    ///
    /// Test hook: `GVNIX_TEST_RESOLVE=name=addr[,addr…][;name=…]` in the stage env answers
    /// those names (and only those: any other name is "not found"), so tests need no DNS.
    pub fn net_resolve(&self, host: &str, port: u16) -> io::Result<Vec<std::net::SocketAddr>> {
        crate::net::resolve(&|k| self.env(k).map(OsStr::to_os_string), host, port)
    }

    /// A TCP connection to `host`:`port` (api-0.118, docs/13-curl.md §3), the one door
    /// every network applet goes through. The name is resolved ([`RunCtx::net_resolve`]);
    /// each address, in order, is classified ([`crate::net::AddrClass`]) and authorized as
    /// `net.connect` on `Resource::Net` — the policy sees the resolved address, so a name
    /// that resolves to a private address meets the private rule — and connected with
    /// `timeout`. The first allowed address that answers wins. Every attempt is audited.
    ///
    /// `scheme` names the protocol for policy and audit (`https`, `http`, `socks5`, `tcp`);
    /// `via_proxy` marks the target a proxy is asked to reach (policy may allow public
    /// hosts only through a proxy). Errors: `PermissionDenied` when no address was allowed
    /// (the message names each refused one and why), else the last connect error.
    pub fn net_connect(
        &self,
        scheme: &str,
        host: &str,
        port: u16,
        via_proxy: bool,
        timeout: Option<std::time::Duration>,
    ) -> io::Result<crate::net::Connected> {
        crate::net::connect(
            &self.authz,
            &|k| self.env(k).map(OsStr::to_os_string),
            &format!("{} net.connect", self.applet),
            crate::net::Dest {
                scheme,
                host,
                port,
                via_proxy,
            },
            timeout,
        )
    }

    /// The `net.connect` question for one address (api-0.118), for a protocol library that
    /// connects by itself (an async runtime's socket): ask it with [`RunCtx::net_authorize`]
    /// before connecting. [`RunCtx::net_connect`] does both.
    pub fn net_target(
        &self,
        scheme: &str,
        host: &str,
        sa: std::net::SocketAddr,
        via_proxy: bool,
    ) -> crate::net::NetTarget {
        crate::net::target(scheme, host, sa, via_proxy)
    }

    /// Authorizes `net.connect` on `t` (api-0.118): policy, sandbox, audit.
    pub fn net_authorize(&self, t: &crate::net::NetTarget) -> Result<(), RunError> {
        self.authz
            .check_net(&format!("{} net.connect", self.applet), t)
            .map_err(RunError::Denied)
    }

    /// Whether this stage may take a secret written out on its command line (api-0.119,
    /// docs/13-curl.md decision 4): `--allow-inline-secrets`, or `secrets: {allow_inline:
    /// true}` in `config.yml`. An applet refuses a literal password or token otherwise,
    /// pointing to `@cred:NAME`; either way it never prints the value.
    pub fn allow_inline_secrets(&self) -> bool {
        self.secrets.allow_inline
    }

    /// The secret an `@cred:NAME` argument names (api-0.119, docs/13-curl.md §5), for
    /// sending to `host` (`None`: not sent over a network). In order: the name is checked,
    /// `secret.read` is authorized (policy, audit; the fuzz sandbox refuses), the chain is
    /// asked (`GVNIX_CRED_*`, then `$GVNIX_HOME/creds`, under the stage's profile), and the
    /// secret's `hosts` binding must allow `host`. Call it at the last moment, once per
    /// destination (a redirect to another host asks again), and keep the value out of
    /// argv, environment, messages and output.
    pub fn cred(
        &self,
        reference: &str,
        host: Option<&str>,
    ) -> Result<crate::cred::Secret, RunError> {
        crate::cred::lookup(
            &self.authz,
            &|k| self.env(k).map(OsStr::to_os_string),
            self.secrets.profile.as_deref(),
            &format!("{} secret.read", self.applet),
            reference,
            host,
        )
    }

    /// `text` with each `{@cred:NAME.FIELD}` replaced by that field (api-0.119; a header
    /// like `Authorization: Bearer {@cred:api.token}`), each secret read with
    /// [`RunCtx::cred`] for `host`. `Ok(None)`: `text` has no reference (use it as it is).
    /// The last `.` splits name and field. `{{` is a literal `{`.
    pub fn expand_creds(
        &self,
        text: &str,
        host: Option<&str>,
    ) -> Result<Option<crate::cred::SecretString>, RunError> {
        if !text.contains("{@cred:") {
            return Ok(None);
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(i) = rest.find('{') {
            out.push_str(&rest[..i]);
            let tail = &rest[i..];
            if let Some(t) = tail.strip_prefix("{{") {
                out.push('{');
                rest = t;
                continue;
            }
            let Some(body) = tail.strip_prefix("{@cred:") else {
                out.push('{');
                rest = &tail[1..];
                continue;
            };
            let end = body
                .find('}')
                .ok_or_else(|| RunError::Other(format!("'{{@cred:{body}': no closing '}}'")))?;
            let full = &body[..end];
            let (name, field) = full.rsplit_once('.').ok_or_else(|| {
                RunError::Other(format!(
                    "'{{@cred:{full}}}': name the field (`{{@cred:{full}.token}}`)"
                ))
            })?;
            let s = self.cred(name, host)?;
            let v = s
                .get(field)
                .ok_or_else(|| RunError::Other(format!("secret {name}: no field '{field}'")))?;
            use crate::cred::ExposeSecret;
            out.push_str(v.expose_secret());
            rest = &body[end + 1..];
        }
        out.push_str(rest);
        Ok(Some(crate::cred::SecretString::from(out)))
    }

    /// The monotonic clock, live (api-0.117): for an applet that times what it does while it
    /// runs (ping's round trips and pacing), where [`RunCtx::now`] is the stage's start.
    /// Applets may not call `Instant::now` themselves (G2).
    pub fn monotonic(&self) -> std::time::Instant {
        std::time::Instant::now()
    }

    /// The wall clock, live (api-0.117): nanoseconds since the Unix epoch now, for an
    /// applet that stamps events as they happen (`ping -D`). `GVNIX_TEST_NOW` pins it as it
    /// pins [`RunCtx::now`]. Applets may not call `SystemTime::now` themselves (G2).
    pub fn wall_clock(&self) -> Timestamp {
        if self.env("GVNIX_TEST_NOW").is_some() {
            return self.now_ns;
        }
        match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => d.as_nanos().min(i64::MAX as u128) as i64,
            Err(e) => -(e.duration().as_nanos().min(i64::MAX as u128) as i64),
        }
    }

    /// Sockets (api-0.100, M5.6: `ss`): the kinds and families `want` names, with the
    /// details it asks for (`info`: tcp_info and the congestion algorithm, `mem`: socket
    /// memory). `Unsupported` where the platform has no source yet.
    ///
    /// Test hook: `GVNIX_TEST_NETLINK=FILE` (relative to [`RunCtx::cwd`]) answers from a
    /// recording (`gvnix_sys::net::record`, `cargo xtask net-record`) instead of the kernel.
    pub fn sockets(
        &self,
        want: gvnix_sys::net::SockWant,
    ) -> io::Result<Vec<gvnix_sys::net::SockInfo>> {
        self.net(|n| n.sockets(&want))
    }

    /// Who holds each socket open (api-0.100: `ss -p`), in pid then fd order; group them with
    /// `net::group_owners`. Only processes this user may read; `GVNIX_TEST_PROC` answers from
    /// a fixture's `<pid>/fd/` links.
    pub fn socket_owners(&self) -> io::Result<Vec<gvnix_sys::net::SockOwner>> {
        self.proc_source("")?.socket_owners()
    }

    /// `/proc/net/sockstat` and `sockstat6`'s counters (api-0.101: `ss -s`), in file order;
    /// `GVNIX_TEST_PROC` answers from a fixture's `net/` files.
    pub fn sockstat(&self) -> io::Result<gvnix_sys::net::SockStat> {
        self.proc_source("net/sockstat")?.sockstat()
    }

    /// Network interfaces, in ifindex order (api-0.100: `ip link`). `GVNIX_TEST_NETLINK` as
    /// [`RunCtx::sockets`].
    pub fn links(&self) -> io::Result<Vec<gvnix_sys::net::LinkInfo>> {
        self.net(|n| n.links())
    }

    /// Interface addresses (api-0.100: `ip addr`).
    pub fn addrs(&self) -> io::Result<Vec<gvnix_sys::net::AddrInfo>> {
        self.net(|n| n.addrs())
    }

    /// Routes of every table, v4 then v6 (api-0.100: `ip route`).
    pub fn routes(&self) -> io::Result<Vec<gvnix_sys::net::RouteInfo>> {
        self.net(|n| n.routes())
    }

    /// Neighbour entries (api-0.100: `ip neigh`).
    pub fn neighbours(&self) -> io::Result<Vec<gvnix_sys::net::NeighInfo>> {
        self.net(|n| n.neighbours())
    }

    /// iproute2's names for route tables, protocols and device groups (api-0.100): its
    /// built-ins over `/etc/iproute2`'s files (`GVNIX_TEST_IPROUTE2_DIR`, relative to
    /// [`RunCtx::cwd`], reads another directory instead).
    pub fn ip_names(&self) -> crate::net::IpNames {
        let dir = match self.env("GVNIX_TEST_IPROUTE2_DIR") {
            Some(v) => gvnix_sys::absolutize(self.cwd(), Path::new(v)),
            None => std::path::PathBuf::from("/etc/iproute2"),
        };
        crate::net::IpNames::load(&dir)
    }

    fn net<T>(
        &self,
        f: impl FnOnce(&dyn gvnix_sys::net::NetSource) -> io::Result<T>,
    ) -> io::Result<T> {
        match self.env("GVNIX_TEST_NETLINK") {
            Some(v) => {
                let file = gvnix_sys::absolutize(self.cwd(), Path::new(v));
                f(gvnix_sys::net::net_source_at(&file).as_ref())
            }
            None => f(gvnix_sys::net::net_source()),
        }
    }

    /// [`RunCtx::process_source`], after the policy's path rules for `/proc/<rel>` (02
    /// §9.4a: a rule on `/proc/**` covers what the core reads there for an applet, as it
    /// covers `cat /proc/…`). A fixture is not the system and is not checked.
    fn proc_source(&self, rel: impl AsRef<Path>) -> io::Result<ProcSource> {
        let src = self.process_source();
        if matches!(src, ProcSource::System(_)) && self.authz.checks_paths() {
            let p = Path::new("/proc").join(rel.as_ref());
            self.authz
                .check_path(&p, ActionClass::Read)
                .map_err(|m| io::Error::new(io::ErrorKind::PermissionDenied, m))?;
        }
        Ok(src)
    }

    fn process_source(&self) -> ProcSource {
        match self.env("GVNIX_TEST_PROC") {
            Some(v) => ProcSource::Fixture(gvnix_sys::process_source_at(&gvnix_sys::absolutize(
                self.cwd(),
                Path::new(v),
            ))),
            None => ProcSource::System(gvnix_sys::process_source()),
        }
    }

    /// The fuzz sandbox ([`Authz::confined_to`]) runs no external command.
    fn refuse_exec_in_sandbox(&self, cmd: &OsStr) -> Result<(), RunError> {
        if self.authz.is_confined() {
            return Err(RunError::Denied(format!(
                "permission denied by the test sandbox: running {}",
                Path::new(cmd).display()
            )));
        }
        Ok(())
    }

    /// Check in long loops.
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// From now on SIGINT and SIGTERM cancel this stage instead of ending gvnix
    /// (api-0.135, F34): [`RunCtx::cancelled`] turns true and [`RunCtx::sleep`] returns
    /// `Stop`, so a long-running applet (`retry` watching) writes its last row and its ports
    /// close politely. Children are still sent the signal. The applet then returns
    /// 128 + [`RunCtx::stop_signal`] (130, 143), the status a shell shows for a process the
    /// signal ended. Nothing changes on Windows.
    pub fn catch_stop_signals(&self) -> Result<(), RunError> {
        gvnix_sys::on_stop_signals(self.cancelled.clone()).map_err(RunError::Io)
    }

    /// The same for a command that must remove an unfinished file before it ends
    /// (api-0.169): SIGHUP too, and a signal that is ignored (`nohup`) stays ignored. The
    /// applet returns 128 + [`RunCtx::stop_signal`]. Nothing changes on Windows.
    pub fn catch_end_signals(&self) -> Result<(), RunError> {
        gvnix_sys::on_end_signals(self.cancelled.clone()).map_err(RunError::Io)
    }

    /// A read of `i`, a pipe or a terminal, that waits when the stage is cancelled fails then
    /// (api-0.172). For a stage that catches signals: otherwise one that waits for its input
    /// would see them only when the next bytes come. Ask [`RunCtx::cancelled`] after an error.
    pub fn end_waiting_reads(&self, i: &mut crate::Input) {
        i.end_reads_with(self.cancelled.clone());
    }

    /// The signal [`RunCtx::catch_stop_signals`] or [`RunCtx::catch_end_signals`] caught
    /// (2 SIGINT, 15 SIGTERM, 1 SIGHUP), if any.
    pub fn stop_signal(&self) -> Option<i32> {
        gvnix_sys::stop_signal()
    }

    /// Platform services (file metadata, users, terminal).
    pub fn sys(&self) -> &'static dyn Sys {
        gvnix_sys::sys()
    }

    /// `uname(2)`: this system's kernel name, node name, release, version and machine.
    ///
    /// Test hook: `GVNIX_TEST_UNAME` in the stage environment replaces the system call with
    /// the values it names, in `uname -srvm` order with the node name second:
    /// `"<sysname> <nodename> <release> <version…> <machine>"`, blank-separated. Only the
    /// version may contain blanks: it is everything between the third word and the last.
    /// Fewer than five words is an error, so a mistyped case never reads the real system.
    pub fn uname(&self) -> io::Result<UtsName> {
        match self.env("GVNIX_TEST_UNAME") {
            Some(v) => parse_fake_uname(v.as_encoded_bytes()),
            None => gvnix_sys::sys().uname(),
        }
    }

    /// `nproc`'s counts (api-0.107): `(available, configured)` processors, as
    /// [`gvnix_sys::cpu_counts`] reads them (the affinity mask and `_SC_NPROCESSORS_CONF`,
    /// no cgroup quota, as GNU).
    ///
    /// Test hook: `GVNIX_TEST_CPUS="AVAILABLE CONFIGURED"` replaces them. A malformed value is
    /// an `InvalidInput` error, so a mistyped case never reads the real system.
    pub fn cpus(&self) -> io::Result<(usize, usize)> {
        match self.env("GVNIX_TEST_CPUS") {
            Some(v) => {
                let bad = || {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "GVNIX_TEST_CPUS: want \"AVAILABLE CONFIGURED\"",
                    )
                };
                let t = v.to_str().ok_or_else(bad)?;
                let mut w = t.split_whitespace().map(|x| x.parse::<usize>());
                match (w.next(), w.next(), w.next()) {
                    (Some(Ok(a)), Some(Ok(c)), None) if a > 0 && c > 0 => Ok((a, c)),
                    _ => Err(bad()),
                }
            }
            None => Ok(gvnix_sys::cpu_counts()),
        }
    }

    /// The terminal this stage reads, as `ttyname(STDIN_FILENO)` names it (api-0.122,
    /// `tty`): `Ok(None)` when the stage does not read a terminal. Pass
    /// [`ParseCtx::stdin_tty`]: a stage that reads a pipe or a `<` file is not on a
    /// terminal even when the process's stdin is one (`echo | tty` → `not a tty`).
    ///
    /// Test hook: `GVNIX_TEST_TTY=NAME` (empty: not a terminal) replaces both.
    pub fn stdin_tty_name(&self, stage_reads_terminal: bool) -> io::Result<Option<Vec<u8>>> {
        match self.env("GVNIX_TEST_TTY") {
            Some(v) if v.is_empty() => Ok(None),
            Some(v) => Ok(Some(v.as_encoded_bytes().to_vec())),
            None if !stage_reads_terminal => Ok(None),
            None => gvnix_sys::sys().tty_name(gvnix_sys::Stream::Stdin),
        }
    }

    /// `gethostid(3)` as glibc computes it (api-0.122, `hostid`; [`gvnix_sys::Sys::host_id`]):
    /// `/etc/hostid`, else the host name's IPv4 address with its halves swapped, else 0.
    ///
    /// Test hook: `GVNIX_TEST_HOSTID=HEX` (1-8 hex digits). A malformed value is an
    /// `InvalidInput` error, so a mistyped case never reads the real system.
    pub fn host_id(&self) -> io::Result<u32> {
        match self.env("GVNIX_TEST_HOSTID") {
            Some(v) => v
                .to_str()
                .filter(|t| (1..=8).contains(&t.len()))
                .and_then(|t| u32::from_str_radix(t, 16).ok())
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "GVNIX_TEST_HOSTID: want 1-8 hex digits",
                    )
                }),
            None => gvnix_sys::sys().host_id(),
        }
    }

    /// How many people are signed in, where a system call says so (api-0.157; Windows). `None`
    /// elsewhere: `uptime` counts the entries of the system's files there.
    pub fn signed_in_users(&self) -> Option<u64> {
        gvnix_sys::signed_in_users()
    }

    /// The audit login uid (api-0.122, `logname`; [`gvnix_sys::Sys::login_uid`]): `Ok(None)`
    /// when unset, and (api-0.124) when the kernel has no audit file. The name is
    /// [`RunCtx::passwd_by_uid`] of it, as glibc's `getlogin`.
    ///
    /// Test hook: `GVNIX_TEST_LOGINUID=UID` or `unset`. A malformed value is an
    /// `InvalidInput` error.
    pub fn login_uid(&self) -> io::Result<Option<u32>> {
        match self.env("GVNIX_TEST_LOGINUID") {
            Some(v) if v == "unset" => Ok(None),
            Some(v) => v
                .to_str()
                .and_then(|t| t.parse::<u32>().ok())
                .map(Some)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "GVNIX_TEST_LOGINUID: want a uid or `unset`",
                    )
                }),
            None => gvnix_sys::sys().login_uid(),
        }
    }

    /// The process's real and effective ids and supplementary groups (`id`).
    ///
    /// Test hook: `GVNIX_TEST_IDS="UID EUID GID EGID [G1,G2,…]"` replaces the system calls
    /// (no fifth word: no supplementary groups). A malformed value is an `InvalidInput`
    /// error, so a mistyped case never reads the real system.
    pub fn process_ids(&self) -> io::Result<ProcessIds> {
        match self.env("GVNIX_TEST_IDS") {
            Some(v) => parse_fake_ids(v.as_encoded_bytes()),
            None => gvnix_sys::sys().process_ids(),
        }
    }

    /// `getpwuid(3)`: `Ok(None)` when the user is unknown.
    ///
    /// Test hook: `GVNIX_TEST_PASSWD=FILE` (relative to [`RunCtx::cwd`]) is read instead of
    /// the user database; it is in `/etc/passwd` format. An unreadable file is an error.
    pub fn passwd_by_uid(&self, uid: u32) -> io::Result<Option<Passwd>> {
        match self.fake_db("GVNIX_TEST_PASSWD")? {
            Some(t) => Ok(gvnix_sys::parse_passwd(&t)
                .into_iter()
                .find(|p| p.uid == uid)),
            None => Ok(gvnix_sys::sys().passwd_by_uid(uid)),
        }
    }

    /// `getpwnam(3)`; the same test hook as [`RunCtx::passwd_by_uid`].
    pub fn passwd_by_name(&self, name: &str) -> io::Result<Option<Passwd>> {
        match self.fake_db("GVNIX_TEST_PASSWD")? {
            Some(t) => Ok(gvnix_sys::parse_passwd(&t)
                .into_iter()
                .find(|p| p.name == name)),
            None => Ok(gvnix_sys::sys().passwd_by_name(name)),
        }
    }

    /// `getgrgid(3)`: `Ok(None)` when the group is unknown.
    ///
    /// Test hook: `GVNIX_TEST_GROUP=FILE` (relative to [`RunCtx::cwd`], `/etc/group`
    /// format) is read instead of the group database.
    pub fn group_by_gid(&self, gid: u32) -> io::Result<Option<GroupEntry>> {
        match self.fake_db("GVNIX_TEST_GROUP")? {
            Some(t) => Ok(gvnix_sys::parse_group(&t)
                .into_iter()
                .find(|g| g.gid == gid)),
            None => Ok(gvnix_sys::sys().group_by_gid(gid)),
        }
    }

    /// `getgrnam(3)`; the same test hook as [`RunCtx::group_by_gid`].
    pub fn group_by_name(&self, name: &str) -> io::Result<Option<GroupEntry>> {
        match self.fake_db("GVNIX_TEST_GROUP")? {
            Some(t) => Ok(gvnix_sys::parse_group(&t)
                .into_iter()
                .find(|g| g.name == name)),
            None => Ok(gvnix_sys::sys().group_by_name(name)),
        }
    }

    /// `getgrouplist(3)`: the groups of user `name` with login group `gid`, `gid` first
    /// (`id USER`, `groups USER`). `Ok(None)` where the platform cannot tell. Under
    /// `GVNIX_TEST_GROUP` it is computed from that file ([`gvnix_sys::grouplist`]).
    pub fn user_groups(&self, name: &str, gid: u32) -> io::Result<Option<Vec<u32>>> {
        match self.fake_db("GVNIX_TEST_GROUP")? {
            Some(t) => Ok(Some(gvnix_sys::grouplist(
                &gvnix_sys::parse_group(&t),
                name,
                gid,
            ))),
            None => Ok(gvnix_sys::sys().user_groups(name, gid)),
        }
    }

    /// The mount table, in kernel order (`df`). `Unsupported` where the platform has
    /// none ([`gvnix_sys::OS`] names it for the message).
    ///
    /// Test hook: `GVNIX_TEST_MOUNTINFO=FILE` (relative to [`RunCtx::cwd`]) is parsed
    /// instead; it is in `/proc/self/mountinfo` format (proc(5)).
    ///
    /// On Linux the system table is a read of `/proc/self/mountinfo`, checked as one like
    /// every other `/proc` read (release sweep 10: a policy refusing `/proc/**` reads did
    /// not stop `df` listing every mount).
    pub fn mounts(&self) -> io::Result<Vec<MountEntry>> {
        match self.fake_db("GVNIX_TEST_MOUNTINFO")? {
            Some(t) => Ok(gvnix_sys::parse_mountinfo(&t)),
            None => {
                #[cfg(target_os = "linux")]
                if self.authz.checks_paths() {
                    self.authz
                        .check_path(Path::new("/proc/self/mountinfo"), ActionClass::Read)
                        .map_err(|m| io::Error::new(io::ErrorKind::PermissionDenied, m))?;
                }
                gvnix_sys::sys().mounts()
            }
        }
    }

    /// `statvfs(2)` of the file system holding `p`, authorized as a read like
    /// [`AuthFs::statfs`].
    ///
    /// Test hook: `GVNIX_TEST_STATFS=FILE` (relative to [`RunCtx::cwd`]) holds lines
    /// `TARGET BSIZE BLOCKS BFREE BAVAIL FILES FFREE` (TARGET may contain blanks); the answer is the line whose TARGET
    /// is the longest whole-component prefix of `p` made absolute. No match is `ENOENT`, a
    /// malformed line `InvalidInput`.
    pub fn statfs(&self, p: &Path) -> io::Result<FsStats> {
        match self.fake_db("GVNIX_TEST_STATFS")? {
            Some(t) => {
                self.authorize_path(p, ActionClass::Read)
                    .map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;
                fake_statfs(&t, &gvnix_sys::absolutize(self.cwd(), p))
            }
            None => self.fs().statfs(p),
        }
    }

    /// The contents of the test-fake file an env var names, if it is set.
    fn fake_db(&self, var: &str) -> io::Result<Option<Vec<u8>>> {
        let Some(v) = self.env(var) else {
            return Ok(None);
        };
        let path = gvnix_sys::absolutize(self.cwd(), Path::new(v));
        std::fs::read(&path)
            .map(Some)
            .map_err(|e| io::Error::new(e.kind(), format!("{var}={}: {e}", path.display())))
    }

    /// For spill files.
    pub fn tmp_dir(&self) -> &Path {
        &self.tmp
    }

    /// `--store` for this stage (F16): sets the `GVNIX_STORE` its [`RunCtx::store_cfg`]
    /// reads. `None` leaves the environment's.
    #[doc(hidden)]
    pub fn with_store(mut self, b: Option<crate::store::Backend>) -> RunCtx {
        if let Some(b) = b {
            self.env.insert("GVNIX_STORE".into(), b.name().into());
        }
        self
    }

    /// The store this stage's sorts and groups were asked to use (F16, api-0.77): its
    /// environment's `GVNIX_STORE` (which `--store` sets) and `GVNIX_STORE_MEMORY`, in
    /// [`RunCtx::tmp_dir`].
    pub fn store_cfg(&self) -> crate::store::StoreCfg {
        let mut c = crate::store::StoreCfg::from_env(|k| self.env(k).map(OsStr::to_os_string));
        c.dir = self.tmp.clone();
        c
    }

    /// The seed the user gave this stage (`--seed N`, else `GVNIX_SEED`; 02 §5.2), `None`
    /// when neither was given. Use [`RunCtx::rng`] for random choices (`sort -R`, `shuf`);
    /// this is for applets that also have their own source (`--random-source`) and must
    /// know whether a seed was given.
    pub fn seed(&self) -> Option<u64> {
        self.seed
    }

    /// Bytes from the operating system's cryptographically secure generator
    /// (`getrandom(2)` on Linux), for names an attacker must not predict: `mktemp`'s
    /// X's, `sed -i`'s temporary file. Unlike [`RunCtx::rng`], `--seed`/`GVNIX_SEED` never
    /// apply, so tests check such names by pattern, not by value (api-0.49).
    pub fn secure_random(&self, buf: &mut [u8]) -> io::Result<()> {
        gvnix_sys::secure_random(buf)
    }

    /// One secure `u64` (see [`RunCtx::secure_random`]).
    pub fn secure_u64(&self) -> io::Result<u64> {
        let mut b = [0u8; 8];
        self.secure_random(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }

    /// A random generator for this stage: seeded from [`RunCtx::seed`] when the user gave
    /// one (the same seed gives the same choices on every build and platform), from the OS
    /// otherwise. Not cryptographic. It is derived from the seed, not equal to the stage's
    /// `random()` sequence, so a query's `random()` is independent of the applet's choices.
    pub fn rng(&self) -> Rng {
        match self.seed {
            Some(s) => Rng::new(s ^ APPLET_STREAM),
            None => Rng::new(Rng::os_seed()),
        }
    }

    /// A watch set for followed files (`tail -f`/`-F`, api-0.38): inotify on Linux.
    /// `Err(Unsupported)` elsewhere: then poll at the `-s` interval with [`RunCtx::sleep`],
    /// as GNU does without inotify. Relative paths are resolved against [`RunCtx::cwd`].
    /// Watching reads nothing, so it needs no action of its own: the files were authorized
    /// when they were opened.
    pub fn watcher(&self) -> io::Result<FileWatcher> {
        Ok(FileWatcher {
            inner: gvnix_sys::Watcher::new()?,
            cwd: self.cwd.clone(),
        })
    }

    /// Whether process `pid` still exists (api-0.39, GNU `tail --pid`: `kill(pid, 0)`, a
    /// process we may not signal counts as alive). `None` where the platform cannot tell
    /// (GNU then warns that `--pid` is not supported and ignores it).
    pub fn pid_alive(&self, pid: u32) -> Option<bool> {
        gvnix_sys::sys().pid_alive(pid)
    }

    /// How many threads this stage may use for its own work (api-0.40): `GVNIX_THREADS`
    /// in the stage environment (a positive number), else the processors available to the
    /// process. Always at least 1. Use them through [`RunCtx::par_map`].
    pub fn workers(&self) -> usize {
        if let Some(n) = self
            .env("GVNIX_THREADS")
            .and_then(|v| v.to_str())
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|&n| n > 0)
        {
            return n;
        }
        std::thread::available_parallelism().map_or(1, |n| n.get())
    }

    /// Runs `f` on every item on up to `threads` threads (capped by
    /// [`RunCtx::workers`]; the calling thread is one of them) and returns the results in
    /// the items' order (api-0.40). Items are handed out one at a time, so uneven jobs
    /// balance. A panic in a job is raised again in the caller once every thread has
    /// stopped (the stage's panic isolation then reports it). Jobs that run long should
    /// check [`RunCtx::cancelled`]. With one thread or one item nothing is spawned.
    pub fn par_map<T, R, F>(&self, threads: usize, items: Vec<T>, f: F) -> Vec<R>
    where
        T: Send,
        R: Send,
        F: Fn(T) -> R + Sync,
    {
        let n = threads.min(self.workers()).min(items.len()).max(1);
        if n == 1 {
            return items.into_iter().map(f).collect();
        }
        let len = items.len();
        let slots: Vec<std::sync::Mutex<Option<T>>> = items
            .into_iter()
            .map(|t| std::sync::Mutex::new(Some(t)))
            .collect();
        let results: Vec<std::sync::Mutex<Option<R>>> =
            (0..len).map(|_| std::sync::Mutex::new(None)).collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let work = || {
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= len {
                    break;
                }
                let item = slots[i].lock().unwrap_or_else(|e| e.into_inner()).take();
                if let Some(item) = item {
                    let r = f(item);
                    *results[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                }
            }
        };
        std::thread::scope(|s| {
            let hs: Vec<_> = (1..n).map(|_| s.spawn(work)).collect();
            let mine = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            // join every thread before raising a panic, so none outlives the scope's data
            let theirs: Vec<_> = hs.into_iter().map(|h| h.join()).collect();
            if let Err(p) = mine {
                std::panic::resume_unwind(p);
            }
            for r in theirs {
                if let Err(p) = r {
                    std::panic::resume_unwind(p);
                }
            }
        });
        results
            .into_iter()
            .map(|m| {
                m.into_inner()
                    .unwrap_or_else(|e| e.into_inner())
                    .expect("every item ran")
            })
            .collect()
    }

    /// All file-system changes go through this.
    pub fn fs(&self) -> &AuthFs {
        &self.fs
    }

    /// [`AuthFs::walk`] with this run's cancel flag filled in (api-0.109): what an applet
    /// calls, so every walk stops when the run is cancelled (docs/08 §walk).
    pub fn walk<V: crate::walk::Visitor>(
        &self,
        root: &Path,
        opts: crate::walk::WalkOpts<'_>,
        v: &mut V,
    ) -> crate::walk::Control {
        let o = crate::walk::WalkOpts {
            cancel: Some(&self.cancelled),
            ..opts
        };
        self.fs.walk(root, &o, v)
    }

    /// Cancellable sleep: `Flow::Stop` if cancelled meanwhile.
    ///
    /// Test hook: with `GVNIX_TEST_MAX_SLEEP=<ms>` in the process environment, each call
    /// waits at most that long (fuzzing and tests cannot be held up by a parsed interval).
    pub fn sleep(&self, d: Duration) -> Flow {
        let step = Duration::from_millis(20);
        let mut left = test_max_sleep().map_or(d, |cap| d.min(cap));
        while !left.is_zero() {
            if self.cancelled() {
                return Flow::Stop;
            }
            let s = left.min(step);
            std::thread::sleep(s);
            left -= s;
        }
        if self.cancelled() {
            Flow::Stop
        } else {
            Flow::Continue
        }
    }

    /// Whether [`RunCtx::sleep`] is shortened by the test hook (`GVNIX_TEST_MAX_SLEEP`: the
    /// edge cases and fuzzing set it) (api-0.144). An applet that repeats forever on a
    /// parsed interval (`vmstat 5`) may bound its repetitions only when this is true: a
    /// fuzz input such as `vmstat 1 4000` must end within the target's budget, a real
    /// `vmstat 5` must not stop after N reports (vmstat review round 1, 2026-12-09).
    pub fn sleep_is_capped(&self) -> bool {
        test_max_sleep().is_some()
    }

    /// This context with its working directory moved to `dir` (relative to `ctx.cwd()`), as
    /// after `chdir(dir)` (api-0.62, `env -C DIR`): [`RunCtx::spawn_external`],
    /// [`RunCtx::run_applet`] and `ctx.fs()` then work there. Nothing is checked: an applet
    /// reports the directory's errors itself first (`ctx.fs().metadata`, `access`).
    pub fn with_cwd(&self, dir: &Path) -> RunCtx {
        let mut c = self.fork(self.applet);
        c.cwd = gvnix_sys::absolutize(&self.cwd, dir);
        c.fs = AuthFs::new(c.cwd.clone(), c.authz.clone());
        c
    }

    /// This context's environment with `env`'s changes applied.
    fn child_env(&self, env: &EnvDelta) -> BTreeMap<OsString, OsString> {
        let mut m = if env.clear {
            BTreeMap::new()
        } else {
            self.env.clone()
        };
        for k in &env.unset {
            m.remove(k);
        }
        for (k, v) in &env.set {
            m.insert(k.clone(), v.clone());
        }
        m
    }

    /// Starts `cmd` in `dir` as `execvp` would run it: found on the child's `PATH`, and a
    /// file the kernel cannot execute (no `#!`) run as `/bin/sh FILE ARG…`.
    fn start(
        &self,
        dir: &Path,
        cmd: &OsStr,
        args: &[OsString],
        env: &EnvDelta,
        stdin: ChildIo,
        stdout: ChildIo,
    ) -> Result<Child, RunError> {
        self.start_in(
            dir,
            None,
            cmd,
            args,
            env,
            [stdin, stdout, ChildIo::Inherit],
            true,
        )
    }

    /// [`RunCtx::start`]; with `handle`, the child starts in that open directory (by
    /// descriptor, `fchdir`), and `dir` is only what `#!`-less scripts are found from.
    #[allow(clippy::too_many_arguments)]
    fn start_in(
        &self,
        dir: &Path,
        handle: Option<&crate::DirHandle>,
        cmd: &OsStr,
        args: &[OsString],
        env: &EnvDelta,
        [stdin, stdout, stderr]: [ChildIo; 3],
        checked: bool,
    ) -> Result<Child, RunError> {
        self.refuse_exec_in_sandbox(cmd)?;
        let vars = self.child_env(env);
        // api-0.133: the program that will run, found as the spawn finds it (the child's
        // PATH, `dir`), checked and audited before it starts. Not when it is gvnix itself
        // ([`RunCtx::spawn_gvnix`], `checked == false`): the child checks and audits its own
        // actions, as `gvnix sh` leaves an applet's to the applet.
        if checked {
            let files = gvnix_sys::program_paths(
                cmd,
                vars.get(OsStr::new("PATH")).map(OsString::as_os_str),
                dir,
            );
            let mut command = Path::new(cmd).display().to_string();
            for a in args {
                command.push(' ');
                command.push_str(&a.to_string_lossy());
            }
            self.authz
                .check_exec(&command, &files)
                .map_err(RunError::Denied)?;
        }
        let spawn = |prog: &OsStr, script: Option<&Path>| -> io::Result<Child> {
            let mut c = Command::new(prog);
            #[cfg(unix)]
            if !checked {
                // gvnix itself: argv[0] `gvnix`, so the child goes by its arguments whatever
                // the binary's file is called (a copy named `retry` would run `retry` again)
                use std::os::unix::process::CommandExt as _;
                c.arg0("gvnix");
            }
            if let Some(f) = script {
                c.arg(f);
            }
            c.args(args).env_clear().envs(&vars);
            match handle {
                Some(h) => h.set_child_cwd(&mut c)?,
                None => {
                    c.current_dir(dir);
                }
            }
            c.stdin(stdin.stdio()?)
                .stdout(stdout.stdio()?)
                .stderr(stderr.stdio()?);
            c.spawn()
        };
        match spawn(cmd, None) {
            Ok(c) => Ok(c),
            Err(e) if is_enoexec(&e) => match script_path(dir, cmd, &vars) {
                Some(file) => spawn(OsStr::new("/bin/sh"), Some(&file)).map_err(RunError::Io),
                None => Err(RunError::Io(e)),
            },
            Err(e) => Err(RunError::Io(e)),
        }
    }

    /// Starts an external command (its `Exec` action was checked at plan time, from the
    /// applet's `actions()`) in `ctx.cwd()`, with this context's environment plus `env`,
    /// to be run with [`ExternalChild::run_with`]. stderr is inherited.
    ///
    /// api-0.62: the stage's stdin and stdout are given to the child directly when they are
    /// OS files or streams with nothing buffered — a terminal stays a terminal, as after
    /// GNU `env`'s `exec` — and are pipes that `run_with` feeds otherwise (an in-process
    /// edge, input the stage already read). A spawn error is the `exec` error: `NotFound`
    /// for GNU's 127, anything else for its 126.
    pub fn spawn_external(
        &self,
        cmd: &OsStr,
        args: &[OsString],
        env: &EnvDelta,
        io: &mut StageIo,
    ) -> Result<ExternalChild, RunError> {
        let stdin = io.input(0).os_file().map_or(ChildIo::Pipe, ChildIo::File);
        let stdout = io.out().os_file().map_or(ChildIo::Pipe, ChildIo::File);
        let child = self.start(&self.cwd, cmd, args, env, stdin, stdout)?;
        Ok(ExternalChild::new(child))
    }

    /// Starts an external command in directory `dir` (relative to `ctx.cwd()`) with stdin
    /// from the null device and stdout piped (read it with [`ExternalChild::pipe_out`]);
    /// stderr is inherited (`find -exec`, `-execdir`). Its `Exec` action was checked at
    /// plan time.
    pub fn spawn_external_in(
        &self,
        dir: &Path,
        cmd: &OsStr,
        args: &[OsString],
        env: &EnvDelta,
    ) -> Result<ExternalChild, RunError> {
        let dir = gvnix_sys::absolutize(&self.cwd, dir);
        let child = self.start(&dir, cmd, args, env, ChildIo::Null, ChildIo::Pipe)?;
        Ok(ExternalChild::new(child))
    }

    /// [`RunCtx::spawn_external_in`], in the open directory `dir` (api-0.74): the child
    /// `fchdir`s to it before `exec`, as GNU `find -execdir` does, so a directory renamed
    /// or swapped for a link since it was opened cannot redirect the command.
    pub fn spawn_external_at(
        &self,
        dir: &crate::DirHandle,
        cmd: &OsStr,
        args: &[OsString],
        env: &EnvDelta,
    ) -> Result<ExternalChild, RunError> {
        let shown = dir.path();
        let child = self.start_in(
            &shown,
            Some(dir),
            cmd,
            args,
            env,
            [ChildIo::Null, ChildIo::Pipe, ChildIo::Inherit],
            true,
        )?;
        Ok(ExternalChild::new(child))
    }

    /// Starts `gvnix ARGS…`, this binary, as a child (api-0.134, `retry`'s attempts): in
    /// `ctx.cwd()` with this context's environment, stdin and stdout the null device, stderr
    /// inherited, or the null device when `quiet`. Not an `exec` action: the child plans,
    /// checks and audits its own actions (`gvnix run 'curl -s URL'`), as `gvnix sh` leaves
    /// an applet's to the applet. The fuzz sandbox starts nothing.
    pub fn spawn_gvnix(&self, args: &[OsString], quiet: bool) -> Result<ExternalChild, RunError> {
        self.start_gvnix(args, [ChildIo::Null, ChildIo::Null, stderr_of(quiet)])
    }

    /// [`RunCtx::spawn_gvnix`] with stdout and stderr on pipes (api-0.149), for
    /// [`ExternalChild::wait_captured`].
    pub fn spawn_gvnix_captured(&self, args: &[OsString]) -> Result<ExternalChild, RunError> {
        self.start_gvnix(args, [ChildIo::Null, ChildIo::Pipe, ChildIo::Pipe])
    }

    fn start_gvnix(&self, args: &[OsString], io: [ChildIo; 3]) -> Result<ExternalChild, RunError> {
        let exe = std::env::current_exe().map_err(RunError::Io)?;
        let child = self.start_in(
            &self.cwd,
            None,
            exe.as_os_str(),
            args,
            &EnvDelta::default(),
            io,
            false,
        )?;
        Ok(ExternalChild::new(child))
    }

    /// Starts an external program (api-0.134, `retry -- PROGRAM ARGS…`), checked and
    /// audited as `gvnix.exec` on the file that runs (api-0.133): in `ctx.cwd()` with this
    /// context's environment, stdin and stdout the null device, stderr inherited, or the
    /// null device when `quiet`. Wait for it with [`ExternalChild::wait_for`].
    pub fn spawn_external_quiet(
        &self,
        cmd: &OsStr,
        args: &[OsString],
        quiet: bool,
    ) -> Result<ExternalChild, RunError> {
        let child = self.start_in(
            &self.cwd,
            None,
            cmd,
            args,
            &EnvDelta::default(),
            [ChildIo::Null, ChildIo::Null, stderr_of(quiet)],
            true,
        )?;
        Ok(ExternalChild::new(child))
    }

    /// [`RunCtx::spawn_external_quiet`] with stdout and stderr on pipes (api-0.149), for
    /// [`ExternalChild::wait_captured`].
    pub fn spawn_external_captured(
        &self,
        cmd: &OsStr,
        args: &[OsString],
    ) -> Result<ExternalChild, RunError> {
        let child = self.start_in(
            &self.cwd,
            None,
            cmd,
            args,
            &EnvDelta::default(),
            [ChildIo::Null, ChildIo::Pipe, ChildIo::Pipe],
            true,
        )?;
        Ok(ExternalChild::new(child))
    }

    /// Starts an external program with its stdin and stdout on pipes that the caller talks over
    /// (api-0.173, the command of a package: [`ExternalChild::feed`], [`ExternalChild::output`]),
    /// checked and audited as `gvnix.exec` on the file that runs; stderr is inherited. Wait for
    /// it with [`ExternalChild::wait_for`].
    pub fn spawn_external_piped(
        &self,
        cmd: &OsStr,
        args: &[OsString],
        env: &EnvDelta,
    ) -> Result<ExternalChild, RunError> {
        let child = self.start(&self.cwd, cmd, args, env, ChildIo::Pipe, ChildIo::Pipe)?;
        Ok(ExternalChild::new(child))
    }

    /// Runs another registered applet in-process on this stage's ports (`env APPLET`,
    /// `nohup APPLET`), in this context's directory with its environment plus `env`. Its
    /// actions are checked against the policy first.
    ///
    /// api-0.62: as `gvnix APPLET` would run it. Its arguments are parsed with the changed
    /// environment (`env -i COLUMNS=40 ls`); a usage error or `--help` is its own, with its
    /// own status; it describes itself and takes the stage's output over with its own
    /// schema and text formatter — an in-process consumer that reads rows gets its rows as
    /// that text, since the stage was planned as the calling applet's text; an error it
    /// returns is reported under its name with its `FAILURE_EXIT`.
    pub fn run_applet(
        &self,
        name: &str,
        args: &[OsString],
        env: &EnvDelta,
        io: &mut StageIo,
    ) -> Result<Status, RunError> {
        let applet = crate::registry::find(name)
            .ok_or_else(|| RunError::Other(format!("{name}: no such applet")))?;
        let prog = applet.meta().name;
        let mut child = self.fork(prog);
        child.env = self.child_env(env);
        let mut argv = vec![OsString::from(name)];
        argv.extend(args.iter().cloned());
        let stdin_tty =
            io.input(0).is_os_file() && self.sys().is_terminal(gvnix_sys::Stream::Stdin);
        let pctx = ParseCtx {
            prog: prog.into(),
            env: child.env.clone(),
            localtime: Some(child.localtime.clone()),
            cwd: child.cwd.clone(),
            stdout_tty: io.out().is_terminal(),
            term_size: io
                .out()
                .is_terminal()
                .then(|| gvnix_sys::terminal_size(gvnix_sys::Stream::Stdout))
                .flatten(),
            stdin_tty,
            ..Default::default()
        };
        let parsed = match applet.parse(&argv, &pctx) {
            Ok(p) => p,
            Err(f) => {
                let (err, out) = (f.stderr(prog), f.stdout(prog));
                if !err.is_empty() {
                    let _ = io.err().bytes(err.as_bytes());
                }
                if !out.is_empty() {
                    let _ = io.out().bytes(out.as_bytes());
                }
                return Ok(Status::code(f.code()));
            }
        };
        let plan = PlanCtx {
            prog: prog.into(),
            ..Default::default()
        };
        let actions = applet.actions(&parsed, &plan);
        self.authz
            .hooks()
            .authorize(&Default::default(), prog, &actions)
            .map_err(RunError::Denied)?;
        child.authz.note_planned(&actions);
        let req = crate::Requirements {
            text: true,
            ..Default::default()
        };
        let described = match applet.describe(&parsed, &[], &req, &plan) {
            Ok(d) => d,
            Err(e) => {
                let _ = io.err().line(format!("{prog}: {e}").as_bytes());
                return Ok(Status::code(applet.failure_exit()));
            }
        };
        let fmt = applet.text_formatter(&parsed, &described.schema);
        io.nest_output(prog, described.schema.clone(), fmt);
        match applet.run(&parsed, &mut child, io) {
            Ok(st) => Ok(st),
            Err(RunError::Denied(m)) => Err(RunError::Denied(m)),
            Err(e) => {
                // as `finish_run`, under the nested applet's name
                let _ = io.out().flush();
                let _ = io.err().line(format!("{prog}: {e}").as_bytes());
                Ok(Status::worst(
                    io.status(),
                    Status::code(applet.failure_exit()),
                ))
            }
        }
    }
}

/// `GVNIX_TEST_UNAME`: see [`RunCtx::uname`].
fn parse_fake_uname(s: &[u8]) -> io::Result<UtsName> {
    let w: Vec<&[u8]> = s
        .split(|c| matches!(c, b' ' | b'\t' | b'\n'))
        .filter(|p| !p.is_empty())
        .collect();
    let n = w.len();
    if n < 5 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid GVNIX_TEST_UNAME: expected at least 5 words, got {n}"),
        ));
    }
    Ok(UtsName {
        sysname: w[0].to_vec(),
        nodename: w[1].to_vec(),
        release: w[2].to_vec(),
        version: w[3..n - 1].join(&b' '),
        machine: w[n - 1].to_vec(),
    })
}

/// `GVNIX_TEST_IDS`: see [`RunCtx::process_ids`].
fn parse_fake_ids(s: &[u8]) -> io::Result<ProcessIds> {
    let bad = |why: &str| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid GVNIX_TEST_IDS: {why} (want \"UID EUID GID EGID [G1,G2,...]\")"),
        )
    };
    let text = std::str::from_utf8(s).map_err(|_| bad("not UTF-8"))?;
    let w: Vec<&str> = text.split_ascii_whitespace().collect();
    if !(4..=5).contains(&w.len()) {
        return Err(bad(&format!("{} words", w.len())));
    }
    let id = |x: &str| {
        x.parse::<u32>()
            .map_err(|_| bad(&format!("{x:?} is not an id")))
    };
    let groups = match w.get(4) {
        Some(g) => g.split(',').map(id).collect::<io::Result<Vec<u32>>>()?,
        None => Vec::new(),
    };
    Ok(ProcessIds {
        uid: id(w[0])?,
        euid: id(w[1])?,
        gid: id(w[2])?,
        egid: id(w[3])?,
        groups,
    })
}

/// `GVNIX_TEST_STATFS`: see [`RunCtx::statfs`].
fn fake_statfs(t: &[u8], p: &Path) -> io::Result<FsStats> {
    let bad = |l: &str| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "invalid GVNIX_TEST_STATFS line {l:?}: want TARGET BSIZE BLOCKS BFREE BAVAIL FILES FFREE"
            ),
        )
    };
    let mut best: Option<(usize, FsStats)> = None;
    for line in String::from_utf8_lossy(t).lines() {
        let w: Vec<&str> = line.split_ascii_whitespace().collect();
        if w.is_empty() || w[0].starts_with('#') {
            continue;
        }
        if w.len() < 7 {
            return Err(bad(line));
        }
        let n: Vec<u64> = w[w.len() - 6..]
            .iter()
            .map(|x| x.parse::<u64>())
            .collect::<Result<_, _>>()
            .map_err(|_| bad(line))?;
        // TARGET is everything before the six numbers (it may contain blanks)
        let target = w[..w.len() - 6].join(" ");
        let target = Path::new(&target);
        if p.starts_with(target) {
            let depth = target.components().count();
            if best.as_ref().is_none_or(|(d, _)| depth > *d) {
                let st = FsStats {
                    block_size: n[0],
                    blocks: n[1],
                    blocks_free: n[2],
                    blocks_avail: n[3],
                    files: n[4],
                    files_free: n[5],
                    ..FsStats::default()
                };
                best = Some((depth, st));
            }
        }
    }
    best.map(|(_, s)| s)
        .ok_or_else(|| io::Error::from_raw_os_error(2)) // ENOENT (2 on Linux and macOS)
}

/// `GVNIX_TEST_MAX_SLEEP` (milliseconds), read once per process.
fn test_max_sleep() -> Option<Duration> {
    static CAP: std::sync::OnceLock<Option<Duration>> = std::sync::OnceLock::new();
    *CAP.get_or_init(|| {
        std::env::var("GVNIX_TEST_MAX_SLEEP")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(Duration::from_millis)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ctx_now_is_the_stage_clock() {
        // in a ClockScope (the dispatcher's): exactly that instant, nanoseconds kept
        let p = ParseCtx::default();
        {
            let _c = ClockScope::set(1_700_000_000_123_456_789);
            assert_eq!(
                p.now(),
                crate::gnu::Timestamp {
                    secs: 1_700_000_000,
                    nanos: 123_456_789
                }
            );
            // nested scopes restore the outer one
            {
                let _d = ClockScope::set(-1);
                assert_eq!(
                    p.now(),
                    crate::gnu::Timestamp {
                        secs: -1,
                        nanos: 999_999_999
                    }
                );
            }
            assert_eq!(p.now().secs, 1_700_000_000);
        }
        // outside one: GVNIX_TEST_NOW from the env, as RunCtx's pin
        let mut env = BTreeMap::new();
        env.insert(
            OsString::from("GVNIX_TEST_NOW"),
            OsString::from("2026-01-01T00:00:00Z"),
        );
        let p = ParseCtx {
            env,
            ..Default::default()
        };
        assert_eq!(
            p.now(),
            crate::gnu::Timestamp {
                secs: 1_767_225_600,
                nanos: 0
            }
        );
        // else the system clock (some time after this test was written)
        assert!(ParseCtx::default().now().secs > 1_790_000_000);
    }

    #[test]
    fn parse_ctx_tz_defaults_to_utc_and_reads_tz() {
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/tzdata/2026f");
        let mut c = ParseCtx::default();
        assert_eq!(c.tz().offset_at(1_783_000_000), 0);
        c.localtime = Some(PathBuf::from(format!("{fixtures}/America/New_York")));
        assert_eq!(c.tz().offset_at(1_783_000_000), -14_400);
        c.env.insert("TZ".into(), "Asia/Kolkata".into());
        c.env.insert("TZDIR".into(), fixtures.into());
        assert_eq!(c.tz().offset_at(1_783_000_000), 19_800);
        let r = RunCtx::new(PathBuf::from("/"), c.env.clone(), 0, Arc::default());
        assert_eq!(r.tz(), c.tz());
    }

    fn ctx() -> RunCtx {
        RunCtx::new(
            PathBuf::from("/"),
            [(OsString::from("A"), OsString::from("1"))].into(),
            42,
            Arc::default(),
        )
    }

    #[derive(Clone, Default)]
    struct Mem(Arc<std::sync::Mutex<Vec<u8>>>);
    impl Write for Mem {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// api-0.134 (`retry`): a status, a time limit and a cancellation each end the wait, and
    /// the child is gone afterwards.
    #[test]
    #[cfg_attr(not(unix), ignore)]
    fn wait_for_reports_the_status_or_stops_the_child() {
        let flag = Arc::new(AtomicBool::new(false));
        let c = RunCtx::new(PathBuf::from("/"), BTreeMap::new(), 0, flag.clone());
        let sh = |script: &str| {
            c.spawn_external_quiet(OsStr::new("/bin/sh"), &["-c".into(), script.into()], true)
                .unwrap()
        };
        assert_eq!(
            sh("exit 3").wait_for(&c, None).unwrap(),
            Waited::Exited(Status::code(3))
        );
        assert_eq!(
            sh("kill -TERM $$").wait_for(&c, None).unwrap(),
            Waited::Exited(Status::code(143))
        );
        let t = std::time::Instant::now();
        let child = sh("exec sleep 30");
        let pid = child.id();
        assert_eq!(
            child
                .wait_for(&c, Some(Duration::from_millis(200)))
                .unwrap(),
            Waited::TimedOut
        );
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
        assert!(
            !Path::new(&format!("/proc/{pid}")).exists() || !cfg!(target_os = "linux"),
            "the timed-out child was reaped"
        );
        let child = sh("exec sleep 30");
        flag.store(true, Ordering::Relaxed);
        assert_eq!(child.wait_for(&c, None).unwrap(), Waited::Cancelled);
        assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    }

    /// api-0.149 (`retry --capture`): both streams, only the tail of a long one, what a
    /// timed-out child had written, and no wait for a process left in the background.
    #[test]
    #[cfg_attr(not(unix), ignore)]
    fn wait_captured_keeps_the_tail_of_both_streams() {
        let c = RunCtx::new(PathBuf::from("/"), BTreeMap::new(), 0, Arc::default());
        let run = |script: &str, limit: Option<u64>, max| {
            c.spawn_external_captured(OsStr::new("/bin/sh"), &["-c".into(), script.into()])
                .unwrap()
                .wait_captured(&c, limit.map(Duration::from_millis), max)
                .unwrap()
        };
        let (w, o) = run("echo out; echo err >&2; exit 3", None, 100);
        assert_eq!(w, Waited::Exited(Status::code(3)));
        assert_eq!((&o.stdout.bytes[..], o.stdout.cut), (&b"out\n"[..], false));
        assert_eq!((&o.stderr.bytes[..], o.stderr.cut), (&b"err\n"[..], false));
        // more than a pipe holds on both streams: neither blocks the other
        let (w, o) = run(
            "head -c 3000000 /dev/zero; head -c 3000000 /dev/zero >&2; printf end",
            Some(20_000),
            1000,
        );
        assert_eq!(w, Waited::Exited(Status::OK));
        assert_eq!((o.stdout.bytes.len(), o.stdout.cut), (1000, true));
        assert!(o.stdout.bytes.ends_with(b"\0end"));
        assert_eq!((o.stderr.bytes.len(), o.stderr.cut), (1000, true));
        let (w, o) = run("echo before; exec sleep 30", Some(300), 100);
        assert_eq!(w, Waited::TimedOut);
        assert_eq!(o.stdout.bytes, b"before\n");
        let t = std::time::Instant::now();
        let (w, o) = run("sleep 20 & echo $!", None, 100);
        assert_eq!(w, Waited::Exited(Status::OK));
        assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
        let pid = String::from_utf8(o.stdout.bytes).unwrap();
        let _ = std::process::Command::new("/bin/kill")
            .arg(pid.trim())
            .status();
    }

    #[test]
    fn a_cut_tail_starts_at_a_character() {
        let mut t = Tail::default();
        t.push("aé€".as_bytes(), 4);
        assert_eq!(
            (t.clone().finish(4).bytes, true),
            ("€".as_bytes().to_vec(), true)
        );
        assert_eq!(
            t.clone().finish(6),
            Tail {
                bytes: "aé€".as_bytes().to_vec(),
                cut: false
            }
        );
        // not UTF-8 at all: at most three bytes are given up
        let mut b = Tail::default();
        b.push(&[0x80; 10], 8);
        assert_eq!(b.finish(8).bytes.len(), 5);
    }

    #[test]
    #[cfg_attr(not(unix), ignore)]
    fn spawn_external_in_runs_in_the_directory_and_reports_signals() {
        let m = Mem::default();
        let mut out = crate::Output::new(
            crate::output::Sink::writer(Box::new(m.clone()), false, None, None, false),
            crate::output::LineMode::Bytes,
            gvnix_core::Schema::text(),
        );
        let c = RunCtx::new(PathBuf::from("/"), BTreeMap::new(), 0, Arc::default());
        let sh = |script: &str| {
            c.spawn_external_in(
                Path::new("usr"),
                OsStr::new("/bin/sh"),
                &["-c".into(), script.into()],
                &EnvDelta::default(),
            )
            .unwrap()
        };
        let e = sh("pwd; read x || echo eof; exit 3")
            .pipe_out(&mut out, &c)
            .unwrap();
        assert_eq!(e, ChildExit::Code(3));
        let e = sh("kill -9 $$").pipe_out(&mut out, &c).unwrap();
        assert_eq!(e, ChildExit::Signal(9));
        out.flush();
        assert_eq!(m.0.lock().unwrap().as_slice(), b"/usr\neof\n");
    }

    /// A stage over a `Mem` output and the given input, the way `run_with` sees one.
    fn stage(input: crate::InputSource, out: &Mem) -> StageIo {
        StageIo::wire(
            "t",
            vec![("in".into(), input)],
            crate::OutputTarget::Writer {
                w: Box::new(out.clone()),
                eager: false,
                meta: None,
                probe: None,
                sigpipe: false,
            },
            crate::OutputTarget::Null,
        )
    }

    /// api-0.62 (env's review): the child ending ends the stage, whatever its input is
    /// doing — `gvnix env true` returned only at the terminal's `^D` — and a signal is
    /// `128 + signal`, as a shell reports it.
    #[test]
    #[cfg_attr(not(unix), ignore)]
    fn run_with_ends_with_the_child_and_reports_signals() {
        let (r, w) = std::io::pipe().unwrap(); // `w` stays open: the input never ends
        let out = Mem::default();
        let mut io = stage(crate::InputSource::Reader(Box::new(r), None), &out);
        let c = RunCtx::new(PathBuf::from("/"), BTreeMap::new(), 0, Arc::default());
        let sh = |io: &mut StageIo, script: &str| {
            c.spawn_external(
                OsStr::new("/bin/sh"),
                &["-c".into(), script.into()],
                &EnvDelta::default(),
                io,
            )
            .unwrap()
            .run_with(io, &c)
            .unwrap()
        };
        let t = std::time::Instant::now();
        assert_eq!(sh(&mut io, "echo x; exit 4"), Status::code(4));
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
        assert_eq!(sh(&mut io, "kill -TERM $$"), Status::code(143));
        io.out().flush();
        assert_eq!(out.0.lock().unwrap().as_slice(), b"x\n");
        drop(w);
    }

    /// api-0.62: an OS input and output are the child's own, as after GNU `env`'s `exec`;
    /// a file the kernel cannot run is run by `/bin/sh`, as `execvp` does; `with_cwd`
    /// moves the child.
    #[test]
    #[cfg_attr(not(unix), ignore)]
    fn spawn_external_execs_as_execvp_would() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("in"), "data\n").unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        let script = d.path().join("sub/noshebang");
        std::fs::write(&script, "echo script \"$@\"; pwd\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let input = std::fs::File::open(d.path().join("in")).unwrap();
        let outf = std::fs::File::create(d.path().join("out")).unwrap();
        let sink = Mem::default();
        let mut io = stage(crate::InputSource::File(input, None), &sink);
        io.set_out_file(outf.try_clone().unwrap());
        let mut env = BTreeMap::new();
        env.insert(OsString::from("PATH"), OsString::from("/usr/bin:/bin"));
        let c =
            RunCtx::new(d.path().to_path_buf(), env, 0, Arc::default()).with_cwd(Path::new("sub"));
        let st = c
            .spawn_external(OsStr::new("cat"), &[], &EnvDelta::default(), &mut io)
            .unwrap()
            .run_with(&mut io, &c)
            .unwrap();
        assert_eq!(st, Status::OK);
        let delta = EnvDelta {
            clear: false,
            unset: vec![],
            set: vec![("PATH".into(), ".".into())],
        };
        let st = c
            .spawn_external(OsStr::new("noshebang"), &["a".into()], &delta, &mut io)
            .unwrap()
            .run_with(&mut io, &c)
            .unwrap();
        assert_eq!(st, Status::OK);
        let sub = d.path().join("sub");
        assert_eq!(
            std::fs::read_to_string(d.path().join("out")).unwrap(),
            format!("data\nscript a\n{}\n", sub.display())
        );
        // nothing went through the stage's own writer
        io.out().flush();
        assert!(sink.0.lock().unwrap().is_empty());
    }

    #[test]
    #[cfg_attr(not(unix), ignore)]
    fn names_to_ids_and_access() {
        let s = gvnix_sys::sys();
        assert_eq!(s.user_id("root"), Some(0));
        assert_eq!(s.group_id("root"), Some(0));
        assert_eq!(s.user_id("no-such-user-gvnix"), None);
        let fs = ctx().fs().clone();
        assert!(fs.access(Path::new("/"), gvnix_sys::Access::Read));
        assert!(!fs.access(Path::new("/no/such/file"), gvnix_sys::Access::Read));
    }

    #[test]
    fn env_cwd_now() {
        let c = ctx();
        assert_eq!(c.env("A"), Some(OsStr::new("1")));
        assert_eq!(c.env("B"), None);
        assert_eq!(c.cwd(), Path::new("/"));
        assert_eq!(c.now(), 42);
        assert_eq!(c.env_all().count(), 1);
    }

    #[test]
    fn par_map_keeps_order_and_honours_workers() {
        let c = ctx_env("GVNIX_THREADS", "3");
        assert_eq!(c.workers(), 3);
        assert!(ctx_env("GVNIX_THREADS", "0").workers() >= 1);
        let ids = std::sync::Mutex::new(std::collections::HashSet::new());
        let out = c.par_map(16, (0..100u64).collect(), |i| {
            ids.lock().unwrap().insert(std::thread::current().id());
            std::thread::sleep(Duration::from_millis(1));
            i * i
        });
        assert_eq!(out, (0..100u64).map(|i| i * i).collect::<Vec<_>>());
        let used = ids.lock().unwrap().len();
        assert!((1..=3).contains(&used), "{used} threads");
        // mutable borrows of disjoint parts
        let mut v = vec![3, 1, 2, 9, 8, 7];
        c.par_map(2, v.chunks_mut(3).collect(), |s: &mut [i32]| s.sort());
        assert_eq!(v, [1, 2, 3, 7, 8, 9]);
        assert!(c.par_map(4, Vec::<u8>::new(), |x| x).is_empty());
    }

    #[test]
    fn par_map_raises_a_jobs_panic() {
        let c = ctx_env("GVNIX_THREADS", "4");
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            c.par_map(4, (0..20).collect(), |i: i32| {
                assert_ne!(i, 13, "job 13 fails");
                i
            })
        }));
        assert!(r.is_err());
    }

    fn ctx_env(k: &str, v: &str) -> RunCtx {
        RunCtx::new(
            PathBuf::from("/"),
            [(OsString::from(k), OsString::from(v))].into(),
            42,
            Arc::default(),
        )
    }

    #[test]
    fn uname_honours_the_test_fake() {
        let c = ctx_env(
            "GVNIX_TEST_UNAME",
            "Linux ref 6.8.0-1 #1 SMP PREEMPT_DYNAMIC Thu Sep 24 11:33:16 UTC 2026 x86_64",
        );
        let u = c.uname().unwrap();
        assert_eq!(u.sysname, b"Linux");
        assert_eq!(u.nodename, b"ref");
        assert_eq!(u.release, b"6.8.0-1");
        assert_eq!(
            u.version,
            b"#1 SMP PREEMPT_DYNAMIC Thu Sep 24 11:33:16 UTC 2026"
        );
        assert_eq!(u.machine, b"x86_64");
        // runs of blanks and tabs are one separator; a one-word version works
        let u = ctx_env("GVNIX_TEST_UNAME", "A\tb  c d e\n")
            .uname()
            .unwrap();
        assert_eq!(
            (u.version.as_slice(), u.machine.as_slice()),
            (&b"d"[..], &b"e"[..])
        );
        let e = ctx_env("GVNIX_TEST_UNAME", "Linux ref 6.8 x86_64")
            .uname()
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        assert!(e.to_string().contains("got 4"), "{e}");
    }

    #[cfg(unix)]
    #[test]
    fn uname_without_the_fake_is_the_system_call() {
        assert_eq!(ctx().uname().unwrap(), gvnix_sys::sys().uname().unwrap());
    }

    fn ctx_dir(dir: &Path, vars: &[(&str, &str)]) -> RunCtx {
        RunCtx::new(
            dir.to_path_buf(),
            vars.iter()
                .map(|(k, v)| (OsString::from(k), OsString::from(v)))
                .collect(),
            42,
            Arc::default(),
        )
    }

    /// api-0.82: `GVNIX_TEST_PROC` is read instead of `/proc`, signals are logged there,
    /// and `signal` asks the policy (`Admin` on the pid) first.
    #[cfg(target_os = "linux")]
    #[test]
    fn processes_and_signals_honour_the_test_fake_and_the_policy() {
        let d = tempfile::tempdir().unwrap();
        let me = std::process::id();
        let pd = d.path().join("p").join(me.to_string());
        std::fs::create_dir_all(&pd).unwrap();
        for f in ["stat", "status", "cmdline"] {
            std::fs::copy(format!("/proc/self/{f}"), pd.join(f)).unwrap();
        }
        std::fs::write(d.path().join("p/stat"), "btime 1700000000\n").unwrap();
        std::fs::write(d.path().join("p/uptime"), "500.0 1.0\n").unwrap();
        std::fs::write(d.path().join("p/meminfo"), "MemTotal: 1000 kB\n").unwrap();
        let c = ctx_dir(d.path(), &[("GVNIX_TEST_PROC", "p")]);
        let s = c.processes(gvnix_sys::Want::ALL).unwrap();
        assert_eq!(s.procs.iter().map(|p| p.pid).collect::<Vec<_>>(), [me]);
        // api-0.83: the fixture's `self` link is the own pid; Linux's default pid_max
        assert_eq!(c.own_pid(), None, "no self link yet");
        std::os::unix::fs::symlink(me.to_string(), d.path().join("p/self")).unwrap();
        assert_eq!(c.own_pid(), Some(me));
        assert_eq!((s.pid_max, s.page_size), (32_768, 4096));
        assert_eq!(ctx_dir(d.path(), &[]).own_pid(), Some(std::process::id()));
        assert_eq!(s.boot_secs, 1_700_000_000);
        let r = c
            .process(me, gvnix_sys::Want::default())
            .unwrap()
            .unwrap()
            .reference();
        let h = c
            .open_process(me, gvnix_sys::Want::default())
            .unwrap()
            .unwrap();
        assert!(h.is(&r));
        assert_eq!(c.signal(&h, 15).unwrap(), gvnix_sys::Signalled::Sent);
        assert_eq!(
            std::fs::read_to_string(d.path().join("p/signals")).unwrap(),
            format!("{me} {} 15\n", r.start_ticks)
        );
        // the policy refuses: nothing is sent, nothing is logged
        let denied = ctx_dir(d.path(), &[("GVNIX_TEST_PROC", "p")])
            .with_authz(Arc::new(crate::Authz::deny_all()));
        assert!(matches!(denied.signal(&h, 9), Err(RunError::Denied(_))));
        assert!(denied.authorize_pid(me, ActionClass::Read).is_err());
        let sandbox = ctx_dir(d.path(), &[("GVNIX_TEST_PROC", "p")]).with_authz(Arc::new(
            crate::Authz::allow_all().confined_to(d.path().into()),
        ));
        assert!(matches!(sandbox.signal(&h, 9), Err(RunError::Denied(_))));
        assert!(sandbox.authorize_pid(me, ActionClass::Read).is_ok());
        assert_eq!(
            std::fs::read_to_string(d.path().join("p/signals"))
                .unwrap()
                .lines()
                .count(),
            1
        );
    }

    /// api-0.122: the hooks of `tty`, `hostid` and `logname`; a malformed value never
    /// reaches the system.
    #[test]
    fn tty_hostid_loginuid_hooks() {
        let c = ctx_env("GVNIX_TEST_TTY", "/dev/pts/7");
        assert_eq!(
            c.stdin_tty_name(false).unwrap().as_deref(),
            Some(&b"/dev/pts/7"[..])
        );
        assert_eq!(
            ctx_env("GVNIX_TEST_TTY", "").stdin_tty_name(true).unwrap(),
            None
        );
        assert_eq!(
            ctx_env("X", "y").stdin_tty_name(false).unwrap(),
            None,
            "a pipe"
        );
        assert_eq!(
            ctx_env("GVNIX_TEST_HOSTID", "007f0101").host_id().unwrap(),
            0x007f_0101
        );
        for bad in ["", "123456789", "xyz", "-1"] {
            assert!(
                ctx_env("GVNIX_TEST_HOSTID", bad).host_id().is_err(),
                "{bad:?}"
            );
        }
        assert_eq!(
            ctx_env("GVNIX_TEST_LOGINUID", "1000").login_uid().unwrap(),
            Some(1000)
        );
        assert_eq!(
            ctx_env("GVNIX_TEST_LOGINUID", "unset").login_uid().unwrap(),
            None
        );
        assert!(ctx_env("GVNIX_TEST_LOGINUID", "me").login_uid().is_err());
    }

    /// api-0.107: `GVNIX_TEST_CPUS` pins nproc's counts; a malformed value never reaches the
    /// system; the real counts match the affinity list the kernel reports for this process.
    #[test]
    fn cpu_counts_and_their_hook() {
        assert_eq!(ctx_env("GVNIX_TEST_CPUS", "3 8").cpus().unwrap(), (3, 8));
        for bad in ["", "3", "0 8", "3 x", "3 8 9", "-1 2"] {
            assert!(ctx_env("GVNIX_TEST_CPUS", bad).cpus().is_err(), "{bad:?}");
        }
        let (avail, conf) = ctx().cpus().unwrap();
        assert!(avail >= 1 && conf >= 1);
        #[cfg(target_os = "linux")]
        {
            // `Cpus_allowed_list: 0-3,8` counts the affinity mask
            let st = std::fs::read_to_string("/proc/self/status").unwrap();
            let list = st
                .lines()
                .find_map(|l| l.strip_prefix("Cpus_allowed_list:"))
                .unwrap()
                .trim();
            let n: usize = list
                .split(',')
                .map(|r| match r.split_once('-') {
                    Some((a, b)) => b.parse::<usize>().unwrap() - a.parse::<usize>().unwrap() + 1,
                    None => 1,
                })
                .sum();
            assert_eq!(avail, n, "{list}");
            assert!(conf >= avail);
        }
    }

    #[test]
    fn process_ids_honour_the_test_fake() {
        let i = ctx_env("GVNIX_TEST_IDS", "1000 0 100 5 100,4,27")
            .process_ids()
            .unwrap();
        assert_eq!((i.uid, i.euid, i.gid, i.egid), (1000, 0, 100, 5));
        assert_eq!(i.groups, [100, 4, 27]);
        let i = ctx_env("GVNIX_TEST_IDS", "1 2 3 4").process_ids().unwrap();
        assert!(i.groups.is_empty());
        for bad in ["1 2 3", "1 2 x 4", "1 2 3 4 5,y", "1 2 3 4 5 6"] {
            let e = ctx_env("GVNIX_TEST_IDS", bad).process_ids().unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "{bad}");
        }
        #[cfg(unix)]
        assert_eq!(
            ctx().process_ids().unwrap(),
            gvnix_sys::sys().process_ids().unwrap()
        );
    }

    #[test]
    fn users_groups_mounts_and_statfs_honour_the_test_fakes() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("p"),
            "root:x:0:0::/root:/bin/sh\nme:x:1000:100:Me:/h:/bin/sh\n",
        )
        .unwrap();
        std::fs::write(
            d.path().join("g"),
            "root:x:0:\nusers:x:100:\nadm:x:4:me\nwheel:x:10:other,me\n",
        )
        .unwrap();
        std::fs::write(
            d.path().join("m"),
            "22 1 8:1 / / rw - ext4 /dev/sda1 rw\n30 22 0:25 / /mnt/a\\040b rw - tmpfs tmpfs rw\n",
        )
        .unwrap();
        std::fs::write(d.path().join("s"), "# t bs blocks bfree bavail files ffree\n/ 4096 100 50 40 10 5\n/mnt/a b 1024 8 8 8 2 2\n").unwrap();
        let c = ctx_dir(
            d.path(),
            &[
                ("GVNIX_TEST_PASSWD", "p"),
                ("GVNIX_TEST_GROUP", "g"),
                ("GVNIX_TEST_MOUNTINFO", "m"),
                ("GVNIX_TEST_STATFS", "s"),
            ],
        );
        assert_eq!(c.passwd_by_uid(1000).unwrap().unwrap().name, "me");
        assert_eq!(c.passwd_by_name("root").unwrap().unwrap().uid, 0);
        assert!(c.passwd_by_uid(7).unwrap().is_none());
        assert_eq!(
            c.group_by_gid(10).unwrap().unwrap().members,
            ["other", "me"]
        );
        assert_eq!(c.group_by_name("adm").unwrap().unwrap().gid, 4);
        assert_eq!(c.user_groups("me", 100).unwrap().unwrap(), [100, 4, 10]);
        let m = c.mounts().unwrap();
        assert_eq!(m[1].target, b"/mnt/a b");
        assert_eq!(c.statfs(Path::new("/etc/x")).unwrap().blocks, 100);
        assert_eq!(
            c.statfs(Path::new("/mnt/a")).unwrap().block_size,
            4096,
            "whole components"
        );
        // a missing fake file is an error naming the variable, never the real database
        let e = ctx_dir(d.path(), &[("GVNIX_TEST_PASSWD", "nope")])
            .passwd_by_uid(0)
            .unwrap_err();
        assert!(e.to_string().contains("GVNIX_TEST_PASSWD="), "{e}");
        std::fs::write(d.path().join("s2"), "/ 1 2\n").unwrap();
        let e = ctx_dir(d.path(), &[("GVNIX_TEST_STATFS", "s2")])
            .statfs(Path::new("/"))
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        std::fs::write(d.path().join("s3"), "/mnt 1 2 3 4 5 6\n").unwrap();
        let e = ctx_dir(d.path(), &[("GVNIX_TEST_STATFS", "s3")])
            .statfs(Path::new("/etc"))
            .unwrap_err();
        assert_eq!(gvnix_sys::errno_name(&e), Some("ENOENT"));
    }

    #[test]
    fn sleep_is_capped_follows_the_test_hook() {
        // The hook is read once per process; whatever this test process got, the answer
        // agrees with it (the edge cases and fuzzing run with GVNIX_TEST_MAX_SLEEP=10).
        let c = RunCtx::new(
            PathBuf::from("/"),
            BTreeMap::new(),
            0,
            Arc::new(AtomicBool::new(false)),
        );
        let hook = std::env::var("GVNIX_TEST_MAX_SLEEP")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .is_some();
        assert_eq!(c.sleep_is_capped(), hook);
    }

    #[test]
    fn sleep_is_cancellable() {
        let flag = Arc::new(AtomicBool::new(false));
        let c = RunCtx::new(PathBuf::from("/"), BTreeMap::new(), 0, flag.clone());
        assert_eq!(c.sleep(Duration::from_millis(1)), Flow::Continue);
        flag.store(true, Ordering::Relaxed);
        assert_eq!(c.sleep(Duration::from_secs(60)), Flow::Stop);
    }

    #[test]
    fn authorize_path_uses_the_grant() {
        assert!(
            ctx()
                .authorize_path(Path::new("x"), ActionClass::Read)
                .is_ok()
        );
        let denied = ctx().with_authz(Arc::new(Authz::deny_all()));
        assert!(matches!(
            denied.authorize_path(Path::new("x"), ActionClass::Read),
            Err(RunError::Denied(_))
        ));
    }

    #[test]
    fn fork_shares_cancellation() {
        let flag = Arc::new(AtomicBool::new(false));
        let c = RunCtx::new(PathBuf::from("/"), BTreeMap::new(), 0, flag.clone());
        let f = c.fork("cat");
        flag.store(true, Ordering::Relaxed);
        assert!(f.cancelled());
        assert_eq!(f.applet(), "cat");
    }
}

#[cfg(test)]
mod secure_random_tests {
    use super::*;

    /// api-0.49: `secure_random` comes from the OS and ignores the stage seed; `rng` obeys
    /// it. Two stages with the same `GVNIX_SEED` agree on `rng` and not on `secure_u64`.
    #[test]
    fn secure_random_ignores_the_seed() {
        let ctx = |seed| {
            RunCtx::new(".".into(), Default::default(), 0, Default::default()).with_seed(seed)
        };
        let (a, b) = (ctx(Some(42)), ctx(Some(42)));
        assert_eq!(a.rng().next_u64(), b.rng().next_u64());
        let (x, y) = (
            a.secure_u64().expect("os rng"),
            b.secure_u64().expect("os rng"),
        );
        assert_ne!(x, y, "2^-64 chance of a false failure");
        let mut buf = [0u8; 4096];
        a.secure_random(&mut buf).expect("os rng");
        assert!(
            buf.iter().filter(|&&v| v == 0).count() < 64,
            "not a zero buffer"
        );
    }
}

#[cfg(test)]
mod api_0_117 {
    use super::*;

    fn ctx(env: &[(&str, &str)]) -> RunCtx {
        let env = env
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect();
        RunCtx::new(PathBuf::from("/"), env, 1_000_000_007, Arc::default())
    }

    #[test]
    fn gvnix_test_ping_gives_the_fake() {
        let to: std::net::IpAddr = "10.9.0.1".parse().unwrap();
        let p = ctx(&[("GVNIX_TEST_PING", "dup")])
            .pinger(false, None)
            .unwrap();
        p.send(to, 5, 56).unwrap();
        let now = std::time::Instant::now();
        assert_eq!(p.recv(now).unwrap().map(|e| e.seq), Some(5));
        assert_eq!(p.recv(now).unwrap().map(|e| e.seq), Some(5));
        let e = ctx(&[("GVNIX_TEST_PING", "loud")])
            .pinger(false, None)
            .err()
            .unwrap();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
    }

    /// The policy sees each resolved address: a test policy that denies private addresses
    /// stops a name that resolves to one (rebinding), and lets the loopback through.
    #[test]
    fn net_connect_checks_each_resolved_address() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let _ = s.write_all(b"hi");
            }
        });
        let c = ctx(&[(
            "GVNIX_TEST_RESOLVE",
            "evil.example=10.0.0.9;ok.example=10.0.0.9,127.0.0.1",
        )])
        .with_authz(Arc::new(crate::auth::Authz::deny_net_class_for_test(
            crate::net::AddrClass::Private,
        )));
        let e = c
            .net_connect("http", "evil.example", port, false, None)
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        assert!(e.to_string().contains("10.0.0.9"), "{e}");
        assert!(e.to_string().contains("private"), "{e}");
        // the private address is skipped, the loopback one answers
        let mut got = c
            .net_connect("http", "ok.example", port, false, None)
            .unwrap();
        assert_eq!(got.target.class, crate::net::AddrClass::Loopback);
        assert_eq!(got.target.host, "ok.example");
        let mut b = String::new();
        got.stream.read_to_string(&mut b).unwrap();
        assert_eq!(b, "hi");
        // an unknown name under the hook is not found; a literal needs no resolver
        assert_eq!(
            c.net_resolve("other.example", 1).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(c.net_resolve("[::1]", 7).unwrap()[0].to_string(), "[::1]:7");
    }

    #[test]
    fn the_live_clocks() {
        let c = ctx(&[]);
        let (a, b) = (c.monotonic(), c.monotonic());
        assert!(b >= a);
        // live: well after the stage's pinned start
        assert!(c.wall_clock() > 1_700_000_000_000_000_000);
        // GVNIX_TEST_NOW pins the wall clock too
        assert_eq!(ctx(&[("GVNIX_TEST_NOW", "x")]).wall_clock(), 1_000_000_007);
    }
}

#[cfg(all(test, unix))]
mod api_0_119 {
    use super::*;
    use crate::cred::ExposeSecret;
    use std::os::unix::fs::PermissionsExt;

    const CANARY: &str = "c4n4ry-t0ken-119";

    /// A `$GVNIX_HOME` with `creds/api.yml` (token, bound to api.example.com) and
    /// `creds/open.yml` (no binding), modes 0700/0600.
    fn home() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let c = d.path().join("creds");
        std::fs::create_dir(&c).unwrap();
        std::fs::set_permissions(&c, std::fs::Permissions::from_mode(0o700)).unwrap();
        for (f, body) in [
            (
                "api.yml",
                format!("token: {CANARY}\nhosts: [api.example.com]\n"),
            ),
            ("open.yml", "user: me\npassword: pw\n".to_string()),
        ] {
            let p = c.join(f);
            std::fs::write(&p, body).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        d
    }

    fn ctx(home: &Path) -> RunCtx {
        RunCtx::new(
            PathBuf::from("/"),
            [(OsString::from("GVNIX_HOME"), home.as_os_str().to_owned())].into(),
            1,
            Arc::default(),
        )
        .with_applet("curl")
    }

    #[test]
    fn cred_reads_and_binds_to_hosts() {
        let h = home();
        let c = ctx(h.path());
        let s = c.cred("@cred:api", Some("api.example.com")).unwrap();
        assert_eq!(s.get("token").unwrap().expose_secret(), CANARY);
        // bound: refused for another host, before anything is sent; the value is not in
        // the message
        let e = c.cred("@cred:api", Some("evil.example")).unwrap_err();
        assert!(matches!(e, RunError::Denied(_)), "{e}");
        assert!(e.to_string().contains("not sent to evil.example"), "{e}");
        assert!(!e.to_string().contains(CANARY));
        // not bound: any host
        assert!(c.cred("open", Some("evil.example")).is_ok());
        let e = c.cred("@cred:nope", None).unwrap_err().to_string();
        assert!(e.contains("not found") && e.contains("nope.yml"), "{e}");
        assert!(c.cred("@cred:../x", None).is_err());
    }

    #[test]
    fn expand_creds_fills_fields() {
        let h = home();
        let c = ctx(h.path());
        assert!(c.expand_creds("Accept: */*", None).unwrap().is_none());
        let v = c
            .expand_creds(
                "Authorization: Bearer {@cred:api.token}",
                Some("api.example.com"),
            )
            .unwrap()
            .unwrap();
        assert_eq!(v.expose_secret(), format!("Authorization: Bearer {CANARY}"));
        assert!(!format!("{v:?}").contains(CANARY));
        let v = c
            .expand_creds("{{x} {@cred:open.user}:{@cred:open.password}", None)
            .unwrap()
            .unwrap();
        assert_eq!(v.expose_secret(), "{x} me:pw");
        for bad in ["{@cred:api}", "{@cred:api.token", "{@cred:open.nofield}"] {
            let e = c.expand_creds(bad, Some("api.example.com")).unwrap_err();
            assert!(!e.to_string().contains(CANARY), "{e}");
        }
        assert!(
            c.expand_creds("Bearer {@cred:api.token}", Some("evil.example"))
                .is_err()
        );
    }

    #[test]
    fn policy_and_sandbox_refuse_secret_read() {
        let h = home();
        let denied = ctx(h.path()).with_authz(Arc::new(crate::auth::Authz::deny_all()));
        assert!(matches!(denied.cred("api", None), Err(RunError::Denied(_))));
        let boxed = ctx(h.path()).with_authz(Arc::new(
            crate::auth::Authz::allow_all().confined_to(h.path().to_path_buf()),
        ));
        let e = boxed.cred("api", None).unwrap_err().to_string();
        assert!(e.contains("sandbox"), "{e}");
        assert!(!ctx(h.path()).allow_inline_secrets());
        let c = ctx(h.path()).with_secrets(SecretOpts {
            profile: None,
            allow_inline: true,
        });
        assert!(c.fork("x").allow_inline_secrets());
    }
}
