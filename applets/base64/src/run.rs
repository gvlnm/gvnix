use crate::args::{Base64Args, Display, Invocation};
use crate::upstream::base_common::{ByteSink, Decoder, Encoder, Halt};
use gvnix_applet_api::Output;
use gvnix_applet_api::prelude::*;

/// `base64`: read one operand (or the stage input) and write its Base64 form, or the bytes
/// that form decodes to. Everything about the format is in
/// `upstream::base_common::{Encoder, Decoder}`; this file is the I/O around it: operands
/// through the core, bytes through the output port, GNU's three error reports.
pub fn run(a: &Base64Args, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    match a {
        // `--help`/`--version`: print and succeed. glibc does this from inside the option
        // loop, so nothing else happens (04 §2 keeps that order; `parse()` says which).
        Base64Args::Display(d) => {
            let text = match d {
                Display::Help => crate::args::help_text(),
                Display::Version => crate::args::version_text(),
            };
            io.out().bytes(text.as_bytes());
            Ok(io.status())
        }
        // A `-w` value GNU refuses. `basenc.c`:
        //     error (EXIT_FAILURE, 0, _("invalid wrap size: %s"), quote (optarg));
        // with no `Try 'base64 --help'` line, so it is an error record rather than a
        // `UsageError` — the same choice `seq` makes for a rejected `-f`.
        Base64Args::BadWrap { size } => {
            io.err_record(ErrRecord::new(
                crate::Base64::META.name,
                format!(
                    "invalid wrap size: {}",
                    quote_name(size, QuoteStyle::Locale)
                ),
            ));
            io.set_failed(1);
            Ok(io.status())
        }
        Base64Args::Run(inv) => transform(inv, ctx, io),
    }
}

/// How one operand went. `Invalid` is GNU's `base64: invalid input` after the decodable
/// prefix; `Stop` is a downstream that went away (04 §9) and not an error of ours; `Read`
/// is GNU's `read error: …`, which ends the run.
enum Outcome {
    Done,
    Invalid,
    Stop,
    Read(std::io::Error),
}

fn transform(inv: &Invocation, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // One codec per operand: with at most one operand there is nothing to carry between
    // them, and it keeps a per-file failure from leaving a half-written group behind.
    for op in io.open_operands(ctx, &inv.operands) {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let mut op = match op {
            Ok(o) => o,
            Err(e) => {
                // GNU: `base64: <path>: <strerror>`, exit 1 (nothing else to do — there is
                // never a second operand).
                let _ = io.soft_error(e.path(), e.io());
                continue;
            }
        };
        let outcome = {
            let mut sink = OutSink { out: io.out() };
            let mut codec = Codec::new(inv);
            let mut chunks = op.input.chunks();
            loop {
                match chunks.next_chunk() {
                    None => break outcome_of(codec.finish(&mut sink)),
                    Some(Err(e)) => break Outcome::Read(e),
                    Some(Ok(chunk)) => {
                        match codec.feed(chunk, &mut sink) {
                            Ok(()) => {}
                            Err(h) => break halt(h),
                        }
                        if !sink.flush() {
                            break Outcome::Stop;
                        }
                        if ctx.cancelled() {
                            break Outcome::Stop;
                        }
                    }
                }
            }
        };
        match outcome {
            Outcome::Done => {}
            Outcome::Stop => return Ok(Status::OK),
            Outcome::Read(e) => {
                // `basenc.c` on a failed read: `error (EXIT_FAILURE, 0, "%s", format_read_error
                // (&err))`, which is `read error: <strerror>` with no path — a directory
                // operand is reported this way. Whatever was written before stays written.
                return Err(RunError::Other(format!("read error: {}", error_text(&e))));
            }
            Outcome::Invalid => {
                // Spec card §7 pitfall 2: the valid prefix is already out; report and stop
                // with exit 1. No path: GNU says `base64: invalid input`.
                io.err_record(ErrRecord::new(crate::Base64::META.name, "invalid input"));
                io.set_failed(1);
                return Ok(io.status());
            }
        }
    }
    Ok(io.status())
}

