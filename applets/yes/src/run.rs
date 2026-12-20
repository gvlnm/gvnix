use std::io;

use gvnix_applet_api::prelude::*;

use crate::args::{Display, YesArgs};

/// `yes`: write the same line again and again until the output ends.
///
/// The line is built once (its words joined by one space, with the newline), repeated into a
/// block of `crate::BUF_SIZE`, and that block is handed over again and again — GNU's shape,
/// and the spec card's pitfall 6: throughput is the point of this program. It ends in exactly
/// two ways: the output closes (`Flow::Stop`, pitfall 3) or the run is cancelled. It never
/// runs out of words to print, which is why `unbounded` says so (04 §5).
///
/// The output is bytes, not rows (`plan.rs`): what `yes` produces is a byte stream whose
/// lines happen to all be the same, and the core decodes it into rows for a row-reading
/// consumer the way it does for `echo` — which is also what keeps the fast path honest under
/// `GVNIX_TEST_FORCE_ROWS`, since there is only one path here.
pub fn run(a: &YesArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // glibc printed these from inside its option loop and exited 0 there; the text is gvnix's
    // own (04 §11), and one write is enough of it.
    if let Some(d) = a.display() {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return output_stopped(io);
    }
    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }
    let mut buf = crate::upstream::args_into_buffer(a.words().iter());
    crate::upstream::repeat_content_to_capacity(&mut buf, crate::BUF_SIZE);
    while io.out().bytes(&buf) == Flow::Continue && !ctx.cancelled() {}
    output_stopped(io)
}

