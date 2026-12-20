use crate::args::RevArgs;
use crate::upstream::rev::reverse_chars;
use gvnix_applet_api::prelude::*;

/// `rev`: reverse every line of each operand (or of the stage input) character-wise.
///
/// The separator is `\n`, or NUL with `-0`; a line that ends without one is written without
/// one (util-linux does not add it: spec card §7.3). An operand that cannot be opened is
/// reported and skipped, the run continues, and the status becomes 1 — util-linux' `rval`
/// handling, per operand.
pub fn run(a: &RevArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let term = a.opts.term();

    // util-linux opens every operand with `fopen`, so `-` is an ordinary file name: that is
    // `open_files` (api-0.13, from this applet's CONTRACT_REQUEST 1). With no operands the
    // stage input is read, as before.
    for op in io.open_files(ctx, &a.operands) {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let mut op = match op {
            Ok(op) => op,
            Err(e) => {
                cannot_open(io, e.path(), e.io());
                continue;
            }
        };
        // Upstream's `rev_stream` reads until the separator and reverses that buffer; with
        // the stage's chunked input the same loop keeps the bytes of a line in `acc` across
        // chunks, so one buffer holds at most one line (bounded memory, spec card).
        let path = op.path().to_path_buf();
        let mut acc: Vec<u8> = Vec::new();
        let mut chunks = op.input.chunks();
        while let Some(chunk) = chunks.next_chunk() {
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    // util-linux reports a read error and then loops on it forever (its
                    // `while (!feof(fp))` never notices `ferror`); we report it and go on to
                    // the next operand. See NOTES.md, "GNU hangs".
                    let _ = io.soft_error(&path, &e);
                    break;
                }
            };
            let mut pos = 0;
            while let Some(i) = memchr::memchr(term, &chunk[pos..]) {
                acc.extend_from_slice(&chunk[pos..pos + i]);
                pos += i + 1;
                reverse_chars(&mut acc);
                if emit(io, &acc, term, true) == Flow::Stop {
                    return Ok(io.status());
                }
                acc.clear();
            }
            acc.extend_from_slice(&chunk[pos..]);
        }
        if !acc.is_empty() {
            reverse_chars(&mut acc);
            if emit(io, &acc, term, false) == Flow::Stop {
                return Ok(io.status());
            }
        }
    }
    Ok(io.status())
}

/// Writes one reversed line, with the separator only when the input had one.
///
/// `line_with` is the row-model call: it writes the bytes to a text target and a
/// `{line, lineno}` row to a rows consumer, so text output and structured output cannot
/// disagree (04 §9). A line with no separator goes out as plain bytes.
fn emit(io: &mut StageIo, line: &[u8], term: u8, terminated: bool) -> Flow {
    let out = io.out();
    if terminated {
        out.line_with(line, term)
    } else {
        out.bytes(line)
    }
}

/// `rev`'s open error in util-linux' own words: `cannot open %s: %s`. (`soft_error` prints
/// the shorter `<applet>: <path>: <strerror>` shape, which is not what this tool says.)
fn cannot_open(io: &mut StageIo, path: &Path, e: &std::io::Error) {
    // The record carries the path as bytes (`ErrRecord::path`); only the message is text,
    // because `ErrRecord::message` is a String (util-linux prints the raw name).
    // lint: allow(lossy) an operand whose name is not UTF-8 can only be reported approximately
    let name = path.to_string_lossy().into_owned();
    let _ = io.err_record(
        ErrRecord::new("rev", format!("cannot open {name}: {}", error_text(e))).path(path),
    );
}

#[cfg(test)]
mod tests {
    fn run(args: &[&str], stdin: &[u8]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Rev>(args, stdin)
    }

    /// Runs with the given args/stdin and returns stdout, asserting a clean exit.
    fn out(args: &[&str], stdin: &[u8]) -> String {
        let r = run(args, stdin);
        assert_eq!(r.code, 0, "stderr: {}", String::from_utf8_lossy(&r.stderr));
        String::from_utf8(r.stdout).expect("every byte we wrote is one we read")
    }

    // Each expectation below was checked with `cargo xtask gnu-run rev -- …` (the same
    // bytes on stdin), except where the comment says util-linux cannot finish the input.
    #[test]
    fn reverses_each_line() {
        assert_eq!(out(&[], b"foo bar\nbaz\n"), "rab oof\nzab\n");
    }

    #[test]
    fn reverses_characters_not_bytes() {
        // printf 'héllo wörld\n' | rev
        assert_eq!(out(&[], "héllo wörld\n".as_bytes()), "dlröw olléh\n");
        // printf '日本語です ok\n' | rev
        assert_eq!(out(&[], "日本語です ok\n".as_bytes()), "ko すで語本日\n");
    }

    #[test]
    fn keeps_a_line_that_has_no_final_newline() {
        // printf 'ab\ncd' | rev -> "ba\ndc": no newline is added.
        assert_eq!(out(&[], b"ab\ncd"), "ba\ndc");
        assert_eq!(out(&[], b"cd"), "dc");
    }

