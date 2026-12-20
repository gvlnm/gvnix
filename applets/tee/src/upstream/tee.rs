// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils (MIT) and adapted to the gvnix contract: no `uucore`
// dependency (04 §1), so the parts that used uucore's localisation, `show_error!` and
// clap's value parser are rewritten against the contract's helpers. The behavioural rules
// are GNU coreutils 9.4's `src/tee.c` (the reference the spec card pins); every item says
// which upstream or reference source it follows. `UPSTREAM.md` records the approach.

// spell-checker:ignore nopipe

use gvnix_applet_api::prelude::quote_arg;
use std::ffi::OsString;
use std::io;
use std::path::Path;

// upstream: src/uu/tee/src/cli.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`mod options`)
pub mod options {
    pub const APPEND: &str = "append";
    pub const IGNORE_INTERRUPTS: &str = "ignore-interrupts";
    pub const FILE: &str = "file";
    pub const IGNORE_PIPE_ERRORS: &str = "ignore-pipe-errors";
    pub const OUTPUT_ERROR: &str = "output-error";
    // gvnix: added. 04 §2 lets an applet opt out of clap's automatic `-h`/`-V` by declaring
    // long-only `SetTrue` flags with these ids; GNU's tee has `--help`/`--version` but no
    // short form (`tee -h` is `invalid option -- 'h'`, measured with `cargo xtask gnu-run`).
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
}

// upstream: src/uu/tee/src/cli.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// What to do with a write error, exactly as GNU's `enum output_error` (tee.c) and
/// upstream's `OutputErrorMode` spell it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputErrorMode {
    /// Diagnose write error on any output
    Warn,
    /// Diagnose write error on any output that is not a pipe
    WarnNoPipe,
    /// Exit upon write error on any output
    Exit,
    /// Exit upon write error on any output that is not a pipe
    ExitNoPipe,
}

// upstream: src/uu/tee/src/cli.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (the
// `PossibleValue` list of `--output-error`), [adapted]: matched here rather than by clap
// because GNU's answer to a bad MODE is argmatch's, not clap's (see `mode_message`).
/// GNU's `tee.c` `output_error_args` / `output_error_types` pair, in table order: argmatch
/// lists the candidates in this order in its diagnostics.
pub const MODES: &[(&str, OutputErrorMode)] = &[
    ("warn", OutputErrorMode::Warn),
    ("warn-nopipe", OutputErrorMode::WarnNoPipe),
    ("exit", OutputErrorMode::Exit),
    ("exit-nopipe", OutputErrorMode::ExitNoPipe),
];

/// Why a MODE text was refused: no candidate starts with it, or more than one does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeError {
    Invalid,
    Ambiguous,
}

// gnulib lib/argmatch.c (`argmatch`), through `XARGMATCH` in tee.c: an exact match wins;
// otherwise an unambiguous prefix of one candidate stands for it. Upstream gets the same
// rule from clap's `ShortcutValueParser`; here it is written out because the refusal
// message is GNU's.
pub fn match_mode(text: &str) -> Result<OutputErrorMode, ModeError> {
    if let Some((_, m)) = MODES.iter().find(|(name, _)| *name == text) {
        return Ok(*m);
    }
    let hits: Vec<OutputErrorMode> = MODES
        .iter()
        .filter(|(name, _)| name.starts_with(text))
        .map(|(_, m)| *m)
        .collect();
    match hits.as_slice() {
        [m] => Ok(*m),
        [] => Err(ModeError::Invalid),
        _ => Err(ModeError::Ambiguous),
    }
}

// gnulib lib/argmatch.c (`argmatch_ambiguous_exit` / `argmatch_decode`), the text GNU
// prints after `tee: ` for a bad MODE (`cargo xtask gnu-run tee --
// --output-error=bogus`): the two first lines are `argmatch_die`'s, the list is
// `argmatch_err_printsort`'s over `output_error_args`.
pub fn mode_error_message(err: ModeError, text: &str, option: &str) -> String {
    let head = match err {
        ModeError::Invalid => "invalid argument",
        ModeError::Ambiguous => "ambiguous argument",
    };
    let mut s = format!(
        "{head} {} for {}",
        quote_arg(text),
        quote_arg(option) // the option name as GNU printed it, `--output-error`
    );
    s.push_str("\nValid arguments are:");
    for (name, _) in MODES {
        s.push_str(&format!("\n  - {}", quote_arg(name)));
    }
    s
}

