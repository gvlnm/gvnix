//! `sha512sum`: Compute and check SHA-512 message digests.
//!
//! Spec card: `docs/applets/sha512sum.md`. Contract: `docs/04-linkage-contract.md`.

//! api-0.110: the work is the core's `gvnix_applet_api::checksum` (the family's one
//! implementation); this crate is `sha512sum`'s `Program`, schema, actions and plan, plus the
//! end-to-end tests of this program's own behaviour.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
/// The whole-run tests of GNU's text (the formatter is the core's `ChecksumText`).
#[cfg(test)]
mod text;

use gvnix_applet_api::prelude::*;

pub struct Sha512sum;

impl AppletImpl for Sha512sum {
    type Args = args::Sha512sumArgs;

    const META: AppletMeta = AppletMeta {
        name: "sha512sum",
        version: env!("CARGO_PKG_VERSION"),
        gnu_ref: "GNU coreutils 9.4",
        upstream: "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };

    /// GNU's usage errors are `usage (EXIT_FAILURE)` — status 1, both for the getopt errors
    /// the core reports and for the nine checks after the option loop (`src/digest.c:1520`
    /// -1591). Measured: `cargo xtask gnu-run sha512sum -- -x` exits 1.
    const USAGE_EXIT: u8 = 1;

    fn command() -> clap::Command {
        args::command()
    }

    fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {
        args::parse(m, c)
    }

    fn manifest() -> &'static [ActionDef] {
        actions::MANIFEST
    }

    fn actions(a: &Self::Args, c: &PlanCtx) -> Vec<Action> {
        actions::actions(a, c)
    }

    fn describe(
        a: &Self::Args,
        i: &[Arc<Schema>],
        r: &Requirements,
        c: &PlanCtx,
    ) -> Result<Described, PlanError> {
        plan::describe(a, i, r, c)
    }

    fn run(a: &Self::Args, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        run::run(a, ctx, io)
    }

    /// The rows are a digest or a verdict about a file; GNU's line for each of them is
    /// `<hex><marker><name>`, `SHA512 (<name>) = <hex>`, or `<name>: OK`, none of which is
    /// what the default row rendering would write (04 §9). `src/text.rs` holds it.
    fn text_formatter(a: &Self::Args, _s: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        gvnix_applet_api::checksum::ChecksumText::new(a)
            .map(|f| Box::new(f) as Box<dyn TextFormatter>)
    }
}

register_applet!(Sha512sum);

/// An in-process run with a directory of its own, for the unit tests.
///
/// `testing::run` has no cwd argument (it runs in the test process's directory), and this
/// applet's whole subject is files: a digest is of a named file, and `-c` reads names out of
/// one. So this is `testing::run`'s body with `RunCtx::new` given a scratch directory
/// (`chmod`'s tests build their context the same way), plus the `Authz` argument that
/// `testing::run` cannot take — which is how the G8.6 case below denies one sub-path.
#[cfg(test)]
pub(crate) mod harness {
    use gvnix_applet_api::prelude::*;
    use gvnix_applet_api::{Authz, InputSource, OutputTarget, Registration, RunCtx, StageIo};
    use std::io::{Read, Write};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl Sink {
        fn take(&self) -> Vec<u8> {
            self.0.lock().expect("sink").clone()
        }
    }

    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("sink").extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// What a run produced.
    #[derive(Debug)]
    pub struct Out {
        pub code: u8,
        pub stdout: Vec<u8>,
        pub stderr: Vec<u8>,
    }

    impl Out {
        pub fn out(&self) -> String {
            String::from_utf8_lossy(&self.stdout).into_owned()
        }
        pub fn err(&self) -> String {
            String::from_utf8_lossy(&self.stderr).into_owned()
        }
    }

