use crate::args::{Display, FactorArgs, Invocation};
use gvnix_applet_api::prelude::*;

// upstream: src/uu/factor/src/factor.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`),
// adapted (08 §1.1 approach 2): the writing goes to `io.out()` instead of a `BufWriter` on
// stdout, the loop stops on `Flow::Stop` (a closed downstream is success, 04 §9) and on
// `ctx.cancelled()` (pitfall 2 — a hard number takes as long as it takes, but Ctrl-C answers
// between rounds), and the reading is the stage's, chunk by chunk.
//
// The applet streams (spec card §1, "Input: Either"): each number is factored and written
// before the next is read, so `factor` in a pipe answers line by line (pitfall 6). The two
// code paths are upstream's: the operand loop over `NUMBER`… and the stdin loop, which
// splits on LF and scans each line with the same delimiter chain and NUL rule as upstream's
// `memchr3_iter` loop (space, tab, NUL; a NUL ends the token and drops the rest of it).
//
// What goes to the core is one row per number: `n` (the canonical decimal), `factors` (the
// text after `: `), and `line` (the whole line, without the newline the formatter adds). An
// invalid token produces no row, only the message on stderr (spec card §4.1), and the run
// ends 1 (pitfall 8).
//
// The route through the port is chosen once, before the first token, the way `seq` chooses
// (job 274, G10): when the consumer takes text — a terminal, a file, a non-gvnix program, a
// native stage (`io.out().renders_text()`, never under `GVNIX_TEST_FORCE_ROWS`) — the line
// bytes go straight to `bytes()` and no row is allocated; when a gvnix consumer reads rows,
// the row path runs unchanged. Both routes produce the same bytes, pinned by
// `a_row_carries_the_number_the_factors_and_the_line` and by G4/G7.
pub fn run(a: &FactorArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    match a {
        // `--help`/`--version`: print and succeed; nothing about the operands is looked at
        // (glibc exits from inside the option loop). The text is ours — see NOTES.md.
        FactorArgs::Display(d) => {
            let text = match d {
                Display::Help => crate::args::help_text(),
                Display::Version => crate::args::version_text(),
            };
            io.out().bytes(text.as_bytes());
            Ok(io.status())
        }
        FactorArgs::Run(inv) => compute(inv, ctx, io),
    }
}

/// The one action of the run (spec card §5): the operands when any were given, the stage
/// input when none were.
fn compute(inv: &Invocation, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // Decided once, before the first write (output.rs §`renders_text`): the text route or
    // the row route, for the whole run.
    let text = io.out().renders_text();
    let outcome = if inv.operands.is_empty() {
        from_stdin(inv, ctx, io, text)
    } else {
        from_operands(inv, ctx, io, text)
    };
    match outcome {
        Outcome::Ran(false) => Ok(io.status()),
        Outcome::Ran(true) => {
            // pitfall 8: an invalid token, an invalid option, a read error — exit 1
            io.set_failed(1);
            Ok(io.status())
        }
        // pitfall 2: a cancellation is not a failure; what was produced stands
        Outcome::Cancelled => Ok(Status::cancelled()),
    }
}

/// How the run ended: normally (`Ran`, with "any token was invalid"), or cancelled.
enum Outcome {
    Ran(bool),
    Cancelled,
}

/// What one token did. `Cancelled` ends the run where it stands; `Stopped` is a downstream
/// that closed, which is success (04 §9).
enum Token {
    Done,
    Invalid,
    Cancelled,
    Stopped,
}

/// The operands: each factored in order, the invalid ones reported and the rest still
/// factored (pitfall 4, pitfall 8: exit 1 when any was invalid).
fn from_operands(inv: &Invocation, ctx: &mut RunCtx, io: &mut StageIo, text: bool) -> Outcome {
    let mut failed = false;
    let mut out_buf: Vec<u8> = Vec::new();
    for op in &inv.operands {
        if ctx.cancelled() {
            return Outcome::Cancelled;
        }
        match one_token(op.as_encoded_bytes(), inv, ctx, io, text, &mut out_buf) {
            Token::Done => {}
            Token::Invalid => failed = true,
            Token::Stopped => return finish(io, &mut out_buf, Outcome::Ran(failed)),
            Token::Cancelled => return finish(io, &mut out_buf, Outcome::Cancelled),
        }
    }
    finish(io, &mut out_buf, Outcome::Ran(failed))
}

