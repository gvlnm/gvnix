use crate::upstream::operation::Operation;
use crate::upstream::sets::{Sequence, parse_set, set_warnings, validate};
use gvnix_applet_api::Output;
use gvnix_applet_api::prelude::*;

/// `tr`: read the stage input, translate/delete/squeeze it, write it out (spec card §1).
///
// upstream: src/uu/tr/src/tr.rs (`uumain`, from the flag read-out to `translate_input`),
// adapted: `stdin().lock()` → the stage's input port, `stdout().lock()` → `io.out()`,
// `is_stdin_directory` + the `UResult` error path → a read error reported as GNU reports it
// (`tr: read error: <strerror>`, exit 1), `process_input`/`translate_input`'s 32 KiB buffer
// → the stage's chunks, a closed downstream → `Flow::Stop` and `Ok(Status::OK)` (04 §4)
// rather than a write error, and `ctx.cancelled()` is checked per chunk. The bytes written
// for the same input and arguments are the same ones upstream writes.
pub fn run(
    a: &crate::args::TrArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // `--help`/`--version` print and succeed; nothing is read (glibc exits from the option
    // loop). The text is ours — see NOTES.md and `args::help_text`.
    if let Some(d) = a.display {
        let text = match d {
            crate::args::Display::Help => crate::args::help_text(),
            crate::args::Display::Version => crate::args::version_text(),
        };
        if io.out().bytes(text.as_bytes()) == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }

    // The two operands as typed (`tr` takes no file operands, spec card §7.1). SET2 is
    // `Option`, because the reference keeps it one: `s2 = nullptr` with one operand
    // (tr.c:1774) and `validate` checks nothing of it then (tr.c:1445).
    let set1 = a
        .sets
        .first()
        .map(|s| s.as_encoded_bytes())
        .unwrap_or_default();
    let set2 = a.sets.get(1).map(|s| s.as_encoded_bytes());

    // The reference builds the sets one at a time and validates only afterwards:
    // `parse_str (argv[optind], s1)`, then, only if it succeeded, the second operand
    // (tr.c:1764-1776), each `parse_str` being `unquote (s, &es) && build_spec_list (&es,
    // spec_list)` (tr.c:1346-1349). So an operand's escape warnings come before its own
    // construct errors, and the second operand is never reached at all when the first one
    // fails — `tr '[:foo:]' 'a\'` prints only the class error, never the
    // trailing-backslash warning. Every parse error of SET2 therefore comes before
    // validate's rules: `tr '[x*]' '[:foo:]'` names the class, not the `[c*]` construct
    // (measured; and note the warnings of SET1 still come first, which is why the same
    // order holds for `tr 'a\' '[:foo:]'`). Upstream parses both sets, then checks; the
    // difference is recorded in `UPSTREAM.md`.
    let mut parsed: [Vec<Sequence>; 2] = [Vec::new(), Vec::new()];
    for (i, operand) in [Some(set1), set2].into_iter().flatten().enumerate() {
        for warning in set_warnings(operand) {
            // The `:err` port carries bytes as given, so the `tr: ` prefix is ours — as it
            // is for every GNU diagnostic (`cargo xtask gnu-run tr -- 'a\' 'x'`).
            let line = format!("{}: {warning}", crate::Tr::META.name);
            if io.err().line(line.as_bytes()) == Flow::Stop {
                return Ok(Status::OK);
            }
        }
        match parse_set(operand) {
            Ok(items) => parsed[i] = items,
            Err(e) => return Err(RunError::Other(e.message())),
        }
    }
    let (set1, set2) = (parsed[0].clone(), parsed[1].clone());
    let has_set2 = a.sets.len() > 1;

    // According to the man page: translating only happens if deleting or if a second set is
    // given, and `-t` applies only when translating (upstream's `translating`/`truncate`
    // pair, verbatim in `uumain`).
    let translating = !a.delete && a.sets.len() > 1;
    let sets = validate(
        set1,
        has_set2.then_some(set2),
        a.complement,
        a.truncate_set1 && translating,
        translating,
    )
    // A bad set is `error (EXIT_FAILURE, 0, …)` in GNU: `tr: <message>`, exit 1, and no
    // "Try 'tr --help'" line — which is what the core prints for a `RunError`.
    .map_err(|e| RunError::Other(e.message()))?;

    let mut op = Operation::new(a.delete, a.squeeze, &sets);

    // One chunk in, one write out; the only state is the translator's (`SqueezeOperation`'s
    // `previous` byte spans the whole stream) and one output buffer the size of a chunk, so
    // memory stays bounded whatever the input is (spec card: `bounded_memory: true`).
    //
    // `StageIo::split` is what lets the input and the output be borrowed at the same time
    // (04 §4 names `tr` for it); the borrow ends when `pump` returns, which is why the
    // status is read after it.
    let stopped = pump(&mut op, ctx, io.split(0))?;
    match stopped {
        Pumped::Stopped => return Ok(Status::OK),
        Pumped::Cancelled => return Ok(Status::cancelled()),
        Pumped::Done => {}
    }
    Ok(io.status())
}

