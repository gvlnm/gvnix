use crate::args::{Display, TeeArgs};
use crate::upstream::tee::{OutputErrorMode, open_failure_ends_run, standard_output, write_answer};
use gvnix_applet_api::prelude::*;

/// GNU's `char buffer[BUFSIZ]` in `tee.c`: the size of one copy. glibc's `BUFSIZ` on the
/// reference is 8192, which is what `cargo xtask gnu-diff tee` shows (the amount stdout
/// holds when a later output fails with `--output-error=exit`).
const GNU_BUFSIZ: usize = 8 * 1024;

/// `tee`: copy the input to standard output and to each FILE (spec card §1, §7).
///
/// The shape is GNU coreutils 9.4's `tee.c` `tee_files`, whose order the port keeps: every
/// FILE is opened *before* anything is copied (so open errors are reported first, and a
/// fatal one means nothing was copied at all), output 0 is stdout and the operands follow,
/// a failed output is dropped and the rest of the run continues, and the status is 1 unless
/// every write succeeded. `-` is an ordinary file name (POSIX); the input is the stage
/// input, never an operand.
pub fn run(a: &TeeArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version` print and succeed; nothing is opened or copied (glibc exits from
    // its option loop). The text is ours — see NOTES.md and `args::help_text`.
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        if io.out().bytes(text.as_bytes()) == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }

    // `tee.c`: `mode_string = append ? "a" : "w"`; `-a` applies to every FILE.
    let opts = if a.append {
        WriteOpts::append()
    } else {
        WriteOpts::truncate()
    };
    // The FILEs, in the order given, already open. An operand that cannot be opened is
    // diagnosed and dropped; only the `exit` MODEs end the run there, and in every MODE
    // the run is marked failed (spec card §7.2).
    let mut files = Vec::new();
    for name in &a.files {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let path = Path::new(name);
        match ctx.fs().open_write(path, opts) {
            Ok(h) => files.push((name.clone(), h)),
            Err(e) => {
                let _ = io.soft_error(path, &e);
                if open_failure_ends_run(a.mode) {
                    return Ok(io.status());
                }
            }
        }
    }

    // The stage input as an owned handle: `tee` never reads an operand, and `io` must stay
    // free for the diagnostics of the copy loop (04 §4: `open_operands` with no operands
    // is that input).
    let mut op = match io.open_operands(ctx, &[]).next() {
        Some(Ok(o)) => o,
        Some(Err(e)) => {
            let _ = io.soft_error(e.path(), e.io());
            return Ok(io.status());
        }
        None => return Ok(io.status()),
    };
    // GNU's `descriptors[0]` is stdout: a write to it that fails is answered there and
    // then (`fail_output`), and the output is dropped like any other.
    let mut stdout_open = true;
    // The chunk iterator holds the lock on the shared input, so it lives only in this
    // block: the diagnostics below (`io.soft_error`) and the stage's own output are used
    // inside it, which api-0.16 makes possible — the iterator borrows the operand, not `io`.
    {
        // GNU copies `char buffer[BUFSIZ]` at a time (tee.c; 8 KiB on the reference). The
        // stage would hand out up to 128 KiB, so with a bounded read the point at which a
        // failing output is noticed — and with it the bytes the other outputs already got —
        // is the reference's (`cargo xtask gnu-diff tee`, the `--output-error=exit…
        // /dev/full` rows on the 1 MiB corpus: 8192 bytes of stdout either way). It is also
        // what keeps memory at one buffer.
        let mut chunks = op.input.chunks();
        // Why the copy stops: a MODE that ends the run at a failed write, or no output left.
        // Both are diagnosed (or deliberately left undiagnosed, as `-p` does) where they happen.
        'copy: while let Some(chunk) = chunks.next_chunk_max(GNU_BUFSIZ) {
            // `-i` is GNU's `signal (SIGINT, SIG_IGN)`: the copy runs to the end of the
            // input. Otherwise the pipeline's cancellation ends it (04 §4).
            if ctx.cancelled() && !a.ignore_interrupts {
                return Ok(Status::cancelled());
            }
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    // `error (0, errno, _("read error"))`, then status 1: GNU's words, with no
                    // file name to quote.
                    let _ = io.err_record(ErrRecord::new(
                        "tee",
                        format!("read error: {}", error_text(&e)),
                    ));
                    break 'copy;
                }
            };
            // `descriptors[0]` is written first, and GNU's `fail_output` decides before the
            // loop moves on to `i = 1`: in the `exit` MODES the later outputs never see this
            // buffer.
            if stdout_open {
                let flow = io.out().bytes(chunk);
                // POSIX: "the tee utility shall not buffer output", and GNU sets its stdout
                // unbuffered (`setvbuf (stdout, nullptr, _IONBF, 0)`). The stage buffers, so
                // flush after every chunk — which is also what makes a failed write to stdout
                // surface here, where GNU reports it.
                if flow == Flow::Stop || io.out().flush() == Flow::Stop {
                    stdout_open = false;
                    // The error this output stopped on, taken from the core so that it reports
                    // nothing for it (api-0.16, `Output::take_error`). `None` means there was no
                    // I/O error: a downstream gvnix stage stopped reading, which is never an error
                    // (04 §4) — the reference has no such case, where a downstream is a program
                    // that would have to exit.
                    if let Some(e) = io.out().take_error()
                        // Nothing follows this output in GNU's loop either: the `exit` MODES
                        // end the run there, and a `SIGPIPE` death ends the process.
                        && report_write_error(io, a.mode, standard_output(), &e)
                    {
                        break 'copy;
                    }
                }
            }
            // GNU writes the whole buffer to every output that is still open, so a failure of
            // one of them costs that output only — including the buffer that failed on. The
            // exception is the `exit` MODES, where the process is already gone by the time it
            // would reach the next output (`tee.c`'s `for (i = 0; i <= nfiles; i++)` stops at
            // the failing `i`).
            let mut i = 0;
            while i < files.len() {
                if let Err(e) = files[i].1.write_all(chunk) {
                    let name = files[i].0.clone();
                    let ends_run = report_write_error(io, a.mode, Path::new(&name), &e);
                    files.remove(i);
                    if ends_run {
                        break 'copy;
                    }
                } else {
                    i += 1;
                }
            }
            if !stdout_open && files.is_empty() {
                break 'copy; // no output left: reading on would block forever
            }
        }
    }
    Ok(io.status())
}

