use crate::args::{BasencArgs, Display, Format, Invocation};
use crate::upstream::base_common::{ByteSink, Codec, Halt};
use gvnix_applet_api::Output;
use gvnix_applet_api::prelude::*;

/// `basenc`: read one operand (or the stage input) and write its encoded form, or the bytes
/// the form decodes to. Everything about the thirteen formats is in the codec modules (`rfc`,
/// `pos85`, `bignum`, `base91`); this file is the I/O around them: operands through the core,
/// bytes through the output port, and GNU's error reports (spec card §7).
pub fn run(a: &BasencArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    match a {
        // `--help`/`--version`: print and succeed. glibc does this from inside the option
        // loop, so nothing else happens (04 §2 keeps that order; `parse()` says which).
        BasencArgs::Display(d) => {
            let text = match d {
                Display::Help => crate::args::help_text(),
                Display::Version => crate::args::version_text(),
            };
            io.out().bytes(text.as_bytes());
            Ok(io.status())
        }
        // A `-w` value GNU refuses. `basenc.c`:
        //     error (EXIT_FAILURE, 0, "%s: %s", _("invalid wrap size"), quote (optarg));
        // with no `Try 'basenc --help'` line, so it is an error record rather than a
        // `UsageError` — the same choice `base64` and `seq` make for a rejected `-w`/`-f`.
        BasencArgs::BadWrap { size } => {
            io.err_record(ErrRecord::new(
                crate::Basenc::META.name,
                format!(
                    "invalid wrap size: {}",
                    quote_name(size, QuoteStyle::Locale)
                ),
            ));
            io.set_failed(1);
            Ok(io.status())
        }
        BasencArgs::Run(inv) => transform(inv, ctx, io),
    }
}

/// How one operand went. `Invalid` is GNU's error after the decodable prefix (the message
/// is this format's — `invalid_message`); `TooLarge` is the whole-number formats' own refusal
/// of an input over 256 KiB of number (spec card §7.9, `too_large_message`); `Stop` is a
/// downstream that went away (04 §9) and not an error of ours; `Read` is GNU's
/// `read error: …`, which ends the run.
enum Outcome {
    Done,
    Invalid,
    TooLarge,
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
                // GNU: `basenc: <path>: <strerror>`, exit 1 (nothing else to do — there is
                // never a second operand).
                let _ = io.soft_error(e.path(), e.io());
                continue;
            }
        };
        let outcome = {
            let mut sink = OutSink { out: io.out() };
            let mut codec = codec_for(inv)?;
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
                            // Cancellation ends the run with the cancelled status (130),
                            // as the other applets report it (04 §9) — not OK (job 224).
                            return Ok(Status::cancelled());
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
            Outcome::Invalid | Outcome::TooLarge => {
                // Spec card §7 pitfall 2/3/4: the valid prefix is already out; report and
                // stop with exit 1. No path: GNU says `basenc: invalid input` (or, for
                // `--z85` encoding this format's longer words — §7.4 — and for
                // `--base58`/`--base36` over the limit, the too-large message in both
                // directions — §7.9).
                let msg = match outcome {
                    Outcome::TooLarge => too_large_message(inv.format),
                    _ => invalid_message(inv.format, inv.decode),
                };
                io.err_record(ErrRecord::new(crate::Basenc::META.name, msg));
                io.set_failed(1);
                return Ok(io.status());
            }
        }
    }
    Ok(io.status())
}

/// The message for `Halt::Invalid`, per format and direction (spec card §7.4, §7.9). GNU's
/// words everywhere else: `basenc: invalid input`.
fn invalid_message(format: Format, decode: bool) -> &'static str {
    match (format, decode) {
        // `z85.c`'s encoder refuses a length that is not a multiple of 4 with this text,
        // and writes nothing (spec card §7.4).
        (Format::Z85, false) => "invalid input (length must be multiple of 4 characters)",
        _ => "invalid input",
    }
}