/// One `-p`/`--output-error` occurrence, in the order glibc meets it. GNU keeps a single
/// variable (`output_error`) that both spellings assign, so the last occurrence wins and a
/// bare `-p` or `--output-error` means `warn-nopipe` (tee.c `case 'p':`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModeEvent {
    /// `-p`, or `--output-error` with no `=MODE`.
    Implicit,
    /// The MODE text as given, `--output-error=TEXT`.
    Mode(String),
}

// upstream: src/uu/tee/src/tee.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`'s
// option mapping), [adapted] to replay the arguments in glibc's order instead of reading
// `ArgMatches`: with two separate clap ids the order between them is lost, and GNU's last
// assignment wins (`tee --output-error=warn -p x` is warn-nopipe, `tee -p
// --output-error=warn x` is warn — measured with `cargo xtask gnu-run tee`). The core has
// already checked the option table (04 §2), so an unknown option or an ambiguous
// abbreviation never reaches this scan.
pub fn mode_events(args: &[OsString]) -> Vec<ModeEvent> {
    let mut out = Vec::new();
    for a in args {
        let b = a.as_encoded_bytes();
        if b == b"--" {
            break; // end of options: everything after is a file name
        }
        if b.len() < 2 || b[0] != b'-' {
            continue; // an operand: glibc permutes and keeps looking at options
        }
        if b[1] == b'-' {
            // Of GNU's five long options (`append`, `ignore-interrupts`, `output-error`,
            // `help`, `version`) only `output-error` starts with `o`, and the core has
            // already rejected an ambiguous prefix — so `--o…` is it. Its argument is
            // optional and always attached (`--output-error=MODE`).
            if b.starts_with(b"--o") {
                match b.iter().position(|&c| c == b'=') {
                    Some(k) => out.push(ModeEvent::Mode(
                        String::from_utf8_lossy(&b[k + 1..]).into_owned(),
                    )),
                    None => out.push(ModeEvent::Implicit),
                }
            }
            continue;
        }
        // A short token, scanned left to right as getopt_long does. tee's optstring is
        // `"aip"`: none of the three takes an argument, so a cluster like `-api` is three
        // options and any other character is the core's error.
        if b.iter().skip(1).any(|&c| c == b'p') {
            out.push(ModeEvent::Implicit);
        }
    }
    out
}

/// What one failed write to an output means: report it, and stop the run.
///
/// upstream: src/uu/tee/src/tee.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`process_error`), [adapted]: upstream reports and counts the error, and separately
/// aborts; GNU's `fail_output` (tee.c) decides both in one place, and its two answers are
/// not the same question — `--output-error=exit-nopipe` stops for a real error but says
/// nothing about `EPIPE`, and `--output-error=warn` says everything and keeps going. The
/// reference's rule, line for line:
/// `fail = errno != EPIPE || output_error == exit || output_error == warn;`
/// `error (output_error == exit || output_error == exit_nopipe, w_errno, …);`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteFailure {
    /// Diagnose it (`<applet>: <name>: <strerror>`) and count the run as failed.
    pub report: bool,
    /// Stop the run now. Only true together with `report`: GNU calls `error()` inside
    /// `if (fail)`, so an ignored `EPIPE` never ends the run whatever the MODE.
    pub exit_now: bool,
}

pub fn classify_write(mode: OutputErrorMode, e: &io::Error) -> WriteFailure {
    let epipe = e.kind() == io::ErrorKind::BrokenPipe;
    let report = !epipe || matches!(mode, OutputErrorMode::Warn | OutputErrorMode::Exit);
    let exits = matches!(mode, OutputErrorMode::Exit | OutputErrorMode::ExitNoPipe);
    WriteFailure {
        report,
        exit_now: report && exits,
    }
}

/// What one failed write means, for the MODE in effect — `None` is GNU's default, with
/// which `SIGPIPE` is live. The four MODE rows are `classify_write`; this adds the default
/// row and the one status the default row implies.
///
/// [fresh] (the default row): `tee.c`'s `main` installs `signal (SIGPIPE, SIG_IGN)` only
/// `if (output_error != output_error_sigpipe)`, so with no `--output-error` and no `-p` an
/// `EPIPE` on **any** output ends the process, silently, and no other error does. Measured
/// with a FIFO operand whose reader closes: `mkfifo p; yes | head -c 4096 | tee p` → 141 and
/// no message, and `yes | tee p > /dev/full` → `tee: p: No space left on device`, exit 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteAnswer {
    /// Diagnose it and mark the run failed.
    pub report: bool,
    /// Stop the run at this output: nothing after it sees the buffer.
    pub exit_now: bool,
    /// The run ends as a `SIGPIPE` death: status 141, and no message of ours.
    pub sigpipe: bool,
}

