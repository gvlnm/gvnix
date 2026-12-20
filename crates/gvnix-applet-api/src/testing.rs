//! In-process harness for unit tests and fuzz targets: run an applet on bytes.
//!
//! Test hook: with `GVNIX_TEST_MAX_OUTPUT_BYTES=<bytes>` in the process environment, the
//! stdout sink behaves like a pipe whose reader stopped after that many bytes (04 §9).
//! Unset (what unit tests use), it is uncapped.

use crate::{AppletImpl, Registration, RunCtx, StageIo};
use std::ffi::OsString;
use std::io::Write;
use std::sync::{Arc, Mutex};

/// What an in-process run produced.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub code: u8,
}

/// An in-memory sink, optionally capped. Past the cap every write fails with `BrokenPipe`,
/// which is how a downstream that stopped reading reaches an applet (`Flow::Stop`, 141). A
/// write larger than what is left is taken in part and returns the short count, as a pipe
/// does, so one huge row cannot make the harness itself run out of memory.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>, Option<usize>);

impl Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let mut v = self
            .0
            .lock()
            .map_err(|_| std::io::Error::other("poisoned"))?;
        let take = match self.1 {
            None => b.len(),
            Some(cap) if v.len() >= cap && !b.is_empty() => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "GVNIX_TEST_MAX_OUTPUT_BYTES reached",
                ));
            }
            Some(cap) => (cap - v.len()).min(b.len()),
        };
        v.extend_from_slice(&b[..take]);
        Ok(take)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Runs applet `A` with `args` (without argv[0]) and `stdin`, in the current directory,
/// with an empty environment and time pinned to 2026-01-01T00:00:00Z.
pub fn run<A: AppletImpl>(args: &[&str], stdin: &[u8]) -> RunOutput {
    run_env::<A>(args, stdin, &[])
}

/// [`run`] with these variables as the stage environment (`ctx.env()`), for applets whose
/// test hooks are read from it (`GVNIX_TEST_UNAME`). The clock stays pinned as in [`run`].
pub fn run_env<A: AppletImpl>(args: &[&str], stdin: &[u8], env: &[(&str, &str)]) -> RunOutput {
    let applet = Registration::new::<A>().applet();
    let mut argv: Vec<OsString> = vec![A::META.name.into()];
    argv.extend(args.iter().map(OsString::from));
    let out = Shared(Default::default(), output_cap());
    let err = Shared::default();
    let mut io = StageIo::new(
        Box::new(std::io::Cursor::new(stdin.to_vec())),
        Box::new(out.clone()),
        Box::new(err.clone()),
    );
    let mut ctx = stage_ctx(env);
    let code = applet.main(argv, &mut ctx, &mut io);
    drop(io);
    let take = |s: Shared| s.0.lock().map(|v| v.clone()).unwrap_or_default();
    RunOutput {
        stdout: take(out),
        stderr: take(err),
        code,
    }
}

/// The stage context of an in-process test run: `env` as the stage environment, the
/// clock pinned to 2026-01-01T00:00:00Z, `GVNIX_SEED` honoured, sandboxed under the fuzz
/// runner.
fn stage_ctx(env: &[(&str, &str)]) -> RunCtx {
    let mut stage_env: std::collections::BTreeMap<OsString, OsString> = env
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect();
    // Under the fuzz runner (`GVNIX_TEST_CWD` set), a stage that falls back to `/tmp`
    // (`mktemp`, `sort -T`) writes into the scratch directory too, which xtask removes
    // after the run: the first mktemp G9 run left millions of files in /tmp.
    if let Some(cwd) = std::env::var_os("GVNIX_TEST_CWD")
        && !env.iter().any(|(k, _)| *k == "TMPDIR")
    {
        stage_env.insert("TMPDIR".into(), cwd);
    }
    default_locale(&mut stage_env);
    let ctx = RunCtx::new(
        test_cwd(),
        stage_env,
        1_767_225_600_000_000_000,
        Default::default(),
    )
    // api-0.136: no terminal but a test's own `Pty` (crate::term's fence), so a test or a
    // fuzz input (`stty -F /dev/pts/0 raw`) never reaches one someone is using
    .with_term_fence()
    // an unset TZ is UTC in tests, never the host's /etc/localtime
    .with_localtime(NO_LOCALTIME.into())
    // as the dispatcher does for `GVNIX_SEED` (RunCtx::seed)
    .with_seed(
        env.iter()
            .find(|(k, _)| *k == "GVNIX_SEED")
            .and_then(|(_, v)| v.trim().parse().ok()),
    );
    sandboxed(ctx)
}

/// The row batch [`Feed::Rows`] takes (re-exported: applet crates do not depend on the core).
pub use gvnix_core::Batch;