fn halt(h: Halt) -> Outcome {
    match h {
        Halt::Invalid => Outcome::Invalid,
        Halt::Stop => Outcome::Stop,
    }
}

fn outcome_of(r: Result<(), Halt>) -> Outcome {
    match r {
        Ok(()) => Outcome::Done,
        Err(h) => halt(h),
    }
}

/// The encoder or the decoder, whichever this invocation was asked for. The decoder is
/// boxed so the two variants stay the same size: it carries the 256-byte alphabet table.
enum Codec {
    Enc(Encoder),
    Dec(Box<Decoder>),
}

impl Codec {
    fn new(inv: &Invocation) -> Codec {
        if inv.decode {
            Codec::Dec(Box::new(Decoder::new(inv.ignore_garbage)))
        } else {
            Codec::Enc(Encoder::new(inv.wrap.columns()))
        }
    }

    fn feed(&mut self, chunk: &[u8], sink: &mut dyn ByteSink) -> Result<(), Halt> {
        match self {
            Codec::Enc(e) => e.feed(chunk, sink),
            Codec::Dec(d) => d.feed(chunk, sink),
        }
    }

    fn finish(&mut self, sink: &mut dyn ByteSink) -> Result<(), Halt> {
        match self {
            Codec::Enc(e) => e.finish(sink),
            Codec::Dec(d) => d.finish(sink),
        }
    }
}

/// The codec's output is the stage output port, byte for byte (04 §9: the applet never
/// touches the process's stdout).
struct OutSink<'a> {
    out: &'a mut Output,
}