pub fn write_answer(mode: Option<OutputErrorMode>, e: &io::Error) -> WriteAnswer {
    let epipe = e.kind() == io::ErrorKind::BrokenPipe;
    match mode {
        // GNU's default: an `EPIPE` is the death, and is not diagnosed by us; any other
        // error is a `warn` (`ok = false`, no `exit`), so the output is dropped and the
        // copy goes on.
        None if epipe => WriteAnswer {
            report: false,
            exit_now: true,
            sigpipe: true,
        },
        None => WriteAnswer {
            report: true,
            exit_now: false,
            sigpipe: false,
        },
        Some(m) => {
            let f = classify_write(m, e);
            WriteAnswer {
                report: f.report,
                exit_now: f.exit_now,
                sigpipe: false,
            }
        }
    }
}

/// GNU's rule for an output that could not be opened at all (tee.c `tee_files`: `error
/// (output_error == exit || output_error == exit_nopipe, errno, "%s", …)`), which unlike a
/// write error is *always* diagnosed — there is no `EPIPE` exception, because nothing was
/// written.
pub fn open_failure_ends_run(mode: Option<OutputErrorMode>) -> bool {
    matches!(
        mode,
        Some(OutputErrorMode::Exit | OutputErrorMode::ExitNoPipe)
    )
}