/// What [`run_rows`] feeds the applet's main input (`in`).
pub enum Feed<'a> {
    /// A byte stream, as `stdin`.
    Bytes(&'a [u8]),
    /// Row batches on an in-process rows edge (the schema is announced before the first
    /// batch that uses it, as a producer stage does).
    Rows(Vec<Batch>),
}

/// What [`run_rows`] collected from the applet's rows output.
#[derive(Debug, Default)]
pub struct RowsOutput {
    /// The rows in order, each with the schema of its batch.
    pub rows: Vec<(std::sync::Arc<gvnix_core::Schema>, Vec<gvnix_core::Value>)>,
    /// Every schema announced on the output, in order.
    pub schemas: Vec<std::sync::Arc<gvnix_core::Schema>>,
    /// Byte frames on the output (a stage that writes text to a rows edge).
    pub bytes: Vec<u8>,
    /// The status the stage ended its output with (`None`: no end-of-stream frame came
    /// before the reader stopped or the run ended).
    pub eos: Option<gvnix_core::Status>,
    /// stderr and the exit code (stdout is the rows port: always empty).
    pub run: RunOutput,
}

/// Runs applet `A` with its main output an in-process **rows** edge, the way a stage feeding
/// a row-reading consumer is wired (cut §2, sha256sum §3 contract requests, api-0.87):
/// `line()` sends text rows and `emit()` batches, and the test reads them back as values.
/// `feed` is the main input, bytes or row batches. `take_rows`: the reader stops (drops its
/// end) after that many rows, as a consumer that closed early (`… | head -1`); the applet
/// sees a closed output there. The environment and clock are [`run_env`]'s.
pub fn run_rows<A: AppletImpl>(
    args: &[&str],
    feed: Feed<'_>,
    env: &[(&str, &str)],
    take_rows: Option<usize>,
) -> RowsOutput {
    use crate::{InputSource, OutputTarget};
    use gvnix_core::{Frame, PortRef, Sequencer, Status};
    use gvnix_ports::{InPort, OutPort};

    let input = match feed {
        Feed::Bytes(b) => InputSource::Reader(Box::new(std::io::Cursor::new(b.to_vec())), None),
        Feed::Rows(batches) => {
            let (mut tx, rx) = gvnix_ports::InProc::pair(16);
            std::thread::spawn(move || {
                let mut seq = Sequencer::new(PortRef::new("out", 0));
                for b in batches {
                    for m in seq.wrap(Frame::Batch(b)) {
                        if tx.send(m).is_err() {
                            return;
                        }
                    }
                }
                for m in seq.wrap(Frame::Eos(Status::OK)) {
                    let _ = tx.send(m);
                }
                tx.close(Status::OK);
            });
            InputSource::Port(Box::new(rx))
        }
    };
    let (otx, mut orx) = gvnix_ports::InProc::pair(16);
    let reader = std::thread::spawn(move || {
        let mut got = RowsOutput::default();
        while let Ok(Some(m)) = orx.recv() {
            match m.body {
                Frame::SchemaAnnounce(s) => got.schemas.push(s),
                Frame::Batch(b) => {
                    for r in b.iter() {
                        got.rows.push((b.schema.clone(), r.to_vec()));
                        if take_rows.is_some_and(|n| got.rows.len() >= n) {
                            return got; // drops the reading end: the output is closed
                        }
                    }
                }
                Frame::Bytes(c) => got.bytes.extend_from_slice(&c),
                Frame::Eos(st) => got.eos = Some(st),
                _ => {}
            }
        }
        got
    });
    let err = Shared::default();
    let applet = Registration::new::<A>().applet();
    let mut argv: Vec<OsString> = vec![A::META.name.into()];
    argv.extend(args.iter().map(OsString::from));
    let mut io = StageIo::wire(
        A::META.name,
        vec![("in".into(), input)],
        OutputTarget::Port {
            port: Box::new(otx) as Box<dyn OutPort>,
            rows: true,
        },
        OutputTarget::Writer {
            w: Box::new(err.clone()),
            eager: false,
            meta: None,
            probe: None,
            sigpipe: false,
        },
    );
    let mut ctx = stage_ctx(env);
    let code = applet.main(argv, &mut ctx, &mut io);
    drop(io);
    let mut got = reader.join().unwrap_or_default();
    got.run = RunOutput {
        stdout: Vec::new(),
        stderr: err.0.lock().map(|v| v.clone()).unwrap_or_default(),
        code,
    };
    got
}

/// How [`run_diamond`] builds the edges into the applet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiamondEdges {
    /// What the planner builds for a diamond (C4.8): spill edges. Must always finish.
    Spill,
    /// Bounded channels (16 messages each): finishes only if the applet reads its inputs
    /// in turn (`StageIo::lockstep` / `select`, 02 §2.4 rule 2), not one input to the end
    /// first.
    Bounded,
}