/// GNU's answer to a failed write to one output — its own stdout or a FILE (`fail_output`,
/// `tee.c:103-137`): diagnose it in the MODES that diagnose, say whether the run ends here,
/// and mark the `SIGPIPE` death. Either way the caller drops the output, as GNU sets
/// `descriptors[i] = nullptr`. `name` is the operand, or `standard_output()` for the stage's
/// own stdout (GNU's `files[0]`, quoted as `'standard output'` by `quotef`).
fn report_write_error(
    io: &mut StageIo,
    mode: Option<OutputErrorMode>,
    name: &Path,
    e: &std::io::Error,
) -> bool {
    let a = write_answer(mode, e);
    if a.report {
        let _ = io.soft_error(name, e);
    }
    if a.sigpipe {
        // 141 with no message, which is what dying of `SIGPIPE` gives. The core answers a
        // broken pipe on the process's own stdout the same way (`registry.rs:274`); this is
        // the same value for any output, taken here because classifying the failure means
        // knowing what it was.
        io.set_failed(141);
    }
    a.exit_now
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{RunOutput, run};
    use std::path::{Path, PathBuf};

    /// An in-process run. Every expectation is what the pinned GNU coreutils 9.4 does for
    /// the same arguments and input (measured with `cargo xtask gnu-run tee -- …`, or with
    /// the host's `tee (GNU coreutils) 9.4` for the cases that need a real pipe).
    fn r(args: &[&str], stdin: &[u8]) -> RunOutput {
        run::<crate::Tee>(args, stdin)
    }

    /// A directory of our own for one test, so the operands are absolute paths and the
    /// test does not care what the process working directory is.
    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gvnix-tee-unit-{name}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        d
    }

    fn got(d: &Path, name: &str) -> Vec<u8> {
        std::fs::read(d.join(name)).unwrap_or_else(|e| panic!("reading {name}: {e}"))
    }

    fn err(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    #[test]
    fn with_no_operand_it_is_a_copy() {
        let o = r(&[], b"a\nb\n");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(o.stdout, b"a\nb\n");
        assert_eq!(o.stderr, b"");
    }

    #[test]
    fn bytes_that_are_not_text_survive_the_copy() {
        let data = b"\0\x01\xff\xfe a\r\nb no trailing newline";
        let d = dir("bytes");
        let o = r(&[d.join("out").to_str().expect("utf-8")], data);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(&o.stdout[..], &data[..]);
        assert_eq!(got(&d, "out"), data);
    }

    #[test]
    fn every_operand_gets_the_whole_input_and_starts_empty() {
        let d = dir("sinks");
        for n in ["a", "b"] {
            std::fs::write(d.join(n), b"old content, longer than the copy\n").expect("write");
        }
        let a = d.join("a");
        let b = d.join("b");
        let o = r(
            &[a.to_str().expect("utf-8"), b.to_str().expect("utf-8")],
            b"new\n",
        );
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(o.stdout, b"new\n");
        assert_eq!(got(&d, "a"), b"new\n");
        assert_eq!(got(&d, "b"), b"new\n");
    }

    #[test]
    fn append_adds_to_every_operand() {
        let d = dir("append");
        std::fs::write(d.join("a"), b"A1\n").expect("write");
        std::fs::write(d.join("b"), b"B1\n").expect("write");
        let a = d.join("a");
        let b = d.join("b");
        let o = r(
            &["-a", a.to_str().expect("utf-8"), b.to_str().expect("utf-8")],
            b"x\n",
        );
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "a"), b"A1\nx\n");
        assert_eq!(got(&d, "b"), b"B1\nx\n");
        // `-a` before each operand, as upstream's regression test for the Ubuntu bug
        let o = r(
            &[
                "-a",
                a.to_str().expect("utf-8"),
                "-a",
                b.to_str().expect("utf-8"),
            ],
            b"y\n",
        );
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "a"), b"A1\nx\ny\n");
        assert_eq!(got(&d, "b"), b"B1\nx\ny\n");
    }

    #[test]
    fn a_dash_operand_is_a_file_named_dash() {
        // POSIX, and the reference's behaviour: `printf x | tee -` writes the file `-` and
        // still reads stdin.
        let d = dir("dash");
        let o = r(&["-"], b"dash\n");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(o.stdout, b"dash\n");
        // the in-process run is rooted at the current directory, which is where a bare `-`
        // lands; the golden case tee-dash-operand checks the same in a scratch directory
        let here = Path::new("-");
        assert_eq!(std::fs::read(here).expect("the file -"), b"dash\n");
        std::fs::remove_file(here).ok();
        let _ = d;
    }

    #[test]
    fn an_unwritable_operand_is_reported_and_the_run_goes_on() {
        let d = dir("bad-sink");
        std::fs::create_dir(d.join("dir")).expect("dir");
        let bad = d.join("dir");
        let good = d.join("ok");
        let missing = d.join("nodir/x");
        let o = r(
            &[
                bad.to_str().expect("utf-8"),
                good.to_str().expect("utf-8"),
                missing.to_str().expect("utf-8"),
            ],
            b"copied\n",
        );
        assert_eq!(o.code, 1, "spec card §7.2: one bad file is exit 1");
        assert_eq!(o.stdout, b"copied\n", "stdout is unaffected");
        assert_eq!(got(&d, "ok"), b"copied\n", "the other operand is written");
        assert_eq!(
            err(&o),
            format!(
                "tee: {}: Is a directory\ntee: {}: No such file or directory\n",
                bad.display(),
                missing.display()
            ),
            "both are reported, in the order given, with the path as it was given"
        );
    }

    #[test]
    fn the_exit_modes_end_the_run_at_the_failed_open() {
        for (flag, tag) in [
            ("--output-error=exit", "exit"),
            ("--output-error=exit-nopipe", "exitnopipe"),
        ] {
            let d = dir(&format!("exit-{tag}"));
            std::fs::create_dir(d.join("dir")).expect("dir");
            let bad = d.join("dir");
            let before = d.join("before");
            let after = d.join("after");
            let o = r(
                &[
                    flag,
                    before.to_str().expect("utf-8"),
                    bad.to_str().expect("utf-8"),
                    after.to_str().expect("utf-8"),
                ],
                b"copied\n",
            );
            assert_eq!(o.code, 1, "{flag}");
            assert_eq!(o.stdout, b"", "{flag}: nothing is copied");
            assert!(
                std::fs::metadata(&before).is_ok(),
                "{flag}: the operand before the failure is opened (and stays empty)"
            );
            assert_eq!(std::fs::read(&before).expect("opened"), b"");
            assert!(
                std::fs::metadata(&after).is_err(),
                "{flag}: the operand after the failure is never opened"
            );
            assert_eq!(
                err(&o),
                format!("tee: {}: Is a directory\n", bad.display()),
                "{flag}"
            );
        }
    }

    #[test]
    fn the_warn_modes_only_report() {
        for (flag, tag) in [
            ("--output-error=warn", "warn"),
            ("--output-error=warn-nopipe", "warnnopipe"),
            ("-p", "p"),
        ] {
            let d = dir(&format!("warn-{tag}"));
            std::fs::create_dir(d.join("dir")).expect("dir");
            let bad = d.join("dir");
            let good = d.join("ok");
            let o = r(
                &[
                    flag,
                    bad.to_str().expect("utf-8"),
                    good.to_str().expect("utf-8"),
                ],
                b"copied\n",
            );
            assert_eq!(o.code, 1, "{flag}");
            assert_eq!(o.stdout, b"copied\n", "{flag}: the copy goes on");
            assert_eq!(got(&d, "ok"), b"copied\n", "{flag}");
            assert_eq!(err(&o), format!("tee: {}: Is a directory\n", bad.display()));
        }
    }

    #[test]
    fn an_operand_is_never_read() {
        // the sink named by an operand is not an input: the input is the stage's, always
        let d = dir("never-read");
        let f = d.join("f");
        std::fs::write(&f, b"this text is not the input\n").expect("write");
        let o = r(&[f.to_str().expect("utf-8")], b"input\n");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(o.stdout, b"input\n");
        assert_eq!(
            got(&d, "f"),
            b"input\n",
            "the operand is overwritten, not read"
        );
    }

    #[test]
    fn help_and_version_print_and_nothing_is_copied() {
        let o = r(&["--help"], b"ignored\n");
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stdout).starts_with("Usage: tee [OPTION]... [FILE]..."),
            "the reference's layout: usage line first, as every other applet: {}",
            String::from_utf8_lossy(&o.stdout)
        );
        let o = r(&["--version"], b"ignored\n");
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stdout)
                .starts_with("tee (gvnix, GNU coreutils compatible) 9.4\n")
        );
    }

    #[test]
    fn a_sink_that_fails_is_dropped_and_the_others_are_written() {
        // `/dev/full`: the write succeeds for the first bytes and then answers ENOSPC. This
        // is the write-error half of the MODE table; the `EPIPE` half needs a real closed
        // pipe, which the ported upstream tests (tests/uutils.rs) set up.
        let cases = [
            (
                "",
                "goes on: the failure is diagnosed, like any non-pipe error",
                0,
            ),
            ("-p", "goes on", 0),
            ("--output-error=warn", "goes on", 0),
            ("--output-error=warn-nopipe", "goes on", 0),
            ("--output-error=exit", "ends the run", 1),
            ("--output-error=exit-nopipe", "ends the run", 1),
        ];
        for (flag, why, short) in cases {
            let mut tag: String = flag.chars().filter(|c| c.is_ascii_alphabetic()).collect();
            if tag.is_empty() {
                tag = "default".into();
            }
            let d = dir(&format!("full-{tag}"));
            let good = d.join("ok");
            let mut args: Vec<&str> = Vec::new();
            if !flag.is_empty() {
                args.push(flag);
            }
            args.extend(["/dev/full", good.to_str().expect("utf-8")]);
            let o = r(&args, b"payload\n");
            assert_eq!(o.code, 1, "{flag}: a failed output fails the run ({why})");
            assert_eq!(
                o.stdout, b"payload\n",
                "{flag}: stdout was written first ({why})"
            );
            assert_eq!(
                err(&o),
                "tee: /dev/full: No space left on device\n",
                "{flag} ({why})"
            );
            if short == 0 {
                assert_eq!(
                    got(&d, "ok"),
                    b"payload\n",
                    "{flag}: the later sink is written ({why})"
                );
            } else {
                assert_eq!(
                    got(&d, "ok"),
                    b"",
                    "{flag}: the sink after the failure keeps only what the open left ({why})"
                );
            }
        }
    }

    #[test]
    fn a_long_input_reaches_every_sink_whole() {
        let d = dir("long");
        let mut input: Vec<u8> = Vec::new();
        while input.len() < 1024 * 1024 {
            input.extend_from_slice(b"a line of input to copy around\n");
        }
        let full = input.clone();
        let paths: Vec<PathBuf> = ["o1", "o2", "o3"].iter().map(|n| d.join(n)).collect();
        let names: Vec<&str> = paths.iter().map(|p| p.to_str().expect("utf-8")).collect();
        let o = r(&names, &input);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(o.stdout, full);
        for n in ["o1", "o2", "o3"] {
            assert_eq!(got(&d, n).len(), full.len(), "{n}");
            assert_eq!(got(&d, n), full, "{n}");
        }
    }

    #[test]
    fn ignore_interrupts_does_not_change_the_copy() {
        let d = dir("ignore-int");
        let f = d.join("f");
        let o = r(&["-i", "-a", f.to_str().expect("utf-8")], b"x\n");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "f"), b"x\n");
    }
}