impl ByteSink for OutSink<'_> {
    fn write(&mut self, bytes: &[u8]) -> bool {
        self.out.bytes(bytes) != Flow::Stop
    }

    fn flush(&mut self) -> bool {
        self.out.flush() != Flow::Stop
    }
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{RunOutput, run, run_env};

    /// An in-process run of the whole chain — the core's option check, `parse`, `describe`,
    /// `run` and the byte path (04 §9.1).
    fn r(args: &[&str], stdin: &[u8]) -> RunOutput {
        run::<crate::Base64>(args, stdin)
    }

    /// stdout of a run that must succeed; a failure is reported with its stderr.
    fn out(args: &[&str], stdin: &[u8]) -> Vec<u8> {
        let o = r(args, stdin);
        assert_eq!(
            o.code,
            0,
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        o.stdout
    }

    /// The same bytes on the row path, so the text fast path and the rows can never drift
    /// (04 §9.1).
    fn out_rows(args: &[&str], stdin: &[u8]) -> Vec<u8> {
        let o = run_env::<crate::Base64>(args, stdin, &[("GVNIX_TEST_FORCE_ROWS", "1")]);
        assert_eq!(
            o.code,
            0,
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        o.stdout
    }

    #[test]
    fn encodes_and_decodes_round_trip() {
        for text in [
            b"".to_vec(),
            b"a".to_vec(),
            b"ab".to_vec(),
            b"abc".to_vec(),
            b"hello world\n".to_vec(),
            (0u8..=255).collect::<Vec<u8>>(),
        ] {
            let e = out(&[], &text);
            assert_eq!(out(&["-d"], &e), text, "round trip of {} bytes", text.len());
            assert_eq!(out(&["-di"], &e), text, "-i round trip");
            assert_eq!(out_rows(&[], &text), e, "row path");
        }
    }

    /// Spec card §7 pitfall 1: encoded output always ends in a newline, except for empty
    /// input, which produces no bytes at all.
    #[test]
    fn encode_output_is_wrapped_at_the_column_and_ends_with_one_newline() {
        assert_eq!(out(&[], b""), b"");
        assert_eq!(out(&[], b"hello world\n"), b"aGVsbG8gd29ybGQK\n");
        assert_eq!(
            out(&["-w", "10"], b"hello world\n"),
            b"aGVsbG8gd2\n9ybGQK\n"
        );
        assert_eq!(out(&["-w", "1"], b"ab"), b"Y\nW\nI\n=\n");
        // one final newline only: `basenc.c`'s `if (wrap_column && current_column > 0)`
        assert_eq!(out(&["-w", "4"], b"abc"), b"YWJj\n");
        assert_eq!(out(&["-w", "0"], b"abc"), b"YWJj");
        assert_eq!(out(&["-w", "0"], b""), b"");
        // a column above `IDX_MAX` is not a column: no wrapping, no final newline
        assert_eq!(out(&["-w", "9223372036854775808"], b"abc"), b"YWJj");
        assert_eq!(out(&["-w", "9223372036854775807"], b"abc"), b"YWJj\n");
    }

    /// The default column is 76, and a run that fills a whole number of columns gets no
    /// extra newline.
    #[test]
    fn the_default_wrap_is_76() {
        let input = vec![b'a'; 57]; // exactly 76 encoded characters
        let e = out(&[], &input);
        let lines: Vec<&[u8]> = e.split(|b| *b == b'\n').collect();
        assert_eq!(lines.len(), 2, "one full line and the empty tail: {e:?}");
        assert_eq!(lines[0].len(), 76);
        assert_eq!(out(&["-d"], &e), input);
        // 58 bytes: one full line plus a partial one
        let e = out(&[], &[b'a'; 58]);
        let lines: Vec<&[u8]> = e.split(|b| *b == b'\n').collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1].len(), 4);
    }

    /// Spec card §7 pitfall 2: newlines are skipped, the decodable prefix is written, then
    /// `invalid input` with exit 1.
    #[test]
    fn decode_writes_the_prefix_and_then_reports() {
        for (input, want_out, want_err) in [
            (
                b"aGVsbG8gd29ybGQK".to_vec(),
                b"hello world\n".to_vec(),
                None,
            ),
            (b"aGVs\nbG8g\n".to_vec(), b"hello ".to_vec(), None),
            (
                b"aGVsbG8!".to_vec(),
                b"hello".to_vec(),
                Some("invalid input"),
            ),
            (b"a".to_vec(), b"".to_vec(), Some("invalid input")),
            (b"ab".to_vec(), b"i".to_vec(), Some("invalid input")),
            (b"abc".to_vec(), b"i\xb7".to_vec(), Some("invalid input")),
            (b"aG==".to_vec(), b"h".to_vec(), None),
            (b"aGVx".to_vec(), b"heq".to_vec(), None),
            (b"aG=x".to_vec(), b"h".to_vec(), Some("invalid input")),
            (b"A===".to_vec(), b"".to_vec(), Some("invalid input")),
            (b"=".to_vec(), b"".to_vec(), Some("invalid input")),
            (b"====".to_vec(), b"".to_vec(), Some("invalid input")),
            (b"aGVsbG8\n=".to_vec(), b"hello".to_vec(), None),
        ] {
            let o = r(&["-d"], &input);
            assert_eq!(o.stdout, want_out, "-d {:?}", input);
            let err = String::from_utf8_lossy(&o.stderr).to_string();
            match want_err {
                Some(m) => {
                    assert_eq!(o.code, 1, "-d {:?}: {err}", input);
                    assert_eq!(err, format!("base64: {m}\n"), "{:?}", input);
                }
                None => {
                    assert_eq!(o.code, 0, "-d {:?}: {err}", input);
                    assert!(err.is_empty(), "{:?}", input);
                }
            }
        }
    }

    /// `-i` removes every non-alphabet byte before the characters are grouped — including
    /// `\r`, which without `-i` is garbage that still takes part in its group.
    #[test]
    fn ignore_garbage_ungroups_the_input() {
        assert_eq!(
            String::from_utf8(out(&["-di"], b"aGVs-bG8g-d29y-bGQK")).expect("utf-8"),
            "hello world\n"
        );
        // without -i the '-' bytes are counted into the groups: `aGVs` decodes, `-bG8`
        // starts with a non-alphabet byte and stops the run there
        let o = r(&["-d"], b"aGVs-bG8g-d29y-bGQK");
        assert_eq!(String::from_utf8(o.stdout).expect("utf-8"), "hel");
        assert_eq!(o.code, 1);
        // \r is not a newline to GNU's decoder
        let o = r(&["-d"], b"aGVsbG8C\r");
        assert_eq!(o.stdout, b"hello\x02");
        assert_eq!(o.code, 1, "still `invalid input`");
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            "base64: invalid input\n"
        );
        // and `-i` alone (encoding) changes nothing
        assert_eq!(out(&["-i"], b"abc"), out(&[], b"abc"));
    }

    /// The report that is not a usage error: no `Try 'base64 --help'` line, exit 1, and no
    /// output at all.
    #[test]
    fn a_bad_wrap_value_is_reported_without_a_usage_hint() {
        for args in [
            vec!["-w", "x"],
            vec!["-w", ""],
            vec!["-w", "-1"],
            vec!["--wrap=1e3"],
        ] {
            let o = r(&args, b"abc");
            assert_eq!(o.code, 1, "{args:?}");
            assert!(o.stdout.is_empty(), "{args:?}");
            let err = String::from_utf8_lossy(&o.stderr).to_string();
            assert_eq!(
                err,
                format!(
                    "base64: invalid wrap size: \u{2018}{}\u{2019}\n",
                    args.last()
                        .expect("value")
                        .split('=')
                        .next_back()
                        .expect("value")
                ),
                "{args:?}"
            );
        }
    }

    #[test]
    fn usage_errors_keep_the_try_line() {
        let o = r(&["a", "b"], b"");
        assert_eq!(o.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            "base64: extra operand \u{2018}b\u{2019}\nTry 'base64 --help' for more information.\n"
        );
        for (args, want) in [
            (vec!["-x"], "base64: invalid option -- 'x'\n"),
            (vec!["-h"], "base64: invalid option -- 'h'\n"),
            (vec!["-V"], "base64: invalid option -- 'V'\n"),
            (
                vec!["-D"],
                "base64: invalid option -- 'D'\n", // upstream's alias, not GNU 9.4's
            ),
            (vec!["--bogus"], "base64: unrecognized option '--bogus'\n"),
            (vec!["-w"], "base64: option requires an argument -- 'w'\n"),
        ] {
            let o = r(&args, b"abc");
            assert_eq!(o.code, 1, "{args:?}");
            let err = String::from_utf8_lossy(&o.stderr).to_string();
            assert!(err.starts_with(want), "{args:?}: {err}");
            assert!(err.contains("Try 'base64 --help'"), "{args:?}: {err}");
            assert!(o.stdout.is_empty(), "{args:?}");
        }
    }

    #[test]
    fn help_and_version_print_and_succeed() {
        let h = r(&["--help"], b"");
        assert_eq!(h.code, 0, "stderr: {:?}", h.stderr);
        let text = String::from_utf8(h.stdout.clone()).expect("utf-8");
        assert!(text.contains("Usage: base64"), "{text}");
        for line in ["-d, --decode", "-i, --ignore-garbage", "--wrap <COLS>"] {
            assert!(text.contains(line), "{line} is listed: {text}");
        }
        let v = r(&["--version"], b"");
        assert_eq!(v.code, 0);
        assert!(
            String::from_utf8(v.stdout)
                .expect("utf-8")
                .starts_with("base64 (gvnix, GNU coreutils compatible) 9.4\n")
        );
        // glibc stops at the option: nothing after it is looked at
        assert_eq!(r(&["--help", "-w", "x"], b"").code, 0);
        assert_eq!(r(&["--version", "a", "b"], b"").code, 0);
        // but an option before it was already handled: `-w x` is the error, not the help
        let o = r(&["-w", "x", "--help"], b"abc");
        assert_eq!(o.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            "base64: invalid wrap size: \u{2018}x\u{2019}\n"
        );
    }

    /// A missing operand is a soft error with GNU's wording and exit 1.
    #[test]
    fn a_missing_operand_is_reported_with_its_path() {
        let o = r(&["definitely-not-there"], b"abc");
        assert_eq!(o.code, 1);
        assert!(o.stdout.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            "base64: definitely-not-there: No such file or directory\n"
        );
    }

    /// `-` and no operand are the stage input.
    #[test]
    fn stdin_is_the_default_operand() {
        assert_eq!(out(&["-"], b"abc"), b"YWJj\n");
        assert_eq!(out(&[], b"abc"), b"YWJj\n");
        assert_eq!(out(&["--"], b"abc"), b"YWJj\n");
    }
}