/// GNU's `files[0] = bad_cast (_("standard output"))`: the name tee writes for its own
/// stdout in a diagnostic (`quotef` of it is `'standard output'`). It is a path-shaped
/// string in GNU's output table, and `StageIo::soft_error` takes a path.
pub fn standard_output() -> &'static Path {
    Path::new("standard output")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(args: &[&str]) -> Vec<ModeEvent> {
        mode_events(&args.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn mode_matches_exactly_or_by_an_unambiguous_prefix() {
        use OutputErrorMode::*;
        // every row checked with `cargo xtask gnu-run tee -- --output-error=<x>`
        for (text, want) in [
            ("warn", Warn),
            ("warn-nopipe", WarnNoPipe),
            ("exit", Exit),
            ("exit-nopipe", ExitNoPipe),
            ("warn-", WarnNoPipe), // the reference accepts it (exit 0)
            ("exit-", ExitNoPipe),
            ("warn-n", WarnNoPipe),
            ("exit-n", ExitNoPipe),
        ] {
            assert_eq!(match_mode(text), Ok(want), "{text}");
        }
        // where two candidates share the prefix the reference says
        // `ambiguous argument ‘w’`, for the empty text too.
        for bad in ["", "w", "wa", "e", "ex"] {
            assert_eq!(match_mode(bad), Err(ModeError::Ambiguous), "{bad}");
        }
        for bad in [
            "x",
            "e-",
            "n",
            "i",
            "exit-nopipe-exit",
            "EXIT",
            "warn-nopipe-x",
        ] {
            assert_eq!(match_mode(bad), Err(ModeError::Invalid), "{bad}");
        }
    }

    #[test]
    fn a_bad_mode_answers_argmatch_s_text() {
        // byte for byte from `cargo xtask gnu-run tee -- --output-error=bogus`
        assert_eq!(
            mode_error_message(ModeError::Invalid, "bogus", "--output-error"),
            "invalid argument ‘bogus’ for ‘--output-error’\n\
             Valid arguments are:\n  - ‘warn’\n  - ‘warn-nopipe’\n  - ‘exit’\n  - ‘exit-nopipe’"
        );
        assert!(
            mode_error_message(ModeError::Ambiguous, "w", "--output-error")
                .starts_with("ambiguous argument ‘w’ for ‘--output-error’\nValid arguments are:")
        );
    }

    #[test]
    fn both_spellings_assign_the_one_mode_variable() {
        assert_eq!(ev(&["-p"]), [ModeEvent::Implicit]);
        assert_eq!(ev(&["--output-error"]), [ModeEvent::Implicit]);
        assert_eq!(ev(&["--output=e"]), [ModeEvent::Mode("e".into())]);
        assert_eq!(
            ev(&["--output-error=warn"]),
            [ModeEvent::Mode("warn".into())]
        );
        // an optional argument is never the next argument (glibc), so `x` stays a file
        assert_eq!(ev(&["--output-error", "x"]), [ModeEvent::Implicit]);
        assert_eq!(ev(&["-api"]), [ModeEvent::Implicit]);
        assert_eq!(
            ev(&["--output-error=warn", "-p"]),
            [ModeEvent::Mode("warn".into()), ModeEvent::Implicit]
        );
        assert_eq!(ev(&["--", "-p"]), []);
        assert_eq!(ev(&["-p", "--", "-p"]), [ModeEvent::Implicit]);
        // an operand that looks like an option is not scanned
        assert_eq!(ev(&["-", "-a", "-i"]), []);
        assert_eq!(ev(&["--append", "--ignore-interrupts"]), []);
    }

    #[test]
    fn write_errors_follow_gnu_s_fail_output() {
        use OutputErrorMode::*;
        use io::ErrorKind::*;
        let pipe = io::Error::from(BrokenPipe);
        let full = io::Error::from(StorageFull);
        // reference rows, in each mode, from the probes in NOTES.md
        assert_eq!(
            classify_write(Warn, &pipe),
            WriteFailure {
                report: true,
                exit_now: false
            }
        );
        assert_eq!(
            classify_write(WarnNoPipe, &pipe),
            WriteFailure {
                report: false,
                exit_now: false
            }
        );
        assert_eq!(
            classify_write(Exit, &pipe),
            WriteFailure {
                report: true,
                exit_now: true
            }
        );
        assert_eq!(
            classify_write(ExitNoPipe, &pipe),
            WriteFailure {
                report: false,
                exit_now: false
            },
            "an ignored EPIPE never ends the run: GNU calls error() only when it fails"
        );
        for m in [Warn, WarnNoPipe, Exit, ExitNoPipe] {
            let f = classify_write(m, &full);
            assert!(f.report, "{m:?} diagnoses a real error");
            assert_eq!(f.exit_now, matches!(m, Exit | ExitNoPipe), "{m:?}");
        }
    }

    #[test]
    fn every_mode_answers_a_broken_pipe_and_a_full_disk_the_same_way() {
        use OutputErrorMode::*;
        let pipe = io::Error::from(io::ErrorKind::BrokenPipe);
        let full = io::Error::from(io::ErrorKind::StorageFull); // what writing to /dev/full gives
        // One table for both of the applet's outputs (its own stdout and a FILE). Every row
        // is the reference's: `--output-error=<m>` with stdout to /dev/full or to a closed
        // pipe (the ported `test_space_error_*` / `test_pipe_error_*`), and a FIFO operand
        // whose reader closes for the `None` rows.
        for (mode, epipe, enospc) in [
            (
                None,
                // no MODE: `SIGPIPE` is live, so a broken pipe ends the process in silence
                WriteAnswer {
                    report: false,
                    exit_now: true,
                    sigpipe: true,
                },
                WriteAnswer {
                    report: true,
                    exit_now: false,
                    sigpipe: false,
                },
            ),
            (
                Some(Warn),
                WriteAnswer {
                    report: true,
                    exit_now: false,
                    sigpipe: false,
                },
                WriteAnswer {
                    report: true,
                    exit_now: false,
                    sigpipe: false,
                },
            ),
            (
                Some(WarnNoPipe), // `-p`
                WriteAnswer {
                    report: false,
                    exit_now: false,
                    sigpipe: false,
                },
                WriteAnswer {
                    report: true,
                    exit_now: false,
                    sigpipe: false,
                },
            ),
            (
                Some(Exit),
                WriteAnswer {
                    report: true,
                    exit_now: true,
                    sigpipe: false,
                },
                WriteAnswer {
                    report: true,
                    exit_now: true,
                    sigpipe: false,
                },
            ),
            (
                Some(ExitNoPipe),
                WriteAnswer {
                    report: false,
                    exit_now: false,
                    sigpipe: false,
                },
                WriteAnswer {
                    report: true,
                    exit_now: true,
                    sigpipe: false,
                },
            ),
        ] {
            assert_eq!(write_answer(mode, &pipe), epipe, "{mode:?} on EPIPE");
            assert_eq!(write_answer(mode, &full), enospc, "{mode:?} on ENOSPC");
        }
    }

    #[test]
    fn an_open_failure_is_always_diagnosed_and_is_fatal_only_in_exit_modes() {
        assert!(!open_failure_ends_run(None));
        assert!(!open_failure_ends_run(Some(OutputErrorMode::Warn)));
        assert!(!open_failure_ends_run(Some(OutputErrorMode::WarnNoPipe)));
        assert!(open_failure_ends_run(Some(OutputErrorMode::Exit)));
        assert!(open_failure_ends_run(Some(OutputErrorMode::ExitNoPipe)));
        // …unlike a write error, which `write_answer` shows: the same failure of an
        // `EPIPE` before anything was written has no special case.
        assert_eq!(
            write_answer(None, &io::Error::from(io::ErrorKind::BrokenPipe)),
            WriteAnswer {
                report: false,
                exit_now: true,
                sigpipe: true,
            }
        );
    }
}
