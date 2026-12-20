use crate::args::{Display, HeadArgs};
use crate::upstream::{self, Chunks, Mode, TakeError};
use gvnix_applet_api::Output;

use gvnix_applet_api::prelude::*;

/// `head`: write the first part of each operand (or the stage input).
///
/// The four modes are upstream's algorithms (src/upstream/take.rs); the order of headers
/// and errors is GNU's: a header only for an operand that opened, `cannot open … for
/// reading` / `error reading …` as each happens, processing continuing with the next
/// operand (spec card §7).
pub fn run(a: &HeadArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version`: print and finish. glibc prints from inside the option loop,
    // so nothing else is looked at. The text is ours — NOTES.md.
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }

    // A count GNU refused (`-c x`, `-c -9223372036854775808`): one message, exit 1, no
    // `Try 'head --help'` line, and nothing read — so it is an error record, not a
    // `UsageError`.
    if let Some(message) = &a.error {
        io.err_record(ErrRecord::new(crate::Head::META.name, message.clone()));
        return Ok(io.status());
    }

    let term = if a.zero { 0u8 } else { b'\n' };
    // §7.1: headers with more than one operand, always with `-v`, never with `-q`; the
    // count is of operands, as `head.c` decides before opening anything.
    let headers = a.verbose || (!a.quiet && a.operands.len() > 1);
    let mut first = true;
    let mut buf: Vec<u8> = Vec::with_capacity(128);

    for op in io.open_operands(ctx, &a.operands) {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let mut op = match op {
            Ok(o) => o,
            Err(e) => {
                cannot_open(io, e.path(), e.io());
                continue;
            }
        };
        // `head.c` renames the stdin operand for every message it prints.
        let stdin = op.is_stdin();
        let label: Vec<u8> = if stdin {
            b"standard input".to_vec()
        } else {
            op.name.as_encoded_bytes().to_vec()
        };

        if headers {
            if !first && io.out().bytes(b"\n") == Flow::Stop {
                return Ok(Status::OK);
            }
            buf.clear();
            buf.extend_from_slice(b"==> ");
            buf.extend_from_slice(&label);
            buf.extend_from_slice(b" <==\n");
            if io.out().bytes(&buf) == Flow::Stop {
                return Ok(Status::OK);
            }
            first = false;
        }

        // Nothing to read for a zero count: `head -c 0 dir` succeeds, as in GNU.
        if matches!(a.mode, Mode::FirstBytes(0) | Mode::FirstLines(0)) {
            continue;
        }

        let r = {
            let mut src = Chunks::new(op.input.chunks(), ctx);
            match a.mode {
                Mode::FirstBytes(n) => upstream::take_bytes(&mut src, io.out(), n),
                Mode::FirstLines(n) => upstream::take_lines(&mut src, io.out(), n, term),
                Mode::AllButLastBytes(n) => all_but_bytes(&mut src, io.out(), n),
                Mode::AllButLastLines(n) => all_but_lines(&mut src, io.out(), n, term),
            }
        };
        match r {
            Ok(()) => {}
            // Downstream closed: stop everything, and that is not an error (04 §4).
            Err(TakeError::Stopped) => return Ok(Status::OK),
            Err(TakeError::Cancelled) => return Ok(Status::cancelled()),
            Err(TakeError::Io(e)) => error_reading(io, &label, op.path(), &e),
        }
    }
    Ok(io.status())
}

/// upstream: src/uu/head/src/head.rs (`print_but_last_n_bytes`) — `n == 0` copies
/// everything, and a count that does not fit a machine word keeps nothing back and so
/// prints nothing (`catch_too_large_numbers_in_backwards_bytes_or_lines`).
fn all_but_bytes(src: &mut Chunks, out: &mut Output, n: u64) -> Result<(), TakeError> {
    if n == 0 {
        return upstream::take_bytes(src, out, u64::MAX);
    }
    match usize::try_from(n) {
        Ok(n) => upstream::copy_all_but_n_bytes(src, out, n),
        Err(_) => Ok(()),
    }
}

/// upstream: src/uu/head/src/head.rs (`print_but_last_n_lines`).
fn all_but_lines(src: &mut Chunks, out: &mut Output, n: u64, term: u8) -> Result<(), TakeError> {
    if n == 0 {
        return upstream::take_bytes(src, out, u64::MAX);
    }
    match usize::try_from(n) {
        Ok(n) => upstream::copy_all_but_n_lines(src, out, n, term),
        Err(_) => Ok(()),
    }
}

/// `head.c`: `error (0, errno, _("cannot open %s for reading"), quoteaf (filename))`.
fn cannot_open(io: &mut StageIo, path: &Path, e: &std::io::Error) {
    record(
        io,
        format!(
            "cannot open {} for reading: {}",
            quote_name(path.as_os_str(), QuoteStyle::ShellEscapeAlways),
            error_text(e)
        ),
        Some(path),
        e,
    );
}

/// `head.c`: `error (0, errno, _("error reading %s"), quoteaf (filename))`. The label is
/// `standard input` for the stage input, which is what GNU quotes there.
fn error_reading(io: &mut StageIo, label: &[u8], path: &Path, e: &std::io::Error) {
    record(
        io,
        format!(
            "error reading {}: {}",
            quote_name(
                crate::platform::os_from_bytes(label).as_os_str(),
                QuoteStyle::ShellEscapeAlways
            ),
            error_text(e)
        ),
        Some(path),
        e,
    );
}

/// One of `head`'s two diagnostics (api-0.32, 04 §8): `soft_error` prints GNU's
/// `<applet>: <path>: <strerror>` and has no room for `cannot open … for reading` /
/// `error reading …` (CONTRACT_REQUEST.md), so the message is ours — but the record gets
/// the same `errno`/`code` `soft_error` fills, through `ErrRecordExt::io`, so
/// `--err_Missing="errno = 'ENOENT'"` can route it.
fn record(io: &mut StageIo, message: String, path: Option<&Path>, e: &std::io::Error) -> Flow {
    let mut r = ErrRecord::new(crate::Head::META.name, message);
    if let Some(p) = path {
        r = r.path(p);
    }
    r = r.io(e);
    io.err_record(r)
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::run as in_process;

    fn go(argv: &[&str], stdin: &[u8]) -> gvnix_applet_api::testing::RunOutput {
        in_process::<crate::Head>(argv, stdin)
    }

    #[test]
    fn default_is_ten_lines_and_stops_reading() {
        let input: Vec<u8> = (1..=30)
            .flat_map(|n| format!("l{n}\n").into_bytes())
            .collect();
        let o = go(&[], &input);
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(
            o.stdout,
            (1..=10)
                .map(|n| format!("l{n}\n"))
                .collect::<String>()
                .into_bytes()
        );
    }

    #[test]
    fn lines_bytes_and_their_negations() {
        let o = go(&["-n", "2"], b"a\nb\nc\n");
        assert_eq!(o.stdout, b"a\nb\n");
        let o = go(&["-n", "-2"], b"a\nb\nc\nd\n");
        assert_eq!(o.stdout, b"a\nb\n");
        let o = go(&["-c", "3"], b"abcdef");
        assert_eq!(o.stdout, b"abc");
        let o = go(&["-c", "-3"], b"abcdef");
        assert_eq!(o.stdout, b"abc");
        let o = go(&["-n", "-1"], b"x\ny");
        assert_eq!(o.stdout, b"x\n", "an unterminated last line counts");
        let o = go(&["--lines=-0"], b"a\nb");
        assert_eq!(o.stdout, b"a\nb");
        let o = go(&["--bytes=-0"], b"qwerty");
        assert_eq!(o.stdout, b"qwerty");
        let o = go(&["-n", "0"], b"a\nb\n");
        assert_eq!(o.stdout, b"");
        let o = go(&["-c", "0"], b"a\nb\n");
        assert_eq!(o.stdout, b"");
    }

    #[test]
    fn nul_delimiter() {
        let o = go(&["-z", "-n", "1"], b"x\0y");
        assert_eq!(o.stdout, b"x\0");
        let o = go(&["-z", "-n", "2"], b"x\0y");
        assert_eq!(o.stdout, b"x\0y");
        let o = go(&["-z", "-n", "-1"], b"x\0y\0z\0");
        assert_eq!(o.stdout, b"x\0y\0");
    }

    #[test]
    fn more_lines_than_the_input_has() {
        let o = go(&["-n", "100"], b"a\nb\nc");
        assert_eq!(o.stdout, b"a\nb\nc");
    }

    #[test]
    fn bytes_are_bytes_not_characters() {
        let o = go(&["-c", "2"], "é€".as_bytes());
        assert_eq!(o.stdout, &"é€".as_bytes()[..2]);
    }

    #[test]
    fn help_and_version_go_to_stdout() {
        let o = go(&["--help"], b"");
        assert_eq!(o.code, 0);
        assert!(o.stdout.starts_with(b"Usage: head [OPTION]... [FILE]..."));
        let o = go(&["--version"], b"");
        assert_eq!(o.code, 0);
        assert!(
            o.stdout
                .starts_with(b"head (gvnix, GNU coreutils compatible) 9.4\n")
        );
    }

    #[test]
    fn a_refused_count_prints_one_line_and_reads_nothing() {
        let o = go(&["-c", "x"], b"ignored\n");
        assert_eq!(o.code, 1);
        assert_eq!(o.stdout, b"");
        assert_eq!(
            o.stderr,
            b"head: invalid number of bytes: \xe2\x80\x98x\xe2\x80\x99\n"
        );
    }

    #[test]
    fn huge_counts_do_not_allocate() {
        // `-n` beyond a machine word: GNU refuses it, and we must not allocate for it.
        let o = go(&["-n", "116265256266241262252526", "-"], b"a\n");
        assert_eq!(o.code, 1);
        assert!(o.stderr.starts_with(b"head: invalid number of lines: "));
        // a count that fits but is enormous: everything is kept back, so nothing is printed
        let o = go(&["-n", "-18446744073709551615", "-"], b"a\nb\n");
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(o.stdout, b"");
    }

    #[test]
    fn reading_stops_at_the_limit_so_a_pipe_can_close() {
        // The in-process sink behaves like a pipe whose reader stopped (api-0.8).
        let input: Vec<u8> = (1..=100_000)
            .flat_map(|n| format!("{n}\n").into_bytes())
            .collect();
        let o = go(&["-n", "2"], &input);
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(o.stdout, b"1\n2\n");
    }

    // The three tests below run against `testing::run`'s input, which is a plain byte
    // stream: not seekable, so `unread` gives nothing back and the read-ahead is lost. That
    // is GNU's behaviour over a pipe, and what makes the applet-side carrying unnecessary.
    // What a *seekable* stdin does — the offset left for the next reader — is checked by
    // `test_validate_stdin_offset_lines`/`_bytes` in tests/uutils.rs, which run the real
    // binary on a file, and by the `- -` rows of tests/gnu-diff.yaml.

    #[test]
    fn first_bytes_ask_for_no_more_than_the_count() {
        // `-c 2 - -`: the copy never reads past the count, so the second operand starts at
        // the byte after what the first printed.
        let o = go(&["-c", "2", "-", "-"], b"abcdef");
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(
            o.stdout,
            b"==> standard input <==\nab\n==> standard input <==\ncd"
        );
    }

    #[test]
    fn first_lines_hand_the_rest_of_the_chunk_to_the_input_not_to_the_next_operand() {
        // `head -n 1 - -` over a pipe: what was read past the first line is gone (GNU's
        // `lseek` fails with ESPIPE there too), so the second operand prints nothing.
        let o = go(&["-n", "1", "-", "-"], b"a\nb\nc\n");
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(
            o.stdout,
            b"==> standard input <==\na\n\n==> standard input <==\n"
        );
    }

    #[test]
    fn the_held_back_tail_is_given_to_the_input_too() {
        // The backwards forms reach the end of the input, so they ask for nothing more
        // than they print; over a non-seekable input the second operand sees EOF.
        let o = go(&["-c", "-3", "-", "-"], b"abcdef");
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(
            o.stdout,
            b"==> standard input <==\nabc\n==> standard input <==\n"
        );
        let o = go(&["-n", "-2", "-", "-"], b"l1\nl2\nl3\nl4\n");
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(
            o.stdout,
            b"==> standard input <==\nl1\nl2\n\n==> standard input <==\n"
        );
    }
}