/// What an output that stopped means. GNU (measured in the reference image, spec card
/// pitfall 4): `yes > /dev/full` is
///
/// ```text
/// yes: standard output: No space left on device
/// ```
///
/// and exit 1 — glibc's `error (EXIT_FAILURE, errno, "standard output")`: the words, the
/// errno text, no Try line. A closed pipe is the other ending and the silent one: GNU dies of
/// SIGPIPE, and the core answers a closed stdout with status 141 (04 §4), which is what the
/// `set_failed` here is telling it. `None` means the output simply ended (a downstream that
/// stopped reading, a `--select` that took all the rows it wanted): never an error, which is
/// the quiet end pitfall 3 asks for.
///
/// Taking the error at all is the applet's job: left in place, the core reports its own
/// generic `<prog>: write error: …` (registry.rs), which is not what GNU's `yes` says.
fn output_stopped(io: &mut StageIo) -> Result<Status, RunError> {
    let _ = io.out().flush();
    match io.out().take_error() {
        None => Ok(io.status()),
        Some(e) if e.kind() == io::ErrorKind::BrokenPipe => {
            io.set_failed(141);
            Ok(io.status())
        }
        Some(e) => {
            io.err_record(ErrRecord::new(
                crate::Yes::META.name,
                format!("standard output: {}", error_text(&e)),
            ));
            io.set_failed(crate::Yes::FAILURE_EXIT);
            Ok(io.status())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing;
    use std::io::Cursor;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    /// stdout for a test: takes `keep` bytes, then fails — with `fail`'s errno, or as a pipe
    /// whose reader went away.
    #[derive(Clone)]
    struct Sink {
        keep: usize,
        fail: Option<i32>,
        got: Arc<Mutex<Vec<u8>>>,
    }

    impl Sink {
        /// An output that closes (`yes | head -2`, pitfall 3) after `keep` bytes.
        fn closed_after(keep: usize) -> Sink {
            Sink {
                keep,
                fail: None,
                got: Arc::new(Mutex::new(Vec::new())),
            }
        }
        /// An output that fails with `errno` (a full device, pitfall 4).
        fn failing_with(errno: i32) -> Sink {
            Sink {
                keep: 0,
                fail: Some(errno),
                got: Arc::new(Mutex::new(Vec::new())),
            }
        }
    }

    impl io::Write for Sink {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            let mut v = self.got.lock().expect("unpoisoned");
            if !b.is_empty() && v.len() >= self.keep {
                return Err(match self.fail {
                    Some(e) => io::Error::from_raw_os_error(e),
                    None => io::Error::from(io::ErrorKind::BrokenPipe),
                });
            }
            // A write bigger than what is left is taken in part, as a pipe answers a
            // `write(2)` that does not fit.
            let take = (self.keep - v.len()).min(b.len());
            v.extend_from_slice(&b[..take]);
            Ok(take)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// stderr for a test: keeps everything the run wrote to it.
    #[derive(Clone, Default)]
    struct Collect(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Collect {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("unpoisoned").extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// One whole run of `yes` — parse, plan, `run()`, the core's end of the output — with
    /// this stdout and this cancellation flag.
    ///
    /// `yes` never ends on its own (spec card pitfall 5), so a test of its loop has to bound
    /// the output, and `testing::run` reads its cap from the process environment once
    /// (`OnceLock`), which one test cannot set for itself. Hence the harness's own writer.
    fn drive(args: &[&str], out: Sink, cancelled: Arc<AtomicBool>) -> testing::RunOutput {
        let err = Collect::default();
        let seen = out.got.clone();
        let written = err.0.clone();
        // `sigpipe: true`, as the dispatcher sets for the process's own stdout: EPIPE there
        // is the closed reader the applet must answer with 141 (04 §4). `StageIo::new` would
        // say false, which is a pipe between two stages, where the core closes quietly.
        let mut io = StageIo::wire(
            "yes",
            vec![(
                "in".into(),
                gvnix_applet_api::InputSource::Reader(Box::new(Cursor::new(Vec::new())), None),
            )],
            gvnix_applet_api::OutputTarget::Writer {
                w: Box::new(out),
                eager: false,
                meta: None,
                probe: None,
                sigpipe: true,
            },
            gvnix_applet_api::OutputTarget::Writer {
                w: Box::new(err),
                eager: false,
                meta: None,
                probe: None,
                sigpipe: false,
            },
        );
        let mut ctx = RunCtx::new(
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            Default::default(),
            1_767_225_600_000_000_000,
            cancelled,
        );
        let argv: Vec<OsString> = std::iter::once(OsString::from("yes"))
            .chain(args.iter().map(OsString::from))
            .collect();
        let code = gvnix_applet_api::Registration::new::<crate::Yes>()
            .applet()
            .main(argv, &mut ctx, &mut io);
        drop(io);
        let take = |m: Arc<Mutex<Vec<u8>>>| m.lock().expect("unpoisoned").clone();
        testing::RunOutput {
            stdout: take(seen),
            stderr: take(written),
            code,
        }
    }

    /// The run of one argument vector with stdout cut after `cap` bytes.
    fn run_of(args: &[&str], cap: usize) -> testing::RunOutput {
        drive(
            args,
            Sink::closed_after(cap),
            Arc::new(AtomicBool::new(false)),
        )
    }

    /// Spec card §7.1 and pitfall 1: the default line, and the words joined by one space.
    #[test]
    fn repeats_the_line_it_was_given() {
        let out = run_of(&[], 8);
        assert_eq!(&out.stdout, b"y\ny\ny\ny\n");
        assert!(
            out.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let out = run_of(&["a", "b"], 8);
        assert_eq!(&out.stdout, b"a b\na b\n");
        // `yes ''` prints empty lines.
        let out = run_of(&[""], 4);
        assert_eq!(&out.stdout, b"\n\n\n\n");
        // Pitfall 6: a block of many lines goes out at once, not one line per write. The
        // buffer is built by `crate::upstream`, whose tests pin its size for this line.
        let out = run_of(&["longer line"], 12 * 4);
        assert_eq!(
            &out.stdout,
            b"longer line\nlonger line\nlonger line\nlonger line\n"
        );
    }

    /// Pitfall 5 as G9 sees it: the byte cap ends the run, and its status is the closed
    /// stdout's (141, 04 §4), not a failure of ours.
    #[test]
    fn a_closed_output_ends_the_run_with_141() {
        let out = run_of(&[], 1024);
        assert_eq!(out.stdout.len(), 1024);
        assert_eq!(
            out.code,
            141,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// Pitfall 3: a reader that stops is the quiet end — nothing on stderr.
    #[test]
    fn a_reader_that_stops_says_nothing() {
        let out = run_of(&["hello"], 3);
        assert!(
            out.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// Pitfall 4, measured in the reference image (`yes > /dev/full`): glibc's words, the
    /// errno text, exit 1, and no Try line.
    #[test]
    fn a_failing_output_names_standard_output() {
        // 28 = ENOSPC, what `/dev/full` answers.
        let out = drive(
            &["x"],
            Sink::failing_with(28),
            Arc::new(AtomicBool::new(false)),
        );
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.stdout.is_empty(), "{err}");
        assert_eq!(out.code, 1, "stderr: {err}");
        assert!(
            err.contains("yes: standard output: No space left on device"),
            "stderr: {err}"
        );
        assert!(!err.contains("Try `yes"), "stderr: {err}");
        // The core's generic `write error:` wording (registry.rs) is not GNU's for `yes`.
        assert!(!err.contains("write error"), "stderr: {err}");
    }

    /// Cancellation (G7): the loop notices the flag between two blocks, and the status is
    /// the cancelled one rather than a write error.
    #[test]
    fn a_cancelled_run_stops_at_once() {
        let cancelled = Arc::new(AtomicBool::new(true));
        let out = drive(&["y"], Sink::closed_after(usize::MAX), cancelled);
        assert!(
            out.stdout.len() <= crate::BUF_SIZE,
            "{} bytes printed after cancellation",
            out.stdout.len()
        );
        assert!(
            out.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_ne!(out.code, 0);
    }

    /// `--help` and `--version` print once and end (exit 0), whatever stood beside them.
    #[test]
    fn help_and_version_print_once_and_end() {
        let out = testing::run::<crate::Yes>(&["--help"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, crate::args::help_text().as_bytes());
        let help = String::from_utf8_lossy(&out.stdout).into_owned();
        // G11: the help says what the command is and lists both options.
        assert!(help.contains("Usage: yes [STRING]..."), "{help}");
        for o in ["--help", "--version"] {
            assert!(help.contains(o), "{o} missing from --help");
        }
        assert!(!out.stdout.starts_with(b"y\n"), "help, not the line");
        assert_eq!(out.stdout, crate::args::help_text().as_bytes());
        let out = testing::run::<crate::Yes>(&["--he", "--bogus"], b"");
        assert_eq!(out.stdout, crate::args::help_text().as_bytes());
        let out = testing::run::<crate::Yes>(&["--version"], b"");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, crate::args::version_text().as_bytes());
        assert!(
            out.stdout
                .starts_with(b"yes (gvnix, GNU coreutils compatible) 9.4\n")
        );
    }

    /// Pitfall 2: the option errors are the core's glibc table's, with the Try line, exit 1.
    #[test]
    fn an_unknown_option_is_a_usage_error() {
        for (args, message) in [
            (vec!["--bogus"], "unrecognized option '--bogus'"),
            (vec!["-n"], "invalid option -- 'n'"),
            (
                vec!["--help=x"],
                "option '--help' doesn't allow an argument",
            ),
        ] {
            let out = testing::run::<crate::Yes>(&args, b"");
            let err = String::from_utf8_lossy(&out.stderr).into_owned();
            assert_eq!(out.code, 1, "{args:?} stderr: {err}");
            assert!(out.stdout.is_empty(), "{args:?} stdout not empty");
            assert!(err.contains(message), "{args:?}: {err}");
            assert!(
                err.contains("Try 'yes --help' for more information."),
                "{args:?}: {err}"
            );
        }
    }
}