/// The G7 diamond test (02 §2.4 rule 3) for a multi-input applet: one fan-out stage sends
/// `data`, in 64 KiB chunks and in turn, to every port in `ports` (e.g. `["left", "right"]`
/// or `["in0", "in1"]`), and applet `A` runs with those as its named inputs. Panics with
/// "deadlock" if the run does not finish within `limit`.
pub fn run_diamond<A: AppletImpl>(
    args: &[&str],
    data: &[u8],
    ports: &[&str],
    edges: DiamondEdges,
    limit: std::time::Duration,
) -> RunOutput {
    use crate::{InputSource, OutputTarget};
    use gvnix_core::{Frame, PortRef, Sequencer, Status};
    use gvnix_ports::{InPort, OutPort};

    let spill_dir = std::env::temp_dir();
    let mut txs: Vec<Box<dyn OutPort>> = Vec::new();
    let mut inputs = Vec::new();
    for p in ports {
        let (tx, rx): (Box<dyn OutPort>, Box<dyn InPort>) = match edges {
            DiamondEdges::Spill => {
                let (t, r) =
                    gvnix_ports::spill_pair(gvnix_ports::SpillConfig::new(spill_dir.clone()));
                (Box::new(t), Box::new(r))
            }
            DiamondEdges::Bounded => {
                let (t, r) = gvnix_ports::InProc::pair(16);
                (Box::new(t), Box::new(r))
            }
        };
        txs.push(tx);
        inputs.push((p.to_string(), InputSource::Port(rx)));
    }
    let data = bytes::Bytes::copy_from_slice(data);
    std::thread::spawn(move || {
        let mut seqs: Vec<Sequencer> = (0..txs.len())
            .map(|i| Sequencer::new(PortRef::new("out", i as u32)))
            .collect();
        let mut live = vec![true; txs.len()];
        let mut send = |i: usize, body: Frame, txs: &mut Vec<Box<dyn OutPort>>| {
            if live[i] {
                for m in seqs[i].wrap(body) {
                    if txs[i].send(m).is_err() {
                        live[i] = false;
                        break;
                    }
                }
            }
        };
        for start in (0..data.len()).step_by(64 << 10) {
            let c = data.slice(start..data.len().min(start + (64 << 10)));
            for i in 0..txs.len() {
                send(i, Frame::Bytes(c.clone()), &mut txs);
            }
        }
        for i in 0..txs.len() {
            send(i, Frame::Eos(Status::OK), &mut txs);
            txs[i].close(Status::OK);
        }
    });
    let out = Shared(Default::default(), None);
    let err = Shared::default();
    let (o, e) = (out.clone(), err.clone());
    let argv: Vec<OsString> = std::iter::once(A::META.name.into())
        .chain(args.iter().map(OsString::from))
        .collect();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let applet = Registration::new::<A>().applet();
        let w = |s: Shared| OutputTarget::Writer {
            w: Box::new(s),
            eager: false,
            meta: None,
            probe: None,
            sigpipe: false,
        };
        let mut io = StageIo::wire(A::META.name, inputs, w(o), w(e));
        let mut env: std::collections::BTreeMap<OsString, OsString> = Default::default();
        default_locale(&mut env);
        let mut ctx = RunCtx::new(
            test_cwd(),
            env,
            1_767_225_600_000_000_000,
            Default::default(),
        )
        .with_localtime(NO_LOCALTIME.into())
        // api-0.136: no terminal but a test's own `Pty` (crate::term's fence)
        .with_term_fence();
        ctx = sandboxed(ctx);
        let code = applet.main(argv, &mut ctx, &mut io);
        drop(io);
        let _ = done_tx.send(code);
    });
    let code = match done_rx.recv_timeout(limit) {
        Ok(c) => c,
        Err(_) => panic!(
            "deadlock: {} {args:?} did not finish within {limit:?} ({edges:?} edges)",
            A::META.name
        ),
    };
    let take = |s: Shared| s.0.lock().map(|v| v.clone()).unwrap_or_default();
    RunOutput {
        stdout: take(out),
        stderr: take(err),
        code,
    }
}

/// `GVNIX_TEST_MAX_OUTPUT_BYTES`, read once per process; unset, empty, 0 or invalid = uncapped.
fn output_cap() -> Option<usize> {
    static CAP: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    *CAP.get_or_init(|| {
        std::env::var("GVNIX_TEST_MAX_OUTPUT_BYTES")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|n| *n > 0)
    })
}