/// The message for `Halt::TooLarge` (spec card §7.9, G12 review): the whole-number formats
/// refuse 256 KiB of number in both directions, before writing anything.
fn too_large_message(format: Format) -> &'static str {
    match format {
        Format::Base58 => "input too large for --base58 (limit 256 KiB)",
        Format::Base36 => "input too large for --base36 (limit 256 KiB)",
        // Only `bignum`'s codecs report `TooLarge`.
        _ => "invalid input",
    }
}

/// The RFC 4648 family's bit-field spec for a format (spec card §2). The caller only passes
/// the family's seven formats; the typed error stands in for `unreachable!` (04 §7).
fn rfc_spec(format: Format) -> Result<crate::rfc::Spec, RunError> {
    use crate::rfc::*;
    match format {
        Format::Base64 => Ok(BASE64_SPEC),
        Format::Base64Url => Ok(BASE64URL_SPEC),
        Format::Base32 => Ok(BASE32_SPEC),
        Format::Base32Hex => Ok(BASE32HEX_SPEC),
        Format::Base16 => Ok(BASE16_SPEC),
        Format::Base2MsbF => Ok(BASE2MSBF_SPEC),
        Format::Base2LsbF => Ok(BASE2LSBF_SPEC),
        _ => Err(RunError::Other("not an RFC 4648 format".into())),
    }
}

/// The codec of this invocation: the encoder or the decoder of its format, with `-i` and
/// `-w` applied. Boxed because the thirteen variants differ in size (they carry the
/// 256-byte alphabet tables and, for `--base58`/`--base36`, whole-number state).
fn codec_for(inv: &Invocation) -> Result<Box<dyn Codec>, RunError> {
    use crate::{base91, bignum, pos85, rfc};
    if inv.decode {
        Ok(match inv.format {
            Format::Base64 | Format::Base64Url => Box::new(rfc::Win4Decoder::new(
                rfc_spec(inv.format)?,
                inv.format == Format::Base64Url,
                inv.ignore_garbage,
            )),
            Format::Base32 | Format::Base32Hex => {
                if inv.format == Format::Base32Hex {
                    let (alpha, val) = rfc::base32hex_decode_tables(inv.ignore_garbage);
                    Box::new(rfc::Win8Decoder::with_tables(
                        alpha,
                        val,
                        inv.ignore_garbage,
                    ))
                } else {
                    Box::new(rfc::Win8Decoder::new(
                        rfc_spec(inv.format)?,
                        inv.ignore_garbage,
                    ))
                }
            }
            Format::Base16 | Format::Base2MsbF | Format::Base2LsbF => Box::new(
                rfc::UnitDecoder::new(rfc_spec(inv.format)?, inv.ignore_garbage),
            ),
            Format::Z85 => Box::new(pos85::Z85Decoder::new(inv.ignore_garbage)),
            Format::Ascii85 | Format::Base85 => Box::new(pos85::Pos85Decoder::new(
                inv.format == Format::Ascii85,
                inv.ignore_garbage,
            )),
            Format::Base58 => Box::new(bignum::BignumDecoder::new(
                bignum::BASE58,
                false,
                inv.ignore_garbage,
            )),
            Format::Base36 => Box::new(bignum::BignumDecoder::new(
                bignum::BASE36,
                true,
                inv.ignore_garbage,
            )),
            Format::Base91 => Box::new(base91::Base91Decoder::new(inv.ignore_garbage)),
        })
    } else {
        Ok(match inv.format {
            Format::Base64
            | Format::Base64Url
            | Format::Base32
            | Format::Base32Hex
            | Format::Base16
            | Format::Base2MsbF
            | Format::Base2LsbF => {
                Box::new(rfc::Encoder::new(rfc_spec(inv.format)?, inv.wrap.columns()))
            }
            Format::Z85 => Box::new(pos85::Z85Encoder::new(inv.wrap.columns())),
            Format::Ascii85 | Format::Base85 => Box::new(pos85::Pos85Encoder::new(
                inv.format == Format::Ascii85,
                inv.wrap.columns(),
            )),
            Format::Base58 => Box::new(bignum::BignumEncoder::new(
                bignum::BASE58,
                inv.wrap.columns(),
            )),
            Format::Base36 => Box::new(bignum::BignumEncoder::new(
                bignum::BASE36,
                inv.wrap.columns(),
            )),
            Format::Base91 => Box::new(base91::Base91Encoder::new(inv.wrap.columns())),
        })
    }
}