    /// A scratch directory, removed with the test that made it.
    pub struct Dir(pub PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A fresh scratch directory for this test, under the temp directory.
    pub fn dir(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!(
            "gvnix-sha512sum-unit-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        Dir(d)
    }

    impl Dir {
        pub fn path(&self) -> &Path {
            &self.0
        }
        /// Write `name` (which may hold bytes that are not UTF-8) with `data`.
        pub fn write_bytes(&self, name: &[u8], data: &[u8]) -> PathBuf {
            let p = self.0.join(crate::platform::os_from_bytes(name));
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&p, data).expect("write");
            p
        }
        pub fn write(&self, name: &str, data: &str) -> PathBuf {
            self.write_bytes(name.as_bytes(), data.as_bytes())
        }
        pub fn mkdir(&self, name: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::create_dir_all(&p).expect("mkdir");
            p
        }
    }

    /// A run of `sha512sum` in `cwd`, with `stdin` as its input.
    pub fn run<A: AsRef<OsStr>>(args: &[A], cwd: &Path, stdin: &[u8]) -> Out {
        run_authz(args, cwd, stdin, Authz::allow_all())
    }

    /// The same under a chosen authorization state: the paths a `-c` list names are found
    /// while the run goes on, and this is how a test denies one of them.
    pub fn run_authz<A: AsRef<OsStr>>(args: &[A], cwd: &Path, stdin: &[u8], authz: Authz) -> Out {
        let applet = Registration::new::<crate::Sha512sum>().applet();
        let mut argv: Vec<OsString> = vec!["sha512sum".into()];
        argv.extend(args.iter().map(|a| a.as_ref().to_os_string()));
        let out = Sink::default();
        let err = Sink::default();
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(stdin.to_vec())),
            Box::new(out.clone()),
            Box::new(err.clone()),
        );
        let mut ctx = RunCtx::new(
            cwd.to_path_buf(),
            Default::default(),
            1_767_225_600_000_000_000,
            Default::default(),
        )
        .with_authz(Arc::new(authz));
        let code = applet.main(argv, &mut ctx, &mut io);
        drop(io);
        Out {
            code,
            stdout: out.take(),
            stderr: err.take(),
        }
    }

    /// A stdout that turns into `EPIPE` once it has taken `after` bytes, as the process's
    /// own stdout does when the reader at the other end of a pipe has gone (`| true`,
    /// `| head -1`). [`run`] wires its output with `sigpipe: false`, which is what an
    /// in-process port is (04 §4: a gone gvnix reader is not an error); the runner marks
    /// the process's stdout otherwise, and that is the only output which keeps an
    /// `EPIPE` for `take_error` (`crates/gvnix-applet-api/src/output.rs:129-142`). A test
    /// of the 141 GNU dies of at a `SIGPIPE` has to wire one the same way.
    struct Closed {
        sink: Arc<Mutex<Vec<u8>>>,
        after: usize,
        taken: usize,
    }

    impl Write for Closed {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            if self.taken >= self.after {
                return Err(std::io::Error::from_raw_os_error(32));
            }
            let n = (self.after - self.taken).min(b.len());
            self.sink.lock().expect("sink").extend_from_slice(&b[..n]);
            self.taken += n;
            Ok(n)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A run whose stdout is such a pipe, closed from its first byte: what `sha512sum
    /// -c big | true` is to the binary. The code that comes back is what the shell sees.
    pub fn run_closed<A: AsRef<OsStr>>(args: &[A], cwd: &Path, stdin: &[u8]) -> Out {
        let applet = Registration::new::<crate::Sha512sum>().applet();
        let mut argv: Vec<OsString> = vec!["sha512sum".into()];
        argv.extend(args.iter().map(|a| a.as_ref().to_os_string()));
        let sink = Arc::new(Mutex::new(Vec::new()));
        let err = Sink::default();
        let mut io = StageIo::wire(
            "sha512sum",
            vec![(
                "in".into(),
                InputSource::Reader(Box::new(std::io::Cursor::new(stdin.to_vec())), None),
            )],
            OutputTarget::Writer {
                w: Box::new(Closed {
                    sink: sink.clone(),
                    after: 0,
                    taken: 0,
                }),
                eager: false,
                meta: None,
                probe: None,
                sigpipe: true,
            },
            OutputTarget::Writer {
                w: Box::new(err.clone()),
                eager: true,
                meta: None,
                probe: None,
                sigpipe: false,
            },
        );
        let mut ctx = RunCtx::new(
            cwd.to_path_buf(),
            Default::default(),
            1_767_225_600_000_000_000,
            Default::default(),
        );
        let code = applet.main(argv, &mut ctx, &mut io);
        drop(io);
        Out {
            code,
            stdout: sink.lock().expect("sink").clone(),
            stderr: err.take(),
        }
    }

    /// What a [`Tape`] stdout has taken: the bytes, and the separate `write` calls
    /// they arrived in. A test reads either **while the run is going on**: in-process
    /// the run and its input are on one thread, so what a [`Peeking`] stdin sees here
    /// is what a reader at the other end of a pipe would see when it waits. `calls`
    /// is the other half of GNU's reason for line buffering: a line
    /// must arrive whole ("to ensure lines are written atomically",
    /// `src/digest.c:1363-1365`).
    struct TapeLog {
        bytes: Vec<u8>,
        calls: Vec<Vec<u8>>,
    }

    #[derive(Clone)]
    pub struct Tape {
        log: Arc<Mutex<TapeLog>>,
        /// A pipe that stops taking at this many bytes: `0` fails every write with
        /// `EPIPE`, as a stdout whose reader has gone does; `usize::MAX` takes
        /// everything.
        from: usize,
        /// Whether this output is wired as the process's own stdout: the only one that
        /// keeps an `EPIPE` for `take_error` (04 §4, `output.rs:129-142`); an output
        /// that is not is an in-process reader, which is never an error.
        sigpipe: bool,
    }

    impl Tape {
        /// A stdout that keeps everything the run writes.
        pub fn open() -> Tape {
            Tape {
                log: Arc::new(Mutex::new(TapeLog {
                    bytes: Vec::new(),
                    calls: Vec::new(),
                })),
                from: usize::MAX,
                sigpipe: false,
            }
        }

        /// A stdout closed from its first byte, what `sha512sum … | true` is to the
        /// binary: the code that comes back is the code the shell sees.
        pub fn gone() -> Tape {
            let mut t = Tape::open();
            t.from = 0;
            t.sigpipe = true;
            t
        }

        /// The bytes this stdout holds at this moment.
        pub fn bytes(self) -> Vec<u8> {
            self.log.lock().expect("tape").bytes.clone()
        }

        /// The separate calls the port made: where an atomic line begins and ends.
        pub fn calls(self) -> Vec<Vec<u8>> {
            self.log.lock().expect("tape").calls.clone()
        }
    }

    impl Write for Tape {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            let mut l = self.log.lock().expect("tape");
            if l.bytes.len() >= self.from {
                return Err(std::io::Error::from_raw_os_error(32));
            }
            l.bytes.extend_from_slice(b);
            l.calls.push(b.to_vec());
            Ok(b.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A stage input that hands over its bytes **one line per `read`** and, at the start
    /// of every read, records what the stdout held then. This is how a test sees that a
    /// row reached the reader before the next operand was opened or the next list line
    /// was read: a run that flushes at every row and one that fills the port's 64 KiB
    /// buffer both end with the same bytes, and only the moment they arrive tells them
    /// apart.
    #[derive(Clone)]
    pub struct Peeking {
        /// The lines still to hand over, one per read.
        lines: Vec<Vec<u8>>,
        at: usize,
        tape: Tape,
        /// What the stdout held when each read started.
        seen: Arc<Mutex<Vec<Vec<u8>>>>,
    }

    impl Peeking {
        /// A stdin whose bytes are `text`, one line per read, watching `tape`.
        pub fn over(text: &[u8], tape: Tape) -> Peeking {
            let mut lines: Vec<Vec<u8>> = Vec::new();
            let mut start = 0;
            let mut i = 0;
            while i < text.len() {
                if text[i] == b'\n' {
                    lines.push(text[start..i + 1].to_vec());
                    start = i + 1;
                }
                i += 1;
            }
            if start < text.len() {
                lines.push(text[start..].to_vec());
            }
            Peeking {
                lines,
                at: 0,
                tape,
                seen: Arc::new(Mutex::new(Vec::new())),
            }
        }

        /// What the stdout held when read 0, 1, … started.
        pub fn seen(self) -> Vec<Vec<u8>> {
            self.seen.lock().expect("peeks").clone()
        }
    }

    impl Read for Peeking {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.seen
                .lock()
                .expect("peeks")
                .push(self.tape.clone().bytes());
            if self.at >= self.lines.len() {
                return Ok(0);
            }
            let line = self.lines[self.at].clone();
            self.at += 1;
            let n = line.len().min(buf.len());
            buf[..n].copy_from_slice(&line[..n]);
            Ok(n)
        }
    }

    /// A stage input that hands out `step` bytes per read and counts what it has given
    ///: how much of a long list a run read before it stopped. Bounded on purpose — a
    /// few MiB — so a run that does not stop at a closed stdout fails an assertion
    /// instead of reading a list that never ends.
    #[derive(Clone)]
    pub struct Counted {
        data: Vec<u8>,
        step: usize,
        /// The bytes handed over so far — how much of a list a run read.
        taken: Arc<Mutex<usize>>,
    }

    impl Counted {
        pub fn over(data: &[u8], step: usize) -> Counted {
            Counted {
                data: data.to_vec(),
                step,
                taken: Arc::new(Mutex::new(0)),
            }
        }

        /// The bytes this input has handed over.
        pub fn taken(self) -> usize {
            *self.taken.lock().expect("counted")
        }
    }

    impl Read for Counted {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            // The count it reports is also how far it has read: one number.
            let mut t = self.taken.lock().expect("counted");
            let n = (self.data.len() - *t).min(self.step).min(buf.len());
            if n == 0 {
                return Ok(0);
            }
            buf[..n].copy_from_slice(&self.data[*t..*t + n]);
            *t += n;
            Ok(n)
        }
    }

    /// A run with a stdin and a stdout the test holds: `src` is the stage input,
    /// `tap` the output. A [`Tape::gone`] stdout is wired as the process's own
    /// (`sigpipe: true`, `crates/gvnix-runner/src/exec.rs:1681-1697`), so the code
    /// that comes back is the code the shell sees and an `EPIPE` is kept for
    /// `take_error`; a [`Tape::open`] one is an in-process reader that keeps every
    /// byte for the test to read, and is never an error (04 §4).
    pub fn run_tape<A: AsRef<OsStr>>(
        args: &[A],
        cwd: &Path,
        src: Box<dyn Read + Send>,
        tap: Tape,
    ) -> Out {
        let applet = Registration::new::<crate::Sha512sum>().applet();
        let mut argv: Vec<OsString> = vec!["sha512sum".into()];
        argv.extend(args.iter().map(|a| a.as_ref().to_os_string()));
        let err = Sink::default();
        let mut io = StageIo::wire(
            "sha512sum",
            vec![("in".into(), InputSource::Reader(src, None))],
            OutputTarget::Writer {
                w: Box::new(tap.clone()),
                eager: false,
                meta: None,
                probe: None,
                sigpipe: tap.sigpipe,
            },
            OutputTarget::Writer {
                w: Box::new(err.clone()),
                eager: true,
                meta: None,
                probe: None,
                sigpipe: false,
            },
        );
        let mut ctx = RunCtx::new(
            cwd.to_path_buf(),
            Default::default(),
            1_767_225_600_000_000_000,
            Default::default(),
        );
        let code = applet.main(argv, &mut ctx, &mut io);
        drop(io);
        Out {
            code,
            stdout: tap.bytes(),
            stderr: err.take(),
        }
    }

    /// The digest of `abc`, which most of the tests below compare against.
    pub const ABC: &str = "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f";
    /// The digest of nothing.
    pub const EMPTY: &str = "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e";
}