    #[test]
    fn keeps_blank_lines_and_other_bytes() {
        assert_eq!(out(&[], b"a\n\n\nb\n"), "a\n\n\nb\n");
        assert_eq!(out(&[], b"  x  \n\tt\t\n"), "  x  \n\tt\t\n");
        // `\r` is an ordinary character inside a line.
        assert_eq!(out(&[], b"line\r\n"), "\renil\n");
        // A NUL inside a line is reversed as one character.
        assert_eq!(out(&[], b"a\0b\n"), "b\0a\n");
    }

    #[test]
    fn empty_input_produces_nothing() {
        assert_eq!(out(&[], b""), "");
        assert_eq!(out(&[], b"\n"), "\n");
    }

    #[test]
    fn zero_flag_uses_nul_as_the_separator() {
        // printf 'ab\0cd\0' | rev -0 -> "ba\0dc\0"
        assert_eq!(out(&["-0"], b"ab\0cd\0"), "ba\0dc\0");
        assert_eq!(out(&["--zero"], b"ab\0cd\0"), "ba\0dc\0");
        // With `-0` a newline is just another character: one line, reversed.
        assert_eq!(out(&["-0"], b"ab\ncd"), "dc\nba");
        // No final NUL, so none is added — the same rule as for a newline.
        assert_eq!(out(&["-0"], b"ab\0cd"), "ba\0dc");
        // Without `-0` that input is one unterminated line: printf 'ab\0cd\0' | rev
        assert_eq!(out(&[], b"ab\0cd\0"), "\0dc\0ba");
    }

    #[test]
    fn a_line_spanning_input_chunks_is_reversed_as_one_line() {
        // The core hands out ~64 KiB chunks; a longer line must be joined before reversing.
        let mut input = Vec::new();
        for i in 0..3 {
            for b in b'0'..=b'z' {
                input.extend(std::iter::repeat_n(b, 4096));
            }
            input.push(if i == 2 { b'\n' } else { b' ' });
        }
        let want: Vec<u8> = input[..input.len() - 1].iter().rev().copied().collect();
        let got = out(&[], &input);
        assert_eq!(got.len(), input.len());
        assert_eq!(got.as_bytes(), [&want[..], b"\n"][0..].concat());
    }

    #[test]
    fn invalid_utf8_is_reversed_and_the_run_finishes() {
        // util-linux 2.39.3 never finishes this input (NOTES.md, "GNU hangs"): it prints the
        // reversed prefix and then loops. Ours reverses the valid characters and treats each
        // stray byte as a character of its own.
        let r = run(&[], b"ok\nbad\x80rest\n");
        assert_eq!(r.code, 0, "{}", String::from_utf8_lossy(&r.stderr));
        assert_eq!(r.stdout, b"ko\ntser\x80dab\n");
    }

    #[test]
    fn long_lines_are_reversed_with_line_sized_memory() {
        let input = [vec![b'x'; 1 << 20], vec![b'x']].concat();
        let r = run(&[], &input);
        assert_eq!(r.stdout, input);
    }

    #[test]
    fn a_missing_operand_is_reported_like_util_linux() {
        let r = run(&["nope.txt"], b"ignored\n");
        assert_eq!(r.code, 1);
        assert_eq!(r.stdout, b"");
        assert_eq!(
            String::from_utf8_lossy(&r.stderr),
            "rev: cannot open nope.txt: No such file or directory\n"
        );
    }

    // Two tests create files: the in-process harness roots the applet at the current
    // directory, and cargo runs tests in threads, so they take a lock.
    static FS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn operands_are_processed_in_order_and_a_bad_one_does_not_stop_the_run() {
        let _g = FS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::current_dir().expect("cwd");
        let good = dir.join("rev-test-a.txt");
        std::fs::write(&good, b"file A\n").expect("write");
        let r = run(&["nope.txt", good.to_str().expect("utf-8 name")], b"");
        let _ = std::fs::remove_file(&good);
        assert_eq!(r.code, 1);
        assert_eq!(r.stdout, b"A elif\n");
        assert_eq!(
            String::from_utf8_lossy(&r.stderr),
            "rev: cannot open nope.txt: No such file or directory\n",
            "the message names the operand as it was given"
        );
    }

    #[test]
    fn a_dash_operand_is_a_file_name_not_stdin() {
        let _g = FS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // util-linux opens its operands with fopen: with no file called `-` it says so and
        // exits 1; with one, it reverses that file instead of reading stdin.
        let r = run(&["-"], b"not read\n");
        assert_eq!(r.code, 1);
        assert_eq!(r.stdout, b"");
        assert_eq!(
            String::from_utf8_lossy(&r.stderr),
            "rev: cannot open -: No such file or directory\n"
        );

        let dash = std::env::current_dir().expect("cwd").join("-");
        std::fs::write(&dash, b"abc\n").expect("write");
        let r = run(&["-"], b"stdin is not read\n");
        let _ = std::fs::remove_file(&dash);
        assert_eq!(r.code, 0, "{}", String::from_utf8_lossy(&r.stderr));
        assert_eq!(r.stdout, b"cba\n");
    }

    #[test]
    fn usage_errors_never_reach_run() {
        // `parse` refuses these, so `run` never sees them; the status is the core's usage
        // status (1), as in util-linux.
        for bad in ["-z", "--bogus", "-A"] {
            let r = run(&[bad], b"x\n");
            assert_eq!(r.code, 1, "{bad}");
            assert_eq!(r.stdout, b"");
        }
    }
}