fn halt(h: Halt) -> Outcome {
    match h {
        Halt::Invalid => Outcome::Invalid,
        Halt::TooLarge => Outcome::TooLarge,
        Halt::Stop => Outcome::Stop,
    }
}

fn outcome_of(r: Result<(), Halt>) -> Outcome {
    match r {
        Ok(()) => Outcome::Done,
        Err(h) => halt(h),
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
        run::<crate::Basenc>(args, stdin)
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
        let o = run_env::<crate::Basenc>(args, stdin, &[("GVNIX_TEST_FORCE_ROWS", "1")]);
        assert_eq!(
            o.code,
            0,
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        o.stdout
    }

    /// Spec card §7: the measured vectors of every GNU format, encode and decode.
    #[test]
    fn gnu_vectors_in_process() {
        assert_eq!(out(&["--base64"], b"hi?"), b"aGk/\n");
        assert_eq!(out(&["--base64url"], b"hi?"), b"aGk_\n");
        assert_eq!(out(&["--base32"], b"hi?"), b"NBUT6===\n");
        assert_eq!(out(&["--base32hex"], b"hi?"), b"D1KJU===\n");
        assert_eq!(
            out(&["--base16"], b"Hello, World!"),
            b"48656C6C6F2C20576F726C6421\n"
        );
        assert_eq!(out(&["--base2msbf"], b"Hi"), b"0100100001101001\n");
        assert_eq!(out(&["--base2lsbf"], b"Hi"), b"0001001010010110\n");
        assert_eq!(out(&["--z85"], b"abcd"), b"vpA.S\n");
        // Decoding the same.
        assert_eq!(out(&["-d", "--base64"], b"aGk/\n"), b"hi?");
        assert_eq!(out(&["-d", "--base64url"], b"aGk_"), b"hi?");
        assert_eq!(out(&["-d", "--base32"], b"NBUT6===\n"), b"hi?");
        assert_eq!(out(&["-d", "--base32hex"], b"D1KJU===\n"), b"hi?");
        assert_eq!(out(&["-d", "--base16"], b"48656C6C6F"), b"Hello");
        assert_eq!(out(&["-d", "--base2msbf"], b"0100100001101001"), b"Hi");
        assert_eq!(out(&["-d", "--base2lsbf"], b"0001001010010110"), b"Hi");
        assert_eq!(out(&["-d", "--z85"], b"vpA.S"), b"abcd");
        // The row path agrees (04 §9.1).
        assert_eq!(out_rows(&["--base64"], b"hi?"), b"aGk/\n");
    }

    /// Spec card §7.4: `--z85` encoding of a length that is not a multiple of 4 writes
    /// nothing and says GNU's longer sentence; a multiple of 4 works.
    #[test]
    fn z85_bad_length() {
        let o = r(&["--z85"], b"abc");
        assert_eq!(o.code, 1);
        assert!(o.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&o.stderr)
                .contains("invalid input (length must be multiple of 4 characters)"),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
        assert_eq!(out(&["--z85"], b"abcd"), b"vpA.S\n");
    }

    /// Spec card §7.1/§7.6: the missing type is a usage error; `-w` wraps and the output
    /// ends with one newline.
    #[test]
    fn missing_type_and_wrap() {
        let o = r(&[], b"x");
        assert_eq!(o.code, 1);
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(err.contains("missing encoding type"), "{err}");
        assert!(err.contains("Try 'basenc --help'"), "{err}");

        assert_eq!(out(&["--base32", "-w", "4"], b"xyz"), b"PB4X\nU===\n");
        assert_eq!(out(&["--base64", "-w", "0"], b"abc"), b"YWJj");
        // one final newline only: `basenc.c`'s `if (wrap_column && current_column > 0)`
        assert_eq!(out(&["--base64", "-w", "4"], b"abc"), b"YWJj\n");
        // empty input: nothing at all, every format except `--ascii85` (§7.10)
        for f in [
            "--base64",
            "--base64url",
            "--base32",
            "--base32hex",
            "--base16",
            "--base2msbf",
            "--base2lsbf",
            "--z85",
            "--base85",
            "--base58",
            "--base36",
            "--base91",
        ] {
            assert_eq!(out(&[f], b""), b"", "{f}");
        }
    }

    /// Spec card §7.3/§7.2: the error cases write the valid prefix, then fail.
    #[test]
    fn invalid_inputs_write_their_prefix() {
        // §7.3: lower-case base16 decodes `he`, then fails.
        let o = r(&["-d", "--base16"], b"68656c6c6f");
        assert_eq!(o.code, 1);
        assert_eq!(o.stdout, b"he");
        // §7.2: a bit count that is not a multiple of 8.
        let o = r(&["-d", "--base2msbf"], b"1");
        assert_eq!(o.code, 1);
        assert!(o.stdout.is_empty());
        // §7.7: `-i` skips every non-alphabet character.
        assert_eq!(out(&["-di", "--base64"], b"aG!k/\n"), b"hi?");
    }

    /// Spec card §2.1: the extras in process.
    #[test]
    fn extras_in_process() {
        assert_eq!(out(&["--ascii85"], b"hello"), b"<~BOu!rDZ~>\n");
        assert_eq!(out(&["--ascii85"], b""), b"<~~>\n");
        assert_eq!(out(&["--ascii85"], &[0, 0, 0, 0]), b"<~z~>\n");
        assert_eq!(out(&["-d", "--ascii85"], b"<~BOu!rDZ~>"), b"hello");
        assert_eq!(out(&["-d", "--ascii85"], b"<~ BOu! rDZ ~>"), b"hello");
        assert_eq!(out(&["--base85"], b"hello"), b"Xk~0{Zv\n");
        assert_eq!(out(&["-d", "--base85"], b"Xk~0{Zv"), b"hello");
        assert_eq!(out(&["--base58"], b"\x00\x00"), b"11\n");
        assert_eq!(out(&["-d", "--base58"], b"11"), vec![0, 0]);
        assert_eq!(out(&["--base36"], b"hello"), b"5pzcszu7\n");
        assert_eq!(out(&["-d", "--base36"], b"5PZCSZU7"), b"hello");
        assert_eq!(out(&["--base91"], b"foobar"), b"dr/2s)uC\n");
        assert_eq!(out(&["-d", "--base91"], b"dr/2s)uC"), b"foobar");
    }

    /// Spec card §7.9 (G12 review): over 256 KiB of number, the whole-number formats
    /// refuse before writing — in both directions.
    #[test]
    fn base58_over_the_limit() {
        let big = vec![0x42u8; 256 * 1024 + 1];
        for f in ["--base58", "--base36"] {
            let o = r(&[f], &big);
            assert_eq!(o.code, 1, "{f}");
            assert!(o.stdout.is_empty(), "{f}");
            let want = format!("input too large for {f} (limit 256 KiB)");
            assert!(
                String::from_utf8_lossy(&o.stderr).contains(&want),
                "{f}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        }
        // Decoding: more significant symbols than a 256 KiB number can carry is refused
        // the same way, counted before the conversion (spec card §7.9).
        let o = r(&["--base58", "-d"], &vec![b'z'; 400_000]);
        assert_eq!(o.code, 1);
        assert!(o.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&o.stderr)
                .contains("input too large for --base58 (limit 256 KiB)"),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
        let o = r(&["--base36", "-d"], &vec![b'z'; 500_000]);
        assert_eq!(o.code, 1);
        assert!(o.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&o.stderr)
                .contains("input too large for --base36 (limit 256 KiB)"),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
        // … while an invalid symbol in the same text is still GNU's `invalid input`.
        let mut bad = vec![b'z'; 400_000];
        bad[10] = b'!';
        let o = r(&["--base58", "-d"], &bad);
        assert_eq!(o.code, 1);
        assert!(
            String::from_utf8_lossy(&o.stderr).contains("invalid input"),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
        // … and so is a run of leading zero symbols past the limit (job 224: each one
        // stands for one zero byte, held until the end like everything else here).
        let o = r(&["--base58", "-d"], &vec![b'1'; 300_000]);
        assert_eq!(o.code, 1);
        assert!(o.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&o.stderr)
                .contains("input too large for --base58 (limit 256 KiB)"),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
        // exactly under the limit is fine (the conversion is quadratic, spec card §7.9, so
        // the positive side of the boundary stays small; the refusal above is the check)
        let under = vec![0x42u8; 4096];
        assert!(!out(&["--base58"], &under).is_empty());
    }

    /// Spec card §2.1 (job 224): `-i` applies to the extras too — the non-alphabet
    /// symbols are skipped in the whole-number decoders, as in GNU's (`-di --base64`).
    #[test]
    fn ignore_garbage_in_the_extras() {
        // `printf '11Cn8*eVZg'`: `*` is outside base58 and base36, everything else is in
        // both. base58: `11Cn8eVZg` is the ref's encoding of `\x00\x00hello`.
        assert_eq!(out(&["-di", "--base58"], b"11Cn8*eVZg"), b"\x00\x00hello");
        // base36 (case-insensitive): `int("11Cn8eVZg", 36)` = 0x2a97ed05d6c.
        assert_eq!(
            out(&["-di", "--base36"], b"11Cn8*eVZg"),
            [0x02, 0xa9, 0x7e, 0xd0, 0x5d, 0x6c]
        );
        // Without `-i` the same input is GNU's `invalid input` (exit 1).
        let o = r(&["-d", "--base58"], b"11Cn8*eVZg");
        assert_eq!(o.code, 1);
        assert!(
            String::from_utf8_lossy(&o.stderr).contains("invalid input"),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
    }

    /// Job 224: a cancelled run ends with the cancelled status (130), not OK. The flag is
    /// set by the input's first read, so the loop's cancellation check — not the one at
    /// the top of the operand loop — is what ends the run.
    #[test]
    fn a_cancelled_run_is_reported_cancelled() {
        use crate::{RunCtx, StageIo};
        use gvnix_applet_api::AppletImpl;
        use gvnix_applet_api::prelude::Status;
        use std::io::Read;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        /// A stdin that raises the cancellation flag on its first read.
        struct CancelOnRead {
            flag: Arc<AtomicBool>,
            rest: std::io::Cursor<Vec<u8>>,
        }
        impl Read for CancelOnRead {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.flag.store(true, Ordering::Relaxed);
                self.rest.read(buf)
            }
        }

        let m = crate::args::command().get_matches_from(["basenc", "--base64"]);
        let a = crate::Basenc::parse(&m, &crate::args::ctx_for(&["--base64"])).expect("parse");
        let flag = Arc::new(AtomicBool::new(false));
        let input: Box<dyn std::io::Read + Send> = Box::new(CancelOnRead {
            flag: flag.clone(),
            rest: std::io::Cursor::new(b"hello world".to_vec()),
        });
        let mut io = StageIo::new(input, Box::new(Vec::new()), Box::new(Vec::new()));
        let mut ctx = RunCtx::new(
            std::env::current_dir().expect("cwd"),
            Default::default(),
            1_767_225_600_000_000_000,
            flag,
        );
        let status = super::run(&a, &mut ctx, &mut io).expect("run");
        assert_eq!(status, Status::cancelled(), "code {}", status.as_u8());
    }

    /// Spec card §7.1: the last encoding type wins, in process too.
    #[test]
    fn last_type_wins_in_process() {
        assert_eq!(out(&["--base64", "--base32"], b"hi?"), b"NBUT6===\n");
        assert_eq!(out(&["--base32", "--base64"], b"hi?"), b"aGk/\n");
    }
}