#[cfg(test)]
mod tests {
    use super::harness::{ABC, EMPTY, dir, run};
    use super::*;

    #[test]
    fn command_is_valid() {
        args::command().debug_assert();
    }

    #[test]
    fn manifest_entries_are_named_and_documented() {
        for d in Sha512sum::manifest() {
            assert!(d.name.starts_with("sha512sum."), "{}", d.name);
            assert!(!d.doc.is_empty(), "{}", d.name);
        }
    }

    #[test]
    fn default_actions_are_in_manifest() {
        for argv in [
            vec![],
            vec!["-c"],
            vec!["f1", "f2"],
            vec!["--tag", "-b", "-z", "a"],
            vec!["-c", "--status", "l"],
            vec!["--help"],
        ] {
            let a = args::parse(&args::matches_for(&argv), &args::ctx_for(&argv)).expect("parse");
            for act in Sha512sum::actions(&a, &PlanCtx::default()) {
                assert!(
                    Sha512sum::manifest().iter().any(|d| d.name == act.name),
                    "{}",
                    act.name
                );
            }
        }
    }

    #[test]
    fn describe_is_ok_with_defaults() {
        for argv in [vec![], vec!["-c"], vec!["--tag", "f"], vec!["-z", "-b"]] {
            let a = args::parse(&args::matches_for(&argv), &args::ctx_for(&argv)).expect("parse");
            assert!(
                Sha512sum::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok()
            );
        }
    }