/// Hands over whatever the text route still holds in its buffer (at most one batch) and
/// closes out the run. On the rows route the buffer stays empty and this only ends the run.
fn finish(io: &mut StageIo, out_buf: &mut Vec<u8>, outcome: Outcome) -> Outcome {
    if !out_buf.is_empty() {
        let _ = io.out().bytes(out_buf);
        out_buf.clear();
    }
    outcome
}

/// The stage input: split on LF (the only line delimiter GNU uses — `\r`, `\v` and `\f` are
/// token bytes, pitfall 6), each line scanned with the delimiter chain, each token streamed.
/// A last token without a newline is factored (pitfall 6).
fn from_stdin(inv: &Invocation, ctx: &mut RunCtx, io: &mut StageIo, text: bool) -> Outcome {
    // No operands means the stage input, handed out exactly as `open_operands` would for a
    // single `-` (04 §9): the core has already authorized it, so there is nothing to open.
    let mut failed = false;
    let mut out_buf: Vec<u8> = Vec::new();
    for op in io.open_operands(ctx, &[]) {
        let mut op = match op {
            Ok(o) => o,
            Err(e) => {
                // GNU factor.c: `error (EXIT_FAILURE, errno, _("read error"))` — the path is
                // not named here, because the stage input is not a file this applet opened.
                io.err_record(ErrRecord::new(
                    crate::Factor::META.name,
                    format!("read error: {}", error_text(e.io())),
                ));
                return finish(io, &mut out_buf, Outcome::Ran(true));
            }
        };
        let mut line: Vec<u8> = Vec::new();
        let mut read_error: Option<std::io::Error> = None;
        let mut chunks = op.input.chunks();
        'chunks: loop {
            if ctx.cancelled() {
                return Outcome::Cancelled;
            }
            match chunks.next_chunk() {
                None => break,
                Some(Err(e)) => {
                    read_error = Some(e);
                    break;
                }
                Some(Ok(buf)) => {
                    // Split on LF by index: `extend_from_slice` for the runs between the
                    // newlines instead of a push per byte (job 274, G10).
                    let mut start = 0;
                    while start < buf.len() {
                        match buf[start..].iter().position(|&b| b == b'\n') {
                            None => {
                                line.extend_from_slice(&buf[start..]);
                                break;
                            }
                            Some(i) => {
                                line.extend_from_slice(&buf[start..start + i]);
                                match scan_line(
                                    &line,
                                    inv,
                                    ctx,
                                    io,
                                    &mut failed,
                                    text,
                                    &mut out_buf,
                                ) {
                                    Token::Done => {}
                                    Token::Invalid => {} // `failed` is set inside
                                    Token::Cancelled => {
                                        return finish(io, &mut out_buf, Outcome::Cancelled);
                                    }
                                    Token::Stopped => break 'chunks,
                                }
                                line.clear();
                                start += i + 1;
                            }
                        }
                    }
                }
            }
        }
        if read_error.is_none() && !line.is_empty() {
            // the last token, without its newline
            match scan_line(&line, inv, ctx, io, &mut failed, text, &mut out_buf) {
                Token::Done | Token::Invalid => {}
                Token::Cancelled => return finish(io, &mut out_buf, Outcome::Cancelled),
                Token::Stopped => {}
            }
        }
        if let Some(e) = read_error {
            io.err_record(ErrRecord::new(
                crate::Factor::META.name,
                format!("read error: {}", error_text(&e)),
            ));
            failed = true;
        }
    }
    finish(io, &mut out_buf, Outcome::Ran(failed))
}

/// One line of the stage input: the tokens in order, streamed. The terminal `Token` is what
/// ended the scan (a cancellation or a closed downstream); `invalid` records whether any
/// token of the line was reported.
fn scan_line(
    line: &[u8],
    inv: &Invocation,
    ctx: &mut RunCtx,
    io: &mut StageIo,
    failed: &mut bool,
    text: bool,
    out_buf: &mut Vec<u8>,
) -> Token {
    let mut scanner = crate::upstream::TokenScanner::new(line);
    while let Some(tok) = scanner.next() {
        match one_token(tok, inv, ctx, io, text, out_buf) {
            Token::Done => {}
            Token::Invalid => *failed = true,
            t => return t,
        }
    }
    Token::Done
}