/// The working directory of in-process runs: `GVNIX_TEST_CWD` when set (the fuzz runner
/// points it at a scratch directory, so a fuzzed `-o NAME` never lands in the source tree),
/// else the process's own.
/// Under the fuzz runner (`GVNIX_TEST_CWD` set) the stage may change nothing outside the
/// scratch directory and may start no external command (`Authz::confined_to`). A fuzzed
/// `rm` had built `--no-p` and `/` into its corpus while the stage ran with `allow_all`.
/// There, `GVNIX_TEST_MAX_FILE_BYTES=<bytes>` also caps every file the process writes
/// (api-0.96, shuf's CONTRACT_REQUEST §2): `-o FILE` of an astronomical `shuf -r -n` had
/// filled 245 MB of the scratch tree in one 5 s input. Set once, on the first run; a write
/// past it fails with `EFBIG`, which the stage reports as a write error.
fn sandboxed(ctx: RunCtx) -> RunCtx {
    match std::env::var_os("GVNIX_TEST_CWD") {
        Some(cwd) => {
            file_cap();
            ctx.with_authz(std::sync::Arc::new(
                crate::Authz::allow_all().confined_to(cwd.into()),
            ))
        }
        None => ctx,
    }
}

/// `GVNIX_TEST_MAX_FILE_BYTES`, applied once per process; unset, empty, 0 or invalid = uncapped.
fn file_cap() {
    static DONE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    DONE.get_or_init(|| {
        if let Some(n) = std::env::var("GVNIX_TEST_MAX_FILE_BYTES")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|n| *n > 0)
        {
            let _ = gvnix_sys::limit_file_size(n);
        }
    });
}

/// Tests run in `LC_ALL=C.UTF-8` (06, as golden and gnu-diff do): a stage given none of
/// `LC_ALL`, `LC_CTYPE`, `LANG` gets it, so quoting is UTF-8 (api-0.71) unless the test
/// asks for another locale.
/// The zone file an in-process test run uses for an unset `TZ`: none, so UTC.
const NO_LOCALTIME: &str = "/nonexistent/gvnix-test-localtime";

fn default_locale(env: &mut std::collections::BTreeMap<OsString, OsString>) {
    let set = ["LC_ALL", "LC_CTYPE", "LANG"].iter().any(|k| {
        env.get(std::ffi::OsStr::new(k))
            .is_some_and(|v| !v.is_empty())
    });
    if !set {
        env.insert("LC_ALL".into(), "C.UTF-8".into());
    }
}

fn test_cwd() -> std::path::PathBuf {
    std::env::var_os("GVNIX_TEST_CWD")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| ".".into())
}

/// A pseudo-terminal for an in-process test (api-0.136, `stty -F`): 24 rows by 80 columns,
/// the kernel's default settings. Pass [`Pty::env`] to [`run_env`] so the stage may open it
/// (`crate::term`'s fence), then read what the command left with [`Pty::settings`].
pub struct Pty {
    _controller: std::fs::File,
    terminal: std::fs::File,
    path: String,
}

impl Pty {
    /// Panics where the platform has no pseudo-terminals: gate such tests on the platform.
    pub fn new() -> Pty {
        let (c, t, p) = gvnix_sys::term::open_pty().expect("openpty");
        Pty {
            _controller: c,
            terminal: t,
            path: p.to_string_lossy().into_owned(),
        }
    }

    /// Its device path (`/dev/pts/N`), for `-F`.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The fence variable that lets a stage open this terminal and no other.
    pub fn env(&self) -> (&'static str, &str) {
        ("GVNIX_TEST_TERM_ONLY", &self.path)
    }

    pub fn settings(&self) -> crate::term::TermSettings {
        gvnix_sys::term::term_get(gvnix_sys::term::TermFd::File(&self.terminal)).expect("tcgetattr")
    }

    pub fn set(&self, s: &crate::term::TermSettings) {
        gvnix_sys::term::term_set(gvnix_sys::term::TermFd::File(&self.terminal), s, false)
            .expect("tcsetattr")
    }

    /// `(rows, columns)`.
    pub fn size(&self) -> (u16, u16) {
        gvnix_sys::term::term_winsize(gvnix_sys::term::TermFd::File(&self.terminal))
            .expect("TIOCGWINSZ")
    }
}

impl Default for Pty {
    fn default() -> Pty {
        Pty::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capped_sink_reads_like_a_pipe_whose_reader_stopped() {
        let mut s = Shared(Default::default(), Some(4));
        assert_eq!(s.write(b"ab").unwrap(), 2);
        // larger than what is left: a short write, not the whole buffer
        assert_eq!(s.write(b"cdefg").unwrap(), 2);
        assert_eq!(s.write(b"").unwrap(), 0);
        let e = s.write(b"h").unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe);
        assert_eq!(s.0.lock().unwrap().as_slice(), b"abcd");
    }

    #[test]
    fn an_uncapped_sink_takes_everything() {
        let mut s = Shared::default();
        assert_eq!(s.write(&[7; 10_000]).unwrap(), 10_000);
    }
}