    /// The meta the spec card's header table gives.
    #[test]
    fn meta_matches_the_spec_card() {
        let m = Sha512sum::META;
        assert_eq!(m.name, "sha512sum");
        assert_eq!(m.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(m.gnu_ref, "GNU coreutils 9.4");
        assert!(m.upstream.starts_with("uutils/coreutils@"));
        assert_eq!(m.kind, AppletKind::Transform);
        assert_eq!(m.input, InputKind::Either);
        assert_eq!(m.platforms, PlatformSet::ALL);
        assert!(m.bounded_memory);
        assert_eq!(m.inputs.len(), 1);
        assert_eq!(m.outputs.len(), 2);
    }

    /// The two digest constants are GNU's answers: `sha512sum` on a file holding `abc`, and
    /// on an empty stage input (`printf abc | sha512sum`, `sha512sum /dev/null`).
    #[test]
    fn the_digest_constants_are_gnu_s() {
        let d = dir("constants");
        d.write("abc", "abc");
        assert_eq!(run(&["abc"], d.path(), b"").out(), format!("{ABC}  abc\n"));
        assert_eq!(
            run::<&str>(&[], d.path(), b"").out(),
            format!("{EMPTY}  -\n")
        );
    }

    /// A directory named by a `-c` line: `fopen` succeeds on it and the first read fails
    /// `EISDIR`, so GNU counts the file as unopenable rather than as a mismatch
    /// (`digest.c:1019-1023`, `1225-1234`), and `--ignore-missing` does not rescue it — only a
    /// file that is *missing* is.
    #[test]
    fn directory_in_a_check_list() {
        let d = dir("check-dir");
        d.mkdir("adir");
        d.write("list", &format!("{ABC}  adir\n"));
        let out = run(&["-c", "list"], d.path(), b"");
        assert_eq!(out.code, 1);
        assert_eq!(out.out(), "adir: FAILED open or read\n");
        assert!(out.err().contains("adir: Is a directory"), "{}", out.err());
        assert!(
            out.err()
                .contains("WARNING: 1 listed file could not be read"),
            "{}",
            out.err()
        );
        let out = run(&["-c", "--ignore-missing", "list"], d.path(), b"");
        assert_eq!(out.code, 1, "a directory is not \"missing\"");
        assert_eq!(out.out(), "adir: FAILED open or read\n");
    }

    /// An empty stage input hashes to the SHA-512 of nothing, with `-` as the name.
    #[test]
    fn runs_in_process() {
        let out = gvnix_applet_api::testing::run::<Sha512sum>(&[], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            out.stdout,
            b"cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e  -\n"
        );
    }
}