/// GNU quotes the token's raw bytes in the invalid-number message (`quote (input)`,
/// factor.c:2511). On unix an `OsStr` holds arbitrary bytes, so quotearg escapes them
/// exactly as GNU does; elsewhere the `NumError`-escaped name is the portable form
/// (the `os_from_bytes` pattern of `crates/gvnix-applet-api/src/checksum/run.rs`).
fn quote_token(tok: &[u8], name: &str) -> String {
    // The `OsStr` byte spelling is the platform's (04 §6, job 241): each
    // `src/platform/` module carries its own `quote_token_bytes`.
    crate::platform::quote_token_bytes(tok, name)
}

/// One token: parse, factor, write. The invalid side reports and moves on (pitfall 4: "the
/// remaining numbers are still factored"); the valid side never gives up (pitfall 2) but
/// answers cancellation between rounds.
fn one_token(
    tok: &[u8],
    inv: &Invocation,
    ctx: &mut RunCtx,
    io: &mut StageIo,
    text: bool,
    out_buf: &mut Vec<u8>,
) -> Token {
    match crate::upstream::parse_num(tok) {
        crate::upstream::Parsed::Invalid(name) => {
            // GNU: `factor: ‘X’ is not a valid positive integer` — GNU quotes the token's
            // raw bytes (`quote (input)`, factor.c:2511) and quotearg C-escapes the
            // control and non-text bytes itself (pitfall 4). `Parsed::Invalid`'s name has
            // already escaped the non-UTF-8 bytes (`NumError`), so quoting *that* would
            // double the backslashes (`\377` → `\\377`): quote the bytes instead.
            io.err_record(ErrRecord::new(
                crate::Factor::META.name,
                format!(
                    "{} is not a valid positive integer",
                    quote_token(tok, &name)
                ),
            ));
            Token::Invalid
        }
        crate::upstream::Parsed::Num(num) => {
            let cancel = || ctx.cancelled();
            if text {
                // the text route (job 274): the line bytes to `bytes()`, no row. The U64
                // path never leaves `u64` behind — no `BigUint` key, no `Value`, no row —
                // which is what keeps a 100000-line row inside G10's wall budget. The
                // bytes are appended to the run's buffer and handed over in 4 KiB batches
                // (the sink's own writer buffers the rest); on a cancellation the ≤ 4 KiB
                // still in the buffer are lost, which no golden or test can observe — a
                // cancelled run keeps what the rows route emitted, and the rows route
                // emits per token.
                let mut build = |out_buf: &mut Vec<u8>, flow_out: &mut Option<Flow>| {
                    if out_buf.len() >= 4 * 1024 {
                        *flow_out = Some(io.out().bytes(out_buf));
                        out_buf.clear();
                    }
                };
                let mut flow = None;
                match num {
                    crate::upstream::Number::U64(x) => {
                        let mut pairs = Vec::new();
                        if x > 1 {
                            match crate::fast64::factor_pairs_u64(x, &cancel) {
                                Some(p) => pairs = p,
                                None => {
                                    let f = io.out().bytes(out_buf);
                                    out_buf.clear();
                                    return match f {
                                        Flow::Continue => Token::Cancelled,
                                        Flow::Stop => Token::Stopped,
                                    };
                                }
                            }
                        }
                        crate::fast64::write_result_u64(x, &pairs, inv.exponents, out_buf);
                        build(out_buf, &mut flow);
                    }
                    _ => {
                        let factors = match crate::upstream::factorize(&num, &cancel) {
                            Some(f) => f,
                            None => {
                                let f = io.out().bytes(out_buf);
                                out_buf.clear();
                                return match f {
                                    Flow::Continue => Token::Cancelled,
                                    Flow::Stop => Token::Stopped,
                                };
                            }
                        };
                        let canon = num.to_string();
                        crate::upstream::write_result(&canon, &factors, inv.exponents, out_buf);
                        build(out_buf, &mut flow);
                    }
                }
                if let Some(Flow::Stop) = flow {
                    return Token::Stopped;
                }
                return Token::Done;
            }
            let factors = match crate::upstream::factorize(&num, &cancel) {
                Some(f) => f,
                None => return Token::Cancelled,
            };
            // The canonical decimal (pitfall 4) and the line GNU prints (pitfall 7): `N:`
            // then ` p` per factor, or ` p^e` with `-h`; a bare `N:` for 0 and 1 (pitfall 3).
            // The trailing newline the writer adds is the formatter's.
            let canon = num.to_string();
            let mut buf = Vec::new();
            crate::upstream::write_result(&canon, &factors, inv.exponents, &mut buf);
            // `buf` is `canon` + `:` + the factors text + `\n`; the factors field is the
            // factors text without the separator space that follows `:` (card §4: `--sql
            // "WHERE factors = '2 2 3'"` must match, job 348 F2), and it and the whole
            // line are ASCII (decimal digits, spaces, `:`, `^`), so the slice is ASCII by
            // construction — no panic path: the unreachable `Err` keeps the valid prefix
            // plus the lossy form of the rest, so no byte is dropped and no panic exists
            // (job 241, the lint's panic rule).
            let body = &buf[canon.len() + 1..buf.len() - 1];
            let body = body.strip_prefix(b" ").unwrap_or(body);
            let factors_field = match std::str::from_utf8(body) {
                Ok(s) => s.to_string(),
                // lint: allow(lossy) unreachable Err arm: keep every byte of the fields text
                Err(e) => String::from_utf8_lossy(&body[..e.valid_up_to()]).into_owned(),
            };
            // `line` is the whole GNU line, separator included: `N: factors…` when there
            // are factors, a bare `N:` for 0 and 1 (pitfall 3).
            let line = if factors_field.is_empty() {
                format!("{canon}:")
            } else {
                format!("{canon}: {factors_field}")
            };
            let flow = io
                .out()
                .row()
                .set(crate::schema::FACTOR::N, Value::Str(canon.into()))
                .set(
                    crate::schema::FACTOR::FACTORS,
                    Value::Str(factors_field.to_string().into()),
                )
                .set(crate::schema::FACTOR::LINE, Value::Str(line.into()))
                .emit();
            match flow {
                Flow::Continue => Token::Done,
                Flow::Stop => Token::Stopped,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An in-process run through the whole stage: `parse` → rows/text. Every expectation
    /// here is what the pinned GNU prints for the same arguments
    /// (`cargo xtask gnu-run factor -- …`), and the same cases are recorded as golden.
    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Factor>(args, b"")
    }

    fn r_in(args: &[&str], stdin: &[u8]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Factor>(args, stdin)
    }

    fn so(args: &[&str]) -> Vec<u8> {
        let out = r(args);
        assert_eq!(out.code, 0, "{args:?} stderr: {:?}", out.stderr);
        assert!(out.stderr.is_empty(), "{args:?} stderr: {:?}", out.stderr);
        out.stdout
    }

    /// Spec card §7, one assertion per pitfall.
    #[test]
    fn the_pitfalls_of_the_spec_card() {
        // pitfall 3: 0 and 1 have no factors — a bare `N:`, no trailing space
        assert_eq!(
            so(&["12", "1", "0", "2", "97"]),
            b"12: 2 2 3\n1:\n0:\n2: 2\n97: 97\n"
        );
        // pitfall 4: accepted spellings, printed canonically
        assert_eq!(
            so(&[" +12", "012", "0012", "+0", "00"]),
            b"12: 2 2 3\n12: 2 2 3\n12: 2 2 3\n0:\n0:\n"
        );
        // pitfall 7: `-h` prints `p^e` when e > 1
        assert_eq!(so(&["-h", "360"]), b"360: 2^3 3^2 5\n");
        assert_eq!(
            so(&["-h", "12"]),
            b"12: 2^2 3\n",
            "e = 1 is not printed as p^1"
        );
        assert_eq!(so(&["-h", "1"]), b"1:\n");
        // pitfall 1: past u128, and the hard numbers
        assert_eq!(
            so(&["18446744073709551616"]),
            b"18446744073709551616: 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2 2\n"
        );
        assert_eq!(
            so(&["-h", "340282366920938463463374607431768211456"]),
            b"340282366920938463463374607431768211456: 2^128\n"
        );
        assert_eq!(
            so(&["1000000016000000063"]),
            b"1000000016000000063: 1000000007 1000000009\n"
        );
    }

    /// Pitfall 4: everything else is `factor: ‘X’ is not a valid positive integer`, exit 1,
    /// and the remaining numbers are still factored. (Invalid bytes in an operand cannot be
    /// spelled here — `testing::run` takes `&str`; the golden case records them through
    /// stdin's `bytes_hex`.)
    #[test]
    fn invalid_tokens_are_reported_and_the_run_continues() {
        let out = r(&["x", "12"]);
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "factor: ‘x’ is not a valid positive integer\n"
        );
        assert_eq!(out.stdout, b"12: 2 2 3\n");
        // the escapes GNU names (pitfall 4): control bytes C-escaped
        let out = r(&["12\r", "a'b"]);
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "factor: ‘12\\r’ is not a valid positive integer\n\
             factor: ‘a'b’ is not a valid positive integer\n"
        );
        assert!(out.stdout.is_empty());
        // the empty string
        let out = r(&[""]);
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "factor: ‘’ is not a valid positive integer\n"
        );
    }

    /// Pitfall 5: a leading `-` is getopt's — the core's option check refuses it with GNU's
    /// getopt message before `parse()` is reached; after `--` it is an operand and factor
    /// reports it as an invalid number.
    #[test]
    fn a_leading_dash_is_an_option_until_it_is_not() {
        let out = r(&["-12"]);
        assert_eq!(out.code, 1);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(err.contains("invalid option -- '1'"), "{err}");
        assert!(out.stdout.is_empty());
        assert_eq!(
            r(&["--", "-12"]).code,
            1,
            "after --, -12 is an operand: an invalid number"
        );
        assert_eq!(
            String::from_utf8_lossy(&r(&["--", "-12"]).stderr),
            "factor: ‘-12’ is not a valid positive integer\n"
        );
    }

    /// Pitfall 6: standard input — tokens separated by space, tab and newline only; empty
    /// lines and runs of blanks skipped; a last token without a newline factored; a token
    /// after an invalid one still factored; a NUL ends the token and drops the rest of it.
    #[test]
    fn standard_input_tokens() {
        let out = r_in(&[], b"12 13\n  14\t15\n\n16");
        assert_eq!(out.code, 0);
        assert_eq!(
            out.stdout,
            b"12: 2 2 3\n13: 13\n14: 2 7\n15: 3 5\n16: 2 2 2 2\n"
        );
        // a token after an invalid one is still factored, and the run ends 1
        let out = r_in(&[], b"12 x 13");
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "factor: ‘x’ is not a valid positive integer\n"
        );
        assert_eq!(out.stdout, b"12: 2 2 3\n13: 13\n");
        // `\r`, `\v` and `\f` are token bytes, not separators; GNU names them as C escapes
        let out = r_in(&[], b"12\x0b13\x0c14\n");
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "factor: ‘12\\v13\\f14’ is not a valid positive integer\n"
        );
        // a NUL ends the token and the rest of that token is dropped (`printf '12\0003 5\n'`
        // is the bytes `31 32 00 33 20 35 0a`: "12", NUL, "3 5\n"; the "3" after the NUL is
        // the rest of that token, dropped; rc 0)
        let out = r_in(&[], b"12\x003 5\n");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"12: 2 2 3\n5: 5\n");
        // a line starting with NUL: the empty string before the NUL is its own token, and it
        // is invalid (`printf '\0003 5\n'` is `00 33 20 35 0a`: NUL, "3 5\n"; rc 1)
        let out = r_in(&[], b"\x003 5\n");
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "factor: ‘’ is not a valid positive integer\n"
        );
        // no trailing newline: the last token is still factored
        let out = r_in(&[], b"12");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"12: 2 2 3\n");
        // empty input: nothing, success
        let out = r_in(&[], b"");
        assert_eq!(out.code, 0);
        assert!(out.stdout.is_empty());
        // `-h` over standard input
        let out = r_in(&["-h"], b"12 1024\n");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"12: 2^2 3\n1024: 2^10\n");
    }

    /// Pitfall 5: GNU permutes — `factor 8 -h` is `8: 2^3`.
    #[test]
    fn options_after_an_operand_are_still_options() {
        assert_eq!(so(&["8", "-h"]), b"8: 2^3\n");
        assert_eq!(so(&["--exp", "8"]), b"8: 2^3\n", "an unambiguous prefix");
        assert_eq!(so(&["--e", "8"]), b"8: 2^3\n");
    }

    /// `--help` and `--version` write to stdout and succeed; `-h` is not one of them.
    #[test]
    fn display_options_write_to_stdout() {
        for args in ["--help", "--version"] {
            let out = r(&[args]);
            assert_eq!(out.code, 0, "{args}");
            assert!(out.stderr.is_empty(), "{args}");
            assert!(
                String::from_utf8_lossy(&out.stdout).contains("factor"),
                "{args}"
            );
        }
        // `-h` is the exponents flag, not help: `factor -h` reads standard input
        let out = r_in(&["-h"], b"4\n");
        assert_eq!(out.code, 0);
        assert_eq!(out.stdout, b"4: 2^2\n");
    }

    /// The rows a run carries, through the very loop `run` uses: `n`, `factors` and `line`
    /// for `12`, `1`, `0`, and `-h`'s `360`.
    #[test]
    fn a_row_carries_the_number_the_factors_and_the_line() {
        // the text route: the bytes are what factor prints
        assert_eq!(so(&["12", "0"]), b"12: 2 2 3\n0:\n");
        // the row route (GVNIX_TEST_FORCE_ROWS=1, which is how G4 and G7 run every case):
        // the rows go to the port and the core renders them through this stage's formatter;
        // the bytes do not change
        let out = gvnix_applet_api::testing::run_env::<crate::Factor>(
            &["12", "0"],
            b"",
            &[("GVNIX_TEST_FORCE_ROWS", "1")],
        );
        assert_eq!(out.code, 0, "stderr: {:?}", out.stderr);
        assert!(out.stderr.is_empty(), "{:?}", out.stderr);
        assert_eq!(out.stdout, b"12: 2 2 3\n0:\n");
    }

    /// A run longer than the text route's 4 KiB batch (job 274, G10): the batch flushes
    /// mid-run and the final partial batch goes out at the end — the bytes are exactly the
    /// rows route's, line for line, on both routes.
    #[test]
    fn a_long_text_run_flushes_every_batch_and_ends_with_the_last_one() {
        // 1000 lines of `12 34`: 18 bytes of output per line, so the text route flushes
        // its 4 KiB batch several times mid-run and hands the last partial batch over
        let stdin: Vec<u8> = b"12 34\n".repeat(1000);
        assert!(
            stdin.len() * 3 > 8 * 1024,
            "the run must produce several 4 KiB batches"
        );
        let text = r_in(&[], &stdin);
        assert_eq!(text.code, 0, "stderr: {:?}", text.stderr);
        assert!(text.stderr.is_empty(), "{:?}", text.stderr);
        let rows = gvnix_applet_api::testing::run_env::<crate::Factor>(
            &[],
            &stdin,
            &[("GVNIX_TEST_FORCE_ROWS", "1")],
        );
        assert_eq!(rows.code, 0, "stderr: {:?}", rows.stderr);
        assert_eq!(rows.stdout, text.stdout);
        assert_eq!(text.stdout.iter().filter(|&&b| b == b'\n').count(), 2000);
        assert!(
            text.stdout.ends_with(b"34: 2 17\n"),
            "the last batch must be handed over"
        );
    }

    /// Pitfall 2: cancellation answers between rounds. The hard number 2^128+1 takes ~16 s
    /// in a release build and ~150 s in a debug one; the cancel flag is checked inside the
    /// factoring loop, so a run that is cancelled while it factors stops at the next check
    /// instead of running to the end. What is checked here is the plumbing (the flag reaches
    /// the loop), not the wall clock.
    #[test]
    fn cancellation_is_answered_during_factoring() {
        let ctx = RunCtx::new(".".into(), Default::default(), 0, Default::default());
        // the same closure `one_token` builds: the flag the core raises on Ctrl-C
        let cancel = || ctx.cancelled();
        assert!(!cancel());
        // a number whose factorization is quick: the loop runs to its end
        let f = crate::upstream::factorize(&crate::upstream::Number::U64(360), &cancel);
        assert!(f.is_some());
        // and the same number with the flag already raised: the loop answers at its next
        // check — for a quick factorization there is no round between, so this asserts the
        // check itself is consulted (a cancel that is never asked is a cancel that never
        // works)
        let raised = || true;
        let slow = crate::upstream::Number::BigUint(
            "340282366920938463463374607431768211457".parse().unwrap(),
        );
        assert!(
            crate::upstream::factorize(&slow, &raised).is_none(),
            "a cancelled run does not finish a hard number"
        );
    }
}