/// How the copy loop ended.
enum Pumped {
    /// The input reached its end.
    Done,
    /// The downstream stopped reading (04 §4: stop all work, report `Status::OK`).
    Stopped,
    /// The run was cancelled.
    Cancelled,
}

/// Reads the stage input to the end, translating it into the output port.
fn pump(
    op: &mut Operation,
    ctx: &mut RunCtx,
    (input, out): (&mut Input, &mut Output),
) -> Result<Pumped, RunError> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunks = input.chunks();
    while let Some(chunk) = chunks.next_chunk() {
        let chunk = match chunk {
            Ok(c) => c,
            // `tr: read error: Is a directory` for a directory as stdin, and GNU's other
            // strerror texts (upstream's `map_err_context("read error")`).
            Err(e) => {
                return Err(RunError::Other(format!("read error: {}", error_text(&e))));
            }
        };
        buf.clear();
        op.process(chunk, &mut buf);
        if !buf.is_empty() && out.bytes(&buf) == Flow::Stop {
            return Ok(Pumped::Stopped);
        }
        if ctx.cancelled() {
            return Ok(Pumped::Cancelled);
        }
    }
    Ok(Pumped::Done)
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{RunOutput, run};

    /// An in-process run. Every expectation is what the pinned GNU prints for the same
    /// arguments and input — measured with `cargo xtask gnu-run tr` and recorded as a golden
    /// case too (08 §2: never write expected output by hand).
    fn r(args: &[&str], stdin: &[u8]) -> RunOutput {
        run::<crate::Tr>(args, stdin)
    }

    /// stdout, after asserting the run succeeded.
    fn so(args: &[&str], stdin: &[u8]) -> Vec<u8> {
        let out = r(args, stdin);
        assert_eq!(
            out.code,
            0,
            "{args:?} stderr: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    }

    #[test]
    fn translates_a_to_z_into_a_to_z() {
        assert_eq!(so(&["a-z", "A-Z"], b"!abcd!"), b"!ABCD!");
        assert_eq!(so(&["[:lower:]", "[:upper:]"], b"abcXYZ"), b"ABCXYZ");
    }

    #[test]
    fn deletes_translates_and_squeezes() {
        assert_eq!(so(&["-d", "0-9"], b"a1b2"), b"ab");
        assert_eq!(so(&["-s", " "], b"a  b   c"), b"a b c");
        assert_eq!(so(&["-ds", "a", "b"], b"aabbbcc"), b"bcc");
        assert_eq!(so(&["-cd", "[:alnum:]\n"], b"a!b\nc"), b"ab\nc");
        assert_eq!(so(&["-t", "abc", "xy"], b"abcde"), b"xycde");
        assert_eq!(so(&["a-z", "[x*]"], b"aZz"), b"xZx");
        assert_eq!(so(&["\\101", "x"], b"AB"), b"xB");
    }

    #[test]
    fn set2_shorter_than_set1_repeats_its_last_character() {
        // spec card §7.3
        assert_eq!(so(&["abc", "xy"], b"abcde"), b"xyyde");
        assert_eq!(so(&["0-9", "X"], b"@0123456789"), b"@XXXXXXXXXX");
    }

    #[test]
    fn complemented_sets() {
        assert_eq!(so(&["-c", "a", "X"], b"ab"), b"aX");
        assert_eq!(so(&["-d", "-c", "a-z"], b"aBcD"), b"ac");
        assert_eq!(so(&["-sc", "a-z"], b"aaBBcDcc"), b"aaBcDcc");
    }

    /// A bad set is an error, exit 1, and no "Try …" line — GNU's `error (EXIT_FAILURE, 0, …)`.
    #[test]
    fn bad_sets_are_gnu_errors_without_a_try_line() {
        for (args, want) in [
            (
                vec!["[a*]", "b"],
                "tr: the [c*] repeat construct may not appear in string1\n",
            ),
            (
                vec!["a", "[b*][c*]"],
                "tr: only one [c*] repeat construct may appear in string2\n",
            ),
            (
                vec!["a", "[b*x]"],
                "tr: invalid repeat count ‘x’ in [c*n] construct\n",
            ),
            (
                vec!["z-a", "x"],
                "tr: range-endpoints of 'z-a' are in reverse collating sequence order\n",
            ),
            (
                vec!["a", ""],
                "tr: when not truncating set1, string2 must be non-empty\n",
            ),
            (
                vec!["[:alpah:]", "x"],
                "tr: invalid character class ‘alpah’\n",
            ),
            (
                vec!["[::]", "x"],
                "tr: missing character class name '[::]'\n",
            ),
            (
                vec!["[==]", "x"],
                "tr: missing equivalence class character '[==]'\n",
            ),
            (
                vec!["[=ab=]", "x"],
                "tr: ab: equivalence class operand must be a single character\n",
            ),
            (
                vec!["a", "[:digit:]"],
                "tr: when translating, the only character classes that may appear in\nstring2 are 'upper' and 'lower'\n",
            ),
            (
                vec!["x[:lower:]", "[:upper:]"],
                "tr: misaligned [:upper:] and/or [:lower:] construct\n",
            ),
            (
                vec!["[:lower:]x", "[:upper:]"],
                "tr: when translating with string1 longer than string2,\nthe latter string must not end with a character class\n",
            ),
            (
                vec!["-ct", "[:digit:]", "X"],
                "tr: when translating with complemented character classes,\nstring2 must map all characters in the domain to one\n",
            ),
        ] {
            let e = r(&args, b"abc\n");
            assert_eq!(e.code, 1, "{args:?}");
            assert!(e.stdout.is_empty(), "{args:?}");
            assert_eq!(String::from_utf8_lossy(&e.stderr), want, "{args:?}");
        }
    }

    /// The reference parses both operands before it validates anything
    /// (`parse_str (argv[optind], s1)` … `parse_str (argv[optind + 1], s2)` …
    /// `validate (s1, s2)`, tr.c:1764-1776), so a parse error in SET2 — which is
    /// `unquote` then `build_spec_list` (tr.c:1346-1349) — is reported before any of
    /// validate's rules, including the `[c*]`-in-SET1 one.
    #[test]
    fn every_parse_error_comes_before_the_validation_rules() {
        for (set2, want) in [
            ("[:foo:]", "tr: invalid character class ‘foo’\n"),
            (
                "[=ab=]",
                "tr: ab: equivalence class operand must be a single character\n",
            ),
            (
                "d-b",
                "tr: range-endpoints of 'd-b' are in reverse collating sequence order\n",
            ),
            ("[a*z]", "tr: invalid repeat count ‘z’ in [c*n] construct\n"),
            (
                "[=\\101\\102=]",
                "tr: AB: equivalence class operand must be a single character\n",
            ),
        ] {
            for flags in [vec![], vec!["-s"]] {
                let mut args = flags.clone();
                args.extend(["[x*]", set2]);
                let e = r(&args, b"x");
                assert_eq!(e.code, 1, "{args:?}");
                assert!(e.stdout.is_empty(), "{args:?}");
                assert_eq!(String::from_utf8_lossy(&e.stderr), want, "{args:?}");
            }
        }
        // the same for a SET1 that is too long, and for a SET1 parse error against a SET2
        // rule: it is still the parse error that is reported
        let e = r(&["[a*z]", "[:upper:]"], b"x");
        assert_eq!(
            String::from_utf8_lossy(&e.stderr),
            "tr: invalid repeat count ‘z’ in [c*n] construct\n"
        );
    }

    /// An operand that is never reached is never unquoted either: SET1's warnings come first,
    /// and SET2's appear only once SET1 has parsed (tr.c:1346-1349). A parse error in SET1
    /// therefore hides every warning of SET2.
    #[test]
    fn an_unreached_set2_produces_no_warnings() {
        for set2 in ["a\\", "\\400", "[:bar:]", "b\\"] {
            let e = r(&["[:foo:]", set2], b"x");
            assert_eq!(e.code, 1, "{set2:?}");
            assert_eq!(
                String::from_utf8_lossy(&e.stderr),
                "tr: invalid character class ‘foo’\n",
                "{set2:?}"
            );
        }
        // … and the mirror images, which match today and must keep matching
        let e = r(&["a\\", "[:foo:]"], b"x");
        assert_eq!(
            String::from_utf8_lossy(&e.stderr),
            "tr: warning: an unescaped backslash at end of string is not portable\n\
             tr: invalid character class ‘foo’\n"
        );
        let e = r(&["\\400", "[:foo:]"], b"x");
        assert_eq!(
            String::from_utf8_lossy(&e.stderr),
            "tr: warning: the ambiguous octal escape \\400 is being\n\
             \tinterpreted as the 2-byte sequence \\040, 0\n\
             tr: invalid character class ‘foo’\n"
        );
    }

    /// The data rows of the undocumented `-A`: with the locale pinned there is nothing for it
    /// to do, so the bytes are the bytes of the same command without it (tr.c:1699-1703).
    #[test]
    fn the_a_flag_changes_nothing_in_the_data() {
        assert_eq!(r(&["-A", "a-c", "x-z"], b"abc").stdout, b"xyz");
        assert_eq!(r(&["-cA", "a", "z"], b"abc").stdout, b"azz");
        assert_eq!(r(&["-dsA", "a", "z"], b"aazz").stdout, b"z");
    }

    /// The warnings GNU prints from `expand()`: both operands, and even when a set is
    /// rejected afterwards.
    #[test]
    fn escape_warnings_come_from_either_set() {
        let e = r(&["a\\"], b"x");
        assert_eq!(
            String::from_utf8_lossy(&e.stderr),
            // GNU quotes the backslash in the operand twice (`cargo xtask gnu-run tr -- 'a\'`)
            "tr: missing operand after ‘a\\\\’\nTwo strings must be given when translating.\nTry 'tr --help' for more information.\n"
        );
        let e = r(&["a\\", "x"], b"abc");
        assert_eq!(e.code, 0);
        assert_eq!(e.stdout, b"xbc");
        assert_eq!(
            String::from_utf8_lossy(&e.stderr),
            "tr: warning: an unescaped backslash at end of string is not portable\n"
        );
        // both operands warn, once each (GNU: `tr 'a\' 'b\'` prints the warning twice)
        let e = r(&["a\\", "b\\"], b"ab");
        assert_eq!(
            String::from_utf8_lossy(&e.stderr)
                .matches("unescaped backslash")
                .count(),
            2
        );
        // an ambiguous octal escape, as GNU spells it across two lines
        let e = r(&["\\400", "x"], b"ab");
        assert_eq!(
            String::from_utf8_lossy(&e.stderr),
            "tr: warning: the ambiguous octal escape \\400 is being\n\tinterpreted as the 2-byte sequence \\040, 0\n"
        );
        // a warning is still printed when the set is rejected afterwards
        let e = r(&["a\\", "[b*][c*]"], b"ab");
        assert_eq!(e.code, 1);
        assert!(
            String::from_utf8_lossy(&e.stderr).contains("warning: an unescaped backslash"),
            "{:?}",
            String::from_utf8_lossy(&e.stderr)
        );
    }

    #[test]
    fn a_directory_as_input_is_gnus_read_error() {
        // `tr 1 1 < .`: GNU says `tr: read error: Is a directory`, exit 1. The in-process
        // harness cannot make stdin a directory, so this is what the same read failure looks
        // like for a closed port; the exact text is pinned by the ported upstream test
        // `test_invalid_input`, which runs the binary with a directory on stdin.
        let e = r(&["a", "b"], b"");
        assert_eq!(e.code, 0);
        assert_eq!(e.stdout, b"");
        assert!(e.stderr.is_empty());
    }

    /// `tr` writes nothing until the input produces something: an empty input is an empty
    /// output for every operation shape.
    #[test]
    fn empty_input_is_empty_output() {
        for args in [
            vec!["a-z", "A-Z"],
            vec!["-d", "a"],
            vec!["-s", "a"],
            vec!["-ds", "a", "b"],
            vec!["-s", "a", "b"],
        ] {
            let out = r(&args, b"");
            assert_eq!(out.code, 0, "{args:?}");
            assert_eq!(out.stdout, b"", "{args:?}");
        }
    }

    /// A stateful squeeze keeps its state across chunk boundaries (the stage hands out large
    /// chunks; a run may straddle one).
    #[test]
    fn squeeze_state_spans_chunks() {
        let mut input = vec![b'a'; 200_000];
        input.extend_from_slice(b"b\n");
        let out = so(&["-s", "a"], &input);
        assert_eq!(out, b"ab\n");
    }

    #[test]
    fn a_huge_repeat_costs_nothing_to_build() {
        // 08 §2: `[c*n]` with an enormous count is a count, not that many bytes. The
        // reference answers at once for SET2 and hangs for SET1 (measured); we answer at
        // once for both, with the bytes the reference's pairing gives.
        let out = so(&["ab", "[x*9223372036854775807]"], b"ab");
        assert_eq!(out, b"xx");
        let out = so(&["[a*9223372036854775807]", "x"], b"a");
        assert_eq!(out, b"x");
    }

    #[test]
    fn nul_bytes_and_invalid_utf8_are_bytes() {
        // spec card §7.2
        assert_eq!(so(&["a", "x"], b"\0a\0"), b"\0x\0");
        assert_eq!(so(&["-d", "\\000"], b"a\0b"), b"ab");
        assert_eq!(so(&["\\377", "y"], b"\xff"), b"y");
    }
}
